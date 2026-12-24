//! Fills an empty demo database with random data.
//!
//! `cargo run -p devspace-storage --example seed_demo -- <settings dir> [repo]`
//!
//! The settings directory's `storage.txt` must name a `devspace_test_*`
//! database, so real data can never be seeded by mistake. `repo` is a git
//! folder to link to the first project.

use devspace_core::*;
use devspace_storage::*;

const PASSPHRASE: &str = "devspace-demo-passphrase";

/// A small xorshift generator: demo data needs variety, not quality.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    fn phrase(&mut self) -> String {
        let verb = self.pick(&[
            "Fix",
            "Add",
            "Refactor",
            "Review",
            "Test",
            "Document",
            "Deploy",
            "Investigate",
        ]);
        let thing = self.pick(&[
            "login flow",
            "invoice export",
            "payment webhook",
            "user search",
            "cron job",
            "cache layer",
            "audit log",
            "report page",
            "email template",
            "rate limiter",
        ]);
        format!("{verb} {thing}")
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = args.first() else {
        anyhow::bail!("usage: seed_demo <settings dir> [repo]");
    };
    let paths = WorkspacePaths::new(dir.into());
    let storage = Storage::load(paths.root())?;
    anyhow::ensure!(
        storage.mysql.database.starts_with("devspace_test_"),
        "seed_demo only writes to a devspace_test_* database"
    );
    let conn = storage.connect()?;
    run_migrations(&conn)?;
    register_machine(&conn, "demo")?;
    anyhow::ensure!(
        ProjectRepo::list(&conn, true)?.is_empty(),
        "the demo database already has data"
    );

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let day = 86_400;
    let mut random = Random(now as u64 | 1);
    let (record, vault) = VaultRecord::create(PASSPHRASE)?;
    VaultRepo::create(&conn, &record)?;

    let upload = |key: &str, text: &str| {
        storage
            .objects
            .put(key, &mut text.as_bytes(), text.len() as u64)
    };

    let names = [
        "Atlas Shop",
        "Beacon API",
        "Comet Mobile",
        "Delta Reports",
        "Ember Portal",
    ];
    for (index, name) in names.iter().enumerate() {
        let project = ProjectId(new_id());
        let created = now - (30 + random.below(200) as i64) * day;
        ProjectRepo::insert(&conn, &Project::new(project, *name, created)?)?;

        let mut tasks: Vec<TaskId> = Vec::new();
        for _ in 0..12 + random.below(10) {
            let id = TaskId(new_id());
            let at = now - random.below(30) as i64 * day;
            let mut task = Task::new(id, project, random.phrase(), at)?;
            // About a third hang off an earlier task.
            if !tasks.is_empty() && random.below(3) == 0 {
                task.parent_id = Some(tasks[random.below(tasks.len())]);
            }
            task.status = [
                TaskStatus::Todo,
                TaskStatus::InProgress,
                TaskStatus::Blocked,
                TaskStatus::Done,
            ][random.below(4)];
            task.priority = [
                TaskPriority::Low,
                TaskPriority::Medium,
                TaskPriority::High,
                TaskPriority::Urgent,
            ][random.below(4)];
            if random.below(2) == 0 {
                task.due_at = Some((now / day + random.below(30) as i64 - 7) * day);
            }
            TaskRepo::insert(&conn, &task)?;
            if random.below(2) == 0 {
                let tag = random.pick(&["bug", "backend", "frontend", "urgent", "infra"]);
                TaskRepo::add_tag(&conn, id, tag)?;
            }
            tasks.push(id);
        }

        for (number, &task) in tasks.iter().take(6).enumerate() {
            let title = random.phrase();
            let body = format!(
                "# {title}\n\nDemo note for **{name}**.\n\n- [x] {}\n- [ ] {}\n\n```sql\nSELECT * FROM orders WHERE id = {};\n```\n",
                random.phrase(),
                random.phrase(),
                random.below(9000) + 1000,
            );
            let key = object_key(project, "notes", "note.md");
            upload(&key, &body)?;
            let kind = [
                NoteKind::Note,
                NoteKind::Todo,
                NoteKind::Script,
                NoteKind::Sql,
            ][random.below(4)];
            let at = now - random.below(30) as i64 * day;
            let mut note = Note::new(NoteId(new_id()), project, kind, title, &key, at)?;
            // Half are task descriptions.
            if number % 2 == 0 {
                note.task_id = Some(task);
            }
            NoteRepo::insert(&conn, &note)?;
        }

        for file in ["spec.txt", "release-notes.txt"] {
            let text = format!("Demo file for {name}: {}\n", random.phrase());
            let key = object_key(project, "attachments", file);
            upload(&key, &text)?;
            let attachment =
                Attachment::new(AttachmentId(new_id()), project, file, key, false, now)?;
            AttachmentRepo::insert(&conn, &attachment, text.len() as u64)?;
        }

        for (label, kind) in [
            ("staging database", CredentialKind::Password),
            ("payment API key", CredentialKind::ApiKey),
        ] {
            let meta = CredentialMeta::new(CredentialId(new_id()), project, label, kind, now)?
                .with_contact("demo_user", "demo.example.com")?;
            let secret = format!("fake-{:08}", random.below(100_000_000));
            CredentialRepo::insert(&conn, &vault, &meta, &secret)?;
        }

        for command in ["cargo test", "git status"] {
            let id = RunCommandId(new_id());
            RunCommandRepo::insert(&conn, &RunCommand::new(id, project, command, command)?)?;
        }

        if let (0, Some(path)) = (index, args.get(1)) {
            RepoRepo::insert(
                &conn,
                &Repo::new(RepoId(new_id()), project, path, "demo repo")?,
            )?;
        }
    }
    println!("seeded {} projects; passphrase: {PASSPHRASE}", names.len());
    Ok(())
}
