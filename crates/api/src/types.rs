//! JSON shapes of the DevSpace HTTP API, shared by `devspace-server` and the
//! desktop client (`devspace-api::Client`). They match `mobile/src/domain.ts`
//! (camelCase keys, ids as strings because MySQL BIGINTs do not fit JSON
//! numbers) and mirror the row types in `devspace-core`.

use devspace_core::{
    CommitLink, CommitLinkStatus, CredentialKind, CredentialMeta, Estimate, IssueLink, Note,
    NoteKind, Project, Repo, RowSource, RunCommand, Task, TaskPriority, TaskStatus,
    TimesheetCommit, TimesheetRow, TimesheetSettings,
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
    #[serde(default = "default_link_status")]
    pub status: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub patch_id: Option<String>,
    #[serde(default)]
    pub created_at: i64,
}

fn default_link_status() -> String {
    "linked".to_owned()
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: String,
    pub google_sub: String,
    pub email: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCommandDto {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueLinkDto {
    pub task_id: String,
    pub repo_id: String,
    pub number: u64,
    pub issue_id: u64,
    #[serde(default)]
    pub remote_updated: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesheetSettingsDto {
    pub name: String,
    pub role: String,
    pub title: String,
    pub authors: String,
    pub min_rows: usize,
    pub est_base: f64,
    pub est_line_factor: f64,
    pub est_per_extra_commit: f64,
    pub est_per_extra_day: f64,
    pub est_max_per_day: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesheetCommitDto {
    pub repo: String,
    pub hash: String,
    pub subject: String,
    pub date: String,
    pub lines: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesheetRowFullDto {
    pub key: String,
    pub title: String,
    pub date_from: String,
    pub date_to: String,
    pub hours: Option<f64>,
    #[serde(default)]
    pub auto: bool,
    pub source: String,
    #[serde(default)]
    pub commits: Vec<TimesheetCommitDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesheetTableDto {
    pub project_id: String,
    pub rows: Vec<TimesheetRowFullDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimesheetMonthDto {
    pub saved: bool,
    #[serde(default)]
    pub remarks: String,
    pub tables: Vec<TimesheetTableDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskHitDto {
    pub task_id: String,
    pub project_id: String,
    pub project_name: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteHitDto {
    pub note_id: String,
    pub project_id: String,
    pub project_name: String,
    pub task_id: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteTextHitDto {
    pub hit: NoteHitDto,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchDto {
    #[serde(default)]
    pub tasks: Vec<TaskHitDto>,
    #[serde(default)]
    pub notes: Vec<NoteHitDto>,
    #[serde(default)]
    pub note_text: Vec<NoteTextHitDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinDto {
    pub pin: String,
}

/// Desktop browser sign-in: what the loopback listener captured, sent to the
/// server which exchanges it with Google and creates the session.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSignInDto {
    pub code: String,
    pub redirect_uri: String,
    pub code_verifier: String,
}

/// A signed-in session: the bearer token (shown once) and its account.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSessionDto {
    pub token: String,
    pub user: UserDto,
}

/// Mobile device-flow start: show `userCode` and open `verificationUrl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceStartDto {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub interval: u64,
    pub expires_in: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePollRequestDto {
    pub device_code: String,
}

/// Android native sign-in start: the Web client ID to pass to Credential
/// Manager and the one-time nonce the ID token must carry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidAuthConfigDto {
    pub web_client_id: String,
    pub nonce: String,
}

/// Android native sign-in: a Google ID token from Credential Manager plus
/// the nonce it was requested with.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidSignInDto {
    pub id_token: String,
    pub nonce: String,
}

/// Device-flow poll. `status` is `pending`, `slow_down` or `ok`; when `ok`,
/// `token` and `user` are present.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePollDto {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u64>,
}

// ---- helpers shared by server and client ----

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

pub fn parse_link_status(text: &str) -> Option<CommitLinkStatus> {
    CommitLinkStatus::parse(text)
}

// ---- conversions ----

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
            patch_id: l.patch_id.clone(),
            created_at: l.created_at,
        }
    }
}

impl From<&RunCommand> for RunCommandDto {
    fn from(c: &RunCommand) -> Self {
        Self {
            id: c.id.0.to_string(),
            project_id: c.project_id.0.to_string(),
            name: c.name.clone(),
            command: c.command.clone(),
            cwd: c.cwd.clone(),
        }
    }
}

impl From<&IssueLink> for IssueLinkDto {
    fn from(l: &IssueLink) -> Self {
        Self {
            task_id: l.task_id.0.to_string(),
            repo_id: l.repo_id.0.to_string(),
            number: l.number,
            issue_id: l.issue_id,
            remote_updated: l.remote_updated.clone(),
        }
    }
}

impl From<&TimesheetSettings> for TimesheetSettingsDto {
    fn from(s: &TimesheetSettings) -> Self {
        Self {
            name: s.name.clone(),
            role: s.role.clone(),
            title: s.title.clone(),
            authors: s.authors.clone(),
            min_rows: s.min_rows,
            est_base: s.estimate.base,
            est_line_factor: s.estimate.line_factor,
            est_per_extra_commit: s.estimate.per_extra_commit,
            est_per_extra_day: s.estimate.per_extra_day,
            est_max_per_day: s.estimate.max_per_day,
        }
    }
}

impl TimesheetSettingsDto {
    pub fn to_settings(&self) -> TimesheetSettings {
        TimesheetSettings {
            name: self.name.clone(),
            role: self.role.clone(),
            title: self.title.clone(),
            authors: self.authors.clone(),
            min_rows: self.min_rows,
            estimate: Estimate {
                base: self.est_base,
                line_factor: self.est_line_factor,
                per_extra_commit: self.est_per_extra_commit,
                per_extra_day: self.est_per_extra_day,
                max_per_day: self.est_max_per_day,
            },
        }
    }
}

impl From<&TimesheetCommit> for TimesheetCommitDto {
    fn from(c: &TimesheetCommit) -> Self {
        Self {
            repo: c.repo.clone(),
            hash: c.hash.clone(),
            subject: c.subject.clone(),
            date: c.date.clone(),
            lines: c.lines,
        }
    }
}

impl TimesheetCommitDto {
    pub fn to_commit(&self) -> TimesheetCommit {
        TimesheetCommit {
            repo: self.repo.clone(),
            hash: self.hash.clone(),
            subject: self.subject.clone(),
            date: self.date.clone(),
            lines: self.lines,
        }
    }
}

impl From<&TimesheetRow> for TimesheetRowFullDto {
    fn from(r: &TimesheetRow) -> Self {
        Self {
            key: r.key.clone(),
            title: r.title.clone(),
            date_from: r.date_from.clone(),
            date_to: r.date_to.clone(),
            hours: r.hours,
            auto: r.auto,
            source: r.source.as_str().to_owned(),
            commits: r.commits.iter().map(TimesheetCommitDto::from).collect(),
        }
    }
}

impl TimesheetRowFullDto {
    pub fn to_row(&self) -> TimesheetRow {
        TimesheetRow {
            key: self.key.clone(),
            title: self.title.clone(),
            date_from: self.date_from.clone(),
            date_to: self.date_to.clone(),
            hours: self.hours,
            auto: self.auto,
            source: RowSource::parse(&self.source).unwrap_or(RowSource::Manual),
            commits: self
                .commits
                .iter()
                .map(TimesheetCommitDto::to_commit)
                .collect(),
        }
    }
}
