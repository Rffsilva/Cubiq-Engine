//! The per-frame uniform every world pass reads. Must match `struct Frame`
//! in shaders/world.wgsl.

use bytemuck::{Pod, Zeroable};
use voxel_stream::gpu_layout::{LevelGpu, MAX_LEVELS};

pub const FLAG_CROSSFADE: u32 = 1;
pub const FLAG_CONE_LOD: u32 = 2;
pub const FLAG_BEAM: u32 = 4;
pub const FLAG_SHADOWS: u32 = 8;
pub const FLAG_TEMPORAL: u32 = 16;
pub const FLAG_AO: u32 = 32;
pub const FLAG_REUSE: u32 = 64;
pub const FLAG_SHADOW_REUSE: u32 = 128;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FrameUniform {
    pub forward: [f32; 3],
    pub width: u32,
    pub right: [f32; 3],
    pub height: u32,
    pub up: [f32; 3],
    pub frame_index: u32,
    pub sun: [f32; 3],
    pub num_levels: u32,
    pub jitter: [f32; 2],
    pub cone_slope: f32,
    pub cone0: f32,
    pub table: i32,
    pub max_steps: u32,
    pub flags: u32,
    pub debug_view: u32,
    pub prev_forward: [f32; 3],
    pub out_width: u32,
    pub prev_right: [f32; 3],
    pub out_height: u32,
    pub prev_up: [f32; 3],
    pub time: f32,
    pub prev_delta: [f32; 3],
    pub history_valid: u32,
    pub mat_base: [u32; 3],
    pub shadow_steps: u32,
    pub alloc_size: [u32; 2],
    pub prev_size: [u32; 2],
    pub levels: [LevelGpu; MAX_LEVELS],
}

/// Halton(2, 3) sub-pixel jitter in [-0.5, 0.5), 32-frame cycle.
pub fn halton_jitter(frame: u32) -> [f32; 2] {
    let i = frame % 32 + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}

fn halton(mut i: u32, base: u32) -> f32 {
    let mut f = 1.0;
    let mut r = 0.0;
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_layout_matches_wgsl() {
        assert_eq!(std::mem::size_of::<FrameUniform>(), 192 + 48 * MAX_LEVELS);
        assert_eq!(std::mem::offset_of!(FrameUniform, levels), 192);
        assert_eq!(std::mem::offset_of!(FrameUniform, alloc_size), 176);
    }

    #[test]
    fn jitter_is_centred() {
        let mut s = [0.0f32; 2];
        for f in 0..32 {
            let j = halton_jitter(f);
            assert!(j[0] >= -0.5 && j[0] < 0.5 && j[1] >= -0.5 && j[1] < 0.5);
            s[0] += j[0];
            s[1] += j[1];
        }
        assert!(s[0].abs() < 0.6 && s[1].abs() < 0.6, "{s:?}");
    }
}
