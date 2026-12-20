//! Drives are recognised by their own identity, so an external drive that comes back under
//! another letter or path is still the same drive.

use std::path::{Path, PathBuf};

/// The identity of the drive holding `path`, or `None` if the path does not exist.
pub fn volume_id(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    imp::volume_id(path)
}

/// Whether a file is kept in the cloud and not stored on this PC. Opening it would start a
/// download, so the scanner lists it by name and never opens it.
pub fn is_cloud_only(meta: &std::fs::Metadata) -> bool {
    imp::is_cloud_only(meta)
}

/// Where a folder went when its drive came back under another letter or path: the candidate
/// on the same drive whose last folder name matches. A whole drive has no folder name, so
/// its identity alone decides.
pub fn find_moved_root(volume: &str, old: &Path, candidates: &[PathBuf]) -> Option<PathBuf> {
    let name = old.file_name();
    candidates
        .iter()
        .find(|c| (name.is_none() || c.file_name() == name) && volume_id(c).as_deref() == Some(volume))
        .cloned()
}

/// The same folder on each of `mounts`, for a folder on a removable drive: the part of the
/// path inside the drive is kept, the drive's letter or mount place is swapped. Folders on
/// the system drive give nothing, since they do not move.
pub fn moved_places(old: &Path, mounts: &[PathBuf]) -> Vec<PathBuf> {
    use std::path::Component;
    let parts: Vec<Component> = old.components().collect();
    let word = |i: usize| parts.get(i).and_then(|c| c.as_os_str().to_str());
    let skip = match (parts.first(), word(1), word(2)) {
        (Some(Component::Prefix(_)), _, _) => 2,
        (Some(Component::RootDir), Some("Volumes"), _) => 3,
        (Some(Component::RootDir), Some("mnt"), _) => 3,
        (Some(Component::RootDir), Some("media"), _) => 4,
        (Some(Component::RootDir), Some("run"), Some("media")) => 5,
        _ => return Vec::new(),
    };
    if parts.len() < skip {
        return Vec::new();
    }
    let inside: PathBuf = parts[skip..].iter().collect();
    mounts.iter().map(|m| if inside.as_os_str().is_empty() { m.clone() } else { m.join(&inside) }).collect()
}

/// The places removable drives are found right now: drive letters on Windows, /Volumes on a
/// Mac, /media, /run/media and /mnt on Linux.
pub fn mount_places() -> Vec<PathBuf> {
    if cfg!(windows) {
        return (b'A'..=b'Z').map(|l| PathBuf::from(format!("{}:\\", l as char))).filter(|p| p.exists()).collect();
    }
    let list = |dir: &str| -> Vec<PathBuf> {
        std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
    };
    let mut found = list("/Volumes");
    found.extend(list("/mnt"));
    for base in ["/media", "/run/media"] {
        for user in list(base) {
            found.extend(list(&user.to_string_lossy()));
        }
    }
    found
}

/// Where a folder on drive `volume` is now, if its drive is connected under another letter
/// or path.
pub fn relocate(volume: &str, old: &Path) -> Option<PathBuf> {
    find_moved_root(volume, old, &moved_places(old, &mount_places()))
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    fn statfs(path: &Path) -> Option<libc::statfs> {
        let c = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statfs = unsafe { std::mem::zeroed() };
        (unsafe { libc::statfs(c.as_ptr(), &mut s) } == 0).then_some(s)
    }

    /// The volume UUID, which stays the same however the drive is connected.
    fn uuid(mount: &[libc::c_char]) -> Option<String> {
        const ATTR_VOL_INFO: u32 = 0x8000_0000;
        const ATTR_VOL_UUID: u32 = 0x0004_0000;
        let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
        list.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        list.volattr = ATTR_VOL_INFO | ATTR_VOL_UUID;
        // A length, then the 16-byte UUID.
        let mut buf = [0u8; 4 + 16];
        let ok = unsafe {
            libc::getattrlist(mount.as_ptr(), &mut list as *mut _ as *mut _, buf.as_mut_ptr() as *mut _, buf.len(), 0)
        } == 0;
        let id = &buf[4..];
        (ok && id.iter().any(|b| *b != 0)).then(|| id.iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn volume_id(path: &Path) -> Option<String> {
        let s = statfs(path)?;
        uuid(&s.f_mntonname).or_else(|| {
            // fsid_t is two 32-bit numbers whose field is not public in libc.
            let fsid: [i32; 2] = unsafe { std::mem::transmute(s.f_fsid) };
            Some(format!("fsid-{:x}-{:x}", fsid[0], fsid[1]))
        })
    }

    pub fn is_cloud_only(meta: &std::fs::Metadata) -> bool {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        meta.st_flags() & SF_DATALESS != 0
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::path::Path;

    /// The filesystem UUID from /dev/disk/by-uuid, matched by device number.
    fn uuid(dev: u64) -> Option<String> {
        std::fs::read_dir("/dev/disk/by-uuid").ok()?.flatten().find_map(|link| {
            let meta = std::fs::metadata(link.path()).ok()?;
            (meta.file_type().is_block_device() && meta.rdev() == dev)
                .then(|| link.file_name().to_string_lossy().into_owned())
        })
    }

    pub fn volume_id(path: &Path) -> Option<String> {
        let dev = std::fs::metadata(path).ok()?.dev();
        uuid(dev).or_else(|| {
            let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
            let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
            (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| format!("fsid-{:x}", s.f_fsid))
        })
    }

    pub fn is_cloud_only(_: &std::fs::Metadata) -> bool {
        false
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};

    pub fn volume_id(path: &Path) -> Option<String> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut root = [0u16; 1024];
        if unsafe { GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
            return None;
        }
        let mut serial = 0u32;
        let ok = unsafe {
            GetVolumeInformationW(root.as_ptr(), std::ptr::null_mut(), 0, &mut serial, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0)
        } != 0;
        ok.then(|| format!("{serial:08X}"))
    }

    pub fn is_cloud_only(meta: &std::fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x0000_1000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
        meta.file_attributes() & (OFFLINE | RECALL_ON_DATA_ACCESS) != 0
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    use std::path::Path;
    pub fn volume_id(_: &Path) -> Option<String> {
        None
    }
    pub fn is_cloud_only(_: &std::fs::Metadata) -> bool {
        false
    }
}
