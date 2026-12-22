// The material of one voxel (0 = air or not loaded), without stepping.
fn material_at(level: u32, ip: vec3<i32>) -> u32 {
    let bv = frame.levels[level].box_chunks * CHUNK_VOXELS;
    if (any(ip < vec3<i32>(0)) || any(ip >= vec3<i32>(bv))) {
        return 0u;
    }
    let e = clip_entry(level, ip >> vec3<u32>(8u));
    if (e == CLIP_NOT_LOADED || e == CLIP_EMPTY) {
        return 0u;
    }
    if ((e & SOLID_BIT) != 0u) {
        return e & 0xffffu;
    }
    let sr = chunks[(e - 2u) * CHUNK_WORDS + 2u + cell64((ip >> vec3<u32>(6u)) & vec3<i32>(3))];
    if (ref_is_empty(sr)) {
        return 0u;
    }
    if ((sr & SOLID_BIT) != 0u) {
        return sr & 0xffffu;
    }
    let br = sectors[ref_index(sr) * SECTOR_WORDS + 16u + cell512((ip >> vec3<u32>(3u)) & vec3<i32>(7))];
    if (ref_is_empty(br)) {
        return 0u;
    }
    if ((br & SOLID_BIT) != 0u) {
        return br & 0xffffu;
    }
    let brick = ref_index(br);
    let vi = cell512(ip & vec3<i32>(7));
    if (((bricks[brick * BRICK_WORDS + (vi >> 5u)] >> (vi & 31u)) & 1u) == 0u) {
        return 0u;
    }
    return material_of(brick, vi);
}
