//! A small layer over one MySQL connection.
//!
//! Repositories take `&Connection` and write placeholders as `?1`, `?2`, ...
//! (numbers may repeat or appear out of order); they are rewritten into the
//! positional form MySQL understands.

use std::cell::{Cell, RefCell};

use mysql::consts::CapabilityFlags;
use mysql::prelude::{FromValue, Queryable};
use mysql::{Conn, Opts, OptsBuilder, SslOpts, Value};
use zeroize::Zeroizing;

use crate::StorageError;

/// How to reach the MySQL server.
#[derive(Clone)]
pub struct MysqlConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Zeroizing<String>,
    pub database: String,
    /// Off only for a server on this machine or a trusted tunnel.
    pub require_tls: bool,
}

impl MysqlConfig {
    fn opts(&self) -> Opts {
        let mut opts = OptsBuilder::new()
            .ip_or_hostname(Some(self.host.clone()))
            .tcp_port(self.port)
            .user(Some(self.user.clone()))
            .pass(Some(self.password.as_str()))
            .db_name(Some(self.database.clone()))
            // Keep the connection where the caller pointed it, TLS included.
            .prefer_socket(false)
            .tcp_connect_timeout(Some(std::time::Duration::from_secs(10)))
            // An UPDATE that changes nothing still reports the rows it found.
            .additional_capabilities(CapabilityFlags::CLIENT_FOUND_ROWS);
        if self.require_tls {
            opts = opts.ssl_opts(Some(SslOpts::default()));
        }
        opts.into()
    }
}

/// One open connection, plus which machine is using it (repo paths and
/// project folders differ from machine to machine).
pub struct Connection {
    conn: RefCell<Conn>,
    opts: Opts,
    machine_id: String,
    in_transaction: Cell<bool>,
    last_insert_id: Cell<i64>,
    /// The signed-in user whose data this connection may read and write.
    user_id: Cell<Option<i64>>,
    /// A throwaway database to drop with the connection (tests).
    scratch: Option<String>,
}

/// Turns a value into a query parameter; used by [`params!`].
pub(crate) fn param<T: Clone + Into<Value>>(value: &T) -> Value {
    value.clone().into()
}

macro_rules! params {
    ($($value:expr),* $(,)?) => {
        vec![$($crate::db::param(&$value)),*]
    };
}
pub(crate) use params;

/// Rewrites `?N` placeholders to `?`, repeating or reordering the values to
/// match. Quoted text is left alone.
fn positional(sql: &str, params: &[Value]) -> (String, Vec<Value>) {
    let mut out = String::with_capacity(sql.len());
    let mut values = Vec::with_capacity(params.len());
    let mut quote: Option<char> = None;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        match quote {
            Some(q) => {
                if c == '\\' {
                    out.extend(chars.next());
                } else if c == q {
                    quote = None;
                }
            }
            None if matches!(c, '\'' | '"' | '`') => quote = Some(c),
            None if c == '?' => {
                let mut number = 0usize;
                while let Some(digit) = chars.peek().and_then(|d| d.to_digit(10)) {
                    number = number * 10 + digit as usize;
                    chars.next();
                }
                if let Some(value) = number.checked_sub(1).and_then(|i| params.get(i)) {
                    values.push(value.clone());
                }
            }
            None => {}
        }
    }
    (out, values)
}

/// A result row, read by column position.
pub struct Row(mysql::Row);

impl Row {
    pub fn get<T: FromValue>(&self, index: usize) -> Result<T, StorageError> {
        match self.0.get_opt::<T, usize>(index) {
            Some(Ok(value)) => Ok(value),
            _ => Err(StorageError::Domain(anyhow::anyhow!(
                "unexpected value in database column {index}"
            ))),
        }
    }
}

impl Connection {
    /// Opens a connection. `machine_id` identifies this computer.
    pub fn open(config: &MysqlConfig, machine_id: &str) -> Result<Self, StorageError> {
        let opts = config.opts();
        Ok(Self {
            conn: RefCell::new(Conn::new(opts.clone())?),
            opts,
            machine_id: machine_id.to_owned(),
            in_transaction: Cell::new(false),
            last_insert_id: Cell::new(0),
            user_id: Cell::new(None),
            scratch: None,
        })
    }

    pub(crate) fn machine_id(&self) -> &str {
        &self.machine_id
    }

    /// Whether the underlying connection still answers. A connection that sat
    /// idle in a pool may have been dropped by the server or the network
    /// (the MySQL server here is remote, over a tunnel); callers return it
    /// to the pool and ping before reuse instead of failing a statement.
    pub fn ping(&self) -> bool {
        self.conn.borrow_mut().ping().is_ok()
    }

    /// Switches which user's data this connection sees. `None` signs out;
    /// every repository call then fails until a user is set again.
    pub fn set_user(&self, user: Option<i64>) {
        self.user_id.set(user);
    }

