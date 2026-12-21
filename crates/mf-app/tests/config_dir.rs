//! Alone in its own program, because it changes an environment variable.
use mf_app::settings::Settings;

#[test]
fn a_test_run_never_uses_the_real_library() {
    let d = tempfile::tempdir().unwrap();
    std::env::set_var("MF_CONFIG_DIR", d.path());
    assert!(Settings::load().library_file().starts_with(d.path()));
}
