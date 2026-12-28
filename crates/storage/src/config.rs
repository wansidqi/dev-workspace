//! Where the database and object storage are, and this machine's identity.
//!
//! `storage.txt` (key=value) in the data directory holds addresses and user
//! names, and the passwords come from the OS keychain (service `devspace`,
//! accounts `mysql` and `s3`). An optional `.env` beside it overrides either,
//! for users who prefer one file; a password written there is plain text.

use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

/// Counter for throwaway test database names; shared by every scratch helper
/// in this file so names never collide within one test process.
static SCRATCH_COUNTER: AtomicI64 = AtomicI64::new(0);
use std::time::{SystemTime, UNIX_EPOCH};

use zeroize::Zeroizing;

use crate::db::{Connection, MysqlConfig};
use crate::{ApiConfig, ApiObjectStore, ObjectStore, S3Config, S3ObjectStore, StorageError};

const SETTINGS_FILE: &str = "storage.txt";
const MACHINE_FILE: &str = "machine-id";
const ENV_FILE: &str = ".env";

/// TLS is required for any server but this machine, unless `mysql_tls=off`
/// says the link is already encrypted (a VPN such as Tailscale).
fn require_tls(host: &str, setting: Option<&str>) -> bool {
    !is_local(host) && setting != Some("off")
}

/// The last non-empty value of `key` in `key=value` text. Keys match in any
/// case, so `.env` can use `MYSQL_HOST`. Lines starting with `#` are comments;
/// a `#` later in a line belongs to the value, as passwords may contain one.
fn lookup(text: &str, key: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        .map(|(_, v)| {
            let v = v.trim();
            ['"', '\'']
                .iter()
                .find_map(|q| v.strip_prefix(*q)?.strip_suffix(*q))
                .unwrap_or(v)
                .to_owned()
        })
        .rfind(|v| !v.is_empty())
}

/// Settings of the HTTP API server (`devspace-server`), the desktop app and
/// the mobile app: where the server listens, the URL clients use, and the
/// optional static fallback token. Read from the same `storage.txt` / `.env` /
/// keychain files as the storage settings.
pub struct HttpConfig {
    /// Socket address to listen on. Defaults to `127.0.0.1:8787`; use
    /// `0.0.0.0:8787` to accept connections from the local network.
    pub bind: String,
    /// Base URL clients (the desktop app, the mobile app) use to reach the
    /// server. Defaults to `http://127.0.0.1:<port of bind>`; set `api_url`
    /// when clients reach the server at another address (a LAN IP, a proxy).
    pub url: String,
    /// Email or Google subject id of the account the static `api_token` acts
    /// as. Optional: normal sign-in is Google sign-in with per-device
    /// sessions; a static token is only a fallback for scripts/headless use.
    pub user: Option<String>,
    /// Optional static bearer token (`Authorization: Bearer <token>`). Only
    /// used when both it and `api_user` are configured.
    pub token: Option<Zeroizing<String>>,
}

/// Reads `storage.txt` and `.env` from `root` (`.env` may be missing).
fn read_config_files(root: &Path) -> Result<(String, Zeroizing<String>), StorageError> {
    let text = std::fs::read_to_string(root.join(SETTINGS_FILE))?;
    let env = Zeroizing::new(match std::fs::read_to_string(root.join(ENV_FILE)) {
        Ok(env) => env,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    });
    Ok((text, env))
}

/// Names of a Google OAuth client: the id/secret keys in `.env` and
/// `storage.txt` (also the OS keychain accounts) and the optional process
/// environment variables.
struct GoogleClientKeys {
    id: &'static str,
    secret: &'static str,
    env_id: &'static str,
    env_secret: &'static str,
}

const GOOGLE_DESKTOP_KEYS: GoogleClientKeys = GoogleClientKeys {
    id: "google_client_id",
    secret: "google_client_secret",
    env_id: "GOOGLE_CLIENT_ID",
    env_secret: "GOOGLE_CLIENT_SECRET",
};

const GOOGLE_DEVICE_KEYS: GoogleClientKeys = GoogleClientKeys {
    id: "google_device_client_id",
    secret: "google_device_client_secret",
    env_id: "GOOGLE_DEVICE_CLIENT_ID",
    env_secret: "GOOGLE_DEVICE_CLIENT_SECRET",
};

