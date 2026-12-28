//! The DevSpace HTTP API: a small JSON/HTTP layer in front of `devspace-storage`
//! so clients other than this desktop app (the mobile companion, scripts) can
//! share the same MySQL 8 database and object storage.
//!
//! - Every route except `GET /health` requires `Authorization: Bearer <token>`
//!   (the static token from [`devspace_storage::HttpConfig`]); the connection
//!   is scoped to the account the token acts as, so every repository call is
//!   filtered by that `user_id` exactly like on desktop.
//! - Ids are strings on the wire (MySQL BIGINTs do not fit JSON numbers) and
//!   are parsed back to `i64` here.
//! - Secrets are never listed. `GET /credentials/:id/secret` needs the vault
//!   PIN in `X-Vault-Pin`; the key is derived per request, the value returned
//!   once, and nothing is cached. Credentials created over the API carry
//!   metadata only; their secret is set on desktop.
//! - Kept synchronous and UI-free so both this crate's tests and the binary
//!   can drive [`handle`] with any [`Connection`] and [`ObjectStore`].

use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use devspace_api::{
    parse_credential_kind, parse_kind, parse_link_status, parse_priority, parse_status,
    AndroidAuthConfigDto, AndroidSignInDto, AttachmentDto, AuthSessionDto, CommitLinkDto,
    CredentialDto, DesktopSignInDto, DevicePollDto, DevicePollRequestDto, DeviceStartDto,
    IssueLinkDto, NoteDto, NoteHitDto, NoteTextHitDto, PinDto, ProjectDto, RepoDto, RevealDto,
    RunCommandDto, SearchDto, Secret, TaskDto, TaskHitDto, TimesheetMonthDto, TimesheetRowDto,
    TimesheetRowFullDto, TimesheetSettingsDto, TimesheetTableDto, UserDto,
};
use devspace_core::{
    descendants_of, normalize_tag, sanitize_file_name, Attachment, AttachmentId, CommitLink,
    CommitLinkId, CredentialId, CredentialMeta, IssueLink, Note, NoteId, Project, ProjectId, Repo,
    RepoId, RunCommand, RunCommandId, Task, TaskId, TimesheetRow,
};
use devspace_storage::{
    hash_token, new_session_token, object_key, AttachmentRepo, CommitLinkRepo, Connection,
    CredentialRepo, GoogleCredentials, IssueLinkRepo, NoteRepo, ObjectStore, ProjectFolderRepo,
    ProjectRepo, RepoRepo, RunCommandRepo, SessionRepo, Storage, TaskRepo, TimesheetRepo, UserRepo,
    VaultRepo,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

/// Largest accepted JSON request body (notes are markdown; 2 MiB is generous).
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Largest accepted attachment upload. The body is buffered in memory while
/// it is copied to object storage, so this stays bounded.
pub const MAX_UPLOAD_BYTES: usize = 256 * 1024 * 1024;

/// Largest accepted `X-Vault-Pin` value; anything longer is rejected before
/// any key derivation runs.
const MAX_PIN_BYTES: usize = 16;

const JSON_TYPE: &str = "application/json; charset=utf-8";

/// One parsed HTTP request, independent of the HTTP library so handlers can
/// be tested without sockets.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub segments: Vec<String>,
    query_pairs: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn new(
        method: &str,
        path_and_query: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Self {
        let (raw_path, query) = match path_and_query.split_once('?') {
            Some((p, q)) => (p, q),
            None => (path_and_query, ""),
        };
        let trimmed = raw_path.trim_end_matches('/');
        let path = if trimmed.is_empty() {
            "/".to_owned()
        } else {
            trimmed.to_owned()
        };
        let segments = path
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let query_pairs = query
            .split('&')
            .filter(|s| !s.is_empty())
            .map(|pair| match pair.split_once('=') {
                Some((k, v)) => (percent_decode(k), percent_decode(v)),
                None => (percent_decode(pair), String::new()),
            })
            .collect();
        let headers = headers
            .into_iter()
            .map(|(name, value)| (name.to_ascii_lowercase(), value))
            .collect();
        Self {
            method: method.to_ascii_uppercase(),
            path,
            segments,
            query_pairs,
            headers,
            body,
        }
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        self.query_pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Decodes `%XX` escapes in a query component. `+` is left alone (clients
/// encode spaces as `%20`), and invalid escapes are kept verbatim.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A streaming body copied straight to the client instead of buffered.
struct StreamBody {
    reader: Box<dyn Read + Send>,
    /// Declared size, used for `Content-Length`; `None` falls back to chunked.
    len: Option<usize>,
}

impl std::fmt::Debug for StreamBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamBody")
            .field("len", &self.len)
            .finish()
    }
}

/// A response: JSON (or an error body `{"error":"..."}`), raw bytes, or a
/// streaming attachment download. Messages never contain secrets, tokens or
/// PINs.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub body: String,
    pub binary: Option<Vec<u8>>,
    pub content_type: &'static str,
    stream: Option<StreamBody>,
}

impl Response {
    pub fn json<T: Serialize>(status: u16, value: &T) -> Self {
        Self {
            status,
            body: serde_json::to_string(value)
                .unwrap_or_else(|_| "{\"error\":\"could not encode JSON\"}".to_owned()),
            binary: None,
            content_type: JSON_TYPE,
            stream: None,
        }
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": message }))
    }

    pub fn bytes(status: u16, content_type: &'static str, data: Vec<u8>) -> Self {
        Self {
            status,
            body: String::new(),
            binary: Some(data),
            content_type,
            stream: None,
        }
    }

    /// A response whose body is read from `reader` as it is sent, avoiding
    /// holding a large attachment in memory. `len` enables `Content-Length`.
    pub fn stream(
        status: u16,
        content_type: &'static str,
        reader: Box<dyn Read + Send>,
        len: Option<usize>,
    ) -> Self {
        Self {
            status,
            body: String::new(),
            binary: None,
            content_type,
            stream: Some(StreamBody { reader, len }),
        }
    }

    /// Reads the whole body (buffered bytes or stream) for handler tests.
    #[cfg(test)]
    fn collect_bytes(&mut self) -> Vec<u8> {
        if let Some(bytes) = &self.binary {
            return bytes.clone();
        }
        if let Some(stream) = &mut self.stream {
            let mut out = Vec::new();
            let _ = stream.reader.read_to_end(&mut out);
            return out;
        }
        self.body.as_bytes().to_vec()
    }
}

pub fn health() -> Response {
    Response::json(
        200,
        &serde_json::json!({ "ok": true, "service": "devspace-server" }),
    )
}

/// Constant-time byte comparison, so token checks do not leak a prefix match
/// through timing.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// The bearer token from `Authorization: Bearer <token>`, trimmed.
fn bearer_token(req: &Request) -> Option<&str> {
    let header = req.header("authorization")?;
    let token = header.trim().strip_prefix("Bearer ")?.trim();
    (!token.is_empty()).then_some(token)
}

/// True when the request carries `Authorization: Bearer <token>` with the
/// configured static API token.
pub fn authorized(req: &Request, token: &str) -> bool {
    bearer_token(req)
        .is_some_and(|provided| constant_time_eq(provided.as_bytes(), token.as_bytes()))
}

/// Routes that work before signing in: health and the Google sign-in
/// endpoints (a session token is what they hand out).
fn is_public_route(req: &Request) -> bool {
    matches!(
        (req.method.as_str(), req.path.as_str()),
        ("GET", "/health")
            | ("POST", "/auth/google/desktop")
            | ("GET", "/auth/google/android")
            | ("POST", "/auth/google/android")
            | ("POST", "/auth/google/device/start")
            | ("POST", "/auth/google/device/poll")
    )
}

/// How long a derived vault key stays cached in the server process after a
/// successful unlock. The desktop app used to hold the unlocked vault for its
/// whole run; the server does the same, bounded so an idle server drops it.
const VAULT_CACHE_TTL: Duration = Duration::from_secs(30 * 60);

struct CachedVault {
    /// The PIN is kept zeroized only to tell a cache hit from a wrong PIN.
    pin: Secret<String>,
    vault: Arc<devspace_storage::Vault>,
    at: Instant,
}

/// The unlocked vault key, derived once per PIN and reused until it expires.
/// It lives only in this process's memory; Argon2id (deliberately slow) runs
/// again after the TTL or after a restart.
#[derive(Default)]
pub struct VaultCache {
    unlocked: std::sync::Mutex<Option<CachedVault>>,
}

impl VaultCache {
    fn get(&self, pin: &str) -> Option<Arc<devspace_storage::Vault>> {
        // A panic while the lock is held cannot leave the option half-written.
        let guard = self.unlocked.lock().unwrap_or_else(|e| e.into_inner());
        let cached = guard.as_ref()?;
        if cached.at.elapsed() > VAULT_CACHE_TTL {
            return None;
        }
        constant_time_eq(cached.pin.as_bytes(), pin.as_bytes()).then(|| Arc::clone(&cached.vault))
    }

    fn store(&self, pin: &str, vault: Arc<devspace_storage::Vault>) {
        let mut guard = self.unlocked.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedVault {
            pin: Secret::new(pin.to_owned()),
            vault,
            at: Instant::now(),
        });
    }
}

/// How often a cached session writes `last_used_at` back to the database.
const SESSION_TOUCH_INTERVAL: Duration = Duration::from_secs(10 * 60);

struct CachedSession {
    session_id: i64,
    user_id: i64,
    touched: Instant,
}

/// Active session lookups (token hash → session) kept in memory so bearer
/// authentication does not add a database round trip to every request. The
/// `sessions` table is the source of truth, so a restarted server rebuilds
/// the cache lazily.
#[derive(Default)]
pub struct SessionCache {
    sessions: std::sync::Mutex<std::collections::HashMap<String, CachedSession>>,
}

impl SessionCache {
    /// `(session_id, user_id, touch_due)` for a cached session.
    fn get(&self, token_hash: &str) -> Option<(i64, i64, bool)> {
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let cached = guard.get_mut(token_hash)?;
        let due = cached.touched.elapsed() >= SESSION_TOUCH_INTERVAL;
        if due {
            cached.touched = Instant::now();
        }
        Some((cached.session_id, cached.user_id, due))
    }

    fn insert(&self, token_hash: &str, session_id: i64, user_id: i64) {
        let mut guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(
            token_hash.to_owned(),
            CachedSession {
                session_id,
                user_id,
                touched: Instant::now(),
            },
        );
    }

    fn remove(&self, token_hash: &str) {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(token_hash);
    }
}

/// How long an Android sign-in nonce stays redeemable.
const ANDROID_NONCE_TTL: Duration = Duration::from_secs(10 * 60);

/// One-time nonces for Android native sign-in, kept only as SHA-256 hashes in
/// memory: the config endpoint issues one, the sign-in endpoint consumes it
/// exactly once, so an ID token cannot be replayed across sign-in attempts.
#[derive(Default)]
pub struct AndroidNonceCache {
    nonces: std::sync::Mutex<std::collections::HashMap<String, Instant>>,
}

impl AndroidNonceCache {
    /// Mints a nonce for one sign-in attempt; only its hash is kept.
    fn issue(&self) -> String {
        let nonce = new_session_token();
        let mut guard = self.nonces.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        guard.retain(|_, issued| now.duration_since(*issued) < ANDROID_NONCE_TTL);
        guard.insert(hash_token(&nonce), now);
        nonce
    }

    /// Whether `nonce` was issued and not yet used (and not expired). A
    /// presented nonce is consumed whether or not the sign-in then succeeds.
    fn take(&self, nonce: &str) -> bool {
        let mut guard = self.nonces.lock().unwrap_or_else(|e| e.into_inner());
        match guard.remove(&hash_token(nonce)) {
            Some(issued) => Instant::now().duration_since(issued) < ANDROID_NONCE_TTL,
            None => false,
        }
    }
}

/// What a handler works with: the caller's user-scoped connection, the account
/// id it is scoped to, the object store for note bodies and attachments, the
/// caches, the Google OAuth clients (when configured) and the clock.
pub struct Context<'a> {
    pub conn: &'a Connection,
    pub objects: &'a dyn ObjectStore,
    pub now: i64,
    pub user_id: i64,
    /// `None` derives the vault key on every operation (tests).
    pub vault_cache: Option<&'a VaultCache>,
    /// `None` keeps the session cache in memory only / unbounded (tests).
    pub sessions: Option<&'a SessionCache>,
    /// Desktop/browser Google OAuth client, when configured.
    pub google: Option<&'a GoogleCredentials>,
    /// Device-flow Google OAuth client (mobile sign-in), when configured.
    pub device_google: Option<&'a GoogleCredentials>,
    /// Web client ID Android native sign-in tokens must be issued to.
    pub google_web_client_id: Option<&'a str>,
    /// One-time nonces for Android sign-in; `None` only in direct-call tests.
    pub android_nonces: Option<&'a AndroidNonceCache>,
}

/// The whole request pipeline: public health check, bearer-token check, then
/// a connection opened by `connect` (scoped to the account the token acts as)
/// for [`handle`]. Kept generic so tests can supply a scratch connection.
pub fn dispatch<F>(
    req: &Request,
    token: &str,
    objects: &dyn ObjectStore,
    user_id: i64,
    now: i64,
    connect: F,
) -> Response
where
    F: FnOnce() -> Result<Connection, devspace_storage::StorageError>,
{
    if req.method == "GET" && req.path == "/health" {
        return health();
    }
    if !authorized(req, token) {
        return Response::error(401, "missing or invalid bearer token");
    }
    match connect() {
        Ok(conn) => handle(
            req,
            &Context {
                conn: &conn,
                objects,
                now,
                user_id,
                vault_cache: None,
                sessions: None,
                google: None,
                device_google: None,
                google_web_client_id: None,
                android_nonces: None,
            },
        ),
        Err(e) => {
            tracing::error!(error = %e, "database connection failed");
            Response::error(500, "database connection failed")
        }
    }
}

