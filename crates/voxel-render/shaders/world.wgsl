// World data and the hierarchical ray walk. Prepended (after common.wgsl)
// to every pass that reads the world. Mirrors
// crates/voxel-trace-cpu/src/trace.rs step for step; keep the two in sync.

struct Level {
    // Camera in level voxels, relative to the box's min corner.
    cam_local: vec3<f32>,
    voxel_size: f32,
    slot_offset: vec3<i32>,
    box_chunks: i32,
    box_min: vec3<i32>,
    _pad: i32,
}

// Must match `FrameUniform` in src/frame.rs.
struct Frame {
    forward: vec3<f32>,
    width: u32,
    // Scaled by tan(hfov / 2) and tan(vfov / 2).
    right: vec3<f32>,
    height: u32,
    up: vec3<f32>,
    frame_index: u32,
    sun: vec3<f32>,
    num_levels: u32,
    jitter: vec2<f32>,
    cone_slope: f32,
    cone0: f32,
    table: i32,
    max_steps: u32,
    flags: u32,
    debug_view: u32,
    prev_forward: vec3<f32>,
    out_width: u32,
    prev_right: vec3<f32>,
    out_height: u32,
    prev_up: vec3<f32>,
    time: f32,
    // Previous camera position minus this one, metres.
    prev_delta: vec3<f32>,
    history_valid: u32,
    // Word offsets of the Bits2, Bits4 and Raw16 material regions.
    mat_base: vec3<u32>,
    shadow_steps: u32,
    alloc_size: vec2<u32>,
    prev_size: vec2<u32>,
    levels: array<Level, 8>,
}

const FLAG_CROSSFADE: u32 = 1u;
const FLAG_CONE_LOD: u32 = 2u;
const FLAG_BEAM: u32 = 4u;
const FLAG_SHADOWS: u32 = 8u;
const FLAG_TEMPORAL: u32 = 16u;
const FLAG_AO: u32 = 32u;

const CHUNK_VOXELS: i32 = 256;
const CHUNK_WORDS: u32 = 66u;
const SECTOR_WORDS: u32 = 528u;
const BRICK_WORDS: u32 = 16u;
const CLIP_NOT_LOADED: u32 = 0u;
const CLIP_EMPTY: u32 = 1u;
const SOLID_BIT: u32 = 0x80000000u;
const CROSSFADE: f32 = 0.12;
const MISS_T: f32 = 1.0e9;

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> clip_table: array<u32>;
@group(0) @binding(2) var<storage, read> chunks: array<u32>;
@group(0) @binding(3) var<storage, read> sectors: array<u32>;
@group(0) @binding(4) var<storage, read> bricks: array<u32>;
@group(0) @binding(5) var<storage, read> brick_mats: array<u32>;
@group(0) @binding(6) var<storage, read> materials: array<u32>;
// xyz linear albedo, w unused.
@group(0) @binding(7) var<storage, read> mat_table: array<vec4<f32>>;
// Moving voxel objects (src/objects.rs has the layouts).
@group(0) @binding(8) var<storage, read> obj_meta: array<u32>;
@group(0) @binding(9) var<storage, read> obj_vox: array<u32>;

struct RayParams {
    cone0: f32,
    cone_slope: f32,
    noise: f32,
    max_steps: u32,
    crossfade: bool,
    cone_lod: bool,
    beam: bool,
    bias: f32,
}

struct Hit {
    hit: bool,
    t: f32,
    level: u32,
    face: u32,
    material: u32,
    voxel: vec3<i32>,
    steps: u32,
    fallback: bool,
}

fn miss_hit(t: f32, steps: u32, fallback: bool) -> Hit {
    return Hit(false, t, frame.num_levels, 7u, 0u, vec3<i32>(0), steps, fallback);
}

fn cell512(c: vec3<i32>) -> u32 {
    return u32(c.x + 8 * c.y + 64 * c.z);
}

