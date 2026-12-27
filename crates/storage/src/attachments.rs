use crate::db::{params, Connection, Row};
use devspace_core::{Attachment, AttachmentId, ProjectId, TaskId};

use crate::StorageError;

const COLUMNS: &str = "id, project_id, task_id, name, object_key, created_at";

/// Persistence for files attached to a project, task or subtask. The contents
/// are in object storage; `file_path` holds the object's key.
pub struct AttachmentRepo;

impl AttachmentRepo {
    /// Inserts an attachment. If it targets a task, that task must belong to
    /// the attachment's project (a task may sit at any subtask depth).
    pub fn insert(
        conn: &Connection,
        attachment: &Attachment,
        size_bytes: u64,
    ) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        if let Some(task_id) = attachment.task_id {
            let task_project: Option<i64> = conn.query_opt(
                "SELECT project_id FROM tasks WHERE id = ?1 AND user_id = ?2",
                params![task_id.0, user],
                |row| row.get(0),
            )?;
            if task_project != Some(attachment.project_id.0) {
                return Err(StorageError::Domain(anyhow::anyhow!(
                    "attachment task does not belong to the attachment's project"
                )));
            }
        }
        conn.execute(
            "INSERT INTO attachments (id, project_id, task_id, name, object_key, size_bytes, created_at, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                attachment.id.0,
                attachment.project_id.0,
                attachment.task_id.map(|t| t.0),
                attachment.name,
                attachment.file_path,
                size_bytes,
                attachment.created_at,
                user,
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, id: AttachmentId) -> Result<Option<Attachment>, StorageError> {
        let user = conn.user_id()?;
        conn.query_opt(
            &format!("SELECT {COLUMNS} FROM attachments WHERE id = ?1 AND user_id = ?2"),
            params![id.0, user],
            from_row,
        )
    }

    /// Every attachment in a project (project-level and per-task), oldest
    /// first. Callers group by `task_id`.
    pub fn list_for_project(
        conn: &Connection,
        project: ProjectId,
    ) -> Result<Vec<Attachment>, StorageError> {
        let user = conn.user_id()?;
        let rows = conn.query(
            &format!(
                "SELECT {COLUMNS} FROM attachments WHERE project_id = ?1 AND user_id = ?2 ORDER BY created_at, id"
            ),
            params![project.0, user],
            from_row,
        )?;
        Ok(rows)
    }

    /// Every attachment in a project together with its stored size in bytes,
    /// oldest first. The API sends the size; desktop views do not need it.
    pub fn list_for_project_with_sizes(
        conn: &Connection,
        project: ProjectId,
    ) -> Result<Vec<(Attachment, u64)>, StorageError> {
        let user = conn.user_id()?;
        let rows = conn.query(
            &format!(
                "SELECT {COLUMNS}, size_bytes FROM attachments WHERE project_id = ?1 AND user_id = ?2 ORDER BY created_at, id"
            ),
            params![project.0, user],
            |row| Ok((from_row(row)?, row.get::<u64>(6)?)),
        )?;
        Ok(rows)
    }

    pub fn list_for_task(conn: &Connection, task: TaskId) -> Result<Vec<Attachment>, StorageError> {
        let user = conn.user_id()?;
        let rows = conn.query(
            &format!(
                "SELECT {COLUMNS} FROM attachments WHERE task_id = ?1 AND user_id = ?2 ORDER BY created_at, id"
            ),
            params![task.0, user],
            from_row,
        )?;
        Ok(rows)
    }

    pub fn delete(conn: &Connection, id: AttachmentId) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        conn.execute(
            "DELETE FROM attachments WHERE id = ?1 AND user_id = ?2",
            params![id.0, user],
        )?;
        Ok(())
    }
}

