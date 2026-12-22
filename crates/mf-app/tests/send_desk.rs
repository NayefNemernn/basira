//! The send desk: counts what will be sent and copies it into a folder, off the display thread.
use mf_app::send_desk::{SendAnswer, SendAsk, SendDesk, Summary};
use mf_core::chosen::What;
use mf_core::copies::CopyDone;
use mf_core::library::Library;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const PASSWORD: &str = "test pass";

struct Place { _dir: tempfile::TempDir, db: PathBuf, root: PathBuf, out: PathBuf }

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}
fn place(files: &[(&str, &[u8])]) -> Place {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Archive");
    std::fs::create_dir(&root).unwrap();
    for (rel, bytes) in files { write(&root, rel, bytes); }
    let db = dir.path().join("lib.db");
    let mut lib = Library::create(&db, PASSWORD).unwrap();
    let id = lib.add_root(&root, None).unwrap();
    mf_core::scan::list(&mut lib, id, &AtomicBool::new(false), &|_| {}).unwrap();
    let out = dir.path().join("USB");
    std::fs::create_dir(&out).unwrap();
    Place { _dir: dir, db, root, out }
}
fn desk(p: &Place) -> SendDesk { SendDesk::start(p.db.clone(), PASSWORD.into()) }
/// Every answer to question `id` until `last` accepts one; all of them, in order.
fn until(desk: &SendDesk, id: u64, last: impl Fn(&SendAnswer) -> bool) -> Vec<SendAnswer> {
    let start = Instant::now();
    let mut got = Vec::new();
    loop {
        for (n, a) in desk.answers() {
            if n == id {
                let end = last(&a);
                got.push(a);
                if end { return got; }
            }
        }
        assert!(start.elapsed().as_secs() < 30, "no answer: {got:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn summary(desk: &SendDesk, what: What) -> Summary {
    let id = desk.ask(SendAsk::Look(what));
    match until(desk, id, |a| matches!(a, SendAnswer::Ready(_) | SendAnswer::Failed(_))).pop() {
        Some(SendAnswer::Ready(s)) => s,
        other => panic!("{other:?}"),
    }
}
fn copied(answers: &[SendAnswer]) -> CopyDone {
    match answers.last() {
        Some(SendAnswer::Copied(d)) => d.clone(),
        other => panic!("{other:?}"),
    }
}
fn no_part_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |d| d.flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")))
}

#[test]
fn look_counts_everything() {
    let p = place(&[("Trip/a.jpg", b"aa"), ("Trip/b.heic", b"bbb"), ("Trip/c.mp4", b"cccc"), ("Trip/d.pdf", b"d"), ("Trip/day 2/e.jpg", b"e")]);
    let d = desk(&p);
    let s = summary(&d, What::Folder { root: 1, rel: "Trip".into() });
    assert_eq!((s.title.as_str(), s.files, s.bytes, s.away, s.cloud), ("Trip", 5, 11, 0, 0));
    assert_eq!((s.as_they_are, s.cannot_clean), (2, 1), "video and document; the HEIC");
    // An event offers its whole folder when that holds more.
    let lib = Library::open(&p.db, PASSWORD).unwrap();
    let row = mf_core::rows::library_rows(&lib, 0, 10).unwrap().into_iter().find(|r| r.folder == "Trip").unwrap();
    let s = summary(&d, What::Event(row));
    assert_eq!(s.files, 4);
    let offer = s.folder.unwrap();
    assert_eq!((offer.title.as_str(), offer.files), ("Trip", 5));
    assert_eq!(offer.what, What::Folder { root: 1, rel: "Trip".into() });
}

#[test]
fn folder_copy_reports_progress_and_end() {
    let p = place(&[("a.jpg", b"a"), ("b.jpg", b"b"), ("c.jpg", b"c")]);
    let d = desk(&p);
    let id = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    let answers = until(&d, id, |a| matches!(a, SendAnswer::Copied(_) | SendAnswer::Failed(_)));
    assert!(answers.iter().any(|a| matches!(a, SendAnswer::Copying { all: 3, .. })), "{answers:?}");
    let done = copied(&answers);
    assert_eq!((done.copied, done.failed, done.stopped), (3, 0, false));
    assert_eq!(done.folder, p.out.join("Archive"));
    // Not enough space is said in words, and nothing is made.
    let id = d.ask(SendAsk::Folder { what: What::Files(vec![]), inside: p.out.join("nowhere"), clean: false });
    assert!(matches!(until(&d, id, |a| matches!(a, SendAnswer::Copied(_) | SendAnswer::Failed(_))).pop(), Some(SendAnswer::Failed(_))));
}

fn big_place() -> Place {
    let big = vec![1u8; 8 << 20];
    let files: Vec<(String, &[u8])> = (0..30).map(|i| (format!("film {i:02}.mov"), big.as_slice())).collect();
    place(&files.iter().map(|(n, b)| (n.as_str(), *b)).collect::<Vec<_>>())
}

#[test]
fn stop_ends_a_copy() {
    let p = big_place();
    let d = desk(&p);
    let id = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    until(&d, id, |a| matches!(a, SendAnswer::Copying { done, .. } if *done >= 1));
    d.ask(SendAsk::Stop);
    let done = copied(&until(&d, id, |a| matches!(a, SendAnswer::Copied(_) | SendAnswer::Failed(_))));
    assert!(done.stopped);
    assert!(done.copied < 30);
    assert!(no_part_files(&done.folder));
    let _ = &p.root;
}

#[test]
fn lock_ends_a_copy() {
    let p = big_place();
    let d = desk(&p);
    let id = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    until(&d, id, |a| matches!(a, SendAnswer::Copying { done, .. } if *done >= 1));
    // Locking drops the desk.
    let ended = d.ended();
    drop(d);
    let start = Instant::now();
    while !ended.load(std::sync::atomic::Ordering::Relaxed) {
        assert!(start.elapsed() < Duration::from_secs(5), "the copy did not stop");
        std::thread::sleep(Duration::from_millis(5));
    }
    let folder = p.out.join("Archive");
    let count = std::fs::read_dir(&folder).map_or(0, |d| d.count());
    assert!(count < 30, "{count}");
    assert!(no_part_files(&folder));
}
