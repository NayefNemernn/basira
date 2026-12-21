//! Finds the AI files that come with the program.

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
        ai.runtime.is_file() && ["yunet.onnx", "sface.onnx"].iter().all(|m| ai.models.join(m).is_file())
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