fn cell64(c: vec3<i32>) -> u32 {
    return u32(c.x + 4 * c.y + 16 * c.z);
}

fn clip_entry(level: u32, lc: vec3<i32>) -> u32 {
    let l = frame.levels[level];
    let t = frame.table;
    let s = (lc + l.slot_offset) & vec3<i32>(t - 1);
    let slots = u32(t * t * t);
    return clip_table[level * slots + u32(s.x + t * (s.y + t * s.z))];
}

fn material_of(brick: u32, v: u32) -> u32 {
    let r = brick_mats[brick];
    let kind = r >> 30u;
    let idx = r & 0x3fffffffu;
    if (kind == 0u) {
        return idx & 0xffffu;
    }
    if (kind == 3u) {
        let base = frame.mat_base.z + idx * 256u;
        return (materials[base + (v >> 1u)] >> ((v & 1u) * 16u)) & 0xffffu;
    }
    var bits = 2u;
    var pal = 2u;
    var words = 34u;
    var base0 = frame.mat_base.x;
    if (kind == 2u) {
        bits = 4u;
        pal = 8u;
        words = 72u;
        base0 = frame.mat_base.y;
    }
    let base = base0 + idx * words;
    let bit = v * bits;
    let pi = (materials[base + pal + (bit >> 5u)] >> (bit & 31u)) & ((1u << bits) - 1u);
    return (materials[base + (pi >> 1u)] >> ((pi & 1u) * 16u)) & 0xffffu;
}

