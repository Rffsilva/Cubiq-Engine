//! Clay: a text language for 3D models, made for AI.
//!
//! An agent writes a model as named parts with joints, built from a few
//! plain shapes, in an art style. The crate builds it (as faces and as
//! voxels), draws it, and reads any model back as words and numbers.
//! Places are `forward,up,right` in metres, as in Kata.

pub mod compare;
pub mod draw;
pub mod expr;
pub mod field;
pub mod lang;
pub mod matcher;
pub mod mesh;
pub mod model;
pub mod noise;
pub mod original;
pub mod shape;
pub mod skin;
pub mod style;
pub mod voxels;
pub mod web;

pub use field::{Field, Paint};
pub use lang::{Fault, parse, parse_with};
pub use mesh::{Fine, Mesh, mesh};
pub use model::Model;
pub use style::{Style, style, styles};
