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
const MAT_LIQUID: u32 = 0x20000u;
// Water shading (Settings::water_quality >= 1; shaders::shade sets it).
const WATER_ON: bool = true;
// Waves repeat every this many metres (WATER_PERIOD_M in renderer.rs).
const WATER_PERIOD: f32 = 1024.0;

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
        let m = mat_table[h.material];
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
    let body = albedo * (light.sun_colour * (ndl * lit * 0.2) + light.ambient_sky * (ao * 0.4));
    let h = normalize(frame.sun - d);
    let glint = pow(max(dot(n, h), 0.0), 800.0) * (808.0 / 25.0) * lit;
    return mix(body, refl, fres) + light.sun_colour * (glint * fres);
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

// ---------------------------------------------- surface texture prototype
// Height and tint of a material's surface at a world point (metres), looked
// up in the plane of the voxel face. A production version bakes these into
// a texture array with mips; here they are worked out per pixel.
struct Tex {
    h: f32,          // height, metres
    tint: vec3<f32>, // multiplies the albedo
}

fn vnoise(p: vec2<f32>, seed: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = f32(hash2(i.x, i.y, seed) & 0xffffu) / 65535.0;
    let b = f32(hash2(i.x + 1, i.y, seed) & 0xffffu) / 65535.0;
    let c = f32(hash2(i.x, i.y + 1, seed) & 0xffffu) / 65535.0;
    let d = f32(hash2(i.x + 1, i.y + 1, seed) & 0xffffu) / 65535.0;
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Octaves finer than `px` metres fade to their average.
fn fbm(p: vec2<f32>, base: f32, octaves: u32, px: f32, seed: u32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var size = base;
    for (var k = 0u; k < octaves; k++) {
        let keep = 1.0 - smoothstep(0.4, 1.0, px / size);
        sum += amp * mix(0.5, vnoise(p / size, seed + k), keep);
        amp *= 0.5;
        size *= 0.5;
    }
    return sum;
}

// Distance to the nearest and second nearest cell point.
fn cells(p: vec2<f32>, seed: u32) -> vec3<f32> {
    let i = vec2<i32>(floor(p));
    var a = 9.0;
    var b = 9.0;
    var id = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let r = hash2(i.x + x, i.y + y, seed);
            let q = vec2<f32>(vec2<i32>(i.x + x, i.y + y)) + vec2<f32>(f32(r & 0xffu), f32((r >> 8u) & 0xffu)) / 255.0;
            let d = distance(p, q);
            if (d < a) {
                b = a;
                a = d;
                id = f32((r >> 16u) & 0xffu) / 255.0;
            } else if (d < b) {
                b = d;
            }
        }
    }
    return vec3<f32>(a, b, id);
}

