//! The helper process: one bad photo never costs more than itself. Needs tools/fetch.sh.
use mf_core::engine::Look;
use mf_core::helper::{AiFiles, Ask, Fault, Helper, HelperCommand};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn vendor() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor") }
fn ai() -> AiFiles {
    let (sys, file) = if cfg!(target_os = "macos") { ("mac", "libonnxruntime.dylib") }
        else if cfg!(windows) { ("windows", "onnxruntime.dll") }
        else if cfg!(target_arch = "aarch64") { ("linux-arm", "libonnxruntime.so") }
        else { ("linux-x64", "libonnxruntime.so") };
    AiFiles { runtime: vendor().join("runtime").join(sys).join(file), models: vendor().join("models") }
}
fn command(extra: &[&str]) -> HelperCommand {
    let mut c = HelperCommand::new(env!("CARGO_BIN_EXE_mf-helper").into(), &ai(), true);
    c.args.extend(extra.iter().map(Into::into));
    c
}
fn helper(extra: &[&str]) -> Helper { Helper::new(command(extra), Duration::from_secs(60)) }
fn photo(n: &str) -> PathBuf { vendor().join("test-faces").join(n) }
fn copy(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::copy(photo("a1.jpg"), &p).unwrap();
    p
}
fn both(path: PathBuf) -> Ask { Ask { path, small: true, faces: Some(Look::Once), ..Ask::default() } }
fn small(path: PathBuf) -> Ask { Ask { path, small: true, ..Ask::default() } }
fn is_jpeg(b: &[u8]) -> bool { image::load_from_memory_with_format(b, image::ImageFormat::Jpeg).is_ok() }

