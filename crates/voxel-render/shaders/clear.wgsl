// See-through surfaces (water, glass): runs after shade and writes only the
// pixels whose first surface is a liquid or lets light through, which shade
// leaves alone. Each traces on through the material to what lies behind
// (panes and water add up on the way), lights that, and lays the surface's
// own reflection over it. shaders::clear puts this in place of shade's main,
// so shade's sky, fog, wave and shadow functions are at hand; rays walk
// through see-through voxels (clear_walk.wgsl).

// Traced reflections too (Settings::water_quality 2), else the sky's.
const CLEAR_REFLECT: bool = true;
const IOR_WATER: f32 = 1.33;

// PEOPLE {
// Left out of the text when no smooth figure is drawn (shaders::clear).
// smooth_light.wgsl's note on each pixel: w < 0, a figure stands in front of
// everything; w > 0, one stands w metres away behind a see-through surface,
// in the colour xyz; 0, none.
@group(1) @binding(10) var figures_in: texture_2d<f32>;
@group(1) @binding(11) var smooth_shadow_map: texture_depth_2d;
@group(1) @binding(12) var<storage, read> people: People;
// PEOPLE }

fn ray_params(cone0: f32) -> RayParams {
    var p: RayParams;
    p.cone0 = cone0;
    p.cone_slope = frame.cone_slope;
    p.noise = 0.5;
    p.max_steps = frame.max_steps;
    p.crossfade = false;
    p.cone_lod = true;
    p.beam = false;
    p.bias = 0.0;
    return p;
}

// Bright lines that waves throw on the bed: two warped sine nets.
fn caustic(q: vec2<f32>, time: f32) -> f32 {
    let a = q * 2.3 + vec2<f32>(sin(q.y * 1.7 + time * 0.9), cos(q.x * 1.9 - time * 0.8)) * 0.9;
    let b = q * 3.1 + vec2<f32>(cos(q.y * 2.3 - time * 0.7), sin(q.x * 1.3 + time * 1.1)) * 0.8;
    let l0 = 1.0 - abs(sin(a.x) + cos(a.y)) * 0.5;
    let l1 = 1.0 - abs(sin(b.x) + cos(b.y)) * 0.5;
    return l0 * l0 * l0 + l1 * l1 * l1;
}

// What a ray saw, before the sun is let onto it (light_up).
struct Look {
    hit: bool,
    // Where, and the edge and level of the voxel there.
    p: vec3<f32>,
    face: vec3<f32>,
    vs: f32,
    level: u32,
    // Metres from the camera, along the ray's way.
    dist: f32,
    // The direction light sees (surface.wgsl).
    n: vec3<f32>,
    albedo: vec3<f32>,
    emission: f32,
    // Light from the sky and off other surfaces, and how much of that is
    // from the light cache (which knows of water over the point).
    amb: vec3<f32>,
    cached: f32,
    ao: f32,
    // Share of the light seen that gets through the media in between.
    through: vec3<f32>,
    // Colour the media add themselves, times the light on them.
    body: vec3<f32>,
}

// The world and the moving objects from o (metres from the camera) along
// dir, through anything see-through. `dist`: distance from the camera to o;
// `full`: occlusion and bounced light too (reflections do without); no
// farther than `end` metres.
fn look(o: vec3<f32>, dir: vec3<f32>, dist: f32, end: f32, level: u32, full: bool, r: vec3<f32>) -> Look {
    clear_start();
    let oh = trace_objects(o, dir, end, false);
    let obj_panes = cl_through.y < 1.0;
    let h = trace(o, dir, 0.0, oh.t, level, ray_params(frame.cone0 + frame.cone_slope * dist));
    let t = select(oh.t, h.t, h.hit);
    if (obj_panes) {
        // Only the panes in front of what was hit.
        _ = trace_objects(o, dir, t, false);
    }
    var s: Look;
    s.through = cl_through;
    s.body = cl_body;
    s.hit = h.hit || oh.hit;
    if (!s.hit) {
        return s;
    }
    s.p = o + dir * t;
    s.dist = dist + t;
    s.ao = 1.0;
    var id: u32;
    var obj = 0u;
    if (h.hit) {
        let l = frame.levels[h.level];
        s.face = face_normal(h.face);
        s.vs = l.voxel_size;
        s.level = h.level;
        let v = h.voxel + l.box_min * CHUNK_VOXELS;
        id = pack_id(h.face, h.level, h.material, hash3(v.x, v.y, v.z, 17u) & 15u, false);
        if (full && (frame.flags & FLAG_AO) != 0u) {
            s.ao = face_ao(h.level, h.face, l.cam_local + s.p / s.vs);
        }
    } else {
        s.face = obj_normal(oh.index, oh.face);
        s.vs = obj_voxel_size(oh.index);
        id = pack_id(oh.face, 0u, oh.material, hash3(oh.voxel.x, oh.voxel.y, oh.voxel.z, 31u + oh.index) & 15u, false);
        obj = oh.index + 1u;
    }
    let k = surface_at(id, obj, s.p, dir, s.dist);
    s.n = k.normal;
    s.albedo = k.albedo;
    s.emission = f32((bitcast<u32>(mat_table[id_material(id)].base.w) >> 8u) & 255u) / 255.0;
    s.amb = light.ambient_sky * (0.65 + 0.35 * s.n.y) + light.ambient_ground * (0.5 - 0.5 * s.n.y);
    if (full) {
// GI {
        if ((frame.flags & FLAG_GI) != 0u) {
            let g = gi_light_smooth(s.p - s.n * (0.5 * s.vs), s.n, length(s.p), r);
            s.amb = mix(s.amb, g.xyz, g.w);
            s.cached = g.w;
        }
// GI }
    }
    return s;
}

