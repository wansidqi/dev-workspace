//! HTTP client for `devspace-server`, shared by the desktop app (and usable by
//! any other Rust client). Wire types live in [`types`]; the server is the only
//! process that touches MySQL and object storage.
//!
//! The bearer token is sent in the `Authorization` header, never in a URL, and
//! is never included in an error message. Vault operations that need the key
//! send the user's PIN in `X-Vault-Pin` for that one request; the PIN stays in
//! the caller's memory and is wiped when dropped (`Secret`).

use std::path::Path;
use std::sync::Arc;

use devspace_core::{
    Attachment, AttachmentId, CommitLink, CommitLinkId, CommitLinkStatus, CredentialId,
    CredentialKind, CredentialMeta, IssueLink, Note, NoteId, NoteKind, Project, ProjectId, Repo,
    RepoId, RunCommand, RunCommandId, Task, TaskId, TimesheetRow, TimesheetSettings,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use zeroize::Zeroizing;

pub mod types;
pub use types::*;

/// Zeroizing text, re-exported so callers do not need `zeroize` directly.
pub type Secret<T> = Zeroizing<T>;

/// A failed API call. `message` is safe to show: it comes from the server's
/// `{"error": "..."}` body or is a generic transport message, never a token.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
#[error("{message}")]
pub struct Error {
    pub message: String,
    pub status: Option<u16>,
}

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub google_sub: String,
    pub email: String,
    pub name: String,
}

/// A successful sign-in: the new device's session token (shown once; the
/// caller stores it) and the account it belongs to.
#[derive(Debug, Clone)]
pub struct AuthSession {
    pub token: Secret<String>,
    pub account: Account,
}

/// Android native sign-in parameters from the server: the Web client ID for
/// Credential Manager and the one-time nonce to embed in the request.
#[derive(Debug, Clone)]
pub struct AndroidAuthConfig {
    pub web_client_id: String,
    pub nonce: Secret<String>,
}

/// A started mobile device-flow sign-in: show `user_code` and send the user
/// to `verification_url`, then poll with [`Client::device_sign_in_poll`].
#[derive(Debug, Clone)]
pub struct DeviceStart {
    pub device_code: Secret<String>,
    pub user_code: String,
    pub verification_url: String,
    pub interval: u64,
    pub expires_in: u64,
}

/// The result of one device-flow poll.
#[derive(Debug, Clone)]
pub enum DeviceSignIn {
    Pending,
    SlowDown,
    Ready(AuthSession),
}

#[derive(Debug, Clone)]
pub struct NoteWithBody {
    pub note: Note,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct TimesheetMonth {
    pub saved: bool,
    pub remarks: String,
    pub tables: Vec<(ProjectId, Vec<TimesheetRow>)>,
}

/// A task whose title matched the palette query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskHit {
    pub task_id: TaskId,
    pub project_id: ProjectId,
    pub project_name: String,
    pub title: String,
}

/// A note whose title matched the palette query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteHit {
    pub note_id: NoteId,
    pub project_id: ProjectId,
    pub project_name: String,
    pub task_id: Option<TaskId>,
    pub title: String,
}

/// A note whose body matched, with a one-line excerpt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTextHit {
    pub hit: NoteHit,
    pub snippet: String,
}

#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    pub tasks: Vec<TaskHit>,
    pub notes: Vec<NoteHit>,
    pub note_text: Vec<NoteTextHit>,
}

/// Client for one DevSpace server. The bearer token is a session token (or a
/// static fallback token) and can be replaced at runtime after Google sign-in
/// or cleared on sign-out; clones share the same token slot.
#[derive(Clone)]
pub struct Client {
    base: String,
    token: Arc<std::sync::Mutex<Option<Secret<String>>>>,
    agent: ureq::Agent,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .field("has_token", &self.has_token())
            .finish()
    }
}

fn parse_id(text: &str) -> Result<i64, Error> {
    text.parse::<i64>()
        .map_err(|_| Error::new("the server sent an id that is not a number"))
}

fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

impl Client {
    /// `base_url` is the server origin, e.g. `http://127.0.0.1:8787`.
    pub fn new(base_url: &str, token: &str) -> Self {
        let client = Self::new_unauthenticated(base_url);
        if !token.trim().is_empty() {
            client.set_token(Some(token));
        }
        client
    }

    /// A client with no bearer token yet (the desktop app signs in first).
    pub fn new_unauthenticated(base_url: &str) -> Self {
        Self {
            base: base_url.trim().trim_end_matches('/').to_owned(),
            token: Arc::new(std::sync::Mutex::new(None)),
            agent: ureq::AgentBuilder::new()
                .timeout_connect(std::time::Duration::from_secs(10))
                .timeout_read(std::time::Duration::from_secs(120))
                .timeout_write(std::time::Duration::from_secs(120))
                .build(),
        }
    }

