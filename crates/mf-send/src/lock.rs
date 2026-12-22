//! Everything sent to the phone is locked with ChaCha20-Poly1305 under a key that only the QR
//! code carries, after `#`, which browsers never send over the network.
//!
//! The 12-byte nonce is: 1 byte for what it is, 4 for the file's number, 7 for the piece. The
//! same 12 bytes and one byte saying "this is the last piece" are authenticated too, so pieces
//! cannot be swapped, moved to another file, or cut off.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};

/// What a locked piece is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    List = 1,
    Preview = 2,
    File = 3,
}

/// 32 random bytes, new for each QR code.
#[derive(Clone)]
pub struct Key([u8; 32]);

/// Random bytes from the system.
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system gives no random numbers");
    b
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding.
pub fn text_of(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn bytes_of(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let values: Vec<u32> = text.bytes().map(|c| ALPHABET.iter().position(|a| *a == c).map(|p| p as u32)).collect::<Option<_>>()?;
    for chunk in values.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, v)| n | v << (18 - 6 * i));
        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

impl Key {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Key {
        Key(random())
    }
    /// For the link.
    pub fn text(&self) -> String {
        text_of(&self.0)
    }
    pub fn from_text(text: &str) -> Option<Key> {
        Some(Key(bytes_of(text)?.try_into().ok()?))
    }
}

fn place(what: What, number: u32, piece: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0] = what as u8;
    n[1..5].copy_from_slice(&number.to_be_bytes());
    n[5..12].copy_from_slice(&piece.to_be_bytes()[1..8]);
    n
}

fn extra(place: &[u8; 12], last: bool) -> [u8; 13] {
    let mut a = [0u8; 13];
    a[..12].copy_from_slice(place);
    a[12] = last as u8;
    a
}

/// Locks one piece. Pieces are numbered from 0; `piece` must be below 2^56.
pub fn seal(key: &Key, what: What, number: u32, piece: u64, last: bool, plain: &[u8]) -> Vec<u8> {
    let p = place(what, number, piece);
    ChaCha20Poly1305::new((&key.0).into())
        .encrypt(Nonce::from_slice(&p), Payload { msg: plain, aad: &extra(&p, last) })
        .expect("a piece this small can always be locked")
}

/// Opens one piece, or `None` if it is not exactly the piece asked for.
pub fn open(key: &Key, what: What, number: u32, piece: u64, last: bool, locked: &[u8]) -> Option<Vec<u8>> {
    let p = place(what, number, piece);
    ChaCha20Poly1305::new((&key.0).into()).decrypt(Nonce::from_slice(&p), Payload { msg: locked, aad: &extra(&p, last) }).ok()
}
