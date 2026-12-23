// The figures (src/smooth.rs), for every pass that asks about them.

struct Figure {
    to_x: vec4<f32>,
    to_y: vec4<f32>,
    to_z: vec4<f32>,
    ball: vec4<f32>,
    // Corner and side of its square of the shadow picture, one texel in metres.
    tile: vec4<f32>,
    rods: vec2<u32>,
    joints: u32,
    // Its place in the light probes; 65536 more in its first frame.
    probe: u32,
}

// The middle probe is in the ball's middle, the others this share of its
// radius under and over it.
const PROBE_STEP: f32 = 0.5;

struct People {
    count: u32,
    sky_rays: u32,
    _pad: vec2<u32>,
    figures: array<Figure>,
}