#[test]
fn preview_and_faces_in_one_answer() {
    let mut h = helper(&[]);
    let a = h.ask(&both(photo("a1.jpg")));
    assert!(is_jpeg(&a.small.unwrap().unwrap()));
    assert!(a.cover.is_none() && a.portrait.is_none());
    let faces = a.faces.unwrap().unwrap();
    assert_eq!(faces.len(), 1);
    assert!(faces[0].print.iter().any(|x| *x != 0));
    let f = &faces[0].face;
    let p = h.ask(&Ask { path: photo("a1.jpg"), portrait: Some([f.x, f.y, f.w, f.h]), ..Ask::default() });
    let p = image::load_from_memory(&p.portrait.unwrap().unwrap()).unwrap();
    assert_eq!((p.width(), p.height()), (360, 480));
}
#[test]
fn crash_costs_one_file() {
    let d = tempfile::tempdir().unwrap();
    let mut h = helper(&["--crash", "bad.jpg"]);
    let bad = h.ask(&both(copy(d.path(), "bad.jpg")));
    assert!(matches!(bad.small, Some(Err(Fault::Crashed))) && matches!(bad.faces, Some(Err(Fault::Crashed))));
    assert!(h.ask(&small(copy(d.path(), "good.jpg"))).small.unwrap().is_ok());
}
#[test]
fn ai_crash_keeps_the_preview() {
    let d = tempfile::tempdir().unwrap();
    let a = helper(&["--crash-faces", "bad.jpg"]).ask(&both(copy(d.path(), "bad.jpg")));
    assert!(a.small.unwrap().is_ok());
    assert!(matches!(a.faces, Some(Err(Fault::Crashed))));
}
#[test]
fn a_frozen_file_is_given_up() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Helper::new(command(&["--hang", "slow.jpg"]), Duration::from_secs(1));
    let start = Instant::now();
    assert!(matches!(h.ask(&small(copy(d.path(), "slow.jpg"))).small, Some(Err(Fault::TooSlow))));
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(h.ask(&small(copy(d.path(), "good.jpg"))).small.unwrap().is_ok());
}
#[test]
fn previews_work_without_ai_files() {
    let nowhere = AiFiles { runtime: "nowhere/lib".into(), models: "nowhere".into() };
    let mut h = Helper::new(HelperCommand::new(env!("CARGO_BIN_EXE_mf-helper").into(), &nowhere, true), Duration::from_secs(60));
    let a = h.ask(&both(photo("a1.jpg")));
    assert!(a.small.unwrap().is_ok());
    assert!(matches!(a.faces, Some(Err(Fault::AiMissing(_)))));
}
#[test]
fn a_helper_that_cannot_start_says_so() {
    let mut h = Helper::new(HelperCommand::new("no such program".into(), &ai(), true), Duration::from_secs(5));
    let a = h.ask(&both(photo("a1.jpg")));
    assert!(matches!(a.small, Some(Err(Fault::NoHelper(_)))) && matches!(a.faces, Some(Err(Fault::NoHelper(_)))));
}
#[test]
fn unreadable_files_are_told_apart() {
    let d = tempfile::tempdir().unwrap();
    let text = d.path().join("text.jpg");
    std::fs::write(&text, "not a picture").unwrap();
    let mut h = helper(&[]);
    let a = h.ask(&both(text));
    assert!(matches!(a.small, Some(Err(Fault::Unsupported))) && matches!(a.faces, Some(Err(Fault::Unsupported))), "{a:?}");
    let gone = h.ask(&both(d.path().join("gone.jpg")));
    assert!(matches!(gone.small, Some(Err(Fault::Gone))) && matches!(gone.faces, Some(Err(Fault::Gone))));
}
#[cfg(unix)]
#[test]
fn helper_ends_with_its_parent() {
    let mut h = helper(&[]);
    h.ask(&small(photo("a1.jpg")));
    let id = h.process_id().unwrap() as libc::pid_t;
    let alive = || unsafe { libc::kill(id, 0) == 0 };
    assert!(alive());
    drop(h);
    let start = Instant::now();
    while alive() && start.elapsed() < Duration::from_secs(2) { std::thread::sleep(Duration::from_millis(20)); }
    assert!(!alive());
    // If the app itself dies, only the pipe closes. The helper must end by that alone.
    let c = command(&[]);
    let mut child = std::process::Command::new(&c.program).args(&c.args)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    drop(child.stdin.take());
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() { assert!(start.elapsed() < Duration::from_secs(2)); std::thread::sleep(Duration::from_millis(20)); }
}
#[test]
fn arabic_and_long_paths() {
    let d = tempfile::tempdir().unwrap();
    let dir = (0..20).fold(d.path().to_path_buf(), |p, _| p.join("مجلد الصور"));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(helper(&[]).ask(&small(copy(&dir, "صورة ١.jpg"))).small.unwrap().is_ok());
}
/// Private memory in MB, as Activity Monitor and Task Manager show it, and the most it ever was.
/// Files that the computer holds once for all programs are not counted.
#[cfg(target_os = "macos")]
fn memory(id: u32) -> (f64, f64) {
    let out = std::process::Command::new("vmmap").args(["-summary", &id.to_string()]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let read = |label: &str| {
        let line = text.lines().find_map(|l| l.strip_prefix(label)).unwrap().trim();
        let (n, unit) = line.split_at(line.len() - 1);
        n.parse::<f64>().unwrap() * match unit { "G" => 1024.0, "M" => 1.0, _ => 1.0 / 1024.0 }
    };
    (read("Physical footprint:"), read("Physical footprint (peak):"))
}
#[cfg(target_os = "linux")]
fn memory(id: u32) -> (f64, f64) {
    let text = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
    let kb: f64 = text.lines().find_map(|l| l.strip_prefix("RssAnon:")).unwrap().trim().trim_end_matches(" kB").parse().unwrap();
    (kb / 1024.0, kb / 1024.0)
}
/// Two helpers and the app must stay under 700 MB together.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_busy_helper_stays_small() {
    let mut h = helper(&[]);
    let start = Instant::now();
    for _ in 0..4 {
        for n in ["a1.jpg", "a2.jpg", "b1.jpg", "crew.jpg"] {
            let a = h.ask(&Ask { path: photo(n), small: true, faces: Some(Look::Twice), ..Ask::default() });
            assert!(matches!(a.faces, Some(Ok(_))));
        }
    }
    let took = start.elapsed();
    // Other tests start helpers too: the busiest is this one.
    let (now, most) = mf_core::helper::helper_ids().into_iter().map(memory).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    println!("{now:.0} MB now, {most:.0} MB at most, {took:?} for 16 photos");
    assert!(now <= 230.0 && most <= 260.0, "{now:.0} MB now, {most:.0} MB at most");
}
