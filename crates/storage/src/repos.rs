use crate::db::{params, Connection, Row};
use devspace_core::{ProjectId, Repo, RepoId};

use crate::StorageError;

pub struct RepoRepo;

impl RepoRepo {
    pub fn insert(conn: &Connection, repo: &Repo) -> Result<(), StorageError> {
        conn.transaction(|| {
            conn.execute(
                "INSERT INTO repos (id, project_id, name) VALUES (?1, ?2, ?3)",
                params![repo.id.0, repo.project_id.0, repo.name],
            )?;
            conn.execute(
                "INSERT INTO repo_paths (repo_id, machine_id, path) VALUES (?1, ?2, ?3)",
                params![repo.id.0, conn.machine_id(), repo.path],
            )?;
            Ok(())
        })
    }

    pub fn get(conn: &Connection, id: RepoId) -> Result<Option<Repo>, StorageError> {
        conn.query_opt(
            "SELECT r.id, r.project_id, COALESCE(p.path, ''), r.name FROM repos r LEFT JOIN repo_paths p ON p.repo_id = r.id AND p.machine_id = ?2 WHERE r.id = ?1",
            params![id.0, conn.machine_id()],
            Self::from_row,
        )
    }

    pub fn list_for_project(
        conn: &Connection,
        project_id: ProjectId,
    ) -> Result<Vec<Repo>, StorageError> {
        let rows = conn.query("SELECT r.id, r.project_id, COALESCE(p.path, ''), r.name FROM repos r LEFT JOIN repo_paths p ON p.repo_id = r.id AND p.machine_id = ?2 WHERE r.project_id = ?1 ORDER BY r.id", params![project_id.0, conn.machine_id()], Self::from_row)?;
        Ok(rows)
    }

    pub fn delete(conn: &Connection, id: RepoId) -> Result<(), StorageError> {
        conn.execute("DELETE FROM repos WHERE id = ?1", params![id.0])?;
        Ok(())
    }

    fn from_row(row: &Row) -> Result<Repo, StorageError> {
        Ok(Repo {
            id: RepoId(row.get(0)?),
            project_id: ProjectId(row.get(1)?),
            path: row.get(2)?,
            name: row.get(3)?,
        })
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
    fn insert_then_get_round_trips() {
        let conn = setup();
        let repo = Repo::new(RepoId(1), ProjectId(1), "/some/path", "myrepo").unwrap();
        RepoRepo::insert(&conn, &repo).unwrap();
        let fetched = RepoRepo::get(&conn, RepoId(1)).unwrap().unwrap();
        assert_eq!(fetched, repo);
    }

    #[test]
    fn list_for_project_returns_all_linked_repos() {
        let conn = setup();
        let a = Repo::new(RepoId(1), ProjectId(1), "/a", "a").unwrap();
        let b = Repo::new(RepoId(2), ProjectId(1), "/b", "b").unwrap();
        RepoRepo::insert(&conn, &a).unwrap();
        RepoRepo::insert(&conn, &b).unwrap();

        let repos = RepoRepo::list_for_project(&conn, ProjectId(1)).unwrap();
        assert_eq!(repos.len(), 2);
    }

    #[test]
    fn delete_removes_repo() {
        let conn = setup();
        let repo = Repo::new(RepoId(1), ProjectId(1), "/a", "a").unwrap();
        RepoRepo::insert(&conn, &repo).unwrap();
        RepoRepo::delete(&conn, RepoId(1)).unwrap();
        assert!(RepoRepo::get(&conn, RepoId(1)).unwrap().is_none());
    }
}