// Sunlight (0 to 1 a channel, tinted by glass and water it came through)
// at a point just off a surface; w: the share of light that water over the
// point takes, 0 without any.
fn sun_at(so: vec3<f32>, level: u32) -> vec4<f32> {
    var sp = ray_params(frame.cone0 + frame.cone_slope * length(so));
    sp.cone_slope = frame.cone_slope * 4.0;
    sp.max_steps = frame.shadow_steps;
    sp.bias = 0.5;
    let h = trace(so, frame.sun, 0.0, 4000.0, level, sp);
    let wet = select(0.0, 1.0 - clear_grey(cl_through), cl_wet);
    if (h.hit || trace_objects(so, frame.sun, 4000.0, true).hit) {
        return vec4<f32>(0.0, 0.0, 0.0, wet);
    }
    var sun = cl_through;
// PEOPLE {
    sun *= smooth_sun(so, fract(f32(frame.frame_index) * 0.618034), 0.008);
// PEOPLE }
    return vec4<f32>(sun, wet);
}

// The colour of what a ray along dir saw, in sunlight `sun` (sun_at).
fn light_up(s: Look, dir: vec3<f32>, sun: vec4<f32>) -> vec3<f32> {
    if (!s.hit) {
        return sky(dir) + haze(dir) * (1.0 - smoothstep(0.0, 0.4, abs(dir.y)));
    }
    var direct = sun.xyz * max(dot(s.n, frame.sun), 0.0);
    var amb = s.amb;
    if (sun.w > 0.0) {
        // The sky's light goes through that water too.
        let left = select(vec3<f32>(1.0 - sun.w), sun.xyz, any(sun.xyz > vec3<f32>(0.0)));
        amb *= mix(left, vec3<f32>(1.0), s.cached);
        if (light.water_waves > 0.0) {
            let fade = 1.0 / (1.0 + s.dist * frame.cone_slope * 12.0);
            direct *= mix(1.0, 0.55 + 1.1 * caustic(light.water_origin + s.p.xz, frame.time), min(light.water_waves * 0.7, 1.0) * fade);
        }
    }
    let col = s.albedo * (light.sun_colour * direct + amb * s.ao + lamp_light(s.p, s.n) * (0.5 + 0.5 * s.ao) + s.emission * GLOW_SCALE * light.glow);
    let fog = fog_amount(s.dist, dir);
    return mix(col, fog_colour(dir, fog.y), fog.x);
}

// One pixel in four asks the sun; its neighbours on the same face take its
// answer (the shadow pass has the same resolution). Rays are packed into the
// first threads of the group, so no SIMD group waits for a few.
const GROUP: u32 = 16u;
// Per pixel: the point its sun ray starts from, and its face and level (0:
// needs no ray).
var<workgroup> ask_at: array<vec4<f32>, 256>;
var<workgroup> ask_key: array<u32, 256>;
var<workgroup> rays: array<u32, 256>;
var<workgroup> ray_count: atomic<u32>;
var<workgroup> answers: array<vec4<f32>, 256>;

// The see-through surface a pixel shows.
struct Pane {
    d: vec3<f32>,
    t: f32,
    n: vec3<f32>,
    // Bent by waves.
    nw: vec3<f32>,
    vs: f32,
    level: u32,
    material: u32,
    // Share of the light mirrored.
    fres: f32,
    // Direction beyond the surface.
    dir: vec3<f32>,
}

