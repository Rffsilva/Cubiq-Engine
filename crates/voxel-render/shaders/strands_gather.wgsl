// Finds the voxels near the camera whose material has strands and lights
// them. `cull` lists the 4 m sectors in view and
// `cull_bricks` their bricks that may hold some, `gather` (the world)
// and `gather_objects` (moving objects) write tufts and strands, one
// workgroup per brick, and `light_tufts` lights the tufts. Lighting has its
// own dispatch because it traces rays: packed 64 to a group they run
// together, while in a brick most lanes would wait for a few.

@group(1) @binding(0) var<uniform> light: Light;
@group(1) @binding(1) var<uniform> sp: StrandParams;
@group(1) @binding(2) var<storage, read> strand_mats: array<StrandMat>;
// Counters: [0] bricks, [1] tufts, [2] strands wanted, [3] density scale
// (f32 bits), see strands_args.wgsl; [4] sectors; from FAR_AT on the farthest distance
// (f32 bits) the rays reached in each 8x8 pixel tile.
@group(1) @binding(3) var<storage, read_write> ctl: array<atomic<u32>>;
// Bricks of the world: x = brick coordinate in level 0's box (10 bits per
// axis), y = its reference. After cand_cap of them, the same for sectors.
@group(1) @binding(4) var<storage, read_write> cands: array<vec2<u32>>;
@group(1) @binding(5) var<storage, read_write> tufts: array<Tuft>;
// Tuft index (low 26 bits) and strand number (6 bits).
@group(1) @binding(6) var<storage, read_write> strands: array<u32>;
// Bricks of moving objects: x = instance, y = brick cell (10 bits per axis).
@group(1) @binding(7) var<storage, read> obj_cands: array<vec2<u32>>;
@group(1) @binding(8) var depth_in: texture_2d<f32>;
// This frame's sun shadows at half resolution: lit + 2 * age, distance.
@group(1) @binding(9) var shadow_in: texture_2d<f32>;

const FAR_AT: u32 = 8u;
// Sectors listed at most (MAX_SECTORS in strands.rs).
const SECTORS_MAX: u32 = 4096u;
const NO_OBJ: u32 = 0xffffffffu;

fn has_strands(material: u32) -> bool {
    return strand_mats[material & 0xfffu].kind != 0u;
}

// Is a ball in view? `c`: metres from the camera.
fn ball_in_view(c: vec3<f32>, r: f32) -> bool {
    let z = dot(c, frame.forward);
    if (z < -r) {
        return false;
    }
    let ir = 1.0 / dot(frame.right, frame.right);
    let iu = 1.0 / dot(frame.up, frame.up);
    // Side planes: z - |x| >= 0 with x in half-widths; their normals have
    // length sqrt(1 + 1 / |right|^2).
    let x = abs(dot(c, frame.right)) * ir;
    let y = abs(dot(c, frame.up)) * iu;
    return z - x >= -r * sqrt(1.0 + ir) && z - y >= -r * sqrt(1.0 + iu);
}

var<workgroup> tile_max: atomic<u32>;

@compute @workgroup_size(8, 8)
fn tile_far(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (gid.x < frame.width && gid.y < frame.height) {
        // Distances are positive: their bits order as they do.
        atomicMax(&tile_max, bitcast<u32>(max(textureLoad(depth_in, vec2<i32>(gid.xy), 0).x, 0.0)));
    }
    workgroupBarrier();
    if (li == 0u && all(wid.xy < sp.tiles)) {
        atomicStore(&ctl[FAR_AT + wid.y * sp.tiles.x + wid.x], atomicLoad(&tile_max));
    }
}

