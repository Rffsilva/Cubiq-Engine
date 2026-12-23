// Light cache update (gi.wgsl): one ray per GI_TILE x GI_TILE pixel tile,
// from a pixel of the tile that changes every frame, in a cosine-weighted
// direction around the surface normal. What it meets (sunlight through a
// shadow ray and the cache's own light there) is added to the pixel's
// cell; gi_resolve.wgsl averages it in. Glowing voxels are sampled
// directly instead: rays that meet one only note it in the emitter table,
// and each update also aims a shadow ray at one emitter from last frame's
// list (small lamps would otherwise be found too rarely: grain). The dispatch's z layers
// are independent samples: one normally, more to warm an empty cache up.

@group(1) @binding(0) var depth_in: texture_2d<f32>;
@group(1) @binding(1) var id_in: texture_2d<u32>;
@group(1) @binding(2) var steps_in: texture_2d<u32>;
@group(1) @binding(3) var<uniform> light: Light;

// Tile edge in pixels (Settings::gi_quality; shaders.rs sets it).
const GI_TILE: u32 = 8u;
// Rays look this far (metres) and take at most this many steps; past it
// the sky is assumed.
const GI_RANGE: f32 = 160.0;
const GI_STEPS: u32 = 64u;
// Rays widen this many times faster than a pixel, so they drop to coarse
// levels quickly: bounced light is soft, it needs no fine detail.
const GI_CONE: f32 = 8.0;
// Rays per sample. 2 when light.room_light is under 1 (shaders.rs sets it):
// see main.
const GI_RAYS: u32 = 1u;
// How often a second ray leaves from a surface the cache knows already, to
// follow changes there.
const GI_REFRESH: f32 = 0.0625;
// Brightest sample (fireflies from glowing voxels).
const GI_MAX_RADIANCE: f32 = 16.0;

// Cosine-weighted direction around n from two uniform numbers.
fn cosine_dir(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    let r = sqrt(u1);
    let phi = 6.2831853 * u2;
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let t1 = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let t2 = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    return normalize(t1 * (r * cos(phi)) + t2 * (r * sin(phi)) + n * sqrt(max(1.0 - u1, 0.0)));
}

// Is the sun visible from o (metres from the camera) on level `level`?
fn sun_visible(o: vec3<f32>, level: u32, cone0: f32) -> f32 {
    var p: RayParams;
    p.cone0 = cone0;
    p.cone_slope = frame.cone_slope * GI_CONE;
    p.noise = 0.0;
    p.max_steps = frame.shadow_steps / 2u;
    p.crossfade = false;
    p.cone_lod = true;
    p.beam = false;
    p.bias = 1.5;
    let h = trace(o, frame.sun, 0.0, 2000.0, level, p);
    // CLEAR GI SUN
    return select(1.0, 0.0, h.hit);
}

// Light from one emitter of last frame's list arriving at o (normal n),
// over its probability: in the cache's units (average radiance over the
// hemisphere, so shading multiplies by albedo).
fn emitter_light(o: vec3<f32>, n: vec3<f32>, level: u32, cone0: f32, r: vec3<f32>) -> vec3<f32> {
    let e = gi_emit_pick(r.x);
    if (e.weight <= 0.0) {
        return vec3<f32>(0.0);
    }
    // A random point in the emitter cell, so its shadow is soft.
    let aim = e.pos + (r - 0.5) * e.radius;
    let to = aim - o;
    let dist = length(to);
    let dir = to / max(dist, 1e-4);
    let cosn = dot(n, dir);
    if (cosn <= 0.0 || dist > GI_EMIT_RANGE) {
        return vec3<f32>(0.0);
    }
    var rp: RayParams;
    rp.cone0 = cone0;
    rp.cone_slope = frame.cone_slope;
    rp.noise = 0.0;
    rp.max_steps = GI_STEPS;
    rp.crossfade = false;
    rp.cone_lod = true;
    rp.beam = false;
    rp.bias = 1.5;
    let h = trace(o, dir, 0.0, dist, level, rp);
    // The ray ends inside the emitter cell: anything hit well before it
    // is in the way.
    if (h.hit && h.t < dist - 1.5 * e.radius) {
        return vec3<f32>(0.0);
    }
    // A glowing cube of half-size `radius` seen from `dist` shows about
    // 4.8 r^2 of area: solid angle 4.8 r^2 / d^2 (capped near it), and the
    // cache holds E / pi.
    // CLEAR GI EMITTER
    let d2 = max(dist * dist, 4.0 * e.radius * e.radius);
    return e.glow * (1.5 * e.radius * e.radius / d2 * cosn * e.weight);
}

