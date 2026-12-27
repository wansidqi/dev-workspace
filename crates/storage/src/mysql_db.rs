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
        // The salt and check value of the PIN-derived credentials key.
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
    (
        // Accounts: every user-owned row gets a `user_id`, added by
        // `migrate_users` because adding a column is not idempotent in SQL.
        3,
        &[],
    ),
    (
        // Per-device sign-in sessions (Google sign-in). Only the SHA-256 hash
        // of each bearer token is stored, never the token itself.
        4,
        &["CREATE TABLE IF NOT EXISTS sessions (
        id           BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
        user_id      BIGINT NOT NULL,
        token_hash   CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        label        VARCHAR(100) NOT NULL DEFAULT '',
        created_at   BIGINT NOT NULL,
        last_used_at BIGINT NOT NULL,
        revoked_at   BIGINT NULL,
        UNIQUE KEY uq_sessions_token (token_hash),
        KEY idx_sessions_user (user_id),
        FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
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
        if *version == 3 {
            migrate_users(conn)?;
        } else {
            for statement in *statements {
                conn.raw().query_drop(statement)?;
            }
        }
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            params![*version],
        )?;
    }
    Ok(())
}

/// True when the current database has `column` in `table`.
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool, StorageError> {
    let found: Option<i64> = conn.query_opt(
        "SELECT 1 FROM information_schema.COLUMNS
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?1 AND COLUMN_NAME = ?2",
        params![table, column],
        |r| r.get(0),
    )?;
    Ok(found.is_some())
}

/// True when `table.id` already auto-increments.
fn has_auto_increment(conn: &Connection, table: &str) -> Result<bool, StorageError> {
    let extra: Option<String> = conn.query_opt(
        "SELECT EXTRA FROM information_schema.COLUMNS
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?1 AND COLUMN_NAME = 'id'",
        params![table],
        |r| r.get(0),
    )?;
    Ok(extra.is_some_and(|e| e.to_ascii_lowercase().contains("auto_increment")))
}

/// Makes `table.id` a big auto-increment key so several users can each have
/// a row in a table that used to hold a single row.
fn ensure_auto_increment(conn: &Connection, table: &str) -> Result<(), StorageError> {
    if !has_auto_increment(conn, table)? {
        conn.raw().query_drop(format!(
            "ALTER TABLE `{table}` MODIFY COLUMN id BIGINT NOT NULL AUTO_INCREMENT"
        ))?;
    }
    Ok(())
}

fn has_index(conn: &Connection, table: &str, index: &str) -> Result<bool, StorageError> {
    let found: Option<i64> = conn.query_opt(
        "SELECT 1 FROM information_schema.STATISTICS
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?1 AND INDEX_NAME = ?2",
        params![table, index],
        |r| r.get(0),
    )?;
    Ok(found.is_some())
}

fn has_constraint(conn: &Connection, table: &str, name: &str) -> Result<bool, StorageError> {
    let found: Option<i64> = conn.query_opt(
        "SELECT 1 FROM information_schema.TABLE_CONSTRAINTS
         WHERE CONSTRAINT_SCHEMA = DATABASE() AND TABLE_NAME = ?1 AND CONSTRAINT_NAME = ?2",
        params![table, name],
        |r| r.get(0),
    )?;
    Ok(found.is_some())
}

fn add_user_column(conn: &Connection, table: &str) -> Result<(), StorageError> {
    if !has_column(conn, table, "user_id")? {
        conn.raw().query_drop(format!(
            "ALTER TABLE `{table}` ADD COLUMN user_id BIGINT NULL"
        ))?;
    }
    Ok(())
}

/// Adds a named index or unique key when it is missing.
fn ensure_index(
    conn: &Connection,
    table: &str,
    name: &str,
    columns: &str,
) -> Result<(), StorageError> {
    if !has_index(conn, table, name)? {
        conn.raw().query_drop(format!(
            "ALTER TABLE `{table}` ADD UNIQUE KEY `{name}` ({columns})"
        ))?;
    }
    Ok(())
}

fn ensure_key(
    conn: &Connection,
    table: &str,
    name: &str,
    columns: &str,
) -> Result<(), StorageError> {
    if !has_index(conn, table, name)? {
        conn.raw().query_drop(format!(
            "ALTER TABLE `{table}` ADD KEY `{name}` ({columns})"
        ))?;
    }
    Ok(())
}

/// Adds a named foreign key when it is missing.
fn ensure_fk(
    conn: &Connection,
    table: &str,
    name: &str,
    columns: &str,
    target: &str,
) -> Result<(), StorageError> {
    if !has_constraint(conn, table, name)? {
        conn.raw().query_drop(format!(
            "ALTER TABLE `{table}` ADD CONSTRAINT `{name}` FOREIGN KEY ({columns}) \
             REFERENCES {target} ON DELETE CASCADE"
        ))?;
    }
    Ok(())
}

