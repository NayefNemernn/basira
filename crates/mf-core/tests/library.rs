use mf_core::library::{DateSource, Entry, FileRow, Kind, KindFilter, Library, State};
use std::path::Path;
use tempfile::{tempdir, TempDir};

fn entry(rel: &str, taken_at: i64, text: &str) -> Entry {
    Entry {
        root: 1,
        rel: rel.into(),
        kind: mf_core::scan::kind_of(rel),
        size: 1,
        modified: taken_at,
        taken_at,
        date_source: DateSource::File,
        cloud_only: false,
        text: text.into(),
    }
}
fn build(files: Vec<Entry>) -> (Library, TempDir) {
    let d = tempdir().unwrap();
    let mut l = Library::create(&d.path().join("i.db"), "test pass").unwrap();
    assert_eq!(l.add_root(Path::new("/archive"), None).unwrap(), 1);
    l.upsert(&files).unwrap();
    (l, d)
}
fn lib_with(f: &[(&str, i64)]) -> (Library, TempDir) { build(f.iter().map(|(n, t)| entry(n, *t, "")).collect()) }
fn lib_with_text(f: &[(&str, &str)]) -> (Library, TempDir) { build(f.iter().map(|(n, t)| entry(n, 1, t)).collect()) }
fn names(h: rusqlite::Result<Vec<FileRow>>) -> Vec<String> { h.unwrap().into_iter().map(|h| h.name).collect() }
fn find(l: &Library, q: &str) -> Vec<String> { names(l.search(q, KindFilter::All, 50)) }

#[test]
fn finds_by_start_of_word() {
    let (l, _d) = lib_with(&[("IMG_4104.JPG", 1), ("Certificate_7.pdf", 2)]);
    assert_eq!(find(&l, "cert"), ["Certificate_7.pdf"]);
    assert_eq!(find(&l, "4104"), ["IMG_4104.JPG"]);
}
#[test]
fn finds_arabic_names() {
    let (l, _d) = lib_with(&[("شهادة التخرج.pdf", 1), ("a.jpg", 2)]);
    assert_eq!(find(&l, "التخرج"), ["شهادة التخرج.pdf"]);
}
#[test]
fn finds_text_inside() {
    let (l, _d) = lib_with_text(&[("IMG_1.JPG", "Certificate of Training"), ("IMG_2.JPG", "")]);
    assert_eq!(find(&l, "training"), ["IMG_1.JPG"]);
}
#[test]
fn arabic_spelling_forms() {
    let (l, _d) = lib_with_text(&[("a.jpg", "شَهَادَة إلى أحمد")]);
    for q in ["شهاده", "الي", "احمد", "شَهادة"] {
        assert_eq!(find(&l, q).len(), 1, "{q}");
    }
}
#[test]
fn odd_text_never_errors() {
    let (l, _d) = lib_with(&[("a.jpg", 1)]);
    for q in ["\"", "*", "-", "a\"b", "   ", "", "AND", "a:b", "NEAR(", "\0"] {
        assert!(l.search(q, KindFilter::All, 10).is_ok(), "{q:?}");
    }
}
#[test]
fn blank_text_finds_nothing() {
    let (l, _d) = lib_with(&[("a.jpg", 1)]);
    assert!(find(&l, "  ").is_empty());
}
#[test]
fn newest_first_and_limited() {
    let (l, _d) = lib_with(&[("a 1", 1), ("a 3", 3), ("a 2", 2)]);
    assert_eq!(names(l.search("a", KindFilter::All, 2)), ["a 3", "a 2"]);
}
#[test]
fn date_range_excludes_end() {
    let (l, _d) = lib_with(&[("x", 10), ("y", 20)]);
    assert_eq!(names(l.between(10, 20, KindFilter::All, 9)), ["x"]);
    assert_eq!(l.count().unwrap(), 2);
}
#[test]
fn opens_in_arabic_folder() {
    let d = tempdir().unwrap();
    let p = d.path().join("صور");
    std::fs::create_dir(&p).unwrap();
    assert!(Library::create(&p.join("i.db"), "test pass").is_ok());
}
#[test]
fn keeps_files_from_the_same_second_and_odd_dates() {
    let (l, _d) = lib_with(&[("same a", 5), ("same b", 5), ("same old", -2_000_000_000), ("same broken", i64::MAX), ("same c", 5)]);
    assert_eq!(l.count().unwrap(), 5);
    let found = find(&l, "same");
    assert_eq!((found.len(), &found[0][..], &found[4][..]), (5, "same broken", "same old"));
    assert_eq!(names(l.between(5, 6, KindFilter::All, 10)).len(), 3);
    assert_eq!(l.search("broken", KindFilter::All, 1).unwrap()[0].taken_at, i64::MAX);
}
#[test]
fn older_files_added_later_stay_in_order() {
    let (mut l, _d) = lib_with(&[("img new", 300), ("img old", 100)]);
    l.upsert(&[entry("img middle", 200, ""), entry("img oldest", 50, "")]).unwrap();
    assert_eq!(names(l.search("img", KindFilter::All, 3)), ["img new", "img middle", "img old"]);
    assert_eq!(names(l.between(0, 250, KindFilter::All, 9)), ["img middle", "img old", "img oldest"]);
}
#[test]
fn warm_up_reads_the_whole_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("مكتبة.db");
    {
        let mut l = Library::create(&p, "test pass").unwrap();
        l.add_root(Path::new("/a"), None).unwrap();
        l.upsert(&(0..2000).map(|i| entry(&format!("f{i}"), i, "text")).collect::<Vec<_>>()).unwrap();
    }
    assert_eq!(mf_core::library::warm_up(&p).unwrap(), std::fs::metadata(&p).unwrap().len());
    assert!(mf_core::library::warm_up(&d.path().join("missing.db")).is_err());
}

