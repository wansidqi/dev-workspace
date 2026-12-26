//! Object storage for note bodies and attachment contents. The bytes live in
//! the store; the database only records the object's key.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Mutex;
use std::time::Duration;

use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use zeroize::Zeroizing;

use crate::StorageError;

/// Where file contents are kept. Calls block on the network, so they belong
/// on a background task, never the UI thread.
pub trait ObjectStore: Send + Sync {
    /// Stores exactly `len` bytes under `key`, replacing any earlier object.
    /// Streams from `content`, so large files are not held in memory.
    fn put(&self, key: &str, content: &mut dyn Read, len: u64) -> Result<(), StorageError>;

    /// Opens an object for streaming.
    fn get(&self, key: &str) -> Result<Box<dyn Read + Send>, StorageError>;

    /// Removes an object. Removing one that does not exist succeeds.
    fn delete(&self, key: &str) -> Result<(), StorageError>;
}

/// Accepts only keys made of plain `/`-separated ASCII segments, so a key read
/// from the database can never escape its prefix or alter the request URL.
fn check_key(key: &str) -> Result<(), StorageError> {
    let segment_ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if key.len() <= 512 && key.split('/').all(segment_ok) {
        Ok(())
    } else {
        Err(StorageError::ObjectStore("invalid object key".into()))
    }
}

/// Settings of an S3-compatible server.
pub struct S3Config {
    /// For example `https://files.example.com:9000`.
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: Zeroizing<String>,
}

/// Settings of the HTTP object storage API (one bucket, static API key).
pub struct ApiConfig {
    /// Base URL of the API, for example `http://127.0.0.1:3001`.
    pub endpoint: String,
    /// Optional base URL of a public read host, for example
    /// `https://s3.sidqi.me`. When set, reads use `/<bucket>/<key>` there and
    /// only uploads, deletes and bucket checks use the API above.
    pub read_endpoint: Option<String>,
    pub bucket: String,
    /// Prefix prepended to every object key, for example `devspace` so keys
    /// live under `documents/devspace/...`. Empty means no prefix.
    pub key_prefix: String,
    pub api_key: Zeroizing<String>,
}

/// Percent-encodes every byte except RFC 3986 unreserved characters. Keys are
/// encoded as one segment, so a `/` in an object key is sent as `%2F`.
fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

/// The ScriptC-style object storage HTTP API: bucket operations and raw
/// object upload/download under `/api/v1`, authorised by a bearer API key.
pub struct ApiObjectStore {
    base: String,
    read_base: Option<String>,
    bucket: String,
    key_prefix: String,
    api_key: Zeroizing<String>,
    agent: ureq::Agent,
}