// Is a ball wholly behind what the rays hit? `c`: metres from the camera;
// `reach`: strands stick out of it by this much, which counts sideways
// (over a ridge) but not towards the camera.
fn ball_hidden(c: vec3<f32>, ball: f32, reach: f32) -> bool {
    let r = ball + reach;
    let z = dot(c, frame.forward);
    // Near ones cover much of the picture and are few.
    if (z < 3.0 * r) {
        return false;
    }
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let len = vec2<f32>(length(frame.right), length(frame.up));
    let mid = vec2<f32>(dot(c, frame.right), -dot(c, frame.up)) / (len * len * z);
    // A little more than the ball's outline, seen from the side too.
    let half = r / (len * (z - r)) * (1.0 + abs(mid) * len) * 1.05;
    let a = vec2<i32>(floor(((mid - half) * 0.5 + 0.5) * size / 8.0));
    let b = vec2<i32>(floor(((mid + half) * 0.5 + 0.5) * size / 8.0));
    let last = vec2<i32>(sp.tiles) - 1;
    let lo = clamp(a, vec2<i32>(0), last);
    let hi = clamp(b, vec2<i32>(0), last);
    if (any(hi - lo > vec2<i32>(7))) {
        return false;
    }
    let front = length(c) - ball;
    for (var y = lo.y; y <= hi.y; y++) {
        for (var x = lo.x; x <= hi.x; x++) {
            if (bitcast<f32>(atomicLoad(&ctl[FAR_AT + u32(y) * sp.tiles.x + u32(x)])) > front) {
                return false;
            }
        }
    }
    return true;
}

fn note_brick(cell: vec3<i32>, r: u32) {
    let i = atomicAdd(&ctl[0], 1u);
    if (i < sp.cand_cap) {
        cands[i] = vec2<u32>(u32(cell.x | (cell.y << 10u) | (cell.z << 20u)), r);
    }
}

// May this brick hold a material with strands?
fn brick_may(r: u32) -> bool {
    if ((r & SOLID_BIT) != 0u) {
        return has_strands(r & 0xffffu);
    }
    let m = brick_mats[ref_index(r)];
    let kind = m >> 30u;
    let idx = m & 0x3fffffffu;
    if (kind == 0u) {
        return has_strands(idx & 0xffffu);
    }
    if (kind == 3u) {
        return true;
    }
    let base = select(frame.mat_base.x + idx * 34u, frame.mat_base.y + idx * 72u, kind == 2u);
    for (var i = 0u; i < select(2u, 8u, kind == 2u); i++) {
        let w = materials[base + i];
        if (has_strands(w & 0xffffu) || has_strands(w >> 16u)) {
            return true;
        }
    }
    return false;
}

// A solid brick between six solid ones of its sector has no open face.
fn buried(sbase: u32, bc: vec3<i32>, r: u32) -> bool {
    if ((r & SOLID_BIT) == 0u || any(bc < vec3<i32>(1)) || any(bc > vec3<i32>(6))) {
        return false;
    }
    let at = sbase + 16u + cell512(bc);
    let x = vec2<u32>(sectors[at - 1u], sectors[at + 1u]);
    let y = vec2<u32>(sectors[at - 8u], sectors[at + 8u]);
    let z = vec2<u32>(sectors[at - 64u], sectors[at + 64u]);
    // Empty bricks with a hint (HINT_BITS) have the solid bit too.
    let lo = min(x, min(y, z));
    let hi = max(x, max(y, z));
    return min(lo.x, lo.y) >= SOLID_BIT && max(hi.x, hi.y) < HINT_BITS;
}

// One 4 m sector per thread, in a cube round the camera.
@compute @workgroup_size(4, 4, 4)
fn cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid >= vec3<u32>(sp.grid)) || frame.num_levels == 0u) {
        return;
    }
    let l = frame.levels[0];
    let vs = l.voxel_size;
    let s = vec3<i32>(floor(l.cam_local / 64.0)) - vec3<i32>(i32(sp.grid / 2u)) + vec3<i32>(gid);
    if (any(s < vec3<i32>(0)) || any(s >= vec3<i32>(l.box_chunks * 4))) {
        return;
    }
    let sc = (vec3<f32>(s) * 64.0 + 32.0 - l.cam_local) * vs;
    let sr = 32.0 * vs * 1.7321;
    if (length(sc) > sp.range + sr || !ball_in_view(sc, sr + sp.longest)) {
        return;
    }
    let e = clip_entry(0u, s >> vec3<u32>(2u));
    if (e <= CLIP_EMPTY) {
        return;
    }
    var r = e;
    if ((e & SOLID_BIT) == 0u) {
        r = chunks[(e - 2u) * CHUNK_WORDS + 2u + cell64(s & vec3<i32>(3))];
        if (ref_is_empty(r)) {
            return;
        }
    }
    let solid = (r & SOLID_BIT) != 0u;
    if (solid && !has_strands(r & 0xffffu)) {
        return;
    }
    if (ball_hidden(sc, sr, sp.longest)) {
        return;
    }
    let n = atomicAdd(&ctl[4], 1u);
    if (n < SECTORS_MAX) {
        cands[sp.cand_cap + n] = vec2<u32>(u32(s.x | (s.y << 10u) | (s.z << 20u)), r);
    }
}

