// What a voxel's surface looks like at a hit: colour, roughness and the
// direction light sees, with the material's texture and rounded light.
//
// Needs world.wgsl, and textures at group 1, bindings 6 to 8.

// Below 1 reads textures a little sharper than one pixel: the picture is
// jittered and averaged over frames, which smooths it again.
const TEX_SHARP: f32 = 0.6;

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
    let ga = along * (px / facing * TEX_SHARP);
    let gb = vec2<f32>(-along.y, along.x) * (px * TEX_SHARP);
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

struct SurfaceHit {
    albedo: vec3<f32>,
    rough: f32,
    normal: vec3<f32>, // world space
}

// The surface of voxel `id` of object `obj` (0: the world) at the point
// `p` from the camera, seen along `d` after `t` metres of ray.
fn surface_at(id: u32, obj: u32, p: vec3<f32>, d: vec3<f32>, t: f32) -> SurfaceHit {
    let mat = mat_table[id_material(id)];
    let packed = bitcast<u32>(mat.base.w);
    let variation = f32(packed >> 24u) / 255.0;
    var h: SurfaceHit;
    h.albedo = mat.base.xyz * (1.0 - 0.5 * variation + variation * id_variation(id));
    h.rough = f32(packed & 255u) / 255.0;
    let textured = mat.surface.x > 0.0 && (frame.flags & FLAG_TEXTURES) != 0u;
    let rounded = mat.surface.w > 0.0 && (frame.flags & FLAG_ROUND) != 0u;
    if ((packed & MAT_LIQUID) != 0u || !(textured || rounded)) {
        h.normal = face_normal(id_face(id));
        if (obj > 0u) {
            h.normal = obj_normal(obj - 1u, id_face(id));
        }
        return h;
    }
    let spot = spot_of(id, obj, p);
    var g = spot.face;
// ROUND {
    if (rounded) {
        g = normalize(mix(g, round_normal(id_level(id), obj, spot), mat.surface.w) + 0.001 * g);
    }
// ROUND }
// TEX {
    if (textured) {
        let k = skin_at(id_level(id), obj, spot, mat.surface, d, t);
        h.albedo *= k.tint;
        h.rough = clamp(h.rough + k.rough, 0.03, 1.0);
        g -= k.slope;
    }
// TEX }
    h.normal = normalize(spot_dir(obj, g));
    return h;
}
