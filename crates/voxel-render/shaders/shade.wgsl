// Shading: sun with shadow, sky ambient times AO, distance fog, debug views.
// Output is linear HDR at internal resolution.

@group(1) @binding(0) var depth_in: texture_2d<f32>;
@group(1) @binding(1) var id_in: texture_2d<u32>;
@group(1) @binding(2) var steps_in: texture_2d<u32>;
@group(1) @binding(3) var shadow_in: texture_2d<f32>;
@group(1) @binding(4) var colour_out: texture_storage_2d<rgba16float, write>;

// The world's light (LightUniform in frame.rs); its default is the
// classic fixed afternoon light.
struct Light {
    sun_colour: vec3<f32>,
    fog_distance: f32,
    zenith: vec3<f32>,
    glow: f32,
    horizon: vec3<f32>,
    _pad0: f32,
    ambient_sky: vec3<f32>,
    _pad1: f32,
    ambient_ground: vec3<f32>,
    _pad2: f32,
    sun_disc: vec3<f32>,
    _pad3: f32,
}
@group(1) @binding(5) var<uniform> light: Light;

// Glow of emission 1 (the sun is about 2.7).
const GLOW_SCALE: f32 = 1.5;
const MAT_METAL: u32 = 0x10000u;

fn sky(d: vec3<f32>) -> vec3<f32> {
    let h = clamp(d.y, -0.2, 1.0);
    var c = mix(light.horizon, light.zenith, pow(max(h, 0.0), 0.55));
    if (h < 0.0) {
        // Below the horizon: the classic grey, scaled with the sky.
        let below = vec3<f32>(0.35, 0.38, 0.4) * (dot(light.horizon, vec3<f32>(0.3, 0.5, 0.2)) / 0.732);
        c = mix(light.horizon, below, min(-h * 5.0, 1.0));
    }
    let s = max(dot(d, frame.sun), 0.0);
    c += light.sun_disc * (pow(s, 12.0) * 0.35 + pow(s, 900.0) * 20.0) * min(dot(light.sun_colour, vec3<f32>(0.3, 0.5, 0.2)) / 2.5, 1.0);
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
    let steps_obj = textureLoad(steps_in, c, 0).x;
    let steps = steps_obj & 0xffffu;
    let obj = steps_obj >> 16u;
    let lit = shadow_at(c, t);
    let face = id_face(id);
    let hit = face < 6u;
    var n = face_normal(face);
    if (hit && obj > 0u) {
        n = obj_normal(obj - 1u, face);
    }
    var albedo = vec3<f32>(0.0);
    var rough = 1.0;
    var emission = 0.0;
    var metal = false;
    if (hit) {
        let m = mat_table[id_material(id)];
        let packed = bitcast<u32>(m.w);
        let variation = f32(packed >> 24u) / 255.0;
        albedo = m.xyz * (1.0 - 0.5 * variation + variation * id_variation(id));
        rough = f32(packed & 255u) / 255.0;
        emission = f32((packed >> 8u) & 255u) / 255.0;
        metal = (packed & MAT_METAL) != 0u;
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
                let sky_amb = light.ambient_sky * (0.65 + 0.35 * n.y) + light.ambient_ground * (0.5 - 0.5 * n.y);
                var diffuse = albedo;
                // Smooth materials (roughness under 0.5) get a sun
                // highlight and a sky reflection; metals tint both.
                let shine = smoothstep(0.5, 0.0, rough);
                if (shine > 0.0) {
                    let spec_col = select(vec3<f32>(0.04), albedo, metal);
                    if (metal) {
                        diffuse = albedo * mix(1.0, 0.15, shine);
                    }
                    let h = normalize(frame.sun - d);
                    let p = exp2(11.0 * (1.0 - rough) + 1.0);
                    let s = pow(max(dot(n, h), 0.0), p) * (p + 8.0) / 25.0;
                    let fres = spec_col + (1.0 - spec_col) * pow(1.0 - max(dot(n, -d), 0.0), 5.0);
                    col += light.sun_colour * fres * (s * ndl * lit * shine);
                    col += sky(reflect(d, n)) * fres * (shine * ao * 0.6);
                }
                col += diffuse * (light.sun_colour * ndl * lit + sky_amb * ao);
                col += albedo * (emission * GLOW_SCALE * light.glow);
                let fog = 1.0 - exp(-t / light.fog_distance);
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
