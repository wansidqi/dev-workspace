//! MySQL 8 schema.
//!
//! Differences from the SQLite schema, all because several machines now share
//! one database:
//! - ids are assigned by the database;
//! - repo paths and project folders are per machine;
//! - notes and attachments hold an object storage key, not a file path, and
//!   there are no linked attachments;
//! - project scoping is enforced by composite foreign keys instead of
//!   triggers (creating triggers often needs elevated privileges).

use crate::db::{params, Connection};
use crate::StorageError;
use mysql::prelude::Queryable;

/// Numbered, immutable schema steps. MySQL commits each DDL statement on its
/// own, so every statement must be safe to run again after a failure part way.
const MIGRATIONS: &[(i64, &[&str])] = &[
    (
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
    ),
    (
        // The salt and check value of the passphrase-derived credentials key.
        2,
        &["CREATE TABLE IF NOT EXISTS vault (
        id          TINYINT NOT NULL PRIMARY KEY CHECK (id = 1),
        salt        VARBINARY(64) NOT NULL,
        memory_kib  INT UNSIGNED NOT NULL,
        passes      INT UNSIGNED NOT NULL,
        nonce       VARBINARY(64) NOT NULL,
        check_value VARBINARY(128) NOT NULL
    )"],
    ),
];

/// How long to wait for another machine that is migrating.
const MIGRATION_LOCK_SECONDS: u32 = 60;

/// Applies every migration not yet recorded. Holds a server-side lock so two
/// machines starting together do not migrate at once.
pub fn run_migrations(conn: &Connection) -> Result<(), StorageError> {
    const LOCK: &str = "CONCAT('devspace_migrate_', MD5(DATABASE()))";
    let locked: Option<i64> = conn.query_row(
        &format!("SELECT GET_LOCK({LOCK}, ?1)"),
        params![MIGRATION_LOCK_SECONDS],
        |r| r.get(0),
    )?;
    if locked != Some(1) {
        return Err(StorageError::Domain(anyhow::anyhow!(
            "another machine is still upgrading the database"
        )));
    }
    let result = apply_pending(conn);
    let released = conn
        .raw()
        .query_drop(format!("SELECT RELEASE_LOCK({LOCK})"));
    result?;
    Ok(released?)
}

fn apply_pending(conn: &Connection) -> Result<(), StorageError> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_migrations (version BIGINT NOT NULL PRIMARY KEY)",
        params![],
    )?;
    for (version, statements) in MIGRATIONS {
        let applied = conn.query_opt(
            "SELECT version FROM schema_migrations WHERE version = ?1",
            params![*version],
            |r| r.get::<i64>(0),
        )?;
        if applied.is_some() {
            continue;
        }
        for statement in *statements {
            conn.raw().query_drop(statement)?;
        }
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            params![*version],
        )?;
    }
    Ok(())
}

/// Records this computer, which repo paths and project folders belong to.
pub fn register_machine(conn: &Connection, name: &str) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO machines (id, name) VALUES (?1, ?2) ON DUPLICATE KEY UPDATE name = ?2",
        params![conn.machine_id(), name],
    )?;
    Ok(())
}

/// Deletes the tasks under the roots matched by `filter`, deepest first.
/// MySQL refuses cascades more than 15 levels deep, so a single `DELETE` of a
/// root is not enough.
fn delete_tasks(conn: &Connection, filter: &str, id: i64) -> Result<(), StorageError> {
    // `filter` is only ever one of the two literals below.
    let ids = conn.query(
        &format!(
            "WITH RECURSIVE tree (id, depth) AS (
                 SELECT id, 0 FROM tasks WHERE {filter}
                 UNION ALL
                 SELECT t.id, tree.depth + 1 FROM tasks t JOIN tree ON t.parent_id = tree.id
             )
             SELECT id FROM tree ORDER BY depth DESC"
        ),
        params![id],
        |r| r.get::<i64>(0),
    )?;
    for id in ids {
        conn.execute("DELETE FROM tasks WHERE id = ?1", params![id])?;
    }
    Ok(())
}

/// Deletes a task and its subtasks.
pub(crate) fn delete_task_tree(conn: &Connection, task: i64) -> Result<(), StorageError> {
    conn.transaction(|| delete_tasks(conn, "id = ?1", task))
}

/// Deletes a project and everything in it, tasks first.
pub(crate) fn delete_project_tree(conn: &Connection, project: i64) -> Result<(), StorageError> {
    conn.transaction(|| {
        delete_tasks(conn, "project_id = ?1 AND parent_id IS NULL", project)?;
        conn.execute("DELETE FROM projects WHERE id = ?1", params![project])?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch_connection;

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), params![], |r| {
            r.get(0)
        })
        .unwrap()
    }

    fn run(conn: &Connection, sql: &str) -> Result<usize, StorageError> {
        conn.execute(sql, params![])
    }

    fn task(
        conn: &Connection,
        id: i64,
        project: i64,
        parent: Option<i64>,
    ) -> Result<usize, StorageError> {
        conn.execute(
            "INSERT INTO tasks (id, project_id, parent_id, title, status, priority, created_at, updated_at)
             VALUES (?1, ?2, ?3, 't', 'todo', 'medium', 0, 0)",
            params![id, project, parent],
        )
    }

    fn two_projects(conn: &Connection) {
        run(conn, "INSERT INTO projects (id, name, created_at, updated_at) VALUES (1, 'a', 0, 0), (2, 'b', 0, 0)").unwrap();
        run(
            conn,
            "INSERT INTO repos (id, project_id, name) VALUES (1, 1, 'r'), (2, 2, 's')",
        )
        .unwrap();
    }

    #[test]
    fn migrations_are_recorded_and_safe_to_rerun() {
        let conn = scratch_connection();
        run_migrations(&conn).unwrap();
        assert_eq!(count(&conn, "schema_migrations"), MIGRATIONS.len() as i64);

        // A failure after the DDL but before the version row is recoverable.
        run(&conn, "DELETE FROM schema_migrations").unwrap();
        run_migrations(&conn).unwrap();
    }

    #[test]
    fn the_database_refuses_cross_project_rows() {
        let conn = scratch_connection();
        two_projects(&conn);
        task(&conn, 1, 1, None).unwrap();
        assert!(task(&conn, 2, 2, Some(1)).is_err(), "parent");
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
            assert!(run(&conn, sql).is_err(), "{what}");
        }
    }

    #[test]
    fn deep_task_trees_delete_completely() {
        let conn = scratch_connection();
        two_projects(&conn);
        for root in [0, 100] {
            for depth in 1..=40 {
                let parent = (depth > 1).then(|| root + depth - 1);
                task(&conn, root + depth, 1, parent).unwrap();
                conn.execute(
                    "INSERT INTO task_tags VALUES (?1, 'x')",
                    params![root + depth],
                )
                .unwrap();
            }
        }
        delete_task_tree(&conn, 2).unwrap();
        assert_eq!(count(&conn, "tasks"), 41);
        assert_eq!(count(&conn, "task_tags"), 41);

        delete_project_tree(&conn, 1).unwrap();
        assert_eq!(count(&conn, "tasks"), 0);
        assert_eq!(count(&conn, "projects"), 1);
    }
}
