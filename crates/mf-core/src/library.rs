//! The encrypted index: folders, files, dates and name search, stored in SQLite.

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Result, Row, Transaction};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Photo,
    Video,
    Document,
    Other,
}

/// Where a file's date came from, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateSource {
    /// Inside the photo or video.
    Inside,
    /// In the file name.
    Name,
    /// The file date, which copying can change, so it is uncertain.
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ok,
    /// Its drive is not connected.
    Offline,
    /// It could not be read.
    Failed,
    /// Stored in the cloud and not on this PC, so it is never opened.
    CloudOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Only(Kind),
}

/// A folder the user added.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub id: i64,
    pub path: PathBuf,
    /// The drive's own identity, so it is recognised under another letter or path.
    pub volume: Option<String>,
    pub online: bool,
}

/// What the scanner found about one file.
#[derive(Clone, Debug)]
pub struct Entry {
    pub root: i64,
    /// Path inside the root, with `/` between folders.
    pub rel: String,
    pub kind: Kind,
    pub size: u64,
    /// Unix seconds.
    pub modified: i64,
    pub taken_at: i64,
    pub date_source: DateSource,
    pub cloud_only: bool,
    /// Text read inside the file. Empty until text reading exists.
    pub text: String,
}

/// One file as the screens see it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRow {
    /// Never changes, so previews and later faces can point to it.
    pub key: i64,
    pub root: i64,
    pub rel: String,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub taken_at: i64,
    pub date_source: DateSource,
    pub state: State,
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

/// Room for this many files dated to the same second.
const PER_SECOND: i64 = 1 << 24;

/// The first order id for files of this second. Order ids rise with the date, so the search
/// index is already in date order and common words need no sorting. Dates outside the years
/// 1 to 9999 are placed at the nearest end.
pub(crate) const YEAR_1: i64 = -62_135_596_800;
pub(crate) const YEAR_9999: i64 = 253_402_300_799;

pub(crate) fn first_id(taken_at: i64) -> i64 {
    (taken_at.clamp(YEAR_1, YEAR_9999) - YEAR_1) * PER_SECOND
}

pub(crate) fn kind_code(k: Kind) -> i64 {
    match k {
        Kind::Photo => 0,
        Kind::Video => 1,
        Kind::Document => 2,
        Kind::Other => 3,
    }
}

pub(crate) fn kind_from(code: i64) -> Kind {
    match code {
        0 => Kind::Photo,
        1 => Kind::Video,
        2 => Kind::Document,
        _ => Kind::Other,
    }
}

pub(crate) fn source_code(s: DateSource) -> i64 {
    match s {
        DateSource::Inside => 0,
        DateSource::Name => 1,
        DateSource::File => 2,
    }
}

fn source_from(code: i64) -> DateSource {
    match code {
        0 => DateSource::Inside,
        1 => DateSource::Name,
        _ => DateSource::File,
    }
}

pub(crate) fn state_code(s: State) -> i64 {
    match s {
        State::Ok => 0,
        State::Offline => 1,
        State::Failed => 2,
        State::CloudOnly => 3,
    }
}

fn state_from(code: i64) -> State {
    match code {
        1 => State::Offline,
        2 => State::Failed,
        3 => State::CloudOnly,
        _ => State::Ok,
    }
}

fn kind_filter(k: KindFilter) -> i64 {
    match k {
        KindFilter::All => -1,
        KindFilter::Only(k) => kind_code(k),
    }
}

/// The columns `file_row` reads, in its order. `f` is `files`, `r` is `roots`.
pub(crate) const ROW_COLUMNS: &str =
    "f.key, f.root, f.rel, f.name, f.kind, f.size, f.taken_at, f.date_source, f.state, r.online";

pub(crate) fn file_row(row: &Row) -> Result<FileRow> {
    let online: bool = row.get(9)?;
    let state = state_from(row.get(8)?);
    Ok(FileRow {
        key: row.get(0)?,
        root: row.get(1)?,
        rel: row.get(2)?,
        name: row.get(3)?,
        kind: kind_from(row.get(4)?),
        size: row.get::<_, i64>(5)? as u64,
        taken_at: row.get(6)?,
        date_source: source_from(row.get(7)?),
        // Files of an unplugged drive show as offline, whatever they were before.
        state: if online { state } else { State::Offline },
    })
}

