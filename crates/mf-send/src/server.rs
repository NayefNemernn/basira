//! A very small web server for one phone: `GET` only, a few fixed addresses, short time
//! limits, bound only to the chosen private address, and gone after `life`.

use crate::lock::{random, seal, Key, What};
use crate::{Item, ItemKind, Source};
use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Files are sent in pieces of this size.
pub const PIECE: usize = 1 << 20;
/// The longest request taken.
const MOST_REQUEST: usize = 4096;
/// The whole request must arrive within this.
const REQUEST_TIME: Duration = Duration::from_secs(5);
/// A connection that makes no progress for this long is closed.
const SILENCE: Duration = Duration::from_secs(30);
const CONNECTIONS: usize = 8;
/// After the time is over, a file on its way may finish within this.
const GRACE: Duration = Duration::from_secs(5 * 60);

const HEADERS: &str = "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
X-Frame-Options: DENY\r\nCross-Origin-Resource-Policy: same-origin\r\nConnection: close\r\n";
/// Answers other than the page itself may not run or show anything.
const STRICT: &str = "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// What the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SendState {
    pub connected: bool,
    /// Files sent to the end.
    pub sent: usize,
    pub left: Duration,
    pub ended: bool,
}

struct Inner {
    source: Arc<dyn Source>,
    items: Vec<Item>,
    token: String,
    key: Key,
    nonce: String,
    page: String,
    deadline: Instant,
    stop: AtomicBool,
    open: AtomicUsize,
    phone: Mutex<Phone>,
}

#[derive(Default)]
struct Phone {
    cookie: Option<String>,
    /// Files whose first piece went before the time was over, and those sent to the end.
    started: HashSet<usize>,
    sent: HashSet<usize>,
}

impl Inner {
    fn phone(&self) -> MutexGuard<'_, Phone> {
        self.phone.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn over(&self) -> bool {
        Instant::now() >= self.deadline
    }
    /// Nothing more will be served.
    fn ended(&self) -> bool {
        if self.stop.load(Ordering::Relaxed) {
            return true;
        }
        if !self.over() {
            return false;
        }
        let p = self.phone();
        Instant::now() >= self.deadline + GRACE || p.started.iter().all(|f| p.sent.contains(f))
    }
}

pub struct Sending {
    inner: Arc<Inner>,
    addr: SocketAddr,
    accept: Option<JoinHandle<()>>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The same for equal texts, in a time that does not tell where they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Starts serving `source` on `address`, on a free port, for `life`.
pub fn start(source: Arc<dyn Source>, address: Ipv4Addr, life: Duration) -> io::Result<Sending> {
    let listener = TcpListener::bind((address, 0))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let nonce = hex(&random::<16>());
    let page = crate::page::page(&nonce);
    let items = source.list();
    let inner = Arc::new(Inner {
        source,
        items,
        token: hex(&random::<16>()),
        key: Key::new(),
        nonce,
        page,
        deadline: Instant::now() + life,
        stop: AtomicBool::new(false),
        open: AtomicUsize::new(0),
        phone: Mutex::default(),
    });
    let shared = inner.clone();
    let accept = std::thread::Builder::new().name("send".into()).spawn(move || accept_loop(&shared, listener))?;
    Ok(Sending { inner, addr, accept: Some(accept) })
}

impl Sending {
    /// `http://ADDRESS:PORT/TOKEN#KEY`. The key after `#` never leaves the phone.
    pub fn link(&self) -> String {
        format!("http://{}/{}#{}", self.addr, self.inner.token, self.inner.key.text())
    }

    pub fn state(&self) -> SendState {
        let p = self.inner.phone();
        let connected = p.cookie.is_some();
        let sent = p.sent.len();
        drop(p);
        SendState { connected, sent, left: self.inner.deadline.saturating_duration_since(Instant::now()), ended: self.inner.ended() }
    }

    /// Closes the port at once. A piece being written is cut off.
    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        self.inner.stop.store(true, Ordering::Relaxed);
        if let Some(a) = self.accept.take() {
            let _ = a.join();
        }
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.end();
    }
}

