use mf_app::settings::{app_folder, free_space, Settings};
use std::sync::Mutex;

// Tests change one environment variable, so they take turns.
static TURN: Mutex<()> = Mutex::new(());

#[test]
fn settings_round_trip() {
    let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("MF_CONFIG_DIR", d.path()) };
    let s = Settings { index_dir: d.path().join("مكتبة الصور"), motion: false, send_to_phones: true };
    s.save().unwrap();
    assert_eq!(Settings::load(), s);
    let text = std::fs::read_to_string(d.path().join("settings.json")).unwrap();
    assert!(text.contains("index_dir") && text.contains("motion"));
}
#[test]
fn missing_settings_use_defaults() {
    let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let d = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("MF_CONFIG_DIR", d.path().join("not yet")) };
    let s = Settings::load();
    assert!(s.motion);
    assert!(!s.send_to_phones, "off until the user allows it");
    assert!(s.index_dir.ends_with("Library"), "{:?}", s.index_dir);
    std::fs::create_dir_all(d.path().join("broken")).unwrap();
    std::fs::write(d.path().join("broken").join("settings.json"), "{ not json").unwrap();
    unsafe { std::env::set_var("MF_CONFIG_DIR", d.path().join("broken")) };
    assert!(Settings::load().motion, "a damaged file gives the defaults");
}
#[test]
fn free_space_is_known() {
    let d = tempfile::tempdir().unwrap();
    assert!(free_space(d.path()).is_some_and(|n| n > 0));
    assert_eq!(free_space(&d.path().join("missing")), None);
}
#[test]
fn new_installs_use_the_basira_folder() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(app_folder(d.path()), d.path().join("Basira"));
}
#[test]
fn an_older_media_finder_folder_is_kept() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir(d.path().join("Media Finder")).unwrap();
    assert_eq!(app_folder(d.path()), d.path().join("Media Finder"), "earlier settings and library stay found");
    std::fs::create_dir(d.path().join("Basira")).unwrap();
    assert_eq!(app_folder(d.path()), d.path().join("Basira"));
}
