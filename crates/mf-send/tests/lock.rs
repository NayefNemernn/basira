//! Locking pieces for the way to the phone.
use mf_send::lock::{open, seal, Key, What};

#[test]
fn a_piece_opens_with_its_own_place_only() {
    let key = Key::new();
    let piece = seal(&key, What::File, 7, 3, false, b"hello phone");
    assert!(!piece.windows(5).any(|w| w == b"hello"));
    assert_eq!(open(&key, What::File, 7, 3, false, &piece).unwrap(), b"hello phone");
}

#[test]
fn swapped_or_cut_pieces_do_not_open() {
    let key = Key::new();
    let piece = seal(&key, What::File, 7, 3, false, b"hello phone");
    // Another file, another piece, another kind, or "last" changed: nothing opens.
    assert!(open(&key, What::File, 8, 3, false, &piece).is_none());
    assert!(open(&key, What::File, 7, 4, false, &piece).is_none());
    assert!(open(&key, What::Preview, 7, 3, false, &piece).is_none());
    assert!(open(&key, What::File, 7, 3, true, &piece).is_none(), "a cut file cannot pass as complete");
    // Cut or changed bytes.
    assert!(open(&key, What::File, 7, 3, false, &piece[..piece.len() - 1]).is_none());
    let mut changed = piece.clone();
    changed[0] ^= 1;
    assert!(open(&key, What::File, 7, 3, false, &changed).is_none());
    assert!(open(&key, What::File, 7, 3, false, &[]).is_none());
    // Another key.
    assert!(open(&Key::new(), What::File, 7, 3, false, &piece).is_none());
}

#[test]
fn keys_are_new_each_time_and_fit_in_a_link() {
    let (a, b) = (Key::new(), Key::new());
    assert_ne!(a.text(), b.text());
    assert_eq!(a.text().len(), 43, "32 bytes in base64url without padding");
    assert!(a.text().bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    assert_eq!(Key::from_text(&a.text()).unwrap().text(), a.text());
}
