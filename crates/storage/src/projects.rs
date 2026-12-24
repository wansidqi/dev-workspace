use crate::db::{params, Connection, Row};
use devspace_core::{Project, ProjectId};

use crate::StorageError;

/// SQLite-backed CRUD for `Project`. Takes `&Connection` rather than owning
/// one so callers control transactions and connection lifetime.
pub struct ProjectRepo;

impl ProjectRepo {
    pub fn insert(conn: &Connection, project: &Project) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        conn.execute(
            "INSERT INTO projects (id, name, description, archived, created_at, updated_at, user_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                project.id.0,
                project.name,
                project.description,
                project.archived,
                project.created_at,
                project.updated_at,
                user,
            ],
        )?;
        Ok(())
    }

    pub fn update(conn: &Connection, project: &Project) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        conn.execute(
            "UPDATE projects SET name = ?2, description = ?3, archived = ?4, updated_at = ?5
             WHERE id = ?1 AND user_id = ?6",
            params![
                project.id.0,
                project.name,
                project.description,
                project.archived,
                project.updated_at,
                user,
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, id: ProjectId) -> Result<Option<Project>, StorageError> {
        let user = conn.user_id()?;
        conn.query_opt(
            "SELECT id, name, description, archived, created_at, updated_at
             FROM projects WHERE id = ?1 AND user_id = ?2",
            params![id.0, user],
            Self::from_row,
        )
    }

    pub fn list(conn: &Connection, include_archived: bool) -> Result<Vec<Project>, StorageError> {
        let user = conn.user_id()?;
        let sql = if include_archived {
            "SELECT id, name, description, archived, created_at, updated_at FROM projects
             WHERE user_id = ?1 ORDER BY name"
        } else {
            "SELECT id, name, description, archived, created_at, updated_at FROM projects
             WHERE user_id = ?1 AND archived = 0 ORDER BY name"
        };

        let rows = conn.query(sql, params![user], Self::from_row)?;
        Ok(rows)
    }

    pub fn delete(conn: &Connection, id: ProjectId) -> Result<(), StorageError> {
        let user = conn.user_id()?;
        crate::mysql_db::delete_project_tree(conn, id.0, user)
    }

    fn from_row(row: &Row) -> Result<Project, StorageError> {
        Ok(Project {
            id: ProjectId(row.get(0)?),
            name: row.get(1)?,
            description: row.get(2)?,
            archived: row.get(3)?,
            created_at: row.get(4)?,
            updated_at: row.get(5)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch_connection;

    fn setup() -> Connection {
        scratch_connection()
    }

    #[test]
    fn insert_then_get_round_trips() {
        let conn = setup();
        let project = Project::new(ProjectId(1), "Devspace", 100).unwrap();
        ProjectRepo::insert(&conn, &project).unwrap();

        let fetched = ProjectRepo::get(&conn, ProjectId(1)).unwrap().unwrap();
        assert_eq!(fetched, project);
    }

    #[test]
    fn get_missing_returns_none() {
        let conn = setup();
        assert!(ProjectRepo::get(&conn, ProjectId(42)).unwrap().is_none());
    }

    #[test]
    fn list_excludes_archived_by_default() {
        let conn = setup();
        let mut archived = Project::new(ProjectId(1), "Old", 0).unwrap();
        archived.archive(1);
        let active = Project::new(ProjectId(2), "Active", 0).unwrap();
        ProjectRepo::insert(&conn, &archived).unwrap();
        ProjectRepo::insert(&conn, &active).unwrap();

        let visible = ProjectRepo::list(&conn, false).unwrap();
        assert_eq!(visible, vec![active]);

        let all = ProjectRepo::list(&conn, true).unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn update_persists_changes() {
        let conn = setup();
        let mut project = Project::new(ProjectId(1), "Devspace", 0).unwrap();
        ProjectRepo::insert(&conn, &project).unwrap();

        project.rename("Renamed", 50).unwrap();
        ProjectRepo::update(&conn, &project).unwrap();

        let fetched = ProjectRepo::get(&conn, ProjectId(1)).unwrap().unwrap();
        assert_eq!(fetched.name, "Renamed");
        assert_eq!(fetched.updated_at, 50);
    }

    #[test]
    fn delete_removes_row() {
        let conn = setup();
        let project = Project::new(ProjectId(1), "Devspace", 0).unwrap();
        ProjectRepo::insert(&conn, &project).unwrap();
        ProjectRepo::delete(&conn, ProjectId(1)).unwrap();
        assert!(ProjectRepo::get(&conn, ProjectId(1)).unwrap().is_none());
    }
}
