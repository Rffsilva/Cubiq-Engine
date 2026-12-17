// egui painter. Vertex colours and textures are gamma (sRGB) encoded and
// premultiplied; the fragment shader converts to linear when the target
// format is sRGB, so blending happens where the GPU expects it.

struct Locals {
    screen_size: vec2<f32>,
    srgb_target: u32,
    _pad: u32,
};
@group(0) @binding(0) var<uniform> locals: Locals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

fn unpack(c: u32) -> vec4<f32> {
    return vec4<f32>(f32(c & 255u), f32((c >> 8u) & 255u), f32((c >> 16u) & 255u), f32(c >> 24u)) / 255.0;
}

@vertex
fn vs_main(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) c: u32) -> VOut {
    var o: VOut;
    o.pos = vec4<f32>(2.0 * p.x / locals.screen_size.x - 1.0, 1.0 - 2.0 * p.y / locals.screen_size.y, 0.0, 1.0);
    o.uv = uv;
    o.color = unpack(c);
    return o;
}

fn linear_from_gamma(s: vec3<f32>) -> vec3<f32> {
    let lo = s / 12.92;
    let hi = pow((s + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, s < vec3<f32>(0.04045));
}

@fragment
fn fs_main(i: VOut) -> @location(0) vec4<f32> {
    let c = i.color * textureSample(tex, samp, i.uv);
    if locals.srgb_target == 1u {
        // Premultiplied: convert colour/alpha, then re-premultiply.
        if c.a <= 0.0 {
            return vec4<f32>(0.0);
        }
        return vec4<f32>(linear_from_gamma(c.rgb / c.a) * c.a, c.a);
    }
    return c;
}
