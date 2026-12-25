//! Kata, the engine's animation language: movement an AI can write, read
//! and check as text.
//!
//! - [`lang`] reads the language; [`play`] turns it into a [`Motion`].
//! - [`matcher`] writes a recorded movement ([`bvh`]) as Kata, and
//!   [`compare`] measures how alike two movements are.
//! - [`eyes`] tells what a movement looks like and what is wrong with it.
//! - [`together`] puts two or more on one clock.
//! - [`moves`] are ready movements to use, change or learn from.
//!
//! The crate stands alone: nothing in it knows about the engine.

// Frames, bones and channels index several arrays at once.
#![allow(clippy::needless_range_loop)]

pub mod body;
pub mod bvh;
pub mod change;
pub mod compare;
pub mod curve;
pub mod depth;
pub mod draw;
pub mod eyes;
pub mod flat;
pub mod held;
pub mod known;
pub mod lang;
pub mod life;
pub mod matcher;
pub mod motion;
pub mod moves;
pub mod norms;
pub mod play;
pub mod real;
pub mod takes;
pub mod together;

/// The language, written for the agents that use it (Markdown).
pub fn language() -> String {
    let moves: String = moves::MOVES.iter().map(|m| format!("- `{}`: {}\n", m.0, m.1)).collect();
    // A Windows checkout may end its lines with \r\n.
    include_str!("LANGUAGE.md")
        .replace("\r\n", "\n")
        .replace("JOBS_TABLE\n", &norms::table())
        .replace("MOVES_LIST\n", &moves)
}

pub use body::Body;
pub use lang::{Kata, Problem, parse, parse_with};
pub use motion::Motion;
