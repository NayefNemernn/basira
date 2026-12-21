use mf_app::ai_files::find;

#[test]
fn found_beside_the_program() {
    let d = tempfile::tempdir().unwrap();
    assert!(find(d.path()).is_none());
    let ai = d.path().join("ai");
    std::fs::create_dir(&ai).unwrap();
    let runtime = if cfg!(windows) { "onnxruntime.dll" } else if cfg!(target_os = "macos") { "libonnxruntime.dylib" } else { "libonnxruntime.so" };
    for f in [runtime, "yunet.onnx", "sface.onnx"] {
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
    for f in ["yunet.onnx", "sface.onnx"] { std::fs::write(d.path().join("vendor/models").join(f), "x").unwrap(); }
    assert!(find(&program).is_some());
    // Only from a build folder: a "vendor" folder elsewhere is none of ours.
    let other = d.path().join("somewhere/release");
    std::fs::create_dir_all(&other).unwrap();
    assert!(find(&other).is_none());
}
