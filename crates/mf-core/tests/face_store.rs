//! The face index kept in the encrypted library.
use mf_core::engine::Face;
use mf_core::face_store::FaceStore;
use mf_core::helper::FoundFace;
use mf_core::library::{DateSource, Entry, Kind, Library};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn print(seed: u64) -> [i8; 128] {
    let mut s = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mf_core::faces::pack(&std::array::from_fn(|_| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    })).unwrap()
}
/// A library with `n` faces, 1,000 to a photo. Face `ids[i]` has print `i`.
fn library(dir: &Path, n: u64) -> (Library, Vec<i64>) {
    let mut lib = Library::create(&dir.join("lib.db"), "pass word").unwrap();
    lib.add_root(dir, None).unwrap();
    let files: Vec<Entry> = (0..n.div_ceil(1_000) as i64).map(|i| Entry {
        root: 1, rel: format!("{i}.jpg"), kind: Kind::Photo, size: 1, modified: 1, taken_at: i,
        date_source: DateSource::Inside, cloud_only: false, text: String::new(),
    }).collect();
    let keys = lib.upsert(&files).unwrap();
    let mut ids = Vec::new();
    for (k, from) in keys.iter().zip((0..n).step_by(1_000)) {
        let faces: Vec<FoundFace> = (from..(from + 1_000).min(n)).map(|s| FoundFace {
            face: Face { x: 0.0, y: 0.0, w: 0.1, h: 0.1, points: [[0.0; 2]; 5], score: 0.9 }, print: print(s),
        }).collect();
        ids.extend(lib.put_faces(*k, None, &faces).unwrap());
    }
    (lib, ids)
}
fn found(store: &FaceStore, seed: u64) -> i64 { store.near(&print(seed), 1, 1, 0.9).first().map_or(-1, |h| h.face as i64) }

#[test]
fn store_survives_a_restart() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(d.path(), 30_000);
    let store = FaceStore::load(&lib).unwrap();
    assert!(store.organise_if_needed(&mut lib).unwrap());
    assert!(!store.organise_if_needed(&mut lib).unwrap(), "only when there is something to sort");
    let again = FaceStore::load(&lib).unwrap();
    assert_eq!((again.len(), again.unsorted()), (30_000, 0));
    for s in (0..30_000).step_by(601) {
        assert_eq!((found(&store, s), found(&again, s)), (ids[s as usize], ids[s as usize]));
        assert_eq!(store.near(&print(s), 20, 1, -1.0), again.near(&print(s), 20, 1, -1.0));
    }
}
#[test]
fn missing_cells_still_find_everything() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(d.path(), 21_000);
    FaceStore::load(&lib).unwrap().organise_if_needed(&mut lib).unwrap();
    drop(lib);
    // As after a crash while the cells were being saved.
    let db = rusqlite::Connection::open(d.path().join("lib.db")).unwrap();
    db.pragma_update(None, "key", "pass word").unwrap();
    db.execute("DELETE FROM face_cells", []).unwrap();
    drop(db);
    let store = FaceStore::load(&Library::open(&d.path().join("lib.db"), "pass word").unwrap()).unwrap();
    assert_eq!((store.len(), store.unsorted()), (21_000, 21_000));
    for s in [0, 500, 20_999] { assert_eq!(found(&store, s), ids[s as usize]); }
}
#[test]
fn few_faces_are_never_sorted() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, _) = library(d.path(), 2_000);
    assert!(!FaceStore::load(&lib).unwrap().organise_if_needed(&mut lib).unwrap());
}
#[test]
fn faces_are_added_removed_and_cleared() {
    let d = tempfile::tempdir().unwrap();
    let (lib, ids) = library(d.path(), 100);
    let store = FaceStore::load(&lib).unwrap();
    store.add(&[(5_000, print(7_777))]);
    assert_eq!(found(&store, 7_777), 5_000);
    store.remove(&[5_000, ids[3]]);
    assert_eq!((found(&store, 7_777), found(&store, 3), store.len()), (-1, -1, 99));
    store.clear();
    assert_eq!(store.len(), 0);
}
#[test]
fn search_works_while_sorting() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(d.path(), 60_000);
    let store = FaceStore::load(&lib).unwrap();
    let done = AtomicBool::new(false);
    let (searches, slowest) = std::thread::scope(|s| {
        let searching = s.spawn(|| {
            let (mut n, mut slowest) = (0u64, Duration::ZERO);
            while !done.load(Ordering::Relaxed) {
                let start = Instant::now();
                assert_eq!(found(&store, n * 37 % 60_000), ids[(n * 37 % 60_000) as usize]);
                slowest = slowest.max(start.elapsed());
                n += 1;
            }
            (n, slowest)
        });
        store.organise_if_needed(&mut lib).unwrap();
        done.store(true, Ordering::Relaxed);
        searching.join().unwrap()
    });
    assert!(searches > 10, "{searches}");
    if !cfg!(debug_assertions) { assert!(slowest < Duration::from_millis(50), "{slowest:?}"); }
}
