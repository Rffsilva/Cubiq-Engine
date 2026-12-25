//! Real people from words. "woman age=30 athletic height=1.68" gives a
//! jointed mesh with real proportions, hands and a face; everybody shares
//! the same corners, texture places, joints and coarser copies.

pub mod base;
pub mod bust;
pub mod check;
pub mod figure;
pub mod glb;
pub mod hand;
pub mod person;

pub use check::{Check, check};
pub use figure::Figure;
pub use person::{Person, changes, parse};