// The bricks of one listed sector, eight per thread.
@compute @workgroup_size(64)
fn cull_bricks(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let l = frame.levels[0];
    let vs = l.voxel_size;
    let sector = cands[sp.cand_cap + wid.x];
    let s = cell_of(sector.x);
    let r = sector.y;
    let solid = (r & SOLID_BIT) != 0u;
    let sbase = ref_index(r) * SECTOR_WORDS;
    let br = 4.0 * vs * 1.7321;
    for (var z = 0u; z < 8u; z++) {
        let i = li + 64u * z;
        let bc = vec3<i32>(vec3<u32>(i & 7u, (i >> 3u) & 7u, z));
        var ref_w = r;
        if (solid) {
            if (all(bc > vec3<i32>(0)) && all(bc < vec3<i32>(7))) {
                continue;
            }
        } else {
            if (((sectors[sbase + (i >> 5u)] >> (i & 31u)) & 1u) == 0u) {
                continue;
            }
            ref_w = sectors[sbase + 16u + i];
        }
        let cell = s * 8 + bc;
        let c = (vec3<f32>(cell) * 8.0 + 4.0 - l.cam_local) * vs;
        if (length(c) > sp.range + br || !ball_in_view(c, br + sp.longest) || !brick_may(ref_w)) {
            continue;
        }
        if ((!solid && buried(sbase, bc, ref_w)) || ball_hidden(c, br, sp.longest)) {
            continue;
        }
        note_brick(cell, ref_w);
    }
}

fn cell_of(w: u32) -> vec3<i32> {
    return vec3<i32>(vec3<u32>(w & 1023u, (w >> 10u) & 1023u, (w >> 20u) & 1023u));
}

// Where a brick's voxels are: the world, or a moving object.
struct Place {
    obj: u32,
    // World: the brick's reference. Object: its first word in obj_vox.
    r: u32,
    model: u32,
    dims: vec3<i32>,
    vs: f32,
    // First voxel of the brick.
    lo: vec3<i32>,
}

// The brick and its 26 neighbours: 0 empty, 1 solid, else the first word of
// their occupancy bits + 2.
var<workgroup> near: array<u32, 27>;
// Which voxels are solid in the brick and one voxel round it: columns
// (x + 1) + 10 * (z + 1), bit y + 1.
var<workgroup> cols: array<u32, 100>;

fn world_brick(ip: vec3<i32>) -> u32 {
    let l = frame.levels[0];
    if (any(ip < vec3<i32>(0)) || any(ip >= vec3<i32>(l.box_chunks * CHUNK_VOXELS))) {
        return 0u;
    }
    let e = clip_entry(0u, ip >> vec3<u32>(8u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        return 0u;
    }
    if ((e & SOLID_BIT) != 0u) {
        return 1u;
    }
    let sr = chunks[(e - 2u) * CHUNK_WORDS + 2u + cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3))];
    if (ref_is_empty(sr)) {
        return 0u;
    }
    if ((sr & SOLID_BIT) != 0u) {
        return 1u;
    }
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7))];
    if (ref_is_empty(br)) {
        return 0u;
    }
    if ((br & SOLID_BIT) != 0u) {
        return 1u;
    }
    return ref_index(br) * BRICK_WORDS + 2u;
}

