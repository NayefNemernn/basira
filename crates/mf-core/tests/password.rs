use mf_core::library::{DateSource, Entry, Kind, Library, OpenError};

fn add(mut lib: Library, name: &str) {
    lib.add_root(std::path::Path::new("/archive"), None).unwrap();
    let e = Entry { root: 1, rel: name.into(), kind: Kind::Photo, size: 1, modified: 1, taken_at: 1, date_source: DateSource::File, cloud_only: false, text: String::new() };
    lib.upsert(&[e]).unwrap();
}

fn raw_contains(path: &std::path::Path, needle: &[u8]) -> bool {
    std::fs::read(path).unwrap().windows(needle.len()).any(|w| w == needle)
}

#[test]
fn create_then_open_with_password() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("lib.db");
    add(Library::create(&p, "pass 1").unwrap(), "drill_report.jpg");
    let lib = Library::open(&p, "pass 1").unwrap();
    assert_eq!(lib.count().unwrap(), 1);
}

#[test]
fn wrong_password_is_clear() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("lib.db");
    add(Library::create(&p, "pass 1").unwrap(), "a.jpg");
    let before = std::fs::read(&p).unwrap();
    assert!(matches!(Library::open(&p, "other"), Err(OpenError::WrongPassword)));
    assert_eq!(std::fs::read(&p).unwrap(), before);
    assert_eq!(OpenError::WrongPassword.to_string(), "Wrong password");
}

#[test]
fn open_never_creates() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("lib.db");
    assert!(matches!(Library::open(&p, "x"), Err(OpenError::Missing)));
    assert!(!p.exists());
    Library::create(&p, "pass 1").unwrap();
    assert!(matches!(Library::create(&p, "pass 2"), Err(OpenError::AlreadyExists)));
    assert!(Library::open(&p, "pass 1").is_ok());
}

#[test]
fn names_are_not_readable_on_disk() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("lib.db");
    add(Library::create(&p, "pass 1").unwrap(), "سرية_الاستطلاع.jpg");
    assert!(!raw_contains(&p, "سرية_الاستطلاع".as_bytes()));
    assert!(!raw_contains(&p, b"SQLite format 3"));
}

#[test]
fn arabic_password_and_folder() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir(d.path().join("مكتبة")).unwrap();
    let p = d.path().join("مكتبة").join("lib.db");
    add(Library::create(&p, "كلمة سر").unwrap(), "a.jpg");
    assert_eq!(Library::open(&p, "كلمة سر").unwrap().count().unwrap(), 1);
}
