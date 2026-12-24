//! Full-text search over note bodies for the command palette.
//!
//! Bodies live in object storage, so this fetches them. It is bounded on
//! every axis (notes visited, bytes per note, bytes in total, results).

use std::io::Read;

use devspace_core::{NoteId, ProjectId, TaskId};

use crate::db::{params, Connection};
use crate::search::NoteHit;
use crate::{notes::NoteRepo, ObjectStore, StorageError};

/// Notes opened per search, newest first.
const MAX_NOTES_SCANNED: usize = 400;
/// Bytes read from one note; the editor caps notes at 512 KB anyway.
const MAX_NOTE_BYTES: u64 = 512 * 1024;
/// Bytes read across one whole search.
const MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
/// Shorter queries match too much to be useful.
const MIN_QUERY_CHARS: usize = 2;
const MAX_WORDS: usize = 6;
/// Characters of context kept on each side of the first match.
const SNIPPET_CONTEXT: usize = 36;

/// A note whose text contains the query, with a one-line excerpt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTextHit {
    pub hit: NoteHit,
    pub snippet: String,
}

/// Lower-cased search words (at most [`MAX_WORDS`]); empty when the query is
/// too short to search.
fn words(text: &str) -> Vec<String> {
    if text.trim().chars().count() < MIN_QUERY_CHARS {
        return Vec::new();
    }
    text.split_whitespace()
        .take(MAX_WORDS)
        .map(str::to_lowercase)
        .collect()
}

/// A one-line excerpt around the first word found, when `content` contains
/// every word (case-insensitive); otherwise `None`.
fn match_snippet(content: &str, words: &[String]) -> Option<String> {
    if words.is_empty() {
        return None;
    }
    let lower = content.to_lowercase();
    let mut first: Option<usize> = None;
    for word in words {
        let at = lower.find(word.as_str())?;
        first = Some(first.map_or(at, |f| f.min(at)));
    }
    // Lower-casing can change byte lengths, so position by characters.
    let at_char = lower[..first?].chars().count();
    let chars: Vec<char> = content.chars().collect();
    let start = at_char.saturating_sub(SNIPPET_CONTEXT).min(chars.len());
    let end = (at_char + SNIPPET_CONTEXT * 2).min(chars.len());
    let excerpt: String = chars[start..end]
        .iter()
        .map(|c| if c.is_control() { ' ' } else { *c })
        .collect();
    let excerpt = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!(
        "{}{excerpt}{}",
        if start > 0 { "…" } else { "" },
        if end < chars.len() { "…" } else { "" }
    ))
}

/// Reads up to `cap` bytes of an object as text. `None` when it cannot be
/// read.
fn read_note_text(objects: &dyn ObjectStore, key: &str, cap: u64) -> Option<(String, u64)> {
    let mut buf = Vec::new();
    objects
        .get(key)
        .ok()?
        .take(cap)
        .read_to_end(&mut buf)
        .ok()?;
    let read = buf.len() as u64;
    Some((String::from_utf8_lossy(&buf).into_owned(), read))
}

