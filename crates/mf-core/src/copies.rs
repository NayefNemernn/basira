//! Copies chosen files into one new folder. Originals are only read; nothing is ever
//! overwritten. The library remembers each made folder, so the scan does not take its copies
//! for new photos, and forgotten copies can be found later.

use crate::chosen::Chosen;
use crate::clean::Cleaning;
use crate::library::{FileRow, Library};
use rusqlite::{params, Result};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Files are read and written in pieces of this size, so memory stays small and Stop is quick.
pub const PIECE: usize = 1 << 20;
/// The folder's name when what is copied has no name.
pub const UNTITLED: &str = "Basira files";
/// The longest file name most systems allow, in bytes.
const LONGEST: usize = 255;

pub(crate) const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS made_folders (
        id INTEGER PRIMARY KEY, path TEXT NOT NULL, made_at INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS made_files (
        folder INTEGER NOT NULL, rel TEXT NOT NULL, source INTEGER NOT NULL,
        size INTEGER NOT NULL, modified INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS made_files_folder ON made_files (folder);";

#[derive(Clone, Debug, PartialEq)]
pub struct CopyDone {
    pub folder: PathBuf,
    pub copied: usize,
    /// Files that could not be read or changed while being copied.
    pub failed: usize,
    /// Photos left out because their place details could not be removed.
    pub left_out: usize,
    pub stopped: bool,
}

#[derive(Debug)]
pub enum CopyError {
    NotEnoughSpace { needs: u64, free: u64 },
    /// The folder could not be made or written. Holds the system's words, never a path.
    CannotWrite(String),
    Library(rusqlite::Error),
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::NotEnoughSpace { needs, free } => {
                write!(f, "Not enough free space: {} MB needed, {} MB free", needs.div_ceil(1_000_000), free / 1_000_000)
            }
            Self::CannotWrite(why) => write!(f, "The folder could not be written: {why}"),
            Self::Library(e) => write!(f, "The library could not be read: {e}"),
        }
    }
}

impl From<rusqlite::Error> for CopyError {
    fn from(e: rusqlite::Error) -> Self {
        CopyError::Library(e)
    }
}

/// A folder Basira made.
#[derive(Clone, Debug, PartialEq)]
pub struct MadeFolder {
    pub id: i64,
    pub path: PathBuf,
    /// Unix seconds.
    pub made_at: i64,
    pub files: usize,
    pub bytes: u64,
}

fn is_reserved(stem: &str) -> bool {
    let s = stem.to_ascii_uppercase();
    matches!(s.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((s.starts_with("COM") || s.starts_with("LPT")) && s.len() == 4 && matches!(s.as_bytes()[3], b'1'..=b'9'))
}

/// `stem` and `ending` together, with `stem` cut on a letter so that the whole fits.
fn fit(stem: &str, ending: &str) -> String {
    let room = LONGEST.saturating_sub(ending.len());
    let mut cut = stem.len().min(room);
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{ending}", stem[..cut].trim_end_matches([' ', '.']))
}

/// The name and its ending (".jpg"), if it has a short one.
fn split_ending(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 12 => (&name[..at], &name[at..]),
        _ => (name, ""),
    }
}

/// A name that every system accepts: no `< > : " / \ | ? *` or control characters, no
/// trailing dot or space, not a name Windows keeps for itself, at most 255 bytes with its
/// ending kept.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']);
    if cleaned.is_empty() {
        return "_".into();
    }
    let (stem, ending) = split_ending(cleaned);
    let stem = if is_reserved(stem) { format!("_{stem}") } else { stem.to_string() };
    fit(&stem, ending)
}

