//! Every tunable in one struct, with `m1`, `m4` and `reference` presets.
//!
//! Numbers come from the approved prototype plan. Where a value is a budget
//! rather than a measurement it says so; P0-P6 benchmarks replace them.

use serde::Serialize;
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// Base M1 MacBook Air, 8 GB, fanless: the minimum spec.
    M1,
    /// M4 MacBook: high settings.
    M4,
    /// Native-resolution ground truth. Not expected to hold 60 fps.
    Reference,
}

impl FromStr for Preset {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "m1" => Ok(Self::M1),
            "m4" => Ok(Self::M4),
            "reference" | "ref" => Ok(Self::Reference),
            other => Err(format!("unknown preset '{other}' (expected m1, m4 or reference)")),
        }
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::M1 => "m1",
            Self::M4 => "m4",
            Self::Reference => "reference",
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Settings {
    pub preset: Preset,

    // Resolution
    /// Internal (ray traced) height in pixels; width follows the output
    /// aspect. `None` traces at output resolution.
    pub internal_height: Option<u32>,
    /// Dynamic internal resolution (see `dynres`). Off in the presets so
    /// benchmarks stay comparable; the windowed app turns it on.
    pub dynamic_res: bool,
    /// Bounds relative to the preset's internal size, per axis. The ceiling
    /// above 1.0 lets fast GPUs render sharper (never past native).
    pub dynamic_floor: f32,
    pub dynamic_ceil: f32,
    /// GPU time (ms) of a whole frame the controller holds: 60 fps minus a
    /// margin for uneven frames and the display.
    pub dynamic_target_ms: f32,
    pub vsync: bool,

    // Clipmap
    pub levels: u32,
    /// Level box edge in chunks (6 on M1 = 96 m at level 0).
    pub level_box_chunks: u32,
    /// Wrap-around table edge in chunks (power of two >= box).
    pub clip_table_chunks: u32,

    // Pools (capacities, allocated once at startup)
    pub brick_pool: u32,
    /// Material blocks per brick slot, per kind (2-bit, 4-bit, 16-bit).
    /// Measured on the stress worlds: most surface bricks hold 2-4
    /// materials, so the 2-bit kind dominates.
    pub mat_blocks_per_brick: [f32; 3],
    pub sector_pool: u32,
    pub chunk_pool: u32,

    // Streaming
    /// 0 means "physical cores minus two".
    pub worker_threads: u32,
    pub upload_budget_bytes_per_frame: u64,
    pub payload_backlog_bytes: u64,

    // Budgets the benchmark checks against
    pub frame_budget_ms: f32,
    pub gpu_budget_ms: f32,
    pub memory_cap_mb: u32,

    // Traversal
    pub max_ray_steps: u32,

    // Stylised look: quality switches (how strong each effect is comes from
    // the world's lighting settings)
    /// Bloom chain length: 0 = off; each level is half the last, from 1/4
    /// of the output, so fewer levels = a tighter, cheaper glow.
    pub bloom_levels: u32,
    /// Height fog (else fog is the same at every height).
    pub height_fog: bool,
    /// Colour grading and vignette in the present pass.
    pub grading: bool,
    /// Water: 0 = drawn like any material, 1 = waves, sky reflection and
    /// sun glints, 2 = also traced reflections of the world (one more ray
    /// per water pixel).
    pub water_quality: u32,
    /// Water and glass let you see through them (one or two more rays per
    /// such pixel); off: they are drawn solid.
    pub see_through: bool,
    /// Bounced light (the light cache, voxel-render gi.wgsl): 0 = off (a
    /// constant sky ambient), 1 = one cache ray per 8x8 pixels per frame,
    /// 2 = one per 4x4.
    pub gi_quality: u32,
    /// Surface textures: pixels along one tile (a power of two), 0 = off.
    pub texture_size: u32,
    /// Light materials with `round` by the shape of the voxels around
    /// instead of flat cube faces: 0 = never, 1 = on moving things only
    /// (characters, props), 2 = the world too.
    pub round_light: u32,
    /// Grass blades, leaves and fur: 0 = off, 1 = up to 14 m away, 2 = up
    /// to 32 m and more of them.
    pub strand_quality: u32,
    /// Lifelike effects (Flare's `look real`) may cost this much a frame,
    /// about a millisecond on an M1 for each 1; beyond it smoke, fire and
    /// water are drawn coarser. Drawn effects always keep their sharp edges.
    pub effects_work: f32,
}