fn object_brick(p: Place, v: vec3<i32>) -> u32 {
    if (any(v < vec3<i32>(0)) || any(v >= p.dims)) {
        return 0u;
    }
    let bd = (p.dims + vec3<i32>(7)) / 8;
    let bc = v >> vec3<u32>(3u);
    let b = obj_vox[p.model + u32(bc.x + bd.x * (bc.y + bd.y * bc.z))];
    return select(b + 2u, 0u, b == 0u);
}

fn load_near(p: Place, i: u32) {
    if (i < 27u) {
        let n = i32(i);
        let v = p.lo + (vec3<i32>(n % 3, (n / 3) % 3, n / 9) - 1) * 8;
        if (p.obj == NO_OBJ) {
            near[i] = world_brick(v);
        } else {
            near[i] = object_brick(p, v);
        }
    }
}

fn load_column(p: Place, i: u32) {
    let c = vec2<i32>(i32(i % 10u), i32(i / 10u)) - 1;
    let b = (c >> vec2<u32>(3u)) + 1;
    let l = vec2<u32>(c & vec2<i32>(7));
    var col = 0u;
    for (var h = 0u; h < 3u; h++) {
        let r = near[u32(b.x) + 3u * h + 9u * u32(b.y)];
        var y8 = select(0u, 255u, r == 1u);
        if (r > 1u) {
            // Rows y 0-3 and 4-7 of this column are one word each.
            let a = r - 2u + l.y * 2u;
            var w: vec2<u32>;
            if (p.obj == NO_OBJ) {
                w = vec2<u32>(bricks[a], bricks[a + 1u]);
            } else {
                w = vec2<u32>(obj_vox[a], obj_vox[a + 1u]);
            }
            w = ((((w >> vec2<u32>(l.x)) & vec2<u32>(0x01010101u)) * 0x01020408u) >> vec2<u32>(24u)) & vec2<u32>(15u);
            y8 = w.x | (w.y << 4u);
        }
        // The brick below ends at bit 0, this one has 1-8, the next bit 9.
        if (h == 0u) {
            col = y8 >> 7u;
        } else {
            col |= y8 << (8u * h - 7u);
        }
    }
    cols[i] = col & 1023u;
}

fn load_brick(p: Place, li: u32) {
    load_near(p, li);
    workgroupBarrier();
    load_column(p, li);
    if (li < 36u) {
        load_column(p, li + 64u);
    }
    workgroupBarrier();
}

fn place_material(p: Place, v: vec3<i32>) -> u32 {
    let vi = cell512(v & vec3<i32>(7));
    if (p.obj != NO_OBJ) {
        return (obj_vox[p.r + 16u + (vi >> 1u)] >> ((vi & 1u) * 16u)) & 0xffffu;
    }
    if ((p.r & SOLID_BIT) != 0u) {
        return p.r & 0xffffu;
    }
    return material_of(ref_index(p.r), vi);
}

// Hidden behind what the rays hit at this point's pixel?
fn hidden(c: vec3<f32>, slack: f32) -> bool {
    let z = dot(c, frame.forward);
    if (z < 0.05) {
        return false;
    }
    let x = dot(c, frame.right) / (z * dot(frame.right, frame.right));
    let y = dot(c, frame.up) / (z * dot(frame.up, frame.up));
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let q = clamp(vec2<i32>(vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5) * size), vec2<i32>(0), vec2<i32>(size) - 1);
    return length(c) > textureLoad(depth_in, q, 0).x + slack;
}

// Push by wind at world place `w` (x, z wrapped to WIND_PERIOD): slow gusts
// that travel with the wind, in strand lengths.
fn wind_push(w: vec2<f32>) -> vec3<f32> {
    let t = frame.time;
    let a = dot(sp.gust_a, w) - t * 1.7;
    let b = dot(sp.gust_b, w) - t * 0.9;
    let g = 0.5 + 0.5 * sin(a + 1.4 * sin(b));
    let s = sp.wind * (0.10 + 0.5 * g * g);
    let side = 0.25 * sp.wind * sin(b * 2.0 + t);
    let d = sp.wind_dir;
    return vec3<f32>(d.x * s - d.y * side * 0.3, -0.25 * s, d.y * s + d.x * side * 0.3);
}

