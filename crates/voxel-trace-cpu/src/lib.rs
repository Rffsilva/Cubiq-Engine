//! CPU reference implementations of the GPU kernels.
//!
//! P0 holds the calibration kernel and its volume. From P1 this crate grows
//! the reference `trace` over the real brick hierarchy, used for golden
//! images and hole detection.

pub mod calibration;
