// Is the camera inside something see-through (under water)? One thread:
// looks the camera's own voxel up and picks which of the two primary
// pipelines runs, as indirect dispatch sizes (words 0-2 the usual one,
// 3-5 the submerged one). Word 6: the material the camera is in, 0 = none.
// Words 8-10 are the clear pass's dispatch: empty until shade meets a
// see-through pixel. Word 7: whether it met one in the last frame.

@group(1) @binding(0) var<storage, read_write> medium: array<u32>;

@compute @workgroup_size(1)
fn main() {
    var mat = 0u;
    if (frame.num_levels > 0u) {
        mat = material_at(0u, vec3<i32>(floor(frame.levels[0].cam_local)));
    }
    if (mat != 0u && ((bitcast<u32>(mat_table[mat].base.w) >> 18u) & 63u) == 0u) {
        mat = 0u;
    }
    let groups = (vec2<u32>(frame.width, frame.height) + vec2<u32>(7u)) / 8u;
    let wet = mat != 0u;
    medium[0] = select(groups.x, 0u, wet);
    medium[1] = groups.y;
    medium[2] = 1u;
    medium[3] = select(0u, groups.x, wet);
    medium[4] = groups.y;
    medium[5] = 1u;
    medium[6] = mat;
    medium[7] = medium[8];
    medium[8] = 0u;
    medium[9] = (frame.height + 15u) / 16u;
    medium[10] = 1u;
}
