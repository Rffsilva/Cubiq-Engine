// The traced distances into the depth buffer and the strand passes'
// distance image (full-screen triangle).

@group(1) @binding(0) var depth_in: texture_2d<f32>;

const NEAR: f32 = 0.02;

struct SeedOut {
    @location(0) colour: vec4<f32>,
    @location(1) t: f32,
    @builtin(frag_depth) z: f32,
}

@vertex
fn vs_seed(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(vi & 1u) * 4.0 - 1.0, f32(vi >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}

@fragment
fn fs_seed(@builtin(position) at: vec4<f32>) -> SeedOut {
    let t = textureLoad(depth_in, vec2<i32>(at.xy), 0).x;
    let d = camera_dir(at.xy + frame.jitter, vec2<f32>(f32(frame.width), f32(frame.height)));
    // Strand roots sit in the surface: a hair behind it.
    let z = (t + 0.004) * dot(d, frame.forward);
    return SeedOut(vec4<f32>(0.0), t, clamp(NEAR / z, 0.0, 1.0));
}
