//! Per-device sign-in sessions: Google sign-in creates one row per device.
//! Only the SHA-256 hash of the bearer token is stored; the token itself is
//! shown once to the client. Sessions can be revoked individually and the
//! table is not scoped by `user_id` on the connection because the token
//! lookup is what identifies the user in the first place.

use chacha20poly1305::aead::{rand_core::RngCore, OsRng};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::db::{params, Connection, Row};
use crate::StorageError;

/// A device's sign-in session (metadata only; the token hash never leaves
/// the server's lookup path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: i64,
    pub user_id: i64,
    pub label: String,
    pub created_at: i64,
    pub last_used_at: i64,
}

pub struct SessionRepo;

/// A fresh random bearer token: 32 bytes from the OS RNG as lowercase hex.
pub fn new_session_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Lowercase hex SHA-256 of a bearer token. Only this hash is stored.
pub fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl SessionRepo {
    /// Records a session for `user_id`. `token_hash` is [`hash_token`] of the
    /// token handed to the client.
    pub fn create(
        conn: &Connection,
        user_id: i64,
        token_hash: &str,
        label: &str,
        now: i64,
    ) -> Result<i64, StorageError> {
        conn.execute(
            "INSERT INTO sessions (user_id, token_hash, label, created_at, last_used_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![user_id, token_hash, label, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// The active (not revoked) session for a token hash, if any.
    pub fn find_active(
        conn: &Connection,
        token_hash: &str,
    ) -> Result<Option<Session>, StorageError> {
        conn.query_opt(
            "SELECT id, user_id, label, created_at, last_used_at FROM sessions
             WHERE token_hash = ?1 AND revoked_at IS NULL",
            params![token_hash],
            from_row,
        )
    }

    /// Remembers when the session was last used.
    pub fn touch(conn: &Connection, id: i64, now: i64) -> Result<(), StorageError> {
        conn.execute(
            "UPDATE sessions SET last_used_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// Revokes a session (sign out on that device).
    pub fn revoke(conn: &Connection, id: i64, now: i64) -> Result<(), StorageError> {
        conn.execute(
            "UPDATE sessions SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
            params![id, now],
        )?;
        Ok(())
    }

    /// Revokes the session that owns `token_hash`. Returns whether one was
    /// active.
    pub fn revoke_by_hash(
        conn: &Connection,
        token_hash: &str,
        now: i64,
    ) -> Result<bool, StorageError> {
        let changed = conn.execute(
            "UPDATE sessions SET revoked_at = ?2
             WHERE token_hash = ?1 AND revoked_at IS NULL",
            params![token_hash, now],
        )?;
        Ok(changed > 0)
    }

    /// Every session of a user, newest first (active and revoked).
    pub fn list_for_user(conn: &Connection, user_id: i64) -> Result<Vec<Session>, StorageError> {
        conn.query(
            "SELECT id, user_id, label, created_at, last_used_at FROM sessions
             WHERE user_id = ?1 ORDER BY created_at DESC, id DESC",
            params![user_id],
            from_row,
        )
    }
}

fn from_row(row: &Row) -> Result<Session, StorageError> {
    Ok(Session {
        id: row.get(0)?,
        user_id: row.get(1)?,
        label: row.get(2)?,
        created_at: row.get(3)?,
        last_used_at: row.get(4)?,
    })
}

// ---- the desktop app's stored session token (OS keychain) ----

const SERVICE: &str = "devspace";
const SESSION_ACCOUNT: &str = "session_token";

fn keychain() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, SESSION_ACCOUNT).map_err(|e| e.to_string())
}

/// Saves (replacing) the desktop session token in the OS keychain.
pub fn save_session_token(token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("the session token must not be empty".into());
    }
    keychain()?.set_password(token).map_err(|e| e.to_string())
}

/// The saved desktop session token, if any.
pub fn load_session_token() -> Option<Zeroizing<String>> {
    keychain()
        .ok()?
        .get_password()
        .ok()
        .filter(|t| !t.trim().is_empty())
        .map(Zeroizing::new)
}

/// Forgets the desktop session token (sign out). Succeeds when there was none.
pub fn clear_session_token() -> Result<(), String> {
    match keychain()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scratch_connection, UserRepo};

    #[test]
    fn tokens_are_random_and_only_their_hash_is_stored() {
        let a = new_session_token();
        let b = new_session_token();
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        let hash = hash_token(&a);
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, hash_token(&a));
        assert_ne!(hash, a);
    }

    #[test]
    fn session_round_trip_revoke_and_user_scoping() {
        let conn = scratch_connection();
        let ann = UserRepo::find_or_create(&conn, "sub-ann", "ann@example.com", "Ann", 1).unwrap();
        let bob = UserRepo::find_or_create(&conn, "sub-bob", "bob@example.com", "Bob", 2).unwrap();
        let token = new_session_token();
        let hash = hash_token(&token);
        let id = SessionRepo::create(&conn, ann.id, &hash, "desktop", 100).unwrap();
        SessionRepo::create(&conn, bob.id, &hash_token("other-token"), "phone", 110).unwrap();

        let found = SessionRepo::find_active(&conn, &hash).unwrap().unwrap();
        assert_eq!(found.id, id);
        assert_eq!(found.user_id, ann.id);
        assert_eq!(found.label, "desktop");
        assert_eq!(found.created_at, 100);

        SessionRepo::touch(&conn, id, 200).unwrap();
        assert_eq!(
            SessionRepo::find_active(&conn, &hash)
                .unwrap()
                .unwrap()
                .last_used_at,
            200
        );

        // Per user: each account only sees its own sessions.
        assert_eq!(SessionRepo::list_for_user(&conn, ann.id).unwrap().len(), 1);
        assert_eq!(SessionRepo::list_for_user(&conn, bob.id).unwrap().len(), 1);
        assert_eq!(
            SessionRepo::list_for_user(&conn, bob.id).unwrap()[0].label,
            "phone"
        );

        assert!(SessionRepo::revoke_by_hash(&conn, &hash, 300).unwrap());
        assert!(!SessionRepo::revoke_by_hash(&conn, &hash, 301).unwrap());
        assert!(SessionRepo::find_active(&conn, &hash).unwrap().is_none());
        assert!(
            SessionRepo::find_active(&conn, &hash_token("other-token"))
                .unwrap()
                .is_some(),
            "other devices stay signed in"
        );

        // Sessions go with the account.
        conn.execute("DELETE FROM users WHERE id = ?1", params![ann.id])
            .unwrap();
        assert!(SessionRepo::list_for_user(&conn, ann.id)
            .unwrap()
            .is_empty());
    }
}
