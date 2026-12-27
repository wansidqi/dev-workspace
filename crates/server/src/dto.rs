//! JSON shapes of the HTTP API. They match `mobile/src/domain.ts` (camelCase
//! keys, ids as strings because MySQL BIGINTs do not fit JSON numbers) and
//! mirror the row types in `devspace-core`.

use devspace_core::{
    CommitLink, CredentialKind, CredentialMeta, Note, NoteKind, Project, Repo, Task, TaskPriority,
    TaskStatus,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDto {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDto {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub title: String,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default = "default_priority")]
    pub priority: String,
    #[serde(default)]
    pub due_at: Option<i64>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub issue_number: Option<u64>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

fn default_status() -> String {
    "todo".to_owned()
}

fn default_priority() -> String {
    "medium".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteDto {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default = "default_kind")]
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub object_key: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

fn default_kind() -> String {
    "note".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoDto {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDto {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub object_key: Option<String>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub is_linked: bool,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialDto {
    pub id: String,
    pub project_id: String,
    pub label: String,
    pub kind: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitLinkDto {
    pub id: String,
    pub task_id: String,
    pub repo_id: String,
    pub hash: String,
    pub status: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesheetRowDto {
    pub id: String,
    pub project_id: String,
    pub month: String,
    pub title: String,
    pub date_from: String,
    pub date_to: String,
    pub hours: Option<f64>,
    pub commit_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevealDto {
    pub value: String,
}

// ---- conversions from core types ----

impl From<&Project> for ProjectDto {
    fn from(p: &Project) -> Self {
        Self {
            id: p.id.0.to_string(),
            name: p.name.clone(),
            description: p.description.clone(),
            archived: p.archived,
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}

pub fn status_str(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "todo",
        TaskStatus::InProgress => "in_progress",
        TaskStatus::Blocked => "blocked",
        TaskStatus::Done => "done",
    }
}

pub fn parse_status(text: &str) -> Option<TaskStatus> {
    match text {
        "todo" => Some(TaskStatus::Todo),
        "in_progress" => Some(TaskStatus::InProgress),
        "blocked" => Some(TaskStatus::Blocked),
        "done" => Some(TaskStatus::Done),
        _ => None,
    }
}

pub fn priority_str(priority: TaskPriority) -> &'static str {
    match priority {
        TaskPriority::Low => "low",
        TaskPriority::Medium => "medium",
        TaskPriority::High => "high",
        TaskPriority::Urgent => "urgent",
    }
}

pub fn parse_priority(text: &str) -> Option<TaskPriority> {
    match text {
        "low" => Some(TaskPriority::Low),
        "medium" => Some(TaskPriority::Medium),
        "high" => Some(TaskPriority::High),
        "urgent" => Some(TaskPriority::Urgent),
        _ => None,
    }
}

impl From<&Task> for TaskDto {
    fn from(t: &Task) -> Self {
        Self {
            id: t.id.0.to_string(),
            project_id: t.project_id.0.to_string(),
            parent_id: t.parent_id.map(|id| id.0.to_string()),
            title: t.title.clone(),
            status: status_str(t.status).to_owned(),
            priority: priority_str(t.priority).to_owned(),
            due_at: t.due_at,
            branch: t.branch.clone(),
            tags: t.tags.clone(),
            issue_number: None,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

pub fn kind_str(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Note => "note",
        NoteKind::Todo => "todo",
        NoteKind::Script => "script",
        NoteKind::Sql => "sql",
    }
}

pub fn parse_kind(text: &str) -> Option<NoteKind> {
    match text {
        "note" => Some(NoteKind::Note),
        "todo" => Some(NoteKind::Todo),
        "script" => Some(NoteKind::Script),
        "sql" => Some(NoteKind::Sql),
        _ => None,
    }
}

impl NoteDto {
    pub fn from_note(n: &Note, body: String) -> Self {
        Self {
            id: n.id.0.to_string(),
            project_id: n.project_id.0.to_string(),
            task_id: n.task_id.map(|id| id.0.to_string()),
            kind: kind_str(n.kind).to_owned(),
            title: n.title.clone(),
            body,
            object_key: Some(n.file_path.clone()),
            updated_at: n.updated_at,
        }
    }
}

impl From<&Repo> for RepoDto {
    fn from(r: &Repo) -> Self {
        Self {
            id: r.id.0.to_string(),
            project_id: r.project_id.0.to_string(),
            name: r.name.clone(),
            path: r.path.clone(),
        }
    }
}

pub fn credential_kind_str(kind: CredentialKind) -> &'static str {
    match kind {
        CredentialKind::Password => "password",
        CredentialKind::ApiKey => "api_key",
        CredentialKind::Token => "token",
        CredentialKind::SshKey => "ssh_key",
        CredentialKind::Other => "other",
    }
}

pub fn parse_credential_kind(text: &str) -> Option<CredentialKind> {
    match text {
        "password" => Some(CredentialKind::Password),
        "api_key" => Some(CredentialKind::ApiKey),
        "token" => Some(CredentialKind::Token),
        "ssh_key" => Some(CredentialKind::SshKey),
        "other" => Some(CredentialKind::Other),
        _ => None,
    }
}

impl From<&CredentialMeta> for CredentialDto {
    fn from(c: &CredentialMeta) -> Self {
        Self {
            id: c.id.0.to_string(),
            project_id: c.project_id.0.to_string(),
            label: c.label.clone(),
            kind: credential_kind_str(c.kind).to_owned(),
            username: c.username.clone(),
            host: c.host.clone(),
            created_at: c.created_at,
        }
    }
}

impl From<&CommitLink> for CommitLinkDto {
    fn from(l: &CommitLink) -> Self {
        Self {
            id: l.id.0.to_string(),
            task_id: l.task_id.0.to_string(),
            repo_id: l.repo_id.0.to_string(),
            hash: l.hash.clone(),
            status: l.status.as_str().to_owned(),
            note: l.note.clone(),
            created_at: l.created_at,
        }
    }
}