impl Settings {
    pub fn preset(preset: Preset) -> Self {
        let m1 = Self {
            preset,
            internal_height: Some(800),
            dynamic_res: false,
            dynamic_floor: 0.6,
            dynamic_ceil: 1.0,
            dynamic_target_ms: 15.0,
            vsync: true,
            levels: 7,
            level_box_chunks: 6,
            clip_table_chunks: 8,
            brick_pool: 1_600_000,
            mat_blocks_per_brick: [0.75, 0.10, 0.01],
            sector_pool: 32_000,
            chunk_pool: 4_000,
            worker_threads: 0,
            upload_budget_bytes_per_frame: 2 << 20,
            payload_backlog_bytes: 64 << 20,
            frame_budget_ms: 16.6,
            gpu_budget_ms: 11.7,
            memory_cap_mb: 1200,
            max_ray_steps: 384,
            // Budget, not measured: the M1 keeps a shorter (cheaper) chain.
            bloom_levels: 4,
            height_fog: true,
            grading: true,
            water_quality: 1,
            see_through: true,
            gi_quality: 1,
            texture_size: 256,
            round_light: 1,
            strand_quality: 1,
            effects_work: 4.0,
        };
        match preset {
            Preset::M1 => m1,
            Preset::M4 => Self {
                internal_height: Some(1080),
                dynamic_ceil: 1.25,
                level_box_chunks: 12,
                clip_table_chunks: 16,
                brick_pool: 6_400_000,
                sector_pool: 128_000,
                chunk_pool: 16_000,
                payload_backlog_bytes: 128 << 20,
                gpu_budget_ms: 12.0,
                memory_cap_mb: 3000,
                bloom_levels: 6,
                water_quality: 2,
                gi_quality: 2,
                texture_size: 512,
                round_light: 2,
                strand_quality: 2,
                effects_work: 12.0,
                ..m1
            },
            Preset::Reference => Self {
                internal_height: None,
                dynamic_floor: 1.0,
                dynamic_ceil: 1.0,
                bloom_levels: 6,
                water_quality: 2,
                gi_quality: 2,
                texture_size: 512,
                round_light: 2,
                strand_quality: 2,
                effects_work: 12.0,
                ..m1
            },
        }
    }

    /// Internal resolution for a given output size, keeping aspect ratio.
    pub fn internal_size(&self, output: (u32, u32)) -> (u32, u32) {
        let (w, h) = (output.0.max(1), output.1.max(1));
        match self.internal_height {
            Some(ih) if ih < h => {
                let scale = ih as f64 / h as f64;
                (((w as f64 * scale).round() as u32).max(1), ih)
            }
            _ => (w, h),
        }
    }

    pub fn dynres_config(&self) -> crate::DynResConfig {
        crate::DynResConfig {
            target_ms: self.dynamic_target_ms,
            floor: self.dynamic_floor,
            ceil: self.dynamic_ceil,
            ..Default::default()
        }
    }

    /// Worker thread count after resolving the "cores minus two" default.
    pub fn resolved_workers(&self, available: usize) -> usize {
        if self.worker_threads > 0 {
            self.worker_threads as usize
        } else {
            available.saturating_sub(2).max(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m1_internal_is_half_of_native() {
        let s = Settings::preset(Preset::M1);
        assert_eq!(s.internal_size((2560, 1600)), (1280, 800));
    }

    #[test]
    fn m4_internal_on_pro_14() {
        let s = Settings::preset(Preset::M4);
        assert_eq!(s.internal_size((3024, 1964)), (1663, 1080));
    }

    #[test]
    fn small_windows_trace_at_native() {
        let s = Settings::preset(Preset::M1);
        assert_eq!(s.internal_size((640, 400)), (640, 400));
        let r = Settings::preset(Preset::Reference);
        assert_eq!(r.internal_size((2560, 1600)), (2560, 1600));
    }

    #[test]
    fn table_holds_box() {
        for p in [Preset::M1, Preset::M4, Preset::Reference] {
            let s = Settings::preset(p);
            assert!(s.clip_table_chunks >= s.level_box_chunks);
            assert!(s.clip_table_chunks.is_power_of_two());
        }
    }

    #[test]
    fn parse_presets() {
        assert_eq!("M1".parse::<Preset>().unwrap(), Preset::M1);
        assert!("m2".parse::<Preset>().is_err());
    }
}
