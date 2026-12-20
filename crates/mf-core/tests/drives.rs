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
