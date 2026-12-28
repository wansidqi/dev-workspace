//! `devspace-server`: the DevSpace HTTP API in front of the shared MySQL 8
//! database and object storage, used by the desktop app and the mobile
//! companion so every client goes through the same data.
//!
//! Sign-in is Google sign-in: the desktop app uses a browser loopback flow
//! with the `google_client_id` / `google_client_secret` OAuth client; the
//! Android app uses native Credential Manager ID tokens verified against the
//! `google_web_client_id` Web client; the mobile device flow (kept as a
//! fallback) uses a "TVs and Limited Input devices" OAuth client
//! (`google_device_client_id` / `google_device_client_secret`). Each
//! successful sign-in creates a per-device session token (stored hashed in
//! the `sessions` table). An optional static fallback token (`api_token` +
//! `api_user`) still works for scripts and headless use.
//!
//! Settings come from `storage.txt` and `.env` in the data directory plus the
//! OS keychain. `api_bind` sets the listen address (default
//! `127.0.0.1:8787`), `api_url` the URL clients use. `DEVSPACE_DATA_DIR`
//! replaces the OS data folder. See `crates/storage/src/config.rs`.

use std::sync::Arc;

use devspace_api::Secret;
use devspace_storage::{
    register_machine, run_migrations, HttpConfig, Storage, UserRepo, WorkspacePaths,
};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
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
    let static_auth = match (&cfg.user, &cfg.token) {
        (Some(account), Some(token)) => {
            let user = if account.contains('@') {
                UserRepo::find_by_email(&conn, account)?
            } else {
                UserRepo::find_by_google_sub(&conn, account)?
            }
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "no account matches api_user `{account}`; sign in once with that account \
                     (or remove api_token/api_user to use Google sign-in only)"
                )
            })?;
            Some((Secret::new(token.as_str().to_owned()), user.id))
        }
        _ => None,
    };
    drop(conn);

    let server = Arc::new(
        tiny_http::Server::http(&cfg.bind)
            .map_err(|e| anyhow::anyhow!("could not listen on {}: {e}", cfg.bind))?,
    );
    tracing::info!(
        bind = %cfg.bind,
        static_token = static_auth.is_some(),
        google_desktop = storage.google.is_some(),
        google_device = storage.device_google.is_some(),
        google_android = storage.google_web_client_id.is_some(),
        "devspace-server listening"
    );
    devspace_server::serve_on(server, storage, static_auth);
    Ok(())
}
