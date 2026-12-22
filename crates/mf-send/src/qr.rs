//! The QR code for the link: dark modules as `true`, with a quiet border of 4 modules, so
//! every phone camera reads it.

use qrcodegen::{QrCode, QrCodeEcc};

pub const BORDER: usize = 4;

/// Rows of modules, top first. An empty code if the text is far too long for one.
pub fn qr(text: &str) -> Vec<Vec<bool>> {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return Vec::new() };
    let size = code.size() as usize;
    let all = size + 2 * BORDER;
    (0..all)
        .map(|y| {
            (0..all)
                .map(|x| {
                    let inside = (BORDER..BORDER + size).contains(&x) && (BORDER..BORDER + size).contains(&y);
                    inside && code.get_module((x - BORDER) as i32, (y - BORDER) as i32)
                })
                .collect()
        })
        .collect()
}

/// The code drawn with half blocks, two rows to a line, for a terminal with a dark background.
pub fn text_art(m: &[Vec<bool>]) -> String {
    let mut out = String::new();
    for pair in m.chunks(2) {
        for x in 0..pair[0].len() {
            let top = pair[0][x];
            let low = pair.get(1).is_some_and(|r| r[x]);
            // Light is drawn, dark is left empty, so the code shows dark on light.
            out.push(match (top, low) {
                (false, false) => '█',
                (false, true) => '▀',
                (true, false) => '▄',
                (true, true) => ' ',
            });
        }
        out.push('\n');
    }
    out
}
