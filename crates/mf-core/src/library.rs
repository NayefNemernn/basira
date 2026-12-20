//! File records with name, text and date search, stored in SQLite.

use rusqlite::{params, Connection, OpenFlags, Result, Row};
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

/// Reads the library file once so the system keeps it in memory, and the first search is not
/// slowed by the disk. Meant for a background thread after opening. Returns the bytes read.
pub fn warm_up(path: &Path) -> std::io::Result<u64> {
    let mut file = std::fs::File::open(path)?;
    std::io::copy(&mut file, &mut std::io::sink())
}

fn hit(row: &Row) -> Result<FileHit> {
    Ok(FileHit { id: row.get(0)?, name: row.get(1)?, taken_at: row.get(2)? })
}

/// Room for this many files dated to the same second.
const PER_SECOND: i64 = 1 << 24;

/// The first id for files of this second. Ids rise with the date, so the search index is
/// already in date order and common words need no sorting. Dates outside the years 1 to 9999
/// are placed at the nearest end.
fn first_id(taken_at: i64) -> i64 {
    const YEAR_1: i64 = -62_135_596_800;
    const YEAR_9999: i64 = 253_402_300_799;
    (taken_at.clamp(YEAR_1, YEAR_9999) - YEAR_1) * PER_SECOND
}

/// Why a library could not be opened, in words for the user.
#[derive(Debug)]
pub enum OpenError {
    WrongPassword,
    Missing,
    AlreadyExists,
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::WrongPassword => write!(f, "Wrong password"),
            Self::Missing => write!(f, "No library was found in this folder"),
            Self::AlreadyExists => write!(f, "A library already exists in this folder"),
            Self::Other(why) => write!(f, "The library could not be opened: {why}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::NotADatabase) => OpenError::WrongPassword,
            _ => OpenError::Other(e.to_string()),
        }
    }
}

impl Library {
    /// Makes a new encrypted library. Refuses if a file is already there, so an existing
    /// library is never replaced.
    pub fn create(path: &Path, password: &str) -> std::result::Result<Library, OpenError> {
        if path.exists() {
            return Err(OpenError::AlreadyExists);
        }
        Self::unlock(path, password, OpenFlags::default())
    }

    /// Opens an existing encrypted library. Never makes a new one.
    pub fn open(path: &Path, password: &str) -> std::result::Result<Library, OpenError> {
        if !path.is_file() {
            return Err(OpenError::Missing);
        }
        Self::unlock(path, password, OpenFlags::default() - OpenFlags::SQLITE_OPEN_CREATE)
    }

    fn unlock(path: &Path, password: &str, flags: OpenFlags) -> std::result::Result<Library, OpenError> {
        let db = Connection::open_with_flags(path, flags)?;
        // The key must be set before anything else is read.
        db.pragma_update(None, "cipher_log_level", "NONE")?;
        db.pragma_update(None, "key", password)?;
        // Reading the first page checks the password.
        db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -16000;
             CREATE TABLE IF NOT EXISTS files (
                 id INTEGER PRIMARY KEY, name TEXT NOT NULL, folder TEXT NOT NULL,
                 kind INTEGER NOT NULL, taken_at INTEGER NOT NULL, size INTEGER NOT NULL);
             CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5 (
                 name, folder, text, content = '', contentless_delete = 1, prefix = '1 2 3',
                 tokenize = 'unicode61 remove_diacritics 2');",
        )?;
        Ok(Library { db })
    }

    /// Adds all files, or none of them if something fails.
    pub fn insert_all(&mut self, files: impl Iterator<Item = FileRecord>) -> Result<()> {
        // The text index is written much faster in id order.
        let mut files: Vec<_> = files.collect();
        files.sort_by_key(|f| f.taken_at);
        let tx = self.db.transaction()?;
        {
            let mut file = tx.prepare(
                "INSERT INTO files (id, name, folder, kind, taken_at, size) VALUES (?, ?, ?, ?, ?, ?)",
            )?;
            let mut last_id = tx.prepare("SELECT max(id) FROM files WHERE id >= ? AND id < ?")?;
            let mut words =
                tx.prepare("INSERT INTO words (rowid, name, folder, text) VALUES (?, ?, ?, ?)")?;
            for f in files {
                let size = i64::try_from(f.size).unwrap_or(i64::MAX);
                let first = first_id(f.taken_at);
                let last: Option<i64> =
                    last_id.query_row([first, first + PER_SECOND], |row| row.get(0))?;
                let id = last.map_or(first, |id| id + 1);
                file.execute(params![id, f.name, f.folder, f.kind as i64, f.taken_at, size])?;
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
                 WHERE words MATCH ? ORDER BY w.rowid DESC LIMIT ?",
            )?
            .query_map(params![query, limit as i64], hit)?
            .collect()
    }

    /// Files taken from `from` up to but not including `to`. Newest first.
    pub fn between(&self, from: i64, to: i64, limit: usize) -> Result<Vec<FileHit>> {
        self.db
            .prepare_cached(
                "SELECT id, name, taken_at FROM files
                 WHERE id >= ? AND id < ? ORDER BY id DESC LIMIT ?",
            )?
            .query_map(params![first_id(from), first_id(to), limit as i64], hit)?
            .collect()
    }

    /// Removes a file from the library and from search.
    pub fn remove(&mut self, id: i64) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM words WHERE rowid = ?", [id])?;
        tx.execute("DELETE FROM files WHERE id = ?", [id])?;
        tx.commit()
    }

    pub fn count(&self) -> Result<u64> {
        self.db.query_row("SELECT count(*) FROM files", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
    }
}
