//! The server for one phone: secret link, one phone, locked pieces, time limit.
use mf_send::lock::{open, Key, What};
use mf_send::{start, Item, ItemKind, ReadSeek, Sending, Source};
use std::io::{self, Cursor, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NAME: &str = "Secret Base Khaled.jpg";
const PIECE: usize = 1 << 20;

struct Files {
    files: Vec<(String, Vec<u8>)>,
    gone: Mutex<Vec<usize>>,
}
impl Source for Files {
    fn list(&self) -> Vec<Item> {
        self.files.iter().map(|(n, b)| Item { name: n.clone(), bytes: b.len() as u64, kind: ItemKind::Photo }).collect()
    }
    fn preview(&self, i: usize) -> Option<Vec<u8>> {
        Some(format!("preview of {i}").into_bytes())
    }
    fn open(&self, i: usize) -> io::Result<(Box<dyn ReadSeek>, u64)> {
        if self.gone.lock().unwrap().contains(&i) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let b = self.files[i].1.clone();
        let n = b.len() as u64;
        Ok((Box::new(Cursor::new(b)), n))
    }
}
/// A recognisable content, so it can be looked for in the traffic.
fn content(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| b"CONTENT-"[i % 8] ^ seed.wrapping_mul((i / 8) as u8 & 1)).collect()
}
fn files(n: usize) -> Arc<Files> {
    let mut files = vec![(NAME.to_string(), content(PIECE + 1000, 0))];
    for i in 1..n {
        files.push((format!("photo {i}.jpg"), content(100 + i, 0)));
    }
    Arc::new(Files { files, gone: Mutex::default() })
}
fn begin(source: Arc<Files>, life: Duration) -> (Sending, Link) {
    let s = start(source, Ipv4Addr::LOCALHOST, life).unwrap();
    let link = Link::parse(&s.link());
    (s, link)
}

struct Link { addr: SocketAddr, token: String, key: Key }
impl Link {
    fn parse(link: &str) -> Link {
        let rest = link.strip_prefix("http://").unwrap();
        let (host, rest) = rest.split_once('/').unwrap();
        let (token, key) = rest.split_once('#').unwrap();
        Link { addr: host.parse().unwrap(), token: token.into(), key: Key::from_text(key).unwrap() }
    }
}
struct Answer { status: u16, head: String, body: Vec<u8> }
/// Sends one request; `None` if the server closed without a word.
fn get_at(addr: SocketAddr, path: &str, cookie: Option<&str>) -> Option<Answer> {
    let mut s = TcpStream::connect(addr).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let cookie = cookie.map_or(String::new(), |c| format!("Cookie: s={c}\r\n"));
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n{cookie}\r\n").as_bytes()).ok()?;
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    if all.is_empty() {
        return None;
    }
    let end = all.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&all[..end]).into_owned();
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some(Answer { status, head, body: all[end + 4..].to_vec() })
}
fn get(l: &Link, path: &str, cookie: Option<&str>) -> Option<Answer> {
    get_at(l.addr, &format!("/{}{path}", l.token), cookie)
}
fn hello(l: &Link, cookie: Option<&str>) -> Option<String> {
    let a = get(l, "/hello", cookie)?;
    if a.status != 200 {
        return None;
    }
    let line = a.head.lines().find(|h| h.to_ascii_lowercase().starts_with("set-cookie:"))?;
    Some(line.split_once("s=")?.1.split(';').next()?.to_string())
}
fn piece(l: &Link, cookie: &str, n: usize, p: u64) -> Option<(bool, Vec<u8>)> {
    let a = get(l, &format!("/f/{n}/{p}"), Some(cookie))?;
    if a.status != 200 {
        return None;
    }
    let last = a.body[0] == 1;
    Some((last, open(&l.key, What::File, n as u32, p, last, &a.body[1..])?))
}
fn whole(l: &Link, cookie: &str, n: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for p in 0.. {
        let (last, bytes) = piece(l, cookie, n, p)?;
        out.extend(bytes);
        if last { return Some(out); }
    }
    None
}