fn checked_base(raw: &str, what: &str) -> Result<String, StorageError> {
    let url = url::Url::parse(raw.trim()).map_err(|_| StorageError::ObjectStore(what.into()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(StorageError::ObjectStore(format!(
            "{what}: endpoint must be http or https"
        )));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

impl ApiObjectStore {
    pub fn new(config: ApiConfig) -> Result<Self, StorageError> {
        let base = checked_base(&config.endpoint, "invalid endpoint URL")?;
        let read_base = config
            .read_endpoint
            .as_deref()
            .map(|raw| checked_base(raw, "invalid read endpoint URL"))
            .transpose()?
            .filter(|raw| raw != &base);
        let bucket = config.bucket.trim().to_owned();
        if bucket.len() < 3
            || bucket.len() > 63
            || !bucket
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'-' || b.is_ascii_digit())
            || !bucket.as_bytes()[0].is_ascii_alphanumeric()
            || !bucket.as_bytes()[bucket.len() - 1].is_ascii_alphanumeric()
        {
            return Err(StorageError::ObjectStore("invalid bucket name".into()));
        }
        if config.api_key.trim().is_empty() {
            return Err(StorageError::ObjectStore(
                "no object storage API key configured".into(),
            ));
        }
        let key_prefix = config
            .key_prefix
            .trim()
            .trim_matches('/')
            .to_owned();
        if !key_prefix.is_empty() {
            check_key(&key_prefix)?;
        }
        Ok(Self {
            base,
            read_base,
            bucket,
            key_prefix,
            api_key: config.api_key,
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(60))
                .timeout_write(Duration::from_secs(60))
                .build(),
        })
    }

    fn authorization(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("Bearer {}", self.api_key.as_str()))
    }

    fn prefixed_key(&self, key: &str) -> String {
        if self.key_prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{}/{}", self.key_prefix, key)
        }
    }

    fn object_url(&self, key: &str) -> String {
        format!(
            "{}/api/v1/buckets/{}/objects/{}",
            self.base,
            encode_component(&self.bucket),
            encode_component(&self.prefixed_key(key))
        )
    }

    /// Public read URL on a host that serves objects at `/<bucket>/<key>`.
    /// A cache-busting query keeps reloads from seeing an earlier version of
    /// an object whose key was overwritten in place.
    fn read_url(&self, base: &str, key: &str) -> String {
        let path = self
            .prefixed_key(key)
            .split('/')
            .map(encode_component)
            .collect::<Vec<_>>()
            .join("/");
        format!(
            "{}/{}/{}?devspace={}",
            base,
            encode_component(&self.bucket),
            path,
            crate::new_id()
        )
    }

    /// Creates the bucket when it does not exist yet. Fails only when the
    /// server rejects the request for another reason.
    pub fn ensure_bucket(&self) -> Result<(), StorageError> {
        let bucket_url = format!(
            "{}/api/v1/buckets/{}",
            self.base,
            encode_component(&self.bucket)
        );
        match self
            .agent
            .get(&bucket_url)
            .set("Authorization", &self.authorization())
            .call()
        {
            Ok(_) => return Ok(()),
            Err(ureq::Error::Status(404, _)) => {}
            Err(e) => return Err(request_error(e)),
        }
        let body = format!("{{\"name\":\"{}\"}}", self.bucket);
        match self
            .agent
            .post(&format!("{}/api/v1/buckets", self.base))
            .set("Authorization", &self.authorization())
            .set("Content-Type", "application/json")
            .send_string(&body)
        {
            Ok(_) | Err(ureq::Error::Status(409, _)) => Ok(()),
            Err(e) => Err(request_error(e)),
        }
    }
}

impl ObjectStore for ApiObjectStore {
    fn put(&self, key: &str, content: &mut dyn Read, len: u64) -> Result<(), StorageError> {
        check_key(key)?;
        let url = self.object_url(key);
        let auth = self.authorization();
        self.agent
            .put(&url)
            .set("Authorization", &auth)
            .set("Content-Length", &len.to_string())
            .send(content.take(len))
            .map_err(request_error)?;
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Box<dyn Read + Send>, StorageError> {
        check_key(key)?;
        if let Some(base) = &self.read_base {
            let url = self.read_url(base, key);
            if let Ok(response) = self.agent.get(&url).call() {
                return Ok(Box::new(response.into_reader()));
            }
        }
        let url = self.object_url(key);
        let auth = self.authorization();
        let response = self
            .agent
            .get(&url)
            .set("Authorization", &auth)
            .call()
            .map_err(request_error)?;
        Ok(Box::new(response.into_reader()))
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        check_key(key)?;
        let url = self.object_url(key);
        let auth = self.authorization();
        match self.agent.delete(&url).set("Authorization", &auth).call() {
            Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(e) => Err(request_error(e)),
        }
    }
}

/// An S3-compatible store (path-style addressing, which self-hosted servers
/// expect).
pub struct S3ObjectStore {
    bucket: Bucket,
    credentials: Credentials,
    agent: ureq::Agent,
}

/// How long a signed request stays valid; it is used immediately.
const SIGNATURE_LIFETIME: Duration = Duration::from_secs(15 * 60);

impl S3ObjectStore {
    pub fn new(config: S3Config) -> Result<Self, StorageError> {
        let endpoint = url::Url::parse(&config.endpoint)
            .map_err(|_| StorageError::ObjectStore("invalid endpoint URL".into()))?;
        let bucket = Bucket::new(endpoint, UrlStyle::Path, config.bucket, config.region)
            .map_err(|e| StorageError::ObjectStore(format!("invalid bucket: {e}")))?;
        Ok(Self {
            bucket,
            credentials: Credentials::new(config.access_key, config.secret_key.as_str()),
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(60))
                .timeout_write(Duration::from_secs(60))
                .build(),
        })
    }