/// The last part of a path inside a root, and the folders before it.
pub(crate) fn split_rel(rel: &str) -> (&str, &str) {
    match rel.rfind('/') {
        Some(at) => (&rel[at + 1..], &rel[..at]),
        None => (rel, ""),
    }
}

/// Why a library could not be opened, in words for the user.
#[derive(Debug)]
pub enum OpenError {
    WrongPassword,
    Missing,
    AlreadyExists,
    /// Made by a later version of the app, whose layout this one does not know.
    Newer,
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::WrongPassword => write!(f, "Wrong password"),
            Self::Missing => write!(f, "No library was found in this folder"),
            Self::AlreadyExists => write!(f, "A library already exists in this folder"),
            Self::Newer => write!(f, "This library was made by a newer version of Basira"),
            Self::Other(why) => write!(f, "The library could not be opened: {why}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// The layout of the library's tables. 2 added faces and people, 4 the folders of copies.
const LAYOUT: i64 = 4;

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::NotADatabase) => OpenError::WrongPassword,
            _ => OpenError::Other(e.to_string()),
        }
    }
}

/// The next free order id for a file of this date.
fn next_order_id(tx: &Transaction, taken_at: i64) -> Result<i64> {
    let first = first_id(taken_at);
    let last: Option<i64> = tx
        .prepare_cached("SELECT max(order_id) FROM files WHERE order_id >= ? AND order_id < ?")?
        .query_row([first, first + PER_SECOND], |row| row.get(0))?;
    Ok(last.map_or(first, |id| id + 1))
}

/// Puts a file's words in the search index under its order id.
fn index_words(tx: &Transaction, order_id: i64, rel: &str, text: &str) -> Result<()> {
    let (name, folder) = split_rel(rel);
    tx.prepare_cached("INSERT INTO words (rowid, name, folder, text) VALUES (?, ?, ?, ?)")?
        .execute(params![order_id, normalise(name), normalise(folder), normalise(text)])?;
    Ok(())
}

fn unindex_words(tx: &Transaction, order_id: i64) -> Result<()> {
    tx.prepare_cached("DELETE FROM words WHERE rowid = ?")?.execute([order_id])?;
    Ok(())
}

