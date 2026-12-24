// The world's light, shared by shade and the light cache update (gi.wgsl).
// Prepended by shaders.rs; each pass declares its own `light` binding.

// LightUniform in frame.rs; its default is the classic fixed afternoon
// light.
struct Lamp {
    // Metres from the camera.
    at: vec3<f32>,
    radius: f32,
    colour: vec3<f32>,
    _pad: f32,
}

const MAX_LAMPS: u32 = 16u;

struct Light {
    sun_colour: vec3<f32>,
    fog_distance: f32,
    zenith: vec3<f32>,
    glow: f32,
    horizon: vec3<f32>,
    // Height fog scale height, metres (0 = the same fog at every height).
    fog_height: f32,
    ambient_sky: vec3<f32>,
    // World height where height fog is as thick as fog_distance says.
    fog_base: f32,
    ambient_ground: vec3<f32>,
    // Sunlight scattered in the fog (0 = none).
    fog_sun: f32,
    sun_disc: vec3<f32>,
    camera_y: f32,
    // Camera x, z wrapped to WATER_PERIOD (waves stay put in the world).
    water_origin: vec2<f32>,
    water_waves: f32,
    lamp_count: u32,
    // Sky light given to surfaces nothing is known about yet, 0 to 1. Under
    // 1, gi_update.wgsl follows light one surface further.
    room_light: f32,
    // 1: smooth figures and the world drawn in two tones with a line (smooth_light.wgsl, shade.wgsl).
    toon: f32,
    // Width of that line, pixels of a picture 1080 high.
    outline_width: f32,
    _pad: f32,
    // Colour of the shadow side (multiplies the figure's).
    toon_shadow: vec3<f32>,
    // 1: the line is a dark shade of the figure's colour, else outline_colour.
    outline_own: f32,
    outline_colour: vec3<f32>,
    _pad2: f32,
    lamps: array<Lamp, MAX_LAMPS>,
}

// Glow of emission 1 (the sun is about 2.7).
const GLOW_SCALE: f32 = 1.5;

// Waves repeat every this many metres (WATER_PERIOD_M in renderer.rs).
const WATER_PERIOD: f32 = 1024.0;
