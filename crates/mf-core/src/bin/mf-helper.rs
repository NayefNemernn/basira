//! The helper on its own, for tests. `--crash NAME`, `--crash-faces NAME` and `--hang NAME`
//! make it fail on purpose when asked about a file with that name.

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let before = |ask: &mf_core::helper::Ask| {
        for pair in args.windows(2) {
            if ask.path.file_name() != Some(pair[1].as_os_str()) {
                continue;
            }
            match pair[0].to_str() {
                Some("--crash") => std::process::abort(),
                Some("--crash-faces") if ask.faces.is_some() => std::process::abort(),
                Some("--hang") => std::thread::sleep(std::time::Duration::from_secs(600)),
                _ => {}
            }
        }
    };
    std::process::exit(mf_core::helper::run_if_asked(&args, &before).unwrap_or(2));
}
