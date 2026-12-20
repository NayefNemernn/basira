use mf_core::library::{KindFilter, Library};
use mf_core::worker::{Order, Progress, Step, Worker};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};
use tempfile::TempDir;

const PASSWORD: &str = "test pass";

/// 100 photos in "a" (taken 2024) and 100 in "b" (taken 2010), so "b" would normally go last.
fn tree() -> (TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Archive");
    let one = d.path().join("one.jpg");
    image::RgbImage::from_fn(2000, 1500, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])).save(&one).unwrap();
    for (folder, year_secs) in [("a", 1_704_067_200u64), ("b", 1_262_304_000)] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        for i in 0..100 {
            let p = root.join(folder).join(format!("photo {folder} {i}.jpg"));
            std::fs::copy(&one, &p).unwrap();
            let when = SystemTime::UNIX_EPOCH + Duration::from_secs(year_secs + i * 60);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(when).unwrap();
        }
    }
    let db = d.path().join("lib.db");
    drop(Library::create(&db, PASSWORD).unwrap());
    (d, root, db)
}
fn wait_for(w: &Worker, what: &str, done: impl Fn(&Progress) -> bool) -> Progress {
    let start = Instant::now();
    loop {
        let p = w.progress();
        if done(&p) { return p; }
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {p:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn finished(p: &Progress) -> bool { p.step == Step::Idle && p.total_photos == 200 && p.previewed == 200 }
fn unpreviewed(lib: &Library, folder: &str) -> usize {
    lib.needs_preview(1000).unwrap().iter().filter(|r| r.rel.starts_with(&format!("{folder}/"))).count()
}

#[test]
fn scan_reaches_the_end() {
    let (_d, root, db) = tree();
    let w = Worker::start(db.clone(), PASSWORD.into());
    w.send(Order::AddRoot(root.clone()));
    let p = wait_for(&w, "the end", finished);
    assert_eq!((p.listed, p.failed), (200, 0));
    assert!(p.changed > 0);
    assert_eq!(p.roots.len(), 1);
    assert!((p.checked_share(None) - 1.0).abs() < 1e-6);
    let lib = Library::open(&db, PASSWORD).unwrap();
    assert_eq!(lib.needs_preview(10).unwrap().len(), 0);
    let row = &mf_core::rows::library_rows(&lib, 0, 1).unwrap()[0];
    assert!(lib.cover(row.cover_key.unwrap()).unwrap().is_some(), "each row's cover is made");
    w.send(Order::Stop);
}
#[test]
fn pause_stops_progress() {
    let (_d, root, db) = tree();
    let w = Worker::start(db, PASSWORD.into());
    w.send(Order::AddRoot(root));
    wait_for(&w, "previews to start", |p| p.step == Step::Previews && p.previewed > 0);
    w.send(Order::Pause);
    let paused = wait_for(&w, "the pause", |p| p.paused);
    assert!(paused.previewed < 200, "finished before the pause could be seen");
    std::thread::sleep(Duration::from_millis(300)); // work already handed out ends
    let before = w.progress().previewed;
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(w.progress().previewed, before);
    w.send(Order::Resume);
    wait_for(&w, "the end after resuming", finished);
}
#[test]
fn folder_first_goes_first() {
    let (_d, root, db) = tree();
    let w = Worker::start(db.clone(), PASSWORD.into());
    w.send(Order::AddRoot(root));
    let p = wait_for(&w, "previews to start", |p| p.step == Step::Previews && p.previewed > 0);
    w.send(Order::FolderFirst(p.roots[0].id, "b".into()));
    let lib = Library::open(&db, PASSWORD).unwrap();
    let start = Instant::now();
    while unpreviewed(&lib, "b") > 0 {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(unpreviewed(&lib, "a") > 20, "a was not left waiting");
    wait_for(&w, "the end", finished);
}
#[test]
fn results_are_searchable_during_the_scan() {
    let (_d, root, db) = tree();
    let w = Worker::start(db.clone(), PASSWORD.into());
    w.send(Order::AddRoot(root));
    wait_for(&w, "previews", |p| p.step == Step::Previews);
    let lib = Library::open(&db, PASSWORD).unwrap();
    assert_eq!(lib.search("photo b", KindFilter::All, 500).unwrap().len(), 100);
    assert!(w.progress().step != Step::Idle, "searched while the scan was still running");
    wait_for(&w, "the end", finished);
}
#[test]
fn worker_threads_are_low_priority() {
    let (_d, root, db) = tree();
    let w = Worker::start(db, PASSWORD.into());
    w.send(Order::AddRoot(root));
    let p = wait_for(&w, "the end", finished);
    assert!(p.low_priority);
}
#[test]
fn missing_drive_is_reported_not_emptied() {
    let (d, root, db) = tree();
    let w = Worker::start(db.clone(), PASSWORD.into());
    w.send(Order::AddRoot(root.clone()));
    wait_for(&w, "the end", finished);
    std::fs::rename(&root, d.path().join("unplugged")).unwrap();
    let changed = w.progress().changed;
    w.send(Order::Rescan);
    let p = wait_for(&w, "the rescan", |p| p.step == Step::Idle && p.changed > changed);
    assert!(!p.roots[0].online);
    assert_eq!(Library::open(&db, PASSWORD).unwrap().count().unwrap(), 200);
}

#[test]
fn a_drive_that_comes_back_is_noticed() {
    let (d, root, db) = tree();
    let w = Worker::start_checking_every(db.clone(), PASSWORD.into(), Duration::from_millis(200));
    w.send(Order::AddRoot(root.clone()));
    wait_for(&w, "the end", finished);
    let away = d.path().join("away");
    std::fs::rename(&root, &away).unwrap();
    wait_for(&w, "the drive to go", |p| p.roots.first().is_some_and(|r| !r.online));
    std::fs::rename(&away, &root).unwrap();
    wait_for(&w, "the drive to come back", |p| p.roots.first().is_some_and(|r| r.online) && finished(p));
    let lib = Library::open(&db, PASSWORD).unwrap();
    assert_eq!(lib.count().unwrap(), 200);
    assert_eq!(lib.needs_preview(10).unwrap().len(), 0, "previews were kept, not made again");
}
