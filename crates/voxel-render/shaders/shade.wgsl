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

// ------------------------------------------- textures and rounded light

// Where a pixel hit, on the grid of the voxels it hit: the world level's,
// or the moving object's own.
struct Spot {
    at: vec3<f32>,    // the point, in voxels of that grid
    voxel: vec3<i32>,
    size: f32,        // voxel edge, metres
    face: vec3<f32>,  // outward, along a grid axis
}

fn spot_of(id: u32, obj: u32, p: vec3<f32>) -> Spot {
    var s: Spot;
    s.face = face_normal(id_face(id));
    if (obj > 0u) {
        let b = obj_meta[3u] + (obj - 1u) * 16u;
        let r0 = obj_row(b);
        let r1 = obj_row(b + 4u);
        let r2 = obj_row(b + 8u);
        s.at = vec3<f32>(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
        s.size = obj_voxel_size(obj - 1u);
    } else {
        let l = frame.levels[id_level(id)];
        s.size = l.voxel_size;
        s.at = l.cam_local + p / l.voxel_size;
    }
    s.voxel = vec3<i32>(floor(s.at - 0.5 * s.face));
    return s;
}

// A direction on the spot's grid, in world space.
fn spot_dir(obj: u32, n: vec3<f32>) -> vec3<f32> {
    if (obj == 0u) {
        return n;
    }
    let b = obj_meta[3u] + (obj - 1u) * 16u;
    return obj_row(b).xyz * n.x + obj_row(b + 4u).xyz * n.y + obj_row(b + 8u).xyz * n.z;
}

// ROUND {
// The 8x8x8 brick at brick coordinate `bc`: x = 0 empty, 1 solid, 2 mixed
// with its bits from word y on.
fn spot_brick(level: u32, obj: u32, bc: vec3<i32>) -> vec2<u32> {
    if (obj > 0u) {
        let b = obj_meta[3u] + (obj - 1u) * 16u;
        let dims = vec3<i32>(i32(obj_meta[b + 13u] & 0xffffu), i32(obj_meta[b + 13u] >> 16u), i32(obj_meta[b + 14u]));
        let bd = (dims + vec3<i32>(7)) / 8;
        if (any(bc < vec3<i32>(0)) || any(bc >= bd)) {
            return vec2<u32>(0u);
        }
        let r = obj_vox[obj_meta[b + 12u] + u32(bc.x + bd.x * (bc.y + bd.y * bc.z))];
        return vec2<u32>(select(0u, 2u, r != 0u), r);
    }
    if (any(bc < vec3<i32>(0)) || any(bc >= vec3<i32>(frame.levels[level].box_chunks * (CHUNK_VOXELS / 8)))) {
        return vec2<u32>(0u);
    }
    let e = clip_entry(level, bc >> vec3<u32>(5u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        return vec2<u32>(0u);
    }
    if ((e & SOLID_BIT) != 0u) {
        return vec2<u32>(1u, 0u);
    }
    let sr = chunks[(e - 2u) * CHUNK_WORDS + 2u + cell64((bc >> vec3<u32>(3u)) & vec3<i32>(3))];
    if (ref_is_empty(sr)) {
        return vec2<u32>(0u);
    }
    if ((sr & SOLID_BIT) != 0u) {
        return vec2<u32>(1u, 0u);
    }
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + cell512(bc & vec3<i32>(7))];
    if (ref_is_empty(br)) {
        return vec2<u32>(0u);
    }
    if ((br & SOLID_BIT) != 0u) {
        return vec2<u32>(1u, 0u);
    }
    return vec2<u32>(2u, ref_index(br) * BRICK_WORDS);
}

// Which way is out, from the 5x5x5 voxels around the one in front of the
// face (so a thin wall has an outside too). Reads whole rows of voxels at
// once: about 20 words instead of 125 lookups.
fn round_normal(level: u32, obj: u32, s: Spot) -> vec3<f32> {
    let lo = s.voxel + vec3<i32>(s.face) - 2;
    let hi = lo + 4;
    var g = vec3<i32>(0);
    let b0 = lo >> vec3<u32>(3u);
    let b1 = hi >> vec3<u32>(3u);
    for (var bz = b0.z; bz <= b1.z; bz++) {
        for (var by = b0.y; by <= b1.y; by++) {
            for (var bx = b0.x; bx <= b1.x; bx++) {
                let brick = spot_brick(level, obj, vec3<i32>(bx, by, bz));
                if (brick.x == 0u) {
                    continue;
                }
                let y0 = max(lo.y, by * 8);
                let y1 = min(hi.y, by * 8 + 7);
                let z1 = min(hi.z, bz * 8 + 7);
                let shift = bx * 8 - lo.x;
                for (var z = max(lo.z, bz * 8); z <= z1; z++) {
                    let dz = z - lo.z - 2;
                    var key = -1;
                    var word = 0xffffffffu;
                    for (var y = y0; y <= y1; y++) {
                        let iy = y & 7;
                        if (brick.x == 2u && (iy >> 2u) != key) {
                            key = iy >> 2u;
                            let w = brick.y + u32((z & 7) * 2 + key);
                            if (obj > 0u) {
                                word = obj_vox[w];
                            } else {
                                word = bricks[w];
                            }
                        }
                        var row = (word >> u32((iy & 3) * 8)) & 0xffu;
                        if (shift >= 0) {
                            row = (row << u32(shift)) & 31u;
                        } else {
                            row = (row >> u32(-shift)) & 31u;
                        }
                        if (row == 0u) {
                            continue;
                        }
                        // Weights 1 2 3 2 1 across, -2 -1 0 1 2 along.
                        let dy = y - lo.y - 2;
                        let sum = i32(countOneBits(row) + countOneBits(row & 14u) + ((row >> 2u) & 1u));
                        let lean = i32(countOneBits(row & 24u) + (row >> 4u)) - i32(countOneBits(row & 3u) + (row & 1u));
                        let wy = 3 - abs(dy);
                        let wz = 3 - abs(dz);
                        g -= vec3<i32>(lean * wy * wz, sum * dy * wz, sum * dz * wy);
                    }
                }
            }
        }
    }
    let v = vec3<f32>(g);
    let l = length(v);
    // Nothing around, or the same on all sides: the face it is.
    if (l < 20.0) {
        return s.face;
    }
    return v / l;
}
// ROUND }

// TEX {
@group(1) @binding(6) var tex_tint: texture_2d_array<f32>;
@group(1) @binding(7) var tex_slope: texture_2d_array<f32>;
@group(1) @binding(8) var tex_sampler: sampler;

// Must match TINT_MAX and SLOPE_MAX in voxel-grain.
const TINT_MAX: f32 = 4.0;
const SLOPE_MAX: f32 = 4.0;

struct Skin {
    tint: vec3<f32>,
    rough: f32,       // added to the material's
    slope: vec3<f32>, // rise per metre, on the spot's grid
}

// Position along one grid axis in tiles, 0 to 1, exact far from the origin.
fn tile_at(voxel: i32, part: f32, per_voxel: f32) -> f32 {
    let far = voxel >> 12u;
    return fract(f32(far) * fract(4096.0 * per_voxel)) + (f32(voxel & 4095) + part) * per_voxel;
}

fn skin_at(level: u32, obj: u32, s: Spot, m: vec4<f32>, d: vec3<f32>, t: f32) -> Skin {
    var k = Skin(vec3<f32>(1.0), 0.0, vec3<f32>(0.0));
    // A cube face lies along the grid, so one flat look-up is enough
    // where a smooth surface blends three.
    var u = vec3<i32>(0, 0, 1);
    var v = vec3<i32>(0, 1, 0);
    if (abs(s.face.y) > 0.5) {
        u = vec3<i32>(1, 0, 0);
        v = vec3<i32>(0, 0, 1);
    } else if (abs(s.face.z) > 0.5) {
        u = vec3<i32>(1, 0, 0);
    }
    let uf = vec3<f32>(u);
    let vf = vec3<f32>(v);
    // What one pixel covers on the face: longer along the view.
    let wu = spot_dir(obj, uf);
    let wv = spot_dir(obj, vf);
    let scale = 1.0 / max(length(wu), 1e-6);
    let flat_d = vec2<f32>(dot(wu, d), dot(wv, d)) * scale;
    let facing = max(sqrt(max(1.0 - dot(flat_d, flat_d), 0.0)), 0.08);
    let px = t * frame.cone_slope * m.y;
    let fade = 1.0 - smoothstep(0.12, 0.25, px);
    if (fade <= 0.0) {
        return k;
    }
    var along = vec2<f32>(1.0, 0.0);
    if (dot(flat_d, flat_d) > 1e-6) {
        along = normalize(flat_d);
    }
    let ga = along * (px / facing);
    let gb = vec2<f32>(-along.y, along.x) * px;
    var voxel = s.voxel;
    if (obj == 0u) {
        voxel += frame.levels[level].box_min * CHUNK_VOXELS;
    }
    let part = s.at - vec3<f32>(s.voxel);
    let per_voxel = s.size * m.y;
    let uv = vec2<f32>(
        tile_at(dot(voxel, u), dot(part, uf), per_voxel),
        tile_at(dot(voxel, v), dot(part, vf), per_voxel),
    );
    let layer = i32(m.x) - 1;
    let c = textureSampleGrad(tex_tint, tex_sampler, uv, layer, ga, gb);
    let sl = textureSampleGrad(tex_slope, tex_sampler, uv, layer, ga, gb).xy * (SLOPE_MAX * m.z * fade);
    k.tint = mix(vec3<f32>(1.0), c.xyz * c.xyz * TINT_MAX, fade);
    k.rough = (c.w - 0.502) * 2.0 * fade;
    k.slope = uf * sl.x + vf * sl.y;
    return k;
}
// TEX }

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
        let mat = mat_table[id_material(id)];
        let m = mat.base;
        let packed = bitcast<u32>(m.w);
        let variation = f32(packed >> 24u) / 255.0;
        albedo = m.xyz * (1.0 - 0.5 * variation + variation * id_variation(id));
        rough = f32(packed & 255u) / 255.0;
        emission = f32((packed >> 8u) & 255u) / 255.0;
        metal = (packed & MAT_METAL) != 0u;
        liquid = WATER_ON && (packed & MAT_LIQUID) != 0u;
        var spot: Spot;
        let textured = mat.surface.x > 0.0 && (frame.flags & FLAG_TEXTURES) != 0u;
        let rounded = mat.surface.w > 0.0 && (frame.flags & FLAG_ROUND) != 0u;
        if (!liquid && (textured || rounded)) {
            spot = spot_of(id, obj, d * t);
            var g = spot.face;
// ROUND {
            if (rounded) {
                g = normalize(mix(g, round_normal(id_level(id), obj, spot), mat.surface.w) + 0.001 * g);
            }
// ROUND }
// TEX {
            if (textured) {
                let k = skin_at(id_level(id), obj, spot, mat.surface, d, t);
                albedo *= k.tint;
                rough = clamp(rough + k.rough, 0.03, 1.0);
                g -= k.slope;
            }
// TEX }
            n = normalize(spot_dir(obj, g));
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
