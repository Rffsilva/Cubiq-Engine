//! Per-tile change mask for reusing last frame's depth (stub; real
//! rasteriser lands separately).

use glam::Vec3;

/// One byte per 8x8 tile of the current frame (row-major, tiles_x =
/// ceil(w/8)): 1 = may have changed (no reuse), 0 = reuse allowed.
pub fn build_tile_mask(changed: Option<&[[Vec3; 2]]>, _forward: Vec3, _right: Vec3, _up: Vec3, width: u32, height: u32) -> Vec<u8> {
    let n = (width.div_ceil(8) * height.div_ceil(8)) as usize;
    let v = match changed {
        Some(c) if c.is_empty() => 0,
        _ => 1,
    };
    vec![v; n]
}
