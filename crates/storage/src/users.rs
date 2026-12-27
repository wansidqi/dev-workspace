//! Accounts: one row per Google account that has signed in.
//!
//! Every user-owned row carries `user_id`; the repositories filter by the
//! signed-in user on the connection. The first account to sign in takes over
//! any rows that were created before accounts existed (NULL owner).

use crate::db::{params, Connection};
use crate::StorageError;

/// A signed-in account. The id is the internal database key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: i64,
    pub google_sub: String,
    pub email: String,
    pub name: String,
}

/// Persistence for accounts and the one-time claim of pre-account data.
pub struct UserRepo;

impl UserRepo {
    /// Finds the account for a Google subject id or creates it. The first
    /// account ever created claims all rows that have no owner yet, so data
    /// from before sign-in existed belongs to the first person who signs in.
    pub fn find_or_create(
        conn: &Connection,
        google_sub: &str,
        email: &str,
        name: &str,
        now: i64,
    ) -> Result<User, StorageError> {
        conn.transaction(|| {
            let existing: Option<i64> = conn.query_opt(
                "SELECT id FROM users WHERE google_sub = ?1",
                params![google_sub],
                |r| r.get(0),
            )?;
            if let Some(id) = existing {
                conn.execute(
                    "UPDATE users SET email = ?2, name = ?3, last_sign_in_at = ?4 WHERE id = ?1",
                    params![id, email, name, now],
                )?;
                return Self::get(conn, id)?.ok_or_else(|| {
                    StorageError::Domain(anyhow::anyhow!("account vanished while signing in"))
                });
            }
            let others: i64 = conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
            conn.execute(
                "INSERT INTO users (google_sub, email, name, created_at, last_sign_in_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![google_sub, email, name, now],
            )?;
            let id = conn.last_insert_rowid();
            if others == 0 {
                claim_unowned(conn, id)?;
            }
            Self::get(conn, id)?.ok_or_else(|| {
                StorageError::Domain(anyhow::anyhow!("account vanished while signing in"))
            })
        })
    }

    /// Looks up the account remembered on this computer by its Google subject
    /// id. Does not create an account.
    pub fn find_by_google_sub(
        conn: &Connection,
        google_sub: &str,
    ) -> Result<Option<User>, StorageError> {
        conn.query_opt(
            "SELECT id, google_sub, email, name FROM users WHERE google_sub = ?1",
            params![google_sub],
            |r| {
                Ok(User {
                    id: r.get(0)?,
                    google_sub: r.get(1)?,
                    email: r.get(2)?,
                    name: r.get(3)?,
                })
            },
        )
    }

    /// Looks up an account by email. The column's collation ignores case.
    pub fn find_by_email(conn: &Connection, email: &str) -> Result<Option<User>, StorageError> {
        conn.query_opt(
            "SELECT id, google_sub, email, name FROM users WHERE email = ?1",
            params![email.trim()],
            |r| {
                Ok(User {
                    id: r.get(0)?,
                    google_sub: r.get(1)?,
                    email: r.get(2)?,
                    name: r.get(3)?,
                })
            },
        )
    }

    pub fn get(conn: &Connection, id: i64) -> Result<Option<User>, StorageError> {
        conn.query_opt(
            "SELECT id, google_sub, email, name FROM users WHERE id = ?1",
            params![id],
            |r| {
                Ok(User {
                    id: r.get(0)?,
                    google_sub: r.get(1)?,
                    email: r.get(2)?,
                    name: r.get(3)?,
                })
            },
        )
    }

    pub fn count(conn: &Connection) -> Result<i64, StorageError> {
        conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
    }
}

