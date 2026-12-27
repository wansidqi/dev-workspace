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

use devspace_core::{
    descendants_of, normalize_tag, CredentialId, CredentialMeta, Note, NoteId, Project, ProjectId,
    Task, TaskId,
};
use devspace_storage::{
    object_key, AttachmentRepo, CommitLinkRepo, Connection, CredentialRepo, IssueLinkRepo,
    NoteRepo, ObjectStore, ProjectRepo, RepoRepo, TaskRepo, TimesheetRepo, VaultRepo,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

pub mod dto;
use dto::{
    parse_credential_kind, parse_kind, parse_priority, parse_status, AttachmentDto, CommitLinkDto,
    CredentialDto, NoteDto, ProjectDto, RepoDto, RevealDto, TaskDto, TimesheetRowDto,
};

/// Largest accepted request body (notes are markdown; 2 MiB is generous).
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Largest accepted `X-Vault-Pin` value; anything longer is rejected before
/// any key derivation runs.
const MAX_PIN_BYTES: usize = 16;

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
                Some((k, v)) => (k.to_owned(), v.to_owned()),
                None => (pair.to_owned(), String::new()),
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

/// A JSON response. Error bodies are `{"error":"..."}`; messages never
/// contain secrets, tokens or PINs.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

impl Response {
    pub fn json<T: Serialize>(status: u16, value: &T) -> Self {
        Self {
            status,
            body: serde_json::to_string(value)
                .unwrap_or_else(|_| "{\"error\":\"could not encode JSON\"}".to_owned()),
        }
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": message }))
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

/// True when the request carries `Authorization: Bearer <token>` with the
/// configured API token.
pub fn authorized(req: &Request, token: &str) -> bool {
    let Some(header) = req.header("authorization") else {
        return false;
    };
    let Some(provided) = header.trim().strip_prefix("Bearer ") else {
        return false;
    };
    constant_time_eq(provided.trim().as_bytes(), token.as_bytes())
}

/// What a handler works with: the caller's user-scoped connection, the object
/// store for note bodies, and the clock (injectable for tests).
pub struct Context<'a> {
    pub conn: &'a Connection,
    pub objects: &'a dyn ObjectStore,
    pub now: i64,
}

/// The whole request pipeline: public health check, bearer-token check, then
/// a connection opened by `connect` (scoped to the account the token acts as)
/// for [`handle`]. Kept generic so tests can supply a scratch connection.
pub fn dispatch<F>(
    req: &Request,
    token: &str,
    objects: &dyn ObjectStore,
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
        ("GET", ["projects"]) => list_projects(req, ctx),
        ("POST", ["projects"]) => create_project(req, ctx),
        ("PATCH", ["projects", id]) => patch_project(id, req, ctx),
        ("GET", ["projects", id, "tasks"]) => list_tasks(id, ctx),
        ("GET", ["projects", id, "notes"]) => list_notes(id, ctx),
        ("GET", ["projects", id, "repos"]) => list_repos(id, ctx),
        ("GET", ["projects", id, "attachments"]) => list_attachments(id, ctx),
        ("GET", ["projects", id, "credentials"]) => list_credentials(id, ctx),
        ("GET", ["projects", id, "timesheet"]) => list_timesheet(id, req, ctx),
        ("POST", ["tasks"]) => create_task(req, ctx),
        ("PATCH", ["tasks", id]) => patch_task(id, req, ctx),
        ("DELETE", ["tasks", id]) => delete_task(id, ctx),
        ("POST", ["notes"]) => create_note(req, ctx),
        ("PATCH", ["notes", id]) => patch_note(id, req, ctx),
        ("POST", ["credentials"]) => create_credential(req, ctx),
        ("GET", ["credentials", id, "secret"]) => reveal_credential(id, req, ctx),
        ("GET", ["commit-links"]) => list_commit_links(ctx),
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

fn list_notes(id: &str, ctx: &Context) -> Response {
    let project = match project_of(ctx, id) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let notes = match NoteRepo::list_for_project(ctx.conn, project.id) {
        Ok(n) => n,
        Err(e) => return storage_error(e),
    };
    let dtos: Vec<NoteDto> = notes
        .iter()
        .map(|n| NoteDto::from_note(n, read_body_text(ctx.objects, &n.file_path)))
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

fn create_credential(req: &Request, ctx: &Context) -> Response {
    let dto: CredentialDto = match body_json(req) {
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
    let meta = match CredentialMeta::new(CredentialId(id), project.id, dto.label, kind, created)
        .and_then(|m| m.with_contact(&dto.username, &dto.host))
    {
        Ok(m) => m,
        Err(e) => return Response::error(400, &e.to_string()),
    };
    if let Err(e) = CredentialRepo::insert_metadata_only(ctx.conn, &meta) {
        return storage_error(e);
    }
    Response::json(201, &CredentialDto::from(&meta))
}

fn reveal_credential(id: &str, req: &Request, ctx: &Context) -> Response {
    let cid = CredentialId(match id_of(id) {
        Ok(v) => v,
        Err(r) => return r,
    });
    let Some(pin) = req.header("x-vault-pin") else {
        return Response::error(400, "the X-Vault-Pin header is required to reveal a secret");
    };
    if pin.len() > MAX_PIN_BYTES {
        return Response::error(400, "the PIN must be 6 digits");
    }
    let record = match VaultRepo::load(ctx.conn) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Response::error(
                409,
                "no vault PIN has been set yet; set one in the desktop app",
            )
        }
        Err(e) => return storage_error(e),
    };
    let vault = match record.unlock(pin) {
        Ok(v) => v,
        Err(devspace_storage::VaultError::WrongPin) => return Response::error(403, "wrong PIN"),
        Err(devspace_storage::VaultError::InvalidPin) => {
            return Response::error(400, "the PIN must be 6 digits")
        }
        Err(e) => return Response::error(400, &e.to_string()),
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

fn list_commit_links(ctx: &Context) -> Response {
    let projects = match ProjectRepo::list(ctx.conn, true) {
        Ok(p) => p,
        Err(e) => return storage_error(e),
    };
    let mut out: Vec<CommitLinkDto> = Vec::new();
    for p in &projects {
        if let Ok(links) = CommitLinkRepo::list_for_project(ctx.conn, p.id) {
            out.extend(links.iter().map(CommitLinkDto::from));
        }
    }
    Response::json(200, &out)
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

#[cfg(test)]
mod tests {
    use super::*;
    use devspace_storage::{scratch_connection, MemoryObjectStore, VaultRecord};
    use std::sync::Arc;

    fn ctx_parts<'a>(conn: &'a Connection, objects: &'a dyn ObjectStore) -> Context<'a> {
        Context {
            conn,
            objects,
            now: 1_800_000_000,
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
        let health_resp = dispatch(&health_req, token, store, 5, || {
            Err(devspace_storage::StorageError::Domain(anyhow::anyhow!(
                "health must not connect"
            )))
        });
        assert_eq!(health_resp.status, 200);
        assert_eq!(json_body(&health_resp)["ok"], true);

        let no_token = req("GET", "/projects?includeArchived=true", "");
        let denied = dispatch(&no_token, token, store, 5, || {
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
        let no_db = dispatch(&ok, token, store, 5, || {
            Err(devspace_storage::StorageError::Domain(anyhow::anyhow!(
                "internal detail that must not reach the client"
            )))
        });
        assert_eq!(no_db.status, 500);
        assert!(!no_db.body.contains("internal detail"));

        // With a scoped connection the route runs normally.
        let works = dispatch(&ok, token, store, 5, || {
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
}
