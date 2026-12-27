//! App-wide state: the API client and current selection. Lives in a GPUI
//! entity so views update via `cx.notify()` rather than holding state
//! themselves (CLAUDE.md GPUI guidelines).
//!
//! Every read and write goes through `devspace-api` to `devspace-server`; the
//! desktop app never touches MySQL or object storage directly. Local-only
//! things (downloaded attachment cache, git repos, settings) stay on disk.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use devspace_api::Client;
use devspace_core::{
    descendants_of, Attachment, AttachmentId, CommitLink, CommitLinkId, CommitLinkStatus, Note,
    NoteId, NoteKind, Project, ProjectId, Repo, RepoId, Task, TaskId, TaskPriority, TaskStatus,
};
use devspace_storage::{new_id, User, WorkspacePaths};

mod credentials; // credentials vault helpers (state/credentials.rs)
mod issues; // GitHub issue links and sync bookkeeping (state/issues.rs)
mod run_commands; // run-command helpers (state/run_commands.rs)
mod timesheet; // timesheet helpers (state/timesheet.rs)
pub use issues::Dirty;
pub use timesheet::TimesheetProject;

/// How many commits the dashboard's "recent commits" section shows. Paged
/// rather than loading full history (CLAUDE.md performance rule).
const RECENT_COMMITS_LIMIT: usize = 5;

/// Runs write requests on one background thread, in order, so UI actions
/// (status cycle, rename, tags, …) update memory immediately instead of
/// waiting for an HTTP round trip.
type WriteJob = Box<dyn FnOnce(&Client) + Send + 'static>;

struct Writer {
    tx: std::sync::mpsc::Sender<WriteJob>,
}

impl Writer {
    fn new(api: Client) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<WriteJob>();
        let spawned = std::thread::Builder::new()
            .name("devspace-api-writer".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&api);
                }
            });
        if spawned.is_err() {
            tracing::warn!("could not start the API writer thread; writes will be dropped");
        }
        Self { tx }
    }

    fn enqueue(&self, job: WriteJob) -> bool {
        // If the writer thread is gone, the write is lost; the next reload
        // from the server shows the real state.
        self.tx.send(job).is_ok()
    }

    /// Waits until every queued write has finished, so a following read sees
    /// the changes.
    fn flush(&self) {
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel::<()>(0);
        let barrier: WriteJob = Box::new(move |_| {
            let _ = done_tx.send(());
        });
        if self.tx.send(barrier).is_ok() {
            let _ = done_rx.recv();
        }
    }
}

/// Shared state between the UI thread and the writer thread for coalescing
/// note body saves. At most one job per note is queued or running: newer
/// content replaces the pending one, and the job keeps draining until no
/// newer content is left before it finishes (so a following `flush` sees the
/// latest text on the server).
#[derive(Clone, Default)]
struct NoteWrites {
    inner: Arc<Mutex<NoteWriteState>>,
}

#[derive(Default)]
struct NoteWriteState {
    /// Latest content and timestamp waiting to be sent, per note.
    pending: HashMap<NoteId, (String, i64)>,
    /// Notes that have a job in the writer queue (queued or running).
    scheduled: HashSet<NoteId>,
}

