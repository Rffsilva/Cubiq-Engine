//! Per-level data the shaders receive, shared by the GPU renderer and the
//! CPU reference tracer.

use bytemuck::{Pod, Zeroable};
use voxel_core::coords::{CHUNK_VOXELS, voxel_size};

use crate::LevelBox;

/// Per-level data the shaders receive (std140/std430-compatible).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct LevelGpu {
    /// Camera in level voxels, relative to the box's min corner.
    pub cam_local: [f32; 3],
    pub voxel_size: f32,
    /// Box min chunk modulo the table (for wrap slots), and box size.
    pub slot_offset: [i32; 3],
    pub box_chunks: i32,
    /// Box min chunk on the level's grid (absolute, for material hashing).
    pub box_min: [i32; 3],
    /// Every solid voxel of the level lies below this y (level voxels,
    /// box-relative, exclusive); i32::MAX when unknown. Rays going up above
    /// it skip the rest of the level.
    pub top: i32,
}

pub const CROSSFADE: f32 = 0.12;
pub const MAX_LEVELS: usize = 8;

pub fn level_gpu(b: &LevelBox, cam_m: glam::DVec3, table: i32) -> LevelGpu {
    let vs = voxel_size(b.level);
    let origin_m = b.min.as_dvec3() * CHUNK_VOXELS as f64 * vs;
    let cam_local = ((cam_m - origin_m) / vs).as_vec3();
    LevelGpu {
        cam_local: cam_local.into(),
        voxel_size: vs as f32,
        slot_offset: b.min.to_array().map(|v| v.rem_euclid(table)),
        box_chunks: b.size,
        box_min: b.min.to_array(),
        top: i32::MAX,
    }
}

/// `top` for a level from the streamer's absolute content top
/// (`Streamer::level_tops`), box-relative.
pub fn box_relative_top(b: &LevelBox, abs_top: i32) -> i32 {
    if abs_top == i32::MAX {
        return i32::MAX;
    }
    let base = b.min.y as i64 * CHUNK_VOXELS as i64;
    (abs_top as i64 - base).clamp(-1, i32::MAX as i64 - 1) as i32
}
