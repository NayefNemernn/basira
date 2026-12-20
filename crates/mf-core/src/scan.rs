//! Finding files in the folders the user added.

use crate::library::Kind;

/// What kind of file a name is, from its extension. Case does not matter.
pub fn kind_of(name: &str) -> Kind {
    let ext = match name.rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => return Kind::Other,
    };
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "cr2"
        | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "raf" => Kind::Photo,
        "mp4" | "mov" | "m4v" | "avi" | "mkv" | "wmv" | "mts" | "m2ts" | "3gp" | "webm" => Kind::Video,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt"
        | "rtf" => Kind::Document,
        _ => Kind::Other,
    }
}

use crate::dates::date_in_name;
use crate::drives::{is_cloud_only, volume_id};
use crate::library::{DateSource, Entry, Library};
use rusqlite::Result;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Files are written to the index in groups this big. Each group is searchable at once.
const BATCH: usize = 1_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListReport {
    pub seen: u64,
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
    /// Folders that could not be read, and names that cannot be stored.
    pub unreadable: u64,
    /// The folder or its drive was not there, so nothing was changed.
    pub offline: bool,
}

fn seconds(t: std::io::Result<std::time::SystemTime>) -> i64 {
    match t.map(|t| t.duration_since(std::time::UNIX_EPOCH)) {
        Ok(Ok(d)) => d.as_secs() as i64,
        Ok(Err(before)) => -(before.duration().as_secs() as i64),
        Err(_) => 0,
    }
}

/// Lists one added folder: new files are added, changed ones updated and deleted ones
/// removed. Reads only folder entries and file details, never file contents, and never
/// follows links. `progress` gets the number of files seen after each group is written.
/// When `stop` is set it ends after the current group and removes nothing.
pub fn list(lib: &mut Library, root: i64, stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<ListReport> {
    let mut report = ListReport::default();
    let Some(info) = lib.roots()?.into_iter().find(|r| r.id == root) else {
        return Ok(report);
    };
    let here = info.path.is_dir() && match &info.volume {
        Some(v) => volume_id(&info.path).as_deref() == Some(v.as_str()),
        None => true,
    };
    if !here {
        lib.set_root_online(root, false, &info.path)?;
        report.offline = true;
        return Ok(report);
    }
    if !info.online {
        lib.set_root_online(root, true, &info.path)?;
    }

    // What is left in `known` at the end was not found, so it was deleted.
    let mut known = lib.known(root)?;
    // Folders that could not be read: their known files are kept, not removed.
    let mut unread: Vec<String> = Vec::new();
    let mut batch: Vec<Entry> = Vec::with_capacity(BATCH);
    let mut folders: Vec<(PathBuf, String)> = vec![(info.path.clone(), String::new())];
    let mut stopped = false;

    let flush = |lib: &mut Library, batch: &mut Vec<Entry>, report: &ListReport| -> Result<()> {
        if !batch.is_empty() {
            lib.upsert(batch)?;
            batch.clear();
            progress(report.seen);
        }
        Ok(())
    };

    'walk: while let Some((dir, prefix)) = folders.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => {
                report.unreadable += 1;
                unread.push(prefix);
                continue;
            }
        };
        for entry in entries {
            if stop.load(Ordering::Relaxed) {
                stopped = true;
                break 'walk;
            }
            let Ok(entry) = entry else { continue };
            // The entry's own type: a link is a link, never what it points to.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                report.unreadable += 1;
                continue;
            };
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            if kind.is_dir() {
                folders.push((entry.path(), rel));
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            // A file deleted while listing is simply not there.
            let Ok(meta) = entry.metadata() else { continue };
            report.seen += 1;
            let (size, modified) = (meta.len(), seconds(meta.modified()));
            match known.remove(&rel) {
                Some((s, m, _)) if s == size && m == modified => continue,
                Some(_) => report.changed += 1,
                None => report.added += 1,
            }
            let (taken_at, date_source) = match date_in_name(&name) {
                Some(t) => (t, DateSource::Name),
                None => (modified, DateSource::File),
            };
            batch.push(Entry {
                root,
                kind: kind_of(&name),
                rel,
                size,
                modified,
                taken_at,
                date_source,
                cloud_only: is_cloud_only(&meta),
                text: String::new(),
            });
            if batch.len() >= BATCH {
                flush(lib, &mut batch, &report)?;
            }
        }
    }
    flush(lib, &mut batch, &report)?;
    if stopped {
        return Ok(report);
    }

    let inside_unread = |rel: &str| {
        unread.iter().any(|p| p.is_empty() || (rel.starts_with(p.as_str()) && rel.as_bytes().get(p.len()) == Some(&b'/')))
    };
    let gone: Vec<i64> = known.iter().filter(|(rel, _)| !inside_unread(rel)).map(|(_, (_, _, key))| *key).collect();
    report.removed = gone.len() as u64;
    for part in gone.chunks(BATCH) {
        lib.remove_keys(part)?;
    }
    Ok(report)
}