/// Gives every row without an owner to `user`. Parents go before children so
/// the composite foreign keys stay satisfied throughout the transaction.
fn claim_unowned(conn: &Connection, user: i64) -> Result<(), StorageError> {
    const TABLES: &[&str] = &[
        "projects",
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
        "task_tags",
        "timesheet_commits",
        "timesheet_settings",
        "timesheet_reports",
        "vault",
    ];
    for table in TABLES {
        conn.execute(
            &format!("UPDATE `{table}` SET user_id = ?1 WHERE user_id IS NULL"),
            params![user],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        scratch_connection, CredentialRepo, NoteRepo, ProjectRepo, TaskRepo, TimesheetRepo,
        VaultRepo,
    };
    use devspace_core::{
        CredentialKind, CredentialMeta, Note, NoteKind, Project, ProjectId, Task, TaskId,
        TimesheetSettings,
    };

    #[test]
    fn the_same_google_account_maps_to_one_user() {
        let conn = scratch_connection();
        let test_user = conn.user_id().unwrap();
        let a = UserRepo::find_or_create(&conn, "sub-1", "a@example.com", "Ann", 10).unwrap();
        assert_ne!(a.id, test_user);
        let again = UserRepo::find_or_create(&conn, "sub-1", "a@example.com", "Ann B", 20).unwrap();
        assert_eq!(again.id, a.id);
        assert_eq!(again.name, "Ann B");
        let b = UserRepo::find_or_create(&conn, "sub-2", "b@example.com", "Bob", 30).unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(
            UserRepo::get(&conn, a.id).unwrap().unwrap().email,
            "a@example.com"
        );
        assert_eq!(
            UserRepo::find_by_google_sub(&conn, "sub-2")
                .unwrap()
                .unwrap()
                .id,
            b.id
        );
        assert!(UserRepo::find_by_google_sub(&conn, "missing")
            .unwrap()
            .is_none());
    }

    #[test]
    fn find_by_email_matches_the_account() {
        let conn = scratch_connection();
        let a = UserRepo::find_or_create(&conn, "sub-e", "Ann@Example.com", "Ann", 10).unwrap();
        assert_eq!(
            UserRepo::find_by_email(&conn, " ann@example.com ")
                .unwrap()
                .unwrap()
                .id,
            a.id
        );
        assert!(UserRepo::find_by_email(&conn, "nobody@example.com")
            .unwrap()
            .is_none());
    }

    #[test]
    fn the_first_account_takes_over_rows_without_an_owner() {
        let conn = scratch_connection();
        let owner = conn.user_id().unwrap();
        conn.execute(
            "INSERT INTO projects (id, user_id, name, created_at, updated_at)
             VALUES (1, NULL, 'legacy', 0, 0)",
            params![],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tasks (id, user_id, project_id, title, status, priority, created_at, updated_at)
             VALUES (1, NULL, 1, 'old task', 'todo', 'medium', 0, 0)",
            params![],
        )
        .unwrap();
        claim_unowned(&conn, owner).unwrap();
        assert_eq!(
            ProjectRepo::get(&conn, ProjectId(1)).unwrap().unwrap().name,
            "legacy"
        );
        assert_eq!(
            TaskRepo::get(&conn, TaskId(1)).unwrap().unwrap().title,
            "old task"
        );
        let project_owner: Option<i64> = conn
            .query_row(
                "SELECT user_id FROM projects WHERE id = 1",
                params![],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(project_owner, Some(owner));
    }

    #[test]
    fn another_user_cannot_see_or_change_this_users_data() {
        let conn = scratch_connection();
        let a = conn.user_id().unwrap();

        let project = Project::new(ProjectId(1), "A's project", 0).unwrap();
        ProjectRepo::insert(&conn, &project).unwrap();
        let task = Task::new(TaskId(1), ProjectId(1), "A's task", 0).unwrap();
        TaskRepo::insert(&conn, &task).unwrap();
        let note = Note {
            id: devspace_core::NoteId(1),
            project_id: ProjectId(1),
            task_id: Some(TaskId(1)),
            kind: NoteKind::Note,
            title: "A's note".into(),
            file_path: "projects/1/notes/a.md".into(),
            updated_at: 0,
        };
        NoteRepo::insert(&conn, &note).unwrap();
        let vault = crate::Vault::from_key(&[9; 32]);
        let meta = CredentialMeta::new(
            devspace_core::CredentialId(1),
            ProjectId(1),
            "secret",
            CredentialKind::Token,
            0,
        )
        .unwrap();
        CredentialRepo::insert(&conn, &vault, &meta, "only A").unwrap();
        let mut sheet = TimesheetSettings {
            name: "Ann".into(),
            ..TimesheetSettings::default()
        };
        TimesheetRepo::save_settings(&conn, &sheet).unwrap();
        TimesheetRepo::save_month(&conn, "2026-10", "A's month", &[]).unwrap();
        conn.execute(
            "INSERT INTO vault (user_id, salt, memory_kib, passes, nonce, check_value)
             VALUES (?1, 'salt', 1, 2, 'n', 'c')",
            params![a],
        )
        .unwrap();

        let b = UserRepo::find_or_create(&conn, "sub-b", "b@example.com", "Bob", 30).unwrap();
        conn.set_user(Some(b.id));
        assert!(ProjectRepo::list(&conn, true).unwrap().is_empty());
        assert!(ProjectRepo::get(&conn, ProjectId(1)).unwrap().is_none());
        assert!(TaskRepo::get(&conn, TaskId(1)).unwrap().is_none());
        assert!(NoteRepo::list_for_project(&conn, ProjectId(1))
            .unwrap()
            .is_empty());
        assert!(CredentialRepo::list_for_project(&conn, ProjectId(1))
            .unwrap()
            .is_empty());
        assert!(VaultRepo::load(&conn).unwrap().is_none());
        assert_eq!(
            TimesheetRepo::settings(&conn).unwrap(),
            TimesheetSettings::default()
        );
        assert_eq!(TimesheetRepo::remarks(&conn, "2026-10").unwrap(), None);

        // Writes under B cannot touch or reuse A's rows, but B gets its own.
        TaskRepo::delete(&conn, TaskId(1)).unwrap();
        ProjectRepo::delete(&conn, ProjectId(1)).unwrap();
        CredentialRepo::delete(&conn, devspace_core::CredentialId(1)).unwrap();
        let own = Project::new(ProjectId(2), "B's project", 0).unwrap();
        ProjectRepo::insert(&conn, &own).unwrap();
        sheet.name = "Bob".into();
        TimesheetRepo::save_settings(&conn, &sheet).unwrap();
        TimesheetRepo::save_month(&conn, "2026-10", "B's month", &[]).unwrap();

        conn.set_user(Some(a));
        assert_eq!(
            ProjectRepo::list(&conn, true).unwrap(),
            vec![project],
            "A's project survived B's delete"
        );
        assert_eq!(
            TaskRepo::get(&conn, TaskId(1)).unwrap().unwrap().title,
            "A's task"
        );
        assert_eq!(
            NoteRepo::list_for_project(&conn, ProjectId(1))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            CredentialRepo::list_for_project(&conn, ProjectId(1))
                .unwrap()
                .len(),
            1
        );
        assert!(VaultRepo::load(&conn).unwrap().is_some());
        assert_eq!(TimesheetRepo::settings(&conn).unwrap().name, "Ann");
        assert_eq!(
            TimesheetRepo::remarks(&conn, "2026-10").unwrap().as_deref(),
            Some("A's month")
        );

        conn.set_user(None);
        assert!(ProjectRepo::list(&conn, true).is_err(), "signed out");
    }
}
