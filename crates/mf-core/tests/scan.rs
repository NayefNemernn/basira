use mf_core::library::{Kind, KindFilter, Library};
use mf_core::scan::{kind_of, list, ListReport};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::TempDir;

struct Setup { _d: TempDir, root: PathBuf, lib: Library, id: i64 }

fn setup(files: &[&str]) -> Setup {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Archive");
    std::fs::create_dir(&root).unwrap();
    for f in files { write(&root, f, b"x"); }
    let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    let id = lib.add_root(&root, None).unwrap();
    Setup { _d: d, root, lib, id }
}
fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}
fn run(s: &mut Setup) -> ListReport {
    list(&mut s.lib, s.id, &AtomicBool::new(false), &|_| {}).unwrap()
}
fn all_names(lib: &Library) -> Vec<String> {
    let mut n: Vec<String> = lib.between(-100_000_000_000, 300_000_000_000, KindFilter::All, 1_000_000).unwrap().into_iter().map(|r| r.rel).collect();
    n.sort();
    n
}

#[test]
fn kinds_by_extension() {
    assert_eq!(kind_of("A.JPG"), Kind::Photo);
    assert_eq!(kind_of("raw.CR3"), Kind::Photo);
    assert_eq!(kind_of("clip.M2TS"), Kind::Video);
    assert_eq!(kind_of("orders.docx"), Kind::Document);
    assert_eq!(kind_of("backup.zip"), Kind::Other);
    assert_eq!(kind_of("NOEXT"), Kind::Other);
}
#[test]
fn lists_every_file_with_kind() {
    let mut s = setup(&["a.jpg", "2019/b.PNG", "2019/x/y/c.heic", "2019/clip.mp4", "orders.pdf", "old.zip"]);
    let r = run(&mut s);
    assert_eq!((r.seen, r.added, r.offline), (6, 6, false));
    assert_eq!(s.lib.search("clip", KindFilter::All, 9).unwrap()[0].kind, Kind::Video);
    assert_eq!(s.lib.between(-1, i64::MAX / 2, KindFilter::Only(Kind::Photo), 99).unwrap().len(), 3);
    assert_eq!(all_names(&s.lib), ["2019/b.PNG", "2019/clip.mp4", "2019/x/y/c.heic", "a.jpg", "old.zip", "orders.pdf"]);
}
#[test]
fn rescan_unchanged_changes_nothing() {
    let mut s = setup(&["a.jpg", "b/c.jpg"]);
    run(&mut s);
    let r = run(&mut s);
    assert_eq!((r.seen, r.added, r.changed, r.removed), (2, 0, 0, 0));
}
#[test]
fn changed_and_deleted_are_noticed() {
    let mut s = setup(&["a.jpg", "b.jpg", "c.jpg"]);
    run(&mut s);
    write(&s.root, "a.jpg", b"longer now");
    std::fs::remove_file(s.root.join("b.jpg")).unwrap();
    let r = run(&mut s);
    assert_eq!((r.seen, r.added, r.changed, r.removed), (2, 0, 1, 1));
    assert_eq!(all_names(&s.lib), ["a.jpg", "c.jpg"]);
    assert_eq!(s.lib.search("a", KindFilter::All, 1).unwrap()[0].size, 10);
}
#[test]
fn missing_root_is_offline_not_deleted() {
    let mut s = setup(&["a.jpg", "b.jpg"]);
    run(&mut s);
    std::fs::rename(&s.root, s.root.with_file_name("Gone")).unwrap();
    let r = run(&mut s);
    assert!(r.offline);
    assert_eq!(r.removed, 0);
    assert_eq!(s.lib.count().unwrap(), 2);
    assert!(!s.lib.roots().unwrap()[0].online);
    std::fs::rename(s.root.with_file_name("Gone"), &s.root).unwrap();
    let r = run(&mut s);
    assert!(!r.offline && s.lib.roots().unwrap()[0].online);
}
#[cfg(unix)]
#[test]
fn unreadable_folder_is_counted_and_skipped() {
    use std::os::unix::fs::PermissionsExt;
    let mut s = setup(&["a.jpg", "locked/b.jpg", "open/c.jpg"]);
    let locked = s.root.join("locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let r = run(&mut s);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if r.unreadable == 0 { return; } // running as root: everything is readable
    assert_eq!((r.unreadable, r.seen), (1, 2));
    assert_eq!(all_names(&s.lib), ["a.jpg", "open/c.jpg"]);
}
#[cfg(unix)]
#[test]
fn links_are_not_followed_twice() {
    let mut s = setup(&["a/x.jpg", "b/y.jpg"]);
    std::os::unix::fs::symlink("..", s.root.join("a").join("up")).unwrap();
    std::os::unix::fs::symlink(s.root.join("b").join("y.jpg"), s.root.join("a").join("y link.jpg")).unwrap();
    let r = run(&mut s);
    assert_eq!(r.seen, 2);
    assert_eq!(all_names(&s.lib), ["a/x.jpg", "b/y.jpg"]);
}
#[test]
fn deep_and_wide_trees() {
    let deep: String = (0..30).map(|i| format!("d{i}/")).collect::<String>() + "bottom.jpg";
    let mut s = setup(&[&deep]);
    for i in 0..20_000 { std::fs::write(s.root.join(format!("wide_{i}.jpg")), b"").unwrap(); }
    let r = run(&mut s);
    assert_eq!((r.seen, r.added), (20_001, 20_001));
    assert_eq!(s.lib.search("bottom", KindFilter::All, 1).unwrap()[0].rel, deep);
}
#[test]
fn stop_ends_early_and_resumes() {
    let mut s = setup(&[]);
    for i in 0..5_000 { std::fs::write(s.root.join(format!("f_{i}.jpg")), b"").unwrap(); }
    let stop = AtomicBool::new(false);
    let first = list(&mut s.lib, s.id, &stop, &|n| if n >= 1_000 { stop.store(true, Ordering::Relaxed) }).unwrap();
    assert!(first.added >= 1_000 && first.added < 5_000, "{}", first.added);
    assert_eq!(first.removed, 0, "a stopped list removes nothing");
    let second = run(&mut s);
    assert_eq!((second.seen, second.added + first.added, second.removed), (5_000, 5_000, 0));
    assert_eq!(s.lib.count().unwrap(), 5_000);
}
#[test]
fn arabic_and_odd_names() {
    let mut s = setup(&["تخريج الضباط/صورة 1.jpg", "😀.png", "NOEXT", "IMG_20190614_103000.jpg"]);
    let r = run(&mut s);
    assert_eq!(r.seen, 4);
    assert_eq!(s.lib.search("الضباط", KindFilter::All, 9).unwrap()[0].name, "صورة 1.jpg");
    assert_eq!(s.lib.search("noext", KindFilter::All, 9).unwrap().len(), 1);
    let dated = &s.lib.search("IMG", KindFilter::All, 1).unwrap()[0];
    assert_eq!((dated.taken_at, dated.date_source), (1_560_508_200, mf_core::library::DateSource::Name));
}

#[test]
fn drive_pulled_mid_folder_removes_nothing() {
    let mut names: Vec<String> = (0..2500).map(|i| format!("a/{i}.jpg")).collect();
    names.push("deleted earlier.jpg".into());
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut s = setup(&refs);
    assert_eq!(run(&mut s).added, 2501);
    // A file that really is gone, but the drive is pulled before the listing ends:
    // nothing can be trusted, so nothing is removed this time.
    std::fs::remove_file(s.root.join(names.pop().unwrap())).unwrap();
    // Every file changes, so the second listing writes a group partway through the folder.
    for n in &names {
        write(&s.root, n, b"changed and longer");
    }
    let root = s.root.clone();
    let moved = root.with_extension("pulled");
    let pulled = std::cell::Cell::new(false);
    let report = list(&mut s.lib, s.id, &AtomicBool::new(false), &|_| {
        if !pulled.replace(true) {
            std::fs::rename(&root, &moved).unwrap();
        }
    })
    .unwrap();
    std::fs::rename(&moved, &root).unwrap();
    assert!(pulled.get());
    assert_eq!(report.removed, 0);
    assert_eq!(all_names(&s.lib).len(), 2501, "nothing is removed while the drive is away");
    assert!(report.offline, "the drive is reported offline");
}

#[test]
fn content_hash_sees_the_ends_and_the_size() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("f");
    let hash = |bytes: &[u8]| { std::fs::write(&p, bytes).unwrap(); mf_core::scan::content_hash(&p).unwrap() };
    let mut big = vec![7u8; 300_000];
    let first = hash(&big);
    assert_eq!(first, hash(&big));
    big[10] = 8;
    assert_ne!(first, hash(&big));
    big[10] = 7;
    *big.last_mut().unwrap() = 8;
    assert_ne!(first, hash(&big));
    assert_ne!(hash(&[7; 100]), hash(&[7; 101]));
    hash(&[]);
    assert!(mf_core::scan::content_hash(&d.path().join("none")).is_err());
}
