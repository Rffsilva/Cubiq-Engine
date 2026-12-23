// Ambient occlusion of a voxel face, for shade.wgsl and clear.wgsl. It
// lives there and not in primary.wgsl: next to the ray walk it took the walk
// registers it needs in every step, 3 to 4 ms a frame on an M1.

// Per-vertex ambient occlusion (0 = fully occluded corner, 1 = open),
// interpolated across the face.
// `p`: the hit point in voxels of `level`, on face `face`.
fn face_ao(level: u32, face: u32, p: vec3<f32>) -> f32 {
    let axis = face / 2u;
    let nf = face_normal(face);
    let n = vec3<i32>(nf);
    // Half a voxel in from the face lies the voxel that was hit.
    let voxel = vec3<i32>(floor(p - 0.5 * nf));
    let u_axis = (axis + 1u) % 3u;
    let v_axis = (axis + 2u) % 3u;
    var eu = vec3<i32>(0);
    eu[u_axis] = 1;
    var ev = vec3<i32>(0);
    ev[v_axis] = 1;
    let base = voxel + n;
    let f = p - vec3<f32>(voxel);
    let fu = clamp(f[u_axis], 0.0, 1.0);
    let fv = clamp(f[v_axis], 0.0, 1.0);
    // The eight neighbours lie in the plane next to the face; most share the
    // brick of `base`, so look that brick up once and only descend again for
    // samples that fall into a neighbouring brick. One loop, so the descent
    // is in the shader once and not eight times.
    let bc = brick_ref_at(level, base);
    // Bit (i + 1) + 3 (j + 1): solid at base + i eu + j ev.
    var m = 0u;
    for (var k = 0; k < 9; k++) {
        if (k != 4 && ao_solid(level, bc, base + eu * (k % 3 - 1) + ev * (k / 3 - 1))) {
            m |= 1u << u32(k);
        }
    }
    let s_u0 = f32((m >> 3u) & 1u);
    let s_u1 = f32((m >> 5u) & 1u);
    let s_v0 = f32((m >> 1u) & 1u);
    let s_v1 = f32((m >> 7u) & 1u);
    let c00 = f32(m & 1u);
    let c10 = f32((m >> 2u) & 1u);
    let c01 = f32((m >> 6u) & 1u);
    let c11 = f32((m >> 8u) & 1u);
    let a00 = corner_ao(s_u0, s_v0, c00);
    let a10 = corner_ao(s_u1, s_v0, c10);
    let a01 = corner_ao(s_u0, s_v1, c01);
    let a11 = corner_ao(s_u1, s_v1, c11);
    // Also darken by the side faces' own distance so edges read clearly.
    let edge = min(min(mix(1.0, 0.6, s_u0 * (1.0 - fu)), mix(1.0, 0.6, s_u1 * fu)), min(mix(1.0, 0.6, s_v0 * (1.0 - fv)), mix(1.0, 0.6, s_v1 * fv)));
    return mix(mix(a00, a10, fu), mix(a01, a11, fu), fv) * edge;
}

struct BrickRef {
    cell: vec3<i32>, // brick coordinate (voxel >> 3)
    state: u32,      // 0 empty, 1 solid, 2 mixed (index valid), 3 unknown
    index: u32,      // mixed: the brick; solid: its material
}

// The brick holding voxel `ip`, resolved once.
fn brick_ref_at(level: u32, ip: vec3<i32>) -> BrickRef {
    var r: BrickRef;
    r.cell = ip >> vec3<u32>(3u);
    r.state = 3u;
    r.index = 0u;
    let l = frame.levels[level];
    let bv = l.box_chunks * CHUNK_VOXELS;
    if (any(ip < vec3<i32>(0)) || any(ip >= vec3<i32>(bv))) {
        return r;
    }
    let e = clip_entry(level, ip >> vec3<u32>(8u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        r.state = 0u;
        return r;
    }
    if ((e & SOLID_BIT) != 0u) {
        r.state = 1u;
        r.index = e & 0xffffu;
        return r;
    }
    let sr = chunks[(e - 2u) * CHUNK_WORDS + 2u + cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3))];
    if (ref_is_empty(sr)) {
        r.state = 0u;
        return r;
    }
    if ((sr & SOLID_BIT) != 0u) {
        r.state = 1u;
        r.index = sr & 0xffffu;
        return r;
    }
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7))];
    if (ref_is_empty(br)) {
        r.state = 0u;
    } else if ((br & SOLID_BIT) != 0u) {
        r.state = 1u;
        r.index = br & 0xffffu;
    } else {
        r.state = 2u;
        r.index = ref_index(br);
    }
    return r;
}

// Same answer as solid_at, using the cached brick when `ip` lies in it.
fn ao_solid(level: u32, b: BrickRef, ip: vec3<i32>) -> bool {
    var s = false;
    if (b.state != 3u && all((ip >> vec3<u32>(3u)) == b.cell)) {
        if (b.state == 2u) {
            let vi = cell512(ip & vec3<i32>(7));
            s = ((bricks[b.index * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) != 0u;
        } else {
            s = b.state == 1u;
        }
    } else {
        s = solid_at(level, ip);
    }
    // CLEAR AO
    return s;
}

fn corner_ao(s1: f32, s2: f32, c: f32) -> f32 {
    if (s1 > 0.5 && s2 > 0.5) {
        return 0.25;
    }
    return 1.0 - (s1 + s2 + c) * 0.25;
}