#[test]
fn wrong_or_missing_token_gets_no_answer() {
    let (_s, l) = begin(files(2), Duration::from_secs(60));
    let mut wrong = l.token.clone().into_bytes();
    wrong[0] = if wrong[0] == b'a' { b'b' } else { b'a' };
    let wrong = String::from_utf8(wrong).unwrap();
    for path in ["/".to_string(), "/hello".into(), format!("/{wrong}"), format!("/{wrong}/hello"), format!("/{}x", l.token), "/favicon.ico".into()] {
        assert!(get_at(l.addr, &path, None).is_none(), "{path}");
    }
    assert_eq!(get(&l, "", None).unwrap().status, 200, "the right link opens the page");
}

#[test]
fn only_numbers_in_the_list_can_be_asked_for() {
    let (_s, l) = begin(files(48), Duration::from_secs(60));
    let c = hello(&l, None).unwrap();
    assert!(get(&l, "/p/47", Some(&c)).is_some());
    for path in ["/p/48", "/p/-1", "/p/+1", "/p/01", "/p/../x", "/p/%2e%2e", "/f/48/0", "/f/0/-1", "/f/../../x", "/f/0", "/p/1/2", "/list/x", "/p/99999999999999999999"] {
        assert!(get(&l, path, Some(&c)).is_none(), "{path}");
    }
}

#[test]
fn opening_the_page_does_not_take_the_place() {
    let (s, l) = begin(files(2), Duration::from_secs(60));
    assert_eq!(get(&l, "", None).unwrap().status, 200);
    assert_eq!(get(&l, "", None).unwrap().status, 200);
    assert!(!s.state().connected);
    assert!(hello(&l, None).is_some());
    assert!(s.state().connected);
}

#[test]
fn second_phone_is_refused_first_continues() {
    let (_s, l) = begin(files(2), Duration::from_secs(60));
    let first = hello(&l, None).unwrap();
    let second = get(&l, "/hello", None).unwrap();
    assert_eq!(second.status, 409, "another phone is connected");
    assert!(get(&l, "/list", None).is_none());
    assert!(get(&l, "/list", Some("00112233445566778899aabbccddeeff")).is_none());
    // The first phone lost its connection and comes back: still welcome.
    assert_eq!(hello(&l, Some(&first)).as_deref(), Some(first.as_str()));
    let list = get(&l, "/list", Some(&first)).unwrap();
    let text = open(&l.key, What::List, 0, 0, true, &list.body).unwrap();
    assert!(String::from_utf8(text).unwrap().contains("Secret Base Khaled"));
    assert_eq!(whole(&l, &first, 1).unwrap(), content(101, 0));
}

/// Passes everything between a client and the server on, and keeps a copy of all of it.
fn recorder(to: SocketAddr) -> (SocketAddr, Arc<Mutex<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<u8>>> = Arc::default();
    let all = seen.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let server = TcpStream::connect(to).unwrap();
            for (mut from, mut into) in [(client.try_clone().unwrap(), server.try_clone().unwrap()), (server, client)] {
                let all = all.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 65536];
                    while let Ok(n) = from.read(&mut buf) {
                        if n == 0 { break; }
                        all.lock().unwrap().extend_from_slice(&buf[..n]);
                        if into.write_all(&buf[..n]).is_err() { break; }
                    }
                    let _ = into.shutdown(std::net::Shutdown::Write);
                });
            }
        }
    });
    (addr, seen)
}
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn traffic_shows_no_name_no_content_no_key() {
    let (_s, direct) = begin(files(3), Duration::from_secs(60));
    let (addr, seen) = recorder(direct.addr);
    let l = Link { addr, token: direct.token.clone(), key: direct.key.clone() };
    get(&l, "", None).unwrap();
    let c = hello(&l, None).unwrap();
    get(&l, "/list", Some(&c)).unwrap();
    get(&l, "/p/0", Some(&c)).unwrap();
    assert_eq!(whole(&l, &c, 0).unwrap(), content(PIECE + 1000, 0));
    assert_eq!(whole(&l, &c, 2).unwrap(), content(102, 0));
    let seen = seen.lock().unwrap().clone();
    assert!(seen.len() > PIECE, "the file went through the recorder");
    assert!(!contains(&seen, b"Secret Base"));
    assert!(!contains(&seen, b"photo 1"));
    assert!(!contains(&seen, b"CONTENT-CONTENT-"));
    assert!(!contains(&seen, b"preview of"));
    assert!(!contains(&seen, l.key.text().as_bytes()));
}

