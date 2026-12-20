//! Checks on a new password before the library is made.

/// The fewest letters a password may have.
pub const MIN_LETTERS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Different,
    TooShort,
}

/// What is wrong with a new password and its repeat, if anything. Letters are counted, not
/// bytes, so Arabic passwords are treated the same as English ones.
pub fn check_new(password: &str, repeat: &str) -> Option<Problem> {
    if password != repeat {
        Some(Problem::Different)
    } else if password.chars().count() < MIN_LETTERS {
        Some(Problem::TooShort)
    } else {
        None
    }
}
