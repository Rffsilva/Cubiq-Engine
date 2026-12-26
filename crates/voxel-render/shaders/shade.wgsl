// Shading: sun with shadow, bounced light (or sky ambient) times AO,
// distance fog, debug views.
// Output is linear HDR at internal resolution.

@group(1) @binding(0) var depth_in: texture_2d<f32>;
@group(1) @binding(1) var id_in: texture_2d<u32>;
@group(1) @binding(2) var steps_in: texture_2d<u32>;
@group(1) @binding(3) var shadow_in: texture_2d<f32>;
@group(1) @binding(4) var colour_out: texture_storage_2d<rgba16float, write>;

@group(1) @binding(5) var<uniform> light: Light;

const MAT_METAL: u32 = 0x10000u;
// Water shading (Settings::water_quality >= 1; shaders::shade sets it).
const WATER_ON: bool = true;

// SKY {
// Up to "SKY }" also goes into the grass, leaves and fur shaders
// (shaders.rs); it may use only `frame` and `light`.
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

// Sun glow scattered in haze, seen looking along d.
fn haze(d: vec3<f32>) -> vec3<f32> {
    let s = max(dot(d, frame.sun), 0.0);
    return light.sun_colour * (light.fog_sun * (0.06 + 0.3 * pow(s, 10.0)) * s);
}

// Height fog: at fog_base the fog is this many times thicker than the
// distance fog, thinning by e every fog_height metres up.
const HEIGHT_FOG_BOOST: f32 = 6.0;

// Fog over distance t along d: x = fraction of the view fogged, y = the
// share of it that is the height fog layer. The distance fog plus, with
// height fog, a low layer whose optical depth is the integral of its
// density along the ray (closed form).
fn fog_amount(t: f32, d: vec3<f32>) -> vec2<f32> {
    let tau = t / light.fog_distance;
    var layer = 0.0;
    if (light.fog_height > 0.0) {
        let h0 = (light.camera_y - light.fog_base) / light.fog_height;
        let k = max(d.y * t / light.fog_height, -60.0);
        var g = 1.0 - 0.5 * k;
        if (abs(k) > 1e-3) {
            g = (1.0 - exp(-k)) / k;
        }
        layer = tau * HEIGHT_FOG_BOOST * exp(clamp(-h0, -60.0, 20.0)) * g;
    }
    return vec2<f32>(1.0 - exp(-(tau + layer)), layer / max(tau + layer, 1e-20));
}

// Colour of fog seen along d. The layer of height fog is lit like the
// horizon whichever way one looks into it (not the grey below the horizon).
fn fog_colour(d: vec3<f32>, layer: f32) -> vec3<f32> {
    var c = sky(d) + haze(d);
    if (layer > 0.0) {
        let flat_d = vec3<f32>(d.x, max(d.y, 0.0), d.z);
        let side = select(normalize(flat_d), vec3<f32>(1.0, 0.0, 0.0), dot(flat_d, flat_d) < 1e-6);
        c = mix(c, sky(side) + haze(side), layer);
    }
    return c;
}

// Light of the lamps (game.light) on a surface at p (metres from the
// camera) facing n. A little wraps round edges, so cubes do not turn black
// on their far faces; the edge of the radius is smooth.
fn lamp_light(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < light.lamp_count; i++) {
        let l = light.lamps[i];
        let v = l.at - p;
        let d2 = dot(v, v) / (l.radius * l.radius);
        if (d2 >= 1.0) {
            continue;
        }
        let w = 1.0 - d2;
        let ndl = max(dot(n, v) / max(length(v), 0.05) * 0.85 + 0.15, 0.0);
        sum += l.colour * (ndl * w * w / (1.0 + 10.0 * d2));
    }
    return sum * GLOW_SCALE;
}
// SKY }

