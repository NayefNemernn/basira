//! The app's few settings, kept in the system's folder for app settings. They hold no names or
//! paths of the user's own files: the added folders are kept in the encrypted library.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where the encrypted library and its previews are kept.
    pub index_dir: PathBuf,
    /// Short movements when opening rows and photos.
    pub motion: bool,
    /// The user allowed sending to phones. Until then the network part never starts.
    pub send_to_phones: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { index_dir: config_dir().join("Library"), motion: true, send_to_phones: false }
    }
}

/// The folder for this app's settings and, unless the user chose another, its library.
/// `MF_CONFIG_DIR` replaces it, so that tests never touch the real one.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MF_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    data_dir()
}

/// The system's place for app data: Application Support on macOS, AppData on Windows and
/// ~/.local/share on Linux.
fn data_dir() -> PathBuf {
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home)
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local").join("share"))
    };
    app_folder(&base)
}

/// This app's own folder inside `base`. The app was first called Media Finder: a computer that
/// already has that folder, and no Basira folder, keeps using it, so its library is still found.
pub fn app_folder(base: &Path) -> PathBuf {
    let new = base.join("Basira");
    let old = base.join("Media Finder");
    if !new.exists() && old.is_dir() { old } else { new }
}

impl Settings {
    fn file() -> PathBuf {
        config_dir().join("settings.json")
    }

    /// The saved settings. A missing or damaged file gives the defaults.
    pub fn load() -> Settings {
        std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let file = Self::file();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Written beside it first, so a crash never leaves half a file.
        let new = file.with_extension("json.new");
        std::fs::write(&new, text)?;
        std::fs::rename(new, file)
    }

    /// The library file inside the index folder.
    pub fn library_file(&self) -> PathBuf {
        self.index_dir.join("library.db")
    }
}

/// Free bytes on the drive holding `dir`, or `None` if it cannot be told.
pub fn free_space(dir: &Path) -> Option<u64> {
    if !dir.exists() {
        return None;
    }
    imp::free_space(dir)
}

/// The warning shown when the index folder's drive is nearly full, or `None`.
pub fn space_warning(dir: &Path) -> Option<String> {
    // The folder may not exist yet: look at the nearest one that does.
    let existing = dir.ancestors().find(|d| d.exists())?;
    let free = free_space(existing)?;
    const TWO_GB: u64 = 2 * 1024 * 1024 * 1024;
    (free < TWO_GB).then(|| {
        let gb = free as f64 / (1024.0 * 1024.0 * 1024.0);
        format!("Only {gb:.1} GB free here. Previews need about 15 KB per photo.")
    })
}

#[cfg(unix)]
mod imp {
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn free_space(dir: &Path) -> Option<u64> {
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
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
