use mf_core::drives::{find_moved_root, is_cloud_only, volume_id};

#[test]
fn same_volume_same_id() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let id = volume_id(a.path());
    assert!(id.as_deref().is_some_and(|s| !s.is_empty()), "{id:?}");
    assert_eq!(id, volume_id(b.path()));
}
#[test]
fn id_is_stable() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(volume_id(d.path()), volume_id(d.path()));
    assert_eq!(volume_id(&d.path().join("not yet made")), None);
}
#[test]
fn normal_files_are_not_cloud_only() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.jpg");
    std::fs::write(&p, b"x").unwrap();
    assert!(!is_cloud_only(&std::fs::metadata(&p).unwrap()));
}
#[test]
fn moved_root_is_found() {
    let d = tempfile::tempdir().unwrap();
    let (old, new, other) = (d.path().join("A").join("Archive"), d.path().join("B").join("Archive"), d.path().join("C").join("Photos"));
    for p in [&new, &other] { std::fs::create_dir_all(p).unwrap(); }
    let vol = volume_id(d.path()).unwrap();
    assert_eq!(find_moved_root(&vol, &old, &[other.clone(), new.clone()]), Some(new.clone()));
    assert_eq!(find_moved_root(&vol, &old, &[other]), None);
    assert_eq!(find_moved_root("another drive", &old, &[new]), None);
}

#[cfg(unix)]
#[test]
fn moved_places_keep_the_path_inside_the_drive() {
    use mf_core::drives::moved_places;
    use std::path::{Path, PathBuf};
    let mounts = [PathBuf::from("/Volumes/USB 2"), PathBuf::from("/Volumes/Other")];
    assert_eq!(
        moved_places(Path::new("/Volumes/USB/Photos/2019"), &mounts),
        [PathBuf::from("/Volumes/USB 2/Photos/2019"), PathBuf::from("/Volumes/Other/Photos/2019")]
    );
    assert_eq!(moved_places(Path::new("/Volumes/USB"), &mounts), mounts, "a whole drive");
    let mounts = [PathBuf::from("/media/sam/DRIVE")];
    assert_eq!(moved_places(Path::new("/run/media/sam/OLD/Photos"), &mounts), [PathBuf::from("/media/sam/DRIVE/Photos")]);
    assert!(moved_places(Path::new("/home/sam/Pictures"), &mounts).is_empty(), "folders on the system drive do not move");
}
#[test]
fn a_whole_drive_is_found_by_its_identity() {
    let d = tempfile::tempdir().unwrap();
    let vol = volume_id(d.path()).unwrap();
    // A whole drive has no folder name to compare, so its identity alone decides.
    assert_eq!(find_moved_root(&vol, std::path::Path::new("/"), &[d.path().to_path_buf()]), Some(d.path().to_path_buf()));
}
