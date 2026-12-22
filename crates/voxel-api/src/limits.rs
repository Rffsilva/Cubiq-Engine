//! Hard limits, checked before any work starts. They protect the session
//! from a single call that would take minutes or gigabytes, and they are
//! reported to agents through `engine_info`.

use schemars::JsonSchema;
use serde::Serialize;

/// Level-0 voxel edge, metres.
pub const VOXEL: f64 = voxel_core::coords::VOXEL_SIZE_L0;
/// How many model voxels a prefab may have along one world voxel. Models
/// finer than the world are drawn that fine as entities, props and rig parts.
pub const DETAILS: [u8; 5] = [1, 2, 4, 8, 16];
pub const DETAILS_HELP: &str =
    "detail is 1 (6.25 cm voxels, the world's own), 2 (3.1 cm), 4 (1.6 cm), 8 (8 mm: faces, hands) or 16 (4 mm: a face seen very close)";
/// Coordinates beyond this (metres, any axis) are refused.
pub const MAX_COORD: f64 = 100_000.0;
/// Largest edit shape, metres along any axis of its bounding box.
pub const MAX_SHAPE_EXTENT: f64 = 512.0;
/// Smallest shape: half a voxel radius, so it still covers a voxel centre.
pub const MIN_SHAPE_SIZE: f64 = VOXEL * 0.5;
pub const MAX_OPS_PER_BATCH: usize = 1000;
/// Edits a world may hold before it must be compacted.
pub const MAX_EDITS_PER_WORLD: usize = 200_000;
pub const MAX_RAY_DISTANCE: f64 = 4000.0;
/// Voxels a region query may sample (it coarsens the level to fit).
pub const MAX_QUERY_VOXELS: u64 = 16 * 1024 * 1024;
pub const MAX_LABEL: usize = 200;
pub const MAX_DESCRIPTION: usize = 2000;
pub const MAX_BOOKMARKS: usize = 1000;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Limits {
    pub voxel_size_m: f64,
    pub max_coordinate_m: f64,
    pub max_shape_extent_m: f64,
    pub min_shape_size_m: f64,
    pub max_ops_per_batch: usize,
    pub max_edits_per_world: usize,
    pub max_ray_distance_m: f64,
    pub max_query_voxels: u64,
}

pub fn limits() -> Limits {
    Limits {
        voxel_size_m: VOXEL,
        max_coordinate_m: MAX_COORD,
        max_shape_extent_m: MAX_SHAPE_EXTENT,
        min_shape_size_m: MIN_SHAPE_SIZE,
        max_ops_per_batch: MAX_OPS_PER_BATCH,
        max_edits_per_world: MAX_EDITS_PER_WORLD,
        max_ray_distance_m: MAX_RAY_DISTANCE,
        max_query_voxels: MAX_QUERY_VOXELS,
    }
}