fn surface(mat: u32, p: vec2<f32>, px: f32) -> Tex {
    if (mat >= 256u) { // a game's own materials: hide, for the demon test
        let c = cells(p / 0.022, 41u);
        let k = smoothstep(0.0, 0.25, c.y - c.x);
        let g = fbm(p, 0.012, 3u, px, 8u);
        let keep = 1.0 - smoothstep(0.4, 1.0, px / 0.022);
        let m = fbm(p, 0.25, 3u, px, 9u);
        return Tex(keep * (0.002 * k + 0.0025 * g), vec3<f32>(mix(1.0, mix(0.55, 0.85 + 0.3 * c.z, k), keep) * (0.8 + 0.4 * g) * (0.75 + 0.5 * m)));
    }
    switch mat {
        case 1u, 9u: { // grass: blades
            let b = fbm(p, 0.05, 4u, px, 5u);
            let tuft = fbm(p, 0.8, 4u, px, 9u);
            let t = mix(vec3<f32>(0.45, 0.5, 0.4), vec3<f32>(1.1, 1.1, 1.0), smoothstep(0.2, 0.65, b));
            return Tex(0.018 * b, t * mix(vec3<f32>(0.6, 0.75, 0.6), vec3<f32>(1.25, 1.05, 1.0), smoothstep(0.25, 0.7, tuft)));
        }
        case 13u: { // brick wall: 24 x 8 cm bricks, mortar
            let row = floor(p.y / 0.08);
            let q = vec2<f32>(p.x / 0.24 + 0.5 * f32(i32(row) & 1), p.y / 0.08);
            let f = fract(q);
            let e = min(min(f.x, 1.0 - f.x) * 0.24, min(f.y, 1.0 - f.y) * 0.08);
            let k = smoothstep(0.004, 0.008 + px, e);
            let r = f32(hash2(i32(floor(q.x)), i32(row), 7u) & 0xffu) / 255.0;
            let g = fbm(p, 0.03, 3u, px, 8u);
            return Tex(0.006 * k + 0.004 * g, mix(vec3<f32>(1.5, 2.3, 2.4), vec3<f32>(0.75 + 0.5 * r) * (0.75 + 0.5 * g), k));
        }
        case 6u: { // bark: long ridges
            let w = vec2<f32>(p.x + 0.03 * vnoise(p / 0.15, 2u), p.y * 0.18);
            let c = cells(w / 0.035, 11u);
            let r = smoothstep(0.02, 0.35, c.y - c.x);
            let g = fbm(p, 0.02, 2u, px, 8u);
            return Tex(0.014 * r + 0.004 * g, vec3<f32>(mix(0.4, 1.25, r) * (0.75 + 0.5 * g)));
        }
        case 7u, 8u: { // leaves
            let c = cells(p / 0.045, 21u);
            let k = smoothstep(0.0, 0.3, c.y - c.x);
            return Tex(0.012 * k * (0.4 + c.z), vec3<f32>(mix(0.35, 0.75 + 0.6 * c.z, k)));
        }
        case 3u, 17u: { // rock: cracked slabs and grain
            let w = p + 0.05 * vec2<f32>(vnoise(p / 0.12, 3u), vnoise(p / 0.12, 4u));
            let c = cells(w / 0.33, 31u);
            let k = smoothstep(0.0, 0.06, c.y - c.x);
            let g = fbm(p, 0.16, 5u, px, 8u);
            return Tex(0.015 * k + 0.035 * g, vec3<f32>(mix(0.5, 0.85 + 0.25 * c.z, k) * (0.6 + 0.8 * g)));
        }
        case 10u, 11u: { // concrete, asphalt: fine grain, stains
            let g = fbm(p, 0.03, 4u, px, 8u);
            let s = fbm(p, 0.9, 4u, px, 9u);
            return Tex(0.0025 * g, vec3<f32>((0.75 + 0.5 * g) * (0.7 + 0.6 * s)));
        }
        case 0u, 12u, 19u: {
            return Tex(0.0, vec3<f32>(1.0));
        }
        default: { // earth: grains and lumps
            let g = fbm(p, 0.09, 5u, px, 8u);
            return Tex(0.02 * g, vec3<f32>(0.55 + 0.9 * g));
        }
    }
}