// Solidity of one voxel (ambient occlusion), without stepping.
fn solid_at(level: u32, ip: vec3<i32>) -> bool {
    let l = frame.levels[level];
    let bv = l.box_chunks * CHUNK_VOXELS;
    if (any(ip < vec3<i32>(0)) || any(ip >= vec3<i32>(bv))) {
        return false;
    }
    let e = clip_entry(level, ip >> vec3<u32>(8u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        return false;
    }
    if ((e & SOLID_BIT) != 0u) {
        return true;
    }
    let chunk = e - 2u;
    let si = cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3));
    let sr = chunks[chunk * CHUNK_WORDS + 2u + si];
    if (sr == 0u) {
        return false;
    }
    if ((sr & SOLID_BIT) != 0u) {
        return true;
    }
    let bi = cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7));
    let br = sectors[(sr - 1u) * SECTOR_WORDS + 16u + bi];
    if (br == 0u) {
        return false;
    }
    if ((br & SOLID_BIT) != 0u) {
        return true;
    }
    let vi = cell512(ip & vec3<i32>(7));
    return ((bricks[(br - 1u) * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
}

fn level_margin(level: u32, p: RayParams) -> f32 {
    if (p.crossfade && level + 1u < frame.num_levels) {
        return p.noise * CROSSFADE * 0.5 * f32(frame.levels[level].box_chunks * CHUNK_VOXELS);
    }
    return 0.0;
}

fn lod_limit(level: u32, p: RayParams) -> f32 {
    if (!p.cone_lod || p.cone_slope <= 0.0 || level + 1u >= frame.num_levels) {
        return 3.0e38;
    }
    return (2.0 * frame.levels[level].voxel_size - p.cone0) / p.cone_slope;
}

fn inside_level(level: u32, o_rel: vec3<f32>, t: f32, d: vec3<f32>, m: f32) -> bool {
    let l = frame.levels[level];
    let p = l.cam_local + (o_rel + d * t) / l.voxel_size;
    let bv = f32(l.box_chunks * CHUNK_VOXELS);
    return l.box_chunks > 0 && all(p >= vec3<f32>(m)) && all(p < vec3<f32>(bv - m));
}

const WALK_HIT: u32 = 0u;
const WALK_EXIT: u32 = 1u;
const WALK_NOT_LOADED: u32 = 2u;

struct WalkResult {
    kind: u32,
    t: f32,
    hit: Hit,
}

fn walk_exit(kind: u32, t: f32) -> WalkResult {
    return WalkResult(kind, t, miss_hit(t, 0u, false));
}

fn walk_beam(t: f32, vs: f32, level: u32, steps: u32) -> WalkResult {
    return WalkResult(WALK_HIT, t * vs, Hit(true, t * vs, level, 7u, 0u, vec3<i32>(0), steps, false));
}

fn walk(level: u32, o_rel: vec3<f32>, d: vec3<f32>, t_enter: f32, t_limit: f32, p: RayParams, steps: ptr<function, u32>) -> WalkResult {
    let l = frame.levels[level];
    let vs = l.voxel_size;
    let o = l.cam_local + o_rel / vs;
    let m = level_margin(level, p);
    let bv = f32(l.box_chunks * CHUNK_VOXELS);
    let tiny = select(vec3<f32>(1e-8), vec3<f32>(-1e-8), d < vec3<f32>(0.0));
    let dd = select(d, tiny, abs(d) < vec3<f32>(1e-8));
    let inv = vec3<f32>(1.0) / dd;
    let pos = dd > vec3<f32>(0.0);
    var t = t_enter / vs + 1e-4;
    let tl = t_limit / vs;
    let a = abs(dd);
    var axis = 2u;
    if (a.x >= a.y && a.x >= a.z) {
        axis = 0u;
    } else if (a.y >= a.z) {
        axis = 1u;
    }
    var ip = vec3<i32>(floor(o + dd * t));
    loop {
        if (*steps >= p.max_steps) {
            return walk_exit(WALK_EXIT, t * vs);
        }
        *steps += 1u;
        let pf = o + dd * t;
        if (t > tl || any(pf < vec3<f32>(m)) || any(pf >= vec3<f32>(bv - m))) {
            return walk_exit(WALK_EXIT, t * vs);
        }
        let cone = (p.cone0 + p.cone_slope * t * vs) / vs;
        let e = clip_entry(level, ip >> vec3<u32>(8u));
        var size = 256;
        var solid = false;
        var mat = 0u;
        if (e == CLIP_NOT_LOADED) {
            return walk_exit(WALK_NOT_LOADED, t * vs);
        }
        if (e != CLIP_EMPTY) {
            if ((e & SOLID_BIT) != 0u) {
                solid = true;
                mat = e & 0xffffu;
            } else {
                let chunk = e - 2u;
                let si = cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3));
                if (((chunks[chunk * CHUNK_WORDS + (si >> 5u)] >> (si & 31u)) & 1u) == 0u) {
                    size = 64;
                } else {
                    if (p.beam && 256.0 <= cone) {
                        return walk_beam(t, vs, level, *steps);
                    }
                    let sr = chunks[chunk * CHUNK_WORDS + 2u + si];
                    if ((sr & SOLID_BIT) != 0u) {
                        solid = true;
                        mat = sr & 0xffffu;
                    } else {
                        let sector = sr - 1u;
                        let bi = cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7));
                        if (((sectors[sector * SECTOR_WORDS + (bi >> 5u)] >> (bi & 31u)) & 1u) == 0u) {
                            size = 8;
                        } else {
                            if (p.beam && 64.0 <= cone) {
                                return walk_beam(t, vs, level, *steps);
                            }
                            let br = sectors[sector * SECTOR_WORDS + 16u + bi];
                            if ((br & SOLID_BIT) != 0u) {
                                solid = true;
                                mat = br & 0xffffu;
                            } else {
                                if (p.beam && 8.0 <= cone) {
                                    return walk_beam(t, vs, level, *steps);
                                }
                                let brick = br - 1u;
                                let vi = cell512(ip & vec3<i32>(7));
                                if (((bricks[brick * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) == 0u) {
                                    size = 1;
                                } else {
                                    solid = true;
                                    mat = material_of(brick, vi);
                                }
                            }
                        }
                    }
                }
            }
        }
        if (solid) {
            var face = axis * 2u;
            if (pos[axis]) {
                face += 1u;
            }
            let th = max(t - 1e-4, 0.0) * vs;
            return WalkResult(WALK_HIT, th, Hit(true, th, level, face, mat, ip, *steps, false));
        }
        // Leave the empty cell.
        let lo = ip & vec3<i32>(~(size - 1));
        let bound = select(vec3<f32>(lo), vec3<f32>(lo + vec3<i32>(size)), pos);
        let tx = (bound - o) * inv;
        var te = tx.z;
        var ax = 2u;
        if (tx.x <= tx.y && tx.x <= tx.z) {
            te = tx.x;
            ax = 0u;
        } else if (tx.y <= tx.z) {
            te = tx.y;
            ax = 1u;
        }
        t = max(te, t);
        axis = ax;
        let prev = ip;
        ip = vec3<i32>(floor(o + dd * t));
        ip = select(min(ip, prev), max(ip, prev), pos);
        if (pos[ax]) {
            ip[ax] = lo[ax] + size;
        } else {
            ip[ax] = lo[ax] - 1;
        }
    }
    return walk_exit(WALK_EXIT, t * vs);
}