/// Drops the single-row CHECK constraints so the table can hold one row per
/// user instead of one row overall.
fn drop_checks(conn: &Connection, table: &str) -> Result<(), StorageError> {
    let names: Vec<String> = conn.query(
        "SELECT CONSTRAINT_NAME FROM information_schema.TABLE_CONSTRAINTS
         WHERE CONSTRAINT_SCHEMA = DATABASE() AND TABLE_NAME = ?1 AND CONSTRAINT_TYPE = 'CHECK'",
        params![table],
        |r| r.get(0),
    )?;
    for name in names {
        conn.raw()
            .query_drop(format!("ALTER TABLE `{table}` DROP CHECK `{name}`"))?;
    }
    Ok(())
}

/// Migration 3: accounts and per-user ownership. Every owned row can be NULL
/// for data created before accounts existed; the first sign-in claims those
/// rows (see `users::claim_unowned`). Each statement checks the catalog first
/// so a run interrupted part way can be repeated safely.
fn migrate_users(conn: &Connection) -> Result<(), StorageError> {
    conn.raw().query_drop(
        "CREATE TABLE IF NOT EXISTS users (
            id              BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            google_sub      VARCHAR(255) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
            email           VARCHAR(320) NOT NULL,
            name            TEXT NOT NULL,
            created_at      BIGINT NOT NULL,
            last_sign_in_at BIGINT NOT NULL,
            UNIQUE KEY uq_users_google_sub (google_sub)
        )",
    )?;

    add_user_column(conn, "projects")?;
    ensure_key(conn, "projects", "idx_projects_user", "user_id")?;
    ensure_index(conn, "projects", "uq_projects_id_user", "id, user_id")?;
    ensure_fk(conn, "projects", "fk_projects_user", "user_id", "users(id)")?;

    const PROJECT_TABLES: &[&str] = &[
        "repos",
        "project_folders",
        "tasks",
        "notes",
        "attachments",
        "credentials",
        "commit_links",
        "task_issue_links",
        "run_commands",
        "timesheet_rows",
    ];
    for table in PROJECT_TABLES {
        add_user_column(conn, table)?;
        ensure_key(conn, table, &format!("idx_{table}_user"), "user_id")?;
        ensure_fk(
            conn,
            table,
            &format!("fk_{table}_user"),
            "user_id",
            "users(id)",
        )?;
        ensure_fk(
            conn,
            table,
            &format!("fk_{table}_project_user"),
            "project_id, user_id",
            "projects(id, user_id)",
        )?;
    }

    ensure_index(conn, "tasks", "uq_tasks_id_user", "id, user_id")?;
    add_user_column(conn, "task_tags")?;
    ensure_key(conn, "task_tags", "idx_task_tags_user", "user_id")?;
    ensure_fk(
        conn,
        "task_tags",
        "fk_task_tags_user",
        "user_id",
        "users(id)",
    )?;
    ensure_fk(
        conn,
        "task_tags",
        "fk_task_tags_task_user",
        "task_id, user_id",
        "tasks(id, user_id)",
    )?;

    ensure_index(
        conn,
        "timesheet_rows",
        "uq_timesheet_rows_id_user",
        "id, user_id",
    )?;
    add_user_column(conn, "timesheet_commits")?;
    ensure_key(
        conn,
        "timesheet_commits",
        "idx_timesheet_commits_user",
        "user_id",
    )?;
    ensure_fk(
        conn,
        "timesheet_commits",
        "fk_timesheet_commits_user",
        "user_id",
        "users(id)",
    )?;
    ensure_fk(
        conn,
        "timesheet_commits",
        "fk_timesheet_commits_row_user",
        "row_id, user_id",
        "timesheet_rows(id, user_id)",
    )?;

    add_user_column(conn, "timesheet_settings")?;
    drop_checks(conn, "timesheet_settings")?;
    ensure_auto_increment(conn, "timesheet_settings")?;
    ensure_index(
        conn,
        "timesheet_settings",
        "uq_timesheet_settings_user",
        "user_id",
    )?;
    ensure_fk(
        conn,
        "timesheet_settings",
        "fk_timesheet_settings_user",
        "user_id",
        "users(id)",
    )?;

    add_user_column(conn, "timesheet_reports")?;
    if !has_column(conn, "timesheet_reports", "id")? {
        // The month alone was the key; now each user has their own months.
        conn.raw().query_drop(
            "ALTER TABLE timesheet_reports DROP PRIMARY KEY,
             ADD COLUMN id BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY,
             ADD UNIQUE KEY uq_timesheet_reports_user_month (user_id, month)",
        )?;
    }
    ensure_auto_increment(conn, "timesheet_reports")?;
    ensure_key(
        conn,
        "timesheet_reports",
        "idx_timesheet_reports_user",
        "user_id",
    )?;
    ensure_fk(
        conn,
        "timesheet_reports",
        "fk_timesheet_reports_user",
        "user_id",
        "users(id)",
    )?;

    add_user_column(conn, "vault")?;
    drop_checks(conn, "vault")?;
    ensure_auto_increment(conn, "vault")?;
    ensure_index(conn, "vault", "uq_vault_user", "user_id")?;
    ensure_fk(conn, "vault", "fk_vault_user", "user_id", "users(id)")?;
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

