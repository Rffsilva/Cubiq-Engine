// Shading: sun with shadow, sky ambient times AO, distance fog, debug views.
// Output is linear HDR at internal resolution.

@group(1) @binding(0) var depth_in: texture_2d<f32>;
@group(1) @binding(1) var id_in: texture_2d<u32>;
@group(1) @binding(2) var steps_in: texture_2d<u32>;
@group(1) @binding(3) var shadow_in: texture_2d<f32>;
@group(1) @binding(4) var colour_out: texture_storage_2d<rgba16float, write>;

const SUN_COLOUR: vec3<f32> = vec3<f32>(2.7, 2.5, 2.2);
const FOG_DISTANCE: f32 = 2200.0;

fn sky(d: vec3<f32>) -> vec3<f32> {
    let h = clamp(d.y, -0.2, 1.0);
    let zenith = vec3<f32>(0.16, 0.32, 0.72);
    let horizon = vec3<f32>(0.62, 0.74, 0.88);
    var c = mix(horizon, zenith, pow(max(h, 0.0), 0.55));
    if (h < 0.0) {
        c = mix(horizon, vec3<f32>(0.35, 0.38, 0.4), min(-h * 5.0, 1.0));
    }
    let s = max(dot(d, frame.sun), 0.0);
    c += vec3<f32>(1.0, 0.85, 0.6) * (pow(s, 12.0) * 0.35 + pow(s, 900.0) * 20.0);
    return c;
}

// A shadow sample's lit value: x holds lit + 2 * age (shadow.wgsl).
fn shadow_lit(x: f32) -> f32 {
    return x - 2.0 * floor(x * 0.5);
}

// Half-resolution shadow, upsampled: average the 2x2 nearest shadow
// samples that were traced from a surface at about this distance.
fn shadow_at(c: vec2<i32>, t: f32) -> f32 {
    let half = vec2<i32>((vec2<u32>(frame.width, frame.height) + vec2<u32>(1u)) / 2u);
    let base = (c + vec2<i32>(1)) / 2 - vec2<i32>(1);
    let h0 = clamp(c / 2, vec2<i32>(0), half - 1);
    var sum = 0.0;
    var wsum = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let q = clamp(base + vec2<i32>(i, j), vec2<i32>(0), half - 1);
            let s = textureLoad(shadow_in, q, 0).xy;
            let w = select(0.0, 1.0, abs(s.y - t) <= 0.03 * t + 0.1);
            sum += shadow_lit(s.x) * w;
            wsum += w;
        }
    }
    if (wsum > 0.0) {
        return sum / wsum;
    }
    return shadow_lit(textureLoad(shadow_in, h0, 0).x);
}

fn heat(x: f32) -> vec3<f32> {
    let v = clamp(x, 0.0, 1.0);
    return clamp(vec3<f32>(v * 3.0, v * 3.0 - 1.0, v * 3.0 - 2.0), vec3<f32>(0.0), vec3<f32>(1.0)) + vec3<f32>(0.0, 0.0, 0.25 * (1.0 - v));
}

fn level_colour(l: u32) -> vec3<f32> {
    switch l {
        case 0u: { return vec3<f32>(0.9, 0.25, 0.2); }
        case 1u: { return vec3<f32>(0.95, 0.6, 0.15); }
        case 2u: { return vec3<f32>(0.9, 0.9, 0.2); }
        case 3u: { return vec3<f32>(0.3, 0.85, 0.3); }
        case 4u: { return vec3<f32>(0.2, 0.75, 0.9); }
        case 5u: { return vec3<f32>(0.3, 0.35, 0.95); }
        case 6u: { return vec3<f32>(0.75, 0.3, 0.9); }
        default: { return vec3<f32>(0.5); }
    }
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= frame.width || gid.y >= frame.height) {
        return;
    }
    let c = vec2<i32>(gid.xy);
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let d = camera_dir(vec2<f32>(gid.xy) + 0.5 + frame.jitter, size);
    let t = textureLoad(depth_in, c, 0).x;
    let id = textureLoad(id_in, c, 0).x;
    let steps = textureLoad(steps_in, c, 0).x;
    let lit = shadow_at(c, t);
    let face = id_face(id);
    let hit = face < 6u;
    let n = face_normal(face);
    var albedo = vec3<f32>(0.0);
    if (hit) {
        albedo = mat_table[id_material(id)].xyz * (0.9 + 0.2 * id_variation(id));
    }
    let ao = id_ao(id);

    var col = vec3<f32>(0.0);
    switch frame.debug_view {
        case 1u: {
            col = select(vec3<f32>(0.0), n * 0.5 + 0.5, hit);
        }
        case 2u: {
            col = select(sky(d) * 0.3, level_colour(id_level(id)) * (0.55 + 0.45 * max(dot(n, frame.sun), 0.0)), hit);
        }
        case 3u: {
            col = heat(f32(steps) / 192.0);
        }
        case 4u: {
            col = select(vec3<f32>(0.25), vec3<f32>(1.0, 0.1, 0.6), id_fallback(id));
            if (hit && !id_fallback(id)) {
                col = albedo * 0.6;
            }
        }
        case 5u: {
            col = select(sky(d), albedo, hit);
        }
        case 6u: {
            col = vec3<f32>(select(1.0, ao, hit));
        }
        case 7u: {
            col = vec3<f32>(select(1.0, lit, hit));
        }
        case 8u: {
            col = vec3<f32>(fract(log2(max(t, 0.01)) * 0.5));
        }
        default: {
            if (hit) {
                let ndl = max(dot(n, frame.sun), 0.0);
                let sky_amb = vec3<f32>(0.34, 0.42, 0.56) * (0.65 + 0.35 * n.y) + vec3<f32>(0.10, 0.09, 0.07) * (0.5 - 0.5 * n.y);
                col = albedo * (SUN_COLOUR * ndl * lit + sky_amb * ao);
                let fog = 1.0 - exp(-t / FOG_DISTANCE);
                col = mix(col, sky(d), fog);
            } else {
                col = sky(d);
            }
        }
    }
    // Alpha: hit distance for the temporal pass (OPT_TEMPORAL_PACKED_DEPTH;
    // sky and anything past half float range saturate to 65504).
    textureStore(colour_out, c, vec4<f32>(col, min(t, 65504.0)));
}
