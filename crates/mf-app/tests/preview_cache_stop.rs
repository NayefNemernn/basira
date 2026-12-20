//! Its own test program, so no other cache's threads are counted.
use mf_app::preview_cache::{reader_threads, PreviewCache};
use std::time::{Duration, Instant};

#[test]
fn closing_the_cache_ends_its_threads() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.db");
    drop(mf_core::library::Library::create(&path, "test pass").unwrap());
    let cache = PreviewCache::new(path, "test pass".into(), 2);
    let start = Instant::now();
    while reader_threads() < 2 {
        assert!(start.elapsed() < Duration::from_secs(5), "threads never started");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(cache);
    assert_eq!(reader_threads(), 0, "after Lock no thread keeps the library open");
}
