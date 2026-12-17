// P0 test image: the calibration volume seen from the fly camera. Rays stop
// at the first solid voxel, so this is a real (single-level) traversal with
// first-hit shading. The volume wraps, so the world repeats every N voxels.

struct SceneParams {
    origin: vec3<f32>,      // camera, in voxels, inside [0, N)
    max_steps: u32,
    forward: vec3<f32>,     // scaled by 1
    debug_view: u32,        // 0 shaded, 1 normals, 2 step heat map
    right: vec3<f32>,       // scaled by tan(fov/2) * aspect
    width: u32,
    up: vec3<f32>,          // scaled by tan(fov/2)
    height: u32,
    sun: vec3<f32>,
    n: i32,
    jitter: vec2<f32>,
    time: f32,
    _pad: u32,
}

@group(0) @binding(0) var<uniform> params: SceneParams;
@group(0) @binding(1) var<storage, read> volume: array<u32>;
@group(0) @binding(2) var out_image: texture_storage_2d<rgba16float, write>;

struct Hit {
    hit: bool,
    t: f32,
    cell: vec3<i32>,
    normal: vec3<f32>,
    steps: u32,
}

fn voxel_at(c: vec3<i32>) -> bool {
    let n = params.n;
    let w = c & vec3<i32>(n - 1);
    let word = volume[calib_word_index(w, n)];
    return ((word >> u32(w.x & 31)) & 1u) != 0u;
}

fn trace(o: vec3<f32>, d_in: vec3<f32>, max_steps: u32) -> Hit {
    let d = select(d_in, vec3<f32>(1e-6), abs(d_in) < vec3<f32>(1e-6));
    var cell = vec3<i32>(floor(o));
    let step = vec3<i32>(sign(d));
    let inv = 1.0 / d;
    let t_delta = abs(inv);
    var t_max = (vec3<f32>(cell) + select(vec3<f32>(0.0), vec3<f32>(1.0), d > vec3<f32>(0.0)) - o) * inv;
    var normal = vec3<f32>(0.0);
    var t = 0.0;
    var r: Hit;
    r.hit = false;
    for (var k = 0u; k < max_steps; k++) {
        if (voxel_at(cell)) {
            r.hit = true;
            r.t = t;
            r.cell = cell;
            r.normal = normal;
            r.steps = k + 1u;
            return r;
        }
        if (t_max.x < t_max.y && t_max.x < t_max.z) {
            t = t_max.x;
            cell.x += step.x;
            t_max.x += t_delta.x;
            normal = vec3<f32>(-f32(step.x), 0.0, 0.0);
        } else if (t_max.y < t_max.z) {
            t = t_max.y;
            cell.y += step.y;
            t_max.y += t_delta.y;
            normal = vec3<f32>(0.0, -f32(step.y), 0.0);
        } else {
            t = t_max.z;
            cell.z += step.z;
            t_max.z += t_delta.z;
            normal = vec3<f32>(0.0, 0.0, -f32(step.z));
        }
    }
    r.t = t;
    r.steps = max_steps;
    return r;
}

fn sky(d: vec3<f32>) -> vec3<f32> {
    let k = clamp(d.y * 0.5 + 0.5, 0.0, 1.0);
    return mix(vec3<f32>(0.75, 0.82, 0.92), vec3<f32>(0.32, 0.52, 0.85), k);
}

fn heat(x: f32) -> vec3<f32> {
    let t = clamp(x, 0.0, 1.0);
    return clamp(vec3<f32>(1.5 * t, 1.5 - abs(2.0 * t - 1.0) * 1.5, 1.5 - 1.5 * t) , vec3<f32>(0.0), vec3<f32>(1.0)) * smoothstep(0.0, 0.1, t + 0.05);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.width || gid.y >= params.height) {
        return;
    }
    let u = (f32(gid.x) + 0.5 + params.jitter.x) / f32(params.width) * 2.0 - 1.0;
    let v = 1.0 - (f32(gid.y) + 0.5 + params.jitter.y) / f32(params.height) * 2.0;
    let dir = normalize(params.forward + u * params.right + v * params.up);
    let h = trace(params.origin, dir, params.max_steps);

    var color: vec3<f32>;
    if (params.debug_view == 2u) {
        color = heat(f32(h.steps) / f32(params.max_steps));
    } else if (!h.hit) {
        color = sky(dir);
    } else if (params.debug_view == 1u) {
        color = h.normal * 0.5 + 0.5;
    } else {
        let n = params.n;
        let wc = h.cell & vec3<i32>(n - 1);
        let terrain_h = n / 4 + i32(hash2(wc.x >> 6u, wc.z >> 6u, 1u) & 31u) + i32(hash2(wc.x >> 3u, wc.z >> 3u, 2u) & 7u);
        var albedo: vec3<f32>;
        if (wc.y >= terrain_h) {
            albedo = vec3<f32>(0.80, 0.45, 0.25);       // floating cube
        } else if (wc.y >= terrain_h - 1) {
            albedo = vec3<f32>(0.32, 0.55, 0.22);       // grass top
        } else {
            albedo = vec3<f32>(0.45, 0.40, 0.36);       // rock
        }
        let jitter = f32(hash3(wc.x, wc.y, wc.z, 9u) & 255u) / 255.0;
        albedo *= 0.88 + 0.12 * jitter;
        let ndl = max(dot(h.normal, params.sun), 0.0);
        let ambient = 0.35 + 0.15 * h.normal.y;
        color = albedo * (ambient + 0.85 * ndl);
        // Distance fog, in voxels.
        let fog = 1.0 - exp(-h.t / f32(n) * 1.5);
        color = mix(color, sky(dir), clamp(fog, 0.0, 1.0));
    }
    textureStore(out_image, vec2<i32>(gid.xy), vec4<f32>(color, 1.0));
}