fn accept_loop(inner: &Arc<Inner>, listener: TcpListener) {
    while !inner.ended() {
        match listener.accept() {
            Ok((stream, _)) => {
                if inner.open.load(Ordering::Relaxed) >= CONNECTIONS {
                    drop(stream);
                    continue;
                }
                inner.open.fetch_add(1, Ordering::Relaxed);
                let inner = inner.clone();
                let spawned = std::thread::Builder::new().name("send-connection".into()).spawn(move || {
                    let _ = serve(&inner, stream);
                    inner.open.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_err() {
                    // The closure, and with it the count, was dropped unrun.
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    // The listener is dropped here: the port is closed.
}

/// The request's path and its `s` cookie, or `None` for anything that is not a short, complete `GET`.
fn read_request(stream: &mut TcpStream) -> Option<(String, Option<String>)> {
    let start = Instant::now();
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = REQUEST_TIME.checked_sub(start.elapsed())?;
        stream.set_read_timeout(Some(left.max(Duration::from_millis(1)))).ok()?;
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MOST_REQUEST {
            return None;
        }
    }
    let text = std::str::from_utf8(&buf).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" {
        return None;
    }
    let path = first.next()?.to_string();
    let cookie = lines
        .filter_map(|l| l.split_once(':'))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("cookie"))
        .flat_map(|(_, v)| v.split(';').map(str::trim).collect::<Vec<_>>())
        .find_map(|c| c.strip_prefix("s=").map(str::to_string));
    Some((path, cookie))
}

/// A number written plainly: digits only, no sign, no leading zero.
fn number(text: &str) -> Option<u64> {
    let ok = !text.is_empty() && text.len() <= 15 && text.bytes().all(|b| b.is_ascii_digit()) && (text == "0" || !text.starts_with('0'));
    ok.then(|| text.parse().ok()).flatten()
}

fn answer(stream: &mut TcpStream, status: &str, kind: &str, policy: &str, extra: &str, body: &[u8]) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nContent-Security-Policy: {policy}\r\n{HEADERS}{extra}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    for part in body.chunks(64 * 1024) {
        stream.write_all(part)?;
    }
    stream.flush()
}

fn json_text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || "<>&\u{2028}\u{2029}".contains(c) => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list_json(items: &[Item], left: Duration) -> String {
    let files: Vec<String> = items
        .iter()
        .map(|i| {
            let k = match i.kind {
                ItemKind::Photo => "p",
                ItemKind::Video => "v",
                ItemKind::Other => "o",
            };
            format!("{{\"n\":{},\"b\":{},\"k\":\"{k}\"}}", json_text(&i.name), i.bytes)
        })
        .collect();
    format!("{{\"left\":{},\"piece\":{PIECE},\"files\":[{}]}}", left.as_secs(), files.join(","))
}

const OCTETS: &str = "application/octet-stream";

fn serve(inner: &Inner, mut stream: TcpStream) -> io::Result<()> {
    // On some systems the connection takes the listener's non-blocking mode.
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(SILENCE))?;
    let Some((path, cookie)) = read_request(&mut stream) else { return Ok(()) };
    if inner.stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let parts: Vec<&str> = path.strip_prefix('/').unwrap_or("").split('/').collect();
    if !parts.first().is_some_and(|t| same(t, &inner.token)) {
        return Ok(());
    }
    let over = inner.over();
    let is_phone = |inner: &Inner| {
        let p = inner.phone();
        matches!((&p.cookie, &cookie), (Some(a), Some(b)) if same(a, b))
    };
    match parts[1..] {
        [] if !over => {
            let policy = format!(
                "default-src 'none'; script-src 'nonce-{n}'; style-src 'nonce-{n}'; img-src blob:; media-src blob:; connect-src 'self'; \
                 frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
                n = inner.nonce
            );
            answer(&mut stream, "200 OK", "text/html; charset=utf-8", &policy, "", inner.page.as_bytes())
        }
        ["hello"] if !over => {
            let mut p = inner.phone();
            let welcome = match (&p.cookie, &cookie) {
                (None, _) => {
                    let c = hex(&random::<16>());
                    p.cookie = Some(c.clone());
                    Some(c)
                }
                (Some(a), Some(b)) if same(a, b) => Some(a.clone()),
                _ => None,
            };
            drop(p);
            match welcome {
                Some(c) => {
                    let set = format!("Set-Cookie: s={c}; Path=/{}; HttpOnly; SameSite=Strict\r\n", inner.token);
                    answer(&mut stream, "200 OK", "text/plain", STRICT, &set, b"ok")
                }
                None => answer(&mut stream, "409 Conflict", "text/plain", STRICT, "", b"another phone"),
            }
        }
        ["list"] if !over && is_phone(inner) => {
            let json = list_json(&inner.items, inner.deadline.saturating_duration_since(Instant::now()));
            let body = seal(&inner.key, What::List, 0, 0, true, json.as_bytes());
            answer(&mut stream, "200 OK", OCTETS, STRICT, "", &body)
        }
        ["p", n] if !over && is_phone(inner) => {
            let Some(n) = number(n).map(|n| n as usize).filter(|n| *n < inner.items.len()) else { return Ok(()) };
            match inner.source.preview(n) {
                Some(bytes) => answer(&mut stream, "200 OK", OCTETS, STRICT, "", &seal(&inner.key, What::Preview, n as u32, 0, true, &bytes)),
                None => answer(&mut stream, "204 No Content", OCTETS, STRICT, "", &[]),
            }
        }
        ["f", n, p] if is_phone(inner) => {
            let Some(n) = number(n).map(|n| n as usize).filter(|n| *n < inner.items.len()) else { return Ok(()) };
            let Some(p) = number(p).filter(|p| *p < 1 << 40) else { return Ok(()) };
            // After the time, only a file already on its way may go on.
            if over && (p == 0 || !inner.phone().started.contains(&n) || inner.ended()) {
                return Ok(());
            }
            let piece = match read_piece(inner.source.as_ref(), n, p) {
                Ok(Some(piece)) => piece,
                Ok(None) => return Ok(()),
                Err(_) => return answer(&mut stream, "410 Gone", "text/plain", STRICT, "", b"gone"),
            };
            let (last, bytes) = piece;
            if p == 0 {
                inner.phone().started.insert(n);
            }
            let mut body = vec![last as u8];
            body.extend(seal(&inner.key, What::File, n as u32, p, last, &bytes));
            answer(&mut stream, "200 OK", OCTETS, STRICT, "", &body)?;
            if last {
                inner.phone().sent.insert(n);
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Piece `p` of file `n`, and whether it is the last. `None` when the file has no such piece.
fn read_piece(source: &dyn Source, n: usize, p: u64) -> io::Result<Option<(bool, Vec<u8>)>> {
    let (mut file, len) = source.open(n)?;
    let from = p * PIECE as u64;
    if from > len || (from == len && len > 0) {
        return Ok(None);
    }
    let size = (len - from).min(PIECE as u64) as usize;
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = vec![0u8; size];
    // A file that became shorter fails here, rather than going out cut.
    file.read_exact(&mut bytes)?;
    Ok(Some((from + size as u64 >= len, bytes)))
}
