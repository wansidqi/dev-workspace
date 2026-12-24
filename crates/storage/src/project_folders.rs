use crate::db::{params, Connection};
use devspace_core::ProjectId;

use crate::StorageError;

/// The optional working folder of a project (where "Open in IDE" and new
/// terminals start). Absent means "use the first linked repo".
pub struct ProjectFolderRepo;

impl ProjectFolderRepo {
    pub fn get(conn: &Connection, project: ProjectId) -> Result<Option<String>, StorageError> {
        let user = conn.user_id()?;
        conn.query_opt(
            "SELECT path FROM project_folders WHERE project_id = ?1 AND machine_id = ?2 AND user_id = ?3",
            params![project.0, conn.machine_id(), user],
            |row| row.get(0),
        )
    }

    pub fn set(conn: &Connection, project: ProjectId, path: &str) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        conn.execute(
            "INSERT INTO project_folders (project_id, machine_id, path, user_id) VALUES (?1, ?2, ?3, ?4)
             ON DUPLICATE KEY UPDATE path = ?3",
            params![project.0, conn.machine_id(), path, user],
        )?;
        Ok(())
    }

    pub fn clear(conn: &Connection, project: ProjectId) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        conn.execute(
            "DELETE FROM project_folders WHERE project_id = ?1 AND machine_id = ?2 AND user_id = ?3",
            params![project.0, conn.machine_id(), user],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{projects::ProjectRepo, scratch_connection};
    use devspace_core::Project;

    fn setup() -> Connection {
        let conn = scratch_connection();
        let project = Project::new(ProjectId(1), "P", 0).unwrap();
        ProjectRepo::insert(&conn, &project).unwrap();
        conn
    }

    #[test]
    fn set_replaces_and_clear_removes() {
        let conn = setup();
        assert_eq!(ProjectFolderRepo::get(&conn, ProjectId(1)).unwrap(), None);

        ProjectFolderRepo::set(&conn, ProjectId(1), "D:/a").unwrap();
        ProjectFolderRepo::set(&conn, ProjectId(1), "D:/b").unwrap();
        assert_eq!(
            ProjectFolderRepo::get(&conn, ProjectId(1))
                .unwrap()
                .as_deref(),
            Some("D:/b")
        );

        ProjectFolderRepo::clear(&conn, ProjectId(1)).unwrap();
        assert_eq!(ProjectFolderRepo::get(&conn, ProjectId(1)).unwrap(), None);
    }

    #[test]
    fn deleting_the_project_removes_its_folder() {
        let conn = setup();
        ProjectFolderRepo::set(&conn, ProjectId(1), "D:/a").unwrap();
        ProjectRepo::delete(&conn, ProjectId(1)).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM project_folders", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }
}
