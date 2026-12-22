//! A trial on real phones: serves the photos of a folder and made-up videos of 50, 200, 500 and
//! 1,000 MB, and shows the QR code in the terminal.
//!
//! Usage: send-trial PHOTO_FOLDER [--local] [--videos]
//! --local serves on 127.0.0.1, for a browser on this computer. --videos adds the made-up videos
//! (written to a new temporary folder, removed at the end).

use mf_send::{addresses, start, Item, ItemKind, ReadSeek, Source};
use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct Folder {
    files: Vec<(PathBuf, Item)>,
}

impl Source for Folder {
    fn list(&self) -> Vec<Item> {
        self.files.iter().map(|f| f.1.clone()).collect()
    }
    fn preview(&self, i: usize) -> Option<Vec<u8>> {
        let (path, item) = self.files.get(i)?;
        // The trial has no preview maker: small photos are their own preview.
        (item.kind == ItemKind::Photo && item.bytes < 3_000_000).then(|| std::fs::read(path).ok()).flatten()
    }
    fn open(&self, i: usize) -> io::Result<(Box<dyn ReadSeek>, u64)> {
        let path = &self.files.get(i).ok_or(io::ErrorKind::NotFound)?.0;
        let f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        Ok((Box::new(f), len))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("Usage: send-trial PHOTO_FOLDER [--local] [--videos]");
        std::process::exit(2);
    };
    let mut files = Vec::new();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder).expect("the folder cannot be read").flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries.into_iter().filter(|p| p.is_file()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        let kind = if [".jpg", ".jpeg", ".png", ".webp", ".heic"].iter().any(|e| lower.ends_with(e)) {
            ItemKind::Photo
        } else if [".mp4", ".mov", ".m4v"].iter().any(|e| lower.ends_with(e)) {
            ItemKind::Video
        } else {
            ItemKind::Other
        };
        let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        files.push((path, Item { name, bytes, kind }));
    }
    let mut made = None;
    if args.iter().any(|a| a == "--videos") {
        let dir = std::env::temp_dir().join(format!("basira-trial-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("no temporary folder");
        for mb in [50u64, 200, 500, 1000] {
            let path = dir.join(format!("made-up {mb} MB.mp4"));
            let f = std::fs::File::create(&path).expect("cannot write");
            f.set_len(mb * 1_000_000).expect("cannot write");
            files.push((path, Item { name: format!("made-up {mb} MB.mp4"), bytes: mb * 1_000_000, kind: ItemKind::Video }));
        }
        made = Some(dir);
    }
    let address = if args.iter().any(|a| a == "--local") {
        Ipv4Addr::LOCALHOST
    } else {
        match addresses().first() {
            Some(a) => *a,
            None => {
                eprintln!("This computer has no private network address. Connect to Wi-Fi or start the hotspot.");
                std::process::exit(1);
            }
        }
    };
    let count = files.len();
    let sending = start(Arc::new(Folder { files }), address, Duration::from_secs(600)).expect("cannot start");
    let link = sending.link();
    println!("{}", mf_send::qr::text_art(&mf_send::qr::qr(&link)));
    println!("{count} files. Link: {link}");
    loop {
        let s = sending.state();
        println!("connected: {}, sent: {}, {} s left", s.connected, s.sent, s.left.as_secs());
        if s.ended {
            break;
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    drop(sending);
    if let Some(dir) = made {
        for mb in [50u64, 200, 500, 1000] {
            let _ = std::fs::remove_file(dir.join(format!("made-up {mb} MB.mp4")));
        }
        let _ = std::fs::remove_dir(dir);
    }
}
