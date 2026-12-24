//! Flare: visual effects as text.
//!
//! An effect is a few lines, each putting one drawn thing (a star, a ring,
//! flames, a trail, a flash of the whole picture) at a moment. Playing it
//! is stateless: what shows at time `t` follows from the text, the seed and
//! where things are, so every viewer sees the same and any moment can be
//! looked at. The output is a list of flat shapes with crisp edges.

mod builtin;
pub mod draw;
mod lang;
mod play;
mod report;

pub use builtin::{BUILTIN, SETS};
pub use draw::*;
pub use lang::{Fault, Flare, LANGUAGE, Line, KINDS, Kind, Set, hex, parse, parse_set, parse_with};
pub use play::{Play, play};
pub use report::{Report, report};
