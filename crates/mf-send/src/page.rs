//! The phone page: one HTML file with its scripts inside, made here, loading nothing from
//! anywhere else.

const INDEX: &str = include_str!("../phone/index.html");
const CIPHER: &str = include_str!("../phone/noble-ciphers.js");
const WORDS: &str = include_str!("../phone/words.js");
const SCRIPT: &str = include_str!("../phone/page.js");

/// The page, with `nonce` allowing its own script and style and nothing else.
pub fn page(nonce: &str) -> String {
    let script = format!("{CIPHER}\n{WORDS}\n{SCRIPT}");
    INDEX.replace("{{NONCE}}", nonce).replacen("{{SCRIPT}}", &script, 1)
}
