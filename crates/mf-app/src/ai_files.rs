//! Finds the AI files that come with the program.

use mf_core::engine::{DETECTOR_FILE, MATCHER_FILE};
use mf_core::helper::AiFiles;
use std::path::Path;

/// The folder under vendor/runtime and the file name of ONNX Runtime on this system.
pub const RUNTIME: (&str, &str) = if cfg!(target_os = "macos") {
    ("mac", "libonnxruntime.dylib")
} else if cfg!(windows) {
    ("windows", "onnxruntime.dll")
} else if cfg!(target_arch = "aarch64") {
    ("linux-arm", "libonnxruntime.so")
} else {
    ("linux-x64", "libonnxruntime.so")
};

/// The AI files in `ai` beside the program. During development, when the program is in the
/// project's build folder, those in the project's `vendor` folder.
pub fn find(program_dir: &Path) -> Option<AiFiles> {
    let complete = |ai: &AiFiles| {
        ai.runtime.is_file() && [DETECTOR_FILE, MATCHER_FILE].iter().all(|m| ai.models.join(m).is_file())
    };
    let beside = program_dir.join("ai");
    let beside = AiFiles { runtime: beside.join(RUNTIME.1), models: beside };
    if complete(&beside) {
        return Some(beside);
    }
    // A build is in target/debug, target/release or target/<system>/release.
    let target = program_dir.ancestors().skip(1).take(2).find(|p| p.file_name().is_some_and(|n| n == "target"))?;
    let vendor = target.parent()?.join("vendor");
    let project = AiFiles { runtime: vendor.join("runtime").join(RUNTIME.0).join(RUNTIME.1), models: vendor.join("models") };
    complete(&project).then_some(project)
}

/// Checksums of the files Basira was made with.
const KNOWN: &str = include_str!("../../../tools/checksums.txt");

/// Compares each file with the one Basira was made with. The error names the first that differs.
/// Reads about 60 MB, so not on the display thread.
pub fn check(files: &AiFiles) -> Result<(), String> {
    let runtime = format!("{}/{}", RUNTIME.0, RUNTIME.1);
    for (name, path) in [
        (runtime.as_str(), files.runtime.clone()),
        (DETECTOR_FILE, files.models.join(DETECTOR_FILE)),
        (MATCHER_FILE, files.models.join(MATCHER_FILE)),
    ] {
        let known = KNOWN.lines().find_map(|l| l.strip_suffix(name)?.strip_suffix("  "));
        let sum = checksum(&path).map_err(|e| format!("{name} could not be read: {e}"))?;
        if known != Some(sum.as_str()) {
            return Err(format!("{name} is not the file Basira was made with"));
        }
    }
    Ok(())
}

fn checksum(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut sum = Sha256::new();
    let mut part = vec![0u8; 1 << 20];
    loop {
        match file.read(&mut part)? {
            0 => return Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => sum.update(&part[..n]),
        }
    }
}