fn trace(o_rel: vec3<f32>, d: vec3<f32>, t0: f32, t_max: f32, start_level: u32, p: RayParams) -> Hit {
    let n = frame.num_levels;
    var t = t0;
    var steps = 0u;
    var level = start_level;
    loop {
        if (level >= n) {
            break;
        }
        if (inside_level(level, o_rel, t, d, level_margin(level, p)) && t <= lod_limit(level, p)) {
            break;
        }
        level += 1u;
    }
    var fallback = false;
    loop {
        if (level >= n) {
            break;
        }
        let limit = min(t_max, lod_limit(level, p));
        t = max(t, p.bias * frame.levels[level].voxel_size);
        let w = walk(level, o_rel, d, t, limit, p, &steps);
        if (w.kind == WALK_HIT) {
            var h = w.hit;
            h.fallback = fallback;
            return h;
        }
        t = w.t;
        if (w.kind == WALK_NOT_LOADED) {
            fallback = true;
        }
        if (t >= t_max || steps >= p.max_steps) {
            break;
        }
        level += 1u;
    }
    return miss_hit(t, steps, fallback);
}

// Shared camera helpers.

// Unit ray direction through internal pixel coordinate `px` (pixel centre =
// integer + 0.5, already jittered) of a `size` image.
fn camera_dir(px: vec2<f32>, size: vec2<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(px.x / size.x * 2.0 - 1.0, 1.0 - px.y / size.y * 2.0);
    return normalize(frame.forward + frame.right * ndc.x + frame.up * ndc.y);
}

// Per-pixel cross-fade threshold in [0, 1).
fn pixel_noise(x: u32, y: u32) -> f32 {
    return f32(hash2(i32(x), i32(y), frame.frame_index) >> 8u) / 16777216.0;
}

// Cone growth per metre for one internal pixel.
fn pixel_cone_slope() -> f32 {
    return frame.cone_slope;
}

fn face_normal(face: u32) -> vec3<f32> {
    let axis = face / 2u;
    var n = vec3<f32>(0.0);
    if (axis < 3u) {
        n[axis] = select(1.0, -1.0, (face & 1u) == 1u);
    }
    return n;
}

// Surface id packing shared by primary, shadow and shade.
fn pack_id(face: u32, level: u32, material: u32, ao: u32, variation: u32, fallback: bool) -> u32 {
    return (face & 7u) | ((level & 7u) << 3u) | ((material & 0xfffu) << 6u) | ((ao & 15u) << 18u) | ((variation & 15u) << 22u) | (select(0u, 1u, fallback) << 26u);
}

