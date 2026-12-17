//! CPU reference implementations of the GPU kernels.
//!
//! `trace` walks the same pool bytes with the same algorithm as
//! `trace.wgsl`. It is how traversal correctness, golden images and holes
//! between levels are tested without a GPU.

pub mod calibration;
pub mod trace;