fn body_push(c: vec3<f32>, len: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < sp.pushers; i++) {
        let b = sp.push[i];
        let d = c - b.xyz;
        let reach = b.w + 0.5 * len;
        let q = length(d.xz) / reach;
        // Only strands about as high as the body stands.
        if (q < 1.0 && abs(d.y) < b.w + len) {
            let dir = d.xz / max(length(d.xz), 1e-3);
            let f = (1.0 - q * q) * 2.2;
            sum += vec3<f32>(dir.x * f, -0.8 * f, dir.y * f);
        }
    }
    return sum;
}

fn sun_reaches(o: vec3<f32>, dist: f32) -> f32 {
    if ((frame.flags & FLAG_SHADOWS) == 0u || frame.sun.y <= -0.2) {
        return 1.0;
    }
    var p: RayParams;
    // Far tufts look for shadows on coarser voxels.
    p.cone0 = frame.cone_slope * dist;
    p.cone_slope = 0.004;
    p.noise = 0.5;
    p.max_steps = 64u;
    p.crossfade = false;
    p.cone_lod = true;
    p.beam = false;
    p.bias = 0.0;
    let h = trace(o, frame.sun, 0.0, 200.0, 0u, p);
    if (h.hit) {
        return 0.0;
    }
    if (trace_objects(o, frame.sun, 60.0, true).hit) {
        return 0.0;
    }
    // CLEAR STRANDS
    return 1.0;
}

fn tuft_ambient(p: vec3<f32>, n: vec3<f32>, dist: f32, seed: u32) -> vec3<f32> {
    let amb = light.ambient_sky * (0.65 + 0.35 * n.y) + light.ambient_ground * (0.5 - 0.5 * n.y);
// GI {
    if ((frame.flags & FLAG_GI) != 0u) {
        // The same jitter every frame: a tuft's light must not flicker.
        let g = gi_light(p, n, dist, strand_rand(seed, 91u).xyz);
        return mix(amb, g.xyz, g.w);
    }
// GI }
    return amb;
}

