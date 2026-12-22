//! All network code is in mf-send. Basira's other parts cannot open a connection.
use std::path::Path;

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { rust_files(&p, out); } else if p.extension().is_some_and(|x| x == "rs") { out.push(p); }
    }
}

#[test]
fn network_code_lives_only_in_mf_send() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for name in ["mf-core", "mf-app", "mf-speedtest"] {
        let mut files = Vec::new();
        rust_files(&crates.join(name).join("src"), &mut files);
        assert!(!files.is_empty());
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            for bad in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "tokio::net", "socket2", "reqwest", "ureq", "hyper::", "mio::net"] {
                assert!(!text.contains(bad), "{} uses {bad}", f.display());
            }
        }
        let manifest = std::fs::read_to_string(crates.join(name).join("Cargo.toml")).unwrap();
        for bad in ["reqwest", "ureq", "hyper", "tokio", "socket2", "mio", "curl", "if-addrs"] {
            assert!(!manifest.lines().any(|l| l.trim_start().starts_with(bad)), "{name} depends on {bad}");
        }
    }
}
