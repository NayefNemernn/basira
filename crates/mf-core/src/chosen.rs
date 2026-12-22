//! Turns "this person", "this event", "this folder" or "these files" into the list of files
//! to send or copy.

use crate::library::{file_row, FileRow, KindFilter, Library, State, ROW_COLUMNS};
use crate::rows::{row_files, ClosedRow};
use rusqlite::{params, Result};
use std::collections::HashSet;

/// What the user wants to send.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// These files, by key.
    Files(Vec<i64>),
    Person(i64),
    Event(ClosedRow),
    /// A folder inside an added location, with the folders inside it. Empty `rel` is the whole location.
    Folder { root: i64, rel: String },
    /// Everything this name search finds, not only what fits on the screen.
    Search { text: String, kind: KindFilter },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    /// The name of the person, event or folder. Empty for files, searches and unnamed people.
    pub title: String,
    /// Files that can be opened now, newest first, each once.
    pub files: Vec<FileRow>,
    /// Files on drives that are not connected.
    pub away: usize,
    /// Files kept only in the cloud.
    pub cloud: usize,
    /// The size of `files` together.
    pub bytes: u64,
}

/// The first text after every text that starts with `prefix + "/"`: the same with `0`, the
/// character after `/`. So a range of `folder` finds a folder's subfolders, and only them.
fn folder_range(rel: &str) -> (String, String) {
    (format!("{rel}/"), format!("{rel}0"))
}

fn folder_files(lib: &Library, root: i64, rel: &str) -> Result<Vec<FileRow>> {
    if rel.is_empty() {
        return lib
            .connection()
            .prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root WHERE f.root = ?1 ORDER BY f.order_id DESC"
            ))?
            .query_map([root], file_row)?
            .collect();
    }
    let (lo, hi) = folder_range(rel);
    lib.connection()
        .prepare_cached(&format!(
            "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
             WHERE f.root = ?1 AND (f.folder = ?2 OR (f.folder >= ?3 AND f.folder < ?4))
             ORDER BY f.order_id DESC"
        ))?
        .query_map(params![root, rel, lo, hi], file_row)?
        .collect()
}

fn folder_title(lib: &Library, root: i64, rel: &str) -> Result<String> {
    if let Some(name) = rel.rsplit('/').next().filter(|n| !n.is_empty()) {
        return Ok(name.to_string());
    }
    let root = lib.roots()?.into_iter().find(|r| r.id == root);
    Ok(root.and_then(|r| r.path.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default())
}

/// The files of `what`, with how many were left out and why.
pub fn resolve(lib: &Library, what: &What) -> Result<Chosen> {
    let (title, found) = match what {
        What::Files(keys) => {
            let mut rows = Vec::with_capacity(keys.len());
            for key in keys {
                if let Some(row) = lib.get(*key)? {
                    rows.push(row);
                }
            }
            // Newest first, as everywhere else: the date, then the key for files of one second.
            rows.sort_by(|a, b| b.taken_at.cmp(&a.taken_at).then(b.key.cmp(&a.key)));
            (String::new(), rows)
        }
        What::Person(id) => {
            let name = lib.person(*id)?.map(|p| p.name).unwrap_or_default();
            (name, lib.person_files(*id)?)
        }
        What::Event(row) => (row.title.clone(), row_files(lib, row, 0, usize::MAX >> 1)?),
        What::Folder { root, rel } => (folder_title(lib, *root, rel)?, folder_files(lib, *root, rel)?),
        What::Search { text, kind } => (String::new(), lib.search(text, *kind, usize::MAX >> 1)?),
    };
    let mut chosen = Chosen { title, ..Chosen::default() };
    let mut seen = HashSet::new();
    for f in found {
        if !seen.insert(f.key) {
            continue;
        }
        match f.state {
            State::Offline => chosen.away += 1,
            State::CloudOnly => chosen.cloud += 1,
            // A photo whose preview failed may still be copied: the copy itself says if it cannot.
            State::Ok | State::Failed => {
                chosen.bytes += f.size;
                chosen.files.push(f);
            }
        }
    }
    Ok(chosen)
}
