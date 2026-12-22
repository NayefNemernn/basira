//! Copies in one new folder, remembered so they are not taken for new photos.
use mf_core::chosen::{resolve, Chosen, What};
use mf_core::copies::{copy_to_folder, made_folders, safe_name, CopyDone, CopyError};
use mf_core::library::Library;
use mf_core::scan::list;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::TempDir;

const PASSWORD: &str = "test pass";

struct Setup { d: TempDir, root: PathBuf, lib: Library, out: PathBuf }

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}
/// A library of these files, and an empty folder to copy into.
fn setup(files: &[(&str, &[u8])]) -> Setup {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Archive");
    std::fs::create_dir(&root).unwrap();
    for (rel, bytes) in files { write(&root, rel, bytes); }
    let mut lib = Library::create(&d.path().join("lib.db"), PASSWORD).unwrap();
    let id = lib.add_root(&root, None).unwrap();
    list(&mut lib, id, &AtomicBool::new(false), &|_| {}).unwrap();
    let out = d.path().join("USB");
    std::fs::create_dir(&out).unwrap();
    Setup { d, root, lib, out }
}
fn everything(s: &Setup, title: &str) -> Chosen {
    let mut c = resolve(&s.lib, &What::Folder { root: 1, rel: String::new() }).unwrap();
    c.title = title.into();
    c
}
fn copy(s: &mut Setup, c: &Chosen) -> CopyDone {
    copy_to_folder(&mut s.lib, c, &s.out, false, &AtomicBool::new(false), &mut |_, _| {}).unwrap()
}
fn names_in(dir: &Path) -> Vec<String> {
    let mut n: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    n.sort();
    n
}

#[test]
fn two_files_with_one_name_are_both_kept() {
    let mut s = setup(&[("x/a.jpg", b"first"), ("y/a.jpg", b"second"), ("z/A.JPG", b"third")]);
    let c = everything(&s, "Trip");
    let done = copy(&mut s, &c);
    assert_eq!((done.copied, done.failed, done.stopped), (3, 0, false));
    assert_eq!(done.folder, s.out.join("Trip"));
    assert_eq!(names_in(&done.folder).len(), 3);
    let mut contents: Vec<Vec<u8>> = names_in(&done.folder).iter().map(|n| std::fs::read(done.folder.join(n)).unwrap()).collect();
    contents.sort();
    assert_eq!(contents, [b"first".to_vec(), b"second".to_vec(), b"third".to_vec()]);
    assert!(names_in(&done.folder).iter().any(|n| n == "a (2).jpg"), "{:?}", names_in(&done.folder));
}

#[test]
fn an_existing_folder_is_never_used() {
    let mut s = setup(&[("a.jpg", b"new")]);
    write(&s.out, "Khaled/a.jpg", b"old");
    let c = everything(&s, "Khaled");
    let done = copy(&mut s, &c);
    assert_eq!(done.folder, s.out.join("Khaled (2)"));
    assert_eq!(std::fs::read(s.out.join("Khaled/a.jpg")).unwrap(), b"old");
    assert_eq!(std::fs::read(done.folder.join("a.jpg")).unwrap(), b"new");
    let c = everything(&s, "");
    let untitled = copy(&mut s, &c);
    assert_eq!(untitled.folder, s.out.join("Basira files"));
}

#[test]
fn originals_are_untouched() {
    let mut s = setup(&[("a.jpg", b"picture"), ("b/c.mp4", b"film")]);
    let before: Vec<_> = ["a.jpg", "b/c.mp4"].iter().map(|r| {
        let p = s.root.join(r);
        (std::fs::read(&p).unwrap(), std::fs::metadata(&p).unwrap().modified().unwrap())
    }).collect();
    let c = everything(&s, "Copy");
    let done = copy(&mut s, &c);
    let after: Vec<_> = ["a.jpg", "b/c.mp4"].iter().map(|r| {
        let p = s.root.join(r);
        (std::fs::read(&p).unwrap(), std::fs::metadata(&p).unwrap().modified().unwrap())
    }).collect();
    assert_eq!(before, after);
    // The copies keep the modified time of the originals.
    let copy_time = std::fs::metadata(done.folder.join("a.jpg")).unwrap().modified().unwrap();
    assert_eq!(copy_time, before[0].1);
}

#[test]
fn safe_names() {
    assert_eq!(safe_name("a:b?.jpg"), "a_b_.jpg");
    assert_eq!(safe_name("CON.jpg"), "_CON.jpg");
    assert_eq!(safe_name("con"), "_con");
    assert_eq!(safe_name("LPT1.txt"), "_LPT1.txt");
    assert_eq!(safe_name("x. "), "x");
    assert_eq!(safe_name("a/b\\c|d*e<f>g\"h"), "a_b_c_d_e_f_g_h");
    assert_eq!(safe_name("..."), "_");
    assert_eq!(safe_name(""), "_");
    let long = format!("{}.jpg", "ب".repeat(300));
    let safe = safe_name(&long);
    assert!(safe.len() <= 255, "{}", safe.len());
    assert!(safe.ends_with(".jpg"));
    assert!(safe.starts_with("ببب"));
}

