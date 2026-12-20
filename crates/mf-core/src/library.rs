//! File records with name, text and date search, stored in SQLite.

use rusqlite::{params, Connection, Result, Row};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
    Document,
    Other,
}

#[derive(Clone, Debug)]
pub struct FileRecord {
    pub name: String,
    pub folder: String,
    pub kind: Kind,
    /// Unix seconds.
    pub taken_at: i64,
    pub size: u64,
    /// Text read inside the file. May be empty.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileHit {
    pub id: i64,
    pub name: String,
    pub taken_at: i64,
}

pub struct Library {
    db: Connection,
}

/// Makes different spellings of the same Arabic word equal, so أحمد is found by احمد.
pub fn normalise(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => Some('ا'),
            'ى' => Some('ي'),
            'ة' => Some('ه'),
            // Vowel marks and the stretching character.
            '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0640}' => None,
            c => Some(c),
        })
        .collect()
}

/// Turns what the user typed into a query that cannot break the FTS5 syntax.
fn to_query(text: &str) -> String {
    normalise(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn hit(row: &Row) -> Result<FileHit> {
    Ok(FileHit { id: row.get(0)?, name: row.get(1)?, taken_at: row.get(2)? })
}

impl Library {
    pub fn open(path: &Path) -> Result<Library> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -16000;
             CREATE TABLE IF NOT EXISTS files (
                 id INTEGER PRIMARY KEY, name TEXT NOT NULL, folder TEXT NOT NULL,
                 kind INTEGER NOT NULL, taken_at INTEGER NOT NULL, size INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS files_by_date ON files (taken_at);
             CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5 (
                 name, folder, text, content = '',
                 tokenize = 'unicode61 remove_diacritics 2');",
        )?;
        Ok(Library { db })
    }

    /// Adds all files, or none of them if something fails.
    pub fn insert_all(&mut self, files: impl Iterator<Item = FileRecord>) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut file = tx.prepare(
                "INSERT INTO files (name, folder, kind, taken_at, size) VALUES (?, ?, ?, ?, ?)",
            )?;
            let mut words =
                tx.prepare("INSERT INTO words (rowid, name, folder, text) VALUES (?, ?, ?, ?)")?;
            for f in files {
                let size = i64::try_from(f.size).unwrap_or(i64::MAX);
                let id = file.insert(params![f.name, f.folder, f.kind as i64, f.taken_at, size])?;
                words.execute(params![
                    id,
                    normalise(&f.name),
                    normalise(&f.folder),
                    normalise(&f.text)
                ])?;
            }
        }
        tx.commit()
    }

    /// Files whose name, folder or inside text has words starting with every word typed.
    /// Newest first.
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<FileHit>> {
        let query = to_query(text);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        self.db
            .prepare_cached(
                "SELECT f.id, f.name, f.taken_at FROM words w JOIN files f ON f.id = w.rowid
                 WHERE words MATCH ? ORDER BY f.taken_at DESC LIMIT ?",
            )?
            .query_map(params![query, limit as i64], hit)?
            .collect()
    }

    /// Files taken from `from` up to but not including `to`. Newest first.
    pub fn between(&self, from: i64, to: i64, limit: usize) -> Result<Vec<FileHit>> {
        self.db
            .prepare_cached(
                "SELECT id, name, taken_at FROM files
                 WHERE taken_at >= ? AND taken_at < ? ORDER BY taken_at DESC LIMIT ?",
            )?
            .query_map(params![from, to, limit as i64], hit)?
            .collect()
    }

    pub fn count(&self) -> Result<u64> {
        self.db.query_row("SELECT count(*) FROM files", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
    }
}