/// Routes one authorized request. The caller has already checked the token and
/// opened `ctx.conn` scoped to the account the token acts as.
pub fn handle(req: &Request, ctx: &Context) -> Response {
    let s: Vec<&str> = req.segments.iter().map(String::as_str).collect();
    match (req.method.as_str(), s.as_slice()) {
        ("GET", ["health"]) => health(),
        ("GET", ["me"]) => me(ctx),
        ("POST", ["auth", "google", "desktop"]) => auth_google_desktop(req, ctx),
        ("GET", ["auth", "google", "android"]) => auth_android_config(ctx),
        ("POST", ["auth", "google", "android"]) => auth_android_sign_in(req, ctx),
        ("POST", ["auth", "google", "device", "start"]) => auth_device_start(ctx),
        ("POST", ["auth", "google", "device", "poll"]) => auth_device_poll(req, ctx),
        ("POST", ["auth", "signout"]) => auth_sign_out(req, ctx),
        ("GET", ["projects"]) => list_projects(req, ctx),
        ("POST", ["projects"]) => create_project(req, ctx),
        ("PATCH", ["projects", id]) => patch_project(id, req, ctx),
        ("GET", ["projects", id, "folder"]) => get_project_folder(id, ctx),
        ("PUT", ["projects", id, "folder"]) => put_project_folder(id, req, ctx),
        ("DELETE", ["projects", id, "folder"]) => delete_project_folder(id, ctx),
        ("GET", ["projects", id, "tasks"]) => list_tasks(id, ctx),
        ("GET", ["projects", id, "notes"]) => list_notes(id, req, ctx),
        ("GET", ["projects", id, "repos"]) => list_repos(id, ctx),
        ("POST", ["projects", id, "repos"]) => create_repo(id, req, ctx),
        ("DELETE", ["repos", id]) => delete_repo(id, ctx),
        ("GET", ["projects", id, "attachments"]) => list_attachments(id, ctx),
        ("POST", ["projects", id, "attachments"]) => upload_attachment(id, req, ctx),
        ("DELETE", ["attachments", id]) => delete_attachment(id, ctx),
        ("GET", ["attachments", id, "content"]) => attachment_content(id, ctx),
        ("GET", ["projects", id, "credentials"]) => list_credentials(id, ctx),
        ("GET", ["projects", id, "timesheet"]) => list_timesheet(id, req, ctx),
        ("GET", ["projects", id, "issue-links"]) => list_issue_links(id, ctx),
        ("GET", ["projects", id, "run-commands"]) => list_run_commands(id, ctx),
        ("POST", ["tasks"]) => create_task(req, ctx),
        ("PATCH", ["tasks", id]) => patch_task(id, req, ctx),
        ("DELETE", ["tasks", id]) => delete_task(id, ctx),
        ("PUT", ["tasks", id, "issue-link"]) => put_issue_link(id, req, ctx),
        ("PATCH", ["tasks", id, "issue-link"]) => patch_issue_link(id, req, ctx),
        ("DELETE", ["tasks", id, "issue-link"]) => delete_issue_link(id, ctx),
        ("POST", ["notes"]) => create_note(req, ctx),
        ("GET", ["notes", id]) => get_note(id, ctx),
        ("PATCH", ["notes", id]) => patch_note(id, req, ctx),
        ("DELETE", ["notes", id]) => delete_note(id, ctx),
        ("POST", ["credentials"]) => create_credential(req, ctx),
        ("PATCH", ["credentials", id]) => patch_credential(id, req, ctx),
        ("DELETE", ["credentials", id]) => delete_credential(id, ctx),
        ("GET", ["credentials", id, "secret"]) => reveal_credential(id, req, ctx),
        ("PUT", ["credentials", id, "secret"]) => put_credential_secret(id, req, ctx),
        ("GET", ["vault"]) => vault_status(ctx),
        ("POST", ["vault"]) => vault_create(req, ctx),
        ("POST", ["vault", "unlock"]) => vault_unlock(req, ctx),
        ("GET", ["commit-links"]) => list_commit_links(req, ctx),
        ("POST", ["commit-links"]) => create_commit_links(req, ctx),
        ("PATCH", ["commit-links", id]) => patch_commit_link(id, req, ctx),
        ("DELETE", ["commit-links", id]) => delete_commit_link(id, ctx),
        ("GET", ["search"]) => search(req, ctx),
        ("GET", ["timesheet", "settings"]) => get_timesheet_settings(ctx),
        ("PUT", ["timesheet", "settings"]) => put_timesheet_settings(req, ctx),
        ("GET", ["timesheet", "months", month]) => get_timesheet_month(month, ctx),
        ("PUT", ["timesheet", "months", month]) => put_timesheet_month(month, req, ctx),
        ("POST", ["run-commands"]) => create_run_command(req, ctx),
        ("PATCH", ["run-commands", id]) => update_run_command(id, req, ctx),
        ("DELETE", ["run-commands", id]) => delete_run_command(id, ctx),
        _ => Response::error(404, "not found"),
    }
}

// ---- helpers ----

fn id_of(text: &str) -> Result<i64, Response> {
    text.parse::<i64>()
        .map_err(|_| Response::error(400, "id must be a number"))
}

fn storage_error(e: devspace_storage::StorageError) -> Response {
    let text = e.to_string();
    if text.contains("Duplicate entry") {
        return Response::error(409, "that already exists");
    }
    tracing::error!(error = %text, "storage error");
    Response::error(500, "storage error")
}

fn body_json<T: DeserializeOwned>(req: &Request) -> Result<T, Response> {
    serde_json::from_slice(&req.body)
        .map_err(|_| Response::error(400, "body must be valid JSON in the expected shape"))
}

fn body_object(req: &Request) -> Result<Map<String, Value>, Response> {
    match serde_json::from_slice::<Value>(&req.body) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(Response::error(400, "body must be a JSON object")),
    }
}

fn project_of(ctx: &Context, id: &str) -> Result<Project, Response> {
    let pid = ProjectId(id_of(id)?);
    ProjectRepo::get(ctx.conn, pid)
        .map_err(storage_error)?
        .ok_or_else(|| Response::error(404, "project not found"))
}

fn read_body_text(objects: &dyn ObjectStore, key: &str) -> String {
    let Ok(mut reader) = objects.get(key) else {
        return String::new();
    };
    let mut bytes = Vec::new();
    match reader.read_to_end(&mut bytes) {
        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// Resolves a parent task id for `task`, rejecting missing tasks, tasks in
/// other projects, self-parenting and cycles.
fn parent_in_project(
    ctx: &Context,
    project: &Project,
    parent: &str,
    moving: Option<TaskId>,
) -> Result<TaskId, Response> {
    let pid = TaskId(id_of(parent)?);
    if Some(pid) == moving {
        return Err(Response::error(400, "a task cannot be its own parent"));
    }
    let found = TaskRepo::get(ctx.conn, pid)
        .map_err(storage_error)?
        .ok_or_else(|| Response::error(400, "parent task not found"))?;
    if found.project_id != project.id {
        return Err(Response::error(
            400,
            "parent task belongs to another project",
        ));
    }
    if let Some(moving) = moving {
        let tasks = TaskRepo::list_for_project(ctx.conn, project.id).map_err(storage_error)?;
        if descendants_of(&tasks, moving).contains(&pid) {
            return Err(Response::error(
                400,
                "a task cannot move under its own subtask",
            ));
        }
    }
    Ok(pid)
}

fn task_dto(ctx: &Context, task: &Task) -> TaskDto {
    let mut dto = TaskDto::from(task);
    if let Ok(Some(link)) = IssueLinkRepo::get(ctx.conn, task.id) {
        dto.issue_number = Some(link.number);
    }
    dto
}

fn valid_month(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7
        && bytes[4] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..].iter().all(u8::is_ascii_digit)
        && matches!(text[5..7].parse::<u32>(), Ok(1..=12))
}

/// `YYYY-MM` of a unix timestamp (UTC), using the same civil-date arithmetic
/// as the rest of the workspace (no date crate).
fn month_of(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}")
}

// ---- projects ----

fn list_projects(req: &Request, ctx: &Context) -> Response {
    let include = req
        .query("includeArchived")
        .is_some_and(|v| v == "true" || v == "1");
    match ProjectRepo::list(ctx.conn, include) {
        Ok(list) => Response::json(200, &list.iter().map(ProjectDto::from).collect::<Vec<_>>()),
        Err(e) => storage_error(e),
    }
}

