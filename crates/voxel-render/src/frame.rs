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
pub const FLAG_GI: u32 = 256;
pub const FLAG_TEXTURES: u32 = 512;
pub const FLAG_ROUND: u32 = 1024;
/// Smooth figures are drawn: their hair has holes that change each frame.
pub const FLAG_PEOPLE: u32 = 4096;
/// A painted backdrop covers everything: neither world nor sky is drawn,
/// only things that move, on black.
pub const FLAG_ALONE: u32 = 8192;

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

/// Light for the shade pass (`struct Light` in shaders/shade.wgsl). The
/// default is the engine's classic fixed afternoon light.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct LightUniform {
    pub sun_colour: [f32; 3],
    pub fog_distance: f32,
    pub zenith: [f32; 3],
    pub glow: f32,
    pub horizon: [f32; 3],
    /// Height fog scale height, metres (0 = uniform fog).
    pub fog_height: f32,
    pub ambient_sky: [f32; 3],
    /// World height where height fog has `fog_distance`.
    pub fog_base: f32,
    pub ambient_ground: [f32; 3],
    /// Sunlight scattered in the fog (0 = none).
    pub fog_sun: f32,
    pub sun_disc: [f32; 3],
    /// Camera height (world y, metres); the renderer sets it each frame.
    pub camera_y: f32,
    /// Camera x and z (metres) wrapped to the water wave period, so waves
    /// stay put in the world; set by the renderer.
    pub water_origin: [f32; 2],
    /// Wave strength (0 = calm).
    pub water_waves: f32,
    /// How many of `lamps` shine; the renderer sets it each frame.
    pub lamp_count: u32,
    /// Sky light in closed rooms: 1 = some everywhere, 0 = only what gets in.
    pub room_light: f32,
    /// 1: smooth figures drawn in two tones with a line ("toon"); 0: real.
    pub toon: f32,
    /// Width of the toon line, pixels of a picture 1080 high (0 = none).
    pub outline_width: f32,
    /// How dark the ground is under smooth figures where they touch it,
    /// 0 to 1 (`contacts`).
    pub contact: f32,
    /// Linear colour of the toon shadow side (multiplies the figure's).
    pub toon_shadow: [f32; 3],
    /// 1: the toon line is a dark shade of the figure's colour; 0: it is
    /// `outline_colour`.
    pub outline_own: f32,
    /// Linear colour of the toon line.
    pub outline_colour: [f32; 3],
    pub _pad2: f32,
    /// Linear colour of the rim round smooth figures.
    pub rim_colour: [f32; 3],
    /// Flat tones of the toon look, 2 to 5.
    pub toon_tones: f32,
    /// 1: a rim round smooth figures.
    pub rim_on: f32,
    /// How much the toon line swells in the shade.
    pub line_swell: f32,
    /// 0: colour; 1 or 2: ink, with hatching in the shade.
    pub ink: f32,
    /// How many of `contacts` there are; the renderer sets it each frame.
    pub contact_count: u32,
    /// Lamps nearest the camera ([`Lamp`]), set by the renderer.
    pub lamps: [LampUniform; MAX_LAMPS],
    /// Where smooth figures near the camera stand: feet metres from the
    /// camera, and how far round them their shadow reaches (see
    /// `contact_shade` in light.wgsl). Set by the renderer.
    pub contacts: [[f32; 4]; MAX_CONTACTS],
}

/// Most figures whose feet shade the ground in one frame.
pub const MAX_CONTACTS: usize = 16;

/// Most lamps one frame shades (`MAX_LAMPS` in light.wgsl).
pub const MAX_LAMPS: usize = 16;

/// A lamp as the shader reads it: place relative to the camera.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct LampUniform {
    pub at: [f32; 3],
    pub radius: f32,
    pub colour: [f32; 3],
    pub _pad: f32,
}

/// A lamp that lights what is near it, without shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Where, world metres.
    pub at: glam::DVec3,
    /// How far it reaches, metres.
    pub radius: f32,
    /// Linear colour times strength (1 = a fully glowing surface).
    pub colour: [f32; 3],
}

/// The lamps that matter most to a camera, as the shader reads them, and
/// how many: those reaching nearest to it.
pub fn nearest_lamps(lamps: &[Lamp], camera: glam::DVec3) -> ([LampUniform; MAX_LAMPS], u32) {
    let mut list: Vec<(f64, &Lamp)> = lamps
        .iter()
        .filter(|l| l.radius > 0.0)
        .map(|l| (l.at.distance(camera) - l.radius as f64, l))
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = [LampUniform::default(); MAX_LAMPS];
    let n = list.len().min(MAX_LAMPS);
    for (o, (_, l)) in out.iter_mut().zip(list) {
        *o = LampUniform {
            at: (l.at - camera).as_vec3().to_array(),
            radius: l.radius,
            colour: l.colour,
            _pad: 0.0,
        };
    }
    (out, n as u32)
}

impl Default for LightUniform {
    fn default() -> Self {
        Self {
            sun_colour: [2.7, 2.5, 2.2],
            fog_distance: 2200.0,
            zenith: [0.16, 0.32, 0.72],
            glow: 1.0,
            horizon: [0.62, 0.74, 0.88],
            fog_height: 0.0,
            ambient_sky: [0.34, 0.42, 0.56],
            fog_base: 0.0,
            ambient_ground: [0.10, 0.09, 0.07],
            fog_sun: 0.0,
            sun_disc: [1.0, 0.85, 0.6],
            camera_y: 0.0,
            water_origin: [0.0, 0.0],
            water_waves: 1.0,
            room_light: 1.0,
            toon: 0.0,
            outline_width: 2.5,
            contact: 0.0,
            toon_shadow: [0.665, 0.540, 0.665],
            outline_own: 1.0,
            outline_colour: [0.0; 3],
            _pad2: 0.0,
            rim_colour: [0.0; 3],
            toon_tones: 2.0,
            rim_on: 0.0,
            line_swell: 0.0,
            ink: 0.0,
            contact_count: 0,
            lamp_count: 0,
            lamps: [LampUniform::default(); MAX_LAMPS],
            contacts: [[0.0; 4]; MAX_CONTACTS],
        }
    }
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
    fn light_layout_matches_wgsl() {
        assert_eq!(std::mem::offset_of!(LightUniform, room_light), 112);
        assert_eq!(std::mem::offset_of!(LightUniform, toon_shadow), 128);
        assert_eq!(std::mem::offset_of!(LightUniform, outline_colour), 144);
        assert_eq!(std::mem::offset_of!(LightUniform, rim_colour), 160);
        assert_eq!(std::mem::offset_of!(LightUniform, lamps), 192);
        assert_eq!(std::mem::offset_of!(LightUniform, contacts), 192 + 32 * MAX_LAMPS);
        assert_eq!(std::mem::offset_of!(LightUniform, contact), 124);
        assert_eq!(std::mem::offset_of!(LightUniform, contact_count), 188);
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