fn pane_at(gid: vec2<u32>, out: ptr<function, Pane>) -> bool {
    if (gid.x >= frame.width || gid.y >= frame.height || frame.debug_view != 0u) {
        return false;
    }
    let c = vec2<i32>(gid);
// PEOPLE {
    if (textureLoad(figures_in, c, 0).w < 0.0) {
        return false;
    }
// PEOPLE }
    let id = textureLoad(id_in, c, 0).x;
    let face = id_face(id);
    if (face >= 6u) {
        return false;
    }
    let packed = bitcast<u32>(mat_table[id_material(id)].base.w);
    if ((packed & MAT_SEE_THROUGH) == 0u) {
        return false;
    }
    let liquid = (packed & MAT_LIQUID) != 0u;
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    var q: Pane;
    q.material = id_material(id);
    q.d = camera_dir(vec2<f32>(gid) + 0.5 + frame.jitter, size);
    q.t = textureLoad(depth_in, c, 0).x;
    q.level = id_level(id);
    q.n = face_normal(face);
    q.vs = frame.levels[q.level].voxel_size;
    let obj = textureLoad(steps_in, c, 0).x >> 16u;
    if (obj > 0u) {
        q.n = obj_normal(obj - 1u, face);
        q.vs = obj_voxel_size(obj - 1u);
    }
    // Waves bend the normal of a liquid's top.
    let top = liquid && q.n.y > 0.5;
    q.nw = q.n;
    if (top && light.water_waves > 0.0) {
        // They fade with distance before they shimmer under a pixel.
        let fade = 1.0 / (1.0 + q.t * frame.cone_slope * 4.0);
        let g = wave_slope(light.water_origin + q.d.xz * q.t, frame.time) * (light.water_waves * fade);
        q.nw = normalize(vec3<f32>(-g.x, 1.0, -g.y));
    }
    let cosv = clamp(dot(q.nw, -q.d), 0.0, 1.0);
    let f0 = select(0.04, 0.02, liquid);
    let shine = select(smoothstep(0.5, 0.0, f32(packed & 255u) / 255.0), 1.0, liquid);
    q.fres = (f0 + (1.0 - f0) * pow(1.0 - cosv, 5.0)) * shine;
    q.dir = q.d;
    if (top && dot(q.nw, q.d) < -0.02) {
        q.dir = refract(q.d, q.nw, 1.0 / IOR_WATER);
    }
    *out = q;
    return true;
}

fn finish(gid: vec2<u32>, q: Pane, seen: Look, sun: vec4<f32>, rnd: vec3<f32>) {
    let c = vec2<i32>(gid);
    let m = mat_table[q.material].base;
    let packed = bitcast<u32>(m.w);
    let liquid = (packed & MAT_LIQUID) != 0u;
    let rough = f32(packed & 255u) / 255.0;
    let sunlight = shadow_at(c, q.t);
    let lit = max(sunlight.x, max(sunlight.y, sunlight.z));
    // Of a pane; on water it hardly shows.
    var ao = 1.0;
    if (!liquid && (frame.flags & FLAG_AO) != 0u && (textureLoad(steps_in, c, 0).x >> 16u) == 0u) {
        let l = frame.levels[q.level];
        ao = face_ao(q.level, id_face(textureLoad(id_in, c, 0).x), l.cam_local + q.d * (q.t / l.voxel_size));
    }
    let fres = q.fres;

    // Off the surface.
    var refl = vec3<f32>(0.0);
    if (fres > 0.0) {
        var r = reflect(q.d, q.nw);
        if (liquid && q.n.y > 0.5) {
            r = normalize(vec3<f32>(r.x, max(r.y, 0.02), r.z));
        }
        if (CLEAR_REFLECT) {
            let rs = look(q.d * q.t + q.n * (0.25 * q.vs), r, q.t, MISS_T, q.level, false, rnd);
            refl = light_up(rs, r, vec4<f32>(1.0, 1.0, 1.0, 0.0)) * rs.through + rs.body * medium_light(max(frame.sun.y, 0.0), 1.0);
        } else {
            // A pane indoors has less sky to mirror.
            refl = sky(r) * select(ao * 0.6, 1.0, liquid);
        }
    }
    let ndl = max(dot(q.n, frame.sun), 0.0);
    let body_light = select(light.sun_colour * (ndl * lit) + light.ambient_sky * ao, medium_light(ndl * lit, ao), liquid);
    let h = normalize(frame.sun - q.d);
    let gloss = select(exp2(11.0 * (1.0 - rough) + 1.0), 800.0, liquid);
    let glint = pow(max(dot(q.nw, h), 0.0), gloss) * (gloss + 8.0) / 25.0 * lit * select(ndl, 1.0, liquid);
    let emission = f32((packed >> 8u) & 255u) / 255.0;
    var surface = refl * fres + light.sun_colour * (glint * fres);
    surface += (1.0 - fres) * (seen.body * body_light + m.xyz * (emission * GLOW_SCALE * light.glow));

    // What lies behind is fogged over its whole distance already: the fog in
    // front of the surface hides only the surface's own share.
    let share = (1.0 - fres) * seen.through;
    let fog = fog_amount(q.t, q.d);
    var col = surface * (1.0 - fog.x) + fog_colour(q.d, fog.y) * (fog.x * (vec3<f32>(1.0) - share));
    if (any(share > vec3<f32>(0.0))) {
        var behind = light_up(seen, q.dir, sun);
// PEOPLE {
        let figure = textureLoad(figures_in, c, 0);
        if (figure.w > 0.0 && !seen.hit) {
            behind = figure.xyz;
        }
// PEOPLE }
        col += behind * share;
    }
    if (medium[6] != 0u) {
        col = under(col, q.d, q.t, textureLoad(steps_in, c, 0).x);
    }
    textureStore(colour_out, c, vec4<f32>(col, min(q.t, 65504.0)));
}

