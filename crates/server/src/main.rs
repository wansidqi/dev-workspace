//! `devspace-server`: the DevSpace HTTP API in front of the shared MySQL 8
//! database and object storage, so the mobile companion (and any other
//! client) uses the same data as the desktop app.
//!
//! Settings come from the same files as the desktop app: `storage.txt` and
//! `.env` in the data directory plus the OS keychain (account `api_token`)
//! for the token. `api_user` names the account (email or Google subject id)
//! the token acts as; `api_bind` sets the listen address (default
//! `127.0.0.1:8787`). See `crates/storage/src/config.rs` (`HttpConfig`).

use std::io::Read;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use devspace_server::{dispatch, Request, Response, MAX_BODY_BYTES};
use devspace_storage::{
    register_machine, run_migrations, HttpConfig, Secret, Storage, UserRepo, WorkspacePaths,
};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

struct Shared {
    storage: Storage,
    user_id: i64,
    token: Secret<String>,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    // `DEVSPACE_DATA_DIR` replaces the OS data folder (same meaning as the
    // desktop app's debug override), for running against another workspace.
    let paths = match std::env::var_os("DEVSPACE_DATA_DIR") {
        Some(dir) => WorkspacePaths::new(std::path::PathBuf::from(dir)),
        None => WorkspacePaths::from_os_data_dir()
            .ok_or_else(|| anyhow::anyhow!("could not find the OS data directory"))?,
    };
    let root = paths.root();
    let storage = Storage::load(root)?;
    let cfg = HttpConfig::load(root)?;
    let conn = storage.connect()?;
    run_migrations(&conn)?;
    register_machine(&conn, "devspace-server")?;
    let user = if cfg.user.contains('@') {
        UserRepo::find_by_email(&conn, &cfg.user)?
    } else {
        UserRepo::find_by_google_sub(&conn, &cfg.user)?
    }
    .ok_or_else(|| {
        anyhow::anyhow!(
            "no account matches api_user `{}`; sign in once in the desktop app with that \
             account first",
            cfg.user
        )
    })?;
    drop(conn);

    let server = Arc::new(
        tiny_http::Server::http(&cfg.bind)
            .map_err(|e| anyhow::anyhow!("could not listen on {}: {e}", cfg.bind))?,
    );
    let shared = Arc::new(Shared {
        storage,
        user_id: user.id,
        token: cfg.token,
    });
    tracing::info!(bind = %cfg.bind, account = %user.email, "devspace-server listening");
    loop {
        match server.recv() {
            Ok(request) => {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || serve(&shared, request));
            }
            Err(e) => tracing::warn!(error = %e, "could not accept a connection"),
        }
    }
}

/// Handles one connection: reads the body (bounded), checks the bearer token
/// and opens a connection scoped to the configured account only for
/// authorized requests. Never logs headers, bodies or the token.
fn serve(shared: &Shared, mut request: tiny_http::Request) {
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

    if request
        .body_length()
        .is_some_and(|len| len > MAX_BODY_BYTES)
    {
        respond(request, Response::error(413, "request body too large"));
        return;
    }
    let mut body = Vec::new();
    let read = request
        .as_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut body);
    if read.is_err() || body.len() > MAX_BODY_BYTES {
        respond(request, Response::error(413, "request body too large"));
        return;
    }

    let req = Request::new(&method, &url, headers, body);
    let resp = dispatch(
        &req,
        shared.token.as_str(),
        &*shared.storage.objects,
        now(),
        || shared.storage.connect_as(shared.user_id),
    );
    tracing::info!(method = %req.method, path = %req.path, status = resp.status, "request");
    respond(request, resp);
}

fn respond(request: tiny_http::Request, resp: Response) {
    let mut response = tiny_http::Response::from_string(resp.body).with_status_code(resp.status);
    if let Ok(header) = tiny_http::Header::from_bytes(
        &b"Content-Type"[..],
        &b"application/json; charset=utf-8"[..],
    ) {
        response.add_header(header);
    }
    let _ = request.respond(response);
}