// New in Plan 2

#[test]
fn upsert_then_find_by_name_folder_and_kind() {
    let (l, _d) = lib_with(&[("Field training/IMG_1.jpg", 1), ("Field training/clip.mp4", 2), ("Other/x.jpg", 3)]);
    assert_eq!(names(l.search("training", KindFilter::Only(Kind::Photo), 9)), ["IMG_1.jpg"]);
    assert_eq!(names(l.search("training", KindFilter::Only(Kind::Video), 9)), ["clip.mp4"]);
    assert_eq!(find(&l, "training").len(), 2);
    let row = &l.search("clip", KindFilter::All, 1).unwrap()[0];
    assert_eq!((row.kind, row.rel.as_str(), row.state), (Kind::Video, "Field training/clip.mp4", State::Ok));
    assert_eq!(l.full_path(row).unwrap(), Path::new("/archive").join("Field training").join("clip.mp4"));
}
#[test]
fn changing_a_date_keeps_the_key() {
    let (mut l, _d) = lib_with(&[("drill a.jpg", 100), ("drill b.jpg", 200)]);
    let key = l.search("a", KindFilter::All, 1).unwrap()[0].key;
    l.set_date(key, 300, DateSource::Inside).unwrap();
    let row = l.get(key).unwrap().unwrap();
    assert_eq!((row.key, row.taken_at, row.date_source), (key, 300, DateSource::Inside));
    assert_eq!(find(&l, "drill"), ["drill a.jpg", "drill b.jpg"]);
    assert_eq!(names(l.between(250, 400, KindFilter::All, 9)), ["drill a.jpg"]);
}
#[test]
fn upsert_same_rel_updates_not_duplicates() {
    let (mut l, _d) = lib_with(&[("a/x.jpg", 1)]);
    let key = l.search("x", KindFilter::All, 1).unwrap()[0].key;
    let mut changed = entry("a/x.jpg", 1, "");
    changed.size = 999;
    assert_eq!(l.upsert(&[changed]).unwrap(), [key]);
    assert_eq!(l.count().unwrap(), 1);
    assert_eq!(l.get(key).unwrap().unwrap().size, 999);
    assert_eq!(l.known(1).unwrap()["a/x.jpg"], (999, 1, key));
}
#[test]
fn odd_names_are_kept() {
    let (l, _d) = lib_with(&[("😀 مهمة-Drill .JPG", 1), (" leading space.png", 2), ("NOEXT", 3)]);
    assert_eq!(find(&l, "مهمة"), ["😀 مهمة-Drill .JPG"]);
    assert_eq!(find(&l, "drill"), ["😀 مهمة-Drill .JPG"]);
    assert_eq!(find(&l, "leading"), [" leading space.png"]);
    assert_eq!(find(&l, "noext"), ["NOEXT"]);
}
#[test]
fn offline_root_files_are_marked() {
    let (mut l, _d) = lib_with(&[("a.jpg", 1)]);
    l.set_root_online(1, false, Path::new("/archive")).unwrap();
    assert_eq!(l.search("a", KindFilter::All, 1).unwrap()[0].state, State::Offline);
    assert!(!l.roots().unwrap()[0].online);
    l.set_root_online(1, true, Path::new("/moved/archive")).unwrap();
    let row = &l.search("a", KindFilter::All, 1).unwrap()[0];
    assert_eq!((row.state, l.full_path(row).unwrap()), (State::Ok, Path::new("/moved/archive").join("a.jpg")));
}
#[test]
fn removed_keys_leave_search() {
    let (mut l, _d) = lib_with(&[("radio one", 1), ("radio two", 2)]);
    let keys: Vec<i64> = l.search("radio", KindFilter::All, 9).unwrap().iter().map(|r| r.key).collect();
    l.remove_keys(&keys).unwrap();
    assert!(find(&l, "radio").is_empty());
    assert_eq!(l.count().unwrap(), 0);
}
#[test]
fn states_and_roots() {
    let (mut l, _d) = lib_with(&[("a.jpg", 1)]);
    let key = l.search("a", KindFilter::All, 1).unwrap()[0].key;
    l.set_state(key, State::Failed).unwrap();
    assert_eq!(l.get(key).unwrap().unwrap().state, State::Failed);
    assert_eq!(l.add_root(Path::new("/archive"), None).unwrap(), 1, "same path gives the same root");
    assert_eq!(l.add_root(Path::new("/other"), Some("vol-2".into())).unwrap(), 2);
    assert_eq!(l.roots().unwrap()[1].volume.as_deref(), Some("vol-2"));
}