/// `name`, or `name (2)`, `name (3)` and so on: the first that `free` accepts.
fn numbered(name: &str, mut free: impl FnMut(&str) -> bool) -> String {
    if free(name) {
        return name.to_string();
    }
    let (stem, ending) = split_ending(name);
    (2..)
        .map(|n| fit(stem, &format!(" ({n}){ending}")))
        .find(|candidate| free(candidate))
        .unwrap_or_default()
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn seconds(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// Makes the new folder: the title, or with " (2)" when that is taken. Never uses one that exists.
fn make_folder(inside: &Path, title: &str) -> std::io::Result<PathBuf> {
    let name = if title.trim().is_empty() { UNTITLED.to_string() } else { safe_name(title) };
    let mut error = None;
    let made = numbered(&name, |candidate| match std::fs::create_dir(inside.join(candidate)) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => {
            error = Some(e);
            true
        }
    });
    match error {
        Some(e) => Err(e),
        None => Ok(inside.join(made)),
    }
}

/// How one file's copy ended.
enum One {
    Copied(u64),
    Failed,
    Stopped,
}

/// Copies one file to `to` through `to.part`. Gives up if the original changes meanwhile;
/// leaves no `.part` file behind in any case.
fn copy_one(from: &Path, to: &Path, stop: &AtomicBool, done_bytes: &mut u64, progress: &mut dyn FnMut(u64)) -> One {
    let mut part_name = to.file_name().unwrap_or_default().to_os_string();
    part_name.push(".part");
    let part = to.with_file_name(part_name);
    let result = (|| -> std::io::Result<One> {
        let mut src = std::fs::File::open(from)?;
        let before = src.metadata()?;
        let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
        let mut buf = vec![0u8; PIECE];
        let mut written = 0u64;
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(One::Stopped);
            }
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])?;
            written += n as u64;
            *done_bytes += n as u64;
            progress(*done_bytes);
        }
        let after = std::fs::metadata(from)?;
        if written != before.len() || after.len() != before.len() || after.modified().ok() != before.modified().ok() {
            return Ok(One::Failed);
        }
        if let Ok(t) = before.modified() {
            dst.set_modified(t)?;
        }
        dst.sync_all()?;
        drop(dst);
        // The folder is new and the name checked, but nothing may ever be replaced.
        if to.exists() {
            return Ok(One::Failed);
        }
        std::fs::rename(&part, to)?;
        Ok(One::Copied(written))
    })();
    let one = result.unwrap_or(One::Failed);
    if !matches!(one, One::Copied(_)) {
        let _ = std::fs::remove_file(&part);
    }
    one
}