// Slope (dh/dx, dh/dz) of four travelling waves at world x, z (wrapped to
// WATER_PERIOD). Wave vectors are whole cycles per period, so the pattern
// is seamless across the wrap; speeds follow deep-water dispersion.
fn wave_slope(p: vec2<f32>, time: f32) -> vec2<f32> {
    let waves = array<vec3<f32>, 4>(
        // (cycles per period in x, in z, steepness)
        vec3<f32>(150.0, 40.0, 0.050),
        vec3<f32>(-120.0, 190.0, 0.040),
        vec3<f32>(260.0, -230.0, 0.030),
        vec3<f32>(-90.0, -470.0, 0.022),
    );
    var g = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let kv = waves[i].xy * (6.2831853 / WATER_PERIOD);
        let k = length(kv);
        let ph = dot(kv, p) - sqrt(9.81 * k) * time;
        g += (kv / k) * (waves[i].z * cos(ph));
    }
    return g;
}

// The world seen in a reflection from o (metres from the camera) along r.
// `cone`: how wide a pixel's footprint already is at o (metres).
fn water_reflection(o: vec3<f32>, r: vec3<f32>, t0: f32, cone: f32) -> vec3<f32> {
// WATER TRACE {
    var p: RayParams;
    p.cone0 = cone;
    p.cone_slope = frame.cone_slope;
    p.noise = 0.5;
    p.max_steps = 96u;
    p.crossfade = false;
    p.cone_lod = true;
    p.beam = false;
    p.bias = 0.0;
    let h = trace(o, r, t0, MISS_T, 0u, p);
    if (h.hit) {
        let m = mat_table[h.material].base;
        let hn = face_normal(h.face);
        let amb = light.ambient_sky * (0.65 + 0.35 * hn.y) + light.ambient_ground * (0.5 - 0.5 * hn.y);
        var c = m.xyz * (light.sun_colour * (max(dot(hn, frame.sun), 0.0) * 0.8) + amb * 0.8);
        c += m.xyz * (f32((bitcast<u32>(m.w) >> 8u) & 255u) / 255.0 * GLOW_SCALE * light.glow);
        let fog = 1.0 - exp(-h.t / light.fog_distance);
        return mix(c, sky(r), fog);
    }
// WATER TRACE }
    return sky(r);
}

// A water surface hit at distance t along d: waves bend the normal of top
// faces; the sky (or, at water quality 2, the world) reflects by Fresnel
// over the water's own colour; the sun glints.
fn shade_water(d: vec3<f32>, t: f32, nf: vec3<f32>, albedo: vec3<f32>, lit: f32, ao: f32, vs: f32) -> vec3<f32> {
    var n = nf;
    if (nf.y > 0.5 && light.water_waves > 0.0) {
        // Waves fade with distance before they shimmer under a pixel.
        let fade = 1.0 / (1.0 + t * frame.cone_slope * 4.0);
        let g = wave_slope(light.water_origin + (d * t).xz, frame.time) * (light.water_waves * fade);
        n = normalize(vec3<f32>(-g.x, 1.0, -g.y));
    }
    var r = reflect(d, n);
    r = normalize(vec3<f32>(r.x, max(r.y, 0.02), r.z));
    let cosv = clamp(dot(n, -d), 0.0, 1.0);
    let fres = 0.02 + 0.98 * pow(1.0 - cosv, 5.0);
    let o = d * t + nf * (0.25 * vs);
    let refl = water_reflection(o, r, 0.5 * vs, frame.cone0 + frame.cone_slope * t);
    let ndl = max(dot(nf, frame.sun), 0.0);
    // Water absorbs: its body is darker than an opaque surface of its colour.
    let body = albedo * (light.sun_colour * (ndl * lit * 0.2) + light.ambient_sky * (ao * 0.4) + lamp_light(d * t, nf) * 0.4);
    let h = normalize(frame.sun - d);
    let glint = pow(max(dot(n, h), 0.0), 800.0) * (808.0 / 25.0) * lit;
    return mix(body, refl, fres) + light.sun_colour * (glint * fres);
}

