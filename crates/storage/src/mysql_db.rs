//! MySQL 8 connection and schema.
//!
//! Differences from the SQLite schema, all because several machines now share
//! one database:
//! - ids are assigned by the database;
//! - repo paths and project folders are per machine;
//! - notes and attachments hold an object storage key, not a file path, and
//!   there are no linked attachments;
//! - project scoping is enforced by composite foreign keys instead of
//!   triggers (creating triggers often needs elevated privileges).

use mysql::prelude::Queryable;
use mysql::{Conn, OptsBuilder, SslOpts, TxOpts};
use zeroize::Zeroizing;

use crate::StorageError;

/// How to reach the MySQL server.
pub struct MysqlConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Zeroizing<String>,
    pub database: String,
    /// Off only for a server on this machine or a trusted tunnel.
    pub require_tls: bool,
}

/// Opens a connection. Does not run migrations.
pub fn connect_mysql(config: &MysqlConfig) -> Result<Conn, StorageError> {
    let mut opts = OptsBuilder::new()
        .ip_or_hostname(Some(config.host.clone()))
        .tcp_port(config.port)
        .user(Some(config.user.clone()))
        .pass(Some(config.password.as_str()))
        .db_name(Some(config.database.clone()))
        // Keep the connection where the caller pointed it, TLS included.
        .prefer_socket(false)
        .tcp_connect_timeout(Some(std::time::Duration::from_secs(10)));
    if config.require_tls {
        opts = opts.ssl_opts(Some(SslOpts::default()));
    }
    Ok(Conn::new(opts)?)
}

