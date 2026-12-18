//! Names of projects, worlds, bookmarks and checkpoints. They become file
//! and folder names, so they are kept to a set that is safe on every OS.

use crate::{ProjectError, ProjectErrorKind, Result};

pub const MAX_NAME: usize = 64;

/// 1 to 64 characters of a-z, 0-9, `-` and `_`, starting with a letter or
/// digit. Upper case is refused rather than folded so names never differ
/// only by case (macOS file systems ignore case).
pub fn validate_name(what: &str, name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && name.as_bytes()[0].is_ascii_alphanumeric();
    if ok {
        return Ok(());
    }
    Err(ProjectError::new(
        ProjectErrorKind::InvalidName,
        format!(
            "{what} name '{name}' is not allowed: use 1 to {MAX_NAME} characters of a-z, 0-9, '-' or '_', starting with a letter or digit (for example 'level-1')"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for ok in ["a", "level-1", "island_02", "9lives"] {
            assert!(validate_name("world", ok).is_ok(), "{ok}");
        }
        for bad in ["", "-x", "_x", "Level", "a b", "../x", "a/b", "x.y", "é", &"a".repeat(65), "con:"] {
            assert!(validate_name("world", bad).is_err(), "{bad}");
        }
    }
}
