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

// What a ray saw and what is left of its light.
struct Seen {
    col: vec3<f32>,
    // Share of that light that gets through the media in between.
    through: vec3<f32>,
    // Colour the media add themselves, times the light on them.
    body: vec3<f32>,
}

// The world and the moving objects from o (metres from the camera) along
// dir, through anything see-through, lit. `dist`: distance from the camera
// to o; `full`: shadows, occlusion and bounced light too (reflections do
// without).
fn see(o: vec3<f32>, dir: vec3<f32>, dist: f32, level: u32, full: bool, r: vec3<f32>) -> Seen {
    let cone = frame.cone0 + frame.cone_slope * dist;
    clear_start();
    let oh = trace_objects(o, dir, MISS_T, false);
    let obj_panes = cl_through.y < 1.0;
    let h = trace(o, dir, 0.0, oh.t, level, ray_params(cone));
    let t = select(oh.t, h.t, h.hit);
    if (obj_panes) {
        // Only the panes in front of what was hit.
        _ = trace_objects(o, dir, t, false);
    }
    var s: Seen;
    s.through = cl_through;
    s.body = cl_body;
    if (!h.hit && !oh.hit) {
        s.col = sky(dir) + haze(dir) * (1.0 - smoothstep(0.0, 0.4, abs(dir.y)));
        return s;
    }
    let p = o + dir * t;
    var n: vec3<f32>;
    var vs: f32;
    var mat: u32;
    var lvl = 0u;
    var ao = 1.0;
    var variation: u32;
    if (h.hit) {
        let l = frame.levels[h.level];
        n = face_normal(h.face);
        vs = l.voxel_size;
        mat = h.material;
        lvl = h.level;
        let v = h.voxel + l.box_min * CHUNK_VOXELS;
        variation = hash3(v.x, v.y, v.z, 17u) & 15u;
        if (full && (frame.flags & FLAG_AO) != 0u) {
            ao = face_ao(h, l.cam_local + p / vs);
        }
    } else {
        n = obj_normal(oh.index, oh.face);
        vs = obj_voxel_size(oh.index);
        mat = oh.material;
        variation = hash3(oh.voxel.x, oh.voxel.y, oh.voxel.z, 31u + oh.index) & 15u;
    }
    let m = mat_table[mat];
    let packed = bitcast<u32>(m.w);
    let speckle = f32(packed >> 24u) / 255.0;
    let albedo = m.xyz * (1.0 - 0.5 * speckle + speckle * f32(variation) / 15.0);
    let emission = f32((packed >> 8u) & 255u) / 255.0;
    let ndl = max(dot(n, frame.sun), 0.0);
    var amb = light.ambient_sky * (0.65 + 0.35 * n.y) + light.ambient_ground * (0.5 - 0.5 * n.y);
    var sun = vec3<f32>(ndl);
    if (full && ndl > 0.0 && (frame.flags & FLAG_SHADOWS) != 0u) {
        var sp = ray_params(cone + frame.cone_slope * t);
        sp.cone_slope = frame.cone_slope * 4.0;
        sp.max_steps = frame.shadow_steps;
        sp.bias = 0.5;
        let so = p + n * (0.5 * vs);
        let sh = trace(so, frame.sun, 0.0, 4000.0, lvl, sp);
        let wet = cl_wet;
        let soh = trace_objects(so, frame.sun, 4000.0, true);
        // Sunlight is tinted by glass and water it came through.
        sun = select(cl_through * ndl, vec3<f32>(0.0), sh.hit || soh.hit);
        if (wet) {
            amb *= cl_through;
            if (light.water_waves > 0.0) {
                let q = light.water_origin + p.xz;
                let fade = 1.0 / (1.0 + (dist + t) * frame.cone_slope * 12.0);
                sun *= mix(1.0, 0.55 + 1.1 * caustic(q, frame.time), min(light.water_waves * 0.7, 1.0) * fade);
            }
        }
    }
    if (full) {
// GI {
        if ((frame.flags & FLAG_GI) != 0u) {
            let g = gi_light_smooth(p - n * (0.5 * vs), n, length(p), r);
            amb = mix(amb, g.xyz, g.w);
        }
// GI }
    }
    s.col = albedo * (light.sun_colour * sun + amb * ao) + albedo * (emission * GLOW_SCALE * light.glow);
    let fog = fog_amount(dist + t, dir);
    s.col = mix(s.col, fog_colour(dir, fog.y), fog.x);
    return s;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= frame.width || gid.y >= frame.height || frame.debug_view != 0u) {
        return;
    }
    let c = vec2<i32>(gid.xy);
    let id = textureLoad(id_in, c, 0).x;
    let face = id_face(id);
    if (face >= 6u) {
        return;
    }
    let m = mat_table[id_material(id)];
    let packed = bitcast<u32>(m.w);
    if ((packed & MAT_SEE_THROUGH) == 0u) {
        return;
    }
    let liquid = (packed & MAT_LIQUID) != 0u;
    let clearness = mat_clear(packed);
    let size = vec2<f32>(f32(frame.width), f32(frame.height));
    let d = camera_dir(vec2<f32>(gid.xy) + 0.5 + frame.jitter, size);
    let t = textureLoad(depth_in, c, 0).x;
    let steps_obj = textureLoad(steps_in, c, 0).x;
    let obj = steps_obj >> 16u;
    let sunlight = shadow_at(c, t);
    let lit = max(sunlight.x, max(sunlight.y, sunlight.z));
    let ao = id_ao(id);
    var n = face_normal(face);
    let lvl = id_level(id);
    var vs = frame.levels[lvl].voxel_size;
    if (obj > 0u) {
        n = obj_normal(obj - 1u, face);
        vs = obj_voxel_size(obj - 1u);
    }
    let p = d * t;
    let rnd = gi_rand3(gid.x, gid.y, 53u);

    // Waves bend the normal of a liquid's top.
    var nw = n;
    if (liquid && n.y > 0.5 && light.water_waves > 0.0) {
        // They fade with distance before they shimmer under a pixel.
        let fade = 1.0 / (1.0 + t * frame.cone_slope * 4.0);
        let g = wave_slope(light.water_origin + p.xz, frame.time) * (light.water_waves * fade);
        nw = normalize(vec3<f32>(-g.x, 1.0, -g.y));
    }
    let cosv = clamp(dot(nw, -d), 0.0, 1.0);
    let rough = f32(packed & 255u) / 255.0;
    let f0 = select(0.04, 0.02, liquid);
    let shine = select(smoothstep(0.5, 0.0, rough), 1.0, liquid);
    let fres = (f0 + (1.0 - f0) * pow(1.0 - cosv, 5.0)) * shine;

    // Through the surface.
    var seen: Seen;
    seen.col = vec3<f32>(0.0);
    seen.through = vec3<f32>(0.0);
    seen.body = m.xyz;
    if (clearness > 0.0) {
        var dir = d;
        if (liquid && n.y > 0.5 && dot(nw, d) < -0.02) {
            dir = refract(d, nw, 1.0 / IOR_WATER);
        }
        seen = see(p, dir, t, lvl, true, rnd);
    }

    // Off the surface.
    var refl = vec3<f32>(0.0);
    if (fres > 0.0) {
        var r = reflect(d, nw);
        if (liquid && n.y > 0.5) {
            r = normalize(vec3<f32>(r.x, max(r.y, 0.02), r.z));
        }
        if (CLEAR_REFLECT) {
            let rs = see(p + n * (0.25 * vs), r, t, lvl, false, rnd);
            refl = rs.col * rs.through + rs.body * medium_light(max(frame.sun.y, 0.0), 1.0);
        } else {
            // A pane indoors has less sky to mirror.
            refl = sky(r) * select(ao * 0.6, 1.0, liquid);
        }
    }
    let ndl = max(dot(n, frame.sun), 0.0);
    let body_light = select(light.sun_colour * (ndl * lit) + light.ambient_sky * ao, medium_light(ndl * lit, ao), liquid);
    let h = normalize(frame.sun - d);
    let gloss = select(exp2(11.0 * (1.0 - rough) + 1.0), 800.0, liquid);
    let glint = pow(max(dot(nw, h), 0.0), gloss) * (gloss + 8.0) / 25.0 * lit * select(ndl, 1.0, liquid);
    let emission = f32((packed >> 8u) & 255u) / 255.0;
    var surface = refl * fres + light.sun_colour * (glint * fres);
    surface += (1.0 - fres) * (seen.body * body_light + m.xyz * (emission * GLOW_SCALE * light.glow));

    // What lies behind is fogged over its whole distance already: the fog in
    // front of the surface hides only the surface's own share.
    let share = (1.0 - fres) * seen.through;
    let fog = fog_amount(t, d);
    var col = seen.col * share + surface * (1.0 - fog.x) + fog_colour(d, fog.y) * (fog.x * (vec3<f32>(1.0) - share));
    if (medium[6] != 0u) {
        col = under(col, d, t, steps_obj);
    }
    textureStore(colour_out, c, vec4<f32>(col, min(t, 65504.0)));
}