// Rounded normal: which way is out, from the voxels around this one.
fn obj_solid(index: u32, ip: vec3<i32>) -> bool {
    let b = obj_meta[3u] + index * 16u;
    let dims = vec3<i32>(i32(obj_meta[b + 13u] & 0xffffu), i32(obj_meta[b + 13u] >> 16u), i32(obj_meta[b + 14u]));
    if (any(ip < vec3<i32>(0)) || any(ip >= dims)) {
        return false;
    }
    let bd = (dims + vec3<i32>(7)) / 8;
    let bc = ip >> vec3<u32>(3u);
    let bref = obj_vox[obj_meta[b + 12u] + u32(bc.x + bd.x * (bc.y + bd.y * bc.z))];
    let vi = cell512(ip & vec3<i32>(7));
    return bref != 0u && ((obj_vox[bref + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
}

fn round_normal(level: u32, obj: u32, v: vec3<i32>, nf: vec3<f32>) -> vec3<f32> {
    var g = vec3<f32>(0.0);
    for (var z = -2; z <= 2; z++) {
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                let o = vec3<i32>(x, y, z);
                var there = false;
                if (obj > 0u) {
                    there = obj_solid(obj - 1u, v + o);
                } else {
                    there = solid_at(level, v + o);
                }
                if (there) {
                    let f = vec3<f32>(o);
                    g -= f / max(dot(f, f), 1.0);
                }
            }
        }
    }
    let l = length(g);
    if (l < 0.5) {
        return nf;
    }
    return normalize(g / l + 0.35 * nf);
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
    var liquid = false;
    if (hit) {
        let m = mat_table[id_material(id)];
        let packed = bitcast<u32>(m.w);
        let variation = f32(packed >> 24u) / 255.0;
        albedo = m.xyz * (1.0 - 0.5 * variation + variation * id_variation(id));
        rough = f32(packed & 255u) / 255.0;
        emission = f32((packed >> 8u) & 255u) / 255.0;
        metal = (packed & MAT_METAL) != 0u;
        liquid = WATER_ON && (packed & MAT_LIQUID) != 0u;
        if (TEX_MODE > 0u && !liquid) {
            // Everything here is in the space of the voxel grid (the world
            // level's, or the moving object's own).
            let nl = face_normal(face);
            var hl: vec3<f32>;
            var vs: f32;
            var v: vec3<i32>;
            var w: vec3<f32>;
            if (obj > 0u) {
                let ob = obj_meta[3u] + (obj - 1u) * 16u;
                let r0 = obj_row(ob);
                let r1 = obj_row(ob + 4u);
                let r2 = obj_row(ob + 8u);
                let q = d * t;
                hl = vec3<f32>(dot(r0.xyz, q) + r0.w, dot(r1.xyz, q) + r1.w, dot(r2.xyz, q) + r2.w);
                vs = obj_voxel_size(obj - 1u);
                v = vec3<i32>(floor(hl - 0.5 * nl));
                w = hl * vs;
            } else {
                let l = frame.levels[id_level(id)];
                hl = l.cam_local + d * (t / l.voxel_size);
                vs = l.voxel_size;
                v = vec3<i32>(floor(hl - 0.5 * nl));
                // Wrapped every 4096 voxels to keep precision.
                w = (vec3<f32>((v + l.box_min * CHUNK_VOXELS) & vec3<i32>(4095)) + (hl - vec3<f32>(v))) * vs;
            }
            // Cubes face along an axis, so one plane is enough.
            var p = w.xz;
            var tu = vec3<f32>(1.0, 0.0, 0.0);
            var tv = vec3<f32>(0.0, 0.0, 1.0);
            if (abs(nl.x) > 0.5) {
                p = w.zy;
                tu = vec3<f32>(0.0, 0.0, 1.0);
                tv = vec3<f32>(0.0, 1.0, 0.0);
            } else if (abs(nl.z) > 0.5) {
                p = w.xy;
                tv = vec3<f32>(0.0, 1.0, 0.0);
            }
            // Footprint of a pixel on the face (ray cone).
            let px = t * frame.cone_slope / max(abs(dot(n, d)), 0.15);
            let e = max(0.001, 0.7 * px);
            let mt = id_material(id);
            let a = surface(mt, p, px);
            let b = surface(mt, p + vec2<f32>(e, 0.0), px);
            let c2 = surface(mt, p + vec2<f32>(0.0, e), px);
            albedo *= a.tint;
            var m2 = nl;
            if (TEX_MODE > 1u) {
                m2 = round_normal(id_level(id), obj, v, nl);
            }
            m2 = normalize(m2 - (tu * (b.h - a.h) + tv * (c2.h - a.h)) / e);
            n = m2;
            if (obj > 0u) {
                let ob = obj_meta[3u] + (obj - 1u) * 16u;
                n = normalize(obj_row(ob).xyz * m2.x + obj_row(ob + 4u).xyz * m2.y + obj_row(ob + 8u).xyz * m2.z);
            }
        }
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
        default: {
            if (hit && liquid) {
                let vs = frame.levels[id_level(id)].voxel_size;
                col = shade_water(d, t, n, albedo, lit, ao, vs);
                let fog = fog_amount(t, d);
                col = mix(col, fog_colour(d, fog.y), fog.x);
            } else if (hit) {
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
                col += diffuse * (light.sun_colour * ndl * lit + amb * ao);
                col += albedo * (emission * GLOW_SCALE * light.glow);
                let fog = fog_amount(t, d);
                col = mix(col, fog_colour(d, fog.y), fog.x);
            } else {
                // Haze over the horizon, fading towards the zenith.
                col = sky(d) + haze(d) * (1.0 - smoothstep(0.0, 0.4, abs(d.y)));
            }
        }
    }
    // Alpha: hit distance for the temporal pass (OPT_TEMPORAL_PACKED_DEPTH;
    // sky and anything past half float range saturate to 65504).
    textureStore(colour_out, c, vec4<f32>(col, min(t, 65504.0)));
}
