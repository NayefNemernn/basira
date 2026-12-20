use mf_app::lock::{check_new, Problem};

#[test]
fn new_passwords_are_checked() {
    assert_eq!(check_new("abcdefgh", "abcdefgh"), None);
    assert_eq!(check_new("abcdefgh", "abcdefgX"), Some(Problem::Different));
    assert_eq!(check_new("short", "short"), Some(Problem::TooShort));
    assert_eq!(check_new("كلمةسرطويلة", "كلمةسرطويلة"), None, "letters, not bytes, are counted");
    assert_eq!(check_new("كلمة", "كلمة"), Some(Problem::TooShort), "4 Arabic letters are 8 bytes but too short");
    assert_eq!(check_new("", ""), Some(Problem::TooShort));
}