fn create_project(req: &Request, ctx: &Context) -> Response {
    let dto: ProjectDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let id = match id_of(&dto.id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let created = if dto.created_at > 0 {
        dto.created_at
    } else {
        ctx.now
    };
    let mut project = match Project::new(ProjectId(id), dto.name, created) {
        Ok(p) => p,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    project.description = dto
        .description
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty());
    project.archived = dto.archived;
    project.updated_at = if dto.updated_at > 0 {
        dto.updated_at
    } else {
        ctx.now
    };
    if let Err(e) = ProjectRepo::insert(ctx.conn, &project) {
        return storage_error(e);
    }
    Response::json(201, &ProjectDto::from(&project))
}

fn patch_project(id: &str, req: &Request, ctx: &Context) -> Response {
    let mut project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Some(v) = patch.get("name") {
        let Some(name) = v.as_str() else {
            return Response::error(400, "name must be a string");
        };
        if let Err(e) = project.rename(name, ctx.now) {
            return Response::error(400, &e.to_string());
        }
    }
    if let Some(v) = patch.get("description") {
        match v {
            Value::Null => project.description = None,
            Value::String(s) => {
                project.description = Some(s.trim().to_owned()).filter(|d| !d.is_empty());
            }
            _ => return Response::error(400, "description must be a string or null"),
        }
    }
    if let Some(v) = patch.get("archived") {
        match v.as_bool() {
            Some(true) => project.archive(ctx.now),
            Some(false) => project.unarchive(ctx.now),
            None => return Response::error(400, "archived must be true or false"),
        }
    }
    if let Some(v) = patch.get("updatedAt").and_then(Value::as_i64) {
        project.updated_at = v;
    }
    if let Err(e) = ProjectRepo::update(ctx.conn, &project) {
        return storage_error(e);
    }
    Response::json(200, &ProjectDto::from(&project))
}

// ---- tasks ----

fn list_tasks(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let tasks = match TaskRepo::list_for_project(ctx.conn, project.id) {
        Ok(t) => t,
        Err(e) => return storage_error(e),
    };
    let links = IssueLinkRepo::list_for_project(ctx.conn, project.id).unwrap_or_default();
    let dtos: Vec<TaskDto> = tasks
        .iter()
        .map(|t| {
            let mut dto = TaskDto::from(t);
            dto.issue_number = links.iter().find(|l| l.task_id == t.id).map(|l| l.number);
            dto
        })
        .collect();
    Response::json(200, &dtos)
}

fn create_task(req: &Request, ctx: &Context) -> Response {
    let dto: TaskDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let id = match id_of(&dto.id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let project = match project_of(ctx, &dto.project_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Some(status) = parse_status(&dto.status) else {
        return Response::error(400, "status must be todo, in_progress, blocked or done");
    };
    let Some(priority) = parse_priority(&dto.priority) else {
        return Response::error(400, "priority must be low, medium, high or urgent");
    };
    let parent = match &dto.parent_id {
        Some(p) => match parent_in_project(ctx, &project, p, None) {
            Ok(pid) => Some(pid),
            Err(r) => return r,
        },
        None => None,
    };
    let created = if dto.created_at > 0 {
        dto.created_at
    } else {
        ctx.now
    };
    let mut task = match Task::new(TaskId(id), project.id, dto.title, created) {
        Ok(t) => t,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    task.parent_id = parent;
    task.status = status;
    task.priority = priority;
    task.due_at = dto.due_at;
    task.branch = dto
        .branch
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    task.updated_at = if dto.updated_at > 0 {
        dto.updated_at
    } else {
        ctx.now
    };
    for tag in &dto.tags {
        if let Err(e) = task.add_tag(tag, ctx.now) {
            return Response::error(400, &e.to_string());
        }
    }
    if let Err(e) = TaskRepo::insert(ctx.conn, &task) {
        return storage_error(e);
    }
    Response::json(201, &task_dto(ctx, &task))
}

fn patch_task(id: &str, req: &Request, ctx: &Context) -> Response {
    let tid = TaskId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let mut task = match TaskRepo::get(ctx.conn, tid) {
        Ok(Some(t)) => t,
        Ok(None) => return Response::error(404, "task not found"),
        Err(e) => return storage_error(e),
    };
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Some(v) = patch.get("title") {
        match v.as_str() {
            Some(title) if !title.trim().is_empty() => task.title = title.trim().to_owned(),
            _ => return Response::error(400, "title must not be empty"),
        }
    }
    if let Some(v) = patch.get("status") {
        match v.as_str().and_then(parse_status) {
            Some(s) => task.status = s,
            None => {
                return Response::error(400, "status must be todo, in_progress, blocked or done")
            }
        }
    }
    if let Some(v) = patch.get("priority") {
        match v.as_str().and_then(parse_priority) {
            Some(p) => task.priority = p,
            None => return Response::error(400, "priority must be low, medium, high or urgent"),
        }
    }
    if let Some(v) = patch.get("dueAt") {
        match v {
            Value::Null => task.due_at = None,
            other => match other.as_i64() {
                Some(n) => task.due_at = Some(n),
                None => return Response::error(400, "dueAt must be a number or null"),
            },
        }
    }
    if let Some(v) = patch.get("branch") {
        match v {
            Value::Null => task.branch = None,
            Value::String(s) => {
                task.branch = Some(s.trim().to_owned()).filter(|b| !b.is_empty());
            }
            _ => return Response::error(400, "branch must be a string or null"),
        }
    }
    if let Some(v) = patch.get("parentId") {
        match v {
            Value::Null => task.parent_id = None,
            Value::String(text) => {
                let project = match project_of(ctx, &task.project_id.0.to_string()) {
                    Ok(p) => p,
                    Err(r) => return r,
                };
                match parent_in_project(ctx, &project, text, Some(tid)) {
                    Ok(pid) => task.parent_id = Some(pid),
                    Err(r) => return r,
                }
            }
            _ => return Response::error(400, "parentId must be a string or null"),
        }
    }
    // Validate every tag before touching the task, so one bad tag leaves it as
    // it was. Uniqueness ignores case; the first spelling wins.
    let new_tags: Option<Vec<String>> = match patch.get("tags") {
        None => None,
        Some(v) => {
            let Some(items) = v.as_array() else {
                return Response::error(400, "tags must be an array of strings");
            };
            let mut tags: Vec<String> = Vec::new();
            for item in items {
                let Some(raw) = item.as_str() else {
                    return Response::error(400, "tags must be an array of strings");
                };
                let tag = match normalize_tag(raw) {
                    Ok(t) => t,
                    Err(e) => return Response::error(400, &e.to_string()),
                };
                if !tags.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
                    tags.push(tag);
                }
            }
            Some(tags)
        }
    };
    task.updated_at = patch
        .get("updatedAt")
        .and_then(Value::as_i64)
        .unwrap_or(ctx.now);
    if let Err(e) = TaskRepo::update(ctx.conn, &task) {
        return storage_error(e);
    }
    if let Some(tags) = new_tags {
        let current = match TaskRepo::get(ctx.conn, tid) {
            Ok(Some(t)) => t.tags,
            Ok(None) => return Response::error(404, "task not found"),
            Err(e) => return storage_error(e),
        };
        for old in &current {
            if !tags.iter().any(|t| t.to_lowercase() == old.to_lowercase())
                && TaskRepo::remove_tag(ctx.conn, tid, old).is_err()
            {
                return Response::error(500, "storage error");
            }
        }
        for tag in &tags {
            if !current
                .iter()
                .any(|t| t.to_lowercase() == tag.to_lowercase())
            {
                if let Err(e) = TaskRepo::add_tag(ctx.conn, tid, tag) {
                    return storage_error(e);
                }
            }
        }
    }
    match TaskRepo::get(ctx.conn, tid) {
        Ok(Some(updated)) => Response::json(200, &task_dto(ctx, &updated)),
        Ok(None) => Response::error(404, "task not found"),
        Err(e) => storage_error(e),
    }
}

fn delete_task(id: &str, ctx: &Context) -> Response {
    let tid = TaskId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let task = match TaskRepo::get(ctx.conn, tid) {
        Ok(Some(t)) => t,
        Ok(None) => return Response::error(404, "task not found"),
        Err(e) => return storage_error(e),
    };
    let project_id = task.project_id;
    let mut doomed = vec![tid];
    if let Ok(tasks) = TaskRepo::list_for_project(ctx.conn, project_id) {
        doomed.extend(descendants_of(&tasks, tid));
    }
    let gone: Vec<i64> = doomed.iter().map(|t| t.0).collect();
    // The database cascades rows; object storage does not know about them, so
    // remove the note bodies and attachments of the deleted tree afterwards.
    let note_keys: Vec<String> = NoteRepo::list_for_project(ctx.conn, project_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.task_id.is_some_and(|t| gone.contains(&t.0)))
        .map(|n| n.file_path)
        .collect();
    let attachment_keys: Vec<String> = AttachmentRepo::list_for_project(ctx.conn, project_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.task_id.is_some_and(|t| gone.contains(&t.0)))
        .map(|a| a.file_path)
        .collect();
    if let Err(e) = TaskRepo::delete(ctx.conn, tid) {
        return storage_error(e);
    }
    for key in note_keys.into_iter().chain(attachment_keys) {
        let _ = ctx.objects.delete(&key);
    }
    Response::json(200, &serde_json::json!({ "ok": true }))
}

// ---- notes ----

fn list_notes(id: &str, req: &Request, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let notes = match NoteRepo::list_for_project(ctx.conn, project.id) {
        Ok(n) => n,
        Err(e) => return storage_error(e),
    };
    // Reading every body from object storage is slow, so clients that fetch
    // bodies on demand (the desktop app) pass `bodies=false` and get
    // metadata only; `GET /notes/:id` returns one body.
    let include_bodies = req.query("bodies") != Some("false");
    let dtos: Vec<NoteDto> = notes
        .iter()
        .map(|n| {
            let body = if include_bodies {
                read_body_text(ctx.objects, &n.file_path)
            } else {
                String::new()
            };
            NoteDto::from_note(n, body)
        })
        .collect();
    Response::json(200, &dtos)
}

fn create_note(req: &Request, ctx: &Context) -> Response {
    let dto: NoteDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let id = match id_of(&dto.id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let project = match project_of(ctx, &dto.project_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Some(kind) = parse_kind(&dto.kind) else {
        return Response::error(400, "kind must be note, todo, script or sql");
    };
    let task_id = match &dto.task_id {
        Some(text) => {
            let tid = TaskId(match id_of(text) {
                Ok(v) => v,
                Err(r) => return r,
            });
            match TaskRepo::get(ctx.conn, tid) {
                Ok(Some(task)) if task.project_id == project.id => Some(tid),
                Ok(Some(_)) => return Response::error(400, "task belongs to another project"),
                Ok(None) => return Response::error(400, "task not found"),
                Err(e) => return storage_error(e),
            }
        }
        None => None,
    };
    let updated = if dto.updated_at > 0 {
        dto.updated_at
    } else {
        ctx.now
    };
    let key = object_key(&project.name, "notes", "note.md");
    let mut note = match Note::new(NoteId(id), project.id, kind, dto.title, &key, updated) {
        Ok(n) => n,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    note.task_id = task_id;
    let mut reader = dto.body.as_bytes();
    if let Err(e) = ctx.objects.put(&key, &mut reader, dto.body.len() as u64) {
        return storage_error(e);
    }
    if let Err(e) = NoteRepo::insert(ctx.conn, &note) {
        let _ = ctx.objects.delete(&key);
        return storage_error(e);
    }
    Response::json(201, &NoteDto::from_note(&note, dto.body))
}

fn patch_note(id: &str, req: &Request, ctx: &Context) -> Response {
    let nid = NoteId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let mut note = match NoteRepo::get(ctx.conn, nid) {
        Ok(Some(n)) => n,
        Ok(None) => return Response::error(404, "note not found"),
        Err(e) => return storage_error(e),
    };
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Some(v) = patch.get("title") {
        match v.as_str() {
            Some(title) if !title.trim().is_empty() => note.title = title.trim().to_owned(),
            _ => return Response::error(400, "title must not be empty"),
        }
    }
    if let Some(v) = patch.get("kind") {
        match v.as_str().and_then(parse_kind) {
            Some(k) => note.kind = k,
            None => return Response::error(400, "kind must be note, todo, script or sql"),
        }
    }
    let mut new_body: Option<String> = None;
    if let Some(v) = patch.get("body") {
        match v.as_str() {
            Some(text) => new_body = Some(text.to_owned()),
            None => return Response::error(400, "body must be a string"),
        }
    }
    note.updated_at = patch
        .get("updatedAt")
        .and_then(Value::as_i64)
        .unwrap_or(ctx.now);
    if let Some(body) = &new_body {
        let mut reader = body.as_bytes();
        if let Err(e) = ctx
            .objects
            .put(&note.file_path, &mut reader, body.len() as u64)
        {
            return storage_error(e);
        }
    }
    if let Err(e) = NoteRepo::update(ctx.conn, &note) {
        return storage_error(e);
    }
    let body = match new_body {
        Some(b) => b,
        None => read_body_text(ctx.objects, &note.file_path),
    };
    Response::json(200, &NoteDto::from_note(&note, body))
}

// ---- repos, attachments, credentials, timesheet ----

fn list_repos(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match RepoRepo::list_for_project(ctx.conn, project.id) {
        Ok(list) => Response::json(200, &list.iter().map(RepoDto::from).collect::<Vec<_>>()),
        Err(e) => storage_error(e),
    }
}

fn list_attachments(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match AttachmentRepo::list_for_project_with_sizes(ctx.conn, project.id) {
        Ok(list) => Response::json(
            200,
            &list
                .iter()
                .map(|(a, size)| AttachmentDto {
                    id: a.id.0.to_string(),
                    project_id: a.project_id.0.to_string(),
                    task_id: a.task_id.map(|t| t.0.to_string()),
                    name: a.name.clone(),
                    object_key: Some(a.file_path.clone()),
                    size_bytes: *size,
                    is_linked: a.is_linked,
                    created_at: a.created_at,
                })
                .collect::<Vec<_>>(),
        ),
        Err(e) => storage_error(e),
    }
}

fn list_credentials(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match CredentialRepo::list_for_project(ctx.conn, project.id) {
        Ok(list) => Response::json(
            200,
            &list.iter().map(CredentialDto::from).collect::<Vec<_>>(),
        ),
        Err(e) => storage_error(e),
    }
}

fn me(ctx: &Context) -> Response {
    match UserRepo::get(ctx.conn, ctx.user_id) {
        Ok(Some(u)) => Response::json(
            200,
            &UserDto {
                id: u.id.to_string(),
                google_sub: u.google_sub,
                email: u.email,
                name: u.name,
            },
        ),
        Ok(None) => Response::error(404, "account not found"),
        Err(e) => storage_error(e),
    }
}

fn user_dto(user: &devspace_storage::User) -> UserDto {
    UserDto {
        id: user.id.to_string(),
        google_sub: user.google_sub.clone(),
        email: user.email.clone(),
        name: user.name.clone(),
    }
}

/// Creates a per-device session for `user` and returns its token (shown once)
/// along with the account.
fn issue_session(
    conn: &Connection,
    user: &devspace_storage::User,
    label: &str,
    now: i64,
    cache: Option<&SessionCache>,
) -> Result<AuthSessionDto, Response> {
    let token = new_session_token();
    let hash = hash_token(&token);
    match SessionRepo::create(conn, user.id, &hash, label, now) {
        Ok(session_id) => {
            if let Some(cache) = cache {
                cache.insert(&hash, session_id, user.id);
            }
            Ok(AuthSessionDto {
                token,
                user: user_dto(user),
            })
        }
        Err(e) => Err(storage_error(e)),
    }
}

fn google_failure(error: devspace_google::GoogleError) -> Response {
    use devspace_google::GoogleError;
    match error {
        GoogleError::NotConfigured => {
            Response::error(409, "Google sign-in is not configured on the server")
        }
        GoogleError::Denied => Response::error(403, "Google sign-in was cancelled"),
        GoogleError::Unauthorized => {
            Response::error(401, "Google didn't accept the sign-in; try again")
        }
        GoogleError::Cancelled => Response::error(504, "Google sign-in timed out; try again"),
        GoogleError::StateMismatch => {
            Response::error(400, "Google sign-in returned an unexpected response")
        }
        GoogleError::UnverifiedEmail => {
            Response::error(403, "That Google account's email address is not verified")
        }
        GoogleError::Invalid(message) => Response::error(400, &message),
        GoogleError::Api(message) => Response::error(502, &format!("Google answered: {message}")),
        GoogleError::Network(message) => {
            Response::error(502, &format!("Couldn't reach Google ({message})"))
        }
    }
}

fn google_config(creds: &GoogleCredentials) -> devspace_google::GoogleConfig {
    devspace_google::GoogleConfig {
        client_id: creds.client_id.clone(),
        client_secret: creds.client_secret.clone(),
    }
}

const DEVICE_NOT_CONFIGURED: &str = "Mobile Google sign-in is not configured on the server; \
    add a Google OAuth client of type \"TVs and Limited Input devices\" as \
    google_device_client_id and google_device_client_secret";

const ANDROID_NOT_CONFIGURED: &str = "Native Android Google sign-in is not configured on the \
    server; add a Web application OAuth client ID as google_web_client_id, and register an \
    Android OAuth client (package com.devspace.mobile and your signing SHA-1) in Google Cloud";

/// Desktop browser sign-in: exchanges the loopback authorization code with
/// Google and creates a session for this device.
fn auth_google_desktop(req: &Request, ctx: &Context) -> Response {
    let Some(creds) = ctx.google else {
        return Response::error(
            409,
            "Google sign-in is not configured on the server; set google_client_id and \
             google_client_secret",
        );
    };
    let dto: DesktopSignInDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let auth = devspace_google::AuthCode {
        code: dto.code,
        code_verifier: dto.code_verifier,
        redirect_uri: dto.redirect_uri,
    };
    let google_user = match devspace_google::finish(&google_config(creds), &auth) {
        Ok(u) => u,
        Err(e) => return google_failure(e),
    };
    let user = match UserRepo::find_or_create(
        ctx.conn,
        &google_user.sub,
        &google_user.email,
        &google_user.name,
        ctx.now,
    ) {
        Ok(u) => u,
        Err(e) => return storage_error(e),
    };
    match issue_session(ctx.conn, &user, "desktop", ctx.now, ctx.sessions) {
        Ok(session) => Response::json(200, &session),
        Err(r) => r,
    }
}

/// Mobile device-flow sign-in: starts a Google device login.
fn auth_device_start(ctx: &Context) -> Response {
    let Some(creds) = ctx.device_google else {
        return Response::error(409, DEVICE_NOT_CONFIGURED);
    };
    let login = match devspace_google::start_device(&google_config(creds)) {
        Ok(l) => l,
        Err(e) => return google_failure(e),
    };
    Response::json(
        200,
        &DeviceStartDto {
            device_code: login.device_code.to_string(),
            user_code: login.user_code,
            verification_url: login.verification_url,
            interval: login.interval,
            expires_in: login.expires_in,
        },
    )
}

/// Mobile device-flow sign-in: one poll. Once the user approves in their
/// browser this creates the device's session and returns its token.
fn auth_device_poll(req: &Request, ctx: &Context) -> Response {
    let Some(creds) = ctx.device_google else {
        return Response::error(409, DEVICE_NOT_CONFIGURED);
    };
    let dto: DevicePollRequestDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match devspace_google::poll_device(&google_config(creds), &dto.device_code) {
        Ok(devspace_google::DevicePoll::Pending) => Response::json(
            200,
            &DevicePollDto {
                status: "pending".into(),
                token: None,
                user: None,
                interval: None,
            },
        ),
        Ok(devspace_google::DevicePoll::SlowDown) => Response::json(
            200,
            &DevicePollDto {
                status: "slow_down".into(),
                token: None,
                user: None,
                interval: Some(5),
            },
        ),
        Ok(devspace_google::DevicePoll::Ready(google_user)) => {
            let user = match UserRepo::find_or_create(
                ctx.conn,
                &google_user.sub,
                &google_user.email,
                &google_user.name,
                ctx.now,
            ) {
                Ok(u) => u,
                Err(e) => return storage_error(e),
            };
            match issue_session(ctx.conn, &user, "mobile", ctx.now, ctx.sessions) {
                Ok(session) => Response::json(
                    200,
                    &DevicePollDto {
                        status: "ok".into(),
                        token: Some(session.token),
                        user: Some(session.user),
                        interval: None,
                    },
                ),
                Err(r) => r,
            }
        }
        Ok(devspace_google::DevicePoll::Denied) => {
            Response::error(403, "Google sign-in was cancelled")
        }
        Ok(devspace_google::DevicePoll::Expired) => {
            Response::error(410, "The sign-in code expired; start again")
        }
        Err(e) => google_failure(e),
    }
}

/// Android native sign-in, first step: the Web client ID the app passes to
/// Credential Manager, plus a one-time nonce the issued ID token must carry.
fn auth_android_config(ctx: &Context) -> Response {
    let Some(web_client_id) = ctx.google_web_client_id else {
        return Response::error(409, ANDROID_NOT_CONFIGURED);
    };
    let nonce = match ctx.android_nonces {
        Some(cache) => cache.issue(),
        None => String::new(),
    };
    Response::json(
        200,
        &AndroidAuthConfigDto {
            web_client_id: web_client_id.to_owned(),
            nonce,
        },
    )
}

/// Android native sign-in, second step: verify the Google ID token from
/// Credential Manager (signature against Google's keys, audience, expiry,
/// nonce) and create this device's session.
fn auth_android_sign_in(req: &Request, ctx: &Context) -> Response {
    let Some(web_client_id) = ctx.google_web_client_id else {
        return Response::error(409, ANDROID_NOT_CONFIGURED);
    };
    let dto: AndroidSignInDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let nonce_ok = match ctx.android_nonces {
        Some(cache) => cache.take(&dto.nonce),
        None => dto.nonce.is_empty(),
    };
    if !nonce_ok {
        return Response::error(401, "Google sign-in expired; try again");
    }
    let google_user =
        match devspace_google::verify_id_token(&dto.id_token, web_client_id, Some(&dto.nonce)) {
            Ok(u) => u,
            Err(e) => return google_failure(e),
        };
    let user = match UserRepo::find_or_create(
        ctx.conn,
        &google_user.sub,
        &google_user.email,
        &google_user.name,
        ctx.now,
    ) {
        Ok(u) => u,
        Err(e) => return storage_error(e),
    };
    match issue_session(ctx.conn, &user, "android", ctx.now, ctx.sessions) {
        Ok(session) => Response::json(200, &session),
        Err(r) => r,
    }
}

/// Sign out on this device: revokes the session behind the request's bearer
/// token. A static fallback token is not a session, so nothing is revoked.
fn auth_sign_out(req: &Request, ctx: &Context) -> Response {
    let ok = serde_json::json!({ "ok": true });
    let Some(token) = bearer_token(req) else {
        return Response::json(200, &ok);
    };
    let hash = hash_token(token);
    if let Some(cache) = ctx.sessions {
        cache.remove(&hash);
    }
    match SessionRepo::revoke_by_hash(ctx.conn, &hash, ctx.now) {
        Ok(_) => Response::json(200, &ok),
        Err(e) => storage_error(e),
    }
}

fn create_credential(req: &Request, ctx: &Context) -> Response {
    let value: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return Response::error(400, "body must be valid JSON in the expected shape"),
    };
    let secret = value
        .get("value")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let dto: CredentialDto = match serde_json::from_value(value) {
        Ok(v) => v,
        Err(_) => return Response::error(400, "body must be valid JSON in the expected shape"),
    };
    let id = match id_of(&dto.id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let project = match project_of(ctx, &dto.project_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Some(kind) = parse_credential_kind(&dto.kind) else {
        return Response::error(
            400,
            "kind must be password, api_key, token, ssh_key or other",
        );
    };
    let created = if dto.created_at > 0 {
        dto.created_at
    } else {
        ctx.now
    };
    // `.env` labels are reserved for vault-managed env blocks; they are built
    // through `new_env_block`, ordinary credentials through `new` + contact.
    let meta = if devspace_core::is_env_block_label(&dto.label) {
        let name = dto.label.strip_prefix(".env:").filter(|n| !n.is_empty());
        CredentialMeta::new_env_block(CredentialId(id), project.id, name, created)
    } else {
        CredentialMeta::new(CredentialId(id), project.id, dto.label, kind, created)
            .and_then(|m| m.with_contact(&dto.username, &dto.host))
    };
    let meta = match meta {
        Ok(m) => m,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    // A secret value needs the vault PIN for this request; without a value
    // the row is metadata only (the mobile app's "add credential").
    let result = match &secret {
        Some(value) => match unlocked_vault(ctx, req) {
            Ok(vault) => CredentialRepo::insert(ctx.conn, &vault, &meta, value),
            Err(resp) => return resp,
        },
        None => CredentialRepo::insert_metadata_only(ctx.conn, &meta),
    };
    if let Err(e) = result {
        return validation_error(e);
    }
    Response::json(201, &CredentialDto::from(&meta))
}

/// Maps a domain validation error to 400 with its message; anything else is a
/// storage error.
fn validation_error(e: devspace_storage::StorageError) -> Response {
    match &e {
        devspace_storage::StorageError::Domain(inner) => Response::error(400, &inner.to_string()),
        _ => storage_error(e),
    }
}

/// The unlocked vault for the request's `X-Vault-Pin` header. Argon2id runs
/// only when the PIN is not already unlocked in the cache (bounded by
/// [`VAULT_CACHE_TTL`]).
fn unlocked_vault(ctx: &Context, req: &Request) -> Result<Arc<devspace_storage::Vault>, Response> {
    let Some(pin) = req.header("x-vault-pin") else {
        return Err(Response::error(
            400,
            "the X-Vault-Pin header is required for this operation",
        ));
    };
    if pin.len() > MAX_PIN_BYTES {
        return Err(Response::error(400, "the PIN must be 6 digits"));
    }
    if let Some(cache) = ctx.vault_cache {
        if let Some(vault) = cache.get(pin) {
            return Ok(vault);
        }
    }
    let record = match VaultRepo::load(ctx.conn) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Err(Response::error(
                409,
                "no vault PIN has been set yet; set one in the desktop app",
            ))
        }
        Err(e) => return Err(storage_error(e)),
    };
    let vault = match record.unlock(pin) {
        Ok(v) => Arc::new(v),
        Err(devspace_storage::VaultError::WrongPin) => {
            return Err(Response::error(403, "wrong PIN"))
        }
        Err(devspace_storage::VaultError::InvalidPin) => {
            return Err(Response::error(400, "the PIN must be 6 digits"))
        }
        Err(e) => return Err(Response::error(400, &e.to_string())),
    };
    if let Some(cache) = ctx.vault_cache {
        cache.store(pin, Arc::clone(&vault));
    }
    Ok(vault)
}

fn reveal_credential(id: &str, req: &Request, ctx: &Context) -> Response {
    let cid = CredentialId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let vault = match unlocked_vault(ctx, req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match CredentialRepo::has_secret(ctx.conn, cid) {
        Ok(true) => {}
        Ok(false) => {
            return Response::error(
                409,
                "that credential has no stored secret; secrets are set in the desktop vault",
            )
        }
        Err(e) => return storage_error(e),
    }
    match CredentialRepo::reveal(ctx.conn, &vault, cid) {
        Ok(Some(secret)) => Response::json(
            200,
            &RevealDto {
                value: secret.to_string(),
            },
        ),
        Ok(None) => Response::error(404, "credential not found"),
        Err(e @ devspace_storage::StorageError::Domain(_)) => Response::error(409, &e.to_string()),
        Err(e) => storage_error(e),
    }
}

fn patch_credential(id: &str, req: &Request, ctx: &Context) -> Response {
    let cid = CredentialId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let ok = serde_json::json!({ "ok": true });
    if let Some(kind_value) = patch.get("kind") {
        let Some(label) = patch.get("label").and_then(Value::as_str) else {
            return Response::error(400, "label is required with kind");
        };
        let Some(kind) = kind_value.as_str().and_then(parse_credential_kind) else {
            return Response::error(
                400,
                "kind must be password, api_key, token, ssh_key or other",
            );
        };
        let username = patch.get("username").and_then(Value::as_str).unwrap_or("");
        let host = patch.get("host").and_then(Value::as_str).unwrap_or("");
        match CredentialRepo::update_meta(ctx.conn, cid, label, kind, username, host) {
            Ok(true) => Response::json(200, &ok),
            Ok(false) => Response::error(404, "credential not found"),
            Err(e) => validation_error(e),
        }
    } else if let Some(label) = patch.get("label").and_then(Value::as_str) {
        // Label only: rename a `.env` block (or turn the default into a named one).
        match CredentialRepo::update_env_block_label(ctx.conn, cid, label) {
            Ok(true) => Response::json(200, &ok),
            Ok(false) => Response::error(404, "credential not found"),
            Err(e) => validation_error(e),
        }
    } else {
        Response::error(400, "nothing to update")
    }
}

fn put_credential_secret(id: &str, req: &Request, ctx: &Context) -> Response {
    let cid = CredentialId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some(value) = patch.get("value").and_then(Value::as_str) else {
        return Response::error(400, "body must contain a string `value`");
    };
    let vault = match unlocked_vault(ctx, req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match CredentialRepo::replace_value(ctx.conn, &vault, cid, value) {
        Ok(true) => Response::json(200, &serde_json::json!({ "ok": true })),
        Ok(false) => Response::error(404, "credential not found"),
        Err(e) => validation_error(e),
    }
}

fn delete_credential(id: &str, ctx: &Context) -> Response {
    let cid = CredentialId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match CredentialRepo::delete(ctx.conn, cid) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

fn vault_status(ctx: &Context) -> Response {
    match VaultRepo::load(ctx.conn) {
        Ok(record) => Response::json(200, &serde_json::json!({ "hasPin": record.is_some() })),
        Err(e) => storage_error(e),
    }
}

fn vault_create(req: &Request, ctx: &Context) -> Response {
    let dto: PinDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let (record, vault) = match devspace_storage::VaultRecord::create(&dto.pin) {
        Ok(v) => v,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    match VaultRepo::create(ctx.conn, &record) {
        Ok(()) => {
            if let Some(cache) = ctx.vault_cache {
                cache.store(&dto.pin, Arc::new(vault));
            }
            Response::json(200, &serde_json::json!({ "ok": true }))
        }
        Err(e @ devspace_storage::StorageError::Domain(_)) => Response::error(409, &e.to_string()),
        Err(e) => storage_error(e),
    }
}

fn vault_unlock(req: &Request, ctx: &Context) -> Response {
    let dto: PinDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let record = match VaultRepo::load(ctx.conn) {
        Ok(Some(r)) => r,
        Ok(None) => return Response::error(409, "no vault PIN has been set yet; choose one first"),
        Err(e) => return storage_error(e),
    };
    match record.unlock(&dto.pin) {
        Ok(vault) => {
            if let Some(cache) = ctx.vault_cache {
                cache.store(&dto.pin, Arc::new(vault));
            }
            Response::json(200, &serde_json::json!({ "ok": true }))
        }
        Err(devspace_storage::VaultError::WrongPin) => Response::error(403, "wrong PIN"),
        Err(devspace_storage::VaultError::InvalidPin) => {
            Response::error(400, "the PIN must be 6 digits")
        }
        Err(e) => Response::error(400, &e.to_string()),
    }
}

fn list_commit_links(req: &Request, ctx: &Context) -> Response {
    let projects = match req.query("projectId") {
        Some(id) => match project_of(ctx, id) {
            Ok(p) => vec![p],
            Err(r) => return r,
        },
        None => match ProjectRepo::list(ctx.conn, true) {
            Ok(p) => p,
            Err(e) => return storage_error(e),
        },
    };
    let mut out: Vec<CommitLinkDto> = Vec::new();
    for p in &projects {
        match CommitLinkRepo::list_for_project(ctx.conn, p.id) {
            Ok(links) => out.extend(links.iter().map(CommitLinkDto::from)),
            Err(e) => return storage_error(e),
        }
    }
    Response::json(200, &out)
}

fn create_commit_links(req: &Request, ctx: &Context) -> Response {
    let dtos: Vec<CommitLinkDto> = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let mut links = Vec::with_capacity(dtos.len());
    for dto in &dtos {
        let id = match id_of(&dto.id) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let task = TaskId(match id_of(&dto.task_id) {
            Ok(v) => v,
            Err(r) => return r,
        });
        let repo = RepoId(match id_of(&dto.repo_id) {
            Ok(v) => v,
            Err(r) => return r,
        });
        let created = if dto.created_at > 0 {
            dto.created_at
        } else {
            ctx.now
        };
        let mut link =
            match CommitLink::new(CommitLinkId(id), task, repo, dto.hash.clone(), created) {
                Ok(l) => l,
                Err(e) => return Response::error(400, &e.to_string()),
            };
        link.status = match parse_link_status(&dto.status) {
            Some(s) => s,
            None => return Response::error(400, "unknown commit link status"),
        };
        link.note = dto.note.clone();
        link.patch_id = dto.patch_id.clone();
        links.push(link);
    }
    match CommitLinkRepo::insert_skipping_existing(ctx.conn, &links) {
        Ok(created) => Response::json(200, &serde_json::json!({ "created": created })),
        Err(devspace_storage::StorageError::CommitLink(e)) => Response::error(400, &e.to_string()),
        Err(e) => storage_error(e),
    }
}

fn patch_commit_link(id: &str, req: &Request, ctx: &Context) -> Response {
    let cid = CommitLinkId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let mut kept = true;
    if let Some(v) = patch.get("hash") {
        let Some(hash) = v.as_str() else {
            return Response::error(400, "hash must be a string");
        };
        let patch_id = patch.get("patchId").and_then(Value::as_str).unwrap_or("");
        match CommitLinkRepo::relink(ctx.conn, cid, hash, patch_id) {
            Ok(true) => {}
            Ok(false) => kept = false,
            Err(e) => return storage_error(e),
        }
    }
    if patch.contains_key("status") || patch.contains_key("note") {
        if !kept {
            // relink dropped the link because the task already has the new commit.
            return Response::json(200, &serde_json::json!({ "ok": true, "kept": false }));
        }
        let existing = match CommitLinkRepo::get(ctx.conn, cid) {
            Ok(Some(l)) => l,
            Ok(None) => return Response::error(404, "commit link not found"),
            Err(e) => return storage_error(e),
        };
        let status = match patch.get("status") {
            None => existing.status,
            Some(v) => match v.as_str().and_then(parse_link_status) {
                Some(s) => s,
                None => return Response::error(400, "unknown commit link status"),
            },
        };
        let note: Option<&str> = match patch.get("note") {
            None => existing.note.as_deref(),
            Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.as_str()),
            Some(_) => return Response::error(400, "note must be a string or null"),
        };
        if let Err(e) = CommitLinkRepo::update_status_and_note(ctx.conn, cid, status, note) {
            return storage_error(e);
        }
    }
    Response::json(200, &serde_json::json!({ "ok": true, "kept": kept }))
}

fn delete_commit_link(id: &str, ctx: &Context) -> Response {
    let cid = CommitLinkId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match CommitLinkRepo::delete(ctx.conn, cid) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

fn list_timesheet(id: &str, req: &Request, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let month = match req.query("month") {
        Some(m) => {
            if !valid_month(m) {
                return Response::error(400, "month must look like 2026-01");
            }
            m.to_owned()
        }
        None => month_of(ctx.now),
    };
    let rows = match TimesheetRepo::rows(ctx.conn, project.id, &month) {
        Ok(r) => r,
        Err(e) => return storage_error(e),
    };
    let dtos: Vec<TimesheetRowDto> = rows
        .iter()
        .map(|r| TimesheetRowDto {
            id: format!("{month}:{}", r.key),
            project_id: project.id.0.to_string(),
            month: month.clone(),
            title: r.title.clone(),
            date_from: r.date_from.clone(),
            date_to: r.date_to.clone(),
            hours: r.hours,
            commit_count: r.commits.len(),
        })
        .collect();
    Response::json(200, &dtos)
}

// ---- project folder, repos ----

fn get_project_folder(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match ProjectFolderRepo::get(ctx.conn, project.id) {
        Ok(path) => Response::json(200, &serde_json::json!({ "path": path })),
        Err(e) => storage_error(e),
    }
}

fn put_project_folder(id: &str, req: &Request, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some(path) = patch.get("path").and_then(Value::as_str) else {
        return Response::error(400, "body must contain a string `path`");
    };
    match ProjectFolderRepo::set(ctx.conn, project.id, path) {
        Ok(()) => Response::json(200, &serde_json::json!({ "path": path })),
        Err(e) => storage_error(e),
    }
}

fn delete_project_folder(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match ProjectFolderRepo::clear(ctx.conn, project.id) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

fn create_repo(project_id: &str, req: &Request, ctx: &Context) -> Response {
    let project = match project_of(ctx, project_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let dto: RepoDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let id = match id_of(&dto.id) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let repo = match Repo::new(RepoId(id), project.id, dto.path, dto.name) {
        Ok(r) => r,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    match RepoRepo::insert(ctx.conn, &repo) {
        Ok(()) => Response::json(201, &RepoDto::from(&repo)),
        Err(e) => storage_error(e),
    }
}

fn delete_repo(id: &str, ctx: &Context) -> Response {
    let rid = RepoId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match RepoRepo::delete(ctx.conn, rid) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

// ---- single note, attachment upload and content ----

fn get_note(id: &str, ctx: &Context) -> Response {
    let nid = NoteId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match NoteRepo::get(ctx.conn, nid) {
        Ok(Some(note)) => Response::json(
            200,
            &NoteDto::from_note(&note, read_body_text(ctx.objects, &note.file_path)),
        ),
        Ok(None) => Response::error(404, "note not found"),
        Err(e) => storage_error(e),
    }
}

fn delete_note(id: &str, ctx: &Context) -> Response {
    let nid = NoteId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let note = match NoteRepo::get(ctx.conn, nid) {
        Ok(Some(n)) => n,
        Ok(None) => return Response::error(404, "note not found"),
        Err(e) => return storage_error(e),
    };
    if let Err(e) = NoteRepo::delete(ctx.conn, nid) {
        return storage_error(e);
    }
    let _ = ctx.objects.delete(&note.file_path);
    Response::json(200, &serde_json::json!({ "ok": true }))
}

/// Validates an attachment upload's project, query parameters and task link
/// and builds the row to insert. Shared by the buffered `handle` path and the
/// streaming HTTP path so both reject the same requests the same way.
fn prepare_attachment_upload(
    project_id: &str,
    req: &Request,
    ctx: &Context,
) -> Result<Attachment, Response> {
    let project = project_of(ctx, project_id)?;
    let id = match req.query("id").map(id_of) {
        Some(Ok(v)) => v,
        Some(Err(r)) => return Err(r),
        None => return Err(Response::error(400, "id query parameter is required")),
    };
    let Some(name) = req.query("name") else {
        return Err(Response::error(400, "name query parameter is required"));
    };
    let task_id = match req.query("taskId") {
        Some(text) => {
            let tid = TaskId(id_of(text)?);
            match TaskRepo::get(ctx.conn, tid) {
                Ok(Some(task)) if task.project_id == project.id => Some(tid),
                Ok(Some(_)) => return Err(Response::error(400, "task belongs to another project")),
                Ok(None) => return Err(Response::error(400, "task not found")),
                Err(e) => return Err(storage_error(e)),
            }
        }
        None => None,
    };
    let key = object_key(&project.name, "attachments", &sanitize_file_name(name));
    let mut attachment = Attachment::new(
        AttachmentId(id),
        project.id,
        name.to_owned(),
        key,
        false,
        ctx.now,
    )
    .map_err(|e| Response::error(400, &e.to_string()))?;
    attachment.task_id = task_id;
    Ok(attachment)
}

/// Inserts the attachment row after its bytes are stored and builds the 201
/// response, removing the stored object when the row cannot be written.
fn finish_attachment_upload(ctx: &Context, attachment: &Attachment, size: u64) -> Response {
    if let Err(e) = AttachmentRepo::insert(ctx.conn, attachment, size) {
        let _ = ctx.objects.delete(&attachment.file_path);
        return storage_error(e);
    }
    Response::json(
        201,
        &AttachmentDto {
            id: attachment.id.0.to_string(),
            project_id: attachment.project_id.0.to_string(),
            task_id: attachment.task_id.map(|t| t.0.to_string()),
            name: attachment.name.clone(),
            object_key: Some(attachment.file_path.clone()),
            size_bytes: size,
            is_linked: false,
            created_at: attachment.created_at,
        },
    )
}

fn upload_attachment(project_id: &str, req: &Request, ctx: &Context) -> Response {
    let attachment = match prepare_attachment_upload(project_id, req, ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let size = req.body.len() as u64;
    let mut reader = req.body.as_slice();
    if let Err(e) = ctx.objects.put(&attachment.file_path, &mut reader, size) {
        return storage_error(e);
    }
    finish_attachment_upload(ctx, &attachment, size)
}

fn delete_attachment(id: &str, ctx: &Context) -> Response {
    let aid = AttachmentId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let attachment = match AttachmentRepo::get(ctx.conn, aid) {
        Ok(Some(a)) => a,
        Ok(None) => return Response::error(404, "attachment not found"),
        Err(e) => return storage_error(e),
    };
    if let Err(e) = AttachmentRepo::delete(ctx.conn, aid) {
        return storage_error(e);
    }
    let _ = ctx.objects.delete(&attachment.file_path);
    Response::json(200, &serde_json::json!({ "ok": true }))
}

/// Stored size of one attachment, used as the download's `Content-Length`.
/// `AttachmentRepo::get` does not return sizes, so look it up in the
/// project's size listing; `None` falls back to a chunked response.
fn attachment_size(ctx: &Context, attachment: &Attachment) -> Result<Option<usize>, Response> {
    let listed = AttachmentRepo::list_for_project_with_sizes(ctx.conn, attachment.project_id)
        .map_err(storage_error)?;
    Ok(listed
        .into_iter()
        .find(|(a, _)| a.id == attachment.id)
        .and_then(|(_, size)| usize::try_from(size).ok()))
}

fn attachment_content(id: &str, ctx: &Context) -> Response {
    let aid = AttachmentId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let attachment = match AttachmentRepo::get(ctx.conn, aid) {
        Ok(Some(a)) => a,
        Ok(None) => return Response::error(404, "attachment not found"),
        Err(e) => return storage_error(e),
    };
    let size = match attachment_size(ctx, &attachment) {
        Ok(size) => size,
        Err(r) => return r,
    };
    let reader = match ctx.objects.get(&attachment.file_path) {
        Ok(r) => r,
        Err(_) => return Response::error(404, "attachment contents not found"),
    };
    Response::stream(200, "application/octet-stream", reader, size)
}

// ---- issue links ----

fn list_issue_links(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match IssueLinkRepo::list_for_project(ctx.conn, project.id) {
        Ok(links) => Response::json(
            200,
            &links.iter().map(IssueLinkDto::from).collect::<Vec<_>>(),
        ),
        Err(e) => storage_error(e),
    }
}

fn put_issue_link(id: &str, req: &Request, ctx: &Context) -> Response {
    let tid = TaskId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match TaskRepo::get(ctx.conn, tid) {
        Ok(Some(_)) => {}
        Ok(None) => return Response::error(404, "task not found"),
        Err(e) => return storage_error(e),
    }
    let dto: IssueLinkDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let repo = RepoId(match id_of(&dto.repo_id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let link = IssueLink {
        task_id: tid,
        repo_id: repo,
        number: dto.number,
        issue_id: dto.issue_id,
        remote_updated: dto.remote_updated.clone(),
    };
    match IssueLinkRepo::set(ctx.conn, &link) {
        Ok(()) => Response::json(200, &IssueLinkDto::from(&link)),
        Err(e) => storage_error(e),
    }
}

fn patch_issue_link(id: &str, req: &Request, ctx: &Context) -> Response {
    let tid = TaskId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let patch = match body_object(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some(remote_updated) = patch.get("remoteUpdated").and_then(Value::as_str) else {
        return Response::error(400, "body must contain a string `remoteUpdated`");
    };
    match IssueLinkRepo::set_remote_updated(ctx.conn, tid, remote_updated) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

fn delete_issue_link(id: &str, ctx: &Context) -> Response {
    let tid = TaskId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match IssueLinkRepo::remove(ctx.conn, tid) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

// ---- run commands ----

fn build_run_command(dto: &RunCommandDto, project: ProjectId) -> Result<RunCommand, String> {
    let id = dto
        .id
        .parse::<i64>()
        .map_err(|_| "run-command id must be a number".to_owned())?;
    let mut command = RunCommand::new(
        RunCommandId(id),
        project,
        dto.name.trim(),
        dto.command.trim(),
    )
    .map_err(|e| e.to_string())?;
    command.cwd = dto
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(command)
}

fn list_run_commands(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match RunCommandRepo::list_for_project(ctx.conn, project.id) {
        Ok(cmds) => Response::json(
            200,
            &cmds.iter().map(RunCommandDto::from).collect::<Vec<_>>(),
        ),
        Err(e) => storage_error(e),
    }
}

fn create_run_command(req: &Request, ctx: &Context) -> Response {
    let dto: RunCommandDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let project = match project_of(ctx, &dto.project_id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let command = match build_run_command(&dto, project.id) {
        Ok(c) => c,
        Err(message) => return Response::error(400, &message),
    };
    match RunCommandRepo::insert(ctx.conn, &command) {
        Ok(()) => Response::json(201, &RunCommandDto::from(&command)),
        Err(e) => storage_error(e),
    }
}

fn update_run_command(id: &str, req: &Request, ctx: &Context) -> Response {
    let rid = RunCommandId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let existing = match RunCommandRepo::get(ctx.conn, rid) {
        Ok(Some(c)) => c,
        Ok(None) => return Response::error(404, "run command not found"),
        Err(e) => return storage_error(e),
    };
    let mut dto: RunCommandDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    dto.id = existing.id.0.to_string();
    let command = match build_run_command(&dto, existing.project_id) {
        Ok(c) => c,
        Err(message) => return Response::error(400, &message),
    };
    match RunCommandRepo::update(ctx.conn, &command) {
        Ok(()) => Response::json(200, &RunCommandDto::from(&command)),
        Err(e) => storage_error(e),
    }
}

fn delete_run_command(id: &str, ctx: &Context) -> Response {
    let rid = RunCommandId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    match RunCommandRepo::delete(ctx.conn, rid) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

// ---- palette search ----

fn note_hit_dto(h: &devspace_storage::NoteHit) -> NoteHitDto {
    NoteHitDto {
        note_id: h.note_id.0.to_string(),
        project_id: h.project_id.0.to_string(),
        project_name: h.project_name.clone(),
        task_id: h.task_id.map(|t| t.0.to_string()),
        title: h.title.clone(),
    }
}

fn search(req: &Request, ctx: &Context) -> Response {
    let query = req.query("q").unwrap_or("");
    let limit = req
        .query("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 200);
    let note_text_limit = req
        .query("noteTextLimit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(12)
        .min(100);
    let tasks = match TaskRepo::search_titles(ctx.conn, query, limit) {
        Ok(hits) => hits,
        Err(e) => return storage_error(e),
    };
    let notes = match NoteRepo::search_titles(ctx.conn, query, limit) {
        Ok(hits) => hits,
        Err(e) => return storage_error(e),
    };
    let skip: Vec<NoteId> = notes.iter().map(|h| h.note_id).collect();
    let note_text =
        match NoteRepo::search_contents(ctx.conn, ctx.objects, query, &skip, note_text_limit) {
            Ok(hits) => hits,
            Err(e) => return storage_error(e),
        };
    Response::json(
        200,
        &SearchDto {
            tasks: tasks
                .iter()
                .map(|h| TaskHitDto {
                    task_id: h.task_id.0.to_string(),
                    project_id: h.project_id.0.to_string(),
                    project_name: h.project_name.clone(),
                    title: h.title.clone(),
                })
                .collect(),
            notes: notes.iter().map(note_hit_dto).collect(),
            note_text: note_text
                .iter()
                .map(|h| NoteTextHitDto {
                    hit: note_hit_dto(&h.hit),
                    snippet: h.snippet.clone(),
                })
                .collect(),
        },
    )
}

// ---- timesheet ----

fn get_timesheet_settings(ctx: &Context) -> Response {
    match TimesheetRepo::settings(ctx.conn) {
        Ok(settings) => Response::json(200, &TimesheetSettingsDto::from(&settings)),
        Err(e) => storage_error(e),
    }
}

fn put_timesheet_settings(req: &Request, ctx: &Context) -> Response {
    let dto: TimesheetSettingsDto = match body_json(req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match TimesheetRepo::save_settings(ctx.conn, &dto.to_settings()) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

fn get_timesheet_month(month: &str, ctx: &Context) -> Response {
    if !valid_month(month) {
        return Response::error(400, "month must look like 2026-01");
    }
    let remarks = match TimesheetRepo::remarks(ctx.conn, month) {
        Ok(r) => r,
        Err(e) => return storage_error(e),
    };
    let projects = match ProjectRepo::list(ctx.conn, false) {
        Ok(p) => p,
        Err(e) => return storage_error(e),
    };
    let mut tables = Vec::with_capacity(projects.len());
    for project in &projects {
        let rows = match TimesheetRepo::rows(ctx.conn, project.id, month) {
            Ok(r) => r,
            Err(e) => return storage_error(e),
        };
        tables.push(TimesheetTableDto {
            project_id: project.id.0.to_string(),
            rows: rows.iter().map(TimesheetRowFullDto::from).collect(),
        });
    }
    Response::json(
        200,
        &TimesheetMonthDto {
            saved: remarks.is_some(),
            remarks: remarks.unwrap_or_default(),
            tables,
        },
    )
}

fn put_timesheet_month(month: &str, req: &Request, ctx: &Context) -> Response {
    if !valid_month(month) {
        return Response::error(400, "month must look like 2026-01");
    }
    let value: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return Response::error(400, "body must be valid JSON in the expected shape"),
    };
    let remarks = value.get("remarks").and_then(Value::as_str).unwrap_or("");
    let Some(tables_value) = value.get("tables") else {
        return Response::error(400, "body must contain `tables`");
    };
    let tables_dto: Vec<TimesheetTableDto> = match serde_json::from_value(tables_value.clone()) {
        Ok(v) => v,
        Err(_) => return Response::error(400, "body must be valid JSON in the expected shape"),
    };
    let mut tables: Vec<(ProjectId, Vec<TimesheetRow>)> = Vec::with_capacity(tables_dto.len());
    for table in &tables_dto {
        let project = ProjectId(match id_of(&table.project_id) {
            Ok(v) => v,
            Err(r) => return r,
        });
        tables.push((
            project,
            table.rows.iter().map(TimesheetRowFullDto::to_row).collect(),
        ));
    }
    match TimesheetRepo::save_month(ctx.conn, month, remarks, &tables) {
        Ok(()) => Response::json(200, &serde_json::json!({ "ok": true })),
        Err(e) => storage_error(e),
    }
}

// ---- the HTTP loop (shared with tests) ----

fn system_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// How many idle MySQL connections the server keeps for reuse. Opening a
/// connection over a tunnel costs a handshake round-trip per request, so
/// requests reuse them instead.
const MAX_POOLED_CONNECTIONS: usize = 16;

struct Shared {
    storage: Storage,
    /// Optional static fallback token and the account it acts as.
    static_auth: Option<(Secret<String>, i64)>,
    /// Idle connections, ready for the next request. A panic while the lock
    /// is held cannot leave the list half-written, so poisoning is ignored.
    pool: std::sync::Mutex<Vec<Connection>>,
    vault: VaultCache,
    sessions: SessionCache,
    android_nonces: AndroidNonceCache,
}

/// A request's authenticated identity.
struct AuthUser {
    user_id: i64,
}

impl Shared {
    /// Opens or reuses a connection. The caller sets `set_user` for the
    /// authenticated account before touching user-scoped data. A pooled
    /// connection is pinged first: the database is remote (over a tunnel),
    /// so an idle connection may already have been dropped, and reusing it
    /// would fail the request's first statement instead of reconnecting.
    fn checkout(&self) -> Result<Connection, devspace_storage::StorageError> {
        loop {
            let pooled = self.pool.lock().unwrap_or_else(|e| e.into_inner()).pop();
            match pooled {
                Some(conn) if conn.ping() => return Ok(conn),
                Some(_) => continue,
                None => return self.storage.connect(),
            }
        }
    }

    fn checkin(&self, conn: Connection) {
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < MAX_POOLED_CONNECTIONS {
            pool.push(conn);
        }
    }

    /// Resolves the request's bearer token: the optional static fallback token,
    /// or a session token (cached in memory, falling back to the `sessions`
    /// table). Returns `Ok(None)` when the request has no valid credentials.
    fn authenticate(&self, req: &Request) -> Result<Option<AuthUser>, Response> {
        let Some(token) = bearer_token(req) else {
            return Ok(None);
        };
        if let Some((static_token, user_id)) = &self.static_auth {
            if constant_time_eq(token.as_bytes(), static_token.as_bytes()) {
                return Ok(Some(AuthUser { user_id: *user_id }));
            }
        }
        let hash = hash_token(token);
        if let Some((session_id, user_id, touch_due)) = self.sessions.get(&hash) {
            if touch_due {
                if let Ok(conn) = self.checkout() {
                    let _ = SessionRepo::touch(&conn, session_id, system_now());
                    self.checkin(conn);
                }
            }
            return Ok(Some(AuthUser { user_id }));
        }
        let conn = self.checkout().map_err(|e| {
            tracing::error!(error = %e, "database connection failed");
            Response::error(500, "database connection failed")
        })?;
        let found = SessionRepo::find_active(&conn, &hash);
        self.checkin(conn);
        match found {
            Ok(Some(session)) => {
                self.sessions.insert(&hash, session.id, session.user_id);
                Ok(Some(AuthUser {
                    user_id: session.user_id,
                }))
            }
            Ok(None) => Ok(None),
            Err(e) => {
                tracing::error!(error = %e, "session lookup failed");
                Err(Response::error(500, "storage error"))
            }
        }
    }
}

/// Serves the API on an already-bound `tiny_http::Server`. `static_auth` is
/// the optional static `api_token` fallback (token + account id); normal
/// sign-in uses per-device sessions created by the Google sign-in endpoints.
/// Each request runs on its own thread and reuses a pooled connection. Never
/// logs headers, bodies, tokens, PINs or sign-in codes. Returns when the
/// server stops (tests call `Server::unblock`); dropping the pooled
/// connections closes them.
pub fn serve_on(
    server: Arc<tiny_http::Server>,
    storage: Storage,
    static_auth: Option<(Secret<String>, i64)>,
) {
    let shared = Arc::new(Shared {
        storage,
        static_auth,
        pool: std::sync::Mutex::new(Vec::new()),
        vault: VaultCache::default(),
        sessions: SessionCache::default(),
        android_nonces: AndroidNonceCache::default(),
    });
    // Warm one connection so the first request does not pay the handshake.
    if let Ok(conn) = shared.storage.connect() {
        shared.checkin(conn);
    }
    loop {
        match server.recv() {
            Ok(request) => {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || serve_request(&shared, request));
            }
            Err(e) => {
                // `Server::unblock()` (tests) and fatal listener errors both
                // end the loop.
                tracing::debug!(error = %e, "server stopped accepting");
                break;
            }
        }
    }
}

fn is_attachment_upload(req: &Request) -> bool {
    req.method == "POST"
        && req.segments.len() == 3
        && req.segments[0] == "projects"
        && req.segments[2] == "attachments"
}

fn body_limit(req: &Request) -> usize {
    if is_attachment_upload(req) {
        MAX_UPLOAD_BYTES
    } else {
        MAX_BODY_BYTES
    }
}

/// The handler context for one request; `user_id` is 0 for public routes.
fn request_context<'a>(shared: &'a Shared, conn: &'a Connection, user_id: i64) -> Context<'a> {
    Context {
        conn,
        objects: &*shared.storage.objects,
        now: system_now(),
        user_id,
        vault_cache: Some(&shared.vault),
        sessions: Some(&shared.sessions),
        google: shared.storage.google.as_ref(),
        device_google: shared.storage.device_google.as_ref(),
        google_web_client_id: shared.storage.google_web_client_id.as_deref(),
        android_nonces: Some(&shared.android_nonces),
    }
}

/// Streams an attachment upload from the HTTP connection straight into object
/// storage instead of buffering up to 256 MiB in memory. The caller has
/// already checked the bearer token, resolved `user_id` and checked the
/// declared length.
fn stream_attachment_upload(
    shared: &Shared,
    conn: &Connection,
    probe: &Request,
    request: &mut tiny_http::Request,
    len: usize,
    user_id: i64,
) -> Response {
    let Some(project_id) = probe.segments.get(1) else {
        return Response::error(404, "not found");
    };
    let ctx = request_context(shared, conn, user_id);
    let attachment = match prepare_attachment_upload(project_id, probe, &ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    let mut reader = request.as_reader();
    if let Err(e) = ctx
        .objects
        .put(&attachment.file_path, &mut reader, len as u64)
    {
        return storage_error(e);
    }
    finish_attachment_upload(&ctx, &attachment, len as u64)
}

fn serve_request(shared: &Shared, mut request: tiny_http::Request) {
    let method = request.method().as_str().to_ascii_uppercase();
    let url = request.url().to_owned();
    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|h| {
            (
                h.field.as_str().as_str().to_lowercase(),
                h.value.as_str().to_owned(),
            )
        })
        .collect();
    let probe = Request::new(&method, &url, headers.clone(), Vec::new());
    // Health and the sign-in endpoints are public; everything else needs a
    // valid bearer token before any body is read or any work is done.
    let public = is_public_route(&probe);
    let auth = if public {
        None
    } else {
        match shared.authenticate(&probe) {
            Ok(Some(auth)) => Some(auth),
            Ok(None) => {
                tracing::info!(method = %probe.method, path = %probe.path, status = 401, "request");
                respond(
                    request,
                    Response::error(401, "missing or invalid bearer token"),
                );
                return;
            }
            Err(resp) => {
                tracing::info!(method = %probe.method, path = %probe.path, status = resp.status, "request");
                respond(request, resp);
                return;
            }
        }
    };
    let user_id = auth.as_ref().map(|a| a.user_id).unwrap_or(0);
    let limit = body_limit(&probe);
    let declared_length = request.body_length();
    if declared_length.is_some_and(|len| len > limit) {
        tracing::info!(method = %probe.method, path = %probe.path, status = 413, "request");
        respond(request, Response::error(413, "request body too large"));
        return;
    }
    if !public && is_attachment_upload(&probe) {
        let Some(len) = declared_length else {
            tracing::info!(method = %probe.method, path = %probe.path, status = 411, "request");
            respond(
                request,
                Response::error(411, "Content-Length is required for attachment uploads"),
            );
            return;
        };
        let resp = match shared.checkout() {
            Ok(conn) => {
                conn.set_user(Some(user_id));
                let resp =
                    stream_attachment_upload(shared, &conn, &probe, &mut request, len, user_id);
                shared.checkin(conn);
                resp
            }
            Err(e) => {
                tracing::error!(error = %e, "database connection failed");
                Response::error(500, "database connection failed")
            }
        };
        tracing::info!(method = %probe.method, path = %probe.path, status = resp.status, "request");
        respond(request, resp);
        return;
    }
    let mut body = Vec::new();
    let read = request
        .as_reader()
        .take((limit + 1) as u64)
        .read_to_end(&mut body);
    if read.is_err() || body.len() > limit {
        tracing::info!(method = %probe.method, path = %probe.path, status = 413, "request");
        respond(request, Response::error(413, "request body too large"));
        return;
    }
    let req = Request::new(&method, &url, headers, body);
    let resp = match shared.checkout() {
        Ok(conn) => {
            conn.set_user(if public { None } else { Some(user_id) });
            let resp = handle(&req, &request_context(shared, &conn, user_id));
            shared.checkin(conn);
            resp
        }
        Err(e) => {
            tracing::error!(error = %e, "database connection failed");
            Response::error(500, "database connection failed")
        }
    };
    tracing::info!(method = %req.method, path = %req.path, status = resp.status, "request");
    respond(request, resp);
}

fn respond(request: tiny_http::Request, resp: Response) {
    let Response {
        status,
        body,
        binary,
        content_type,
        stream,
    } = resp;
    let (reader, len): (Box<dyn Read + Send>, Option<usize>) = if let Some(stream) = stream {
        (stream.reader, stream.len)
    } else if let Some(bytes) = binary {
        let len = bytes.len();
        (Box::new(std::io::Cursor::new(bytes)), Some(len))
    } else {
        let bytes = body.into_bytes();
        let len = bytes.len();
        (Box::new(std::io::Cursor::new(bytes)), Some(len))
    };
    let mut response =
        tiny_http::Response::new(tiny_http::StatusCode(status), Vec::new(), reader, len, None)
            // tiny_http switches to chunked encoding at 32 KiB by default; keep the
            // declared Content-Length for streamed downloads instead.
            .with_chunked_threshold(usize::MAX);
    if let Ok(header) = tiny_http::Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
    {
        response.add_header(header);
    }
    let _ = request.respond(response);
}

#[cfg(test)]
mod tests {
    use super::*;
    use devspace_storage::{scratch_connection, MemoryObjectStore, VaultRecord};
    use std::sync::Arc;

    fn ctx_parts<'a>(conn: &'a Connection, objects: &'a dyn ObjectStore) -> Context<'a> {
        let user_id = UserRepo::find_by_email(conn, "test@example.com")
            .unwrap()
            .unwrap()
            .id;
        Context {
            conn,
            objects,
            now: 1_800_000_000,
            user_id,
            vault_cache: None,
            sessions: None,
            google: None,
            device_google: None,
            google_web_client_id: None,
            android_nonces: None,
        }
    }

    fn req(method: &str, path: &str, body: &str) -> Request {
        Request::new(method, path, vec![], body.as_bytes().to_vec())
    }

    fn req_with(method: &str, path: &str, headers: Vec<(&str, &str)>, body: &str) -> Request {
        Request::new(
            method,
            path,
            headers
                .into_iter()
                .map(|(n, v)| (n.to_owned(), v.to_owned()))
                .collect(),
            body.as_bytes().to_vec(),
        )
    }

    fn json_body(resp: &Response) -> Value {
        serde_json::from_str(&resp.body).unwrap()
    }

    #[test]
    fn bearer_auth_is_required_and_exact() {
        let token = "s3cret-token";
        let ok = req_with(
            "GET",
            "/projects",
            vec![("Authorization", "Bearer s3cret-token")],
            "",
        );
        assert!(authorized(&ok, token));
        let no_header = req("GET", "/projects", "");
        assert!(!authorized(&no_header, token));
        let wrong = req_with(
            "GET",
            "/projects",
            vec![("Authorization", "Bearer s3cret-tokeN")],
            "",
        );
        assert!(!authorized(&wrong, token));
        let basic = req_with(
            "GET",
            "/projects",
            vec![("Authorization", "Basic s3cret-token")],
            "",
        );
        assert!(!authorized(&basic, token));
        let extra = req_with(
            "GET",
            "/projects",
            vec![("Authorization", "Bearer s3cret-token x")],
            "",
        );
        assert!(!authorized(&extra, token));
    }

    #[test]
    fn dispatch_keeps_health_public_and_guards_data_routes() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let token = "api-token-for-tests";
        let store: &dyn ObjectStore = &objects;

        let health_req = req("GET", "/health", "");
        let health_resp = dispatch(&health_req, token, store, 1, 5, || {
            Err(devspace_storage::StorageError::Domain(anyhow::anyhow!(
                "health must not connect"
            )))
        });
        assert_eq!(health_resp.status, 200);
        assert_eq!(json_body(&health_resp)["ok"], true);

        let no_token = req("GET", "/projects?includeArchived=true", "");
        let denied = dispatch(&no_token, token, store, 1, 5, || {
            Err(devspace_storage::StorageError::Domain(anyhow::anyhow!(
                "unauthorized requests must not connect"
            )))
        });
        assert_eq!(denied.status, 401);

        let ok = req_with(
            "GET",
            "/projects?includeArchived=true",
            vec![("Authorization", &format!("Bearer {token}"))],
            "",
        );
        // A failing connector surfaces as 500 without leaking details.
        let no_db = dispatch(&ok, token, store, 1, 5, || {
            Err(devspace_storage::StorageError::Domain(anyhow::anyhow!(
                "internal detail that must not reach the client"
            )))
        });
        assert_eq!(no_db.status, 500);
        assert!(!no_db.body.contains("internal detail"));

        // With a scoped connection the route runs normally.
        let works = dispatch(&ok, token, store, 1, 5, || {
            let conn = scratch_connection();
            Ok(conn)
        });
        assert_eq!(works.status, 200);
        drop(conn);
    }

    #[test]
    fn month_helpers() {
        assert_eq!(month_of(0), "1970-01");
        // 2026-01-31T23:59:59Z
        assert_eq!(month_of(1_769_903_999), "2026-01");
        // 2024-02-29T12:00:00Z (leap day)
        assert_eq!(month_of(1_709_208_000), "2024-02");
        assert!(valid_month("2026-01"));
        assert!(!valid_month("2026-13"));
        assert!(!valid_month("2026-1"));
        assert!(!valid_month("20x6-01"));
    }

    #[test]
    fn projects_tasks_and_subtasks_round_trip() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);

        let created = handle(
            &req(
                "POST",
                "/projects",
                r#"{"id":"10","name":"DevSpace","description":"Workspace","archived":false,"createdAt":100,"updatedAt":100}"#,
            ),
            &c,
        );
        assert_eq!(created.status, 201, "{}", created.body);
        assert_eq!(json_body(&created)["id"], "10");

        let listed = handle(&req("GET", "/projects?includeArchived=true", ""), &c);
        assert_eq!(listed.status, 200);
        assert_eq!(json_body(&listed).as_array().unwrap().len(), 1);

        let archived = handle(&req("PATCH", "/projects/10", r#"{"archived":true}"#), &c);
        assert_eq!(archived.status, 200);
        assert_eq!(json_body(&archived)["archived"], true);
        let visible = handle(&req("GET", "/projects", ""), &c);
        assert_eq!(json_body(&visible).as_array().unwrap().len(), 0);

        let task = handle(
            &req(
                "POST",
                "/tasks",
                r#"{"id":"20","projectId":"10","parentId":null,"title":"Ship it","status":"todo","priority":"high","dueAt":123,"branch":"main","tags":["mobile","Mobile","api"],"createdAt":200,"updatedAt":200}"#,
            ),
            &c,
        );
        assert_eq!(task.status, 201, "{}", task.body);
        let task_json = json_body(&task);
        // First spelling of a tag wins; duplicates ignoring case are dropped.
        assert_eq!(task_json["tags"], serde_json::json!(["api", "mobile"]));

        let patched = handle(
            &req(
                "PATCH",
                "/tasks/20",
                r#"{"status":"in_progress","tags":["api","ux"],"branch":null}"#,
            ),
            &c,
        );
        assert_eq!(patched.status, 200, "{}", patched.body);
        let pj = json_body(&patched);
        assert_eq!(pj["status"], "in_progress");
        assert_eq!(pj["tags"], serde_json::json!(["api", "ux"]));
        assert_eq!(pj["branch"], Value::Null);

        let bad_tag = handle(&req("PATCH", "/tasks/20", r#"{"tags":["a,b"]}"#), &c);
        assert_eq!(bad_tag.status, 400);

        let sub = handle(
            &req(
                "POST",
                "/tasks",
                r#"{"id":"21","projectId":"10","parentId":"20","title":"Subtask","status":"todo","priority":"low"}"#,
            ),
            &c,
        );
        assert_eq!(sub.status, 201, "{}", sub.body);

        // A task cannot become its own subtask or move under its own child.
        let cycle = handle(&req("PATCH", "/tasks/20", r#"{"parentId":"21"}"#), &c);
        assert_eq!(cycle.status, 400, "{}", cycle.body);
        let self_parent = handle(&req("PATCH", "/tasks/20", r#"{"parentId":"20"}"#), &c);
        assert_eq!(self_parent.status, 400);

        let tasks = handle(&req("GET", "/projects/10/tasks", ""), &c);
        assert_eq!(tasks.status, 200);
        let arr = json_body(&tasks);
        assert_eq!(arr.as_array().unwrap().len(), 2);
        assert!(arr
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["issueNumber"].is_null()));

        // Deleting a parent removes its subtasks too.
        let deleted = handle(&req("DELETE", "/tasks/20", ""), &c);
        assert_eq!(deleted.status, 200, "{}", deleted.body);
        let left = handle(&req("GET", "/projects/10/tasks", ""), &c);
        assert_eq!(json_body(&left).as_array().unwrap().len(), 0);
        assert_eq!(handle(&req("DELETE", "/tasks/20", ""), &c).status, 404);
    }

    #[test]
    fn unknown_routes_and_bad_ids_are_404_and_400() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);
        assert_eq!(handle(&req("GET", "/nope", ""), &c).status, 404);
        assert_eq!(
            handle(&req("GET", "/projects/abc/tasks", ""), &c).status,
            400
        );
        assert_eq!(
            handle(&req("GET", "/projects/99/tasks", ""), &c).status,
            404
        );
        assert_eq!(
            handle(&req("POST", "/projects", "not json"), &c).status,
            400
        );
    }

    #[test]
    fn notes_store_and_read_their_markdown_body() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);
        assert_eq!(
            handle(&req("POST", "/projects", r#"{"id":"1","name":"P"}"#), &c).status,
            201
        );
        assert_eq!(
            handle(
                &req(
                    "POST",
                    "/tasks",
                    r#"{"id":"2","projectId":"1","title":"Task"}"#
                ),
                &c
            )
            .status,
            201
        );

        let note = handle(
            &req(
                "POST",
                "/notes",
                r##"{"id":"3","projectId":"1","taskId":"2","kind":"note","title":"Task","body":"# Hello\n\n- [ ] a thing"}"##,
            ),
            &c,
        );
        assert_eq!(note.status, 201, "{}", note.body);
        let nj = json_body(&note);
        assert_eq!(nj["body"], "# Hello\n\n- [ ] a thing");
        let key = nj["objectKey"].as_str().unwrap().to_owned();

        let listed = handle(&req("GET", "/projects/1/notes", ""), &c);
        let arr = json_body(&listed);
        assert_eq!(arr.as_array().unwrap().len(), 1);
        assert_eq!(arr[0]["body"], "# Hello\n\n- [ ] a thing");
        assert_eq!(arr[0]["taskId"], "2");

        let patched = handle(
            &req(
                "PATCH",
                "/notes/3",
                r#"{"body":"updated","title":"Task 2","kind":"todo"}"#,
            ),
            &c,
        );
        assert_eq!(patched.status, 200, "{}", patched.body);
        assert_eq!(json_body(&patched)["body"], "updated");
        assert!(
            ObjectStore::get(&objects, &key).is_ok(),
            "object stays under the same key"
        );
        assert_eq!(
            handle(&req("PATCH", "/notes/99", r#"{"body":"x"}"#), &c).status,
            404
        );
    }

    #[test]
    fn deleting_a_task_tree_removes_its_note_objects() {
        let conn = scratch_connection();
        let objects = Arc::new(MemoryObjectStore::default());
        let c = ctx_parts(&conn, objects.as_ref());
        assert_eq!(
            handle(&req("POST", "/projects", r#"{"id":"1","name":"P"}"#), &c).status,
            201
        );
        handle(
            &req(
                "POST",
                "/tasks",
                r#"{"id":"2","projectId":"1","title":"Root"}"#,
            ),
            &c,
        );
        handle(
            &req(
                "POST",
                "/tasks",
                r#"{"id":"3","projectId":"1","parentId":"2","title":"Child"}"#,
            ),
            &c,
        );
        let note = handle(
            &req(
                "POST",
                "/notes",
                r#"{"id":"4","projectId":"1","taskId":"3","title":"Child","body":"x"}"#,
            ),
            &c,
        );
        let key = json_body(&note)["objectKey"].as_str().unwrap().to_owned();
        let store: &dyn ObjectStore = objects.as_ref();

        assert_eq!(handle(&req("DELETE", "/tasks/2", ""), &c).status, 200);
        assert!(
            ObjectStore::get(store, &key).is_err(),
            "note object deleted"
        );
        assert_eq!(
            json_body(&handle(&req("GET", "/projects/1/notes", ""), &c))
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn credential_metadata_only_and_pin_reveal() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);
        handle(&req("POST", "/projects", r#"{"id":"1","name":"P"}"#), &c);

        let created = handle(
            &req(
                "POST",
                "/credentials",
                r#"{"id":"10","projectId":"1","label":"Stripe","kind":"api_key","username":"me","host":"stripe.com"}"#,
            ),
            &c,
        );
        assert_eq!(created.status, 201, "{}", created.body);
        let listed = handle(&req("GET", "/projects/1/credentials", ""), &c);
        let arr = json_body(&listed);
        assert_eq!(arr[0]["label"], "Stripe");
        assert_eq!(arr[0]["kind"], "api_key");
        assert!(arr[0].get("value").is_none() && arr[0].get("secret").is_none());

        // No PIN header, no reveal.
        assert_eq!(
            handle(&req("GET", "/credentials/10/secret", ""), &c).status,
            400
        );

        // Vault PIN set on "desktop"; a real secret for credential 11.
        let (record, vault) = VaultRecord::create("123456").unwrap();
        VaultRepo::create(&conn, &record).unwrap();
        let meta = CredentialMeta::new(
            CredentialId(11),
            ProjectId(1),
            "prod db",
            devspace_core::CredentialKind::Password,
            1,
        )
        .unwrap();
        CredentialRepo::insert(&conn, &vault, &meta, "hunter2").unwrap();

        let wrong = handle(
            &req_with(
                "GET",
                "/credentials/11/secret",
                vec![("X-Vault-Pin", "654321")],
                "",
            ),
            &c,
        );
        assert_eq!(wrong.status, 403, "{}", wrong.body);
        assert!(!wrong.body.contains("hunter2"));

        let missing_secret = handle(
            &req_with(
                "GET",
                "/credentials/10/secret",
                vec![("X-Vault-Pin", "123456")],
                "",
            ),
            &c,
        );
        assert_eq!(missing_secret.status, 409, "{}", missing_secret.body);

        let ok = handle(
            &req_with(
                "GET",
                "/credentials/11/secret",
                vec![("X-Vault-Pin", "123456")],
                "",
            ),
            &c,
        );
        assert_eq!(ok.status, 200, "{}", ok.body);
        assert_eq!(json_body(&ok)["value"], "hunter2");
    }

    #[test]
    fn attachment_sizes_and_empty_collections_are_served() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);
        handle(&req("POST", "/projects", r#"{"id":"1","name":"P"}"#), &c);

        let attachment = devspace_core::Attachment::new(
            devspace_core::AttachmentId(5),
            ProjectId(1),
            "spec.pdf",
            "p/attachments/spec.pdf",
            false,
            10,
        )
        .unwrap();
        AttachmentRepo::insert(&conn, &attachment, 4096).unwrap();

        let files = handle(&req("GET", "/projects/1/attachments", ""), &c);
        let arr = json_body(&files);
        assert_eq!(arr[0]["name"], "spec.pdf");
        assert_eq!(arr[0]["sizeBytes"], 4096);
        assert_eq!(arr[0]["isLinked"], false);
        assert_eq!(arr[0]["objectKey"], "p/attachments/spec.pdf");

        for path in ["repos", "credentials", "timesheet", "notes", "tasks"] {
            let r = handle(&req("GET", &format!("/projects/1/{path}"), ""), &c);
            assert_eq!(r.status, 200, "{path}: {}", r.body);
            assert_eq!(json_body(&r).as_array().unwrap().len(), 0, "{path}");
        }
        let r = handle(&req("GET", "/projects/1/timesheet?month=2026-13", ""), &c);
        assert_eq!(r.status, 400);
        let links = handle(&req("GET", "/commit-links", ""), &c);
        assert_eq!(links.status, 200);
        assert_eq!(json_body(&links).as_array().unwrap().len(), 0);
    }

    #[test]
    fn desktop_endpoints_round_trip() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);
        assert_eq!(
            handle(&req("POST", "/projects", r#"{"id":"1","name":"P"}"#), &c).status,
            201
        );

        // Account.
        let me = handle(&req("GET", "/me", ""), &c);
        assert_eq!(me.status, 200);
        assert_eq!(json_body(&me)["email"], "test@example.com");

        // Repos and project folder.
        let repo = handle(
            &req(
                "POST",
                "/projects/1/repos",
                r#"{"id":"5","projectId":"1","name":"app","path":"/work/app"}"#,
            ),
            &c,
        );
        assert_eq!(repo.status, 201, "{}", repo.body);
        let repos = json_body(&handle(&req("GET", "/projects/1/repos", ""), &c));
        assert_eq!(repos[0]["path"], "/work/app");
        assert_eq!(
            handle(&req("PUT", "/projects/1/folder", r#"{"path":"/work"}"#), &c).status,
            200
        );
        assert_eq!(
            json_body(&handle(&req("GET", "/projects/1/folder", ""), &c))["path"],
            "/work"
        );
        assert_eq!(
            handle(&req("DELETE", "/projects/1/folder", ""), &c).status,
            200
        );
        assert!(json_body(&handle(&req("GET", "/projects/1/folder", ""), &c))["path"].is_null());

        // Tasks, issue links, commit links.
        assert_eq!(
            handle(
                &req(
                    "POST",
                    "/tasks",
                    r#"{"id":"2","projectId":"1","title":"Work item"}"#
                ),
                &c
            )
            .status,
            201
        );
        let link = handle(
            &req(
                "PUT",
                "/tasks/2/issue-link",
                r#"{"taskId":"2","repoId":"5","number":7,"issueId":700,"remoteUpdated":"t1"}"#,
            ),
            &c,
        );
        assert_eq!(link.status, 200, "{}", link.body);
        let links = json_body(&handle(&req("GET", "/projects/1/issue-links", ""), &c));
        assert_eq!(links[0]["number"], 7);
        assert_eq!(
            handle(
                &req("PATCH", "/tasks/2/issue-link", r#"{"remoteUpdated":"t2"}"#),
                &c
            )
            .status,
            200
        );
        assert_eq!(
            json_body(&handle(&req("GET", "/projects/1/issue-links", ""), &c))[0]["remoteUpdated"],
            "t2"
        );
        assert_eq!(
            handle(&req("DELETE", "/tasks/2/issue-link", ""), &c).status,
            200
        );
        assert_eq!(
            json_body(&handle(&req("GET", "/projects/1/issue-links", ""), &c))
                .as_array()
                .unwrap()
                .len(),
            0
        );

        let created = handle(
            &req(
                "POST",
                "/commit-links",
                r#"[{"id":"40","taskId":"2","repoId":"5","hash":"abc1234","status":"linked","note":null,"createdAt":10}]"#,
            ),
            &c,
        );
        assert_eq!(created.status, 200, "{}", created.body);
        assert_eq!(json_body(&created)["created"], 1);
        let again = handle(
            &req(
                "POST",
                "/commit-links",
                r#"[{"id":"41","taskId":"2","repoId":"5","hash":"abc1234","status":"linked"}]"#,
            ),
            &c,
        );
        assert_eq!(json_body(&again)["created"], 0, "existing link skipped");
        let listed = json_body(&handle(&req("GET", "/commit-links?projectId=1", ""), &c));
        assert_eq!(listed.as_array().unwrap().len(), 1);
        let patched = handle(
            &req(
                "PATCH",
                "/commit-links/40",
                r#"{"status":"deployed","note":"shipped"}"#,
            ),
            &c,
        );
        assert_eq!(patched.status, 200, "{}", patched.body);
        let relinked = handle(
            &req(
                "PATCH",
                "/commit-links/40",
                r#"{"hash":"def5678","patchId":"pid"}"#,
            ),
            &c,
        );
        assert_eq!(json_body(&relinked)["kept"], true);
        assert_eq!(
            handle(&req("DELETE", "/commit-links/40", ""), &c).status,
            200
        );

        // Run commands.
        let cmd = handle(
            &req(
                "POST",
                "/run-commands",
                r#"{"id":"30","projectId":"1","name":"dev","command":"cargo run","cwd":null}"#,
            ),
            &c,
        );
        assert_eq!(cmd.status, 201, "{}", cmd.body);
        let cmd_update = handle(
            &req(
                "PATCH",
                "/run-commands/30",
                r#"{"id":"30","projectId":"1","name":"serve","command":"cargo run -- serve","cwd":"sub"}"#,
            ),
            &c,
        );
        assert_eq!(cmd_update.status, 200, "{}", cmd_update.body);
        let cmds = json_body(&handle(&req("GET", "/projects/1/run-commands", ""), &c));
        assert_eq!(cmds[0]["name"], "serve");
        assert_eq!(cmds[0]["cwd"], "sub");
        assert_eq!(
            handle(&req("DELETE", "/run-commands/30", ""), &c).status,
            200
        );

        // Attachment upload, download and delete (raw bytes, not JSON).
        let upload = Request::new(
            "POST",
            "/projects/1/attachments?id=50&name=hello%20world.txt&taskId=2",
            Vec::new(),
            b"hello bytes".to_vec(),
        );
        let uploaded = handle(&upload, &c);
        assert_eq!(uploaded.status, 201, "{}", uploaded.body);
        let att = json_body(&uploaded);
        assert_eq!(att["name"], "hello world.txt");
        assert_eq!(att["sizeBytes"], 11);
        let mut content = handle(&req("GET", "/attachments/50/content", ""), &c);
        assert_eq!(content.status, 200);
        assert_eq!(content.collect_bytes().as_slice(), b"hello bytes");
        assert_eq!(
            handle(&req("DELETE", "/attachments/50", ""), &c).status,
            200
        );
        assert_eq!(
            handle(&req("GET", "/attachments/50/content", ""), &c).status,
            404
        );

        // Notes: get, search titles and bodies, delete.
        let note = handle(
            &req(
                "POST",
                "/notes",
                r#"{"id":"60","projectId":"1","title":"Mobile checklist","body":"ride a unicycle"}"#,
            ),
            &c,
        );
        assert_eq!(note.status, 201, "{}", note.body);
        assert_eq!(
            json_body(&handle(&req("GET", "/notes/60", ""), &c))["body"],
            "ride a unicycle"
        );
        let by_title = json_body(&handle(&req("GET", "/search?q=Mobile", ""), &c));
        assert_eq!(by_title["notes"].as_array().unwrap().len(), 1);
        let by_body = json_body(&handle(&req("GET", "/search?q=unicycle", ""), &c));
        assert_eq!(by_body["noteText"].as_array().unwrap().len(), 1);
        assert_eq!(by_body["noteText"][0]["hit"]["noteId"], "60");
        assert_eq!(handle(&req("DELETE", "/notes/60", ""), &c).status, 200);
        assert_eq!(handle(&req("GET", "/notes/60", ""), &c).status, 404);

        // Timesheet settings and a month with rows and commit snapshots.
        let settings = handle(
            &req(
                "PUT",
                "/timesheet/settings",
                r#"{"name":"Ann","role":"Dev","title":"Report","authors":"ann","minRows":4,"estBase":1.0,"estLineFactor":0.1,"estPerExtraCommit":0.2,"estPerExtraDay":0.3,"estMaxPerDay":5.0}"#,
            ),
            &c,
        );
        assert_eq!(settings.status, 200, "{}", settings.body);
        assert_eq!(
            json_body(&handle(&req("GET", "/timesheet/settings", ""), &c))["role"],
            "Dev"
        );
        let month = handle(
            &req(
                "PUT",
                "/timesheet/months/2026-01",
                r#"{"remarks":"note","tables":[{"projectId":"1","rows":[{"key":"DEV-1","title":"Work","dateFrom":"2026-01-02","dateTo":"2026-01-03","hours":2.5,"auto":false,"source":"manual","commits":[{"repo":"r","hash":"abc1234","subject":"s","date":"2026-01-02","lines":10}]}]}]}"#,
            ),
            &c,
        );
        assert_eq!(month.status, 200, "{}", month.body);
        let loaded = json_body(&handle(&req("GET", "/timesheet/months/2026-01", ""), &c));
        assert_eq!(loaded["saved"], true);
        assert_eq!(loaded["remarks"], "note");
        assert_eq!(loaded["tables"][0]["rows"][0]["commits"][0]["lines"], 10);
        assert_eq!(loaded["tables"][0]["rows"][0]["hours"], 2.5);
    }

    fn http_exchange(
        addr: std::net::SocketAddr,
        head: &str,
        body: &[u8],
    ) -> (u16, Vec<(String, String)>, Vec<u8>) {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        stream.flush().unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let split = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("response header terminator");
        let header_text = String::from_utf8_lossy(&raw[..split]);
        let mut lines = header_text.split("\r\n");
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|code| code.parse().ok())
            .expect("response status line");
        let headers = lines
            .filter_map(|line| {
                line.split_once(": ")
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
            })
            .collect();
        (status, headers, raw[split + 4..].to_vec())
    }

    fn http_call(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        token: Option<&str>,
        content_type: &str,
        body: &[u8],
    ) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
        if let Some(token) = token {
            head.push_str(&format!("Authorization: Bearer {token}\r\n"));
        }
        head.push_str(&format!(
            "Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        ));
        http_exchange(addr, &head, body)
    }

    #[test]
    fn attachment_upload_and_download_stream_over_http() {
        let (storage, user_id, _db) = devspace_storage::scratch_storage();
        let token = "stream-test-token";
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let addr = server.server_addr().to_ip().unwrap();
        let serving = Arc::clone(&server);
        let thread = std::thread::spawn(move || {
            serve_on(
                serving,
                storage,
                Some((Secret::new(token.to_owned()), user_id)),
            );
        });

        let (status, _, body) = http_call(
            addr,
            "POST",
            "/projects",
            Some(token),
            "application/json",
            br#"{"id":"1","name":"P"}"#,
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));

        // Unauthorized uploads are rejected without touching the handler.
        let (status, _, _) = http_call(
            addr,
            "POST",
            "/projects/1/attachments?id=50&name=no.txt",
            None,
            "application/octet-stream",
            b"",
        );
        assert_eq!(status, 401);

        // Oversized declared uploads get 413 before their body is read.
        let oversized = format!(
            "POST /projects/1/attachments?id=51&name=big.bin HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n",
            MAX_UPLOAD_BYTES + 1
        );
        let (status, _, _) = http_exchange(addr, &oversized, &[]);
        assert_eq!(status, 413);

        // Chunked uploads have no length for object storage: 411.
        let chunked = format!(
            "POST /projects/1/attachments?id=51&name=chunked.bin HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"
        );
        let (status, _, _) = http_exchange(addr, &chunked, &[]);
        assert_eq!(status, 411);

        // Larger than tiny_http's 32 KiB chunking threshold, so this covers
        // both the streaming upload and a Content-Length download.
        let payload: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let (status, _, body) = http_call(
            addr,
            "POST",
            "/projects/1/attachments?id=52&name=data.bin",
            Some(token),
            "application/octet-stream",
            &payload,
        );
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
        let created: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(created["sizeBytes"], payload.len());

        let (status, headers, body) =
            http_call(addr, "GET", "/attachments/52/content", Some(token), "", &[]);
        assert_eq!(status, 200);
        assert_eq!(body, payload);
        let expected_len = payload.len().to_string();
        let content_length = headers
            .iter()
            .find(|(name, _)| name == "content-length")
            .map(|(_, value)| value.as_str());
        assert_eq!(
            content_length,
            Some(expected_len.as_str()),
            "download declares its size instead of chunking"
        );

        server.unblock();
        let _ = thread.join();
    }

    #[test]
    fn session_tokens_authenticate_sign_out_and_public_routes() {
        use std::io::{Read, Write};

        fn http(
            addr: std::net::SocketAddr,
            method: &str,
            path: &str,
            token: Option<&str>,
            body: &str,
        ) -> (u16, String) {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            let auth = token
                .map(|t| format!("Authorization: Bearer {t}\r\n"))
                .unwrap_or_default();
            let request = format!(
                "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{auth}\
                 Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut out = String::new();
            stream.read_to_string(&mut out).unwrap();
            let status = out
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
            (status, body)
        }

        let (storage, user_id, _db) = devspace_storage::scratch_storage();
        let conn = storage.connect().unwrap();
        conn.set_user(Some(user_id));
        let token = devspace_storage::new_session_token();
        SessionRepo::create(
            &conn,
            user_id,
            &devspace_storage::hash_token(&token),
            "test-device",
            1,
        )
        .unwrap();
        drop(conn);

        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let addr = server.server_addr().to_ip().unwrap();
        let serving = Arc::clone(&server);
        let thread = std::thread::spawn(move || serve_on(serving, storage, None));

        let (status, body) = http(addr, "GET", "/me", Some(&token), "");
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("test@example.com"), "{body}");
        assert_eq!(http(addr, "GET", "/me", Some("wrong-token"), "").0, 401);
        assert_eq!(http(addr, "GET", "/projects", None, "").0, 401, "no token");
        // Public sign-in endpoints work without a session; device sign-in is
        // not configured in the scratch storage.
        let (health_status, health_body) = http(addr, "GET", "/health", None, "");
        assert_eq!(health_status, 200, "{health_body:?}");
        assert_eq!(
            http(addr, "POST", "/auth/google/device/start", None, "{}").0,
            409
        );
        assert_eq!(
            http(addr, "POST", "/auth/google/desktop", None, "{}").0,
            409
        );
        // Native Android sign-in is likewise not configured in scratch storage.
        assert_eq!(http(addr, "GET", "/auth/google/android", None, "").0, 409);
        assert_eq!(
            http(addr, "POST", "/auth/google/android", None, "{}").0,
            409
        );

        // Sign out revokes the session on this device only.
        assert_eq!(
            http(addr, "POST", "/auth/signout", Some(&token), "{}").0,
            200
        );
        assert_eq!(
            http(addr, "GET", "/me", Some(&token), "").0,
            401,
            "revoked session is refused"
        );

        server.unblock();
        let _ = thread.join();
    }

    #[test]
    fn vault_create_and_unlock_over_http() {
        let conn = scratch_connection();
        let objects = MemoryObjectStore::default();
        let c = ctx_parts(&conn, &objects);
        assert_eq!(
            json_body(&handle(&req("GET", "/vault", ""), &c))["hasPin"],
            false
        );
        let created = handle(&req("POST", "/vault", r#"{"pin":"123456"}"#), &c);
        assert_eq!(created.status, 200, "{}", created.body);
        assert_eq!(
            json_body(&handle(&req("GET", "/vault", ""), &c))["hasPin"],
            true
        );
        assert_eq!(
            handle(&req("POST", "/vault/unlock", r#"{"pin":"123456"}"#), &c).status,
            200
        );
        assert_eq!(
            handle(&req("POST", "/vault/unlock", r#"{"pin":"000000"}"#), &c).status,
            403
        );
        assert_eq!(
            handle(&req("POST", "/vault", r#"{"pin":"123456"}"#), &c).status,
            409,
            "a second PIN is refused"
        );
    }
}