impl NoteRepo {
    /// Notes of every non-archived project whose body contains every word of
    /// `text` (case-insensitive), newest first, at most `limit`. Notes in
    /// `skip` (already shown because their title matched) are left out. Needs
    /// at least [`MIN_QUERY_CHARS`] characters; shorter queries return nothing.
    pub fn search_contents(
        conn: &Connection,
        objects: &dyn ObjectStore,
        text: &str,
        skip: &[NoteId],
        limit: usize,
    ) -> Result<Vec<NoteTextHit>, StorageError> {
        let words = words(text);
        if words.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let user = conn.user_id()?;
        let rows = conn.query(
            "SELECT n.id, n.project_id, p.name, n.task_id, n.title, n.object_key
             FROM notes n JOIN projects p ON p.id = n.project_id
             WHERE p.archived = 0 AND p.user_id = ?1
             ORDER BY n.updated_at DESC, n.id DESC LIMIT ?2",
            params![user, MAX_NOTES_SCANNED as u64],
            |row| {
                Ok((
                    NoteHit {
                        note_id: NoteId(row.get(0)?),
                        project_id: ProjectId(row.get(1)?),
                        project_name: row.get(2)?,
                        task_id: row.get::<Option<i64>>(3)?.map(TaskId),
                        title: row.get(4)?,
                    },
                    row.get::<String>(5)?,
                ))
            },
        )?;

        let mut out = Vec::new();
        let mut budget = MAX_TOTAL_BYTES;
        for (hit, key) in rows {
            if skip.contains(&hit.note_id) {
                continue;
            }
            let Some((content, read)) = read_note_text(objects, &key, MAX_NOTE_BYTES.min(budget))
            else {
                continue;
            };
            budget = budget.saturating_sub(read);
            if let Some(snippet) = match_snippet(&content, &words) {
                out.push(NoteTextHit { hit, snippet });
                if out.len() >= limit {
                    break;
                }
            }
            if budget == 0 {
                break;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{projects::ProjectRepo, scratch_connection, MemoryObjectStore};
    use devspace_core::{Note, NoteKind, Project};

    fn w(text: &str) -> Vec<String> {
        words(text)
    }

    #[test]
    fn short_queries_and_blank_queries_have_no_words() {
        assert!(w("").is_empty());
        assert!(w("a").is_empty());
        assert!(w("  x ").is_empty());
        assert_eq!(w("Fix  BUG"), ["fix", "bug"]);
        assert_eq!(w(&"word ".repeat(20)).len(), MAX_WORDS);
    }

    #[test]
    fn snippet_needs_every_word_and_is_one_clean_line() {
        let text = "first line\nthe quick brown fox\n\tjumps over the lazy dog";
        let s = match_snippet(text, &w("QUICK lazy")).unwrap();
        assert!(s.contains("quick brown fox"), "{s}");
        assert!(!s.contains('\n') && !s.contains('\t'));
        assert!(match_snippet(text, &w("quick zebra")).is_none());
        assert!(match_snippet(text, &[]).is_none());
    }

    #[test]
    fn snippet_trims_long_text_with_ellipses_and_survives_unicode() {
        let long = format!("{}needle{}", "é€😀 ".repeat(60), " ünï".repeat(60));
        let s = match_snippet(&long, &w("NEEDLE")).unwrap();
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("needle"));
        assert!(s.chars().count() < 120);
        // 'İ' lower-cases to two characters; must not panic or slice badly.
        assert!(match_snippet("İİİ target İİİ", &w("target")).is_some());
        assert_eq!(
            match_snippet("tiny needle", &w("needle")).unwrap(),
            "tiny needle"
        );
    }

    fn setup() -> (Connection, MemoryObjectStore) {
        let conn = scratch_connection();
        for (id, name) in [(1, "Alpha"), (2, "Beta")] {
            ProjectRepo::insert(&conn, &Project::new(ProjectId(id), name, 0).unwrap()).unwrap();
        }
        (conn, MemoryObjectStore::default())
    }

    fn add_note(
        conn: &Connection,
        store: &MemoryObjectStore,
        id: i64,
        project: i64,
        content: &str,
    ) {
        let note = Note {
            id: NoteId(id),
            project_id: ProjectId(project),
            task_id: None,
            kind: NoteKind::Note,
            title: format!("n{id}"),
            file_path: format!("notes/{id}.md"),
            updated_at: id,
        };
        NoteRepo::insert(conn, &note).unwrap();
        store
            .put(
                &note.file_path,
                &mut content.as_bytes(),
                content.len() as u64,
            )
            .unwrap();
    }

    #[test]
    fn finds_text_newest_first_and_honours_skip_archive_and_cap() {
        let (conn, store) = setup();
        add_note(&conn, &store, 1, 1, "deploy: restart nginx");
        add_note(&conn, &store, 2, 2, "Nginx config lives in /etc");
        add_note(&conn, &store, 3, 1, "nothing relevant");
        let big = format!("{}tail-marker", "x".repeat(MAX_NOTE_BYTES as usize + 10));
        add_note(&conn, &store, 4, 1, &big);

        let search = |text: &str, skip: &[NoteId]| {
            NoteRepo::search_contents(&conn, &store, text, skip, 10)
                .unwrap()
                .iter()
                .map(|h| h.hit.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(search("NGINX", &[]), ["n2", "n1"]);
        assert_eq!(search("nginx", &[NoteId(2)]), ["n1"]);
        assert!(search("nginx zebra", &[]).is_empty());
        assert!(search("tail-marker", &[]).is_empty());

        conn.execute("UPDATE projects SET archived = 1 WHERE id = 2", params![])
            .unwrap();
        assert_eq!(search("nginx", &[]), ["n1"]);
    }
}
