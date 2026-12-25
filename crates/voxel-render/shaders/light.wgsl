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
const MAX_CONTACTS: u32 = 16u;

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
    // How dark the ground is under smooth figures where they touch it.
    contact: f32,
    // Colour of the shadow side (multiplies the figure's).
    toon_shadow: vec3<f32>,
    // 1: the line is a dark shade of the figure's colour, else outline_colour.
    outline_own: f32,
    outline_colour: vec3<f32>,
    _pad2: f32,
    rim_colour: vec3<f32>,
    // Flat tones of the toon look, 2 to 5.
    toon_tones: f32,
    // 1: a rim round smooth figures.
    rim_on: f32,
    // How much the line swells in the shade.
    line_swell: f32,
    // 0: colour; 1 or 2: ink, with hatching in the shade (present.wgsl
    // makes the picture black and white).
    ink: f32,
    contact_count: u32,
    lamps: array<Lamp, MAX_LAMPS>,
    // Feet of smooth figures (metres from the camera) and how far round
    // them their shadow reaches.
    contacts: array<vec4<f32>, MAX_CONTACTS>,
}

// The toon look's tone, 0 (shade) to 1 (lit), for a surface facing the key
// light by `k` (dot) and lit by the sun by `sunny` (0 to 1): two tones with
// a clear edge, or up to five.
// How deep the ground at p (metres from the camera, facing n) lies in the
// soft shadow under a smooth figure that stands on it: 0 none, up to
// light.contact. Smaller and fainter as the feet rise off it.
fn contact_shade(p: vec3<f32>, n: vec3<f32>) -> f32 {
    if (light.contact <= 0.0 || n.y < 0.3) {
        return 0.0;
    }
    var k = 0.0;
    for (var i = 0u; i < min(light.contact_count, MAX_CONTACTS); i++) {
        let c = light.contacts[i];
        let above = c.y - p.y;
        let reach = c.w * 3.0;
        if (above < -0.25 || above > reach) {
            continue;
        }
        let lift = clamp(above / reach, 0.0, 1.0);
        let r = c.w * mix(1.0, 0.6, lift);
        let d = length(p.xz - c.xz);
        k = max(k, (1.0 - smoothstep(0.45 * r, r, d)) * (1.0 - lift));
    }
    return k * light.contact;
}

fn toon_level(k: f32, sunny: f32, tones: f32) -> f32 {
    if (tones < 2.5) {
        return max(smoothstep(0.08, 0.14, k), sunny);
    }
    let v = max(k, mix(-1.0, 1.0, sunny));
    let q = clamp((v - 0.11) / 0.89 * (tones - 1.0) + 1.0, 0.0, tones - 1.0);
    let step_ = floor(q);
    return (step_ + smoothstep(0.92, 1.0, q - step_)) / (tones - 1.0);
}

// Ink hatching: diagonal strokes over the shade, `shade` 0 to 1.
fn toon_hatch(c: vec2<i32>, shade: f32, height: f32) -> f32 {
    let w = max(height / 180.0, 3.0);
    let a = fract((f32(c.x) + f32(c.y)) / w);
    let b = fract((f32(c.x) - f32(c.y)) / w);
    let one = step(0.5, a) * smoothstep(0.15, 0.4, shade);
    let two = step(0.5, b) * smoothstep(0.55, 0.8, shade);
    return 1.0 - 0.8 * max(one, two);
}

// Glow of emission 1 (the sun is about 2.7).
const GLOW_SCALE: f32 = 1.5;

// Waves repeat every this many metres (WATER_PERIOD_M in renderer.rs).
const WATER_PERIOD: f32 = 1024.0;