// Half-resolution shadow, upsampled: average the 2x2 nearest shadow
// samples that were traced from a surface at about this distance.
fn shadow_at(c: vec2<i32>, t: f32) -> vec3<f32> {
    let half = vec2<i32>((vec2<u32>(frame.width, frame.height) + vec2<u32>(1u)) / 2u);
    let base = (c + vec2<i32>(1)) / 2 - vec2<i32>(1);
    let h0 = clamp(c / 2, vec2<i32>(0), half - 1);
    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let q = clamp(base + vec2<i32>(i, j), vec2<i32>(0), half - 1);
            let s = textureLoad(shadow_in, q, 0).xy;
            let w = select(0.0, 1.0, abs(s.y - t) <= 0.03 * t + 0.1);
            sum += shadow_unpack(s.x) * w;
            wsum += w;
        }
    }
    if (wsum > 0.0) {
        return sum / wsum;
    }
    return shadow_unpack(textureLoad(shadow_in, h0, 0).x);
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

// MAIN {
// Toon look (light.toon): is a pixel r pixels from c, in any of 8
// directions, the sky or well behind the plane of c's surface? Then c is on
// the edge of what is in front, and gets a line. Neighbours on the same
// plane (the ground going away) are not edges.
fn toon_world_edge(c: vec2<i32>, t: f32, n: vec3<f32>, d: vec3<f32>, r: f32) -> bool {
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let top = vec2<i32>(i32(frame.width) - 1, i32(frame.height) - 1);
    let p = d * t;
    // Seen edge-on (far ground), depths jump between rows: ask for more,
    // and no line against the sky at the horizon.
    let facing = max(dot(n, -d), 0.02);
    let slack = 0.03 / min(facing * 4.0, 1.0);
    for (var k = 0; k < 8; k++) {
        let a = f32(k) * 0.7853982;
        let q = clamp(c + vec2<i32>(round(vec2<f32>(cos(a), sin(a)) * r)), vec2<i32>(0), top);
        let far = textureLoad(depth_in, q, 0).x;
        let dq = camera_dir(vec2<f32>(q) + 0.5 + frame.jitter, size);
        // Where q's ray would meet c's plane; edge-on planes say nothing.
        let along = dot(n, dq);
        let on_plane = select(t, dot(n, p) / along, along < -0.05);
        let sky_there = (facing > 0.15 || t < 80.0) && id_face(textureLoad(id_in, q, 0).x) >= 6u;
        if (sky_there || far > on_plane * (1.0 + slack) + 0.05) {
            return true;
        }
    }
    return false;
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
    let sunlight = shadow_at(c, t);
    let lit = max(sunlight.x, max(sunlight.y, sunlight.z));
    let face = id_face(id);
    let hit = face < 6u;
    var n = face_normal(face);
    var albedo = vec3<f32>(0.0);
    var rough = 1.0;
    var emission = 0.0;
    var metal = false;
    var liquid = false;
    if (hit) {
        let packed = bitcast<u32>(mat_table[id_material(id)].base.w);
        // SEE-THROUGH SKIP
        let k = surface_at(id, obj, d * t, d, t);
        n = k.normal;
        albedo = k.albedo;
        rough = k.rough;
        emission = f32((packed >> 8u) & 255u) / 255.0;
        metal = (packed & MAT_METAL) != 0u;
        liquid = WATER_ON && (packed & MAT_LIQUID) != 0u;
    }
    var ao = 1.0;
    if (hit && obj == 0u && (frame.flags & FLAG_AO) != 0u) {
        let l = frame.levels[id_level(id)];
        ao = face_ao(id_level(id), face, l.cam_local + d * (t / l.voxel_size));
    }

    var col = vec3<f32>(0.0);
    switch frame.debug_view {
// EXTRA {
// Left out of the pipeline for ordinary frames (shaders::shade_lean): on an
// M1 code that never runs still costs registers.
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
        case 9u: {
            var g = vec3<f32>(0.0);
            if (hit) {
                g = gi_ambient(n);
// GI {
                if ((frame.flags & FLAG_GI) != 0u) {
                    let vs = frame.levels[id_level(id)].voxel_size;
                    let l = gi_light_smooth(d * t - n * (0.5 * vs), n, t, gi_rand3(gid.x, gid.y, 53u));
                    g = mix(g, l.xyz, l.w);
                }
// GI }
            }
            col = g * ao;
        }
// EXTRA }
        default: {
            if (hit && liquid) {
                let vs = frame.levels[id_level(id)].voxel_size;
                col = shade_water(d, t, n, albedo, lit, ao, vs);
                let fog = fog_amount(t, d);
                col = mix(col, fog_colour(d, fog.y), fog.x);
            }
// EXTRA {
            else if (hit && light.toon > 0.5) {
                // TOON: the drawn look on the world, as smooth_light.wgsl
                // draws figures: two flat tones from a key light tied to
                // the camera, the shade a tint, no gloss, hard-edged sun,
                // and a line where something stands in front of what is
                // behind it.
                let up = vec3<f32>(0.0, 1.0, 0.0);
                let key = normalize(up + (-d) * 0.75 + cross(-d, up) * 0.55);
                let mid = normalize(up * 0.8 - d);
                var round_about = light.ambient_sky * 0.8 + light.ambient_ground * 0.2;
// GI {
                if ((frame.flags & FLAG_GI) != 0u) {
                    let vs = frame.levels[id_level(id)].voxel_size;
                    let g = gi_light_smooth(d * t - n * (0.5 * vs), mid, t, gi_rand3(gid.x, gid.y, 53u));
                    round_about = mix(round_about, g.xyz, g.w);
                }
// GI }
                round_about += lamp_light(d * t, mid);
                // Flat faces: the bumps of a texture would break a low sun
                // into speckles of light and shade.
                let flat = face_normal(face);
                let ndl = dot(flat, frame.sun);
                // Under a figure's feet the ground is in its shadow tone.
                let touch = contact_shade(d * t, flat);
                let sunny = smoothstep(0.1, 0.16, ndl) * smoothstep(0.4, 0.6, lit) * (1.0 - touch);
                let level = toon_level(dot(flat, key), sunny, light.toon_tones);
                let shade = mix(light.toon_shadow, vec3<f32>(1.0), level);
                col = albedo * shade * (round_about + light.sun_colour * (sunny * 0.45)) * (1.0 - 0.7 * touch);
                if (light.ink > 0.5) {
                    col *= toon_hatch(c, 1.0 - level, f32(frame.height));
                }
                let wide = light.outline_width * f32(frame.height) / 1080.0 * (1.0 + light.line_swell * (1.0 - level));
                if (wide >= 0.5) {
                    let r = max(wide, 1.0);
                    if (toon_world_edge(c, t, flat, d, r) || (r >= 3.0 && toon_world_edge(c, t, flat, d, r * 0.5))) {
                        col = select(light.outline_colour, albedo * round_about * vec3<f32>(0.10, 0.06, 0.08), light.outline_own > 0.5);
                    }
                }
                col += albedo * (emission * GLOW_SCALE * light.glow);
                let fog = fog_amount(t, d);
                col = mix(col, fog_colour(d, fog.y), fog.x);
            }
// EXTRA }
            else if (hit) {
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
                var amb = sky_amb;
// GI {
                if ((frame.flags & FLAG_GI) != 0u) {
                    // Bounced light from the light cache (gi.wgsl).
                    let vs = frame.levels[id_level(id)].voxel_size;
                    let g = gi_light_smooth(d * t - n * (0.5 * vs), n, t, gi_rand3(gid.x, gid.y, 53u));
                    amb = mix(sky_amb, g.xyz, g.w);
                }
// GI }
                col += diffuse * (light.sun_colour * sunlight * ndl + amb * ao + lamp_light(d * t, n) * (0.5 + 0.5 * ao));
                col *= 1.0 - 0.7 * contact_shade(d * t, n);
                col += albedo * (emission * GLOW_SCALE * light.glow);
                let fog = fog_amount(t, d);
                col = mix(col, fog_colour(d, fog.y), fog.x);
            } else if ((frame.flags & FLAG_ALONE) == 0u) {
                // Haze over the horizon, fading towards the zenith.
                col = sky(d) + haze(d) * (1.0 - smoothstep(0.0, 0.4, abs(d.y)));
            }
        }
    }
    // SEE-THROUGH MEDIUM
    // Alpha: hit distance for the temporal pass (OPT_TEMPORAL_PACKED_DEPTH;
    // sky and anything past half float range saturate to 65504).
    textureStore(colour_out, c, vec4<f32>(col, min(t, 65504.0)));
}
// MAIN }
