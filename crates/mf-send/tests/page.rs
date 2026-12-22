//! The phone page: made here, loads nothing from elsewhere, shows names only as text, and
//! unlocks exactly what the Rust side locked.
use mf_send::lock::{seal, Key, What};
use std::path::{Path, PathBuf};

fn phone() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("phone") }
fn read(name: &str) -> String { std::fs::read_to_string(phone().join(name)).unwrap() }
const FILES: [&str; 4] = ["index.html", "page.js", "words.js", "noble-ciphers.js"];

/// The text without `/*! … */` licence comments.
fn without_licences(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("/*!") {
        out.push_str(&rest[..at]);
        rest = rest[at..].find("*/").map_or("", |end| &rest[at + end + 2..]);
    }
    out.push_str(rest);
    out
}

#[test]
fn page_loads_nothing_from_elsewhere() {
    for f in FILES {
        let text = without_licences(&read(f)).to_ascii_lowercase();
        for bad in ["http:", "https:", "ftp:", "ws:", "wss:", "@import", "<link", "<iframe", "src=\"http", "importscripts"] {
            assert!(!text.contains(bad), "{f} has {bad}");
        }
        // "//" followed by a host name, such as //example.com.
        let b = text.as_bytes();
        for (i, w) in b.windows(2).enumerate() {
            if w == b"//" {
                let host: String = text[i + 2..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
                assert!(!(host.contains('.') && host.len() > 3 && !host.starts_with('.')), "{f} points to //{host}");
            }
        }
        assert!(f == "index.html" || !text.contains("</script"), "{f} would end the page's script early");
    }
}

#[test]
fn names_are_never_read_as_html() {
    for f in ["page.js", "words.js"] {
        let text = read(f);
        for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "new Function", "setAttribute(\"style", "srcdoc"] {
            assert!(!text.contains(bad), "{f} uses {bad}");
        }
    }
    // Names reach the screen only through textContent, the download name and the label.
    let page = read("page.js");
    assert!(page.contains("e.textContent = text"));
}

#[test]
fn the_cipher_file_is_the_published_one() {
    use sha2::Digest;
    let sum = sha2::Sha256::digest(std::fs::read(phone().join("noble-ciphers.js")).unwrap());
    let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    let list = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/checksums.txt")).unwrap();
    assert!(list.lines().any(|l| l == format!("{hex}  noble-ciphers.js")), "{hex}");
}

/// Runs the page's own unlocking in Node, on pieces locked here. Skipped where Node is missing.
#[test]
fn the_page_unlocks_what_rust_locked() {
    if std::process::Command::new("node").arg("--version").output().is_err() {
        eprintln!("Node is not installed: skipped");
        return;
    }
    let key = Key::new();
    let dir = tempfile_dir();
    let cases: Vec<(What, u32, u64, bool, Vec<u8>)> = vec![
        (What::List, 0, 0, true, "{\"files\":[]}".as_bytes().to_vec()),
        (What::Preview, 5, 0, true, (0..3000u32).map(|i| (i * 7) as u8).collect()),
        (What::File, 7, 3, false, (0..(1 << 20)).map(|i: u32| (i % 251) as u8).collect()),
        (What::File, 70_000, (1 << 40) - 1, true, b"last piece".to_vec()),
    ];
    let mut lines = Vec::new();
    for (what, n, p, last, plain) in &cases {
        let locked = seal(&key, *what, *n, *p, *last, plain);
        let hexs = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        lines.push(format!("{} {n} {p} {} {} {}", *what as u8, *last as u8, hexs(&locked), hexs(plain)));
    }
    std::fs::write(dir.join("cases.txt"), lines.join("\n")).unwrap();
    let harness = format!(
        r##"
const fs = require("fs");
global.window = global; global.navigator = {{ language: "en" }};
global.location = {{ pathname: "/tok", hash: "#{key}" }};
const stub = () => ({{ textContent: "", appendChild() {{}}, addEventListener() {{}} }});
const main = stub();
global.document = {{ getElementById: () => main, documentElement: {{}}, title: "", createElement: stub }};
global.fetch = () => new Promise(() => {{}});
eval(fs.readFileSync({cipher:?}, "utf8") + "\n" + fs.readFileSync({words:?}, "utf8") + "\n" + fs.readFileSync({page:?}, "utf8"));
const hex = (b) => Buffer.from(b).toString("hex");
let ok = 0;
for (const line of fs.readFileSync({cases:?}, "utf8").split("\n")) {{
  const [what, n, p, last, locked, plain] = line.split(" ");
  const got = window.basiraUnlock(+what, +n, +p, last === "1", Buffer.from(locked, "hex"));
  if (hex(got) !== (plain || "")) {{ console.log("differs", what, n, p); process.exit(1); }}
  let refused = false;
  try {{ window.basiraUnlock(+what, +n, +p + 1, last === "1", Buffer.from(locked, "hex")); }} catch (e) {{ refused = true; }}
  if (!refused) {{ console.log("a moved piece opened"); process.exit(1); }}
  ok++;
}}
console.log("unlocked " + ok);
process.exit(0);
"##,
        key = key.text(),
        cipher = phone().join("noble-ciphers.js"),
        words = phone().join("words.js"),
        page = phone().join("page.js"),
        cases = dir.join("cases.txt"),
    );
    std::fs::write(dir.join("harness.js"), harness).unwrap();
    let out = std::process::Command::new("node").arg(dir.join("harness.js")).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("unlocked 4"), "{text}");
}

