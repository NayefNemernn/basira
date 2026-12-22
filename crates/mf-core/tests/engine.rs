//! Needs the files from tools/fetch.sh.
use mf_core::engine::{Engine, EngineError, DETECTOR_FILE, MATCHER_FILE};
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn vendor() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor") }
fn rt() -> PathBuf {
    let (sys, file) = if cfg!(target_os = "macos") { ("mac", "libonnxruntime.dylib") }
        else if cfg!(windows) { ("windows", "onnxruntime.dll") }
        else if cfg!(target_arch = "aarch64") { ("linux-arm", "libonnxruntime.so") }
        else { ("linux-x64", "libonnxruntime.so") };
    vendor().join("runtime").join(sys).join(file)
}
fn models() -> PathBuf { vendor().join("models") }
fn engine() -> Engine { Engine::load(&rt(), &models(), 1).unwrap() }
/// A 112×112 test picture, different for each seed.
fn pattern(seed: usize) -> Vec<f32> { (0..3 * 112 * 112).map(|i| ((i * (seed * 7 + 3)) % 251) as f32).collect() }

#[test]
fn fingerprint_is_usable() {
    let mut e = engine();
    let a = e.embed(&pattern(1)).unwrap();
    assert!(a.iter().all(|x| x.is_finite()) && a.iter().any(|x| *x != 0.0));
    assert_eq!(a, e.embed(&pattern(1)).unwrap());
    assert_ne!(a, e.embed(&pattern(2)).unwrap());
}
#[test]
fn detector_runs_at_both_sizes() {
    let mut e = engine();
    for s in [640, 1024] { e.detect_raw(&vec![0.0; 3 * s * s], s, s).unwrap(); }
}
#[test]
fn can_be_closed_and_opened_again() {
    drop(engine());
    drop(engine());
}
#[test]
fn wrong_picture_size_is_an_error() {
    assert!(engine().embed(&[0.0; 10]).is_err());
    assert!(engine().detect_raw(&[0.0; 10], 640, 640).is_err());
}
#[test]
fn missing_files_are_clear() {
    let Err(e) = Engine::load(&rt(), Path::new("nope"), 1) else { panic!() };
    assert!(matches!(e, EngineError::ModelMissing(_)));
    assert!(e.to_string().contains("nope"), "{e}");
    assert!(matches!(Engine::load(Path::new("no.lib"), &models(), 1), Err(EngineError::LibraryMissing(_))));
}
#[test]
fn damaged_model_is_clear() {
    let d = tempdir().unwrap();
    for f in [DETECTOR_FILE, MATCHER_FILE] { std::fs::write(d.path().join(f), b"not a model").unwrap(); }
    assert!(matches!(Engine::load(&rt(), d.path(), 1), Err(EngineError::ModelDamaged(_))));
}
#[test]
fn arabic_folder_works() {
    let d = tempdir().unwrap();
    let p = d.path().join("نماذج");
    std::fs::create_dir(&p).unwrap();
    for f in [DETECTOR_FILE, MATCHER_FILE] { std::fs::copy(models().join(f), p.join(f)).unwrap(); }
    assert!(Engine::load(&rt(), &p, 1).is_ok());
}
#[test]
fn other_models_can_be_timed() {
    let mut e = engine();
    for (f, shape) in [("text_detect.onnx", [1, 3, 640, 640]), ("text_english.onnx", [1, 3, 48, 320]),
                       ("text_arabic.onnx", [1, 3, 48, 320]), ("place.onnx", [1, 3, 224, 224])] {
        assert!(e.time_model(&models().join(f), &shape).unwrap().as_nanos() > 0, "{f}");
    }
}
#[test]
fn another_model_gives_the_same_print_as_the_matcher() {
    let mut e = engine();
    let mut other = e.other_model(&models().join(MATCHER_FILE)).unwrap();
    let a = other.run(&pattern(1), &[1, 3, 112, 112]).unwrap();
    let b = e.embed(&pattern(1)).unwrap();
    // Two runs of one model differ only by rounding.
    let dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let len = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    assert_eq!(a.len(), 128);
    assert!(dot / len(&a) / len(&b) > 0.999);
    assert!(other.run(&[0.0; 10], &[1, 3, 112, 112]).is_err());
}
