//! The QR code for the link.
use mf_send::qr::{qr, BORDER};

#[test]
fn qr_code_is_the_link_with_a_quiet_border() {
    let link = "http://192.168.1.20:52311/00112233445566778899aabbccddeeff#q83v8fW2Qd8vEEFnRuLwFUkXBfNfIh8VjgG8oxWGGxM";
    let m = qr(link);
    let code = qrcodegen::QrCode::encode_text(link, qrcodegen::QrCodeEcc::Medium).unwrap();
    let size = code.size() as usize;
    assert_eq!(m.len(), size + 2 * BORDER);
    assert!(m.iter().all(|row| row.len() == m.len()), "square");
    for (y, row) in m.iter().enumerate() {
        for (x, dark) in row.iter().enumerate() {
            let inside = (BORDER..BORDER + size).contains(&x) && (BORDER..BORDER + size).contains(&y);
            let want = inside && code.get_module((x - BORDER) as i32, (y - BORDER) as i32);
            assert_eq!(*dark, want, "{x},{y}");
        }
    }
    // The three finder squares are where every camera looks for them.
    for (fx, fy) in [(0, 0), (size - 7, 0), (0, size - 7)] {
        assert!(m[BORDER + fy][BORDER + fx] && m[BORDER + fy + 6][BORDER + fx + 6] && !m[BORDER + fy + 1][BORDER + fx + 1]);
    }
}