/// Numbered, immutable schema steps. MySQL commits each DDL statement on its
/// own, so every statement must be safe to run again after a failure part way.
const MIGRATIONS: &[(i64, &[&str])] = &[(
    1,
    &[
        "CREATE TABLE IF NOT EXISTS machines (
            id   CHAR(36) CHARACTER SET ascii NOT NULL PRIMARY KEY,
            name VARCHAR(255) NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS projects (
            id          BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            name        TEXT NOT NULL,
            description MEDIUMTEXT,
            archived    BOOLEAN NOT NULL DEFAULT FALSE,
            created_at  BIGINT NOT NULL,
            updated_at  BIGINT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS repos (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            name       TEXT NOT NULL,
            UNIQUE KEY (id, project_id),
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS repo_paths (
            repo_id    BIGINT NOT NULL,
            machine_id CHAR(36) CHARACTER SET ascii NOT NULL,
            path       TEXT NOT NULL,
            PRIMARY KEY (repo_id, machine_id),
            FOREIGN KEY (repo_id) REFERENCES repos(id) ON DELETE CASCADE,
            FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS project_folders (
            project_id BIGINT NOT NULL,
            machine_id CHAR(36) CHARACTER SET ascii NOT NULL,
            path       TEXT NOT NULL,
            PRIMARY KEY (project_id, machine_id),
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
            FOREIGN KEY (machine_id) REFERENCES machines(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS tasks (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            parent_id  BIGINT,
            title      TEXT NOT NULL,
            status     VARCHAR(16) NOT NULL,
            priority   VARCHAR(16) NOT NULL,
            due_at     BIGINT,
            branch     TEXT,
            created_at BIGINT NOT NULL,
            updated_at BIGINT NOT NULL,
            UNIQUE KEY (id, project_id),
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
            FOREIGN KEY (parent_id, project_id)
                REFERENCES tasks(id, project_id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS task_tags (
            task_id BIGINT NOT NULL,
            tag     VARCHAR(32) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_as_ci NOT NULL,
            PRIMARY KEY (task_id, tag),
            KEY (tag),
            FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS notes (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            task_id    BIGINT,
            kind       VARCHAR(16) NOT NULL,
            title      TEXT NOT NULL,
            object_key VARCHAR(512) CHARACTER SET ascii COLLATE ascii_bin NOT NULL UNIQUE,
            size_bytes BIGINT UNSIGNED NOT NULL DEFAULT 0,
            revision   BIGINT NOT NULL DEFAULT 1,
            updated_at BIGINT NOT NULL,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
            FOREIGN KEY (task_id, project_id)
                REFERENCES tasks(id, project_id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS attachments (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            task_id    BIGINT,
            name       TEXT NOT NULL,
            object_key VARCHAR(512) CHARACTER SET ascii COLLATE ascii_bin NOT NULL UNIQUE,
            size_bytes BIGINT UNSIGNED NOT NULL,
            created_at BIGINT NOT NULL,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE,
            FOREIGN KEY (task_id, project_id)
                REFERENCES tasks(id, project_id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS credentials (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            label      TEXT NOT NULL,
            kind       VARCHAR(32) NOT NULL,
            username   TEXT NOT NULL,
            host       TEXT NOT NULL,
            nonce      VARBINARY(64) NOT NULL,
            ciphertext MEDIUMBLOB NOT NULL,
            created_at BIGINT NOT NULL,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS commit_links (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            task_id    BIGINT NOT NULL,
            repo_id    BIGINT NOT NULL,
            hash       VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
            patch_id   VARCHAR(64) CHARACTER SET ascii,
            status     VARCHAR(32) NOT NULL,
            note       TEXT,
            created_at BIGINT NOT NULL,
            UNIQUE KEY (task_id, repo_id, hash),
            KEY (repo_id, hash),
            FOREIGN KEY (task_id, project_id)
                REFERENCES tasks(id, project_id) ON DELETE CASCADE,
            FOREIGN KEY (repo_id, project_id)
                REFERENCES repos(id, project_id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS task_issue_links (
            task_id        BIGINT NOT NULL PRIMARY KEY,
            project_id     BIGINT NOT NULL,
            repo_id        BIGINT NOT NULL,
            number         BIGINT NOT NULL,
            issue_id       BIGINT NOT NULL,
            remote_updated VARCHAR(64) NOT NULL DEFAULT '',
            UNIQUE KEY (repo_id, number),
            FOREIGN KEY (task_id, project_id)
                REFERENCES tasks(id, project_id) ON DELETE CASCADE,
            FOREIGN KEY (repo_id, project_id)
                REFERENCES repos(id, project_id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS run_commands (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            name       TEXT NOT NULL,
            command    TEXT NOT NULL,
            cwd        TEXT,
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS timesheet_settings (
            id                   TINYINT NOT NULL PRIMARY KEY CHECK (id = 1),
            name                 TEXT NOT NULL,
            role                 TEXT NOT NULL,
            title                TEXT NOT NULL,
            authors              TEXT NOT NULL,
            min_rows             BIGINT NOT NULL,
            est_base             DOUBLE NOT NULL,
            est_line_factor      DOUBLE NOT NULL,
            est_per_extra_commit DOUBLE NOT NULL,
            est_per_extra_day    DOUBLE NOT NULL,
            est_max_per_day      DOUBLE NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS timesheet_reports (
            month   VARCHAR(16) NOT NULL PRIMARY KEY,
            remarks MEDIUMTEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS timesheet_rows (
            id         BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            project_id BIGINT NOT NULL,
            month      VARCHAR(16) NOT NULL,
            `key`      VARCHAR(255) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
            title      TEXT NOT NULL,
            date_from  VARCHAR(32) NOT NULL,
            date_to    VARCHAR(32) NOT NULL,
            hours      DOUBLE,
            auto       BOOLEAN NOT NULL,
            source     VARCHAR(32) NOT NULL,
            position   BIGINT NOT NULL,
            UNIQUE KEY (project_id, month, `key`),
            FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
        )",
        "CREATE TABLE IF NOT EXISTS timesheet_commits (
            row_id  BIGINT NOT NULL,
            repo    VARCHAR(255) NOT NULL,
            hash    VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
            subject TEXT NOT NULL,
            date    VARCHAR(32) NOT NULL,
            `lines` BIGINT NOT NULL,
            PRIMARY KEY (row_id, repo, hash),
            FOREIGN KEY (row_id) REFERENCES timesheet_rows(id) ON DELETE CASCADE
        )",
    ],
)];

/// How long to wait for another machine that is migrating.
const MIGRATION_LOCK_SECONDS: u32 = 60;

/// Applies every migration not yet recorded. Holds a server-side lock so two
/// machines starting together do not migrate at once.
pub fn run_mysql_migrations(conn: &mut Conn) -> Result<(), StorageError> {
    let locked: Option<Option<i64>> = conn.exec_first(
        "SELECT GET_LOCK(CONCAT('devspace_migrate_', MD5(DATABASE())), ?)",
        (MIGRATION_LOCK_SECONDS,),
    )?;
    if locked.flatten() != Some(1) {
        return Err(StorageError::Domain(anyhow::anyhow!(
            "another machine is still upgrading the database"
        )));
    }
    let result = apply_pending(conn);
    let released =
        conn.query_drop("SELECT RELEASE_LOCK(CONCAT('devspace_migrate_', MD5(DATABASE())))");
    result?;
    Ok(released?)
}

fn apply_pending(conn: &mut Conn) -> Result<(), StorageError> {
    conn.query_drop(
        "CREATE TABLE IF NOT EXISTS schema_migrations (version BIGINT NOT NULL PRIMARY KEY)",
    )?;
    for (version, statements) in MIGRATIONS {
        let applied: Option<i64> = conn.exec_first(
            "SELECT version FROM schema_migrations WHERE version = ?",
            (version,),
        )?;
        if applied.is_some() {
            continue;
        }
        for statement in *statements {
            conn.query_drop(statement)?;
        }
        conn.exec_drop(
            "INSERT INTO schema_migrations (version) VALUES (?)",
            (version,),
        )?;
    }
    Ok(())
}

/// Every task in the trees under the roots matched by `filter`, deepest first.
fn tasks_deepest_first<Q: Queryable>(
    conn: &mut Q,
    filter: &str,
    id: i64,
) -> Result<Vec<i64>, StorageError> {
    // `filter` is only ever one of the two literals below.
    Ok(conn.exec(
        format!(
            "WITH RECURSIVE tree (id, depth) AS (
                 SELECT id, 0 FROM tasks WHERE {filter}
                 UNION ALL
                 SELECT t.id, tree.depth + 1 FROM tasks t JOIN tree ON t.parent_id = tree.id
             )
             SELECT id FROM tree ORDER BY depth DESC"
        ),
        (id,),
    )?)
}

/// Deletes a task and its subtasks, leaves first. MySQL refuses cascades more
/// than 15 levels deep, so a single `DELETE` of the root is not enough.
pub fn delete_task_tree(conn: &mut Conn, task: i64) -> Result<(), StorageError> {
    let mut tx = conn.start_transaction(TxOpts::default())?;
    for id in tasks_deepest_first(&mut tx, "id = ?", task)? {
        tx.exec_drop("DELETE FROM tasks WHERE id = ?", (id,))?;
    }
    tx.commit()?;
    Ok(())
}

/// Deletes a project and everything in it, for the same reason tasks first.
pub fn delete_project_tree(conn: &mut Conn, project: i64) -> Result<(), StorageError> {
    let mut tx = conn.start_transaction(TxOpts::default())?;
    for id in tasks_deepest_first(&mut tx, "project_id = ? AND parent_id IS NULL", project)? {
        tx.exec_drop("DELETE FROM tasks WHERE id = ?", (id,))?;
    }
    tx.exec_drop("DELETE FROM projects WHERE id = ?", (project,))?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A migrated, empty database of its own, or `None` when no test server is
    /// configured. `DEVSPACE_TEST_MYSQL` is `host:port:user:password`.
    fn test_db(name: &str) -> Option<Conn> {
        let spec = std::env::var("DEVSPACE_TEST_MYSQL").ok()?;
        let mut parts = spec.splitn(4, ':');
        let mut config = MysqlConfig {
            host: parts.next()?.into(),
            port: parts.next()?.parse().ok()?,
            user: parts.next()?.into(),
            password: Zeroizing::new(parts.next()?.into()),
            database: "information_schema".into(),
            require_tls: false,
        };
        let database = format!("devspace_test_{name}");
        let mut admin = connect_mysql(&config).unwrap();
        admin
            .query_drop(format!("DROP DATABASE IF EXISTS {database}"))
            .unwrap();
        admin
            .query_drop(format!("CREATE DATABASE {database}"))
            .unwrap();
        config.database = database;
        let mut conn = connect_mysql(&config).unwrap();
        run_mysql_migrations(&mut conn).unwrap();
        Some(conn)
    }

    fn count(conn: &mut Conn, table: &str) -> i64 {
        conn.query_first(format!("SELECT COUNT(*) FROM {table}"))
            .unwrap()
            .unwrap()
    }

    fn task(conn: &mut Conn, id: i64, project: i64, parent: Option<i64>) -> mysql::Result<()> {
        conn.exec_drop(
            "INSERT INTO tasks (id, project_id, parent_id, title, status, priority, created_at, updated_at)
             VALUES (?, ?, ?, 't', 'todo', 'medium', 0, 0)",
            (id, project, parent),
        )
    }

    fn two_projects(conn: &mut Conn) {
        conn.query_drop(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES (1, 'a', 0, 0), (2, 'b', 0, 0)",
        )
        .unwrap();
        conn.query_drop("INSERT INTO repos (id, project_id, name) VALUES (1, 1, 'r'), (2, 2, 's')")
            .unwrap();
    }

    #[test]
    fn migrations_are_recorded_and_safe_to_rerun() {
        let Some(mut conn) = test_db("rerun") else {
            return;
        };
        run_mysql_migrations(&mut conn).unwrap();
        assert_eq!(
            count(&mut conn, "schema_migrations"),
            MIGRATIONS.len() as i64
        );

        // A failure after the DDL but before the version row is recoverable.
        conn.query_drop("DELETE FROM schema_migrations").unwrap();
        run_mysql_migrations(&mut conn).unwrap();
    }

    #[test]
    fn the_database_refuses_cross_project_rows() {
        let Some(mut conn) = test_db("scope") else {
            return;
        };
        two_projects(&mut conn);
        task(&mut conn, 1, 1, None).unwrap();
        assert!(task(&mut conn, 2, 2, Some(1)).is_err(), "parent");
        for (sql, what) in [
            (
                "INSERT INTO commit_links (project_id, task_id, repo_id, hash, status, created_at)
                 VALUES (1, 1, 2, 'abc', 'linked', 0)",
                "commit link",
            ),
            (
                "INSERT INTO task_issue_links (task_id, project_id, repo_id, number, issue_id)
                 VALUES (1, 1, 2, 1, 1)",
                "issue link",
            ),
            (
                "INSERT INTO attachments (project_id, task_id, name, object_key, size_bytes, created_at)
                 VALUES (2, 1, 'a', 'k', 1, 0)",
                "attachment",
            ),
        ] {
            assert!(conn.query_drop(sql).is_err(), "{what}");
        }
    }

    #[test]
    fn tags_are_unique_ignoring_case() {
        let Some(mut conn) = test_db("tags") else {
            return;
        };
        two_projects(&mut conn);
        task(&mut conn, 1, 1, None).unwrap();
        conn.query_drop("INSERT INTO task_tags VALUES (1, 'Bug')")
            .unwrap();
        assert!(conn
            .query_drop("INSERT INTO task_tags VALUES (1, 'BUG')")
            .is_err());
        conn.query_drop("INSERT INTO task_tags VALUES (1, 'Büg')")
            .unwrap();
    }

    #[test]
    fn deep_task_trees_delete_completely() {
        let Some(mut conn) = test_db("deep") else {
            return;
        };
        two_projects(&mut conn);
        for root in [0, 100] {
            for depth in 1..=40 {
                let parent = (depth > 1).then(|| root + depth - 1);
                task(&mut conn, root + depth, 1, parent).unwrap();
                conn.exec_drop("INSERT INTO task_tags VALUES (?, 'x')", (root + depth,))
                    .unwrap();
            }
        }
        delete_task_tree(&mut conn, 2).unwrap();
        assert_eq!(count(&mut conn, "tasks"), 41);
        assert_eq!(count(&mut conn, "task_tags"), 41);

        delete_project_tree(&mut conn, 1).unwrap();
        assert_eq!(count(&mut conn, "tasks"), 0);
        assert_eq!(count(&mut conn, "projects"), 1);
    }
}