/// Writes cleaned bytes to `to` through `to.part`, with the original's modified time.
fn write_one(from: &Path, data: &[u8], to: &Path, done_bytes: &mut u64) -> One {
    let mut part_name = to.file_name().unwrap_or_default().to_os_string();
    part_name.push(".part");
    let part = to.with_file_name(part_name);
    let result = (|| -> std::io::Result<()> {
        let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
        dst.write_all(data)?;
        if let Ok(t) = std::fs::metadata(from).and_then(|m| m.modified()) {
            dst.set_modified(t)?;
        }
        dst.sync_all()?;
        drop(dst);
        if to.exists() {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(&part, to)
    })();
    match result {
        Ok(()) => {
            *done_bytes += data.len() as u64;
            One::Copied(data.len() as u64)
        }
        Err(_) => {
            let _ = std::fs::remove_file(&part);
            One::Failed
        }
    }
}

/// Copies the chosen files into one new folder inside `inside`. `progress` gets the files
/// copied and bytes written so far. `clean` removes place and camera details from photos.
pub fn copy_to_folder(
    lib: &mut Library,
    chosen: &Chosen,
    inside: &Path,
    clean: bool,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(usize, u64),
) -> std::result::Result<CopyDone, CopyError> {
    let free = free_space(inside).ok_or_else(|| CopyError::CannotWrite("the folder cannot be reached".into()))?;
    if chosen.bytes > free {
        return Err(CopyError::NotEnoughSpace { needs: chosen.bytes, free });
    }
    let folder = make_folder(inside, &chosen.title).map_err(|e| CopyError::CannotWrite(e.kind().to_string()))?;
    // Remembered before the first copy, so a scan meanwhile already leaves it alone.
    lib.connection().execute(
        "INSERT INTO made_folders (path, made_at) VALUES (?, ?)",
        params![folder.to_string_lossy(), now()],
    )?;
    let id = lib.connection().last_insert_rowid();
    let mut done = CopyDone { folder: folder.clone(), copied: 0, failed: 0, left_out: 0, stopped: false };
    let mut used: HashSet<String> = HashSet::new();
    let mut made: Vec<(String, &FileRow, u64, i64)> = Vec::new();
    let mut bytes = 0u64;
    for file in &chosen.files {
        if stop.load(Ordering::Relaxed) {
            done.stopped = true;
            break;
        }
        let Ok(from) = lib.full_path(file) else {
            done.failed += 1;
            continue;
        };
        // Photos whose details must go are cleaned in memory; a RAW or TIFF becomes a JPEG.
        let mut cleaned = None;
        if clean && file.kind == crate::library::Kind::Photo {
            match crate::clean::cleaning(file) {
                Cleaning::Cannot => {
                    done.left_out += 1;
                    continue;
                }
                Cleaning::Can => match crate::clean::clean_file(file, &from) {
                    Some(c) => cleaned = Some(c),
                    None if from.is_file() => {
                        done.left_out += 1;
                        continue;
                    }
                    None => {
                        done.failed += 1;
                        continue;
                    }
                },
                Cleaning::AsItIs => {}
            }
        }
        let mut wanted = safe_name(&file.name);
        if let Some((_, Some(ending))) = &cleaned {
            wanted = safe_name(&format!("{}.{ending}", split_ending(&wanted).0));
        }
        // Names are compared without case, as Windows and macOS do.
        let name = numbered(&wanted, |n| !used.contains(&n.to_lowercase()) && !folder.join(n).exists());
        used.insert(name.to_lowercase());
        let to = folder.join(&name);
        let copied = done.copied;
        let one = match &cleaned {
            Some((data, _)) => write_one(&from, data, &to, &mut bytes),
            None => copy_one(&from, &to, stop, &mut bytes, &mut |b| progress(copied, b)),
        };
        match one {
            One::Copied(size) => {
                done.copied += 1;
                made.push((name, file, size, seconds(std::fs::metadata(&to).and_then(|m| m.modified()))));
                progress(done.copied, bytes);
            }
            One::Failed => done.failed += 1,
            One::Stopped => {
                done.stopped = true;
                break;
            }
        }
    }
    let tx = lib.transaction()?;
    for (rel, file, size, modified) in &made {
        tx.prepare_cached("INSERT INTO made_files (folder, rel, source, size, modified) VALUES (?, ?, ?, ?, ?)")?
            .execute(params![id, rel, file.key, *size as i64, modified])?;
    }
    // A folder left empty is taken away again: only Basira made it.
    if made.is_empty() && std::fs::remove_dir(&folder).is_ok() {
        tx.execute("DELETE FROM made_folders WHERE id = ?", [id])?;
    }
    tx.commit()?;
    Ok(done)
}

/// Every folder Basira made, newest first, with how many files it holds and their size.
pub fn made_folders(lib: &Library) -> Result<Vec<MadeFolder>> {
    lib.connection()
        .prepare_cached(
            "SELECT d.id, d.path, d.made_at, count(f.rel), total(f.size) FROM made_folders d
             LEFT JOIN made_files f ON f.folder = d.id GROUP BY d.id ORDER BY d.made_at DESC, d.id DESC",
        )?
        .query_map([], |r| {
            Ok(MadeFolder {
                id: r.get(0)?,
                path: PathBuf::from(r.get::<_, String>(1)?),
                made_at: r.get(2)?,
                files: r.get::<_, i64>(3)? as usize,
                bytes: r.get::<_, f64>(4)? as u64,
            })
        })?
        .collect()
}

/// The paths of the made folders, for the scan to leave out.
pub(crate) fn made_paths(lib: &Library) -> Result<HashSet<PathBuf>> {
    lib.connection()
        .prepare_cached("SELECT path FROM made_folders")?
        .query_map([], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?
        .collect()
}

/// Free bytes on the drive holding `dir`, or `None` if it cannot be told.
pub fn free_space(dir: &Path) -> Option<u64> {
    if !dir.exists() {
        return None;
    }
    imp::free_space(dir)
}

#[cfg(unix)]
mod imp {
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn free_space(dir: &Path) -> Option<u64> {
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        #[allow(clippy::unnecessary_cast)]
        (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    pub fn free_space(dir: &Path) -> Option<u64> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(free)
    }
}
