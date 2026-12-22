use mf_app::ai_files::find;
use mf_core::engine::{DETECTOR_FILE, MATCHER_FILE};

#[test]
fn found_beside_the_program() {
    let d = tempfile::tempdir().unwrap();
    assert!(find(d.path()).is_none());
    let ai = d.path().join("ai");
    std::fs::create_dir(&ai).unwrap();
    let runtime = if cfg!(windows) { "onnxruntime.dll" } else if cfg!(target_os = "macos") { "libonnxruntime.dylib" } else { "libonnxruntime.so" };
    for f in [runtime, "yunet.onnx", MATCHER_FILE] {
        assert!(find(d.path()).is_none(), "{f} is still missing");
        std::fs::write(ai.join(f), "x").unwrap();
    }
    let found = find(d.path()).unwrap();
    assert_eq!((found.runtime, found.models), (ai.join(runtime), ai));
}
#[test]
fn found_in_the_project_while_developing() {
    let d = tempfile::tempdir().unwrap();
    let program = d.path().join("target/release");
    let (sys, file) = mf_app::ai_files::RUNTIME;
    std::fs::create_dir_all(d.path().join("vendor/models")).unwrap();
    std::fs::create_dir_all(d.path().join("vendor/runtime").join(sys)).unwrap();
    std::fs::create_dir_all(&program).unwrap();
    std::fs::write(d.path().join("vendor/runtime").join(sys).join(file), "x").unwrap();
    for f in [DETECTOR_FILE, MATCHER_FILE] { std::fs::write(d.path().join("vendor/models").join(f), "x").unwrap(); }
    assert!(find(&program).is_some());
    // Only from a build folder: a "vendor" folder elsewhere is none of ours.
    let other = d.path().join("somewhere/release");
    std::fs::create_dir_all(&other).unwrap();
    assert!(find(&other).is_none());
}

fn project() -> std::path::PathBuf { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") }

#[test]
fn changed_file_is_refused() {
    let (sys, file) = mf_app::ai_files::RUNTIME;
    let d = tempfile::tempdir().unwrap();
    let ai = d.path().join("ai");
    std::fs::create_dir(&ai).unwrap();
    for f in [DETECTOR_FILE, MATCHER_FILE] { std::fs::copy(project().join("vendor/models").join(f), ai.join(f)).unwrap(); }
    std::fs::copy(project().join("vendor/runtime").join(sys).join(file), ai.join(file)).unwrap();
    let found = find(d.path()).unwrap();
    mf_app::ai_files::check(&found).unwrap();
    let path = ai.join(MATCHER_FILE);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[1_000_000] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert!(mf_app::ai_files::check(&found).unwrap_err().contains(MATCHER_FILE));
}
#[test]
fn helper_flag_opens_no_window() {
    let (sys, file) = mf_app::ai_files::RUNTIME;
    let d = tempfile::tempdir().unwrap();
    let runtime = project().join("vendor/runtime").join(sys).join(file);
    // With all it needs, and with nothing: never an ordinary start.
    for (args, ok) in [(vec![runtime.into_os_string(), project().join("vendor/models").into_os_string(), "low".into()], true), (vec![], false)] {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_basira"))
            .arg("--helper").args(args).env("MF_CONFIG_DIR", d.path())
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).spawn().unwrap();
        let start = std::time::Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() { break s; }
            if start.elapsed().as_secs() >= 5 { let _ = child.kill(); panic!("still running"); }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(status.success(), ok);
    }
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0, "no library or settings are made");
}
#[test]
fn every_ai_file_is_listed() {
    let sums = std::fs::read_to_string(project().join("tools/checksums.txt")).unwrap();
    let doc = std::fs::read_to_string(project().join("docs/ai-files.md")).unwrap();
    for f in ["yunet.onnx", MATCHER_FILE, "windows/onnxruntime.dll", "mac/libonnxruntime.dylib", "linux-x64/libonnxruntime.so", "linux-arm/libonnxruntime.so"] {
        let sum = sums.lines().find_map(|l| l.strip_suffix(f)?.strip_suffix("  ")).unwrap_or_else(|| panic!("{f} has no checksum"));
        assert!(doc.contains(&format!("| `{f}` | `{sum}` |")), "{f}");
    }
}
