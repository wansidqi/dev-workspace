//! `devspace-server`: the DevSpace HTTP API in front of the shared MySQL 8
//! database and object storage, used by the desktop app (and the mobile
//! companion) so every client goes through the same data.
//!
//! Settings come from the same files as before: `storage.txt` and `.env` in
//! the data directory plus the OS keychain (account `api_token`) for the
//! token. `api_user` names the account (email or Google subject id) the token
//! acts as; `api_bind` sets the listen address (default `127.0.0.1:8787`).
//! `DEVSPACE_DATA_DIR` replaces the OS data folder. See
//! `crates/storage/src/config.rs` (`HttpConfig`).

use std::sync::Arc;

use devspace_storage::{
    register_machine, run_migrations, HttpConfig, Storage, UserRepo, WorkspacePaths,
};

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
            "no account matches api_user `{}`; sign in once with that account first",
            cfg.user
        )
    })?;
    drop(conn);

    let server = Arc::new(
        tiny_http::Server::http(&cfg.bind)
            .map_err(|e| anyhow::anyhow!("could not listen on {}: {e}", cfg.bind))?,
    );
    tracing::info!(bind = %cfg.bind, account = %user.email, "devspace-server listening");
    devspace_server::serve_on(server, storage, user.id, cfg.token);
    Ok(())
}
