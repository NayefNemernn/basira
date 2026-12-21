use mf_app::search_view::{run_search, SearchRequest, Searcher};
use mf_core::library::{DateSource, Entry, Kind, KindFilter, Library};
use std::path::Path;
use std::time::{Duration, Instant};

fn library(names: &[&str]) -> (tempfile::TempDir, Library, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.db");
    let mut lib = Library::create(&path, "test pass").unwrap();
    lib.add_root(Path::new("/a"), None).unwrap();
    let entries: Vec<Entry> = names.iter().enumerate().map(|(i, n)| Entry { root: 1, rel: n.to_string(), kind: mf_core::scan::kind_of(n), size: 10, modified: i as i64, taken_at: 1_560_000_000 + i as i64, date_source: DateSource::Inside, cloud_only: false, text: String::new() }).collect();
    lib.upsert(&entries).unwrap();
    (d, lib, path)
}
fn req(text: &str, kind: KindFilter) -> SearchRequest { SearchRequest { text: text.into(), kind } }

#[test]
fn kind_filter_applies() {
    let (_d, lib, _) = library(&["Drill/a.jpg", "Drill/b.mp4", "Drill/c.mov", "Drill/d.pdf"]);
    let r = run_search(&lib, &req("drill", KindFilter::Only(Kind::Video)), 500).unwrap();
    assert_eq!((r.total, r.rows.len(), r.rows[0].videos, r.rows[0].photos), (2, 1, 2, 0));
    assert_eq!(run_search(&lib, &req("drill", KindFilter::All), 500).unwrap().total, 4);
}
#[test]
fn results_group_into_rows() {
    let (_d, lib, _) = library(&["Drill/a.jpg", "Drill/b.jpg", "Visit/drill notes.pdf"]);
    let r = run_search(&lib, &req("drill", KindFilter::All), 500).unwrap();
    assert_eq!(r.rows.len(), 2);
    let mut counts: Vec<(String, u64, u64)> = r.rows.iter().map(|x| (x.title.clone(), x.photos, x.documents)).collect();
    counts.sort();
    assert_eq!(counts, [("Drill".into(), 2, 0), ("Visit".into(), 0, 1)]);
    assert!(!r.truncated);
}
#[test]
fn arabic_variants_match() {
    let (_d, lib, _) = library(&["أحمد.jpg", "other.jpg"]);
    assert_eq!(run_search(&lib, &req("احمد", KindFilter::All), 500).unwrap().total, 1);
}
#[test]
fn symbols_only_find_nothing() {
    let (_d, lib, _) = library(&["a.jpg"]);
    for q in ["***", "\"", "", "   "] {
        let r = run_search(&lib, &req(q, KindFilter::All), 500).unwrap();
        assert_eq!((r.total, r.rows.len()), (0, 0), "{q:?}");
    }
}
#[test]
fn limit_marks_truncated() {
    let names: Vec<String> = (0..600).map(|i| format!("Drill/photo {i}.jpg")).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let (_d, lib, _) = library(&refs);
    let r = run_search(&lib, &req("photo", KindFilter::All), 500).unwrap();
    assert_eq!((r.total, r.truncated), (500, true));
}
#[test]
fn only_the_latest_search_is_answered() {
    let (_d, _lib, path) = library(&["drill.jpg", "visit.jpg"]);
    let s = Searcher::start(path, "test pass".into());
    s.ask(req("drill", KindFilter::All));
    s.ask(req("visit", KindFilter::All));
    let start = Instant::now();
    let answer = loop {
        if let Some(a) = s.answer() { break a; }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(answer.0.text, "visit");
    assert_eq!(answer.1.rows[0].title, "June 2019");
    std::thread::sleep(Duration::from_millis(200));
    assert!(s.answer().is_none(), "the older search is never shown");
}
#[test]
fn name_search_shows_people() {
    let (_d, mut lib, _) = library(&["Drill/a.jpg", "Khaled list.pdf"]);
    let key = lib.search("drill", KindFilter::All, 5).unwrap()[0].key;
    let face = mf_core::helper::FoundFace { face: mf_core::engine::Face { x: 0.1, y: 0.1, w: 0.1, h: 0.1, points: [[0.0; 2]; 5], score: 0.9 }, print: [1; 128] };
    let f = lib.put_faces(key, None, &[face]).unwrap();
    let p = lib.edit(&mf_core::people::Edit::NewPerson(f)).unwrap().unwrap();
    lib.edit(&mf_core::people::Edit::Name(p, "Khaled".into())).unwrap();
    let r = run_search(&lib, &req("khal", KindFilter::All), 500).unwrap();
    assert_eq!((r.people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), r.total), (vec!["Khaled"], 1));
    assert!(run_search(&lib, &req("drill", KindFilter::All), 500).unwrap().people.is_empty());
}
