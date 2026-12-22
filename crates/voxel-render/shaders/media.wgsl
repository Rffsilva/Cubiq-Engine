// See-through materials (water, glass).
//
// Transparency means two things:
// - a solid (glass): the share of light that gets through one pane,
//   however thick, so far panes (drawn with bigger voxels) look the same;
// - a liquid (water): the share that gets through one metre of it, so deep
//   water hides its bed. Light of the liquid's own colour gets further.

const MAT_LIQUID: u32 = 0x20000u;
// Pixels the clear pass draws: liquids and anything with transparency.
const MAT_SEE_THROUGH: u32 = 0xfe0000u;

// Transparency of a material's packed word (bits 18-23), 0 to 1.
fn mat_clear(packed: u32) -> f32 {
    return f32((packed >> 18u) & 63u) / 63.0;
}

fn is_clear(material: u32) -> bool {
    return ((bitcast<u32>(mat_table[material].w) >> 18u) & 63u) != 0u;
}

// The material's colour with its brightest channel at 1.
fn hue_of(albedo: vec3<f32>) -> vec3<f32> {
    return albedo / max(max(albedo.x, max(albedo.y, albedo.z)), 1e-3);
}

// Share of light left after `len` metres of a liquid.
fn liquid_pass(m: vec4<f32>, len: f32) -> vec3<f32> {
    let through = clamp(mat_clear(bitcast<u32>(m.w)), 0.01, 0.999);
    return exp((log(through) * max(len, 0.0)) * mix(vec3<f32>(1.7), vec3<f32>(0.45), hue_of(m.xyz)));
}

// Share of light left after one pane of a see-through solid.
fn pane_pass(m: vec4<f32>) -> vec3<f32> {
    return mat_clear(bitcast<u32>(m.w)) * hue_of(m.xyz);
}