/// Reads a Google OAuth client (id + secret): `.env` first, then the process
/// environment, then `storage.txt`, then the OS keychain accounts named after
/// the keys.
fn read_google_client(env: &str, text: &str, keys: &GoogleClientKeys) -> Option<GoogleCredentials> {
    let id = lookup(env, keys.id)
        .or_else(|| {
            std::env::var(keys.env_id)
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .or_else(|| lookup(text, keys.id))
        .or_else(|| optional_secret(keys.id).map(|s| s.as_str().to_owned()))?;
    let secret = lookup(env, keys.secret)
        .or_else(|| {
            std::env::var(keys.env_secret)
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .or_else(|| lookup(text, keys.secret))
        .map(Zeroizing::new)
        .or_else(|| optional_secret(keys.secret))?;
    Some(GoogleCredentials {
        client_id: id,
        client_secret: secret,
    })
}

/// The Google OAuth client used for browser (desktop) sign-in:
/// `google_client_id` / `google_client_secret` in `.env`, `storage.txt`, the
/// environment (`GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET`) or the keychain.
pub fn load_google_credentials(root: &Path) -> Option<GoogleCredentials> {
    let (text, env) = read_config_files(root).ok()?;
    read_google_client(&env, &text, &GOOGLE_DESKTOP_KEYS)
}

/// The Google OAuth client of type "TVs and Limited Input devices" used for
/// the mobile device flow: `google_device_client_id` /
/// `google_device_client_secret` in `.env`, `storage.txt`, the environment
/// (`GOOGLE_DEVICE_CLIENT_ID` / `GOOGLE_DEVICE_CLIENT_SECRET`) or keychain
/// accounts of the same names.
pub fn load_device_google_credentials(root: &Path) -> Option<GoogleCredentials> {
    let (text, env) = read_config_files(root).ok()?;
    read_google_client(&env, &text, &GOOGLE_DEVICE_KEYS)
}

/// The Web application OAuth client ID Android native sign-in uses as the
/// ID-token audience (`google_web_client_id` in `.env` / `storage.txt`, the
/// `GOOGLE_WEB_CLIENT_ID` environment variable, or the keychain account of
/// the same name). Only the public ID is needed: verification checks the
/// token signature against Google's keys, never a secret. The matching
/// Android OAuth client (package name + signing SHA-1) is registered in
/// Google Cloud for Play services to mint tokens; its ID is not configured.
fn read_google_web_client_id(env: &str, text: &str) -> Option<String> {
    lookup(env, "google_web_client_id")
        .or_else(|| {
            std::env::var("GOOGLE_WEB_CLIENT_ID")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .or_else(|| lookup(text, "google_web_client_id"))
        .or_else(|| optional_secret("google_web_client_id").map(|s| s.as_str().to_owned()))
}

/// The Web application OAuth client ID for Android native sign-in; see
/// [`read_google_web_client_id`] for where it is read from.
pub fn load_google_web_client_id(root: &Path) -> Option<String> {
    let (text, env) = read_config_files(root).ok()?;
    read_google_web_client_id(&env, &text)
}

impl HttpConfig {
    /// Reads the server/client settings from `root`. `api_user` and
    /// `api_token` are optional (Google sign-in is the normal path); a static
    /// token without a user is an error. A token never appears in an error.
    pub fn load(root: &Path) -> Result<Self, StorageError> {
        let (text, env) = read_config_files(root)?;
        let bind = lookup(&env, "api_bind")
            .or_else(|| lookup(&text, "api_bind"))
            .unwrap_or_else(|| "127.0.0.1:8787".to_owned());
        let url = lookup(&env, "api_url")
            .or_else(|| lookup(&text, "api_url"))
            .unwrap_or_else(|| {
                let port = bind.rsplit(':').next().unwrap_or("8787");
                format!("http://127.0.0.1:{port}")
            });
        let user = lookup(&env, "api_user").or_else(|| lookup(&text, "api_user"));
        let token = lookup(&env, "api_token")
            .or_else(|| lookup(&text, "api_token"))
            .filter(|v| !v.trim().is_empty())
            .map(Zeroizing::new)
            .or_else(|| optional_secret("api_token"));
        if token.is_some() && user.is_none() {
            return Err(failure(
                "`api_token` is set but `api_user` is missing: add api_user (the email or \
                 Google subject id the static token acts as), or remove api_token and use \
                 Google sign-in",
            ));
        }
        Ok(Self {
            bind,
            url,
            user,
            token,
        })
    }
}

/// Everything needed to open connections, shared with background tasks.
#[derive(Clone)]
pub struct Storage {
    pub mysql: MysqlConfig,
    pub objects: Arc<dyn ObjectStore>,
    pub machine_id: String,
    /// Google OAuth desktop/browser client used for sign-in, when configured.
    pub google: Option<GoogleCredentials>,
    /// Google OAuth device-flow client (mobile sign-in), when configured.
    pub device_google: Option<GoogleCredentials>,
    /// Web application OAuth client ID: the audience Android native sign-in
    /// ID tokens are issued to, when configured.
    pub google_web_client_id: Option<String>,
}

/// A Google OAuth desktop-app client: its public id and client secret.
#[derive(Clone)]
pub struct GoogleCredentials {
    pub client_id: String,
    pub client_secret: Zeroizing<String>,
}

fn failure(message: impl Into<String>) -> StorageError {
    StorageError::Domain(anyhow::anyhow!(message.into()))
}

fn secret(account: &str) -> Result<Zeroizing<String>, StorageError> {
    keyring::Entry::new("devspace", account)
        .and_then(|entry| entry.get_password())
        .map(Zeroizing::new)
        .map_err(|e| failure(format!("no `{account}` secret in the OS keychain: {e}")))
}

/// Reads an optional keychain entry; a missing or unusable keychain counts as
/// "not configured" rather than stopping the app from starting.
fn optional_secret(account: &str) -> Option<Zeroizing<String>> {
    keyring::Entry::new("devspace", account)
        .ok()?
        .get_password()
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(Zeroizing::new)
}

/// Stores the Google OAuth client in the OS keychain (the sign-in screen's
/// fallback when it is not already supplied by `.env` or `storage.txt`).
pub fn save_google_credentials(client_id: &str, client_secret: &str) -> Result<(), String> {
    let client_id = client_id.trim();
    let client_secret = client_secret.trim();
    if client_id.is_empty() || client_secret.is_empty() {
        return Err("Enter both the Google OAuth client id and client secret".into());
    }
    keyring::Entry::new("devspace", "google_client_id")
        .and_then(|e| e.set_password(client_id))
        .map_err(|_| "Couldn't save the Google client id in the system keychain".to_string())?;
    keyring::Entry::new("devspace", "google_client_secret")
        .and_then(|e| e.set_password(client_secret))
        .map_err(|_| "Couldn't save the Google client secret in the system keychain".to_string())?;
    Ok(())
}

fn is_local(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "localhost")
}

impl Storage {
    /// Reads the settings in `root` (writing defaults for a server on this
    /// machine the first time) and the secrets from the keychain.
    pub fn load(root: &Path) -> Result<Self, StorageError> {
        std::fs::create_dir_all(root)?;
        let file = root.join(SETTINGS_FILE);
        if !file.exists() {
            std::fs::write(
                &file,
                "mysql_host=127.0.0.1\nmysql_port=3306\nmysql_user=devspace\n\
                 mysql_database=devspace\ns3_endpoint=http://127.0.0.1:9000\n\
                 s3_region=us-east-1\ns3_bucket=devspace\ns3_access_key=devspace\n",
            )?;
        }
        let text = std::fs::read_to_string(&file)?;
        let env = Zeroizing::new(match std::fs::read_to_string(root.join(ENV_FILE)) {
            Ok(env) => env,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        });
        let value = |key: &str| {
            lookup(&env, key)
                .or_else(|| lookup(&text, key))
                .ok_or_else(|| failure(format!("{SETTINGS_FILE} has no `{key}`")))
        };
        let password = |key: &str, account: &str| match lookup(&env, key) {
            Some(written) => Ok(Zeroizing::new(written)),
            None => secret(account),
        };
        let host = value("mysql_host")?;
        let mysql = MysqlConfig {
            require_tls: require_tls(&host, value("mysql_tls").ok().as_deref()),
            port: value("mysql_port")?
                .parse()
                .map_err(|_| failure("mysql_port is not a number"))?,
            user: value("mysql_user")?,
            database: value("mysql_database")?,
            password: password("mysql_password", "mysql")?,
            host,
        };
        let env_setting = |key: &str, env_key: &str| {
            lookup(&env, key)
                .or_else(|| std::env::var(env_key).ok().filter(|v| !v.trim().is_empty()))
                .or_else(|| lookup(&text, key))
        };
        let api_key = env_setting("s3_api_key", "S3_API_KEY")
            .map(Zeroizing::new)
            .or_else(|| optional_secret("s3_api_key"));
        let objects: Arc<dyn ObjectStore> = if let Some(api_key) = api_key {
            let endpoint = value("s3_endpoint")?;
            let api_endpoint = lookup(&env, "s3_api_endpoint")
                .or_else(|| lookup(&text, "s3_api_endpoint"))
                .unwrap_or_else(|| endpoint.clone());
            let read_endpoint = (api_endpoint != endpoint).then(|| endpoint.clone());
            let key_prefix = lookup(&env, "s3_key_prefix")
                .or_else(|| lookup(&text, "s3_key_prefix"))
                .unwrap_or_default();
            let store = ApiObjectStore::new(ApiConfig {
                endpoint: api_endpoint,
                read_endpoint,
                bucket: value("s3_bucket")?,
                key_prefix,
                api_key,
            })?;
            store.ensure_bucket()?;
            Arc::new(store)
        } else {
            let store = S3ObjectStore::new(S3Config {
                endpoint: value("s3_endpoint")?,
                region: value("s3_region")?,
                bucket: value("s3_bucket")?,
                access_key: value("s3_access_key")?,
                secret_key: password("s3_secret_key", "s3")?,
            })?;
            store.ensure_bucket()?;
            Arc::new(store)
        };
        let google = read_google_client(&env, &text, &GOOGLE_DESKTOP_KEYS);
        let device_google = read_google_client(&env, &text, &GOOGLE_DEVICE_KEYS);
        let google_web_client_id = read_google_web_client_id(&env, &text);
        Ok(Self {
            mysql,
            objects,
            machine_id: machine_id(root)?,
            google,
            device_google,
            google_web_client_id,
        })
    }

    /// Opens a connection for this machine.
    pub fn connect(&self) -> Result<Connection, StorageError> {
        Connection::open(&self.mysql, &self.machine_id)
    }

    /// Opens a connection already scoped to `user_id`, for background work
    /// that runs on behalf of the signed-in account.
    pub fn connect_as(&self, user_id: i64) -> Result<Connection, StorageError> {
        let conn = self.connect()?;
        conn.set_user(Some(user_id));
        Ok(conn)
    }
}

/// A random identifier kept in the data directory.
fn machine_id(root: &Path) -> Result<String, StorageError> {
    let file = root.join(MACHINE_FILE);
    if let Ok(id) = std::fs::read_to_string(&file) {
        let id = id.trim();
        if !id.is_empty() && id.len() <= 36 && id.is_ascii() {
            return Ok(id.to_owned());
        }
    }
    let id = format!("{:032x}", random_u128());
    std::fs::write(file, &id)?;
    Ok(id)
}

fn random_u128() -> u128 {
    use chacha20poly1305::aead::{rand_core::RngCore, OsRng};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    u128::from_le_bytes(bytes)
}

/// An id for a new row. Time-ordered with random low bits, so machines
/// sharing a database do not collide, and always increasing in one process.
pub fn new_id() -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let candidate = (millis << 20) | (random_u128() as i64 & 0xF_FFFF);
    let previous = LAST
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |last| {
            Some(candidate.max(last + 1))
        })
        .unwrap_or(candidate);
    candidate.max(previous + 1)
}

/// A lowercase, filesystem-safe folder name for a project, used in object
/// keys so files are easy to find in the bucket instead of under a number.
/// Returns `project` when the name has no ASCII letters or digits.
pub fn project_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut separator = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
            separator = false;
        } else if !slug.is_empty() && !separator {
            slug.push('-');
            separator = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug.truncate(48);
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("project");
    }
    slug
}

/// A new object key under a project folder named after the project, unique
/// even across machines.
pub fn object_key(project_name: &str, folder: &str, name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Keep the end, where the extension is.
    let tail = &safe[safe.len().saturating_sub(100)..];
    format!(
        "{}/{folder}/{}-{tail}",
        project_slug(project_name),
        new_id()
    )
}

/// A throwaway database for tests that need more than one connection (for
/// example an in-process `devspace-server`). Drops the database when dropped.
#[doc(hidden)]
pub struct ScratchDatabase {
    admin: MysqlConfig,
    database: String,
}

impl ScratchDatabase {
    /// Connection settings pointing at the throwaway database.
    pub fn config(&self) -> MysqlConfig {
        let mut config = self.admin.clone();
        config.database = self.database.clone();
        config
    }
}

impl Drop for ScratchDatabase {
    fn drop(&mut self) {
        let Ok(conn) = Connection::open(&self.admin, "test") else {
            return;
        };
        let _ = conn.execute(&format!("DROP DATABASE IF EXISTS {}", self.database), []);
    }
}

/// Creates a migrated throwaway database, registers the `test-machine`
/// machine, and returns a [`Storage`] with an in-memory object store plus the
/// id of the test account. For tests that drive the HTTP API (which opens a
/// connection per request). `DEVSPACE_TEST_MYSQL` must be set.
#[doc(hidden)]
pub fn scratch_storage() -> (Storage, i64, ScratchDatabase) {
    use std::sync::Arc;

    let spec = std::env::var("DEVSPACE_TEST_MYSQL")
        .expect("DEVSPACE_TEST_MYSQL is not set; run tests with scripts/test.sh");
    let mut parts = spec.splitn(4, ':');
    let mut next = || {
        parts
            .next()
            .expect("DEVSPACE_TEST_MYSQL is host:port:user:password")
    };
    let mut admin = MysqlConfig {
        host: next().to_owned(),
        port: next().parse().expect("port"),
        user: next().to_owned(),
        password: Zeroizing::new(next().to_owned()),
        database: "information_schema".to_owned(),
        require_tls: false,
    };
    let database = format!(
        "devspace_test_{}_{}",
        std::process::id(),
        SCRATCH_COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    let admin_conn = Connection::open(&admin, "test").expect("test server");
    for sql in [
        format!("DROP DATABASE IF EXISTS {database}"),
        format!("CREATE DATABASE {database}"),
    ] {
        admin_conn.execute(&sql, []).expect("create test database");
    }
    let guard = ScratchDatabase {
        admin: admin.clone(),
        database: database.clone(),
    };
    admin.database = database;
    let conn = Connection::open(&admin, "test-machine").expect("test database");
    crate::run_migrations(&conn).expect("migrate");
    crate::register_machine(&conn, "test-machine").expect("register");
    let user =
        crate::users::UserRepo::find_or_create(&conn, "test-user", "test@example.com", "Test", 0)
            .expect("test user");
    drop(conn);
    let storage = Storage {
        mysql: admin,
        objects: Arc::new(crate::MemoryObjectStore::default()),
        machine_id: "test-machine".to_owned(),
        google: None,
        device_google: None,
        google_web_client_id: None,
    };
    (storage, user.id, guard)
}

/// A migrated database of its own for one test, dropped with the connection.
/// `DEVSPACE_TEST_MYSQL` is `host:port:user:password`; the user needs rights on
/// `devspace_test_%`. Run `scripts/test.sh`.
#[doc(hidden)]
pub fn scratch_connection() -> Connection {
    let spec = std::env::var("DEVSPACE_TEST_MYSQL")
        .expect("DEVSPACE_TEST_MYSQL is not set; run tests with scripts/test.sh");
    let mut parts = spec.splitn(4, ':');
    let mut next = || {
        parts
            .next()
            .expect("DEVSPACE_TEST_MYSQL is host:port:user:password")
    };
    let mut config = MysqlConfig {
        host: next().to_owned(),
        port: next().parse().expect("port"),
        user: next().to_owned(),
        password: Zeroizing::new(next().to_owned()),
        database: "information_schema".to_owned(),
        require_tls: false,
    };
    let database = format!(
        "devspace_test_{}_{}",
        std::process::id(),
        SCRATCH_COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    let admin = Connection::open(&config, "test").expect("test server");
    for sql in [
        format!("DROP DATABASE IF EXISTS {database}"),
        format!("CREATE DATABASE {database}"),
    ] {
        admin.execute(&sql, []).expect("create test database");
    }
    config.database = database.clone();
    let mut conn = Connection::open(&config, "test").expect("test database");
    conn.set_scratch(database);
    crate::run_migrations(&conn).expect("migrate");
    crate::register_machine(&conn, "test").expect("register");
    // Tests run as a default user; multi-user tests switch with `set_user`.
    let user =
        crate::users::UserRepo::find_or_create(&conn, "test-user", "test@example.com", "Test", 0)
            .expect("test user");
    conn.set_user(Some(user.id));
    conn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_config_reads_bind_user_and_token() {
        let dir = std::env::temp_dir().join(format!(
            "devspace-http-cfg-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("storage.txt"),
            "mysql_host=127.0.0.1\napi_user=me@example.com\napi_token=test-token\n",
        )
        .unwrap();
        std::fs::write(dir.join(".env"), "API_BIND=0.0.0.0:9999\n").unwrap();
        let cfg = HttpConfig::load(&dir).unwrap();
        assert_eq!(cfg.bind, "0.0.0.0:9999");
        assert_eq!(cfg.url, "http://127.0.0.1:9999", "derived from bind");
        assert_eq!(cfg.user.as_deref(), Some("me@example.com"));
        assert_eq!(cfg.token.as_ref().map(|t| t.as_str()), Some("test-token"));

        std::fs::write(dir.join(".env"), "API_URL=https://devspace.example.com\n").unwrap();
        let cfg = HttpConfig::load(&dir).unwrap();
        assert_eq!(cfg.bind, "127.0.0.1:8787", "default bind");
        assert_eq!(
            cfg.url, "https://devspace.example.com",
            "api_url wins over bind"
        );

        // Google sign-in needs neither: no static token and no static user.
        std::fs::write(dir.join("storage.txt"), "mysql_host=127.0.0.1\n").unwrap();
        let cfg = HttpConfig::load(&dir).unwrap();
        assert!(cfg.user.is_none());
        assert!(cfg.token.is_none());

        // A static token without the account it acts as is a configuration
        // error, and the token never appears in the message.
        std::fs::write(
            dir.join("storage.txt"),
            "mysql_host=127.0.0.1\napi_token=test-token\n",
        )
        .unwrap();
        let err = HttpConfig::load(&dir)
            .err()
            .expect("token needs a user")
            .to_string();
        assert!(err.contains("api_user"), "{err}");
        assert!(!err.contains("test-token"), "no token in errors");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tls_is_dropped_only_for_this_machine_or_when_asked() {
        assert!(!require_tls("127.0.0.1", None));
        assert!(require_tls("db.example.com", None));
        assert!(require_tls("db.example.com", Some("on")));
        assert!(!require_tls("db.example.com", Some("off")));
    }

    #[test]
    fn env_values_are_read_without_mangling_passwords() {
        let env = "# MYSQL_USER=no\nMYSQL_USER = sidqi\nMYSQL_PASSWORD='a#b=c'\nMYSQL_HOST=\n";
        assert_eq!(lookup(env, "mysql_user").as_deref(), Some("sidqi"));
        assert_eq!(lookup(env, "mysql_password").as_deref(), Some("a#b=c"));
        assert_eq!(lookup(env, "mysql_host"), None, "empty means unset");
    }

    #[test]
    fn ids_only_increase_and_keys_are_safe() {
        let ids: Vec<i64> = (0..1000).map(|_| new_id()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        let key = object_key("Abenson", "attachments", "../a b?é.pdf");
        assert!(key.starts_with("abenson/attachments/"));
        assert!(key.ends_with(".._a_b__.pdf"), "{key}");
        assert_eq!(key.matches('/').count(), 2);
        assert_eq!(project_slug("  Finance & Ops!  "), "finance-ops");
        assert_eq!(project_slug("---"), "project");
        assert_eq!(project_slug(&"A".repeat(80)).len(), 48);
    }
}