fn tempfile_dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("basira-page-{}-{}", std::process::id(), mf_send::lock::text_of(&mf_send::lock::random::<6>())));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn page_has_its_nonce_and_script() {
    // The page is made by the server; check the parts it is made from fit together.
    let index = read("index.html");
    assert_eq!(index.matches("{{NONCE}}").count(), 2);
    assert_eq!(index.matches("{{SCRIPT}}").count(), 1);
}

/// A link preview or a camera's own browser may run the page by itself: the one-phone place
/// is only taken when the user presses the button.
#[test]
fn opening_the_page_asks_nothing_until_a_tap() {
    if std::process::Command::new("node").arg("--version").output().is_err() {
        eprintln!("Node is not installed: skipped");
        return;
    }
    let dir = tempfile_dir();
    let harness = format!(
        r##"
const fs = require("fs");
global.window = global; global.navigator = {{ language: "en" }};
global.location = {{ pathname: "/tok", hash: "#{key}" }};
const made = [];
const element = () => {{ const e = {{ children: [], listeners: {{}}, appendChild(c) {{ this.children.push(c); return c; }},
  addEventListener(k, f) {{ this.listeners[k] = f; }}, set textContent(t) {{ this._t = t; this.children = []; }}, get textContent() {{ return this._t; }} }};
  made.push(e); return e; }};
const main = element();
global.document = {{ getElementById: () => main, documentElement: {{}}, title: "", createElement: element, body: element() }};
let asked = [];
global.fetch = (url) => {{ asked.push(url); return new Promise(() => {{}}); }};
eval(fs.readFileSync({cipher:?}, "utf8") + "\n" + fs.readFileSync({words:?}, "utf8") + "\n" + fs.readFileSync({page:?}, "utf8"));
setTimeout(() => {{
  if (asked.length) {{ console.log("asked before a tap: " + asked.join(",")); process.exit(1); }}
  const button = made.find((e) => e.listeners.click);
  if (!button) {{ console.log("no button"); process.exit(1); }}
  button.listeners.click();
  if (!asked.some((u) => u.endsWith("/hello"))) {{ console.log("the tap asked nothing"); process.exit(1); }}
  console.log("waits for a tap");
  process.exit(0);
}}, 50);
"##,
        key = Key::new().text(),
        cipher = phone().join("noble-ciphers.js"),
        words = phone().join("words.js"),
        page = phone().join("page.js"),
    );
    std::fs::write(dir.join("tap.js"), harness).unwrap();
    let out = std::process::Command::new("node").arg(dir.join("tap.js")).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("waits for a tap"), "{text}");
}
