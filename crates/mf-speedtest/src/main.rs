//! Measures whether the approved design runs without lag. Thrown away after Plan 1.

mod checks;
mod compare;
mod fake;
mod report;
mod screen;

use report::{Measure, Report};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

pub const FILES: usize = 500_000;
pub const FACES: usize = 1_000_000;
/// The made-up library is encrypted like the real one, so search is measured with encryption on.
pub const PASSWORD: &str = "speed test password";

pub type Outcome = Result<(), Box<dyn std::error::Error>>;

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

pub fn measure(name: &str, value: f64, unit: &str, limit: Option<f64>) -> Measure {
    Measure { name: name.into(), value, unit: unit.into(), limit }
}

pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(2)
}

/// Runs one test as its own program, so one test's memory does not count against the next.
fn run_part(name: &str, home: &Path, report: &mut Report) {
    println!("\n{name}");
    let part = home.join("data").join(format!("part-{name}.txt"));
    let _ = std::fs::remove_file(&part);
    let status = std::env::current_exe().and_then(|me| {
        std::process::Command::new(me).arg(name).env("MF_HOME", home).env("MF_PART", &part).status()
    });
    match (std::fs::read_to_string(&part), status) {
        (Ok(lines), Ok(s)) if s.success() => report.read_lines(&lines),
        (_, s) => report.problems.push(format!("The \"{name}\" test stopped early ({s:?})")),
    }
}

fn computer(report: &mut Report) -> Outcome {
    let mut s = sysinfo::System::new()?;
    s.refresh_memory();
    s.refresh_cpu_all();
    report.fact("Processor", s.cpus().first().map_or("unknown", |c| c.brand()));
    report.fact("Cores the test may use", std::thread::available_parallelism().map_or(1, |n| n.get()));
    report.fact("Memory", format!("{:.1} GB", s.total_memory() as f64 / 1e9));
    report.fact("System", sysinfo::System::long_os_version().unwrap_or_default());
    report.fact("Drawing method", std::env::var("SLINT_BACKEND").unwrap_or("default".into()));
    report.fact("Library", format!("{FILES} files, {FACES} faces (made up)"));
    Ok(())
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let start = Instant::now();
    let home = std::env::var_os("MF_HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let data = home.join("data");
    std::fs::create_dir_all(&data)?;
    let mut report = Report::default();
    let command = std::env::args().nth(1).unwrap_or("all".into());
    match command.as_str() {
        "prepare" => checks::prepare(&data)?,
        "prepare-folder" => {
            let dir = std::env::args().nth(2).map(PathBuf::from).unwrap_or_else(|| home.join("test-folder"));
            let n = std::env::args().nth(3).and_then(|n| n.parse().ok()).unwrap_or(2000);
            fake::prepare_folder(&dir, n)?;
            println!("  {n} photos written to {}", dir.display());
            return Ok(true);
        }
        "scan-test" => {
            let dir = std::env::args().nth(2).map(PathBuf::from).unwrap_or_else(|| home.join("scan-test-folder"));
            std::fs::create_dir_all(&dir)?;
            checks::scan_test(&dir, &mut report)?;
            println!("\n{}", report.markdown());
            return Ok(report.passed());
        }
        "search" => checks::search(&data, &mut report)?,
        "face-load" => {
            checks::face_load(&data, &mut report)?;
            println!("\n{}", report.markdown());
            return Ok(report.passed());
        }
        // A library for measuring the app: 500,000 files, 1 million faces, 2,000 named people.
        "people-library" => {
            let dir = std::env::args().nth(2).map(PathBuf::from).unwrap_or_else(|| home.join("people-library"));
            std::fs::create_dir_all(&dir)?;
            checks::people_library(&dir)?;
            return Ok(true);
        }
        "compare-folder" => {
            let arg = |n: usize| std::env::args().nth(n).map(PathBuf::from);
            let (models, folder, out) = (arg(2).ok_or("models folder")?, arg(3).ok_or("photo folder")?, arg(4).ok_or("result file")?);
            compare::run_folder(&home, &models, &folder, &out)?;
            return Ok(true);
        }
        "ai" => checks::ai(&home, &data, &mut report)?,
        "compare-models" => {
            let arg = |n: usize| std::env::args().nth(n).map(PathBuf::from);
            let models = arg(2).ok_or("Give the folder with the models to compare")?;
            let base = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            let library = arg(3).unwrap_or_else(|| base.join("Library/Application Support/Basira/Library/library.db"));
            compare::run(&home, &models, &library, &base.join("Desktop/Basira model comparison.txt"))?;
            return Ok(true);
        }
        "screen" => screen::run(&home, &data, start, &mut report)?,
        "all" => {
            if !data.join("ready").exists() {
                println!("Making the test library. This happens once.");
                checks::prepare(&data)?;
            }
            computer(&mut report)?;
            for part in ["search", "ai", "screen"] {
                run_part(part, &home, &mut report);
            }
            let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs();
            let label = std::env::var("MF_LABEL").unwrap_or(std::env::consts::OS.into());
            let file = home.join("docs/results").join(format!("{label}-{secs}.md"));
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::write(&file, report.markdown())?;
            println!("\n{}\nResults saved to {}", report.markdown(), file.display());
        }
        other => return Err(format!("Unknown command: {other}. Use prepare, search, face-load, ai, screen or all.").into()),
    }
    if let Some(part) = std::env::var_os("MF_PART").filter(|_| command != "all") {
        std::fs::write(part, report.to_lines())?;
    }
    // A missed target is a result, not a crash. Only `all` gives the verdict.
    Ok(command != "all" || report.passed())
}

fn main() {
    match run() {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}
