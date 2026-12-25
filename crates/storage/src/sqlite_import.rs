//! One-time copy of a SQLite workspace (`app.db` plus files) into MySQL and
//! object storage. The SQLite database and files are only read.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use devspace_core::{is_safe_relative_path, ProjectId};
use rusqlite::types::Value as Sqlite;
use rusqlite::OpenFlags;

use crate::db::{params, Connection};
use crate::{migrations, object_key, ObjectStore, StorageError, WorkspacePaths};

/// What was copied and what could not be.
#[derive(Debug, Default)]
pub struct SqliteImportReport {
    pub rows: usize,
    pub files: usize,
    pub skipped: Vec<String>,
}

fn failure(message: impl Into<String>) -> StorageError {
    StorageError::Domain(anyhow::anyhow!(message.into()))
}

fn legacy(e: rusqlite::Error) -> StorageError {
    failure(format!("cannot read the SQLite database: {e}"))
}

fn value(v: Sqlite) -> mysql::Value {
    match v {
        Sqlite::Null => mysql::Value::NULL,
        Sqlite::Integer(i) => mysql::Value::Int(i),
        Sqlite::Real(f) => mysql::Value::Double(f),
        Sqlite::Text(t) => mysql::Value::Bytes(t.into_bytes()),
        Sqlite::Blob(b) => mysql::Value::Bytes(b),
    }
}

fn rows(old: &rusqlite::Connection, sql: &str) -> Result<Vec<Vec<Sqlite>>, StorageError> {
    let mut stmt = old.prepare(sql).map_err(legacy)?;
    let columns = stmt.column_count();
    let mut found = stmt.query([]).map_err(legacy)?;
    let mut out = Vec::new();
    while let Some(row) = found.next().map_err(legacy)? {
        out.push(
            (0..columns)
                .map(|i| row.get::<_, Sqlite>(i))
                .collect::<Result<_, _>>()
                .map_err(legacy)?,
        );
    }
    Ok(out)
}

/// Copies the rows of `select` into `target(columns)`.
fn copy(
    old: &rusqlite::Connection,
    new: &Connection,
    target: &str,
    columns: &str,
    select: &str,
    report: &mut SqliteImportReport,
) -> Result<(), StorageError> {
    let marks = columns
        .split(',')
        .enumerate()
        .map(|(i, _)| format!("?{}", i + 1))
        .collect::<Vec<_>>()
        .join(", ");
    let user = new.user_id()?;
    let marks = format!("{marks}, ?{}", columns.split(',').count() + 1);
    let insert = format!("INSERT INTO {target} ({columns}, user_id) VALUES ({marks})");
    for row in rows(old, select)? {
        let mut values: Vec<mysql::Value> = row.into_iter().map(value).collect();
        values.push(user.into());
        new.execute(&insert, values)?;
        report.rows += 1;
    }
    Ok(())
}

fn text(v: &Sqlite) -> String {
    match v {
        Sqlite::Text(t) => t.clone(),
        _ => String::new(),
    }
}

fn integer(v: &Sqlite) -> i64 {
    match v {
        Sqlite::Integer(i) => *i,
        _ => 0,
    }
}

/// A file the old workspace refers to: inside `base` when stored there
/// (symlinks resolved), anywhere when the user linked it.
fn source(base: &Path, stored: &str, linked: bool) -> Option<PathBuf> {
    let path = if linked {
        PathBuf::from(stored)
    } else {
        if !is_safe_relative_path(stored) {
            return None;
        }
        let base = base.canonicalize().ok()?;
        let path = base.join(stored).canonicalize().ok()?;
        path.starts_with(&base).then_some(path)?
    };
    path.is_file().then_some(path)
}

fn upload(objects: &dyn ObjectStore, key: &str, path: &Path) -> Result<u64, StorageError> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    objects.put(key, &mut file, size)?;
    Ok(size)
}

/// Copies everything in `paths` into an empty database. All rows are written
/// in one transaction, so a failure leaves the database empty.
pub fn import_sqlite(
    conn: &Connection,
    objects: &dyn ObjectStore,
    paths: &WorkspacePaths,
) -> Result<SqliteImportReport, StorageError> {
    let user = conn.user_id()?;
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM projects WHERE user_id = ?1",
        params![user],
        |r| r.get(0),
    )?;
    if existing != 0 {
        return Err(failure(
            "the MySQL database already has projects; import only into an empty one",
        ));
    }
    let old = rusqlite::Connection::open_with_flags(
        paths.database_file(),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(legacy)?;
    let version: i64 = old
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .map_err(legacy)?;
    if version != migrations::latest_migration_version() {
        return Err(failure(format!(
            "app.db is at version {version}; open it once with the released app first"
        )));
    }
    conn.transaction(|| copy_all(&old, conn, objects, paths))
}