#[test]
fn adding_a_moved_drive_again_reuses_it() {
    let d = tempfile::tempdir().unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    let (old, new) = (d.path().join("E/Photos"), d.path().join("F/Photos"));
    let id = lib.add_root(&old, Some("drive 1".into())).unwrap();
    lib.set_root_online(id, false, &old).unwrap();
    assert_eq!(lib.add_root(&new, Some("drive 1".into())).unwrap(), id, "the same drive, now at F");
    let roots = lib.roots().unwrap();
    assert_eq!((roots.len(), roots[0].path.clone()), (1, new));
    assert_ne!(lib.add_root(&d.path().join("G/Photos"), Some("drive 2".into())).unwrap(), id, "another drive is another folder");
}
#[test]
fn name_dated_photos_still_get_their_inside_date() {
    let mut e = entry("IMG_20190601_120000.jpg", 1_559_390_400, "");
    e.date_source = DateSource::Name;
    let (lib, _d) = build(vec![e]);
    assert_eq!(lib.needs_date(10).unwrap().len(), 1, "inside comes before the name");
}
#[test]
fn counting_photos_does_not_read_the_previews() {
    let d = tempfile::tempdir().unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    lib.add_root(d.path(), None).unwrap();
    let entries: Vec<Entry> = (0..3_000).map(|i| Entry {
        root: 1, rel: format!("p{i}.jpg"), kind: Kind::Photo, size: 1, modified: 1, taken_at: i, date_source: DateSource::Inside, cloud_only: false, text: String::new(),
    }).collect();
    let keys = lib.upsert(&entries).unwrap();
    let time = |lib: &Library| (0..5).map(|_| { let t = std::time::Instant::now(); lib.photo_counts().unwrap(); t.elapsed() }).min().unwrap();
    lib.put_previews(&keys[..2_999].iter().map(|k| (*k, vec![1])).collect::<Vec<_>>(), &[(keys[2_999], vec![1])], &[]).unwrap();
    assert_eq!(lib.photo_counts().unwrap(), (3_000, 2_999, 0), "a cover alone is not a preview");
    let small = time(&lib);
    lib.put_previews(&keys[..2_999].iter().map(|k| (*k, vec![7; 8_000])).collect::<Vec<_>>(), &[], &[]).unwrap();
    let large = time(&lib);
    assert!(large < small * 10, "{small:?} with tiny previews, {large:?} with real ones");
}
