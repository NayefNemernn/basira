//! The send desk: counts what will be sent and copies it into a folder, off the display thread.
use mf_app::send_desk::{SendAnswer, SendAsk, SendDesk, Summary, MOST_FILES};
use mf_core::chosen::What;
use mf_core::copies::CopyDone;
use mf_core::library::Library;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const PASSWORD: &str = "test pass";

struct Place { _dir: tempfile::TempDir, db: PathBuf, root: PathBuf, out: PathBuf }

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}
fn place(files: &[(&str, &[u8])]) -> Place {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Archive");
    std::fs::create_dir(&root).unwrap();
    for (rel, bytes) in files { write(&root, rel, bytes); }
    let db = dir.path().join("lib.db");
    let mut lib = Library::create(&db, PASSWORD).unwrap();
    let id = lib.add_root(&root, None).unwrap();
    mf_core::scan::list(&mut lib, id, &AtomicBool::new(false), &|_| {}).unwrap();
    let out = dir.path().join("USB");
    std::fs::create_dir(&out).unwrap();
    Place { _dir: dir, db, root, out }
}
fn desk(p: &Place) -> SendDesk { SendDesk::start(p.db.clone(), PASSWORD.into()) }
/// Every answer to question `id` until `last` accepts one; all of them, in order.
fn until(desk: &SendDesk, id: u64, last: impl Fn(&SendAnswer) -> bool) -> Vec<SendAnswer> {
    let start = Instant::now();
    let mut got = Vec::new();
    loop {
        for (n, a) in desk.answers() {
            if n == id {
                let end = last(&a);
                got.push(a);
                if end { return got; }
            }
        }
        assert!(start.elapsed().as_secs() < 30, "no answer: {got:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn summary(desk: &SendDesk, what: What) -> Summary {
    let id = desk.ask(SendAsk::Look(what));
    match until(desk, id, |a| matches!(a, SendAnswer::Ready(_) | SendAnswer::Failed(_))).pop() {
        Some(SendAnswer::Ready(s)) => s,
        other => panic!("{other:?}"),
    }
}
fn copied(answers: &[SendAnswer]) -> CopyDone {
    match answers.last() {
        Some(SendAnswer::Copied(d)) => d.clone(),
        other => panic!("{other:?}"),
    }
}
fn no_part_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |d| d.flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".part")))
}

#[test]
fn look_counts_everything() {
    let p = place(&[("Trip/a.jpg", b"aa"), ("Trip/b.heic", b"bbb"), ("Trip/c.mp4", b"cccc"), ("Trip/d.pdf", b"d"), ("Trip/day 2/e.jpg", b"e")]);
    let d = desk(&p);
    let s = summary(&d, What::Folder { root: 1, rel: "Trip".into() });
    assert_eq!((s.title.as_str(), s.files, s.bytes, s.away, s.cloud), ("Trip", 5, 11, 0, 0));
    assert_eq!((s.as_they_are, s.cannot_clean), (2, 1), "video and document; the HEIC");
    // An event offers its whole folder when that holds more.
    let lib = Library::open(&p.db, PASSWORD).unwrap();
    let row = mf_core::rows::library_rows(&lib, 0, 10).unwrap().into_iter().find(|r| r.folder == "Trip").unwrap();
    let s = summary(&d, What::Event(row));
    assert_eq!(s.files, 4);
    let offer = s.folder.unwrap();
    assert_eq!((offer.title.as_str(), offer.files), ("Trip", 5));
    assert_eq!(offer.what, What::Folder { root: 1, rel: "Trip".into() });
}

#[test]
fn folder_copy_reports_progress_and_end() {
    let p = place(&[("a.jpg", b"a"), ("b.jpg", b"b"), ("c.jpg", b"c")]);
    let d = desk(&p);
    let id = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    let answers = until(&d, id, |a| matches!(a, SendAnswer::Copied(_) | SendAnswer::Failed(_)));
    assert!(answers.iter().any(|a| matches!(a, SendAnswer::Copying { all: 3, .. })), "{answers:?}");
    let done = copied(&answers);
    assert_eq!((done.copied, done.failed, done.stopped), (3, 0, false));
    assert_eq!(done.folder, p.out.join("Archive"));
    // Not enough space is said in words, and nothing is made.
    let id = d.ask(SendAsk::Folder { what: What::Files(vec![]), inside: p.out.join("nowhere"), clean: false });
    assert!(matches!(until(&d, id, |a| matches!(a, SendAnswer::Copied(_) | SendAnswer::Failed(_))).pop(), Some(SendAnswer::Failed(_))));
}

