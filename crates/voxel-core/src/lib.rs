//! Shared, GPU-free foundations of the voxel engine.
//!
//! Everything here can be unit tested in the cloud. The GPU shaders and the
//! CPU reference tracer read the byte layouts defined in this crate.

pub mod alloc;
pub mod bits;
pub mod coords;
pub mod dynres;
pub mod format;
pub mod hash;
pub mod hints;
pub mod materials;
pub mod settings;
pub mod smooth;
pub mod strands;

pub use coords::{ChunkCoord, LevelIndex, WorldPos};
pub use dynres::{DynRes, DynResConfig};
pub use settings::{Preset, Settings};