// Add one sample to a cell of the cache.
fn gi_add(slot: i32, radiance: vec3<f32>, dither: f32) {
    let q = vec3<u32>(radiance * GI_FIXED + dither);
    let b = u32(slot) * 4u;
    atomicAdd(&gi_accum[b], q.x);
    atomicAdd(&gi_accum[b + 1u], q.y);
    atomicAdd(&gi_accum[b + 2u], q.z);
    atomicAdd(&gi_accum[b + 3u], 1u);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<u32>(frame.width, frame.height);
    let tiles = (size + vec2<u32>(GI_TILE - 1u)) / GI_TILE;
    if (gid.x >= tiles.x || gid.y >= tiles.y) {
        return;
    }
    let salt = gid.z * 1024u;
    let r0 = hash3(i32(gid.x), i32(gid.y), i32(frame.frame_index * 64u + gid.z), 41u);
    let px = min(gid.xy * GI_TILE + vec2<u32>(r0 % GI_TILE, (r0 >> 8u) % GI_TILE), size - 1u);
    let c = vec2<i32>(px);
    var t = textureLoad(depth_in, c, 0).x;
    let id = textureLoad(id_in, c, 0).x;
    var face = id_face(id);
    // Sky, and moving objects (they read the world's cells but do not
    // feed them).
    if (face >= 6u || (textureLoad(steps_in, c, 0).x >> 16u) != 0u) {
        return;
    }
    var level = id_level(id);
    var material = id_material(id);
    let d = camera_dir(vec2<f32>(px) + 0.5 + frame.jitter, vec2<f32>(size));
    // CLEAR GI PIXEL
    let vs = frame.levels[level].voxel_size;
    let n = face_normal(face);
    let p = d * t;
    let r = gi_rand3(px.x, px.y, 43u + salt);
    let p_in = p - n * (0.5 * vs);
    // A glowing surface seen on screen is an emitter too.
    let m0 = mat_table[material].base;
    let glow0 = f32((bitcast<u32>(m0.w) >> 8u) & 255u) / 255.0;
    if (glow0 > 0.0) {
        let l = frame.levels[level];
        gi_emit_note(level, vec3<i32>(floor(l.cam_local + p_in / vs)), m0.xyz * (glow0 * GLOW_SCALE * light.glow));
    }
    let s = gi_insert(gi_key(p_in, face, gi_level(t, r.z)));
    if (s < 0) {
        return;
    }
    let dither = f32(r0 >> 24u) / 256.0;
    // The first ray leaves the pixel. Off screen, the cache does not know
    // the surface it meets, and takes it as lit by the sky: a closed room
    // gets some light from the walls behind the camera. For darker rooms a
    // second ray leaves from there and fills that surface's cell too.
    var slot = s;
    var o = p + n * (0.5 * vs);
    var on = n;
    var cone = frame.cone0 + frame.cone_slope * t;
    var u = r;
    // What waits for the second ray: the first one's light so far, the
    // colour the rest is multiplied by, and the cached light with its trust.
    var first = vec3<f32>(0.0);
    var tint = vec3<f32>(0.0);
    var cached = vec4<f32>(0.0);
    for (var i = 0u; i < GI_RAYS; i++) {
        let dir = cosine_dir(on, u.x, u.y);
        var rp: RayParams;
        rp.cone0 = cone;
        rp.cone_slope = frame.cone_slope * GI_CONE;
        rp.noise = 0.0;
        rp.max_steps = GI_STEPS;
        rp.crossfade = false;
        rp.cone_lod = true;
        rp.beam = false;
        rp.bias = 1.5;
        let h = trace(o, dir, 0.0, GI_RANGE, level, rp);
        // CLEAR GI RAY
        var radiance = gi_sky(dir);
        var next = -1;
        var share = vec3<f32>(0.0);
        var g = vec4<f32>(0.0);
        var q = o;
        var nq = on;
        var vq = 0.0;
        if (h.hit) {
            q = o + dir * h.t;
            nq = face_normal(h.face);
            vq = frame.levels[h.level].voxel_size;
            let m = mat_table[h.material].base;
            let packed = bitcast<u32>(m.w);
            let emission = f32((packed >> 8u) & 255u) / 255.0;
            var sun = 0.0;
            let ndl = dot(nq, frame.sun);
            if (ndl > 0.0 && (frame.flags & FLAG_SHADOWS) != 0u) {
                sun = ndl * sun_visible(q + nq * (0.5 * vq), h.level, rp.cone0 + rp.cone_slope * h.t);
            } else if (ndl > 0.0) {
                sun = ndl;
            }
            let r2 = gi_rand3(px.x, px.y, 47u + salt + i * 7u);
            let q_in = q - nq * (0.5 * vq);
            g = gi_light(q_in, nq, length(q), r2);
            radiance = m.xyz * light.sun_colour * sun;
            share = m.xyz;
            let turn = f32((r0 >> 16u) & 255u) / 256.0;
            if (GI_RAYS > 1u && i == 0u && turn < max(1.0 - g.w, GI_REFRESH)) {
                next = gi_insert(gi_key(q_in, gi_face(nq), gi_level(length(q), r2.z)));
            }
            if (next < 0) {
                radiance += m.xyz * mix(gi_ambient(nq) * light.room_light, g.xyz, g.w);
            }
            if (emission > 0.0) {
                // Counted by the direct emitter samples below, not here.
                gi_emit_note(h.level, h.voxel, m.xyz * (emission * GLOW_SCALE * light.glow));
            }
        }
        // CLEAR GI THROUGH
        radiance += emitter_light(o, on, level, rp.cone0, gi_rand3(px.x, px.y, 59u + salt + i * 7u));
        radiance = min(radiance, vec3<f32>(GI_MAX_RADIANCE));
        if (next >= 0) {
            // CLEAR GI SHARE
            first = radiance;
            tint = share;
            cached = g;
            slot = next;
            o = q + nq * (0.5 * vq);
            on = nq;
            cone = rp.cone0 + rp.cone_slope * h.t;
            level = h.level;
            u = gi_rand3(px.x, px.y, 61u + salt);
            continue;
        }
        if (i == 1u) {
            radiance = mix(radiance, gi_ambient(on), light.room_light);
        }
        gi_add(slot, radiance, dither);
        if (i == 1u) {
            // Back to the pixel, with what the second ray brought.
            let fed = mix(radiance, cached.xyz, cached.w);
            gi_add(s, min(first + tint * fed, vec3<f32>(GI_MAX_RADIANCE)), dither);
        }
        break;
    }
}