fn big_place() -> Place {
    let big = vec![1u8; 8 << 20];
    let files: Vec<(String, &[u8])> = (0..30).map(|i| (format!("film {i:02}.mov"), big.as_slice())).collect();
    place(&files.iter().map(|(n, b)| (n.as_str(), *b)).collect::<Vec<_>>())
}

#[test]
fn stop_ends_a_copy() {
    let p = big_place();
    let d = desk(&p);
    let id = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    until(&d, id, |a| matches!(a, SendAnswer::Copying { done, .. } if *done >= 1));
    d.ask(SendAsk::Stop);
    let done = copied(&until(&d, id, |a| matches!(a, SendAnswer::Copied(_) | SendAnswer::Failed(_))));
    assert!(done.stopped);
    assert!(done.copied < 30);
    assert!(no_part_files(&done.folder));
    let _ = &p.root;
}

#[test]
fn lock_ends_a_copy() {
    let p = big_place();
    let d = desk(&p);
    let id = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    until(&d, id, |a| matches!(a, SendAnswer::Copying { done, .. } if *done >= 1));
    // Locking drops the desk.
    let ended = d.ended();
    drop(d);
    let start = Instant::now();
    while !ended.load(std::sync::atomic::Ordering::Relaxed) {
        assert!(start.elapsed() < Duration::from_secs(5), "the copy did not stop");
        std::thread::sleep(Duration::from_millis(5));
    }
    let folder = p.out.join("Archive");
    let count = std::fs::read_dir(&folder).map_or(0, |d| d.count());
    assert!(count < 30, "{count}");
    assert!(no_part_files(&folder));
}

fn phone(d: &SendDesk, what: What, clean: bool) -> (u64, Vec<SendAnswer>) {
    let id = d.ask(SendAsk::Phone { what, smaller: false, clean, address: 0 });
    (id, until(d, id, |a| matches!(a, SendAnswer::Showing { .. } | SendAnswer::Failed(_))))
}
fn showing(answers: &[SendAnswer]) -> (Vec<Vec<bool>>, String) {
    match answers.last() {
        Some(SendAnswer::Showing { qr, link, .. }) => (qr.clone(), link.clone()),
        other => panic!("{other:?}"),
    }
}
/// The port of a link such as http://10.0.0.2:5123/TOKEN#KEY.
fn port_of(link: &str) -> std::net::SocketAddr {
    let host = link.strip_prefix("http://").unwrap().split('/').next().unwrap();
    let port: u16 = host.rsplit(':').next().unwrap().parse().unwrap();
    std::net::SocketAddr::from(([127, 0, 0, 1], port))
}
/// The phone's view: the names in the list, unlocked.
fn names_on_phone(link: &str) -> String {
    use std::io::{Read, Write};
    let (rest, key) = link.split_once('#').unwrap();
    let path = format!("/{}", rest.strip_prefix("http://").unwrap().split_once('/').unwrap().1);
    let host = rest.strip_prefix("http://").unwrap().split('/').next().unwrap().to_string();
    let ask = |p: &str, cookie: &str| {
        let mut s = std::net::TcpStream::connect(&host).unwrap();
        s.write_all(format!("GET {path}{p} HTTP/1.1\r\nCookie: s={cookie}\r\n\r\n").as_bytes()).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&all[..end]).into_owned(), all[end + 4..].to_vec())
    };
    let (head, _) = ask("/hello", "");
    let cookie = head.split("s=").nth(1).unwrap().split(';').next().unwrap().to_string();
    let (_, body) = ask("/list", &cookie);
    let key = mf_send::lock::Key::from_text(key).unwrap();
    String::from_utf8(mf_send::lock::open(&key, mf_send::lock::What::List, 0, 0, true, &body).unwrap()).unwrap()
}
fn local_desk(p: &Place) -> SendDesk {
    let d = desk(p);
    d.allow_phones(true);
    d.use_addresses(vec![std::net::Ipv4Addr::LOCALHOST]);
    d
}

#[test]
fn off_in_settings_starts_nothing() {
    let p = place(&[("a.jpg", b"a")]);
    let d = desk(&p);
    d.use_addresses(vec![std::net::Ipv4Addr::LOCALHOST]);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    assert!(matches!(answers.last(), Some(SendAnswer::Failed(_))), "{answers:?}");
    assert!(!answers.iter().any(|a| matches!(a, SendAnswer::Showing { .. })));
}