fn copy_all(
    old: &rusqlite::Connection,
    new: &Connection,
    objects: &dyn ObjectStore,
    paths: &WorkspacePaths,
) -> Result<SqliteImportReport, StorageError> {
    let user = new.user_id()?;
    let mut report = SqliteImportReport::default();
    let r = &mut report;

    copy(
        old,
        new,
        "projects",
        "id, name, description, archived, created_at, updated_at",
        "SELECT id, name, description, archived, created_at, updated_at FROM projects",
        r,
    )?;
    let project_names: HashMap<i64, String> = rows(old, "SELECT id, name FROM projects")?
        .into_iter()
        .map(|row| (integer(&row[0]), text(&row[1])))
        .collect();
    copy(
        old,
        new,
        "repos",
        "id, project_id, name",
        "SELECT id, project_id, name FROM repos",
        r,
    )?;
    for row in rows(old, "SELECT id, path FROM repos")? {
        new.execute(
            "INSERT INTO repo_paths (repo_id, machine_id, path) VALUES (?1, ?2, ?3)",
            params![integer(&row[0]), new.machine_id(), text(&row[1])],
        )?;
    }
    for row in rows(old, "SELECT project_id, path FROM project_folders")? {
        new.execute(
            "INSERT INTO project_folders (project_id, machine_id, path, user_id) VALUES (?1, ?2, ?3, ?4)",
            params![integer(&row[0]), new.machine_id(), text(&row[1]), user],
        )?;
    }
    // Parents before children.
    copy(old, new, "tasks",
        "id, project_id, parent_id, title, status, priority, due_at, branch, created_at, updated_at",
        "WITH RECURSIVE tree (id, depth) AS (
             SELECT id, 0 FROM tasks WHERE parent_id IS NULL
             UNION ALL
             SELECT t.id, tree.depth + 1 FROM tasks t JOIN tree ON t.parent_id = tree.id
         )
         SELECT t.id, t.project_id, t.parent_id, t.title, t.status, t.priority, t.due_at,
                t.branch, t.created_at, t.updated_at
         FROM tasks t JOIN tree ON tree.id = t.id ORDER BY tree.depth", r)?;
    copy(
        old,
        new,
        "task_tags",
        "task_id, tag",
        "SELECT task_id, tag FROM task_tags",
        r,
    )?;

    for row in rows(
        old,
        "SELECT id, project_id, task_id, kind, title, file_path, updated_at FROM notes",
    )? {
        let project = ProjectId(integer(&row[1]));
        let title = text(&row[4]);
        let Some(path) = source(&paths.notes_dir(project), &text(&row[5]), false) else {
            r.skipped.push(format!("note \"{title}\": file missing"));
            continue;
        };
        let project_name = project_names
            .get(&project.0)
            .map(String::as_str)
            .unwrap_or("project");
        let key = object_key(project_name, "notes", &text(&row[5]));
        let size = upload(objects, &key, &path)?;
        let mut values: Vec<mysql::Value> = row.into_iter().map(value).collect();
        values[5] = key.into();
        values.push(size.into());
        values.push(user.into());
        new.execute(
            "INSERT INTO notes (id, project_id, task_id, kind, title, object_key, updated_at, size_bytes, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            values,
        )?;
        r.rows += 1;
        r.files += 1;
    }

    for row in rows(
        old,
        "SELECT id, project_id, task_id, name, file_path, is_linked, created_at FROM attachments",
    )? {
        let project = ProjectId(integer(&row[1]));
        let name = text(&row[3]);
        let Some(path) = source(
            &paths.attachments_dir(project),
            &text(&row[4]),
            integer(&row[5]) != 0,
        ) else {
            r.skipped
                .push(format!("attachment \"{name}\": file missing"));
            continue;
        };
        let project_name = project_names
            .get(&project.0)
            .map(String::as_str)
            .unwrap_or("project");
        let key = object_key(project_name, "attachments", &name);
        let size = upload(objects, &key, &path)?;
        new.execute(
            "INSERT INTO attachments (id, project_id, task_id, name, object_key, size_bytes, created_at, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                integer(&row[0]),
                project.0,
                match row[2] {
                    Sqlite::Integer(task) => Some(task),
                    _ => None,
                },
                name,
                key,
                size,
                integer(&row[6]),
                user,
            ],
        )?;
        r.rows += 1;
        r.files += 1;
    }

    copy(old, new, "credentials",
        "id, project_id, label, kind, username, host, nonce, ciphertext, created_at",
        "SELECT id, project_id, label, kind, username, host, nonce, ciphertext, created_at FROM credentials", r)?;
    copy(old, new, "commit_links",
        "id, project_id, task_id, repo_id, hash, patch_id, status, note, created_at",
        "SELECT l.id, t.project_id, l.task_id, l.repo_id, l.hash, l.patch_id, l.status, l.note, l.created_at
         FROM commit_links l JOIN tasks t ON t.id = l.task_id", r)?;
    copy(
        old,
        new,
        "task_issue_links",
        "task_id, project_id, repo_id, number, issue_id, remote_updated",
        "SELECT l.task_id, t.project_id, l.repo_id, l.number, l.issue_id, l.remote_updated
         FROM task_issue_links l JOIN tasks t ON t.id = l.task_id",
        r,
    )?;
    copy(
        old,
        new,
        "run_commands",
        "id, project_id, name, command, cwd",
        "SELECT id, project_id, name, command, cwd FROM run_commands",
        r,
    )?;
    // The target row's id is generated: each account has its own settings row.
    let settings = "name, role, title, authors, min_rows, est_base, est_line_factor, \
                    est_per_extra_commit, est_per_extra_day, est_max_per_day";
    copy(
        old,
        new,
        "timesheet_settings",
        settings,
        &format!("SELECT {settings} FROM timesheet_settings"),
        r,
    )?;
    copy(
        old,
        new,
        "timesheet_reports",
        "month, remarks",
        "SELECT month, remarks FROM timesheet_reports",
        r,
    )?;
    let row_columns =
        "id, project_id, month, `key`, title, date_from, date_to, hours, auto, source, position";
    copy(
        old,
        new,
        "timesheet_rows",
        row_columns,
        &format!("SELECT {row_columns} FROM timesheet_rows"),
        r,
    )?;
    let commit_columns = "row_id, repo, hash, subject, date, `lines`";
    copy(
        old,
        new,
        "timesheet_commits",
        commit_columns,
        &format!("SELECT {commit_columns} FROM timesheet_commits"),
        r,
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        scratch_connection, AttachmentRepo, MemoryObjectStore, NoteRepo, RepoRepo, TaskRepo,
    };
    use devspace_core::TaskId;
    use std::io::Read;

    #[test]
    fn copies_rows_and_files_and_refuses_a_second_run() {
        let dir =
            std::env::temp_dir().join(format!("devspace-sqlite-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = WorkspacePaths::new(dir.clone());
        paths.ensure_dirs(Some(ProjectId(1))).unwrap();
        std::fs::write(paths.notes_dir(ProjectId(1)).join("1.md"), "hello").unwrap();
        std::fs::write(dir.join("linked.txt"), "linked body").unwrap();

        let mut old = rusqlite::Connection::open(paths.database_file()).unwrap();
        migrations::run_migrations(&mut old).unwrap();
        old.execute_batch(&format!(
            "INSERT INTO projects VALUES (1, 'P', NULL, 0, 0, 0);
             INSERT INTO repos VALUES (1, 1, '/src/app', 'app');
             INSERT INTO tasks VALUES (2, 1, NULL, 'parent', 'todo', 'low', NULL, NULL, 0, 0);
             INSERT INTO tasks VALUES (1, 1, 2, 'child', 'done', 'high', 5, 'b', 0, 0);
             INSERT INTO task_tags VALUES (1, 'x');
             INSERT INTO notes VALUES (1, 1, 1, 'note', 'n', '1.md', 0);
             INSERT INTO notes VALUES (2, 1, NULL, 'note', 'gone', '2.md', 0);
             INSERT INTO attachments VALUES (1, 1, 2, 'linked.txt', '{}', 1, 0);
             INSERT INTO commit_links VALUES (1, 1, 1, 'abc', NULL, 'linked', NULL, 0);",
            dir.join("linked.txt").display()
        ))
        .unwrap();
        drop(old);

        let conn = scratch_connection();
        let store = MemoryObjectStore::default();
        let report = import_sqlite(&conn, &store, &paths).unwrap();
        assert_eq!(report.files, 2);
        assert_eq!(report.skipped, ["note \"gone\": file missing"]);

        let body = |key: &str| {
            let mut s = String::new();
            store.get(key).unwrap().read_to_string(&mut s).unwrap();
            s
        };
        let notes = NoteRepo::list_for_project(&conn, ProjectId(1)).unwrap();
        assert_eq!(body(&notes[0].file_path), "hello");
        let files = AttachmentRepo::list_for_project(&conn, ProjectId(1)).unwrap();
        assert_eq!(body(&files[0].file_path), "linked body");
        let child = TaskRepo::get(&conn, TaskId(1)).unwrap().unwrap();
        assert_eq!((child.parent_id, child.due_at), (Some(TaskId(2)), Some(5)));
        let repos = RepoRepo::list_for_project(&conn, ProjectId(1)).unwrap();
        assert_eq!(repos[0].path, "/src/app");

        assert!(import_sqlite(&conn, &store, &paths).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
