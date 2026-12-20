use mf_core::library::{FileHit, FileRecord, Kind, Library};
use tempfile::{tempdir, TempDir};

fn rec(name: &str, taken_at: i64, text: &str) -> FileRecord {
    FileRecord { name: name.into(), folder: String::new(), kind: Kind::Photo, taken_at, size: 1, text: text.into() }
}
fn build(files: Vec<FileRecord>) -> (Library, TempDir) {
    let d = tempdir().unwrap();
    let mut l = Library::open(&d.path().join("i.db")).unwrap();
    l.insert_all(files.into_iter()).unwrap();
    (l, d)
}
fn lib_with(f: &[(&str, i64)]) -> (Library, TempDir) { build(f.iter().map(|(n, t)| rec(n, *t, "")).collect()) }
fn lib_with_text(f: &[(&str, &str)]) -> (Library, TempDir) { build(f.iter().map(|(n, t)| rec(n, 1, t)).collect()) }
fn names(h: rusqlite::Result<Vec<FileHit>>) -> Vec<String> { h.unwrap().into_iter().map(|h| h.name).collect() }

#[test]
fn finds_by_start_of_word() {
    let (l, _d) = lib_with(&[("IMG_4104.JPG", 1), ("Certificate_7.pdf", 2)]);
    assert_eq!(names(l.search("cert", 10)), ["Certificate_7.pdf"]);
    assert_eq!(names(l.search("4104", 10)), ["IMG_4104.JPG"]);
}
#[test]
fn finds_arabic_names() {
    let (l, _d) = lib_with(&[("شهادة التخرج.pdf", 1), ("a.jpg", 2)]);
    assert_eq!(names(l.search("التخرج", 10)), ["شهادة التخرج.pdf"]);
}
#[test]
fn finds_text_inside() {
    let (l, _d) = lib_with_text(&[("IMG_1.JPG", "Certificate of Training"), ("IMG_2.JPG", "")]);
    assert_eq!(names(l.search("training", 10)), ["IMG_1.JPG"]);
}
#[test]
fn arabic_spelling_forms() {
    let (l, _d) = lib_with_text(&[("a.jpg", "شَهَادَة إلى أحمد")]);
    for q in ["شهاده", "الي", "احمد", "شَهادة"] {
        assert_eq!(l.search(q, 10).unwrap().len(), 1, "{q}");
    }
}
#[test]
fn odd_text_never_errors() {
    let (l, _d) = lib_with(&[("a.jpg", 1)]);
    for q in ["\"", "*", "-", "a\"b", "   ", "", "AND", "a:b", "NEAR(", "\0"] {
        assert!(l.search(q, 10).is_ok(), "{q:?}");
    }
}
#[test]
fn blank_text_finds_nothing() {
    let (l, _d) = lib_with(&[("a.jpg", 1)]);
    assert!(l.search("  ", 10).unwrap().is_empty());
}
#[test]
fn newest_first_and_limited() {
    let (l, _d) = lib_with(&[("a 1", 1), ("a 3", 3), ("a 2", 2)]);
    assert_eq!(names(l.search("a", 2)), ["a 3", "a 2"]);
}
#[test]
fn date_range_excludes_end() {
    let (l, _d) = lib_with(&[("x", 10), ("y", 20)]);
    assert_eq!(names(l.between(10, 20, 9)), ["x"]);
    assert_eq!(l.count().unwrap(), 2);
}
#[test]
fn opens_in_arabic_folder() {
    let d = tempdir().unwrap();
    let p = d.path().join("صور");
    std::fs::create_dir(&p).unwrap();
    assert!(Library::open(&p.join("i.db")).is_ok());
}
