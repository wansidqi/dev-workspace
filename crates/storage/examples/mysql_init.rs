//! Sets up the MySQL schema and object storage bucket, and optionally copies
//! an old SQLite workspace in.
//!
//! `cargo run -p devspace-storage --example mysql_init` uses the app's data
//! directory. `-- <settings dir> <old workspace dir>` imports from the second
//! directory using the settings in the first.

use devspace_storage::{import_sqlite, register_machine, run_migrations, Storage, WorkspacePaths};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let default =
        || WorkspacePaths::from_os_data_dir().ok_or_else(|| anyhow::anyhow!("no data directory"));
    let paths = match args.first() {
        Some(dir) => WorkspacePaths::new(dir.into()),
        None => default()?,
    };
    let storage = Storage::load(paths.root())?;
    let conn = storage.connect()?;
    run_migrations(&conn)?;
    register_machine(&conn, "this machine")?;
    println!("database and bucket are ready");

    if let Some(old) = args.get(1) {
        let old = WorkspacePaths::new(old.into());
        let report = import_sqlite(&conn, storage.objects.as_ref(), &old)?;
        println!("copied {} rows and {} files", report.rows, report.files);
        for skipped in report.skipped {
            println!("skipped {skipped}");
        }
    }
    Ok(())
}
