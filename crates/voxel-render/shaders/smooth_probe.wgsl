// Light round about each smooth figure: at three heights, the light that
// comes from each of the six axis directions, averaged over frames. All
// pixels of a figure share it, so it is quiet where many small lamps shine,
// and it costs the same however large the figure is seen.
//
// probes: 18 values a figure (height, then +x -x +y -y +z -z), w = frames
// averaged so far.

@group(1) @binding(0) var<storage, read> people: People;
@group(1) @binding(1) var<uniform> light: Light;
@group(1) @binding(2) var<storage, read_write> probes: array<vec4<f32>>;

const LANES: u32 = 64u;
// For each lane and direction: light and its weight, then lamps.
var<workgroup> around: array<vec4<f32>, 384>;
var<workgroup> lamps: array<vec3<f32>, 384>;

const AXES = array<vec3<f32>, 6>(
    vec3<f32>(1.0, 0.0, 0.0),
    vec3<f32>(-1.0, 0.0, 0.0),
    vec3<f32>(0.0, 1.0, 0.0),
    vec3<f32>(0.0, -1.0, 0.0),
    vec3<f32>(0.0, 0.0, 1.0),
    vec3<f32>(0.0, 0.0, -1.0),
);

fn probe_random(a: u32, b: u32, seed: u32) -> vec3<f32> {
    let h0 = hash3(i32(a), i32(b), i32(frame.frame_index), seed);
    let h1 = hash_u32(h0 ^ 0x68e31da4u);
    return vec3<f32>(f32(h0 & 0xffffu), f32(h0 >> 16u), f32(h1 & 0xffffu)) / 65536.0;
}

fn probe_ray(slope: f32) -> RayParams {
    var p: RayParams;
    p.cone0 = frame.cone0;
    p.cone_slope = slope;
    p.noise = 0.0;
    p.max_steps = 64u;
    p.crossfade = false;
    p.cone_lod = true;
    p.beam = false;
    p.bias = 1.5;
    return p;
}

fn sun_reaches(o: vec3<f32>) -> f32 {
    var p = probe_ray(frame.cone_slope * 8.0);
    p.max_steps = frame.shadow_steps / 2u;
    let h = trace(o, frame.sun, 0.0, 2000.0, 0u, p);
    // CLEAR PROBE SUN
    return select(1.0, 0.0, h.hit);
}

// What a lit face sends back.
fn light_of(h: Hit, at: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
    let hn = face_normal(h.face);
    let vs = frame.levels[h.level].voxel_size;
    let m = mat_table[h.material].base;
    let ndl = dot(hn, frame.sun);
    var sun = max(ndl, 0.0);
    if (ndl > 0.0 && (frame.flags & FLAG_SHADOWS) != 0u) {
        sun = ndl * sun_reaches(at + hn * (0.5 * vs));
    }
    var fed = gi_ambient(hn);
    // Lamps are asked for by themselves where the light cache knows them.
    var glow = f32((bitcast<u32>(m.w) >> 8u) & 255u) / 255.0 * GLOW_SCALE * light.glow;
// GI {
    if ((frame.flags & FLAG_GI) != 0u) {
        fed = gi_light_or_ambient(at - hn * (0.5 * vs), hn, length(at), r);
        glow = 0.0;
    }
// GI }
    return m.xyz * (light.sun_colour * sun + fed + glow);
}

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let who = min(group.x, max(people.count, 1u) - 1u);
    let f = people.figures[who];
    let slot = (f.probe & 0xffffu) * 18u + group.y * 6u;
    let o = f.ball.xyz + vec3<f32>(0.0, (f32(group.y) - 1.0) * PROBE_STEP * f.ball.w, 0.0);
    for (var k = 0u; k < 6u; k++) {
        around[lane * 6u + k] = vec4<f32>(0.0);
        lamps[lane * 6u + k] = vec3<f32>(0.0);
    }
    let rounds = max(people.sky_rays, 1u);
    for (var i = 0u; i < rounds; i++) {
        // Evenly round the ball, turned another way each time.
        let turn = probe_random(f.probe & 0xffffu, group.y, 7u + i * 64u);
        let r = probe_random(lane, f.probe * 4u + group.y, 11u + i * 64u);
        let z = 1.0 - 2.0 * fract((f32(lane) + turn.x) / f32(LANES));
        let a = 6.2831853 * fract(f32(lane) * 0.61803399 + turn.y);
        let s = sqrt(max(1.0 - z * z, 0.0));
        let d = vec3<f32>(cos(a) * s, z, sin(a) * s);
        let h = trace(o, d, 0.0, 120.0, 0u, probe_ray(frame.cone_slope * 8.0));
        // CLEAR PROBE RAY
        var c = gi_sky(d);
        if (h.hit) {
            c = light_of(h, o + d * h.t, r);
        }
        // CLEAR PROBE THROUGH
        // Not from inside something.
        let sound = select(1.0, 0.0, h.hit && h.t <= 0.0);
        c = min(c, vec3<f32>(16.0));
        var shine = vec3<f32>(0.0);
        var way = vec3<f32>(0.0, 1.0, 0.0);
// GI {
        if ((frame.flags & FLAG_GI) != 0u) {
            // Lamps are taken in turn, so that every lane asks another one.
            let e = gi_emit_pick(fract((f32(lane) + turn.z) / f32(LANES)));
            let to = e.pos + (r - 0.5) * e.radius - o;
            let dist = max(length(to), 1e-3);
            way = to / dist;
            if (e.weight > 0.0 && dist < GI_EMIT_RANGE) {
                let q = trace(o, way, 0.0, dist, 0u, probe_ray(frame.cone_slope));
                if (!(q.hit && q.t < dist - 1.5 * e.radius)) {
                    let d2 = max(dist * dist, 4.0 * e.radius * e.radius);
                    // CLEAR PROBE LAMP
                    shine = min(e.glow * (1.5 * e.radius * e.radius / d2 * e.weight), vec3<f32>(64.0));
                }
            }
        }
// GI }
        for (var k = 0u; k < 6u; k++) {
            let w = max(dot(d, AXES[k]), 0.0) * sound;
            around[lane * 6u + k] += vec4<f32>(c * w, w);
            lamps[lane * 6u + k] += shine * max(dot(way, AXES[k]), 0.0);
        }
    }
    workgroupBarrier();
    if (lane >= 6u) {
        return;
    }
    var sum = vec4<f32>(0.0);
    var glow = vec3<f32>(0.0);
    for (var i = 0u; i < LANES; i++) {
        sum += around[i * 6u + lane];
        glow += lamps[i * 6u + lane];
    }
    let now = sum.xyz / max(sum.w, 1e-4) + glow / f32(LANES * rounds);
    let old = probes[slot + lane];
    let fresh = (f.probe >> 16u) != 0u;
    // A still picture gets there in its few frames, a game stays quiet.
    let age = select(min(old.w, 40.0), 0.0, fresh) + 1.0;
    probes[slot + lane] = vec4<f32>(mix(select(old.xyz, vec3<f32>(0.0), fresh), now, 1.0 / age), age);
}
