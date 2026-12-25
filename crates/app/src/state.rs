//! App-wide state: the database connection and current selection. Lives in a
//! GPUI entity so views update via `cx.notify()` rather than holding state
//! themselves (CLAUDE.md GPUI guidelines).

use devspace_core::{
    descendants_of, sanitize_file_name, Attachment, AttachmentId, CommitLink, CommitLinkId,
    CommitLinkStatus, IssueLink, Note, NoteId, NoteKind, Project, ProjectId, Repo, RepoId, Task,
    TaskId, TaskPriority, TaskStatus,
};
use devspace_storage::{
    new_id, object_key, AttachmentRepo, CommitLinkRepo, Connection, NoteRepo, ObjectStore,
    ProjectFolderRepo, ProjectRepo, RepoRepo, Storage, TaskRepo, User, UserRepo, WorkspacePaths,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

mod credentials; // credentials vault helpers (state/credentials.rs)
mod issues; // GitHub issue links and sync bookkeeping (state/issues.rs)
mod run_commands; // run-command helpers (state/run_commands.rs)
mod timesheet; // timesheet helpers (state/timesheet.rs)
pub use issues::Dirty;
use std::time::{SystemTime, UNIX_EPOCH};
pub use timesheet::TimesheetProject;

/// How many commits the dashboard's "recent commits" section shows. Paged
/// rather than loading full history (CLAUDE.md performance rule).
const RECENT_COMMITS_LIMIT: usize = 5;

/// A prepared attachment: the row to insert and the file to upload. Splitting
/// preparation from execution lets the (possibly large) upload run on a
/// background task instead of the UI thread (CLAUDE.md GPUI guidelines).
pub struct AttachmentJob {
    attachment: Attachment,
    source: std::path::PathBuf,
    size: u64,
    objects: Arc<dyn ObjectStore>,
}

impl AttachmentJob {
    /// Streams the file into object storage.
    pub fn run(&mut self) -> Result<(), String> {
        let mut file = std::fs::File::open(&self.source).map_err(|e| e.to_string())?;
        self.size = file.metadata().map_err(|e| e.to_string())?.len();
        self.objects
            .put(&self.attachment.file_path, &mut file, self.size)
            .map_err(|e| e.to_string())
    }

    pub fn name(&self) -> &str {
        &self.attachment.name
    }
}

pub struct AppState {
    conn: Connection,
    paths: WorkspacePaths,
    /// Note bodies and attachment contents.
    objects: Arc<dyn ObjectStore>,
    /// Note bodies already fetched, so drawing a page does not download them
    /// again. Cleared when a project is (re)selected.
    note_cache: RefCell<HashMap<NoteId, String>>,
    /// How background tasks open their own connection; unset in tests.
    pub storage: Option<Storage>,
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
    pub issue_links: Vec<IssueLink>,
    /// Linked tasks edited here and not yet sent to GitHub (see `issues.rs`).
    dirty: std::collections::HashMap<TaskId, Dirty>,
    /// Attachments of the selected project (project-level and per-task).
    pub attachments: Vec<Attachment>,
    /// Saved run commands of the selected project (`state/run_commands.rs`).
    pub run_commands: Vec<devspace_core::RunCommand>,
    /// Credential metadata of the selected project (no secret data); see
    /// `state/credentials.rs`.
    pub credentials: Vec<devspace_core::CredentialMeta>,
    /// Set once the PIN is entered; kept until the app closes.
    vault: Option<devspace_storage::Vault>,
    /// Kind given to the next note created from the UI; the "new note" rows
    /// show it as a chip that cycles it.
    pub new_note_kind: NoteKind,
    /// The Google account whose data is loaded; `None` shows the sign-in
    /// screen and the connection refuses every repository call.
    pub current_user: Option<User>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Where an attachment's local copy is kept, or `None` if its key is not a
/// plain relative path.
fn attachment_cache_path(
    paths: &WorkspacePaths,
    attachment: &Attachment,
) -> Option<std::path::PathBuf> {
    devspace_core::is_safe_relative_path(&attachment.file_path)
        .then(|| paths.root().join("cache").join(&attachment.file_path))
}

/// Downloads an attachment into the local cache when it is not there yet.
/// Free function so preview loading can run on the background executor.
pub fn cached_attachment_path(
    paths: &WorkspacePaths,
    objects: &dyn ObjectStore,
    attachment: &Attachment,
) -> Option<std::path::PathBuf> {
    let path = attachment_cache_path(paths, attachment)?;
    if path.is_file() {
        return Some(path);
    }
    std::fs::create_dir_all(path.parent()?).ok()?;
    let partial = path.with_extension("partial");
    let fetched = objects
        .get(&attachment.file_path)
        .ok()
        .and_then(|mut from| {
            let mut to = std::fs::File::create(&partial).ok()?;
            std::io::copy(&mut from, &mut to).ok()
        });
    if fetched.is_none() || std::fs::rename(&partial, &path).is_err() {
        let _ = std::fs::remove_file(&partial);
        return None;
    }
    Some(path)
}

impl AppState {
    pub fn new(conn: Connection, paths: WorkspacePaths, objects: Arc<dyn ObjectStore>) -> Self {
        let mut state = Self {
            conn,
            paths,
            objects,
            note_cache: RefCell::new(HashMap::new()),
            storage: None,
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
            vault: None,
            new_note_kind: NoteKind::Note,
            current_user: None,
        };
        state.reload_projects();
        if let Some(first) = state.projects.first() {
            state.select_project(first.id);
        }
        state
    }

    /// On-disk layout (settings and the download cache).
    pub fn workspace_paths(&self) -> &WorkspacePaths {
        &self.paths
    }

    /// The signed-in account's database id, for background connections.
    pub fn user_id(&self) -> Option<i64> {
        self.current_user.as_ref().map(|u| u.id)
    }

    /// Signs back in as the account remembered on this computer, if it still
    /// exists. Returns the account when the session was restored.
    pub fn restore_session(&mut self, google_sub: &str) -> Option<User> {
        let user = UserRepo::find_by_google_sub(&self.conn, google_sub)
            .ok()
            .flatten()?;
        self.switch_user(Some(user.clone()));
        Some(user)
    }

    /// Creates or updates the Google account and switches the workspace to
    /// its data. Only call after Google has verified the identity.
    pub fn sign_in_google(
        &mut self,
        google_sub: &str,
        email: &str,
        name: &str,
        now: i64,
    ) -> Result<User, String> {
        self.conn.set_user(None);
        let user = UserRepo::find_or_create(&self.conn, google_sub, email, name, now)
            .map_err(|e| e.to_string())?;
        self.switch_user(Some(user.clone()));
        Ok(user)
    }

    /// Leaves the workspace and hides every in-memory row and secret.
    pub fn sign_out(&mut self) {
        self.switch_user(None);
    }

    /// Points the connection at `user` (or no one) and drops everything that
    /// belonged to the previous account from memory: open note bodies, the
    /// unlocked vault, issue edit queue and selections.
    fn switch_user(&mut self, user: Option<User>) {
        self.conn.set_user(user.as_ref().map(|u| u.id));
        self.current_user = user;
        self.vault = None;
        self.note_cache.borrow_mut().clear();
        self.projects.clear();
        self.selected_project = None;
        self.tasks.clear();
        self.notes.clear();
        self.repos.clear();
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
        self.projects = ProjectRepo::list(&self.conn, false).unwrap_or_default();
    }

    pub fn create_project(&mut self, name: &str) {
        let id = ProjectId(new_id());
        let Ok(project) = Project::new(id, name, now()) else {
            return;
        };
        if ProjectRepo::insert(&self.conn, &project).is_ok() {
            self.reload_projects();
            self.select_project(project.id);
        }
    }

    pub fn select_project(&mut self, id: ProjectId) {
        self.selected_project = Some(id);
        // Another machine may have changed a note since it was fetched.
        self.note_cache.borrow_mut().clear();
        self.tasks = TaskRepo::list_for_project(&self.conn, id).unwrap_or_default();
        self.notes = NoteRepo::list_for_project(&self.conn, id).unwrap_or_default();
        self.repos = RepoRepo::list_for_project(&self.conn, id).unwrap_or_default();
        self.project_folder_path = ProjectFolderRepo::get(&self.conn, id).unwrap_or_default();
        self.reload_recent_commits();
        self.reload_commit_links();
        self.reload_issue_links();
        self.reload_attachments();
        self.reload_run_commands();
        self.reload_credentials();
    }

    /// Every active project's linked repos, in sidebar order, each tagged
    /// with its project. Read straight from the database, so it does not
    /// depend on (or change) the selected project; the global repo overview
    /// uses it.
    pub fn all_project_repos(&self) -> Vec<(ProjectId, String, Repo)> {
        self.projects
            .iter()
            .flat_map(|p| {
                RepoRepo::list_for_project(&self.conn, p.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|repo| (p.id, p.name.clone(), repo))
            })
            .collect()
    }

    fn reload_commit_links(&mut self) {
        let Some(project) = self.selected_project else {
            self.commit_links.clear();
            return;
        };
        self.commit_links =
            CommitLinkRepo::list_for_project(&self.conn, project).unwrap_or_default();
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
        let created =
            CommitLinkRepo::insert_skipping_existing(&self.conn, &links).map_err(|e| e.to_string());
        self.reload_commit_links();
        created
    }

    fn reload_attachments(&mut self) {
        let Some(project) = self.selected_project else {
            self.attachments.clear();
            return;
        };
        self.attachments =
            AttachmentRepo::list_for_project(&self.conn, project).unwrap_or_default();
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
    /// `task` is `None`): validates the source and allocates the object key.
    /// Run the returned job (off the UI thread), then pass it to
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
        let project_name = self
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| p.name.clone())
            .ok_or("Project not found")?;
        let key = object_key(&project_name, "attachments", &sanitize_file_name(&name));
        let mut attachment =
            Attachment::new(AttachmentId(new_id()), project, name, key, false, now())
                .map_err(|e| e.to_string())?;
        attachment.task_id = task;
        Ok(AttachmentJob {
            attachment,
            source: source.to_path_buf(),
            size: 0,
            objects: self.objects.clone(),
        })
    }

    /// Step two: records the attachment once its contents are stored. If the
    /// row can't be saved, the object is removed again.
    pub fn finish_attachment(&mut self, job: AttachmentJob) -> Result<(), String> {
        match AttachmentRepo::insert(&self.conn, &job.attachment, job.size) {
            Ok(()) => {
                self.attachments.push(job.attachment);
                Ok(())
            }
            Err(e) => {
                let _ = job.objects.delete(&job.attachment.file_path);
                Err(e.to_string())
            }
        }
    }

    /// Where an attachment's local copy is kept, or `None` if its key is not
    /// a plain relative path.
    fn cache_path(&self, attachment: &Attachment) -> Option<std::path::PathBuf> {
        devspace_core::is_safe_relative_path(&attachment.file_path)
            .then(|| self.paths.root().join("cache").join(&attachment.file_path))
    }

    /// A local copy of the attachment for viewing, downloaded the first time.
    /// Objects are never rewritten under the same key, so a copy stays valid.
    #[cfg(test)]
    pub fn attachment_path(&self, attachment: &Attachment) -> Option<std::path::PathBuf> {
        cached_attachment_path(&self.paths, self.objects.as_ref(), attachment)
    }

    /// The object store, for background preview work outside the UI thread.
    pub fn object_store(&self) -> Arc<dyn ObjectStore> {
        self.objects.clone()
    }

    fn remove_contents(&self, attachment: &Attachment) {
        let _ = self.objects.delete(&attachment.file_path);
        if let Some(path) = self.cache_path(attachment) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Removes an attachment and its stored contents.
    pub fn remove_attachment(&mut self, id: AttachmentId) {
        let Some(attachment) = self.attachments.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        if AttachmentRepo::delete(&self.conn, id).is_ok() {
            self.remove_contents(&attachment);
            self.attachments.retain(|a| a.id != id);
        }
    }

    /// Deletes the objects that belong to `tasks` (attachments and note
    /// bodies). The database cascades their rows when a task is deleted but
    /// knows nothing about the objects, which would otherwise be orphaned.
    fn remove_task_files(&self, tasks: &[TaskId]) {
        for attachment in self
            .attachments
            .iter()
            .filter(|a| a.task_id.is_some_and(|t| tasks.contains(&t)))
        {
            self.remove_contents(attachment);
        }
        for note in self
            .notes
            .iter()
            .filter(|n| n.task_id.is_some_and(|t| tasks.contains(&t)))
        {
            let _ = self.objects.delete(&note.file_path);
        }
    }

    pub fn unlink_commit(&mut self, id: CommitLinkId) {
        if CommitLinkRepo::delete(&self.conn, id).is_ok() {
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
                    if CommitLinkRepo::relink(&self.conn, id, new_hash, patch_id).is_ok() {
                        followed += 1;
                        if status == CommitLinkStatus::Missing {
                            let _ = CommitLinkRepo::update_status_and_note(
                                &self.conn,
                                id,
                                CommitLinkStatus::Linked,
                                note.as_deref(),
                            );
                        }
                    }
                }
                None => {
                    if status != CommitLinkStatus::Missing {
                        let _ = CommitLinkRepo::update_status_and_note(
                            &self.conn,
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
        let _ = CommitLinkRepo::update_status_and_note(
            &self.conn,
            link.id,
            link.status,
            link.note.as_deref(),
        );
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
        if RepoRepo::insert(&self.conn, &repo).is_ok() {
            self.select_project(project_id);
        }
    }

    pub fn unlink_repo(&mut self, id: RepoId) {
        if RepoRepo::delete(&self.conn, id).is_ok() {
            self.repos.retain(|r| r.id != id);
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
        let project_name = self
            .projects
            .iter()
            .find(|p| p.id == project_id)?
            .name
            .clone();
        let id = NoteId(new_id());
        let key = object_key(&project_name, "notes", "note.md");
        let mut note = Note::new(id, project_id, kind, title, &key, now()).ok()?;
        note.task_id = task;
        self.objects.put(&key, &mut std::io::empty(), 0).ok()?;
        if NoteRepo::insert(&self.conn, &note).is_err() {
            let _ = self.objects.delete(&key);
            return None;
        }
        self.note_cache.borrow_mut().insert(id, String::new());
        // Newest first, matching how `select_project` orders them.
        self.notes.insert(0, note);
        Some(id)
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
        let _ = NoteRepo::update(&self.conn, note);
    }

    pub fn delete_note(&mut self, id: NoteId) {
        let Some(key) = self
            .notes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.file_path.clone())
        else {
            return;
        };
        if NoteRepo::delete(&self.conn, id).is_ok() {
            let _ = self.objects.delete(&key);
            self.note_cache.borrow_mut().remove(&id);
            self.notes.retain(|n| n.id != id);
        }
    }

    pub fn read_note_content(&self, id: NoteId) -> Option<String> {
        if let Some(content) = self.note_cache.borrow().get(&id) {
            return Some(content.clone());
        }
        let note = self.notes.iter().find(|n| n.id == id)?;
        let mut content = String::new();
        std::io::Read::read_to_string(&mut self.objects.get(&note.file_path).ok()?, &mut content)
            .ok()?;
        self.note_cache.borrow_mut().insert(id, content.clone());
        Some(content)
    }

    pub fn write_note_content(&mut self, id: NoteId, content: &str) {
        if !self.store_note_content(id, content) {
            return;
        }
        // The body note of a linked task is the issue body: send it.
        let owner = self
            .notes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.task_id);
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
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        let stored = self.objects.put(
            &note.file_path,
            &mut content.as_bytes(),
            content.len() as u64,
        );
        if stored.is_err() {
            return false;
        }
        note.updated_at = now();
        let _ = NoteRepo::update(&self.conn, note);
        self.note_cache.borrow_mut().insert(id, content.to_owned());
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
        if TaskRepo::insert(&self.conn, &task).is_ok() {
            self.select_project(project_id);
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
        let _ = TaskRepo::update(&self.conn, task);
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
    pub fn add_task_tag(&mut self, id: TaskId, tag: &str) -> Result<bool, String> {
        if !self.tasks.iter().any(|t| t.id == id) {
            return Err("Task not found".into());
        }
        let added = TaskRepo::add_tag(&self.conn, id, tag).map_err(|e| e.to_string())?;
        if added {
            // The repository already validated the tag; mirror it in memory.
            if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                let _ = task.add_tag(tag, now());
            }
            self.mark_dirty(id, |d| d.tags = true);
        }
        Ok(added)
    }

    pub fn remove_task_tag(&mut self, id: TaskId, tag: &str) {
        if TaskRepo::remove_tag(&self.conn, id, tag).is_ok() {
            if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id) {
                task.remove_tag(tag, now());
            }
            self.mark_dirty(id, |d| d.tags = true);
        }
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
        let _ = TaskRepo::update(&self.conn, task);
    }

    pub fn rename_project(&mut self, id: ProjectId, name: &str) {
        let Some(project) = self.projects.iter_mut().find(|p| p.id == id) else {
            return;
        };
        if project.rename(name, now()).is_ok() {
            let _ = ProjectRepo::update(&self.conn, project);
        }
    }

    pub fn archive_project(&mut self, id: ProjectId) {
        let Some(project) = self.projects.iter_mut().find(|p| p.id == id) else {
            return;
        };
        project.archive(now());
        let _ = ProjectRepo::update(&self.conn, project);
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
        let _ = TaskRepo::update(&self.conn, task);
        self.mark_dirty(id, |d| d.title = true);
    }

    pub fn delete_task(&mut self, id: TaskId) {
        let mut doomed = descendants_of(&self.tasks, id);
        doomed.push(id);
        if TaskRepo::delete(&self.conn, id).is_ok() {
            // The database cascades to every descendant (and their commit
            // links, notes and attachment rows). Remove the files those rows
            // pointed at, then reload rather than patching in memory.
            self.remove_task_files(&doomed);
            if let Some(project) = self.selected_project {
                self.tasks = TaskRepo::list_for_project(&self.conn, project).unwrap_or_default();
                self.notes = NoteRepo::list_for_project(&self.conn, project).unwrap_or_default();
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
        if TaskRepo::insert(&self.conn, &task).is_ok() {
            self.select_project(project_id);
            Some(id)
        } else {
            None
        }
    }

    /// Where a terminal opened for the selected project should start
    /// (CLAUDE.md: "starting in the project folder"): the chosen project
    /// folder, else the first linked repo's path, else the user's home
    /// directory.
    pub fn terminal_cwd(&self) -> std::path::PathBuf {
        self.chosen_folder()
            .or_else(|| {
                self.repos
                    .first()
                    .map(|repo| std::path::PathBuf::from(&repo.path))
            })
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| self.paths.root().to_path_buf())
    }

    /// The user's chosen project folder, unless it has since been moved or
    /// deleted (then callers fall back to the first repo).
    fn chosen_folder(&self) -> Option<std::path::PathBuf> {
        let path = std::path::PathBuf::from(self.project_folder_path.as_deref()?);
        path.is_dir().then_some(path)
    }

    /// Sets (`Some`) or clears (`None`) the selected project's folder.
    pub fn set_project_folder(&mut self, path: Option<&str>) {
        let Some(project) = self.selected_project else {
            return;
        };
        let saved = match path {
            Some(path) => ProjectFolderRepo::set(&self.conn, project, path),
            None => ProjectFolderRepo::clear(&self.conn, project),
        };
        if saved.is_ok() {
            self.project_folder_path = path.map(str::to_string);
        }
    }

    // --- hooks for settings.rs / ide.rs / workspace_tools.rs -------------

    /// The folder "Open in IDE" should open: the chosen project folder, else
    /// the first linked repo, or the project's own data folder when none is
    /// linked yet.
    pub fn project_folder(&self) -> Option<std::path::PathBuf> {
        let project = self.selected_project?;
        if let Some(folder) = self.chosen_folder() {
            return Some(folder);
        }
        match self.repos.first() {
            Some(repo) => Some(std::path::PathBuf::from(&repo.path)),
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
    use devspace_storage::scratch_connection;
    use std::path::{Path, PathBuf};

    /// A scratch workspace under the OS temp dir, removed on drop. (No
    /// `tempfile` dependency in this crate; this is all the tests need.)
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "devspace-state-test-{}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// State with project "P" selected and a root task "A" plus subtask "B"
    /// under it, with its data under a scratch directory.
    fn setup(scratch: &Scratch) -> (AppState, TaskId, TaskId) {
        let conn = scratch_connection();
        let mut state = AppState::new(
            conn,
            WorkspacePaths::new(scratch.path().join("data")),
            std::sync::Arc::new(devspace_storage::MemoryObjectStore::default()),
        );
        state.create_project("P");
        state.create_task("A");
        let a = state.tasks[0].id;
        let b = state.create_subtask(a, "B").unwrap();
        (state, a, b)
    }

    fn source_file(scratch: &Scratch, name: &str, content: &str) -> PathBuf {
        let path = scratch.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn attach(state: &mut AppState, task: TaskId, source: &Path) -> AttachmentId {
        let mut job = state.prepare_attachment(Some(task), source).unwrap();
        job.run().unwrap();
        let id = job.attachment.id;
        state.finish_attachment(job).unwrap();
        id
    }

    #[test]
    fn each_google_account_gets_its_own_workspace() {
        let scratch = Scratch::new();
        let conn = scratch_connection();
        let paths = WorkspacePaths::new(scratch.path().join("data"));
        let objects = std::sync::Arc::new(devspace_storage::MemoryObjectStore::default());
        let mut state = AppState::new(conn, paths, objects);
        let ann = state
            .sign_in_google("google-ann", "ann@example.com", "Ann", 1)
            .unwrap();
        state.create_project("Ann's project");
        state.create_task("Ann's task");
        let ann_project = state.selected_project.unwrap();

        state.sign_out();
        assert!(state.current_user.is_none());
        assert!(state.projects.is_empty());
        assert!(state.tasks.is_empty());
        let bob = state
            .sign_in_google("google-bob", "bob@example.com", "Bob", 2)
            .unwrap();
        assert_ne!(ann.id, bob.id);
        assert!(state.projects.is_empty(), "Bob starts empty");
        state.create_project("Bob's project");
        let bob_project = state.selected_project.unwrap();
        assert_ne!(ann_project, bob_project);

        state.sign_out();
        let restored = state.restore_session("google-ann").unwrap();
        assert_eq!(restored.id, ann.id);
        assert_eq!(state.selected_project, Some(ann_project));
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.projects[0].name, "Ann's project");
        assert_eq!(state.tasks[0].title, "Ann's task");
    }

    #[test]
    fn attachment_is_uploaded_and_removed_with_its_row() {
        let scratch = Scratch::new();
        let (mut state, _a, b) = setup(&scratch);
        let source = source_file(&scratch, "spec.pdf", "hello");

        let id = attach(&mut state, b, &source);
        std::fs::remove_file(&source).unwrap();
        let attachment = state.attachments_for_task(b).pop().unwrap();
        let cached = state.attachment_path(&attachment).unwrap();
        assert_eq!(std::fs::read_to_string(&cached).unwrap(), "hello");

        state.remove_attachment(id);
        assert!(!cached.exists(), "local copy removed");
        assert!(state.objects.get(&attachment.file_path).is_err());
        assert!(state.attachments_for_task(b).is_empty());
    }

    #[test]
    fn same_file_name_attached_twice_does_not_collide() {
        let scratch = Scratch::new();
        let (mut state, _a, b) = setup(&scratch);
        let one = source_file(&scratch, "notes.txt", "one");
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
        let scratch = Scratch::new();
        let (mut state, _a, b) = setup(&scratch);
        let secret = source_file(&scratch, "secret.txt", "top secret");
        attach(&mut state, b, &secret);
        let mut evil = state.attachments_for_task(b).pop().unwrap();
        // As if the db row had been edited by hand.
        evil.file_path = "../../secret.txt".into();
        assert!(state.attachment_path(&evil).is_none());
    }

    #[test]
    fn directories_and_missing_files_are_rejected() {
        let scratch = Scratch::new();
        let (mut state, _a, b) = setup(&scratch);
        assert!(state.prepare_attachment(Some(b), scratch.path()).is_err());
        let missing = scratch.path().join("nope.txt");
        assert!(state.prepare_attachment(Some(b), &missing).is_err());
        assert!(state
            .prepare_attachment(Some(TaskId(9999)), &source_file(&scratch, "x.txt", "x"))
            .is_err());
    }

    #[test]
    fn notes_attach_to_tasks_at_any_depth_and_stay_out_of_the_project_list() {
        let scratch = Scratch::new();
        let (mut state, a, b) = setup(&scratch);
        state.create_note("project note");
        let on_a = state.create_note_for(Some(a), "on A").unwrap();
        let on_b = state.create_note_for(Some(b), "on B").unwrap();

        assert_eq!(state.project_notes().len(), 1);
        assert_eq!(state.notes_for_task(a).len(), 1);
        assert_eq!(state.notes_for_task(a)[0].id, on_a);
        assert_eq!(state.notes_for_task(b)[0].id, on_b);
        // Notes are real files the editor can read back.
        assert_eq!(state.read_note_content(on_b).as_deref(), Some(""));
        // A task that is not in the selected project is refused.
        assert!(state.create_note_for(Some(TaskId(9999)), "ghost").is_none());
    }

    #[test]
    fn project_level_files_are_listed_apart_from_task_files_and_removable() {
        let scratch = Scratch::new();
        let (mut state, _a, b) = setup(&scratch);
        let source = source_file(&scratch, "spec.txt", "hello");
        let on_task = attach(&mut state, b, &source);

        let mut job = state.prepare_attachment(None, &source).unwrap();
        job.run().unwrap();
        let project_file = job.attachment.id;
        state.finish_attachment(job).unwrap();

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
        let scratch = Scratch::new();
        let (mut state, a, _b) = setup(&scratch);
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
        let scratch = Scratch::new();
        let (mut state, a, _b) = setup(&scratch);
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
        let scratch = Scratch::new();
        let (mut state, a, _b) = setup(&scratch);
        let todo = state
            .create_note_of_kind(Some(a), "Release", NoteKind::Todo)
            .unwrap();
        state.write_note_content(todo, "- [ ] one\n- [x] two\n");

        // The kind survives a reload.
        let project = state.selected_project.unwrap();
        state.select_project(project);
        let kind = state.notes.iter().find(|n| n.id == todo).map(|n| n.kind);
        assert_eq!(kind, Some(NoteKind::Todo));

        state.delete_note(todo);
        assert!(state.notes.iter().all(|n| n.id != todo));
    }

    #[test]
    fn priority_due_date_and_branch_persist_and_can_be_cleared() {
        let scratch = Scratch::new();
        let (mut state, _a, b) = setup(&scratch);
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
        let scratch = Scratch::new();
        let (mut state, a, b) = setup(&scratch);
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

        // A reload from the database sees the same tags.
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
        let scratch = Scratch::new();
        let (mut state, a, b) = setup(&scratch);
        let note = state.create_note_for(Some(b), "deep note").unwrap();
        let note_key = state
            .notes
            .iter()
            .find(|n| n.id == note)
            .unwrap()
            .file_path
            .clone();
        let source = source_file(&scratch, "spec.pdf", "pdf");
        let id = attach(&mut state, b, &source);
        let attachment = state
            .attachments
            .iter()
            .find(|x| x.id == id)
            .cloned()
            .unwrap();
        let stored = state.attachment_path(&attachment).unwrap();
        assert!(state.objects.get(&note_key).is_ok() && stored.exists());

        // Delete the *parent*: the subtask's files must go too.
        state.delete_task(a);

        assert!(
            state.objects.get(&note_key).is_err(),
            "subtask note removed"
        );
        assert!(!stored.exists(), "subtask attachment file removed");
        assert!(state.notes.is_empty());
        assert!(state.attachments.is_empty());
        assert!(state.tasks.is_empty());
        assert!(source.exists(), "originals are never touched");
    }
}