// One solid voxel `v` with open faces `open_all` (+x, -x, +y, -y, +z, -z).
fn visit(p: Place, v: vec3<i32>, open_all: u32) {
    let material = place_material(p, v) & 0xfffu;
    let m = strand_mats[material];
    if (m.kind == 0u) {
        return;
    }
    // Grass stands on tops; leaves and fur grow all round.
    let open = select(open_all, open_all & 4u, m.kind == KIND_GRASS);
    if (open == 0u) {
        return;
    }
    let faces = f32(countOneBits(open));
    var c: vec3<f32>;
    var seed: u32;
    if (p.obj == NO_OBJ) {
        let l = frame.levels[0];
        c = (vec3<f32>(v) + 0.5 - l.cam_local) * p.vs;
        let a = v + l.box_min * CHUNK_VOXELS;
        seed = hash3(a.x, a.y, a.z, 71u);
    } else {
        let b = obj_meta[3u] + p.obj * 16u;
        let r0 = obj_row(b);
        let r1 = obj_row(b + 4u);
        let r2 = obj_row(b + 8u);
        // The rows are the rotation over the voxel size: its transpose
        // times the voxel size squared is the way back.
        let q = vec3<f32>(v) + 0.5 - vec3<f32>(r0.w, r1.w, r2.w);
        c = (r0.xyz * q.x + r1.xyz * q.y + r2.xyz * q.z) * (p.vs * p.vs);
        seed = hash3(v.x, v.y, v.z, 72u + p.model);
    }
    let dist = length(c);
    if (strand_fade(dist, sp.range) <= 0.0 || !ball_in_view(c, m.length + p.vs)) {
        return;
    }
    let scale = bitcast<f32>(atomicLoad(&ctl[3]));
    let want = min(strand_count(m, p.vs, dist, scale) * faces, STRANDS_MAX);
    // A share below one: that many of the voxels get a strand.
    let luck = strand_rand(seed, 77u).x;
    let count = u32(ceil(want - luck));
    if (want <= luck || count == 0u) {
        return;
    }
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if (m.kind != KIND_GRASS) {
        // Round the surface off: every solid neighbour pushes the normal away.
        var s = vec3<f32>(0.0);
        let at = v - p.lo + 1;
        for (var i = 0; i < 9; i++) {
            let d = vec2<i32>(i % 3, i / 3) - 1;
            let col = cols[u32(at.x + d.x + 10 * (at.z + d.y))] >> u32(at.y - 1);
            for (var y = -1; y < 2; y++) {
                let e = vec3<f32>(f32(d.x), f32(y), f32(d.y));
                if (((col >> u32(y + 1)) & 1u) != 0u) {
                    s -= e / max(dot(e, e), 1.0);
                }
            }
        }
        if (dot(s, s) <= 0.01) {
            for (var f = 0u; f < 6u; f++) {
                s += face_normal(f) * f32((open >> f) & 1u);
            }
        }
        if (dot(s, s) > 0.01) {
            n = normalize(s);
        }
    }
    if (p.obj != NO_OBJ) {
        let b = obj_meta[3u] + p.obj * 16u;
        n = normalize(obj_row(b).xyz * n.x + obj_row(b + 4u).xyz * n.y + obj_row(b + 8u).xyz * n.z);
    }
    // The far side of a body or a crown cannot be seen.
    if (m.kind != KIND_GRASS && dot(n, c) > 0.5 * dist) {
        return;
    }
    // Ground seen at a flat angle drops away quickly within a pixel.
    let slack = select(0.05 + 1.5 * p.vs + 0.004 * dist, 0.1 + 1.5 * p.vs + 0.02 * dist, m.kind == KIND_GRASS);
    if (hidden(c + n * (0.5 * p.vs), slack) && hidden(c + n * (0.5 * p.vs + m.length), slack)) {
        return;
    }
    let first = atomicAdd(&ctl[2], count);
    if (first + count > sp.strand_cap) {
        // No room this frame; strands_args.wgsl thins the next one. Keep
        // the slots harmless.
        for (var i = first; i < min(first + count, sp.strand_cap); i++) {
            strands[i] = 0xffffffffu;
        }
        return;
    }
    let ti = atomicAdd(&ctl[1], 1u);
    if (ti >= sp.tuft_cap) {
        for (var i = 0u; i < count; i++) {
            strands[first + i] = 0xffffffffu;
        }
        return;
    }
    var variation = seed & 15u;
    if (p.obj == NO_OBJ) {
        let a = v + frame.levels[0].box_min * CHUNK_VOXELS;
        variation = hash3(a.x, a.y, a.z, 17u) & 15u;
    }
    var t: Tuft;
    t.pos = c;
    t.what = material | (variation << 12u) | (open << 16u);
    t.seed = seed;
    t.normal = pack4x8snorm(vec4<f32>(n, 0.0));
    t.obj = p.obj + 1u;
    tufts[ti] = t;
    for (var i = 0u; i < count; i++) {
        strands[first + i] = ti | (i << 26u);
    }
}

// The solid voxels of column `li` that have an open face.
fn visit_column(p: Place, li: u32) {
    let x = li & 7u;
    let z = li >> 3u;
    let i = (x + 1u) + 10u * (z + 1u);
    let col = cols[i];
    let open = array<u32, 6>(~cols[i + 1u], ~cols[i - 1u], ~(col >> 1u), ~(col << 1u), ~cols[i + 10u], ~cols[i - 10u]);
    var todo = col & (open[0] | open[1] | open[2] | open[3] | open[4] | open[5]) & 0x1feu;
    while (todo != 0u) {
        let b = firstTrailingBit(todo);
        todo &= todo - 1u;
        var faces = 0u;
        for (var f = 0u; f < 6u; f++) {
            faces |= ((open[f] >> b) & 1u) << f;
        }
        visit(p, p.lo + vec3<i32>(i32(x), i32(b) - 1, i32(z)), faces);
    }
}

