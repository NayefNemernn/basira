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
use crate::library::{DateSource, Entry, Library, Root};
use rusqlite::Result;
use std::path::{Path, PathBuf};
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
/// Where an added folder is right now: its own path when its drive is there, the new path
/// when its drive came back under another letter or path, or `None` when it is away.
pub fn root_here(info: &Root) -> Option<PathBuf> {
    let same_drive = |path: &Path| match &info.volume {
        Some(v) => volume_id(path).as_deref() == Some(v.as_str()),
        None => true,
    };
    if info.path.is_dir() && same_drive(&info.path) {
        return Some(info.path.clone());
    }
    crate::drives::relocate(info.volume.as_deref()?, &info.path)
}

pub fn list(lib: &mut Library, root: i64, stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<ListReport> {
    let mut report = ListReport::default();
    let Some(mut info) = lib.roots()?.into_iter().find(|r| r.id == root) else {
        return Ok(report);
    };
    let Some(path) = root_here(&info) else {
        lib.set_root_online(root, false, &info.path)?;
        report.offline = true;
        return Ok(report);
    };
    if !info.online || path != info.path {
        lib.set_root_online(root, true, &path)?;
        info.path = path;
    }
    let present = |path: &Path| {
        path.is_dir() && match &info.volume {
            Some(v) => volume_id(path).as_deref() == Some(v.as_str()),
            None => true,
        }
    };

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
        // A read error inside a folder usually means the drive went away: stop reading the
        // folder and keep what is known in it, rather than taking the rest for deleted.
        let give_up = |unread: &mut Vec<String>, report: &mut ListReport| {
            report.unreadable += 1;
            unread.push(prefix.clone());
        };
        for entry in entries {
            if stop.load(Ordering::Relaxed) {
                stopped = true;
                break 'walk;
            }
            let Ok(entry) = entry else {
                give_up(&mut unread, &mut report);
                break;
            };
            // The entry's own type: a link is a link, never what it points to.
            let Ok(kind) = entry.file_type() else {
                give_up(&mut unread, &mut report);
                break;
            };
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
            let meta = match entry.metadata() {
                Ok(m) => m,
                // A file deleted while listing is simply not there, as long as its folder is.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && dir.is_dir() => continue,
                Err(_) => {
                    give_up(&mut unread, &mut report);
                    break;
                }
            };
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
    // Removing is only safe when the drive is still here, and is the same drive.
    if !present(&info.path) {
        lib.set_root_online(root, false, &info.path)?;
        report.offline = true;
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