fn from_row(row: &Row) -> Result<Attachment, StorageError> {
    Ok(Attachment {
        id: AttachmentId(row.get(0)?),
        project_id: ProjectId(row.get(1)?),
        task_id: row.get::<Option<i64>>(2)?.map(TaskId),
        name: row.get(3)?,
        file_path: row.get(4)?,
        is_linked: false,
        created_at: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{projects::ProjectRepo, scratch_connection, tasks::TaskRepo};
    use devspace_core::{Project, Task};

    /// Projects 1 and 2; task 1 in project 1, task 2 in project 2.
    fn setup() -> Connection {
        let conn = scratch_connection();
        for p in [1, 2] {
            ProjectRepo::insert(&conn, &Project::new(ProjectId(p), "P", 0).unwrap()).unwrap();
        }
        TaskRepo::insert(&conn, &Task::new(TaskId(1), ProjectId(1), "t1", 0).unwrap()).unwrap();
        TaskRepo::insert(&conn, &Task::new(TaskId(2), ProjectId(2), "t2", 0).unwrap()).unwrap();
        conn
    }

    fn attachment(id: i64, project: i64, task: Option<i64>, linked: bool) -> Attachment {
        let path = format!("{id}-spec.pdf");
        let mut a = Attachment::new(
            AttachmentId(id),
            ProjectId(project),
            "spec.pdf",
            path,
            linked,
            id,
        )
        .unwrap();
        a.task_id = task.map(TaskId);
        a
    }

    #[test]
    fn insert_then_get_round_trips() {
        let conn = setup();
        for (id, linked) in [(1, false), (2, false)] {
            let a = attachment(id, 1, Some(1), linked);
            AttachmentRepo::insert(&conn, &a, 1).unwrap();
            assert_eq!(
                AttachmentRepo::get(&conn, AttachmentId(id)).unwrap(),
                Some(a)
            );
        }
    }

    #[test]
    fn lists_are_scoped_to_task_and_project() {
        let conn = setup();
        AttachmentRepo::insert(&conn, &attachment(1, 1, Some(1), false), 1).unwrap();
        AttachmentRepo::insert(&conn, &attachment(2, 1, None, false), 1).unwrap();
        AttachmentRepo::insert(&conn, &attachment(3, 2, Some(2), false), 1).unwrap();

        assert_eq!(
            AttachmentRepo::list_for_project(&conn, ProjectId(1))
                .unwrap()
                .len(),
            2
        );
        let for_task = AttachmentRepo::list_for_task(&conn, TaskId(1)).unwrap();
        assert_eq!(for_task.len(), 1);
        assert_eq!(for_task[0].id, AttachmentId(1));
    }

    #[test]
    fn rejects_a_task_from_another_project() {
        let conn = setup();
        // Task 2 is in project 2; the attachment claims project 1.
        let bad = attachment(1, 1, Some(2), false);
        assert!(AttachmentRepo::insert(&conn, &bad, 1).is_err());
        let unknown = attachment(2, 1, Some(99), false);
        assert!(AttachmentRepo::insert(&conn, &unknown, 1).is_err());
        assert!(AttachmentRepo::list_for_project(&conn, ProjectId(1))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn deleting_a_task_cascades_to_its_attachment_rows() {
        let conn = setup();
        AttachmentRepo::insert(&conn, &attachment(1, 1, Some(1), false), 1).unwrap();
        AttachmentRepo::insert(&conn, &attachment(2, 1, None, false), 1).unwrap();
        TaskRepo::delete(&conn, TaskId(1)).unwrap();
        let left = AttachmentRepo::list_for_project(&conn, ProjectId(1)).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].task_id, None);
    }

    #[test]
    fn list_with_sizes_reports_stored_size_bytes() {
        let conn = setup();
        let a = attachment(1, 1, Some(1), false);
        AttachmentRepo::insert(&conn, &a, 2048).unwrap();
        AttachmentRepo::insert(&conn, &attachment(2, 2, None, false), 10).unwrap();
        let listed = AttachmentRepo::list_for_project_with_sizes(&conn, ProjectId(1)).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].0, a);
        assert_eq!(listed[0].1, 2048);
    }

    #[test]
    fn delete_removes_the_row() {
        let conn = setup();
        AttachmentRepo::insert(&conn, &attachment(1, 1, None, false), 1).unwrap();
        AttachmentRepo::delete(&conn, AttachmentId(1)).unwrap();
        assert!(AttachmentRepo::get(&conn, AttachmentId(1))
            .unwrap()
            .is_none());
    }
}
