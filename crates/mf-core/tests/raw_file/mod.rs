//! Builds small camera-RAW-like files, so no real camera file is needed.
#![allow(dead_code)]
use image::{codecs::jpeg::JpegEncoder, RgbImage};

pub fn jpeg_bytes(img: &RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(img).unwrap();
    bytes
}
/// The start of a lossless JPEG, as cameras store the sensor's own data. Larger than any preview here.
pub fn lossless() -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xC3, 0, 11, 14, 0x10, 0, 0x20, 0, 1, 1, 0x11, 0];
    v.resize(900_000, 0x55);
    v
}
pub enum Part {
    /// One strip with this compression.
    Strip(u32, Vec<u8>),
    /// A JPEG given by its start and length.
    Thumb(Vec<u8>),
    /// A sub-directory with this part.
    Inside(Box<Part>),
}
/// One directory after another, each with its data. The first one holds the orientation.
pub fn raw(big_endian: bool, orientation: u16, parts: &[Part]) -> Vec<u8> {
    let n16 = |v: u16| if big_endian { v.to_be_bytes() } else { v.to_le_bytes() };
    let n32 = |v: u32| if big_endian { v.to_be_bytes() } else { v.to_le_bytes() };
    let mut out = if big_endian { b"MM\0\x2a".to_vec() } else { b"II\x2a\0".to_vec() };
    out.extend(n32(8));
    fn len(p: &Part) -> usize { match p { Part::Strip(_, d) | Part::Thumb(d) => 54 + d.len(), Part::Inside(p) => 54 + len(p) } }
    fn write(out: &mut Vec<u8>, p: &Part, orientation: u16, next: u32, n16: &dyn Fn(u16) -> [u8; 2], n32: &dyn Fn(u32) -> [u8; 4]) {
        let data = out.len() as u32 + 54;
        let (tags, body): ([(u16, u32); 3], Vec<u8>) = match p {
            Part::Strip(c, d) => ([(0x103, *c), (0x111, data), (0x117, d.len() as u32)], d.clone()),
            Part::Thumb(d) => ([(0x103, 6), (0x201, data), (0x202, d.len() as u32)], d.clone()),
            Part::Inside(_) => ([(0x103, 1), (0x10f, 0), (0x14a, data)], Vec::new()),
        };
        out.extend(n16(4));
        let (first, rest) = tags.split_at(1);
        let mut tag = |id: u16, v: u32| {
            out.extend(n16(id));
            out.extend(n16(4));
            out.extend(n32(1));
            out.extend(n32(v));
        };
        tag(first[0].0, first[0].1);
        // The orientation sits between the others by number, or late for the strip tags; readers must not mind.
        tag(0x112, orientation as u32);
        rest.iter().for_each(|(id, v)| tag(*id, *v));
        out.extend(n32(next));
        out.extend(body);
        if let Part::Inside(p) = p { write(out, p, 1, 0, n16, n32) }
    }
    for (i, p) in parts.iter().enumerate() {
        let next = if i + 1 < parts.len() { (out.len() + len(p)) as u32 } else { 0 };
        write(&mut out, p, if i == 0 { orientation } else { 1 }, next, &n16, &n32);
    }
    out
}
/// Puts an EXIF block with only an orientation into a JPEG, right after its start marker.
pub fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut app1 = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    app1.extend(orientation.to_be_bytes());
    app1.extend([0; 6]);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&jpeg[2..]);
    out
}