    /// The signed-in user, required by every repository call.
    pub(crate) fn user_id(&self) -> Result<i64, StorageError> {
        self.user_id.get().ok_or_else(|| {
            StorageError::Domain(anyhow::anyhow!(
                "not signed in: sign in with Google to use the workspace"
            ))
        })
    }

    pub(crate) fn set_scratch(&mut self, database: String) {
        self.scratch = Some(database);
    }

    /// Runs `work` on the connection. A connection that dropped is replaced
    /// so the next call succeeds; the failed statement is not repeated, as it
    /// may already have taken effect.
    fn with<T>(&self, work: impl FnOnce(&mut Conn) -> mysql::Result<T>) -> Result<T, StorageError> {
        let mut conn = self.conn.borrow_mut();
        let result = work(&mut conn);
        if matches!(result, Err(mysql::Error::IoError(_))) && !self.in_transaction.get() {
            if let Ok(fresh) = Conn::new(self.opts.clone()) {
                *conn = fresh;
            }
        }
        Ok(result?)
    }

    /// Runs one statement and returns how many rows it affected.
    pub fn execute(&self, sql: &str, params: impl AsRef<[Value]>) -> Result<usize, StorageError> {
        let (sql, values) = positional(sql, params.as_ref());
        let (affected, inserted) = self.with(|conn| {
            conn.exec_drop(sql, values)?;
            Ok((conn.affected_rows(), conn.last_insert_id()))
        })?;
        self.last_insert_id.set(inserted as i64);
        Ok(affected as usize)
    }

    /// The id the database gave the last inserted row.
    pub fn last_insert_rowid(&self) -> i64 {
        self.last_insert_id.get()
    }

    /// Every row of a query, mapped.
    pub fn query<T>(
        &self,
        sql: &str,
        params: impl AsRef<[Value]>,
        map: impl FnMut(&Row) -> Result<T, StorageError>,
    ) -> Result<Vec<T>, StorageError> {
        let (sql, values) = positional(sql, params.as_ref());
        let rows: Vec<mysql::Row> = self.with(|conn| conn.exec(sql, values))?;
        let mut map = map;
        rows.into_iter().map(|row| map(&Row(row))).collect()
    }

    /// The first row of a query, if there is one.
    pub fn query_opt<T>(
        &self,
        sql: &str,
        params: impl AsRef<[Value]>,
        map: impl FnOnce(&Row) -> Result<T, StorageError>,
    ) -> Result<Option<T>, StorageError> {
        let (sql, values) = positional(sql, params.as_ref());
        let row: Option<mysql::Row> = self.with(|conn| conn.exec_first(sql, values))?;
        row.map(|r| map(&Row(r))).transpose()
    }

    /// The first row of a query that must return one.
    pub fn query_row<T>(
        &self,
        sql: &str,
        params: impl AsRef<[Value]>,
        map: impl FnOnce(&Row) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        self.query_opt(sql, params, map)?
            .ok_or_else(|| StorageError::Domain(anyhow::anyhow!("no such row")))
    }

    /// Runs `work` in a transaction, rolled back if it fails. A call inside
    /// another transaction joins it.
    pub fn transaction<T>(
        &self,
        work: impl FnOnce() -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        if self.in_transaction.get() {
            return work();
        }
        self.with(|conn| conn.query_drop("START TRANSACTION"))?;
        self.in_transaction.set(true);
        let result = work();
        self.in_transaction.set(false);
        match result {
            Ok(value) => {
                self.with(|conn| conn.query_drop("COMMIT"))?;
                Ok(value)
            }
            Err(e) => {
                // The original error matters more than a failed rollback; the
                // server rolls back by itself when a connection is lost.
                let _ = self.with(|conn| conn.query_drop("ROLLBACK"));
                Err(e)
            }
        }
    }

    pub(crate) fn raw(&self) -> std::cell::RefMut<'_, Conn> {
        self.conn.borrow_mut()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(database) = &self.scratch {
            let _ = self
                .conn
                .get_mut()
                .query_drop(format!("DROP DATABASE IF EXISTS {database}"));
        }
    }
}

/// Whether an error is MySQL's "duplicate key".
pub(crate) fn is_duplicate(error: &StorageError) -> bool {
    matches!(error, StorageError::Mysql(mysql::Error::MySqlError(e)) if e.code == 1062)
}

/// Whether an error is a refused foreign key.
pub(crate) fn is_missing_reference(error: &StorageError) -> bool {
    matches!(error, StorageError::Mysql(mysql::Error::MySqlError(e)) if e.code == 1452)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_placeholders_become_positional() {
        let values = vec![Value::Int(1), Value::Int(2)];
        let (sql, out) = positional("a = ?2 AND b = ?1 AND c = ?2 AND d = '?1\\'?'", &values);
        assert_eq!(sql, "a = ? AND b = ? AND c = ? AND d = '?1\\'?'");
        assert_eq!(out, vec![Value::Int(2), Value::Int(1), Value::Int(2)]);
    }
}