impl NoteWrites {
    fn lock(&self) -> MutexGuard<'_, NoteWriteState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A prepared attachment: the row to create and the local file to upload.
/// Splitting preparation from execution lets the (possibly large) upload run
/// on a background task instead of the UI thread (CLAUDE.md GPUI guidelines).
pub struct AttachmentJob {
    api: Client,
    project: ProjectId,
    task: Option<TaskId>,
    name: String,
    source: PathBuf,
}

impl AttachmentJob {
    /// Streams the file to the server, which stores it and records the row.
    pub fn run(&mut self) -> Result<Attachment, String> {
        let id = AttachmentId(new_id());
        self.api
            .upload_attachment(self.project, id, self.task, &self.name, &self.source)
            .map_err(|e| e.message)
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

pub struct AppState {
    api: Client,
    /// Background writes, in order. See [`Writer`].
    writer: Writer,
    paths: WorkspacePaths,
    /// Note bodies already fetched, so drawing a page does not call the API
    /// again. Filled by `select_project`, background prefetch and writes;
    /// cleared when the project changes. Shared with prefetch threads.
    note_cache: Arc<Mutex<HashMap<NoteId, String>>>,
    /// Bumped whenever the cache is cleared, so stale prefetch threads stop
    /// and never fill it with a previous project's bodies.
    note_prefetch_generation: Arc<AtomicU64>,
    /// Coalesced background saves of note bodies. See [`NoteWrites`].
    note_writes: NoteWrites,
    /// Repos per project, so `all_project_repos` and the timesheet do not
    /// refetch every project on every call. Updated by `select_project`,
    /// `link_repo` and `unlink_repo`, and cleared on account switch.
    repo_cache: RefCell<HashMap<ProjectId, Vec<Repo>>>,
    pub projects: Vec<Project>,
    pub selected_project: Option<ProjectId>,
    pub tasks: Vec<Task>,
    pub notes: Vec<Note>,
    pub repos: Vec<Repo>,
    /// The selected project's chosen working folder, if any; "Open in IDE"
    /// and new terminals prefer it over the first repo.
    pub project_folder_path: Option<String>,
    /// Recent commits across the selected project's linked repos, newest
    /// first. Recomputed on `select_project`/repo link/unlink rather than
    /// per-render, since each refresh opens the repo and walks its history.
    pub recent_commits: Vec<devspace_git::RepoCommit>,
    /// Names of linked repos that could not be read on the last refresh
    /// (moved, deleted, not a git repo), so the dashboard can say so rather
    /// than silently showing a partial history.
    pub unreadable_repos: Vec<String>,
    /// Commit links of the selected project (every task, any depth), for
    /// the commit browser's badges and the unassigned filter.
    pub commit_links: Vec<CommitLink>,
    /// Which tasks of the selected project are GitHub issues.
    pub issue_links: Vec<devspace_core::IssueLink>,
    /// Linked tasks edited here and not yet sent to GitHub (see `issues.rs`).
    dirty: std::collections::HashMap<TaskId, Dirty>,
    /// Attachments of the selected project (project-level and per-task).
    pub attachments: Vec<Attachment>,
    /// Saved run commands of the selected project (`state/run_commands.rs`).
    pub run_commands: Vec<devspace_core::RunCommand>,
    /// Credential metadata of the selected project (no secret data); see
    /// `state/credentials.rs`.
    pub credentials: Vec<devspace_core::CredentialMeta>,
    /// The vault PIN while unlocked (verified by the server). Kept in memory
    /// for this run only, wiped on drop; every vault operation sends it in
    /// the `X-Vault-Pin` header and the server derives the key per request.
    vault_pin: Option<devspace_api::Secret<String>>,
    /// Kind given to the next note created from the UI; the "new note" rows
    /// show it as a chip that cycles it.
    pub new_note_kind: NoteKind,
    /// The account whose data is loaded; `None` shows the connect screen and
    /// no project data is loaded.
    pub current_user: Option<User>,
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The value of a concurrent load spawned by `select_project` or
/// `all_project_repos`; a failed request degrades to `None` like the
/// sequential loads did.
fn joined<T>(
    handle: std::thread::ScopedJoinHandle<'_, Result<T, devspace_api::Error>>,
) -> Option<T> {
    handle.join().ok().and_then(|r| r.ok())
}

/// Where an attachment's local copy is kept, or `None` if its key is not a
/// plain relative path.
fn attachment_cache_path(paths: &WorkspacePaths, attachment: &Attachment) -> Option<PathBuf> {
    devspace_core::is_safe_relative_path(&attachment.file_path)
        .then(|| paths.root().join("cache").join(&attachment.file_path))
}

/// Downloads an attachment into the local cache when it is not there yet.
/// Free function so preview loading can run on the background executor.
pub fn cached_attachment_path(
    paths: &WorkspacePaths,
    api: &Client,
    attachment: &Attachment,
) -> Option<PathBuf> {
    let path = attachment_cache_path(paths, attachment)?;
    if path.is_file() {
        return Some(path);
    }
    api.download_attachment(attachment.id, &path).ok()?;
    Some(path)
}

impl AppState {
    pub fn new(api: Client, paths: WorkspacePaths) -> Self {
        let writer = Writer::new(api.clone());
        Self {
            api,
            writer,
            paths,
            note_cache: Arc::new(Mutex::new(HashMap::new())),
            note_prefetch_generation: Arc::new(AtomicU64::new(0)),
            note_writes: NoteWrites::default(),
            repo_cache: RefCell::new(HashMap::new()),
            projects: Vec::new(),
            selected_project: None,
            tasks: Vec::new(),
            notes: Vec::new(),
            repos: Vec::new(),
            project_folder_path: None,
            recent_commits: Vec::new(),
            unreadable_repos: Vec::new(),
            commit_links: Vec::new(),
            issue_links: Vec::new(),
            dirty: std::collections::HashMap::new(),
            attachments: Vec::new(),
            run_commands: Vec::new(),
            credentials: Vec::new(),
            vault_pin: None,
            new_note_kind: NoteKind::Note,
            current_user: None,
        }
    }

    /// A clone of the API client for background work (search, downloads).
    pub fn api_client(&self) -> Client {
        self.api.clone()
    }

    /// Queues a write to run off the UI thread, after earlier writes. Returns
    /// false if the writer thread is gone.
    fn background(&self, job: impl FnOnce(&Client) + Send + 'static) -> bool {
        self.writer.enqueue(Box::new(job))
    }

    fn lock_note_cache(&self) -> MutexGuard<'_, HashMap<NoteId, String>> {
        self.note_cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Empties the note body cache and invalidates any running prefetch, atomically
    /// with respect to prefetch inserts (which check the generation under the
    /// cache lock). Returns the new generation.
    fn reset_note_cache(&self) -> u64 {
        let mut cache = self.lock_note_cache();
        let generation = self
            .note_prefetch_generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        cache.clear();
        generation
    }

    /// Warms the note body cache for `notes` on background threads after
    /// `select_project`, up to four at a time, stopping as soon as a newer
    /// `reset_note_cache` bumps the generation. Existing cache entries are
    /// never overwritten.
    fn start_note_prefetch(&self, notes: &[Note], expected: u64) {
        if notes.is_empty() {
            return;
        }
        let ids: Vec<NoteId> = notes.iter().map(|n| n.id).collect();
        let workers = ids.len().min(4);
        let api = self.api.clone();
        let cache = Arc::clone(&self.note_cache);
        let generation = Arc::clone(&self.note_prefetch_generation);
        let spawned = std::thread::Builder::new()
            .name("devspace-note-prefetch".into())
            .spawn(move || {
                let queue = Mutex::new(ids);
                std::thread::scope(|scope| {
                    for _ in 0..workers {
                        let api = &api;
                        let cache = &cache;
                        let generation = &generation;
                        let queue = &queue;
                        scope.spawn(move || loop {
                            if generation.load(Ordering::SeqCst) != expected {
                                return;
                            }
                            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop();
                            let Some(id) = next else {
                                return;
                            };
                            if generation.load(Ordering::SeqCst) != expected {
                                return;
                            }
                            let Ok(fetched) = api.get_note(id) else {
                                continue;
                            };
                            let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
                            if generation.load(Ordering::SeqCst) != expected {
                                return;
                            }
                            cache.entry(id).or_insert(fetched.body);
                        });
                    }
                });
            });
        if spawned.is_err() {
            tracing::warn!("could not start the note prefetch thread; bodies load on open");
        }
    }

    /// Stores a note body in memory immediately and queues the server write
    /// behind the coalescing queue: at most one job per note is pending or
    /// running, and it always sends the latest content.
    fn queue_note_save(&self, id: NoteId, content: &str, updated_at: i64) {
        let scheduled = {
            let mut writes = self.note_writes.lock();
            writes.pending.insert(id, (content.to_owned(), updated_at));
            writes.scheduled.insert(id)
        };
        if !scheduled {
            // A job for this note is already queued or running; it picks up
            // the newer content before it finishes.
            return;
        }
        let writes = self.note_writes.clone();
        let queued = self.background(move |api| loop {
            let next = {
                let mut state = writes.lock();
                match state.pending.remove(&id) {
                    Some(next) => next,
                    None => {
                        state.scheduled.remove(&id);
                        return;
                    }
                }
            };
            let (content, updated_at) = next;
            let _ = api.write_note_body(id, &content, updated_at);
        });
        if !queued {
            self.note_writes.lock().scheduled.remove(&id);
        }
    }

    /// On-disk layout (settings and the download cache).
    pub fn workspace_paths(&self) -> &WorkspacePaths {
        &self.paths
    }

    /// Connects as the account the server token acts as and loads its
    /// workspace. This replaces the old Google sign-in: the token identifies
    /// the account on `devspace-server`.
    pub fn sign_in(&mut self) -> Result<User, String> {
        let account = self.api.me().map_err(|e| e.message)?;
        Ok(self.adopt_account(account))
    }

    /// Applies a fresh sign-in session: the new device token goes onto the
    /// client (this and every cloned client) and the workspace switches to the
    /// session's account.
    pub fn adopt_session(&mut self, session: devspace_api::AuthSession) -> User {
        self.api.set_token(Some(session.token.as_str()));
        self.adopt_account(session.account)
    }

    /// Switches the workspace to the account returned by the server.
    pub fn adopt_account(&mut self, account: devspace_api::Account) -> User {
        let user = User {
            id: account.id,
            google_sub: account.google_sub,
            email: account.email,
            name: account.name,
        };
        self.switch_user(Some(user.clone()));
        user
    }

    /// Leaves the workspace and hides every in-memory row and secret.
    pub fn sign_out(&mut self) {
        self.switch_user(None);
    }

    /// Switches to `user` (or no one) and drops everything that belonged to
    /// the previous account from memory: open note bodies, the unlocked vault,
    /// issue edit queue and selections.
    fn switch_user(&mut self, user: Option<User>) {
        self.current_user = user;
        self.vault_pin = None;
        self.reset_note_cache();
        self.note_writes.lock().pending.clear();
        self.projects.clear();
        self.selected_project = None;
        self.tasks.clear();
        self.notes.clear();
        self.repos.clear();
        self.repo_cache.borrow_mut().clear();
        self.project_folder_path = None;
        self.recent_commits.clear();
        self.unreadable_repos.clear();
        self.commit_links.clear();
        self.issue_links.clear();
        self.dirty.clear();
        self.attachments.clear();
        self.run_commands.clear();
        self.credentials.clear();
        self.new_note_kind = NoteKind::Note;
        if self.current_user.is_some() {
            self.reload_projects();
            if let Some(first) = self.projects.first() {
                self.select_project(first.id);
            }
        }
    }

    pub fn reload_projects(&mut self) {
        self.projects = self.api.list_projects(false).unwrap_or_default();
        let projects = &self.projects;
        self.repo_cache
            .borrow_mut()
            .retain(|id, _| projects.iter().any(|p| p.id == *id));
    }

    pub fn create_project(&mut self, name: &str) {
        let id = ProjectId(new_id());
        let Ok(project) = Project::new(id, name, now()) else {
            return;
        };
        if let Ok(saved) = self.api.create_project(&project) {
            self.reload_projects();
            self.select_project(saved.id);
        }
    }

    pub fn select_project(&mut self, id: ProjectId) {
        // Let queued writes land so this reload sees them.
        self.writer.flush();
        self.selected_project = Some(id);
        // Another machine may have changed a note since it was fetched.
        let generation = self.reset_note_cache();
        // The independent lists are fetched concurrently: one server round
        // trip instead of nine. Note bodies are fetched in the background
        // after the metadata arrives, so opening one is instant.
        let api = self.api.clone();
        let (
            tasks,
            notes,
            repos,
            folder,
            commit_links,
            issue_links,
            attachments,
            run_commands,
            credentials,
        ) = std::thread::scope(|scope| {
            let tasks = scope.spawn(|| api.list_tasks(id));
            let notes = scope.spawn(|| api.list_notes_meta(id));
            let repos = scope.spawn(|| api.list_repos(id));
            let folder = scope.spawn(|| api.project_folder(id));
            let links = scope.spawn(|| api.list_commit_links(id));
            let issues = scope.spawn(|| api.list_issue_links(id));
            let files = scope.spawn(|| api.list_attachments(id));
            let commands = scope.spawn(|| api.list_run_commands(id));
            let creds = scope.spawn(|| api.list_credentials(id));
            (
                joined(tasks).unwrap_or_default(),
                joined(notes).unwrap_or_default(),
                joined(repos).unwrap_or_default(),
                joined(folder).flatten(),
                joined(links).unwrap_or_default(),
                joined(issues).unwrap_or_default(),
                joined(files).unwrap_or_default(),
                joined(commands).unwrap_or_default(),
                joined(creds).unwrap_or_default(),
            )
        });
        self.tasks = tasks;
        self.notes = notes;
        self.repos = repos;
        self.repo_cache.borrow_mut().insert(id, self.repos.clone());
        self.project_folder_path = folder;
        self.commit_links = commit_links;
        self.issue_links = issue_links;
        self.attachments = attachments;
        self.run_commands = run_commands;
        self.credentials = credentials;
        self.reload_recent_commits();
        self.start_note_prefetch(&self.notes, generation);
    }

    /// Makes sure every project in `self.projects` has its repos in
    /// `repo_cache`, fetching only missing ones concurrently (one round trip
    /// for all of them). Failed fetches stay uncached so a later call retries.
    fn fill_repo_cache(&self) {
        let missing: Vec<ProjectId> = {
            let cache = self.repo_cache.borrow();
            self.projects
                .iter()
                .map(|p| p.id)
                .filter(|id| !cache.contains_key(id))
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        let api = self.api.clone();
        let fetched: Vec<(ProjectId, Option<Vec<Repo>>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missing
                .into_iter()
                .map(|id| {
                    let api = api.clone();
                    (id, scope.spawn(move || api.list_repos(id)))
                })
                .collect();
            handles
                .into_iter()
                .map(|(id, handle)| (id, joined(handle)))
                .collect()
        });
        let mut cache = self.repo_cache.borrow_mut();
        for (id, repos) in fetched {
            if let Some(repos) = repos {
                cache.insert(id, repos);
            }
        }
    }

    /// Every active project's linked repos, in sidebar order, each tagged
    /// with its project. Projects already in `repo_cache` are served from
    /// memory; missing ones are fetched concurrently in one round trip. It
    /// does not depend on (or change) the selected project; the global repo
    /// overview uses it.
    pub fn all_project_repos(&self) -> Vec<(ProjectId, String, Repo)> {
        self.fill_repo_cache();
        let cache = self.repo_cache.borrow();
        let mut out = Vec::new();
        for project in &self.projects {
            let Some(repos) = cache.get(&project.id) else {
                continue;
            };
            for repo in repos {
                out.push((project.id, project.name.clone(), repo.clone()));
            }
        }
        out
    }

    fn reload_commit_links(&mut self) {
        let Some(project) = self.selected_project else {
            self.commit_links.clear();
            return;
        };
        self.commit_links = self.api.list_commit_links(project).unwrap_or_default();
    }

    /// Maps commits (identified by `(repo, hash)`) to a task at any depth of
    /// the selected project's tree. Commits already linked to that task are
    /// skipped. Returns how many new links were made, or a message fit for
    /// the UI (e.g. the cross-project rule firing).
    pub fn link_commits(
        &mut self,
        task_id: TaskId,
        commits: &[(RepoId, String)],
        status: CommitLinkStatus,
        note: Option<String>,
    ) -> Result<usize, String> {
        let created_at = now();
        let note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let mut links = Vec::with_capacity(commits.len());
        for (repo_id, hash) in commits {
            let id = CommitLinkId(new_id());
            let mut link = CommitLink::new(id, task_id, *repo_id, hash.clone(), created_at)
                .map_err(|e| e.to_string())?;
            link.status = status;
            link.note = note.clone();
            links.push(link);
        }
        let created = self
            .api
            .insert_commit_links(&links)
            .map_err(|e| e.message)?;
        self.reload_commit_links();
        Ok(created)
    }

    fn reload_attachments(&mut self) {
        let Some(project) = self.selected_project else {
            self.attachments.clear();
            return;
        };
        self.attachments = self.api.list_attachments(project).unwrap_or_default();
    }

    /// Attachments on the project itself (not on a task), oldest first.
    pub fn project_attachments(&self) -> Vec<Attachment> {
        self.attachments
            .iter()
            .filter(|a| a.task_id.is_none())
            .cloned()
            .collect()
    }

    pub fn attachments_for_task(&self, task: TaskId) -> Vec<Attachment> {
        self.attachments
            .iter()
            .filter(|a| a.task_id == Some(task))
            .cloned()
            .collect()
    }

    /// Step one of attaching a file to a task/subtask (or the project when
    /// `task` is `None`): validates the source. Run the returned job (off the
    /// UI thread), then pass the stored attachment to
    /// [`Self::finish_attachment`].
    pub fn prepare_attachment(
        &mut self,
        task: Option<TaskId>,
        source: &std::path::Path,
    ) -> Result<AttachmentJob, String> {
        let project = self.selected_project.ok_or("No project selected")?;
        if let Some(task_id) = task {
            if !self.tasks.iter().any(|t| t.id == task_id) {
                return Err("Task not found in this project".into());
            }
        }
        if !source.is_file() {
            return Err("That is not a file".into());
        }
        let name = source
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .ok_or("File has no name")?;
        Ok(AttachmentJob {
            api: self.api.clone(),
            project,
            task,
            name,
            source: source.to_path_buf(),
        })
    }

    /// Step two: adds the attachment the server stored after the upload.
    pub fn finish_attachment(&mut self, attachment: Attachment) {
        self.attachments.push(attachment);
    }

    /// Where an attachment's local copy is kept, or `None` if its key is not
    /// a plain relative path.
    fn cache_path(&self, attachment: &Attachment) -> Option<PathBuf> {
        attachment_cache_path(&self.paths, attachment)
    }

    /// A local copy of the attachment for viewing, downloaded the first time.
    /// Objects are never rewritten under the same key, so a copy stays valid.
    #[cfg(test)]
    pub fn attachment_path(&self, attachment: &Attachment) -> Option<PathBuf> {
        cached_attachment_path(&self.paths, &self.api, attachment)
    }

    fn remove_cached_copy(&self, attachment: &Attachment) {
        if let Some(path) = self.cache_path(attachment) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Removes an attachment and its stored contents (the server deletes the
    /// object with the row).
    pub fn remove_attachment(&mut self, id: AttachmentId) {
        let Some(attachment) = self.attachments.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        if self.api.delete_attachment(id).is_ok() {
            self.remove_cached_copy(&attachment);
            self.attachments.retain(|a| a.id != id);
        }
    }

    pub fn unlink_commit(&mut self, id: CommitLinkId) {
        if self.api.delete_commit_link(id).is_ok() {
            self.commit_links.retain(|l| l.id != id);
        }
    }

    /// Hashes of the project's links in one repo, for finding which of them a
    /// history rewrite replaced.
    pub fn link_hashes(&self, repo: RepoId) -> Vec<String> {
        let mut hashes: Vec<String> = self
            .commit_links
            .iter()
            .filter(|l| l.repo_id == repo)
            .map(|l| l.hash.clone())
            .collect();
        hashes.sort();
        hashes.dedup();
        hashes
    }

    /// Applies the result of [`devspace_git::find_rewritten`]: links follow
    /// their commit to its new hash; those with no match are flagged Missing.
    /// Returns `(followed, missing)`.
    pub fn apply_rewritten(
        &mut self,
        repo: RepoId,
        rewritten: &[devspace_git::Rewritten],
    ) -> (usize, usize) {
        let (mut followed, mut missing) = (0, 0);
        let ids: Vec<(CommitLinkId, String, CommitLinkStatus, Option<String>)> = self
            .commit_links
            .iter()
            .filter(|l| l.repo_id == repo)
            .map(|l| (l.id, l.hash.clone(), l.status, l.note.clone()))
            .collect();
        for (id, hash, status, note) in ids {
            let Some(r) = rewritten.iter().find(|r| r.old_hash == hash) else {
                continue;
            };
            match &r.found {
                Some((new_hash, patch_id)) => {
                    if self.api.relink_commit(id, new_hash, patch_id).is_ok() {
                        followed += 1;
                        if status == CommitLinkStatus::Missing {
                            let _ = self.api.update_commit_link(
                                id,
                                CommitLinkStatus::Linked,
                                note.as_deref(),
                            );
                        }
                    }
                }
                None => {
                    if status != CommitLinkStatus::Missing {
                        let _ = self.api.update_commit_link(
                            id,
                            CommitLinkStatus::Missing,
                            note.as_deref(),
                        );
                    }
                    missing += 1;
                }
            }
        }
        self.reload_commit_links();
        (followed, missing)
    }

    /// Advances a link's label: Linked -> Needs migration -> Cherry-picked
    /// -> Deployed -> Linked. (Missing is set by rebase detection, and
    /// cycles back to Linked if the user clears it.)
    pub fn cycle_link_status(&mut self, id: CommitLinkId) {
        let Some(link) = self.commit_links.iter_mut().find(|l| l.id == id) else {
            return;
        };
        link.status = match link.status {
            CommitLinkStatus::Linked => CommitLinkStatus::NeedsMigration,
            CommitLinkStatus::NeedsMigration => CommitLinkStatus::CherryPicked,
            CommitLinkStatus::CherryPicked => CommitLinkStatus::Deployed,
            CommitLinkStatus::Deployed | CommitLinkStatus::Missing => CommitLinkStatus::Linked,
        };
        let status = link.status;
        let note = link.note.clone();
        self.background(move |api| {
            let _ = api.update_commit_link(id, status, note.as_deref());
        });
    }

    /// Re-walks every linked repo's history, merged newest-first, for the
    /// dashboard's "recent commits" section. Runs on the calling thread;
    /// with a small page size that's cheap, but the full commit browser
    /// must page this on a background task (CLAUDE.md GPUI guidelines).
    fn reload_recent_commits(&mut self) {
        let page = devspace_git::merged_history(&self.repos, RECENT_COMMITS_LIMIT, None);
        self.unreadable_repos = page
            .unreadable
            .iter()
            .filter_map(|id| self.repos.iter().find(|r| r.id == *id))
            .map(|r| r.name.clone())
            .collect();
        self.recent_commits = page.commits;
    }

    /// Links a git repo to the currently selected project. `name` is
    /// whatever label the user gave it (defaults to the last path
    /// component in the UI); the path itself is never validated as an
    /// actual git repo here — `recent_commits` simply comes back empty if
    /// it isn't one, same as a repo with no commits yet.
    pub fn link_repo(&mut self, path: &str, name: &str) {
        let Some(project_id) = self.selected_project else {
            return;
        };
        let id = RepoId(new_id());
        let Ok(repo) = Repo::new(id, project_id, path, name) else {
            return;
        };
        if self.api.insert_repo(&repo).is_ok() {
            self.select_project(project_id);
        }
    }

    pub fn unlink_repo(&mut self, id: RepoId) {
        if self.api.delete_repo(id).is_ok() {
            self.repos.retain(|r| r.id != id);
            {
                let mut cache = self.repo_cache.borrow_mut();
                for repos in cache.values_mut() {
                    repos.retain(|r| r.id != id);
                }
            }
            if let Some(project) = self.selected_project {
                self.repo_cache
                    .borrow_mut()
                    .insert(project, self.repos.clone());
            }
            self.reload_recent_commits();
            self.reload_commit_links();
            self.reload_issue_links();
        }
    }

    /// Creates a project-level markdown note: stores an empty object and
    /// inserts the db row pointing at it.
    pub fn create_note(&mut self, title: &str) {
        self.create_note_for(None, title);
    }

    /// Creates a markdown note on the project (`task == None`) or on a task
    /// or subtask at any depth. The task must belong to the selected
    /// project. Returns the new note's id.
    pub fn create_note_for(&mut self, task: Option<TaskId>, title: &str) -> Option<NoteId> {
        self.create_note_of_kind(task, title, self.new_note_kind)
    }

    /// Like [`Self::create_note_for`] with an explicit kind (a Todo note, say).
    pub fn create_note_of_kind(
        &mut self,
        task: Option<TaskId>,
        title: &str,
        kind: NoteKind,
    ) -> Option<NoteId> {
        let project_id = self.selected_project?;
        if let Some(task_id) = task {
            if !self.tasks.iter().any(|t| t.id == task_id) {
                return None;
            }
        }
        if !self.projects.iter().any(|p| p.id == project_id) {
            return None;
        }
        let mut note =
            Note::new(NoteId(new_id()), project_id, kind, title, "pending", now()).ok()?;
        note.task_id = task;
        let saved = self.api.create_note(&note, "").ok()?;
        self.lock_note_cache().insert(saved.note.id, saved.body);
        // Newest first, matching how `select_project` orders them.
        self.notes.insert(0, saved.note.clone());
        Some(saved.note.id)
    }

    /// Notes attached to one task or subtask, newest first.
    #[cfg(test)]
    pub fn notes_for_task(&self, task: TaskId) -> Vec<Note> {
        self.notes
            .iter()
            .filter(|n| n.task_id == Some(task))
            .cloned()
            .collect()
    }

    /// Project-level notes only (not those belonging to a task).
    pub fn project_notes(&self) -> Vec<Note> {
        self.notes
            .iter()
            .filter(|n| n.task_id.is_none())
            .cloned()
            .collect()
    }

    pub fn rename_note(&mut self, id: NoteId, title: &str) {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return;
        };
        note.title = title.to_string();
        note.updated_at = now();
        let saved = note.clone();
        self.background(move |api| {
            let _ = api.update_note_meta(&saved);
        });
    }

    pub fn delete_note(&mut self, id: NoteId) {
        if self.api.delete_note(id).is_ok() {
            self.lock_note_cache().remove(&id);
            self.note_writes.lock().pending.remove(&id);
            self.notes.retain(|n| n.id != id);
        }
    }

    pub fn read_note_content(&self, id: NoteId) -> Option<String> {
        let cached = self.lock_note_cache().get(&id).cloned();
        if let Some(content) = cached {
            return Some(content);
        }
        let _ = self.notes.iter().find(|n| n.id == id)?;
        let fetched = self.api.get_note(id).ok()?;
        self.lock_note_cache()
            .entry(id)
            .or_insert_with(|| fetched.body.clone());
        Some(fetched.body)
    }

    pub fn write_note_content(&mut self, id: NoteId, content: &str) {
        let Some(pos) = self.notes.iter().position(|n| n.id == id) else {
            return;
        };
        let updated_at = now();
        self.notes[pos].updated_at = updated_at;
        self.lock_note_cache().insert(id, content.to_owned());
        self.queue_note_save(id, content, updated_at);
        // The body note of a linked task is the issue body: send it.
        let owner = self.notes[pos].task_id;
        if let Some(task) = owner {
            if self.body_note(task) == Some(id) {
                self.mark_dirty(task, |d| d.body = true);
            }
            self.update_task(task, |_| {});
        }
    }

    /// Stores a note's body and updates its row without telling the GitHub
    /// sync (a pull writing the remote body must not send it straight back).
    fn store_note_content(&mut self, id: NoteId, content: &str) -> bool {
        let Some(pos) = self.notes.iter().position(|n| n.id == id) else {
            return false;
        };
        let updated_at = now();
        let Ok(saved) = self.api.write_note_body(id, content, updated_at) else {
            return false;
        };
        self.notes[pos].updated_at = saved.note.updated_at;
        self.notes[pos].file_path = saved.note.file_path.clone();
        self.lock_note_cache().insert(id, content.to_owned());
        // A queued local save of this note would be older than this write.
        self.note_writes.lock().pending.remove(&id);
        true
    }

    pub fn create_task(&mut self, title: &str) {
        let Some(project_id) = self.selected_project else {
            return;
        };
        let id = TaskId(new_id());
        let Ok(task) = Task::new(id, project_id, title, now()) else {
            return;
        };
        if let Ok(saved) = self.api.insert_task(&task) {
            // The task list is ordered by creation time, so the new task goes
            // last; no full project reload is needed.
            self.tasks.push(saved);
        }
    }

    /// Cycles Todo -> In Progress -> Done -> Blocked -> Todo.
    pub fn cycle_task_status(&mut self, id: TaskId) {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let next = match task.status {
            TaskStatus::Todo => TaskStatus::InProgress,
            TaskStatus::InProgress => TaskStatus::Done,
            // Blocked sits after Done so the common Todo -> Done path stays
            // two clicks.
            TaskStatus::Done => TaskStatus::Blocked,
            TaskStatus::Blocked => TaskStatus::Todo,
        };
        task.set_status(next, now());
        let saved = task.clone();
        self.background(move |api| {
            let _ = api.update_task(&saved);
        });
        self.mark_dirty(id, |d| d.status = true);
    }

    /// Cycles Low -> Medium -> High -> Urgent -> Low.
    pub fn cycle_task_priority(&mut self, id: TaskId) {
        let next = |p| match p {
            TaskPriority::Low => TaskPriority::Medium,
            TaskPriority::Medium => TaskPriority::High,
            TaskPriority::High => TaskPriority::Urgent,
            TaskPriority::Urgent => TaskPriority::Low,
        };
        self.update_task(id, |task| task.priority = next(task.priority));
    }

    /// Sets or clears (`None`) a task's due date (unix seconds, UTC midnight).
    pub fn set_task_due(&mut self, id: TaskId, due_at: Option<i64>) {
        self.update_task(id, |task| task.due_at = due_at);
    }

    /// Sets or clears the git branch a task is worked on. Blank clears it.
    pub fn set_task_branch(&mut self, id: TaskId, branch: Option<String>) {
        let branch = branch
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty());
        self.update_task(id, |task| task.branch = branch);
    }

    /// Adds a tag to a task. Returns `Ok(false)` if it already had it
    /// (ignoring case), or a message fit for the UI if the tag is invalid.
    /// Validated locally (same rule as the server) and saved in the
    /// background, so the tag appears at once.
    pub fn add_task_tag(&mut self, id: TaskId, tag: &str) -> Result<bool, String> {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return Err("Task not found".into());
        };
        let added = task.add_tag(tag, now()).map_err(|e| e.to_string())?;
        if added {
            let tags = task.tags.clone();
            let updated_at = task.updated_at;
            self.background(move |api| {
                let _ = api.set_task_tags(id, &tags, updated_at);
            });
            self.mark_dirty(id, |d| d.tags = true);
        }
        Ok(added)
    }

    pub fn remove_task_tag(&mut self, id: TaskId, tag: &str) {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        if !task.remove_tag(tag, now()) {
            return;
        }
        let tags = task.tags.clone();
        let updated_at = task.updated_at;
        self.background(move |api| {
            let _ = api.set_task_tags(id, &tags, updated_at);
        });
        self.mark_dirty(id, |d| d.tags = true);
    }

    /// Every tag used in the selected project with how many tasks carry it,
    /// grouped ignoring case (first spelling wins) and sorted by name — the
    /// options for the project page's tag filter.
    pub fn project_tags(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for tag in self.tasks.iter().flat_map(|t| t.tags.iter()) {
            let lower = tag.to_lowercase();
            match counts
                .iter_mut()
                .find(|(name, _)| name.to_lowercase() == lower)
            {
                Some((_, n)) => *n += 1,
                None => counts.push((tag.clone(), 1)),
            }
        }
        counts.sort_by_key(|(name, _)| name.to_lowercase());
        counts
    }

    fn update_task(&mut self, id: TaskId, change: impl FnOnce(&mut Task)) {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        change(task);
        task.updated_at = now();
        let saved = task.clone();
        self.background(move |api| {
            let _ = api.update_task(&saved);
        });
    }

    pub fn rename_project(&mut self, id: ProjectId, name: &str) {
        let Some(project) = self.projects.iter_mut().find(|p| p.id == id) else {
            return;
        };
        if project.rename(name, now()).is_ok() {
            let saved = project.clone();
            self.background(move |api| {
                let _ = api.update_project(&saved);
            });
        }
    }

    pub fn archive_project(&mut self, id: ProjectId) {
        let Some(project) = self.projects.iter_mut().find(|p| p.id == id) else {
            return;
        };
        project.archive(now());
        let saved = project.clone();
        let _ = self.api.update_project(&saved);
        let was_selected = self.selected_project == Some(id);
        self.reload_projects();
        if was_selected {
            self.selected_project = None;
            self.tasks.clear();
            if let Some(first) = self.projects.first() {
                self.select_project(first.id);
            }
        }
    }

    pub fn rename_task(&mut self, id: TaskId, title: &str) {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let now = now();
        task.title = title.to_string();
        task.updated_at = now;
        let saved = task.clone();
        self.background(move |api| {
            let _ = api.update_task(&saved);
        });
        self.mark_dirty(id, |d| d.title = true);
    }

    pub fn delete_task(&mut self, id: TaskId) {
        let mut doomed = descendants_of(&self.tasks, id);
        doomed.push(id);
        if self.api.delete_task(id).is_ok() {
            // The server cascaded to every descendant (and their commit links,
            // notes and attachment rows) and removed their objects. Only the
            // downloaded copies in the desktop cache are ours to remove.
            for attachment in self
                .attachments
                .iter()
                .filter(|a| a.task_id.is_some_and(|t| doomed.contains(&t)))
            {
                self.remove_cached_copy(attachment);
            }
            // Reload rather than patching in memory.
            self.reset_note_cache();
            if let Some(project) = self.selected_project {
                self.tasks = self.api.list_tasks(project).unwrap_or_default();
                self.notes = self.api.list_notes_meta(project).unwrap_or_default();
            }
            self.reload_commit_links();
            self.reload_issue_links();
            self.dirty
                .retain(|task, _| self.tasks.iter().any(|t| t.id == *task));
            self.reload_attachments();
        }
    }

    /// Creates a task nested under `parent_id` in the currently selected
    /// project. Returns the new task's id so callers can e.g. jump straight
    /// into renaming it.
    pub fn create_subtask(&mut self, parent_id: TaskId, title: &str) -> Option<TaskId> {
        let project_id = self.selected_project?;
        let id = TaskId(new_id());
        let mut task = Task::new(id, project_id, title, now()).ok()?;
        task.parent_id = Some(parent_id);
        match self.api.insert_task(&task) {
            Ok(saved) => {
                self.tasks.push(saved);
                Some(id)
            }
            Err(_) => None,
        }
    }

    /// Where a terminal opened for the selected project should start
    /// (CLAUDE.md: "starting in the project folder"): the chosen project
    /// folder, else the first linked repo's path, else the user's home
    /// directory.
    pub fn terminal_cwd(&self) -> PathBuf {
        self.chosen_folder()
            .or_else(|| self.repos.first().map(|repo| PathBuf::from(&repo.path)))
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| self.paths.root().to_path_buf())
    }

    /// The user's chosen project folder, unless it has since been moved or
    /// deleted (then callers fall back to the first repo).
    fn chosen_folder(&self) -> Option<PathBuf> {
        let path = PathBuf::from(self.project_folder_path.as_deref()?);
        path.is_dir().then_some(path)
    }

    /// Sets (`Some`) or clears (`None`) the selected project's folder.
    pub fn set_project_folder(&mut self, path: Option<&str>) {
        let Some(project) = self.selected_project else {
            return;
        };
        self.project_folder_path = path.map(str::to_string);
        let owned = path.map(str::to_owned);
        self.background(move |api| {
            let _ = api.set_project_folder(project, owned.as_deref());
        });
    }

    // --- hooks for settings.rs / ide.rs / workspace_tools.rs -------------

    /// The folder "Open in IDE" should open: the chosen project folder, else
    /// the first linked repo, or the project's own data folder when none is
    /// linked yet.
    pub fn project_folder(&self) -> Option<PathBuf> {
        let project = self.selected_project?;
        if let Some(folder) = self.chosen_folder() {
            return Some(folder);
        }
        match self.repos.first() {
            Some(repo) => Some(PathBuf::from(&repo.path)),
            None => {
                self.paths.ensure_dirs(Some(project)).ok()?;
                Some(self.paths.project_dir(project))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestServer;
    use std::path::{Path, PathBuf};

    /// State with project "P" selected and a root task "A" plus subtask "B"
    /// under it, all going through an in-process devspace-server.
    fn setup(server: &TestServer) -> (AppState, TaskId, TaskId) {
        let mut state = server.state();
        state.create_project("P");
        state.create_task("A");
        let a = state.tasks[0].id;
        let b = state.create_subtask(a, "B").unwrap();
        (state, a, b)
    }

    fn source_file(server: &TestServer, name: &str, content: &str) -> PathBuf {
        let path = server.root.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn attach(state: &mut AppState, task: TaskId, source: &Path) -> AttachmentId {
        let mut job = state.prepare_attachment(Some(task), source).unwrap();
        let attachment = job.run().unwrap();
        let id = attachment.id;
        state.finish_attachment(attachment);
        id
    }

    #[test]
    fn sign_out_clears_memory_and_sign_in_restores_the_account_workspace() {
        let server = TestServer::new();
        let mut state = AppState::new(server.client.clone(), server.paths.clone());
        assert!(state.current_user.is_none());
        let user = state.sign_in().unwrap();
        assert_eq!(user.email, "test@example.com");
        assert_eq!(state.current_user.as_ref().map(|u| u.id), Some(user.id));
        state.create_project("Ann's project");
        state.create_task("Ann's task");
        let ann_project = state.selected_project.unwrap();

        state.sign_out();
        assert!(state.current_user.is_none());
        assert!(state.projects.is_empty());
        assert!(state.tasks.is_empty());

        let restored = state.sign_in().unwrap();
        assert_eq!(restored.id, user.id);
        assert_eq!(state.selected_project, Some(ann_project));
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.projects[0].name, "Ann's project");
        assert_eq!(state.tasks[0].title, "Ann's task");
    }

    #[test]
    fn attachment_is_uploaded_and_removed_with_its_row() {
        let server = TestServer::new();
        let (mut state, _a, b) = setup(&server);
        let source = source_file(&server, "spec.pdf", "hello");

        let id = attach(&mut state, b, &source);
        std::fs::remove_file(&source).unwrap();
        let attachment = state.attachments_for_task(b).pop().unwrap();
        let cached = state.attachment_path(&attachment).unwrap();
        assert_eq!(std::fs::read_to_string(&cached).unwrap(), "hello");

        state.remove_attachment(id);
        assert!(!cached.exists(), "local copy removed");
        assert!(
            state.attachment_path(&attachment).is_none(),
            "server copy removed too"
        );
        assert!(state.attachments_for_task(b).is_empty());
    }

    #[test]
    fn same_file_name_attached_twice_does_not_collide() {
        let server = TestServer::new();
        let (mut state, _a, b) = setup(&server);
        let one = source_file(&server, "notes.txt", "one");
        attach(&mut state, b, &one);
        attach(&mut state, b, &one);
        let paths: Vec<_> = state
            .attachments_for_task(b)
            .iter()
            .map(|a| a.file_path.clone())
            .collect();
        assert_eq!(paths.len(), 2);
        assert_ne!(paths[0], paths[1]);
    }

    #[test]
    fn a_tampered_key_cannot_escape_the_cache() {
        let server = TestServer::new();
        let (mut state, _a, b) = setup(&server);
        let secret = source_file(&server, "secret.txt", "top secret");
        attach(&mut state, b, &secret);
        let mut evil = state.attachments_for_task(b).pop().unwrap();
        // As if the server returned a hostile object key.
        evil.file_path = "../../secret.txt".into();
        assert!(state.attachment_path(&evil).is_none());
    }

    #[test]
    fn directories_and_missing_files_are_rejected() {
        let server = TestServer::new();
        let (mut state, _a, b) = setup(&server);
        assert!(state.prepare_attachment(Some(b), &server.root).is_err());
        let missing = server.root.join("nope.txt");
        assert!(state.prepare_attachment(Some(b), &missing).is_err());
        assert!(state
            .prepare_attachment(Some(TaskId(9999)), &source_file(&server, "x.txt", "x"))
            .is_err());
    }

    #[test]
    fn notes_attach_to_tasks_at_any_depth_and_stay_out_of_the_project_list() {
        let server = TestServer::new();
        let (mut state, a, b) = setup(&server);
        state.create_note("project note");
        let on_a = state.create_note_for(Some(a), "on A").unwrap();
        let on_b = state.create_note_for(Some(b), "on B").unwrap();

        assert_eq!(state.project_notes().len(), 1);
        assert_eq!(state.notes_for_task(a).len(), 1);
        assert_eq!(state.notes_for_task(a)[0].id, on_a);
        assert_eq!(state.notes_for_task(b)[0].id, on_b);
        // Notes are stored server-side and read back through the API.
        assert_eq!(state.read_note_content(on_b).as_deref(), Some(""));
        // A task that is not in the selected project is refused.
        assert!(state.create_note_for(Some(TaskId(9999)), "ghost").is_none());
    }

    #[test]
    fn project_level_files_are_listed_apart_from_task_files_and_removable() {
        let server = TestServer::new();
        let (mut state, _a, b) = setup(&server);
        let source = source_file(&server, "spec.txt", "hello");
        let on_task = attach(&mut state, b, &source);

        let mut job = state.prepare_attachment(None, &source).unwrap();
        let uploaded = job.run().unwrap();
        let project_file = uploaded.id;
        state.finish_attachment(uploaded);

        let project_files = state.project_attachments();
        assert_eq!(project_files.len(), 1);
        assert_eq!(project_files[0].id, project_file);
        assert_eq!(state.attachments_for_task(b)[0].id, on_task);

        let stored = state.attachment_path(&project_files[0]).unwrap();
        assert!(stored.is_file());
        state.remove_attachment(project_file);
        assert!(state.project_attachments().is_empty());
        assert!(!stored.exists());
        // The task's own file is untouched.
        assert_eq!(state.attachments_for_task(b).len(), 1);
    }

    #[test]
    fn status_cycle_reaches_blocked_and_wraps_back_to_todo() {
        let server = TestServer::new();
        let (mut state, a, _b) = setup(&server);
        let status = |state: &AppState| state.tasks.iter().find(|t| t.id == a).unwrap().status;
        let mut seen = vec![status(&state)];
        for _ in 0..4 {
            state.cycle_task_status(a);
            seen.push(status(&state));
        }
        assert_eq!(
            seen,
            [
                TaskStatus::Todo,
                TaskStatus::InProgress,
                TaskStatus::Done,
                TaskStatus::Blocked,
                TaskStatus::Todo
            ]
        );
        // The change is stored, not just held in memory.
        state.cycle_task_status(a);
        state.cycle_task_status(a);
        state.cycle_task_status(a);
        let project = state.selected_project.unwrap();
        state.select_project(project);
        assert_eq!(status(&state), TaskStatus::Blocked);
    }

    #[test]
    fn new_notes_take_the_selected_kind_and_keep_it_after_a_reload() {
        let server = TestServer::new();
        let (mut state, a, _b) = setup(&server);
        state.new_note_kind = NoteKind::Sql;
        let sql = state.create_note_for(Some(a), "report query").unwrap();
        state.new_note_kind = NoteKind::Script;
        let script = state.create_note_for(Some(a), "deploy").unwrap();

        let kind_of =
            |state: &AppState, id: NoteId| state.notes.iter().find(|n| n.id == id).map(|n| n.kind);
        assert_eq!(kind_of(&state, sql), Some(NoteKind::Sql));
        assert_eq!(kind_of(&state, script), Some(NoteKind::Script));

        let project = state.selected_project.unwrap();
        state.select_project(project);
        assert_eq!(kind_of(&state, sql), Some(NoteKind::Sql));
        assert_eq!(kind_of(&state, script), Some(NoteKind::Script));
    }

    #[test]
    fn todo_notes_keep_their_kind() {
        let server = TestServer::new();
        let (mut state, a, _b) = setup(&server);
        let todo = state
            .create_note_of_kind(Some(a), "Release", NoteKind::Todo)
            .unwrap();
        state.write_note_content(todo, "- [ ] one\n- [x] two\n");

        // The kind and body survive a reload.
        let project = state.selected_project.unwrap();
        state.select_project(project);
        let kind = state.notes.iter().find(|n| n.id == todo).map(|n| n.kind);
        assert_eq!(kind, Some(NoteKind::Todo));
        assert_eq!(
            state.read_note_content(todo).as_deref(),
            Some("- [ ] one\n- [x] two\n")
        );

        state.delete_note(todo);
        assert!(state.notes.iter().all(|n| n.id != todo));
    }

    #[test]
    fn rapid_note_writes_persist_only_the_latest_content() {
        let server = TestServer::new();
        let (mut state, _a, _b) = setup(&server);
        let note = state.create_note_for(None, "draft").unwrap();
        for i in 0..40 {
            state.write_note_content(note, &format!("version {i}"));
        }
        assert_eq!(
            state.read_note_content(note).as_deref(),
            Some("version 39"),
            "memory updates immediately"
        );
        let project = state.selected_project.unwrap();
        state.select_project(project);
        assert_eq!(
            state.read_note_content(note).as_deref(),
            Some("version 39"),
            "queued saves are flushed before the reload"
        );
        assert_eq!(
            server.client.get_note(note).unwrap().body,
            "version 39",
            "server has the latest body"
        );
    }

    #[test]
    fn repo_lookups_are_cached_and_follow_link_and_unlink() {
        let server = TestServer::new();
        let (mut state, _a, _b) = setup(&server);
        assert!(state.all_project_repos().is_empty());
        state.link_repo("/tmp/one", "one");
        let project = state.selected_project.unwrap();
        let repos = state.all_project_repos();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].0, project);
        assert_eq!(repos[0].2.name, "one");
        let timesheet = state.timesheet_projects();
        assert_eq!(timesheet.len(), 1);
        assert_eq!(timesheet[0].repos[0].name, "one");

        let id = state.repos[0].id;
        state.unlink_repo(id);
        assert!(state.all_project_repos().is_empty());
        assert!(state.timesheet_projects().is_empty());
    }

    #[test]
    fn priority_due_date_and_branch_persist_and_can_be_cleared() {
        let server = TestServer::new();
        let (mut state, _a, b) = setup(&server);
        let project = state.selected_project.unwrap();
        let reload = |state: &mut AppState| {
            state.select_project(project);
            state.tasks.iter().find(|t| t.id == b).cloned().unwrap()
        };

        state.cycle_task_priority(b);
        state.set_task_due(b, Some(1_793_318_400));
        state.set_task_branch(b, Some("  feature/login  ".into()));
        let task = reload(&mut state);
        assert_eq!(task.priority, TaskPriority::High, "Medium -> High");
        assert_eq!(task.due_at, Some(1_793_318_400));
        assert_eq!(task.branch.as_deref(), Some("feature/login"), "trimmed");

        state.set_task_due(b, None);
        state.set_task_branch(b, Some("   ".into()));
        let task = reload(&mut state);
        assert_eq!(task.due_at, None);
        assert_eq!(task.branch, None, "blank branch clears it");

        for _ in 0..3 {
            state.cycle_task_priority(b);
        }
        assert_eq!(
            reload(&mut state).priority,
            TaskPriority::Medium,
            "full cycle"
        );
    }

    #[test]
    fn tags_persist_across_a_reload_and_feed_the_project_tag_list() {
        let server = TestServer::new();
        let (mut state, a, b) = setup(&server);
        assert_eq!(state.add_task_tag(a, " Backend "), Ok(true));
        assert_eq!(state.add_task_tag(a, "BACKEND"), Ok(false));
        assert_eq!(state.add_task_tag(b, "backend"), Ok(true));
        assert_eq!(state.add_task_tag(b, "ui"), Ok(true));
        assert!(state.add_task_tag(b, "a,b").is_err());
        assert!(state.add_task_tag(TaskId(9999), "x").is_err());

        // Counts group ignoring case and the first spelling is shown.
        assert_eq!(
            state.project_tags(),
            vec![("Backend".to_string(), 2), ("ui".to_string(), 1)]
        );

        // A reload through the API sees the same tags.
        let project = state.selected_project.unwrap();
        state.select_project(project);
        let tags_of = |s: &AppState, id| s.tasks.iter().find(|t| t.id == id).unwrap().tags.clone();
        assert_eq!(tags_of(&state, a), vec!["Backend".to_string()]);
        assert_eq!(
            tags_of(&state, b),
            vec!["backend".to_string(), "ui".to_string()]
        );

        state.remove_task_tag(b, "BACKEND");
        assert_eq!(tags_of(&state, b), vec!["ui".to_string()]);
        state.select_project(project);
        assert_eq!(
            tags_of(&state, b),
            vec!["ui".to_string()],
            "removal persisted"
        );
        assert_eq!(state.project_tags().len(), 2);
    }

    #[test]
    fn deleting_a_task_removes_its_and_its_subtasks_files() {
        let server = TestServer::new();
        let (mut state, a, b) = setup(&server);
        let note = state.create_note_for(Some(b), "deep note").unwrap();
        let source = source_file(&server, "spec.pdf", "pdf");
        let id = attach(&mut state, b, &source);
        let attachment = state
            .attachments
            .iter()
            .find(|x| x.id == id)
            .cloned()
            .unwrap();
        let stored = state.attachment_path(&attachment).unwrap();
        assert!(stored.exists());

        // Delete the *parent*: the subtask's files must go too.
        state.delete_task(a);

        // The note is gone (no cached or stored body) and the attachment no
        // longer resolves locally or on the server.
        assert!(state.notes.is_empty());
        assert!(state.read_note_content(note).is_none());
        assert!(!stored.exists(), "subtask attachment file removed");
        assert!(state.attachment_path(&attachment).is_none());
        assert!(state.attachments.is_empty());
        assert!(state.tasks.is_empty());
        assert!(source.exists(), "originals are never touched");
    }
}
