//! SQLite-backed storage: connection setup, migrations and the plain-file
//! layout under the OS data directory. No GPUI imports here.

mod attachments;
mod commit_links;
mod credentials;
mod github_token;
mod import;
mod issue_links;
mod migrations;
mod mysql_db;
mod notes;
mod objects;
mod paths;
mod project_folders;
mod projects;
mod repos;
mod run_commands;
mod search;
mod search_content;
mod tasks;
mod timesheet;
mod transfer;
mod vault;

pub use attachments::AttachmentRepo;
pub use commit_links::CommitLinkRepo;
pub use credentials::CredentialRepo;
pub use github_token::{clear_github_token, load_github_token, save_github_token};
pub use import::{import_project, import_project_with_limits, ImportLimits, ImportReport};
pub use issue_links::IssueLinkRepo;
pub use migrations::{run_migrations, run_migrations_with_backup};
pub use mysql_db::{
    connect_mysql, delete_project_tree, delete_task_tree, run_mysql_migrations, MysqlConfig,
};
pub use notes::NoteRepo;
pub use objects::{MemoryObjectStore, ObjectStore, S3Config, S3ObjectStore};
pub use paths::WorkspacePaths;
pub use project_folders::ProjectFolderRepo;
pub use projects::ProjectRepo;
pub use repos::RepoRepo;
pub use run_commands::RunCommandRepo;
pub use search::{escape_like, NoteHit, TaskHit};
pub use search_content::NoteTextHit;
pub use tasks::TaskRepo;
pub use timesheet::TimesheetRepo;
pub use transfer::{
    backup_workspace, export_project, BackupReport, ExportReport, EXPORT_DB_NAME, EXPORT_DIR_SUFFIX,
};
pub use vault::{KeyStore, KeyringStore, MemoryKeyStore, Secret, Vault, VaultError};

use rusqlite::Connection;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("mysql error: {0}")]
    Mysql(#[from] mysql::Error),
    /// Carries no URL or key: signed requests would leak credentials.
    #[error("object storage error: {0}")]
    ObjectStore(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Domain(#[from] anyhow::Error),
    /// A commit-link rule was violated (cross-project, duplicate, ...).
    /// Callers match on this to show a specific message.
    #[error(transparent)]
    CommitLink(#[from] devspace_core::CommitLinkError),
}

/// Opens a connection and applies pragmas required by CLAUDE.md: WAL mode
/// and foreign key enforcement. Does not run migrations by itself so tests
/// can open an in-memory db and call `run_migrations` explicitly.
pub fn open_connection(path: &std::path::Path) -> Result<Connection, StorageError> {
    let conn = Connection::open(path)?;
    configure_connection(&conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> Result<Connection, StorageError> {
    let conn = Connection::open_in_memory()?;
    configure_connection(&conn)?;
    Ok(conn)
}

fn configure_connection(conn: &Connection) -> Result<(), StorageError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;",
    )?;
    Ok(())
}