// Sunlight at a surface point from the frame's own shadow rays: the share
// that reached it, or -1 where no ray met the surface here.
fn seen_shadow(c: vec3<f32>) -> f32 {
    let z = dot(c, frame.forward);
    if (z < 0.05) {
        return -1.0;
    }
    let x = dot(c, frame.right) / (z * dot(frame.right, frame.right));
    let y = dot(c, frame.up) / (z * dot(frame.up, frame.up));
    let half = (vec2<i32>(i32(frame.width), i32(frame.height)) + 1) / 2;
    let base = vec2<i32>(floor(vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5) * vec2<f32>(half) - 0.5));
    let t = length(c);
    var sum = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let q = base + vec2<i32>(i & 1, i >> 1u);
        if (any(q < vec2<i32>(0)) || any(q >= half)) {
            continue;
        }
        let s = textureLoad(shadow_in, q, 0).xy;
        if (abs(s.y - t) <= 0.02 * t + 0.06) {
            sum += vec2<f32>(s.x - 2.0 * floor(s.x * 0.5), 1.0);
        }
    }
    return select(-1.0, sum.x / max(sum.y, 1.0), sum.y > 0.0);
}

@compute @workgroup_size(64)
fn light_tufts(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= min(atomicLoad(&ctl[1]), sp.tuft_cap)) {
        return;
    }
    var t = tufts[gid.x];
    let m = strand_mats[t.what & 0xfffu];
    let n = normalize(unpack4x8snorm(t.normal).xyz);
    let dist = length(t.pos);
    var vs = frame.levels[0].voxel_size;
    if (t.obj != 0u) {
        vs = obj_voxel_size(t.obj - 1u);
    }
    // Faces turned from the sun get none; strands reach a little round.
    var lit = 0.0;
    if (dot(n, frame.sun) > -0.35) {
        lit = -1.0;
        if ((frame.flags & FLAG_SHADOWS) != 0u) {
            lit = seen_shadow(t.pos + n * (0.5 * vs));
        }
        // Round leaves and fur a dark pixel may be a side turned away.
        if (lit < 0.0 || (lit == 0.0 && m.kind != KIND_GRASS && dist < 8.0)) {
            lit = sun_reaches(t.pos + n * (vs * 0.9 + 0.3 * m.length) + frame.sun * (0.25 * vs), dist);
        }
    }
    t.lit = lit;
    t.ambient = pack_history(tuft_ambient(t.pos, n, dist, t.seed), 0u, 0.5);
    var push = wind_push(t.pos.xz + light.water_origin);
    if (t.obj == 0u) {
        push += body_push(t.pos, m.length);
    } else {
        push *= 0.5;
    }
    t.push = push;
    tufts[gid.x] = t;
}

@compute @workgroup_size(64)
fn gather(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let c = cands[wid.x];
    var p: Place;
    p.obj = NO_OBJ;
    p.r = c.y;
    p.vs = frame.levels[0].voxel_size;
    p.lo = cell_of(c.x) * 8;
    load_brick(p, li);
    visit_column(p, li);
}

@compute @workgroup_size(64)
fn gather_objects(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let c = obj_cands[wid.x];
    let b = obj_meta[3u] + c.x * 16u;
    var p: Place;
    p.obj = c.x;
    p.model = obj_meta[b + 12u];
    p.dims = vec3<i32>(i32(obj_meta[b + 13u] & 0xffffu), i32(obj_meta[b + 13u] >> 16u), i32(obj_meta[b + 14u]));
    p.vs = obj_voxel_size(c.x);
    let cell = cell_of(c.y);
    let bd = (p.dims + vec3<i32>(7)) / 8;
    p.r = obj_vox[p.model + u32(cell.x + bd.x * (cell.y + bd.y * cell.z))];
    p.lo = cell * 8;
    load_brick(p, li);
    visit_column(p, li);
}