fn id_face(id: u32) -> u32 { return id & 7u; }
fn id_level(id: u32) -> u32 { return (id >> 3u) & 7u; }
fn id_material(id: u32) -> u32 { return (id >> 6u) & 0xfffu; }
fn id_ao(id: u32) -> f32 { return f32((id >> 18u) & 15u) / 15.0; }
fn id_variation(id: u32) -> f32 { return f32((id >> 22u) & 15u) / 15.0; }
fn id_fallback(id: u32) -> bool { return ((id >> 26u) & 1u) != 0u; }

// ------------------------------------------------------- moving objects

struct ObjHit {
    hit: bool,
    t: f32,
    face: u32,
    material: u32,
    // Index of the instance in obj_meta order.
    index: u32,
    voxel: vec3<i32>,
}

fn obj_miss(t: f32) -> ObjHit {
    return ObjHit(false, t, 7u, 0u, 0u, vec3<i32>(0));
}

fn obj_f(i: u32) -> f32 {
    return bitcast<f32>(obj_meta[i]);
}

fn obj_row(b: u32) -> vec4<f32> {
    return vec4<f32>(obj_f(b), obj_f(b + 1u), obj_f(b + 2u), obj_f(b + 3u));
}

// Entry and exit t of a ray against a box (exit < entry: miss).
fn ray_box(o: vec3<f32>, inv: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let a = (lo - o) * inv;
    let b = (hi - o) * inv;
    let tn = min(a, b);
    let tf = max(a, b);
    return vec2<f32>(max(max(tn.x, tn.y), tn.z), min(min(tf.x, tf.y), tf.z));
}

fn safe_dir(d: vec3<f32>) -> vec3<f32> {
    let tiny = select(vec3<f32>(1e-8), vec3<f32>(-1e-8), d < vec3<f32>(0.0));
    return select(d, tiny, abs(d) < vec3<f32>(1e-8));
}

// World-space normal of an object's face (rows hold world-to-voxel).
fn obj_normal(index: u32, face: u32) -> vec3<f32> {
    let b = obj_meta[3u] + index * 16u;
    let r0 = obj_row(b).xyz;
    let r1 = obj_row(b + 4u).xyz;
    let r2 = obj_row(b + 8u).xyz;
    let n = face_normal(face);
    return normalize(r0 * n.x + r1 * n.y + r2 * n.z);
}

// Edge of one of an object's voxels, metres.
fn obj_voxel_size(index: u32) -> f32 {
    let b = obj_meta[3u] + index * 16u;
    return 1.0 / max(length(obj_row(b).xyz), 1e-6);
}