    /// Creates the bucket if the server does not have it yet.
    pub fn ensure_bucket(&self) -> Result<(), StorageError> {
        let url = self
            .bucket
            .create_bucket(&self.credentials)
            .sign(SIGNATURE_LIFETIME);
        match self.agent.put(url.as_str()).call() {
            Ok(_) | Err(ureq::Error::Status(409, _)) => Ok(()),
            Err(e) => Err(request_error(e)),
        }
    }
}

/// `ureq`'s own message contains the request URL, which carries the signature
/// and access key, so only the status or the failure kind is kept.
fn request_error(error: ureq::Error) -> StorageError {
    StorageError::ObjectStore(match error {
        ureq::Error::Status(code, _) => format!("server answered with status {code}"),
        ureq::Error::Transport(t) => format!("could not reach the server ({})", t.kind()),
    })
}

impl ObjectStore for S3ObjectStore {
    fn put(&self, key: &str, content: &mut dyn Read, len: u64) -> Result<(), StorageError> {
        check_key(key)?;
        let url = self
            .bucket
            .put_object(Some(&self.credentials), key)
            .sign(SIGNATURE_LIFETIME);
        self.agent
            .put(url.as_str())
            .set("Content-Length", &len.to_string())
            .send(content.take(len))
            .map_err(request_error)?;
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Box<dyn Read + Send>, StorageError> {
        check_key(key)?;
        let url = self
            .bucket
            .get_object(Some(&self.credentials), key)
            .sign(SIGNATURE_LIFETIME);
        let response = self.agent.get(url.as_str()).call().map_err(request_error)?;
        Ok(Box::new(response.into_reader()))
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        check_key(key)?;
        let url = self
            .bucket
            .delete_object(Some(&self.credentials), key)
            .sign(SIGNATURE_LIFETIME);
        match self.agent.delete(url.as_str()).call() {
            Ok(_) | Err(ureq::Error::Status(404, _)) => Ok(()),
            Err(e) => Err(request_error(e)),
        }
    }
}

/// In-memory store for tests.
#[derive(Default)]
pub struct MemoryObjectStore {
    objects: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemoryObjectStore {
    fn objects(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<u8>>> {
        // A panic while holding the lock cannot leave the map half-written.
        self.objects.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl ObjectStore for MemoryObjectStore {
    fn put(&self, key: &str, content: &mut dyn Read, len: u64) -> Result<(), StorageError> {
        check_key(key)?;
        let mut bytes = Vec::new();
        content.take(len).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != len {
            return Err(StorageError::ObjectStore(
                "content is shorter than stated".into(),
            ));
        }
        self.objects().insert(key.to_owned(), bytes);
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Box<dyn Read + Send>, StorageError> {
        check_key(key)?;
        let bytes = self
            .objects()
            .get(key)
            .cloned()
            .ok_or_else(|| StorageError::ObjectStore("object not found".into()))?;
        Ok(Box::new(Cursor::new(bytes)))
    }

    fn delete(&self, key: &str) -> Result<(), StorageError> {
        check_key(key)?;
        self.objects().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(store: &dyn ObjectStore, key: &str) -> Vec<u8> {
        let mut out = Vec::new();
        store.get(key).unwrap().read_to_end(&mut out).unwrap();
        out
    }

    /// The behaviour every store must have.
    fn round_trip(store: &dyn ObjectStore) {
        let key = "projects/1/attachments/round-trip.bin";
        // Larger than any internal buffer.
        let content: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect();
        store
            .put(key, &mut content.as_slice(), content.len() as u64)
            .unwrap();
        assert_eq!(read_all(store, key), content);

        store.put(key, &mut b"new".as_slice(), 3).unwrap();
        assert_eq!(read_all(store, key), b"new");

        store.put(key, &mut b"".as_slice(), 0).unwrap();
        assert!(read_all(store, key).is_empty());

        store.delete(key).unwrap();
        assert!(store.get(key).is_err());
        store.delete(key).unwrap();
    }

    #[test]
    fn memory_store_round_trips() {
        round_trip(&MemoryObjectStore::default());
    }

    #[test]
    fn unsafe_keys_are_refused() {
        let store = MemoryObjectStore::default();
        for bad in ["", "/a", "a/", "a//b", "../a", "a/..", "a?x=1", "a b", "é"] {
            assert!(
                store.put(bad, &mut b"x".as_slice(), 1).is_err(),
                "{bad:?} must be rejected"
            );
        }
    }

    fn test_config(secret: &str) -> Option<S3Config> {
        Some(S3Config {
            endpoint: std::env::var("DEVSPACE_TEST_S3_ENDPOINT").ok()?,
            bucket: "devspace-test".into(),
            region: "us-east-1".into(),
            access_key: std::env::var("DEVSPACE_TEST_S3_ACCESS_KEY").ok()?,
            secret_key: Zeroizing::new(secret.to_owned()),
        })
    }

    #[test]
    fn api_store_encodes_keys_and_rejects_bad_settings() {
        let config = || ApiConfig {
            endpoint: "http://127.0.0.1:3001/".into(),
            read_endpoint: Some("https://s3.sidqi.me/".into()),
            bucket: "documents".into(),
            key_prefix: "devspace".into(),
            api_key: Zeroizing::new("test-api-key-1234".into()),
        };
        let store = ApiObjectStore::new(config()).unwrap();
        assert_eq!(
            store.object_url("projects/1/notes/a.md"),
            "http://127.0.0.1:3001/api/v1/buckets/documents/objects/devspace%2Fprojects%2F1%2Fnotes%2Fa.md"
        );
        let read = store.read_url(store.read_base.as_deref().unwrap(), "projects/1/notes/a.md");
        assert!(read.starts_with("https://s3.sidqi.me/documents/devspace/projects/1/notes/a.md?devspace="));
        let mut bad = config();
        bad.key_prefix = "../escape".into();
        assert!(ApiObjectStore::new(bad).is_err());
        let mut bad = config();
        bad.bucket = "bad bucket".into();
        assert!(ApiObjectStore::new(bad).is_err());
        let mut bad = config();
        bad.endpoint = "file:///tmp".into();
        assert!(ApiObjectStore::new(bad).is_err());
        let mut bad = config();
        bad.read_endpoint = Some("file:///tmp".into());
        assert!(ApiObjectStore::new(bad).is_err());
        let mut bad = config();
        bad.api_key = Zeroizing::new("  ".into());
        assert!(ApiObjectStore::new(bad).is_err());
    }

    /// Runs only against a real HTTP object storage API.
    #[test]
    fn api_store_round_trips() {
        let (Ok(endpoint), Ok(key)) = (
            std::env::var("DEVSPACE_TEST_OBJECT_API_ENDPOINT"),
            std::env::var("DEVSPACE_TEST_OBJECT_API_KEY"),
        ) else {
            return;
        };
        let bucket = std::env::var("DEVSPACE_TEST_OBJECT_API_BUCKET")
            .unwrap_or_else(|_| "devspace-test".into());
        let key_prefix = std::env::var("DEVSPACE_TEST_OBJECT_API_KEY_PREFIX").unwrap_or_default();
        let store = ApiObjectStore::new(ApiConfig {
            endpoint,
            read_endpoint: None,
            bucket,
            key_prefix,
            api_key: Zeroizing::new(key),
        })
        .unwrap();
        store.ensure_bucket().unwrap();
        store.ensure_bucket().unwrap();
        round_trip(&store);
        let error = ApiObjectStore::new(ApiConfig {
            endpoint: store.base.clone(),
            read_endpoint: None,
            bucket: store.bucket.clone(),
            key_prefix: store.key_prefix.clone(),
            api_key: Zeroizing::new("wrong-api-key-1234".into()),
        })
        .unwrap()
        .put("a", &mut b"x".as_slice(), 1)
        .unwrap_err();
        assert!(!error.to_string().contains("wrong-api-key"));
    }

    /// Runs only against a real server (see `DEVSPACE_TEST_S3_*`).
    #[test]
    fn s3_store_round_trips() {
        let Ok(secret) = std::env::var("DEVSPACE_TEST_S3_SECRET_KEY") else {
            return;
        };
        let Some(config) = test_config(&secret) else {
            return;
        };
        let store = S3ObjectStore::new(config).unwrap();
        store.ensure_bucket().unwrap();
        store.ensure_bucket().unwrap();
        round_trip(&store);

        let wrong = S3ObjectStore::new(test_config("wrong-secret").unwrap()).unwrap();
        let error = wrong.put("a", &mut b"x".as_slice(), 1).unwrap_err();
        assert!(
            !error.to_string().contains("X-Amz"),
            "the signed URL must not leak: {error}"
        );
    }
}
