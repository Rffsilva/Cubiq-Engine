//! Movements that come with the language.

/// Name, what it is, source.
pub const MOVES: &[(&str, &str, &str)] = &[];

pub fn source(name: &str) -> Option<&'static str> {
    MOVES.iter().find(|m| m.0 == name).map(|m| m.2)
}