#[test]
fn time_over_stops_new_files_and_ends_the_running_one() {
    let (s, l) = begin(files(3), Duration::from_millis(1500));
    let c = hello(&l, None).unwrap();
    let (last, _) = piece(&l, &c, 0, 0).unwrap();
    assert!(!last);
    std::thread::sleep(Duration::from_millis(1700));
    assert!(get(&l, "/f/1/0", Some(&c)).is_none(), "no new file after the time");
    assert!(get(&l, "/list", Some(&c)).is_none());
    assert!(get(&l, "", None).is_none());
    // The file on its way may finish, and then everything ends.
    let (last, _) = piece(&l, &c, 0, 1).unwrap();
    assert!(last);
    let start = Instant::now();
    while !s.state().ended {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(s.state().sent, 1);
    let start = Instant::now();
    while TcpStream::connect(l.addr).is_ok() {
        assert!(start.elapsed() < Duration::from_secs(1), "the port is closed soon after");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stop_closes_the_port_at_once() {
    let (s, l) = begin(files(2), Duration::from_secs(60));
    assert!(TcpStream::connect(l.addr).is_ok());
    let start = Instant::now();
    s.stop();
    assert!(start.elapsed() < Duration::from_millis(500));
    assert!(TcpStream::connect(l.addr).is_err());
}

#[test]
fn a_file_that_vanishes_fails_alone() {
    let source = files(3);
    let (s, l) = begin(source.clone(), Duration::from_secs(60));
    let c = hello(&l, None).unwrap();
    source.gone.lock().unwrap().push(1);
    assert_eq!(get(&l, "/f/1/0", Some(&c)).unwrap().status, 410);
    assert_eq!(whole(&l, &c, 2).unwrap(), content(102, 0));
    assert_eq!(s.state().sent, 1);
}

#[test]
fn slow_and_silent_clients_do_not_block_the_phone() {
    let (_s, l) = begin(files(2), Duration::from_secs(60));
    let c = hello(&l, None).unwrap();
    // Many connections that never say anything, and one that sends very slowly.
    let silent: Vec<TcpStream> = (0..20).filter_map(|_| TcpStream::connect(l.addr).ok()).collect();
    let mut slow = TcpStream::connect(l.addr).unwrap();
    let _ = slow.write_all(b"GET /");
    let start = Instant::now();
    let got = (0..40).find_map(|_| {
        let a = get(&l, "/list", Some(&c));
        if a.is_none() { std::thread::sleep(Duration::from_millis(250)); }
        a
    });
    assert!(got.is_some(), "the phone got its list");
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    drop(silent);
}

#[test]
fn every_answer_has_the_safety_headers() {
    let (_s, l) = begin(files(2), Duration::from_secs(60));
    let page = get(&l, "", None).unwrap();
    let c = hello(&l, None).unwrap();
    for a in [page, get(&l, "/list", Some(&c)).unwrap(), get(&l, "/p/0", Some(&c)).unwrap(), get(&l, "/f/1/0", Some(&c)).unwrap(), get(&l, "/hello", None).unwrap()] {
        let h = a.head.to_ascii_lowercase();
        assert!(h.contains("content-security-policy: default-src 'none'"), "{h}");
        assert!(h.contains("cache-control: no-store"));
        assert!(h.contains("referrer-policy: no-referrer"));
        assert!(h.contains("x-content-type-options: nosniff"));
    }
}