#[test]
fn lock_stops_sending() {
    let p = place(&[("a.jpg", b"a")]);
    let d = local_desk(&p);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    let (_, link) = showing(&answers);
    let addr = port_of(&link);
    assert!(std::net::TcpStream::connect(addr).is_ok(), "listening while the code is shown");
    drop(d);
    let start = Instant::now();
    while std::net::TcpStream::connect(addr).is_ok() {
        assert!(start.elapsed() < Duration::from_secs(1), "still listening after Lock");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stop_and_a_new_look_stop_sending() {
    let p = place(&[("a.jpg", b"a")]);
    let d = local_desk(&p);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    let addr = port_of(&showing(&answers).1);
    d.ask(SendAsk::Stop);
    let start = Instant::now();
    while std::net::TcpStream::connect(addr).is_ok() {
        assert!(start.elapsed() < Duration::from_secs(1), "still listening after Stop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn too_many_files_are_refused_before_starting() {
    let names: Vec<String> = (0..MOST_FILES + 1).map(|i| format!("p{i}.jpg")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"x".as_slice())).collect();
    let p = place(&files);
    let d = local_desk(&p);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    assert!(matches!(answers.last(), Some(SendAnswer::Failed(why)) if why.contains("2,000")), "{answers:?}");
}

#[test]
fn photos_that_cannot_be_cleaned_are_left_out() {
    let p = place(&[("keep.mp4", b"film"), ("phone.heic", b"heic"), ("Secret.jpg", b"not really a jpeg")]);
    let d = local_desk(&p);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, true);
    let list = names_on_phone(&showing(&answers).1);
    assert!(list.contains("keep.mp4"), "{list}");
    assert!(!list.contains("phone.heic"), "{list}");
    assert!(!list.contains("Secret.jpg"), "a photo that cannot be cleaned is left out: {list}");
    // Without cleaning, everything goes.
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    let list = names_on_phone(&showing(&answers).1);
    assert!(list.contains("phone.heic") && list.contains("Secret.jpg"), "{list}");
}

#[test]
fn qr_code_reads_back_as_the_link() {
    let p = place(&[("a.jpg", b"a")]);
    let d = local_desk(&p);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    let (qr, link) = showing(&answers);
    assert!(link.starts_with("http://127.0.0.1:"));
    assert_eq!(qr, mf_send::qr::qr(&link));
    assert!(qr.len() >= 25 + 8);
}

#[test]
fn the_panel_hears_when_the_phone_connects() {
    let p = place(&[("a.jpg", b"a")]);
    let d = local_desk(&p);
    let (id, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    names_on_phone(&showing(&answers).1);
    until(&d, id, |a| matches!(a, SendAnswer::State(s) if s.connected));
}

/// The status of one request for piece 0 of file 0, as the phone that said hello.
fn first_piece_status(link: &str) -> u16 {
    use std::io::{Read, Write};
    let rest = link.split('#').next().unwrap().strip_prefix("http://").unwrap();
    let (host, token) = rest.split_once('/').unwrap();
    let ask = |p: &str, cookie: &str| {
        let mut s = std::net::TcpStream::connect(host).unwrap();
        s.write_all(format!("GET /{token}{p} HTTP/1.1\r\nCookie: s={cookie}\r\n\r\n").as_bytes()).unwrap();
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        String::from_utf8_lossy(&all[..all.len().min(2000)]).into_owned()
    };
    let head = ask("/hello", "");
    let cookie = head.split("s=").nth(1).unwrap().split(';').next().unwrap().to_string();
    let answer = ask("/f/0/0", &cookie);
    answer.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
}

#[test]
fn a_file_changed_after_the_code_is_refused() {
    let p = place(&[("film.mp4", b"first version")]);
    let d = local_desk(&p);
    let (_, answers) = phone(&d, What::Folder { root: 1, rel: String::new() }, false);
    let link = showing(&answers).1;
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::write(p.root.join("film.mp4"), b"second, longer version").unwrap();
    assert_eq!(first_piece_status(&link), 410, "a changed file must not be sent as a mix");
}

#[test]
fn counting_answers_while_a_copy_runs() {
    let p = big_place();
    let d = desk(&p);
    let copy = d.ask(SendAsk::Folder { what: What::Folder { root: 1, rel: String::new() }, inside: p.out.clone(), clean: false });
    until(&d, copy, |a| matches!(a, SendAnswer::Copying { done, .. } if *done >= 1));
    let look = d.ask(SendAsk::Look(What::Files(vec![1])));
    let start = Instant::now();
    loop {
        let answers = d.answers();
        assert!(!answers.iter().any(|(n, a)| *n == copy && matches!(a, SendAnswer::Copied(_))), "the count waited for the copy to end");
        if answers.iter().any(|(n, a)| *n == look && matches!(a, SendAnswer::Ready(_))) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2));
    }
    d.ask(SendAsk::Stop);
}