    /// Replaces (or clears) the bearer token for this and every cloned client.
    pub fn set_token(&self, token: Option<&str>) {
        let mut slot = self.token.lock().unwrap_or_else(|e| e.into_inner());
        *slot = token
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| Zeroizing::new(t.to_owned()));
    }

    pub fn has_token(&self) -> bool {
        self.token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    fn bearer(&self) -> Option<String> {
        let slot = self.token.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref()
            .map(|token| format!("Bearer {}", token.as_str()))
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    fn map_error(&self, error: ureq::Error) -> Error {
        match error {
            ureq::Error::Status(code, response) => {
                let message = response
                    .into_string()
                    .ok()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
                    .unwrap_or_else(|| format!("Server answered with status {code}"));
                Error {
                    message,
                    status: Some(code),
                }
            }
            ureq::Error::Transport(t) => Error::new(format!(
                "Couldn't reach the DevSpace server at {} ({})",
                self.base,
                t.kind()
            )),
        }
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<ureq::Response, Error> {
        let url = format!("{}{}", self.base, path);
        let mut request = self
            .agent
            .request(method, &url)
            .set("Accept", "application/json");
        if let Some(bearer) = self.bearer() {
            request = request.set("Authorization", &bearer);
        }
        for (name, value) in headers {
            request = request.set(name, value);
        }
        let result = match body {
            Some(text) => request
                .set("Content-Type", "application/json")
                .send_string(&text),
            None => request.call(),
        };
        result.map_err(|e| self.map_error(e))
    }

    fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> Result<T, Error> {
        let response = self.send(method, path, body.map(|b| b.to_string()), headers)?;
        let text = response
            .into_string()
            .map_err(|_| Error::new("could not read the server response"))?;
        serde_json::from_str(&text)
            .map_err(|_| Error::new("the server sent an unexpected response"))
    }

    fn request_ignoring_body(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> Result<(), Error> {
        let _: Value = self.request(method, path, body, headers)?;
        Ok(())
    }

    // ---- account and sign-in ----

    fn account_from_user_dto(dto: &UserDto) -> Result<Account, Error> {
        Ok(Account {
            id: parse_id(&dto.id)?,
            google_sub: dto.google_sub.clone(),
            email: dto.email.clone(),
            name: dto.name.clone(),
        })
    }

    pub fn me(&self) -> Result<Account, Error> {
        let dto: UserDto = self.request("GET", "/me", None, &[])?;
        Self::account_from_user_dto(&dto)
    }

    /// Finishes a desktop browser sign-in on the server: the server exchanges
    /// the code with Google and returns a session token for this device. The
    /// client's token is not changed here (call [`Self::set_token`]).
    pub fn google_desktop_sign_in(
        &self,
        code: &str,
        redirect_uri: &str,
        code_verifier: &str,
    ) -> Result<AuthSession, Error> {
        let dto: AuthSessionDto = self.request(
            "POST",
            "/auth/google/desktop",
            Some(json!({
                "code": code,
                "redirectUri": redirect_uri,
                "codeVerifier": code_verifier,
            })),
            &[],
        )?;
        Ok(AuthSession {
            token: Zeroizing::new(dto.token),
            account: Self::account_from_user_dto(&dto.user)?,
        })
    }

    /// Starts an Android native sign-in: returns the server's Web client ID
    /// and a one-time nonce for Credential Manager.
    pub fn android_sign_in_config(&self) -> Result<AndroidAuthConfig, Error> {
        let dto: AndroidAuthConfigDto = self.request("GET", "/auth/google/android", None, &[])?;
        Ok(AndroidAuthConfig {
            web_client_id: dto.web_client_id,
            nonce: Zeroizing::new(dto.nonce),
        })
    }

    /// Finishes an Android native sign-in: the server verifies the Google ID
    /// token and returns a session for this device. Neither the token nor
    /// the nonce is stored by this client beyond the call.
    pub fn google_android_sign_in(
        &self,
        id_token: &Secret<String>,
        nonce: &Secret<String>,
    ) -> Result<AuthSession, Error> {
        let dto: AuthSessionDto = self.request(
            "POST",
            "/auth/google/android",
            Some(json!({ "idToken": id_token.as_str(), "nonce": nonce.as_str() })),
            &[],
        )?;
        Ok(AuthSession {
            token: Zeroizing::new(dto.token),
            account: Self::account_from_user_dto(&dto.user)?,
        })
    }

    /// Starts the mobile device-flow sign-in.
    pub fn device_sign_in_start(&self) -> Result<DeviceStart, Error> {
        let dto: DeviceStartDto =
            self.request("POST", "/auth/google/device/start", Some(json!({})), &[])?;
        Ok(DeviceStart {
            device_code: Zeroizing::new(dto.device_code),
            user_code: dto.user_code,
            verification_url: dto.verification_url,
            interval: dto.interval,
            expires_in: dto.expires_in,
        })
    }

    /// One poll of the device-flow sign-in.
    pub fn device_sign_in_poll(&self, device_code: &str) -> Result<DeviceSignIn, Error> {
        let dto: DevicePollDto = self.request(
            "POST",
            "/auth/google/device/poll",
            Some(json!({ "deviceCode": device_code })),
            &[],
        )?;
        Ok(match dto.status.as_str() {
            "pending" => DeviceSignIn::Pending,
            "slow_down" => DeviceSignIn::SlowDown,
            "ok" => {
                let token = dto
                    .token
                    .ok_or_else(|| Error::new("the server did not return a session token"))?;
                let user = dto
                    .user
                    .ok_or_else(|| Error::new("the server did not return the account"))?;
                DeviceSignIn::Ready(AuthSession {
                    token: Zeroizing::new(token),
                    account: Self::account_from_user_dto(&user)?,
                })
            }
            _ => return Err(Error::new("the server sent an unexpected sign-in status")),
        })
    }

    /// Revokes this device's session on the server (sign out). Best-effort.
    pub fn sign_out(&self) -> Result<(), Error> {
        self.request_ignoring_body("POST", "/auth/signout", Some(json!({})), &[])
    }

    // ---- projects ----

    fn project_from(dto: &ProjectDto) -> Result<Project, Error> {
        Ok(Project {
            id: ProjectId(parse_id(&dto.id)?),
            name: dto.name.clone(),
            description: dto.description.clone(),
            archived: dto.archived,
            created_at: dto.created_at,
            updated_at: dto.updated_at,
        })
    }

    pub fn list_projects(&self, include_archived: bool) -> Result<Vec<Project>, Error> {
        let path = if include_archived {
            "/projects?includeArchived=true"
        } else {
            "/projects"
        };
        let dtos: Vec<ProjectDto> = self.request("GET", path, None, &[])?;
        dtos.iter().map(Self::project_from).collect()
    }

    pub fn create_project(&self, project: &Project) -> Result<Project, Error> {
        let dto: ProjectDto = self.request(
            "POST",
            "/projects",
            Some(serde_json::to_value(ProjectDto::from(project)).unwrap_or(Value::Null)),
            &[],
        )?;
        Self::project_from(&dto)
    }

    pub fn update_project(&self, project: &Project) -> Result<Project, Error> {
        let body = json!({
            "name": project.name,
            "description": project.description,
            "archived": project.archived,
            "updatedAt": project.updated_at,
        });
        let dto: ProjectDto = self.request(
            "PATCH",
            &format!("/projects/{}", project.id.0),
            Some(body),
            &[],
        )?;
        Self::project_from(&dto)
    }

    pub fn project_folder(&self, project: ProjectId) -> Result<Option<String>, Error> {
        let value: Value =
            self.request("GET", &format!("/projects/{}/folder", project.0), None, &[])?;
        Ok(value.get("path").and_then(Value::as_str).map(str::to_owned))
    }

    pub fn set_project_folder(&self, project: ProjectId, path: Option<&str>) -> Result<(), Error> {
        match path {
            Some(path) => {
                let _: Value = self.request(
                    "PUT",
                    &format!("/projects/{}/folder", project.0),
                    Some(json!({ "path": path })),
                    &[],
                )?;
            }
            None => {
                let _: Value = self.request(
                    "DELETE",
                    &format!("/projects/{}/folder", project.0),
                    None,
                    &[],
                )?;
            }
        }
        Ok(())
    }

    // ---- repos ----

    fn repo_from(dto: &RepoDto) -> Result<Repo, Error> {
        Ok(Repo {
            id: RepoId(parse_id(&dto.id)?),
            project_id: ProjectId(parse_id(&dto.project_id)?),
            name: dto.name.clone(),
            path: dto.path.clone(),
        })
    }

    pub fn list_repos(&self, project: ProjectId) -> Result<Vec<Repo>, Error> {
        let dtos: Vec<RepoDto> =
            self.request("GET", &format!("/projects/{}/repos", project.0), None, &[])?;
        dtos.iter().map(Self::repo_from).collect()
    }

    pub fn insert_repo(&self, repo: &Repo) -> Result<Repo, Error> {
        let dto: RepoDto = self.request(
            "POST",
            &format!("/projects/{}/repos", repo.project_id.0),
            Some(serde_json::to_value(RepoDto::from(repo)).unwrap_or(Value::Null)),
            &[],
        )?;
        Self::repo_from(&dto)
    }

    pub fn delete_repo(&self, id: RepoId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/repos/{}", id.0), None, &[])
    }

    // ---- tasks ----

    fn task_from(dto: &TaskDto) -> Result<Task, Error> {
        let status = parse_status(&dto.status)
            .ok_or_else(|| Error::new("the server sent an unknown task status"))?;
        let priority = parse_priority(&dto.priority)
            .ok_or_else(|| Error::new("the server sent an unknown task priority"))?;
        Ok(Task {
            id: TaskId(parse_id(&dto.id)?),
            project_id: ProjectId(parse_id(&dto.project_id)?),
            parent_id: match &dto.parent_id {
                Some(p) => Some(TaskId(parse_id(p)?)),
                None => None,
            },
            title: dto.title.clone(),
            status,
            priority,
            due_at: dto.due_at,
            branch: dto.branch.clone(),
            tags: dto.tags.clone(),
            created_at: dto.created_at,
            updated_at: dto.updated_at,
        })
    }

    pub fn list_tasks(&self, project: ProjectId) -> Result<Vec<Task>, Error> {
        let dtos: Vec<TaskDto> =
            self.request("GET", &format!("/projects/{}/tasks", project.0), None, &[])?;
        dtos.iter().map(Self::task_from).collect()
    }

    pub fn insert_task(&self, task: &Task) -> Result<Task, Error> {
        let dto: TaskDto = self.request(
            "POST",
            "/tasks",
            Some(serde_json::to_value(TaskDto::from(task)).unwrap_or(Value::Null)),
            &[],
        )?;
        Self::task_from(&dto)
    }

    /// Updates the task's own fields (not its tags; see [`Self::set_task_tags`]).
    pub fn update_task(&self, task: &Task) -> Result<Task, Error> {
        let body = json!({
            "title": task.title,
            "status": status_str(task.status),
            "priority": priority_str(task.priority),
            "dueAt": task.due_at,
            "branch": task.branch,
            "parentId": task.parent_id.map(|p| p.0.to_string()),
            "updatedAt": task.updated_at,
        });
        let dto: TaskDto =
            self.request("PATCH", &format!("/tasks/{}", task.id.0), Some(body), &[])?;
        Self::task_from(&dto)
    }

    pub fn set_task_tags(
        &self,
        id: TaskId,
        tags: &[String],
        updated_at: i64,
    ) -> Result<Task, Error> {
        let dto: TaskDto = self.request(
            "PATCH",
            &format!("/tasks/{}", id.0),
            Some(json!({ "tags": tags, "updatedAt": updated_at })),
            &[],
        )?;
        Self::task_from(&dto)
    }

    pub fn delete_task(&self, id: TaskId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/tasks/{}", id.0), None, &[])
    }

    pub fn search(
        &self,
        query: &str,
        limit: usize,
        note_text_limit: usize,
    ) -> Result<SearchResults, Error> {
        let path = format!(
            "/search?q={}&limit={}&noteTextLimit={}",
            encode_component(query),
            limit,
            note_text_limit
        );
        let dto: SearchDto = self.request("GET", &path, None, &[])?;
        let hit = |h: &NoteHitDto| -> Result<NoteHit, Error> {
            Ok(NoteHit {
                note_id: NoteId(parse_id(&h.note_id)?),
                project_id: ProjectId(parse_id(&h.project_id)?),
                project_name: h.project_name.clone(),
                task_id: match &h.task_id {
                    Some(t) => Some(TaskId(parse_id(t)?)),
                    None => None,
                },
                title: h.title.clone(),
            })
        };
        Ok(SearchResults {
            tasks: dto
                .tasks
                .iter()
                .map(|t| {
                    Ok(TaskHit {
                        task_id: TaskId(parse_id(&t.task_id)?),
                        project_id: ProjectId(parse_id(&t.project_id)?),
                        project_name: t.project_name.clone(),
                        title: t.title.clone(),
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?,
            notes: dto
                .notes
                .iter()
                .map(hit)
                .collect::<Result<Vec<_>, Error>>()?,
            note_text: dto
                .note_text
                .iter()
                .map(|n| {
                    Ok(NoteTextHit {
                        hit: hit(&n.hit)?,
                        snippet: n.snippet.clone(),
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?,
        })
    }

    // ---- commit links ----

    fn link_from(dto: &CommitLinkDto) -> Result<CommitLink, Error> {
        Ok(CommitLink {
            id: CommitLinkId(parse_id(&dto.id)?),
            task_id: TaskId(parse_id(&dto.task_id)?),
            repo_id: RepoId(parse_id(&dto.repo_id)?),
            hash: dto.hash.clone(),
            patch_id: dto.patch_id.clone(),
            status: parse_link_status(&dto.status).unwrap_or(CommitLinkStatus::Linked),
            note: dto.note.clone(),
            created_at: dto.created_at,
        })
    }

    pub fn list_commit_links(&self, project: ProjectId) -> Result<Vec<CommitLink>, Error> {
        let dtos: Vec<CommitLinkDto> = self.request(
            "GET",
            &format!("/commit-links?projectId={}", project.0),
            None,
            &[],
        )?;
        dtos.iter().map(Self::link_from).collect()
    }

    /// Inserts the links that do not exist yet and returns how many were new.
    pub fn insert_commit_links(&self, links: &[CommitLink]) -> Result<usize, Error> {
        let body: Vec<CommitLinkDto> = links.iter().map(CommitLinkDto::from).collect();
        let value: Value = self.request(
            "POST",
            "/commit-links",
            Some(serde_json::to_value(body).unwrap_or(Value::Null)),
            &[],
        )?;
        Ok(value.get("created").and_then(Value::as_u64).unwrap_or(0) as usize)
    }

    pub fn delete_commit_link(&self, id: CommitLinkId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/commit-links/{}", id.0), None, &[])
    }

    /// Points a link at its rewritten commit. Returns false when the task
    /// already linked the new commit and the old link was dropped.
    pub fn relink_commit(
        &self,
        id: CommitLinkId,
        new_hash: &str,
        patch_id: &str,
    ) -> Result<bool, Error> {
        let value: Value = self.request(
            "PATCH",
            &format!("/commit-links/{}", id.0),
            Some(json!({ "hash": new_hash, "patchId": patch_id })),
            &[],
        )?;
        Ok(value.get("kept").and_then(Value::as_bool).unwrap_or(true))
    }

    pub fn update_commit_link(
        &self,
        id: CommitLinkId,
        status: CommitLinkStatus,
        note: Option<&str>,
    ) -> Result<(), Error> {
        self.request_ignoring_body(
            "PATCH",
            &format!("/commit-links/{}", id.0),
            Some(json!({ "status": status.as_str(), "note": note })),
            &[],
        )
    }

    // ---- notes ----

    fn note_from(dto: &NoteDto) -> Result<Note, Error> {
        Ok(Note {
            id: NoteId(parse_id(&dto.id)?),
            project_id: ProjectId(parse_id(&dto.project_id)?),
            task_id: match &dto.task_id {
                Some(t) => Some(TaskId(parse_id(t)?)),
                None => None,
            },
            kind: parse_kind(&dto.kind).unwrap_or(NoteKind::Note),
            title: dto.title.clone(),
            file_path: dto.object_key.clone().unwrap_or_default(),
            updated_at: dto.updated_at,
        })
    }

    pub fn list_notes(&self, project: ProjectId) -> Result<Vec<NoteWithBody>, Error> {
        let dtos: Vec<NoteDto> =
            self.request("GET", &format!("/projects/{}/notes", project.0), None, &[])?;
        dtos.iter()
            .map(|d| {
                Ok(NoteWithBody {
                    note: Self::note_from(d)?,
                    body: d.body.clone(),
                })
            })
            .collect()
    }

    /// Note metadata only (no markdown bodies), for clients that fetch a body
    /// when a note is opened. Much faster than [`Self::list_notes`], which
    /// reads every body from object storage.
    pub fn list_notes_meta(&self, project: ProjectId) -> Result<Vec<Note>, Error> {
        let dtos: Vec<NoteDto> = self.request(
            "GET",
            &format!("/projects/{}/notes?bodies=false", project.0),
            None,
            &[],
        )?;
        dtos.iter().map(Self::note_from).collect()
    }

    pub fn get_note(&self, id: NoteId) -> Result<NoteWithBody, Error> {
        let dto: NoteDto = self.request("GET", &format!("/notes/{}", id.0), None, &[])?;
        Ok(NoteWithBody {
            note: Self::note_from(&dto)?,
            body: dto.body.clone(),
        })
    }

    pub fn create_note(&self, note: &Note, body: &str) -> Result<NoteWithBody, Error> {
        let mut dto = NoteDto::from_note(note, body.to_owned());
        dto.object_key = None;
        let saved: NoteDto = self.request(
            "POST",
            "/notes",
            Some(serde_json::to_value(dto).unwrap_or(Value::Null)),
            &[],
        )?;
        Ok(NoteWithBody {
            note: Self::note_from(&saved)?,
            body: saved.body.clone(),
        })
    }

    pub fn update_note_meta(&self, note: &Note) -> Result<(), Error> {
        self.request_ignoring_body(
            "PATCH",
            &format!("/notes/{}", note.id.0),
            Some(json!({
                "title": note.title,
                "kind": kind_str(note.kind),
                "updatedAt": note.updated_at,
            })),
            &[],
        )
    }

    pub fn write_note_body(
        &self,
        id: NoteId,
        body: &str,
        updated_at: i64,
    ) -> Result<NoteWithBody, Error> {
        let dto: NoteDto = self.request(
            "PATCH",
            &format!("/notes/{}", id.0),
            Some(json!({ "body": body, "updatedAt": updated_at })),
            &[],
        )?;
        Ok(NoteWithBody {
            note: Self::note_from(&dto)?,
            body: dto.body.clone(),
        })
    }

    pub fn delete_note(&self, id: NoteId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/notes/{}", id.0), None, &[])
    }

    // ---- attachments ----

    fn attachment_from(dto: &AttachmentDto) -> Result<Attachment, Error> {
        Ok(Attachment {
            id: AttachmentId(parse_id(&dto.id)?),
            project_id: ProjectId(parse_id(&dto.project_id)?),
            task_id: match &dto.task_id {
                Some(t) => Some(TaskId(parse_id(t)?)),
                None => None,
            },
            name: dto.name.clone(),
            file_path: dto.object_key.clone().unwrap_or_default(),
            is_linked: dto.is_linked,
            created_at: dto.created_at,
        })
    }

    pub fn list_attachments(&self, project: ProjectId) -> Result<Vec<Attachment>, Error> {
        let dtos: Vec<AttachmentDto> = self.request(
            "GET",
            &format!("/projects/{}/attachments", project.0),
            None,
            &[],
        )?;
        dtos.iter().map(Self::attachment_from).collect()
    }

    /// Streams a local file to the server, which stores it under a fresh
    /// object key and records the attachment row. Returns the stored row.
    pub fn upload_attachment(
        &self,
        project: ProjectId,
        id: AttachmentId,
        task: Option<TaskId>,
        name: &str,
        source: &Path,
    ) -> Result<Attachment, Error> {
        let file = std::fs::File::open(source)
            .map_err(|e| Error::new(format!("couldn't open the file: {e}")))?;
        let len = file
            .metadata()
            .map_err(|e| Error::new(format!("couldn't read the file size: {e}")))?
            .len();
        let mut path = format!(
            "/projects/{}/attachments?id={}&name={}",
            project.0,
            id.0,
            encode_component(name)
        );
        if let Some(task) = task {
            path.push_str(&format!("&taskId={}", task.0));
        }
        let url = format!("{}{}", self.base, path);
        let mut request = self
            .agent
            .post(&url)
            .set("Accept", "application/json")
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &len.to_string());
        if let Some(bearer) = self.bearer() {
            request = request.set("Authorization", &bearer);
        }
        let result = request.send(file);
        let response = result.map_err(|e| self.map_error(e))?;
        let text = response
            .into_string()
            .map_err(|_| Error::new("could not read the server response"))?;
        let dto: AttachmentDto = serde_json::from_str(&text)
            .map_err(|_| Error::new("the server sent an unexpected response"))?;
        Self::attachment_from(&dto)
    }

    pub fn delete_attachment(&self, id: AttachmentId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/attachments/{}", id.0), None, &[])
    }

    /// Downloads an attachment's bytes to `dest` (via a `.partial` file that
    /// is renamed into place when complete).
    pub fn download_attachment(&self, id: AttachmentId, dest: &Path) -> Result<(), Error> {
        let url = format!("{}/attachments/{}/content", self.base, id.0);
        let mut request = self.agent.get(&url);
        if let Some(bearer) = self.bearer() {
            request = request.set("Authorization", &bearer);
        }
        let result = request.call();
        let response = result.map_err(|e| self.map_error(e))?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("couldn't create the cache folder: {e}")))?;
        }
        let partial = dest.with_extension("partial");
        let write = (|| -> std::io::Result<()> {
            let mut reader = response.into_reader();
            let mut out = std::fs::File::create(&partial)?;
            std::io::copy(&mut reader, &mut out)?;
            Ok(())
        })();
        if write.is_err() || std::fs::rename(&partial, dest).is_err() {
            let _ = std::fs::remove_file(&partial);
            return Err(Error::new("couldn't save the attachment"));
        }
        Ok(())
    }

    // ---- vault and credentials ----

    pub fn list_credentials(&self, project: ProjectId) -> Result<Vec<CredentialMeta>, Error> {
        let dtos: Vec<CredentialDto> = self.request(
            "GET",
            &format!("/projects/{}/credentials", project.0),
            None,
            &[],
        )?;
        dtos.iter()
            .map(|d| {
                Ok(CredentialMeta {
                    id: CredentialId(parse_id(&d.id)?),
                    project_id: ProjectId(parse_id(&d.project_id)?),
                    label: d.label.clone(),
                    kind: parse_credential_kind(&d.kind).unwrap_or(CredentialKind::Other),
                    username: d.username.clone(),
                    host: d.host.clone(),
                    created_at: d.created_at,
                })
            })
            .collect()
    }

    pub fn vault_has_pin(&self) -> Result<bool, Error> {
        let value: Value = self.request("GET", "/vault", None, &[])?;
        Ok(value
            .get("hasPin")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    pub fn vault_create(&self, pin: &str) -> Result<(), Error> {
        self.request_ignoring_body("POST", "/vault", Some(json!({ "pin": pin })), &[])
    }

    pub fn vault_unlock(&self, pin: &str) -> Result<(), Error> {
        self.request_ignoring_body("POST", "/vault/unlock", Some(json!({ "pin": pin })), &[])
    }

    pub fn add_credential(
        &self,
        meta: &CredentialMeta,
        value: &str,
        pin: &str,
    ) -> Result<(), Error> {
        let mut body = serde_json::to_value(CredentialDto::from(meta)).unwrap_or(Value::Null);
        if let Value::Object(map) = &mut body {
            map.insert("value".to_owned(), Value::String(value.to_owned()));
        }
        // The PIN is never logged or kept; the error mapping drops the request.
        let result = self.send(
            "POST",
            "/credentials",
            Some(body.to_string()),
            &[("X-Vault-Pin", pin)],
        )?;
        drop(result);
        Ok(())
    }

    pub fn update_credential_meta(
        &self,
        id: CredentialId,
        label: &str,
        kind: CredentialKind,
        username: &str,
        host: &str,
    ) -> Result<bool, Error> {
        let outcome = self.send(
            "PATCH",
            &format!("/credentials/{}", id.0),
            Some(
                json!({
                    "label": label,
                    "kind": credential_kind_str(kind),
                    "username": username,
                    "host": host,
                })
                .to_string(),
            ),
            &[],
        );
        match outcome {
            Ok(_) => Ok(true),
            Err(Error {
                status: Some(404), ..
            }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Renames a `.env` block (or turns the default block into a named one).
    pub fn rename_env_block(&self, id: CredentialId, label: &str) -> Result<bool, Error> {
        let outcome = self.send(
            "PATCH",
            &format!("/credentials/{}", id.0),
            Some(json!({ "label": label }).to_string()),
            &[],
        );
        match outcome {
            Ok(_) => Ok(true),
            Err(Error {
                status: Some(404), ..
            }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn replace_credential_value(
        &self,
        id: CredentialId,
        value: &str,
        pin: &str,
    ) -> Result<bool, Error> {
        let outcome = self.send(
            "PUT",
            &format!("/credentials/{}/secret", id.0),
            Some(json!({ "value": value }).to_string()),
            &[("X-Vault-Pin", pin)],
        );
        match outcome {
            Ok(_) => Ok(true),
            Err(Error {
                status: Some(404), ..
            }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Decrypts one secret. `Ok(None)` when the credential does not exist.
    pub fn reveal_credential(
        &self,
        id: CredentialId,
        pin: &str,
    ) -> Result<Option<Secret<String>>, Error> {
        let outcome = self.send(
            "GET",
            &format!("/credentials/{}/secret", id.0),
            None,
            &[("X-Vault-Pin", pin)],
        );
        let response = match outcome {
            Ok(r) => r,
            Err(Error {
                status: Some(404), ..
            }) => return Ok(None),
            Err(e) => return Err(e),
        };
        let text = response
            .into_string()
            .map_err(|_| Error::new("could not read the server response"))?;
        let dto: RevealDto = serde_json::from_str(&text)
            .map_err(|_| Error::new("the server sent an unexpected response"))?;
        Ok(Some(Zeroizing::new(dto.value)))
    }

    pub fn delete_credential(&self, id: CredentialId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/credentials/{}", id.0), None, &[])
    }

    // ---- issue links ----

    fn issue_link_from(dto: &IssueLinkDto) -> Result<IssueLink, Error> {
        Ok(IssueLink {
            task_id: TaskId(parse_id(&dto.task_id)?),
            repo_id: RepoId(parse_id(&dto.repo_id)?),
            number: dto.number,
            issue_id: dto.issue_id,
            remote_updated: dto.remote_updated.clone(),
        })
    }

    pub fn list_issue_links(&self, project: ProjectId) -> Result<Vec<IssueLink>, Error> {
        let dtos: Vec<IssueLinkDto> = self.request(
            "GET",
            &format!("/projects/{}/issue-links", project.0),
            None,
            &[],
        )?;
        dtos.iter().map(Self::issue_link_from).collect()
    }

    pub fn set_issue_link(&self, link: &IssueLink) -> Result<(), Error> {
        self.request_ignoring_body(
            "PUT",
            &format!("/tasks/{}/issue-link", link.task_id.0),
            Some(serde_json::to_value(IssueLinkDto::from(link)).unwrap_or(Value::Null)),
            &[],
        )
    }

    pub fn set_issue_link_remote_updated(
        &self,
        task: TaskId,
        remote_updated: &str,
    ) -> Result<(), Error> {
        self.request_ignoring_body(
            "PATCH",
            &format!("/tasks/{}/issue-link", task.0),
            Some(json!({ "remoteUpdated": remote_updated })),
            &[],
        )
    }

    pub fn remove_issue_link(&self, task: TaskId) -> Result<(), Error> {
        self.request_ignoring_body(
            "DELETE",
            &format!("/tasks/{}/issue-link", task.0),
            None,
            &[],
        )
    }

    // ---- run commands ----

    fn run_command_from(dto: &RunCommandDto) -> Result<RunCommand, Error> {
        Ok(RunCommand {
            id: RunCommandId(parse_id(&dto.id)?),
            project_id: ProjectId(parse_id(&dto.project_id)?),
            name: dto.name.clone(),
            command: dto.command.clone(),
            cwd: dto.cwd.clone(),
        })
    }

    pub fn list_run_commands(&self, project: ProjectId) -> Result<Vec<RunCommand>, Error> {
        let dtos: Vec<RunCommandDto> = self.request(
            "GET",
            &format!("/projects/{}/run-commands", project.0),
            None,
            &[],
        )?;
        dtos.iter().map(Self::run_command_from).collect()
    }

    pub fn insert_run_command(&self, command: &RunCommand) -> Result<(), Error> {
        self.request_ignoring_body(
            "POST",
            "/run-commands",
            Some(serde_json::to_value(RunCommandDto::from(command)).unwrap_or(Value::Null)),
            &[],
        )
    }

    pub fn update_run_command(&self, command: &RunCommand) -> Result<(), Error> {
        self.request_ignoring_body(
            "PATCH",
            &format!("/run-commands/{}", command.id.0),
            Some(serde_json::to_value(RunCommandDto::from(command)).unwrap_or(Value::Null)),
            &[],
        )
    }

    pub fn delete_run_command(&self, id: RunCommandId) -> Result<(), Error> {
        self.request_ignoring_body("DELETE", &format!("/run-commands/{}", id.0), None, &[])
    }

    // ---- timesheet ----

    pub fn timesheet_settings(&self) -> Result<TimesheetSettings, Error> {
        let dto: TimesheetSettingsDto = self.request("GET", "/timesheet/settings", None, &[])?;
        Ok(dto.to_settings())
    }

    pub fn save_timesheet_settings(&self, settings: &TimesheetSettings) -> Result<(), Error> {
        self.request_ignoring_body(
            "PUT",
            "/timesheet/settings",
            Some(serde_json::to_value(TimesheetSettingsDto::from(settings)).unwrap_or(Value::Null)),
            &[],
        )
    }

    pub fn load_timesheet_month(&self, month: &str) -> Result<TimesheetMonth, Error> {
        let dto: TimesheetMonthDto = self.request(
            "GET",
            &format!("/timesheet/months/{}", encode_component(month)),
            None,
            &[],
        )?;
        let mut tables = Vec::with_capacity(dto.tables.len());
        for table in &dto.tables {
            tables.push((
                ProjectId(parse_id(&table.project_id)?),
                table.rows.iter().map(TimesheetRowFullDto::to_row).collect(),
            ));
        }
        Ok(TimesheetMonth {
            saved: dto.saved,
            remarks: dto.remarks,
            tables,
        })
    }

    pub fn save_timesheet_month(
        &self,
        month: &str,
        remarks: &str,
        tables: &[(ProjectId, Vec<TimesheetRow>)],
    ) -> Result<(), Error> {
        let tables: Vec<TimesheetTableDto> = tables
            .iter()
            .map(|(project, rows)| TimesheetTableDto {
                project_id: project.0.to_string(),
                rows: rows.iter().map(TimesheetRowFullDto::from).collect(),
            })
            .collect();
        let _: Value = self.request(
            "PUT",
            &format!("/timesheet/months/{}", encode_component(month)),
            Some(json!({ "remarks": remarks, "tables": tables })),
            &[],
        )?;
        Ok(())
    }
}