@compute @workgroup_size(16, 16, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    // No early return: every thread has to meet the barriers.
    // Workgroup memory starts unset here (passes.rs), which saves clearing
    // it all.
    if (li == 0u) {
        atomicStore(&ray_count, 0u);
    }
    var pane: Pane;
    var seen: Look;
    let on = pane_at(gid.xy, &pane);
    let rnd = gi_rand3(gid.x, gid.y, 53u);
    var key = 0u;
    if (on) {
        let m = mat_table[pane.material].base;
        if (mat_clear(bitcast<u32>(m.w)) > 0.0) {
            var end = MISS_T;
// PEOPLE {
            let figure = textureLoad(figures_in, vec2<i32>(gid.xy), 0);
            if (figure.w > 0.0) {
                end = figure.w - pane.t;
                // Figures are drawn as if water did not bend light: as deep
                // along the bent ray, so that feet stay on the bed.
                if (any(pane.dir != pane.d)) {
                    end *= abs(pane.d.y) / max(abs(pane.dir.y), 0.01);
                }
            }
// PEOPLE }
            seen = look(pane.d * pane.t, pane.dir, pane.t, end, pane.level, true, rnd);
            if (seen.hit && dot(seen.face, frame.sun) > 0.0 && (frame.flags & FLAG_SHADOWS) != 0u) {
                ask_at[li] = vec4<f32>(seen.p + seen.face * (0.5 * seen.vs), 0.0);
                key = (pack4x8snorm(vec4<f32>(seen.face, 0.0)) & 0xffffffu) | ((seen.level + 1u) << 24u);
            }
        } else {
            seen.body = m.xyz;
        }
    }
    ask_key[li] = key;
    workgroupBarrier();
    // The pixel of this 2x2 block that asks this frame.
    let turn = vec2<u32>(frame.frame_index & 1u, (frame.frame_index >> 1u) & 1u);
    let lead = (li & ~(GROUP + 1u)) + turn.x + GROUP * turn.y;
    var source = li;
    if (key != 0u) {
        if (ask_key[lead] == key) {
            let off = ask_at[lead].xyz - ask_at[li].xyz;
            if (abs(dot(off, seen.face)) < 0.1 * seen.vs && dot(off, off) < 4.0 * seen.vs * seen.vs) {
                source = lead;
            }
        }
        if (source == li) {
            rays[atomicAdd(&ray_count, 1u)] = li;
        }
    }
    workgroupBarrier();
    if (li < atomicLoad(&ray_count)) {
        let i = rays[li];
        answers[i] = sun_at(ask_at[i].xyz, (ask_key[i] >> 24u) - 1u);
    }
    workgroupBarrier();
    if (on) {
        // A face turned away from the sun gets none.
        var sun = vec4<f32>(vec3<f32>(select(1.0, 0.0, (frame.flags & FLAG_SHADOWS) != 0u)), 0.0);
        if (key != 0u) {
            sun = answers[source];
        }
        finish(gid.xy, pane, seen, sun, rnd);
    }
}
