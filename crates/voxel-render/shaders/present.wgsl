// Scales the internal image to the output, tonemaps and draws the HUD.
// The source is the temporal upscaler's output-resolution history (or the
// internal image when the upscaler is off: bilinear fallback).

struct PresentParams {
    // Part of the internal texture that holds this frame (dynamic resolution
    // renders into a sub-rectangle).
    uv_scale: vec2<f32>,
    output_size: vec2<f32>,
    hud_origin: vec2<f32>,
    hud_scale: f32,
    hud_enabled: u32,
    hud_cols: u32,
    hud_rows: u32,
    exposure: f32,
    // Colour grading and bloom (present.rs Grade); defaults change nothing.
    bloom: f32,
    saturation: f32,
    contrast: f32,
    warmth: f32,
    vignette: f32,
    // 0: colour; 1: black ink on white; 2: white on black.
    ink: f32,
    // 1: what is near keep's hue stays in colour under ink.
    keep_on: f32,
    _pad0: vec2<f32>,
    keep: vec3<f32>,
    _pad1: f32,
}

@group(0) @binding(0) var<uniform> params: PresentParams;
// SOURCE IO {
// Replaced by present_packed_io.wgsl when OPT_TEMPORAL_PACKED_HISTORY is on.
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var src_sampler: sampler;

fn src_colour(uv: vec2<f32>, px: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(src, src_sampler, uv, 0.0).rgb;
}
// SOURCE IO }
@group(0) @binding(3) var<storage, read> font: array<u32>;
@group(0) @binding(4) var<storage, read> hud_text: array<u32>;
// Bloom chain result (bloom.wgsl), after exposure; black when off.
@group(0) @binding(5) var bloom_tex: texture_2d<f32>;
@group(0) @binding(6) var bloom_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

const GLYPH_W: u32 = 8u;
const GLYPH_H: u32 = 16u;

// Returns (coverage, inside_text_box).
fn hud_sample(px: vec2<f32>) -> vec2<f32> {
    let local = (px - params.hud_origin) / params.hud_scale;
    if (any(local < vec2<f32>(0.0))) {
        return vec2<f32>(0.0);
    }
    let cell = vec2<u32>(local) / vec2<u32>(GLYPH_W, GLYPH_H);
    if (cell.x >= params.hud_cols || cell.y >= params.hud_rows) {
        return vec2<f32>(0.0);
    }
    let ch = hud_text[cell.y * params.hud_cols + cell.x];
    if (ch == 0u) {
        return vec2<f32>(0.0);
    }
    if (ch <= 32u || ch > 126u) {
        return vec2<f32>(0.0, 1.0);
    }
    let g = ch - 32u;
    let inner = vec2<u32>(local) % vec2<u32>(GLYPH_W, GLYPH_H);
    let word = font[g * 4u + inner.y / 4u];
    let row = (word >> ((inner.y % 4u) * 8u)) & 0xffu;
    return vec2<f32>(f32((row >> inner.x) & 1u), 1.0);
}

// Colour grading on the tonemapped image (linear, 0-1): warmth, then
// contrast around mid grey in a perceptual (square root) space, then
// saturation, then the vignette.
fn grade(c_in: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    var c = c_in;
    if (params.warmth != 0.0) {
        c *= vec3<f32>(1.0 + 0.16 * params.warmth, 1.0 + 0.02 * params.warmth, 1.0 - 0.16 * params.warmth);
    }
    if (params.contrast != 1.0) {
        let g = (sqrt(max(c, vec3<f32>(0.0))) - 0.5) * params.contrast + 0.5;
        c = max(g, vec3<f32>(0.0));
        c *= c;
    }
    if (params.saturation != 1.0) {
        let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
        c = max(mix(vec3<f32>(l), c, params.saturation), vec3<f32>(0.0));
    }
    if (params.ink > 0.5) {
        // A drawing in ink: paper and ink in a few hard steps; the toon
        // shading has hatched the shade already.
        let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
        var bw = 0.08 + 0.87 * smoothstep(0.1, 0.16, l);
        bw = mix(bw, 0.97, smoothstep(0.5, 0.56, l));
        if (params.ink > 1.5) {
            bw = 1.0 - bw;
        }
        var kept = 0.0;
        if (params.keep_on > 0.5) {
            // Hue and colourfulness near the kept colour stay in colour.
            let k = params.keep / max(max(params.keep.r, max(params.keep.g, params.keep.b)), 1e-4);
            let m = c / max(max(c.r, max(c.g, c.b)), 1e-4);
            let chroma = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
            kept = (1.0 - smoothstep(0.12, 0.3, distance(k, m))) * smoothstep(0.05, 0.12, chroma);
        }
        c = mix(vec3<f32>(bw), c, kept);
    }
    if (params.vignette > 0.0) {
        let a = params.output_size.x / params.output_size.y;
        let r = length((uv - 0.5) * vec2<f32>(a, 1.0)) / length(vec2<f32>(a, 1.0) * 0.5);
        c *= 1.0 - params.vignette * 0.6 * smoothstep(0.35, 1.0, r);
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var c = src_colour(in.uv * params.uv_scale, in.pos.xy);
    // Filmic tonemap (Narkowicz ACES fit) from linear HDR; the sRGB
    // surface applies the transfer curve.
    c = c * params.exposure;
    if (params.bloom > 0.0) {
        c += textureSampleLevel(bloom_tex, bloom_sampler, in.uv, 0.0).rgb * params.bloom;
    }
    c = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    c = grade(c, in.uv);
    if (params.hud_enabled != 0u) {
        let h = hud_sample(in.pos.xy);
        if (h.y > 0.0) {
            c = mix(c * 0.35, vec3<f32>(1.0, 1.0, 0.92), h.x);
        }
    }
    return vec4<f32>(c, 1.0);
}