// One instance: walk its voxel grid between t_lo and t_hi (ray t in the
// caller's units; the transform is linear so t carries over).
fn obj_ray(index: u32, o: vec3<f32>, d: vec3<f32>, t_lo: f32, t_hi: f32) -> ObjHit {
    let b = obj_meta[3u] + index * 16u;
    let r0 = obj_row(b);
    let r1 = obj_row(b + 4u);
    let r2 = obj_row(b + 8u);
    let model = obj_meta[b + 12u];
    let dims = vec3<i32>(i32(obj_meta[b + 13u] & 0xffffu), i32(obj_meta[b + 13u] >> 16u), i32(obj_meta[b + 14u]));
    let oo = vec3<f32>(dot(r0.xyz, o) + r0.w, dot(r1.xyz, o) + r1.w, dot(r2.xyz, o) + r2.w);
    let dd = safe_dir(vec3<f32>(dot(r0.xyz, d), dot(r1.xyz, d), dot(r2.xyz, d)));
    let inv = vec3<f32>(1.0) / dd;
    let pos = dd > vec3<f32>(0.0);
    let bx = ray_box(oo, inv, vec3<f32>(0.0), vec3<f32>(dims));
    var t = max(bx.x, t_lo);
    let t_end = min(bx.y, t_hi);
    if (t >= t_end) {
        return obj_miss(t_hi);
    }
    // Entry axis: the slab that was entered last.
    let tn = min(-oo * inv, (vec3<f32>(dims) - oo) * inv);
    var axis = 2u;
    if (tn.x >= tn.y && tn.x >= tn.z) {
        axis = 0u;
    } else if (tn.y >= tn.z) {
        axis = 1u;
    }
    let bd = (dims + vec3<i32>(7)) / 8;
    var ip = clamp(vec3<i32>(floor(oo + dd * t)), vec3<i32>(0), dims - vec3<i32>(1));
    let max_steps = u32(dims.x + dims.y + dims.z) * 2u + 8u;
    for (var step = 0u; step < max_steps; step++) {
        if (any(ip < vec3<i32>(0)) || any(ip >= dims)) {
            break;
        }
        let bc = ip >> vec3<u32>(3u);
        let bref = obj_vox[model + u32(bc.x + bd.x * (bc.y + bd.y * bc.z))];
        var size = 8;
        if (bref != 0u) {
            let vi = cell512(ip & vec3<i32>(7));
            if (((obj_vox[bref + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u) {
                let mat = (obj_vox[bref + 16u + (vi >> 1u)] >> ((vi & 1u) * 16u)) & 0xffffu;
                var face = axis * 2u;
                if (pos[axis]) {
                    face += 1u;
                }
                return ObjHit(true, t, face, mat, index, ip);
            }
            size = 1;
        }
        let lo = ip & vec3<i32>(~(size - 1));
        let bound = select(vec3<f32>(lo), vec3<f32>(lo + vec3<i32>(size)), pos);
        let tx = (bound - oo) * inv;
        var te = tx.z;
        var ax = 2u;
        if (tx.x <= tx.y && tx.x <= tx.z) {
            te = tx.x;
            ax = 0u;
        } else if (tx.y <= tx.z) {
            te = tx.y;
            ax = 1u;
        }
        t = max(te, t);
        if (t >= t_end) {
            break;
        }
        axis = ax;
        let prev = ip;
        ip = vec3<i32>(floor(oo + dd * t));
        ip = select(min(ip, prev), max(ip, prev), pos);
        if (pos[ax]) {
            ip[ax] = lo[ax] + size;
        } else {
            ip[ax] = lo[ax] - 1;
        }
    }
    return obj_miss(t_hi);
}

// Nearest object hit before t_max (any hit with `any_hit`, for shadows).
fn trace_objects(o: vec3<f32>, d: vec3<f32>, t_max: f32, any_hit: bool) -> ObjHit {
    var best = obj_miss(t_max);
    if (obj_meta[0u] == 0u) {
        return best;
    }
    let inv = vec3<f32>(1.0) / safe_dir(d);
    let nb0 = obj_meta[2u];
    var stack: array<u32, 32>;
    var sp = 1u;
    stack[0] = 0u;
    loop {
        if (sp == 0u) {
            break;
        }
        sp -= 1u;
        let nb = nb0 + stack[sp] * 8u;
        let r = ray_box(o, inv, vec3<f32>(obj_f(nb), obj_f(nb + 1u), obj_f(nb + 2u)), vec3<f32>(obj_f(nb + 4u), obj_f(nb + 5u), obj_f(nb + 6u)));
        if (r.x > r.y || r.y < 0.0 || r.x >= best.t) {
            continue;
        }
        let first = obj_meta[nb + 3u];
        let count = obj_meta[nb + 7u];
        if (count == 0u) {
            if (sp + 2u <= 32u) {
                stack[sp] = first;
                stack[sp + 1u] = first + 1u;
                sp += 2u;
            }
            continue;
        }
        for (var k = 0u; k < count; k++) {
            let h = obj_ray(first + k, o, d, max(r.x, 0.0), best.t);
            if (h.hit && h.t < best.t) {
                best = h;
                if (any_hit) {
                    return best;
                }
            }
        }
    }
    return best;
}
