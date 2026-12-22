//! Kata, the engine's animation language: movement an AI can write, read
//! and check as text.
//!
//! - [`lang`] reads the language; [`play`] turns it into a [`Motion`].
//! - [`matcher`] writes a recorded movement ([`bvh`]) as Kata, and
//!   [`compare`] measures how alike two movements are.
//!
//! The crate stands alone: nothing in it knows about the engine.

pub mod body;
pub mod bvh;
pub mod compare;
pub mod curve;
pub mod draw;
pub mod lang;
pub mod matcher;
pub mod motion;
pub mod moves;
pub mod play;

pub use body::Body;
pub use lang::{Kata, Problem, parse, parse_with};
pub use motion::Motion;
