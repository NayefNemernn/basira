//! Basira's only network code: a small web server that gives one phone the chosen files,
//! locked, for ten minutes, while a QR code is shown. Basira never uses the internet.

pub mod address;
pub mod lock;
mod page;
pub mod qr;
pub mod server;

use std::io::{self, Read, Seek};

/// So that no other part of Basira needs `std::net`.
pub use std::net::Ipv4Addr;

pub use address::addresses;
pub use server::{start, SendState, Sending, PIECE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Photo,
    Video,
    Other,
}

/// One file as the phone sees it. The name is only ever sent locked.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// The size to expect, for the page to show. The pieces themselves tell where the file ends.
    pub bytes: u64,
    pub kind: ItemKind,
}

pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// The chosen files, by number. The phone can ask for nothing else.
pub trait Source: Send + Sync {
    fn list(&self) -> Vec<Item>;
    /// A small JPEG, or `None`.
    fn preview(&self, i: usize) -> Option<Vec<u8>>;
    /// The file's bytes as they are to be sent, and how many there are.
    fn open(&self, i: usize) -> io::Result<(Box<dyn ReadSeek>, u64)>;
}