/// Deletes a task and its subtasks, if this connection's user owns it.
pub(crate) fn delete_task_tree(
    conn: &Connection,
    task: i64,
    user: i64,
) -> Result<(), StorageError> {
    conn.transaction(|| {
        let owned: Option<i64> = conn.query_opt(
            "SELECT id FROM tasks WHERE id = ?1 AND user_id = ?2",
            params![task, user],
            |r| r.get(0),
        )?;
        if owned.is_some() {
            delete_tasks(conn, "id = ?1", task)?;
        }
        Ok(())
    })
}

/// Deletes a project and everything in it, tasks first, if owned by the user.
pub(crate) fn delete_project_tree(
    conn: &Connection,
    project: i64,
    user: i64,
) -> Result<(), StorageError> {
    conn.transaction(|| {
        let owned: Option<i64> = conn.query_opt(
            "SELECT id FROM projects WHERE id = ?1 AND user_id = ?2",
            params![project, user],
            |r| r.get(0),
        )?;
        if owned.is_some() {
            delete_tasks(conn, "project_id = ?1 AND parent_id IS NULL", project)?;
            conn.execute(
                "DELETE FROM projects WHERE id = ?1 AND user_id = ?2",
                params![project, user],
            )?;
        }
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
        let user = conn.user_id()?;
        conn.execute(
            "INSERT INTO tasks (id, project_id, parent_id, title, status, priority, created_at, updated_at, user_id)
             VALUES (?1, ?2, ?3, 't', 'todo', 'medium', 0, 0, ?4)",
            params![id, project, parent, user],
        )
    }

    fn two_projects(conn: &Connection) {
        let u = conn.user_id().unwrap();
        run(conn, &format!("INSERT INTO projects (id, user_id, name, created_at, updated_at) VALUES (1, {u}, 'a', 0, 0), (2, {u}, 'b', 0, 0)")).unwrap();
        run(
            conn,
            &format!("INSERT INTO repos (id, user_id, project_id, name) VALUES (1, {u}, 1, 'r'), (2, {u}, 2, 's')"),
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
        let u = conn.user_id().unwrap();
        two_projects(&conn);
        task(&conn, 1, 1, None).unwrap();
        assert!(task(&conn, 2, 2, Some(1)).is_err(), "parent");
        for (sql, what) in [
            (
                format!("INSERT INTO commit_links (project_id, task_id, repo_id, hash, status, created_at, user_id)
                 VALUES (1, 1, 2, 'abc', 'linked', 0, {u})"),
                "commit link",
            ),
            (
                format!("INSERT INTO task_issue_links (task_id, project_id, repo_id, number, issue_id, user_id)
                 VALUES (1, 1, 2, 1, 1, {u})"),
                "issue link",
            ),
            (
                format!("INSERT INTO attachments (project_id, task_id, name, object_key, size_bytes, created_at, user_id)
                 VALUES (2, 1, 'a', 'k', 1, 0, {u})"),
                "attachment",
            ),
        ] {
            assert!(run(&conn, &sql).is_err(), "{what}");
        }
    }

    #[test]
    fn deep_task_trees_delete_completely() {
        let conn = scratch_connection();
        let u = conn.user_id().unwrap();
        two_projects(&conn);
        for root in [0, 100] {
            for depth in 1..=40 {
                let parent = (depth > 1).then(|| root + depth - 1);
                task(&conn, root + depth, 1, parent).unwrap();
                conn.execute(
                    "INSERT INTO task_tags (task_id, tag, user_id) VALUES (?1, 'x', ?2)",
                    params![root + depth, u],
                )
                .unwrap();
            }
        }
        delete_task_tree(&conn, 2, u).unwrap();
        assert_eq!(count(&conn, "tasks"), 41);
        assert_eq!(count(&conn, "task_tags"), 41);

        delete_project_tree(&conn, 1, u).unwrap();
        assert_eq!(count(&conn, "tasks"), 0);
        assert_eq!(count(&conn, "projects"), 1);
    }
}
