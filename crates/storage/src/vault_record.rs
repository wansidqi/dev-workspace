//! Persistence for the single [`VaultRecord`] shared by every computer.

use crate::db::{is_duplicate, params, Connection};
use crate::{StorageError, VaultRecord};

pub struct VaultRepo;

impl VaultRepo {
    /// The signed-in user's vault settings, or `None` before a PIN was set.
    pub fn load(conn: &Connection) -> Result<Option<VaultRecord>, StorageError> {
        let user = conn.user_id()?;
        conn.query_opt(
            "SELECT salt, memory_kib, passes, nonce, check_value FROM vault WHERE user_id = ?1",
            params![user],
            |r| {
                Ok(VaultRecord {
                    salt: r.get(0)?,
                    memory_kib: r.get(1)?,
                    passes: r.get(2)?,
                    nonce: r.get(3)?,
                    check: r.get(4)?,
                })
            },
        )
    }

    /// Saves a new vault for the signed-in user. Fails if one exists, so a
    /// PIN set on another computer is never overwritten.
    pub fn create(conn: &Connection, record: &VaultRecord) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        conn.execute(
            "INSERT INTO vault (user_id, salt, memory_kib, passes, nonce, check_value)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                user,
                record.salt,
                record.memory_kib,
                record.passes,
                record.nonce,
                record.check,
            ],
        )
        .map(|_| ())
        .map_err(|e| {
            if is_duplicate(&e) {
                StorageError::Domain(anyhow::anyhow!(
                    "a PIN was already set on another computer; unlock with that one"
                ))
            } else {
                e
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch_connection;

    #[test]
    fn saved_once_and_read_back() {
        let conn = scratch_connection();
        assert_eq!(VaultRepo::load(&conn).unwrap(), None);
        let (record, _) = crate::VaultRecord::create("123456").unwrap();
        VaultRepo::create(&conn, &record).unwrap();
        assert_eq!(VaultRepo::load(&conn).unwrap(), Some(record.clone()));
        assert!(VaultRepo::create(&conn, &record).is_err());
    }
}
