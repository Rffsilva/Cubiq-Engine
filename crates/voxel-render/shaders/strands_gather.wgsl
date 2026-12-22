// Finds the voxels near the camera whose material has strands and lights
// them. Three steps: `cull` lists the bricks that may hold some, `gather`
// (the world) and `gather_objects` (moving objects) write tufts and
// strands, one workgroup per brick.

@group(1) @binding(0) var<uniform> light: Light;
@group(1) @binding(1) var<uniform> sp: StrandParams;
@group(1) @binding(2) var<storage, read> strand_mats: array<StrandMat>;
// Counters: [0] bricks, [1] tufts, [2] strands wanted, [3] density scale
// (f32 bits), see strands_args.wgsl.
@group(1) @binding(3) var<storage, read_write> ctl: array<atomic<u32>>;
// Bricks of the world: x = brick coordinate in level 0's box (10 bits per
// axis), y = its reference.
@group(1) @binding(4) var<storage, read_write> cands: array<vec2<u32>>;
@group(1) @binding(5) var<storage, read_write> tufts: array<Tuft>;
// Tuft index (low 26 bits) and strand number (6 bits).
@group(1) @binding(6) var<storage, read_write> strands: array<u32>;
// Bricks of moving objects: x = instance, y = brick cell (10 bits per axis).
@group(1) @binding(7) var<storage, read> obj_cands: array<vec2<u32>>;
@group(1) @binding(8) var depth_in: texture_2d<f32>;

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
    if (length(sc) > sp.range + sr || !ball_in_view(sc, sr + 0.5)) {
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
    let sbase = ref_index(r) * SECTOR_WORDS;
    let br = 4.0 * vs * 1.7321;
    for (var w = 0u; w < 16u; w++) {
        var bits = 0xffffffffu;
        if (!solid) {
            bits = sectors[sbase + w];
        }
        while (bits != 0u) {
            let b = firstTrailingBit(bits);
            bits &= bits - 1u;
            let i = w * 32u + b;
            let bc = vec3<i32>(vec3<u32>(i & 7u, (i >> 3u) & 7u, i >> 6u));
            if (solid && all(bc > vec3<i32>(0)) && all(bc < vec3<i32>(7))) {
                continue;
            }
            let cell = s * 8 + bc;
            let c = (vec3<f32>(cell) * 8.0 + 4.0 - l.cam_local) * vs;
            if (length(c) > sp.range + br || !ball_in_view(c, br + 0.5)) {
                continue;
            }
            var ref_w = r;
            if (!solid) {
                ref_w = sectors[sbase + 16u + i];
            }
            if (brick_may(ref_w)) {
                note_brick(cell, ref_w);
            }
        }
    }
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

fn place_solid(p: Place, v: vec3<i32>) -> bool {
    let inside = all(v >= p.lo) && all(v < p.lo + vec3<i32>(8));
    let vi = cell512(v & vec3<i32>(7));
    if (p.obj == NO_OBJ) {
        if (inside) {
            return (p.r & SOLID_BIT) != 0u || ((bricks[ref_index(p.r) * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
        }
        return solid_at(0u, v);
    }
    if (any(v < vec3<i32>(0)) || any(v >= p.dims)) {
        return false;
    }
    let bd = (p.dims + vec3<i32>(7)) / 8;
    let bc = v >> vec3<u32>(3u);
    let b = obj_vox[p.model + u32(bc.x + bd.x * (bc.y + bd.y * bc.z))];
    return b != 0u && ((obj_vox[b + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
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

fn visit(p: Place, v: vec3<i32>) {
    if (!place_solid(p, v)) {
        return;
    }
    let material = place_material(p, v) & 0xfffu;
    let m = strand_mats[material];
    if (m.kind == 0u) {
        return;
    }
    // Open faces: +x, -x, +y, -y, +z, -z.
    var open = 0u;
    var faces = 0.0;
    var n = vec3<f32>(0.0);
    for (var f = 0u; f < 6u; f++) {
        // Grass stands on tops; leaves and fur grow all round.
        if (m.kind == KIND_GRASS && f != 2u) {
            continue;
        }
        let d = face_normal(f);
        if (!place_solid(p, v + vec3<i32>(d))) {
            open |= 1u << f;
            faces += 1.0;
            n += d;
        }
    }
    if (open == 0u) {
        return;
    }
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
    let fade = strand_fade(dist, sp.range);
    if (fade <= 0.0 || !ball_in_view(c, m.length + p.vs)) {
        return;
    }
    let scale = bitcast<f32>(atomicLoad(&ctl[3])) * sp.density;
    let want = min(strand_count(m, p.vs, dist, scale) * faces, STRANDS_MAX);
    // A share below one: that many of the voxels get a strand.
    let luck = strand_rand(seed, 77u).x;
    let count = u32(ceil(want - luck));
    if (want <= luck || count == 0u) {
        return;
    }
    if (m.kind != KIND_GRASS) {
        // Round the surface off: every solid neighbour pushes the normal away.
        var s = vec3<f32>(0.0);
        for (var i = 0; i < 27; i++) {
            let d = vec3<i32>(i % 3, (i / 3) % 3, i / 9) - 1;
            if (i != 13 && place_solid(p, v + d)) {
                s -= vec3<f32>(d) / dot(vec3<f32>(d), vec3<f32>(d));
            }
        }
        if (dot(s, s) > 0.01) {
            n = s;
        }
    }
    if (dot(n, n) < 0.01) {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    n = normalize(n);
    if (p.obj != NO_OBJ) {
        let b = obj_meta[3u] + p.obj * 16u;
        n = normalize(obj_row(b).xyz * n.x + obj_row(b + 4u).xyz * n.y + obj_row(b + 8u).xyz * n.z);
    }
    // Fur on the far side of a body cannot be seen.
    if (m.kind == KIND_FUR && dot(n, c) > 0.5 * dist) {
        return;
    }
    let slack = 0.1 + 1.5 * p.vs + 0.02 * dist;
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
    var t: Tuft;
    t.pos = c;
    t.lit = 0.0;
    let o = c + n * (p.vs * 0.9 + 0.3 * m.length) + frame.sun * (0.25 * p.vs);
    // Faces turned from the sun get none; strands reach a little round.
    if (dot(n, frame.sun) > -0.35) {
        t.lit = sun_reaches(o, dist);
    }
    t.ambient = pack_history(tuft_ambient(c, n, dist, seed), 0u, 0.5);
    var variation = seed & 15u;
    if (p.obj == NO_OBJ) {
        let a = v + frame.levels[0].box_min * CHUNK_VOXELS;
        variation = hash3(a.x, a.y, a.z, 17u) & 15u;
    }
    t.what = material | (variation << 12u) | (open << 16u);
    t.seed = seed;
    t.normal = pack4x8snorm(vec4<f32>(n, 0.0));
    var push = wind_push(c.xz + light.water_origin);
    if (p.obj == NO_OBJ) {
        push += body_push(c, m.length);
    } else {
        push *= 0.5;
    }
    t.push = push;
    t.obj = p.obj + 1u;
    tufts[ti] = t;
    for (var i = 0u; i < count; i++) {
        strands[first + i] = ti | (i << 26u);
    }
}

fn cell_of(w: u32) -> vec3<i32> {
    return vec3<i32>(vec3<u32>(w & 1023u, (w >> 10u) & 1023u, (w >> 20u) & 1023u));
}

@compute @workgroup_size(64)
fn gather(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let c = cands[wid.x];
    var p: Place;
    p.obj = NO_OBJ;
    p.r = c.y;
    p.vs = frame.levels[0].voxel_size;
    p.lo = cell_of(c.x) * 8;
    for (var y = 0; y < 8; y++) {
        visit(p, p.lo + vec3<i32>(i32(li & 7u), y, i32(li >> 3u)));
    }
}

@compute @workgroup_size(64)
fn gather_objects(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    if (wid.x >= sp.obj_cands) {
        return;
    }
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
    if (p.r == 0u) {
        return;
    }
    p.lo = cell * 8;
    for (var y = 0; y < 8; y++) {
        visit(p, p.lo + vec3<i32>(i32(li & 7u), y, i32(li >> 3u)));
    }
}