#[test]
fn a_missing_file_costs_only_itself() {
    let mut s = setup(&[("a.jpg", b"a"), ("b.jpg", b"b"), ("c.jpg", b"c")]);
    let c = everything(&s, "Set");
    std::fs::remove_file(s.root.join("b.jpg")).unwrap();
    let done = copy(&mut s, &c);
    assert_eq!((done.copied, done.failed), (2, 1));
    assert_eq!(names_in(&done.folder), ["a.jpg", "c.jpg"]);
}

#[test]
fn stopping_leaves_no_half_file() {
    let big = vec![7u8; 5 << 20];
    let mut s = setup(&[("big.mov", &big), ("small.jpg", b"s")]);
    let c = everything(&s, "Stop");
    let stop = AtomicBool::new(false);
    let mut calls = 0;
    let done = copy_to_folder(&mut s.lib, &c, &s.out, false, &stop, &mut |_, _| {
        calls += 1;
        // Stopped while the big file is half written.
        if calls == 2 { stop.store(true, Ordering::Relaxed); }
    }).unwrap();
    assert!(done.stopped);
    // A folder left empty is taken away again.
    let left = if done.folder.exists() { names_in(&done.folder) } else { Vec::new() };
    assert!(left.iter().all(|n| !n.ends_with(".part")), "{left:?}");
    assert!(left.iter().all(|n| n != "big.mov"), "{left:?}");
}

#[test]
fn made_folder_is_not_scanned() {
    let mut s = setup(&[("a.jpg", b"a"), ("b.jpg", b"b")]);
    // Copies made inside an added folder.
    s.out = s.root.clone();
    let c = everything(&s, "Copies");
    let done = copy(&mut s, &c);
    assert_eq!(done.folder, s.root.join("Copies"));
    let report = list(&mut s.lib, 1, &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!((report.added, s.lib.count().unwrap()), (0, 2), "the copies are not new photos");
    let made = made_folders(&s.lib).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].path.clone(), made[0].files, made[0].bytes), (done.folder.clone(), 2, 2));
    assert!(made[0].made_at > 1_700_000_000);
}

#[test]
fn too_little_space_copies_nothing() {
    let mut s = setup(&[("a.jpg", b"a")]);
    let mut c = everything(&s, "Huge");
    c.bytes = u64::MAX / 2;
    let got = copy_to_folder(&mut s.lib, &c, &s.out, false, &AtomicBool::new(false), &mut |_, _| {});
    assert!(matches!(got, Err(CopyError::NotEnoughSpace { needs, free }) if needs == u64::MAX / 2 && free < needs));
    assert!(names_in(&s.out).is_empty());
    assert!(made_folders(&s.lib).unwrap().is_empty());
}

#[test]
fn library_of_plan_3_is_upgraded() {
    let s = setup(&[("a.jpg", b"a")]);
    let path = s.d.path().join("lib.db");
    let mut lib = s.lib;
    let face = mf_core::helper::FoundFace {
        face: mf_core::engine::Face { x: 0.1, y: 0.2, w: 0.3, h: 0.4, points: [[0.0; 2]; 5], score: 0.9 },
        print: [3; 128],
    };
    let f = lib.put_faces(1, None, &[face]).unwrap();
    let person = lib.edit(&mf_core::people::Edit::NewPerson(f)).unwrap().unwrap();
    lib.edit(&mf_core::people::Edit::Name(person, "Khaled".into())).unwrap();
    drop(lib);
    // Back to how Plan 3 left it: layout 3, no copies.
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "key", PASSWORD).unwrap();
    db.execute_batch("DROP TABLE made_files; DROP TABLE made_folders; PRAGMA user_version = 3;").unwrap();
    drop(db);
    let lib = Library::open(&path, PASSWORD).unwrap();
    assert_eq!(lib.person(person).unwrap().unwrap().name, "Khaled");
    assert_eq!(lib.count().unwrap(), 1);
    assert!(made_folders(&lib).unwrap().is_empty());
    drop(lib);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "key", PASSWORD).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 4);
}

#[test]
fn a_name_of_the_longest_length_is_copied() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Archive");
    std::fs::create_dir(&root).unwrap();
    // 250 bytes before ".jpg": the safe name is 254 bytes, near every system's limit.
    let long = format!("{}.jpg", "a".repeat(250));
    std::fs::write(root.join(&long), b"x").unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), PASSWORD).unwrap();
    let id = lib.add_root(&root, None).unwrap();
    list(&mut lib, id, &AtomicBool::new(false), &|_| {}).unwrap();
    let mut c = resolve(&lib, &What::Folder { root: id, rel: String::new() }).unwrap();
    c.title = "Long".into();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let done = copy_to_folder(&mut lib, &c, &out, false, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!((done.copied, done.failed), (1, 0));
    assert!(done.folder.join(&long).is_file());
}
