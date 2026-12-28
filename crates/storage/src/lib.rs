//! MySQL-backed metadata and object storage for file contents. SQLite is only
//! read, by the one-time import. No GPUI imports here.

mod attachments;
mod commit_links;
mod config;
mod credentials;
mod db;
mod github_token;
mod issue_links;
/// The SQLite schema, kept for the import.
#[allow(dead_code)]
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
mod sessions;
mod sqlite_import;
mod tasks;
mod timesheet;
mod users;
mod vault;
mod vault_record;

pub use attachments::AttachmentRepo;
pub use commit_links::CommitLinkRepo;
pub use config::{
    load_device_google_credentials, load_google_credentials, load_google_web_client_id, new_id,
    object_key, save_google_credentials, scratch_connection, scratch_storage, GoogleCredentials,
    HttpConfig, ScratchDatabase, Storage,
};
pub use credentials::CredentialRepo;
pub use db::{Connection, MysqlConfig};
pub use github_token::{clear_github_token, load_github_token, save_github_token};
pub use issue_links::IssueLinkRepo;
pub use mysql_db::{register_machine, run_migrations};
pub use notes::NoteRepo;
pub use objects::{
    ApiConfig, ApiObjectStore, MemoryObjectStore, ObjectStore, S3Config, S3ObjectStore,
};
pub use paths::WorkspacePaths;
pub use project_folders::ProjectFolderRepo;
pub use projects::ProjectRepo;
pub use repos::RepoRepo;
pub use run_commands::RunCommandRepo;
pub use search::{escape_like, NoteHit, TaskHit};
pub use search_content::NoteTextHit;
pub use sessions::{
    clear_session_token, hash_token, load_session_token, new_session_token, save_session_token,
    Session, SessionRepo,
};
pub use sqlite_import::{import_sqlite, SqliteImportReport};
pub use tasks::TaskRepo;
pub use timesheet::TimesheetRepo;
pub use users::{User, UserRepo};

pub use vault::{Secret, Vault, VaultError, VaultRecord, PIN_DIGITS};
pub use vault_record::VaultRepo;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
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
