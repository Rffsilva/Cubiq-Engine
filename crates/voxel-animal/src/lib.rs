//! Real animals from words: a small set of bodies of real shape (all CC0, see
//! data/README.md), each with joints and skin weights. Proportions bend one
//! body into many animals; poses are plain text (data/poses.txt).
//!
//! x is forward, y up, z to the animal's right.

mod base;
mod body;
mod pose;

pub use base::{Base, Joint, Mesh, base, bases};
pub use body::{Body, Form, Piece, Placed, Size};
pub use pose::{Pose, pose, poses};
