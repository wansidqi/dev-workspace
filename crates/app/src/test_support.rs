//! In-process DevSpace server + scratch MySQL database for app tests. Each
//! test gets a throwaway database and a `devspace-server` on an ephemeral
//! localhost port, so `AppState` is exercised through the same HTTP client
//! path as production (and through the same server the mobile app uses).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use devspace_api::{Client, Secret};
use devspace_storage::{scratch_storage, ScratchDatabase, WorkspacePaths};

use crate::state::AppState;

pub struct TestServer {
    pub client: Client,
    pub paths: WorkspacePaths,
    pub root: PathBuf,
    server: Arc<tiny_http::Server>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Kept so the database is dropped after the server thread has ended and
    /// released its pooled connections.
    _db: ScratchDatabase,
}

impl TestServer {
    pub fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("devspace-app-test-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).expect("temp workspace");
        let (storage, user_id, db) = scratch_storage();
        let server =
            Arc::new(tiny_http::Server::http("127.0.0.1:0").expect("bind test HTTP server"));
        let addr = server
            .server_addr()
            .to_ip()
            .expect("test server must have an IP address");
        let token = format!("test-token-{nanos}");
        let client = Client::new(&format!("http://{addr}"), &token);
        let serving = Arc::clone(&server);
        let thread = std::thread::spawn(move || {
            devspace_server::serve_on(serving, storage, Some((Secret::new(token), user_id)))
        });
        Self {
            client,
            paths: WorkspacePaths::new(root.join("data")),
            root,
            server,
            thread: Some(thread),
            _db: db,
        }
    }

    /// A fresh state signed in as the test account.
    pub fn state(&self) -> AppState {
        let mut state = AppState::new(self.client.clone(), self.paths.clone());
        state.sign_in().expect("sign in through the test server");
        state
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        // Stop the server and wait for its pooled MySQL connections to close
        // before the scratch database is dropped.
        self.server.unblock();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