/// Gives a file a new date inside a transaction: its key stays, its place in date order moves.
fn move_date(tx: &Transaction, touched: &mut crate::rows::Touched, key: i64, taken_at: i64, source: DateSource) -> Result<()> {
    let found: Option<(i64, String, String, i64, i64)> = tx
        .prepare_cached("SELECT order_id, rel, text, root, taken_at FROM files WHERE key = ?")?
        .query_row([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .optional()?;
    if let Some((old_order, rel, text, root, old_taken)) = found {
        let folder = split_rel(&rel).1;
        touched.add(root, folder, old_taken);
        touched.add(root, folder, taken_at);
        unindex_words(tx, old_order)?;
        tx.prepare_cached("UPDATE files SET order_id = -order_id WHERE key = ?")?.execute([key])?;
        let order_id = next_order_id(tx, taken_at)?;
        tx.prepare_cached(
            "UPDATE files SET order_id = ?, taken_at = ?, date_source = ?, date_checked = 1 WHERE key = ?",
        )?
        .execute(params![order_id, taken_at, source_code(source), key])?;
        index_words(tx, order_id, &rel, &text)?;
    }
    Ok(())
}

fn retry_kinds(db: &Connection, endings: &[&str]) -> Result<usize> {
    let mut n = 0;
    for e in endings {
        n += db.execute(
            "UPDATE files SET state = ?1 WHERE state = ?2 AND kind = ?3 AND lower(name) LIKE '%.' || ?4",
            params![state_code(State::Ok), state_code(State::Failed), kind_code(Kind::Photo), e],
        )?;
    }
    Ok(n)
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
        let layout: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if layout > LAYOUT {
            return Err(OpenError::Newer);
        }
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -16000;
             PRAGMA busy_timeout = 5000;",
        )?;
        let mut lib = Library { db };
        if layout < LAYOUT {
            lib.upgrade(layout)?;
        }
        Ok(lib)
    }

    /// Makes the tables that are missing, all or none.
    fn upgrade(&mut self, from: i64) -> Result<()> {
        let tx = self.transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS roots (
                 id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, volume TEXT,
                 online INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE IF NOT EXISTS files (
                 key INTEGER PRIMARY KEY, order_id INTEGER NOT NULL UNIQUE,
                 root INTEGER NOT NULL, rel TEXT NOT NULL, name TEXT NOT NULL,
                 folder TEXT NOT NULL,
                 kind INTEGER NOT NULL, size INTEGER NOT NULL, modified INTEGER NOT NULL,
                 taken_at INTEGER NOT NULL, date_source INTEGER NOT NULL,
                 state INTEGER NOT NULL, text TEXT NOT NULL DEFAULT '',
                 date_checked INTEGER NOT NULL DEFAULT 0,
                 UNIQUE (root, rel));
             CREATE INDEX IF NOT EXISTS files_place ON files (root, folder, order_id);
             CREATE TABLE IF NOT EXISTS rows (
                 root INTEGER NOT NULL, folder TEXT NOT NULL, month INTEGER NOT NULL,
                 first INTEGER NOT NULL, last INTEGER NOT NULL,
                 photos INTEGER NOT NULL, videos INTEGER NOT NULL, documents INTEGER NOT NULL,
                 others INTEGER NOT NULL, size INTEGER NOT NULL, uncertain INTEGER NOT NULL,
                 PRIMARY KEY (root, folder, month));
             CREATE INDEX IF NOT EXISTS rows_newest ON rows (month, last);
             CREATE TABLE IF NOT EXISTS previews (
                 key INTEGER PRIMARY KEY, small BLOB, cover BLOB);
             -- Tells which photos have a preview without reading past the pictures themselves.
             CREATE INDEX IF NOT EXISTS previews_made ON previews (key) WHERE small IS NOT NULL;
             CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5 (
                 name, folder, text, content = '', contentless_delete = 1, prefix = '1 2 3',
                 tokenize = 'unicode61 remove_diacritics 2');",
        )?;
        tx.execute_batch(crate::people::TABLES)?;
        tx.execute_batch(crate::copies::TABLES)?;
        // RAW photos could not be read before layout 2.
        if from < 2 {
            retry_kinds(&tx, &["cr2", "nef", "arw", "dng"])?;
        }
        tx.pragma_update(None, "user_version", LAYOUT)?;
        tx.commit()
    }

    pub(crate) fn transaction(&mut self) -> Result<Transaction<'_>> {
        // Takes the write lock at once, so two writers wait for each other instead of failing.
        self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
    }

    /// Adds a folder, or returns the id it already has.
    pub fn add_root(&mut self, path: &Path, volume: Option<String>) -> Result<i64> {
        let path = path.to_string_lossy();
        let found: Option<i64> =
            self.db.query_row("SELECT id FROM roots WHERE path = ?", [&path], |r| r.get(0)).optional()?;
        if let Some(id) = found {
            return Ok(id);
        }
        // The same folder on the same drive, now under another letter or path: keep it, so its
        // files are not all added a second time.
        if let Some(v) = &volume {
            let name = Path::new(path.as_ref()).file_name().map(|n| n.to_owned());
            let moved = self.roots()?.into_iter().find(|r| {
                r.volume.as_deref() == Some(v.as_str()) && r.path.file_name().map(|n| n.to_owned()) == name && !r.path.is_dir()
            });
            if let Some(r) = moved {
                self.db.execute("UPDATE roots SET path = ? WHERE id = ?", params![path, r.id])?;
                return Ok(r.id);
            }
        }
        self.db.execute("INSERT INTO roots (path, volume) VALUES (?, ?)", params![path, volume])?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn roots(&self) -> Result<Vec<Root>> {
        self.db
            .prepare_cached("SELECT id, path, volume, online FROM roots ORDER BY id")?
            .query_map([], |r| {
                Ok(Root {
                    id: r.get(0)?,
                    path: PathBuf::from(r.get::<_, String>(1)?),
                    volume: r.get(2)?,
                    online: r.get(3)?,
                })
            })?
            .collect()
    }

    /// Marks a folder's drive as connected or not. `path` is where it is now, which can change
    /// when a drive gets another letter.
    pub fn set_root_online(&mut self, root: i64, online: bool, path: &Path) -> Result<()> {
        self.db.execute(
            "UPDATE roots SET online = ?, path = ? WHERE id = ?",
            params![online, path.to_string_lossy(), root],
        )?;
        Ok(())
    }

    /// Adds new files and updates known ones, in one transaction, so all of them are searchable
    /// at once. Returns each file's key, in the order given.
    pub fn upsert(&mut self, batch: &[Entry]) -> Result<Vec<i64>> {
        // The text index is written much faster in date order.
        let mut order: Vec<usize> = (0..batch.len()).collect();
        order.sort_by_key(|&i| batch[i].taken_at);
        let mut keys = vec![0; batch.len()];
        let mut touched = crate::rows::Touched::default();
        let tx = self.transaction()?;
        let mut faces_went = false;
        for i in order {
            let e = &batch[i];
            let (name, folder) = split_rel(&e.rel);
            let size = i64::try_from(e.size).unwrap_or(i64::MAX);
            let state = state_code(if e.cloud_only { State::CloudOnly } else { State::Ok });
            let old: Option<(i64, i64, i64, i64, i64)> = tx
                .prepare_cached(
                    "SELECT key, order_id, size, modified, taken_at FROM files WHERE root = ? AND rel = ?",
                )?
                .query_row(params![e.root, e.rel], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .optional()?;
            match old {
                Some((.., old_taken)) => {
                    touched.add(e.root, folder, old_taken);
                    touched.add(e.root, folder, e.taken_at);
                }
                None => touched.add_new(e.root, folder, e.taken_at, e.kind, size, e.date_source),
            }
            if let Some((key, old_order, old_size, old_modified, _)) = old {
                // An edited file needs new previews and another look for faces.
                if old_size != size || old_modified != e.modified {
                    if old_size != size {
                        faces_went |= crate::people::forget_file(&tx, key)?;
                    } else {
                        // Often only the time changed: the faces stay until the content is compared.
                        crate::people::look_again(&tx, key)?;
                    }
                    tx.prepare_cached("DELETE FROM previews WHERE key = ?")?.execute([key])?;
                }
                unindex_words(&tx, old_order)?;
                // The old order id is freed first, so a file whose date did not change keeps it.
                tx.prepare_cached("UPDATE files SET order_id = -order_id WHERE order_id = ?")?
                    .execute([old_order])?;
            }
            let order_id = next_order_id(&tx, e.taken_at)?;
            let fields = params![
                order_id, e.root, e.rel, name, kind_code(e.kind), size, e.modified,
                e.taken_at, source_code(e.date_source), state, e.text, folder
            ];
            keys[i] = match old {
                Some((key, ..)) => {
                    tx.prepare_cached(
                        "UPDATE files SET order_id = ?1, root = ?2, rel = ?3, name = ?4, kind = ?5,
                         size = ?6, modified = ?7, taken_at = ?8, date_source = ?9, state = ?10,
                         text = ?11, folder = ?12, date_checked = 0 WHERE key = ?13",
                    )?
                    .execute(rusqlite::params_from_iter(
                        fields.iter().copied().chain(std::iter::once(&key as &dyn rusqlite::ToSql)),
                    ))?;
                    key
                }
                None => {
                    tx.prepare_cached(
                        "INSERT INTO files (order_id, root, rel, name, kind, size, modified,
                         taken_at, date_source, state, text, folder)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    )?
                    .execute(fields)?;
                    tx.last_insert_rowid()
                }
            };
            index_words(&tx, order_id, &e.rel, &e.text)?;
        }
        if faces_went {
            crate::people::tidy(&tx)?;
        }
        touched.refresh(&tx)?;
        tx.commit()?;
        Ok(keys)
    }

    /// Every file already known in a folder: path inside it, then size, modified time and key.
    pub fn known(&self, root: i64) -> Result<HashMap<String, (u64, i64, i64)>> {
        self.db
            .prepare_cached("SELECT rel, size, modified, key FROM files WHERE root = ?")?
            .query_map([root], |r| {
                Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as u64, r.get(2)?, r.get(3)?)))
            })?
            .collect()
    }

    /// Removes files from the library and from search.
    pub fn remove_keys(&mut self, keys: &[i64]) -> Result<()> {
        let mut touched = crate::rows::Touched::default();
        let tx = self.transaction()?;
        let mut faces_went = false;
        for key in keys {
            let found: Option<(i64, i64, String, i64)> = tx
                .prepare_cached("SELECT order_id, root, folder, taken_at FROM files WHERE key = ?")?
                .query_row([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()?;
            if let Some((order, root, folder, taken_at)) = found {
                touched.add(root, &folder, taken_at);
                unindex_words(&tx, order)?;
                faces_went |= crate::people::forget_file(&tx, *key)?;
                tx.prepare_cached("DELETE FROM files WHERE key = ?")?.execute([key])?;
                tx.prepare_cached("DELETE FROM previews WHERE key = ?")?.execute([key])?;
            }
        }
        if faces_went {
            crate::people::tidy(&tx)?;
        }
        touched.refresh(&tx)?;
        tx.commit()
    }

    /// Gives a file a better date. Its key stays the same; its place in date order changes.
    pub fn set_date(&mut self, key: i64, taken_at: i64, source: DateSource) -> Result<()> {
        let mut touched = crate::rows::Touched::default();
        let tx = self.transaction()?;
        move_date(&tx, &mut touched, key, taken_at, source)?;
        touched.refresh(&tx)?;
        tx.commit()
    }

    /// Files whose date is only the file date and might be found inside: photos and videos
    /// not looked at yet, on connected drives.
    pub fn needs_date(&self, limit: usize) -> Result<Vec<FileRow>> {
        self.db
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 WHERE f.date_source != ?1 AND f.date_checked = 0 AND f.kind IN (?2, ?3)
                 AND f.state = ?4 AND r.online ORDER BY f.order_id DESC LIMIT ?5"
            ))?
            .query_map(
                params![source_code(DateSource::Inside), kind_code(Kind::Photo), kind_code(Kind::Video),
                        state_code(State::Ok), limit as i64],
                file_row,
            )?
            .collect()
    }

    /// Saves what was found inside files, in one transaction: a date where one was found,
    /// and a mark on every file so it is not looked at again.
    pub fn finish_dates(&mut self, found: &[(i64, Option<i64>)]) -> Result<()> {
        let mut touched = crate::rows::Touched::default();
        let tx = self.transaction()?;
        for (key, date) in found {
            if let Some(t) = date {
                move_date(&tx, &mut touched, *key, *t, DateSource::Inside)?;
            }
            tx.prepare_cached("UPDATE files SET date_checked = 1 WHERE key = ?")?.execute([key])?;
        }
        touched.refresh(&tx)?;
        tx.commit()
    }

    /// Saves made previews and marks photos that could not be read, in one transaction.
    pub fn put_previews(&mut self, small: &[(i64, Vec<u8>)], covers: &[(i64, Vec<u8>)], failed: &[i64]) -> Result<()> {
        let tx = self.transaction()?;
        for (key, bytes) in small {
            tx.prepare_cached(
                "INSERT INTO previews (key, small) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET small = excluded.small",
            )?
            .execute(params![key, bytes])?;
        }
        for (key, bytes) in covers {
            tx.prepare_cached(
                "INSERT INTO previews (key, cover) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET cover = excluded.cover",
            )?
            .execute(params![key, bytes])?;
        }
        for key in failed {
            tx.prepare_cached("UPDATE files SET state = ? WHERE key = ?")?
                .execute(params![state_code(State::Failed), key])?;
        }
        tx.commit()
    }

    /// Like `needs_preview`, but only in one folder of one added location and the folders inside it.
    pub fn needs_preview_in(&self, root: i64, folder: &str, limit: usize) -> Result<Vec<FileRow>> {
        self.db
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 LEFT JOIN previews p ON p.key = f.key
                 WHERE f.root = ?1 AND (f.folder = ?2 OR substr(f.folder, 1, length(?2) + 1) = ?2 || '/')
                 AND f.kind = ?3 AND f.state = ?4 AND r.online AND p.small IS NULL
                 ORDER BY f.order_id DESC LIMIT ?5"
            ))?
            .query_map(params![root, folder, kind_code(Kind::Photo), state_code(State::Ok), limit as i64], file_row)?
            .collect()
    }

    /// Photos on connected drives that are not only in the cloud: all of them, those with a
    /// preview, and those that could not be read.
    pub fn photo_counts(&self) -> Result<(u64, u64, u64)> {
        self.db.query_row(
            "SELECT count(*),
                    (SELECT count(*) FROM previews p INDEXED BY previews_made CROSS JOIN files f ON f.key = p.key
                     JOIN roots r ON r.id = f.root
                     WHERE p.small IS NOT NULL AND f.kind = ?1 AND f.state != ?3 AND r.online),
                    total(f.state = ?2)
             FROM files f JOIN roots r ON r.id = f.root
             WHERE f.kind = ?1 AND f.state != ?3 AND r.online",
            params![kind_code(Kind::Photo), state_code(State::Failed), state_code(State::CloudOnly)],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64, r.get::<_, f64>(2)? as u64)),
        )
    }

    /// Lets photos with these name endings that could not be read be tried again. Returns how many.
    pub fn retry_kinds(&mut self, endings: &[&str]) -> Result<usize> {
        retry_kinds(&self.db, endings)
    }

    pub fn set_state(&mut self, key: i64, state: State) -> Result<()> {
        self.db.execute("UPDATE files SET state = ? WHERE key = ?", params![state_code(state), key])?;
        Ok(())
    }

    /// Files whose name, folder or inside text has words starting with every word typed.
    /// Newest first.
    pub fn search(&self, text: &str, kind: KindFilter, limit: usize) -> Result<Vec<FileRow>> {
        let query = to_query(text);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        self.db
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM words w
                 JOIN files f ON f.order_id = w.rowid JOIN roots r ON r.id = f.root
                 WHERE words MATCH ?1 AND (?2 < 0 OR f.kind = ?2)
                 ORDER BY w.rowid DESC LIMIT ?3"
            ))?
            .query_map(params![query, kind_filter(kind), limit as i64], file_row)?
            .collect()
    }

    /// Files taken from `from` up to but not including `to`. Newest first.
    pub fn between(&self, from: i64, to: i64, kind: KindFilter, limit: usize) -> Result<Vec<FileRow>> {
        self.db
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 WHERE f.order_id >= ?1 AND f.order_id < ?2 AND (?3 < 0 OR f.kind = ?3)
                 ORDER BY f.order_id DESC LIMIT ?4"
            ))?
            .query_map(params![first_id(from), first_id(to), kind_filter(kind), limit as i64], file_row)?
            .collect()
    }

    pub fn get(&self, key: i64) -> Result<Option<FileRow>> {
        self.db
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root WHERE f.key = ?"
            ))?
            .query_row([key], file_row)
            .optional()
    }

    /// Where the file is on disk now.
    pub fn full_path(&self, row: &FileRow) -> Result<PathBuf> {
        let root: String =
            self.db.query_row("SELECT path FROM roots WHERE id = ?", [row.root], |r| r.get(0))?;
        Ok(row.rel.split('/').fold(PathBuf::from(root), |path, part| path.join(part)))
    }

    pub fn put_preview(&mut self, key: i64, small: &[u8]) -> Result<()> {
        self.db
            .prepare_cached(
                "INSERT INTO previews (key, small) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET small = excluded.small",
            )?
            .execute(params![key, small])?;
        Ok(())
    }

    pub fn put_cover(&mut self, key: i64, cover: &[u8]) -> Result<()> {
        self.db
            .prepare_cached(
                "INSERT INTO previews (key, cover) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET cover = excluded.cover",
            )?
            .execute(params![key, cover])?;
        Ok(())
    }

    pub fn preview(&self, key: i64) -> Result<Option<Vec<u8>>> {
        self.db
            .prepare_cached("SELECT small FROM previews WHERE key = ?")?
            .query_row([key], |r| r.get(0))
            .optional()
            .map(Option::flatten)
    }

    pub fn cover(&self, key: i64) -> Result<Option<Vec<u8>>> {
        self.db
            .prepare_cached("SELECT cover FROM previews WHERE key = ?")?
            .query_row([key], |r| r.get(0))
            .optional()
            .map(Option::flatten)
    }

    /// Photos that still need a small preview, newest first. Skips files that could not be
    /// read, files only in the cloud and files on drives that are not connected.
    pub fn needs_preview(&self, limit: usize) -> Result<Vec<FileRow>> {
        self.db
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
                 WHERE f.kind = ?1 AND f.state = ?2 AND r.online
                 AND NOT EXISTS (SELECT 1 FROM previews p INDEXED BY previews_made WHERE p.key = f.key AND p.small IS NOT NULL)
                 ORDER BY f.order_id DESC LIMIT ?3"
            ))?
            .query_map(params![kind_code(Kind::Photo), state_code(State::Ok), limit as i64], file_row)?
            .collect()
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.db
    }

    /// How many closed rows the library has.
    pub fn row_count(&self) -> Result<usize> {
        self.db.query_row("SELECT count(*) FROM rows", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }

    pub fn count(&self) -> Result<u64> {
        self.db.query_row("SELECT count(*) FROM files", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
    }
}
