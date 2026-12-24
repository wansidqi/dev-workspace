//! Where the database and object storage are, and this machine's identity.
//!
//! `storage.txt` (key=value) in the data directory holds addresses and user
//! names, and the passwords come from the OS keychain (service `devspace`,
//! accounts `mysql` and `s3`). An optional `.env` beside it overrides either,
//! for users who prefer one file; a password written there is plain text.

use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use zeroize::Zeroizing;

use crate::db::{Connection, MysqlConfig};
use crate::{ObjectStore, S3Config, S3ObjectStore, StorageError};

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

/// Everything needed to open connections, shared with background tasks.
#[derive(Clone)]
pub struct Storage {
    pub mysql: MysqlConfig,
    pub objects: Arc<dyn ObjectStore>,
    pub machine_id: String,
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
        let objects = S3ObjectStore::new(S3Config {
            endpoint: value("s3_endpoint")?,
            region: value("s3_region")?,
            bucket: value("s3_bucket")?,
            access_key: value("s3_access_key")?,
            secret_key: password("s3_secret_key", "s3")?,
        })?;
        objects.ensure_bucket()?;
        Ok(Self {
            mysql,
            objects: Arc::new(objects),
            machine_id: machine_id(root)?,
        })
    }

    /// Opens a connection for this machine.
    pub fn connect(&self) -> Result<Connection, StorageError> {
        Connection::open(&self.mysql, &self.machine_id)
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

/// A new object key under a project, unique even across machines.
pub fn object_key(project: devspace_core::ProjectId, folder: &str, name: &str) -> String {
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
    format!("projects/{}/{folder}/{}-{tail}", project.0, new_id())
}

/// A migrated database of its own for one test, dropped with the connection.
/// `DEVSPACE_TEST_MYSQL` is `host:port:user:password`; the user needs rights on
/// `devspace_test_%`. Run `scripts/test.sh`.
#[doc(hidden)]
pub fn scratch_connection() -> Connection {
    static COUNTER: AtomicI64 = AtomicI64::new(0);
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
        COUNTER.fetch_add(1, Ordering::SeqCst)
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
    conn
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let key = object_key(devspace_core::ProjectId(3), "attachments", "../a b?é.pdf");
        assert!(key.starts_with("projects/3/attachments/"));
        assert!(key.ends_with(".._a_b__.pdf"), "{key}");
        assert_eq!(key.matches('/').count(), 3);
    }
}
