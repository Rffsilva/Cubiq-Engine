// Draws strands as ribbons of three triangles (five corners), coloured per
// corner, into the shaded picture. A full-screen triangle first writes the
// traced distances into the depth buffer, so strands behind voxels vanish.

@group(1) @binding(0) var<uniform> light: Light;
@group(1) @binding(1) var<uniform> sp: StrandParams;
@group(1) @binding(2) var<storage, read> strand_mats: array<StrandMat>;
@group(1) @binding(3) var<storage, read> tufts: array<Tuft>;
@group(1) @binding(4) var<storage, read> strands: array<u32>;
@group(1) @binding(5) var<storage, read> strand_ctl: array<u32>;

// Nearest depth, metres (reversed depth: near / z).
const NEAR: f32 = 0.02;

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec3<f32>,
    @location(1) rel: vec3<f32>,
}

struct FOut {
    @location(0) colour: vec4<f32>,
    @location(1) t: f32,
}

fn to_clip(rel: vec3<f32>) -> vec4<f32> {
    let z = dot(rel, frame.forward);
    let x = dot(rel, frame.right) / dot(frame.right, frame.right);
    let y = dot(rel, frame.up) / dot(frame.up, frame.up);
    // Rays go through pixel centres plus the jitter: shift the other way.
    let j = frame.jitter * 2.0 / vec2<f32>(f32(frame.width), f32(frame.height));
    return vec4<f32>(x - j.x * z, y + j.y * z, NEAR, z);
}

fn turned(obj: u32, d: vec3<f32>) -> vec3<f32> {
    if (obj == 0u) {
        return d;
    }
    let b = obj_meta[3u] + (obj - 1u) * 16u;
    return normalize(obj_row(b).xyz) * d.x + normalize(obj_row(b + 4u).xyz) * d.y + normalize(obj_row(b + 8u).xyz) * d.z;
}

@vertex
fn vs_strand(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    var out: VOut;
    let s = strands[ii];
    if (s == 0xffffffffu) {
        out.clip = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let tuft = tufts[s & 0x3ffffffu];
    let k = s >> 26u;
    let material = tuft.what & 0xfffu;
    let m = strand_mats[material];
    let r = strand_rand(tuft.seed, k);
    let r2 = strand_rand(tuft.seed, k + 64u);
    let dist = length(tuft.pos);
    var vs = frame.levels[0].voxel_size;
    if (tuft.obj != 0u) {
        vs = obj_voxel_size(tuft.obj - 1u);
    }
    let n = normalize(unpack4x8snorm(tuft.normal).xyz);

    // A place on one of the voxel's open faces.
    let open = (tuft.what >> 16u) & 63u;
    let faces = countOneBits(open);
    var pick = min(u32(r2.w * f32(faces)), faces - 1u);
    var bits = open;
    while (pick > 0u) {
        bits &= bits - 1u;
        pick -= 1u;
    }
    let face = firstTrailingBit(bits);
    let fnormal = face_normal(face);
    let fnormal_world = turned(tuft.obj, fnormal);
    let u_axis = vec3<f32>(fnormal.y + fnormal.z, fnormal.x, 0.0);
    let v_axis = cross(fnormal, u_axis);
    let on_face = fnormal * 0.48 + u_axis * (r.x - 0.5) + v_axis * (r.y - 0.5);
    let root = tuft.pos + turned(tuft.obj, on_face) * vs;

    // The last strand of a voxel grows in as its count passes it.
    let scale = bitcast<f32>(strand_ctl[3]);
    let want = min(strand_count(m, vs, dist, scale) * f32(faces), STRANDS_MAX);
    let luck = strand_rand(tuft.seed, 77u).x;
    let grow = clamp((want - luck - f32(k)) * 2.0, 0.0, 1.0);
    let widen = strand_widen(m, dist, scale);
    let len = m.length * select(1.0, min(widen, 2.0), m.kind == KIND_LEAVES) * (0.65 + 0.7 * r.z) * grow * strand_fade(dist, sp.range);
    let width = m.width * widen * (0.75 + 0.5 * r2.x);

    // Which way it stands.
    let ang = r.w * 6.2831853;
    let round = vec3<f32>(cos(ang), 0.0, sin(ang));
    let up = vec3<f32>(0.0, 1.0, 0.0);
    var dir: vec3<f32>;
    var push = tuft.push;
    let flutter = sin(frame.time * (5.0 + 4.0 * r2.y) + r2.z * 6.2831853) * sp.wind;
    if (m.kind == KIND_GRASS) {
        dir = normalize(up + round * (0.15 + 0.55 * r2.y));
        push = push * (0.4 + 1.6 * m.bend) + round * (0.7 * m.bend * r2.z) - up * (0.5 * m.bend * r2.z) + round * (flutter * 0.04);
    } else if (m.kind == KIND_LEAVES) {
        let spread = normalize(vec3<f32>(r2.x, r2.y, r2.z) * 2.0 - 1.0 + vec3<f32>(1e-3));
        dir = normalize(n * 0.55 + spread + up * 0.1);
        push = push * (0.3 + m.bend) - up * (0.4 * m.bend) + spread.zxy * (flutter * 0.18);
    } else {
        // Fur lies down the body, with the grain of gravity.
        let down = -up - n * dot(-up, n);
        let spread = vec3<f32>(r2.x, r2.y, r2.z) - 0.5;
        dir = normalize(n + down * (1.1 * m.bend) + spread * 0.5);
        push = push * (0.25 + 0.6 * m.bend) + (down * 0.8 - up * 0.3) * m.bend + spread * (0.15 * flutter);
    }

    // Three rows: root, middle, tip.
    let row = vi / 2u;
    let v = f32(row) * 0.5;
    let bent = normalize(dir + push * v);
    let bent_to = normalize(dir + push * min(v + 0.25, 1.0));
    let p = root + bent * (len * v);
    let view = normalize(p);
    let along = normalize(mix(bent, bent_to, 0.7));
    var side = cross(along, view);
    side = side / max(length(side), 1e-3);
    var shape = array<f32, 3>(1.0, 0.8, 0.0)[row];
    var nl = n;
    if (m.kind == KIND_LEAVES) {
        shape = array<f32, 3>(0.25, 1.0, 0.0)[row];
        let flat_n = normalize(cross(along, normalize(round + vec3<f32>(0.01, 0.6 * r2.x, 0.0))));
        let own = normalize(cross(flat_n, along));
        // Turned leaves, but never quite edge-on.
        side = normalize(mix(own * sign(dot(own, side) + 1e-4), side, 0.35));
        nl = normalize(n + flat_n * (0.8 * sign(dot(flat_n, n) + 1e-4)));
    } else if (m.kind == KIND_GRASS) {
        nl = normalize(n + round * 0.35);
    }
    let rel = p + side * (width * 0.5 * shape * select(-1.0, 1.0, (vi & 1u) == 1u));

    // Colour: the voxel's own, darker at the root, the tip colour on top.
    let g = mat_table[material].base;
    let packed = bitcast<u32>(g.w);
    let speck = f32(packed >> 24u) / 255.0;
    let variation = f32((tuft.what >> 12u) & 15u) / 15.0;
    let base = g.xyz * (1.0 - 0.5 * speck + speck * variation);
    // Patches a few metres wide, so a meadow is not one flat colour.
    let w = tuft.pos.xz + light.water_origin;
    let patch_tint = 1.0 + 0.10 * sin(dot(w, vec2<f32>(0.7977, 0.4909))) * sin(dot(w, vec2<f32>(-0.4295, 0.9204)) + 1.3);
    // Towards the end of the range strands take the look of the bare voxels
    // they give way to, so that no line shows where they stop.
    let far = smoothstep(0.3 * sp.range, 0.95 * sp.range, dist);
    var albedo = mix(base, m.tip, v * v * 0.8) * (0.82 + 0.36 * r2.w) * patch_tint;
    if (m.kind == KIND_GRASS && r2.w > 0.94) {
        // A dry blade here and there.
        albedo = mix(albedo, vec3<f32>(1.5, 1.05, 0.5) * dot(albedo, vec3<f32>(0.33)), 0.55 * v);
    }
    albedo = mix(albedo, base, far);
    // Light: sun on the surface the strand stands on, some through it.
    let l = frame.sun;
    let wrap = select(0.25, 0.4, m.kind == KIND_FUR);
    let ndl = mix(max((dot(nl, l) + wrap) / (1.0 + wrap), 0.0), max(dot(fnormal_world, l), 0.0), far);
    let through = pow(max(dot(view, l), 0.0), 3.0) * select(0.9, 0.35, m.kind == KIND_FUR) * (1.0 - far);
    // Light sinks in between strands: dark roots, bright tips.
    let deep = mix(select(mix(0.45, 1.2, v), mix(0.75, 1.1, v), m.kind == KIND_LEAVES), 1.0, far);
    let direct = light.sun_colour * (tuft.lit * (ndl + through * (0.3 + 0.7 * v)));
    var col = albedo * (direct + unpack_history_rgb(tuft.ambient) + lamp_light(p, nl)) * deep;
    // A soft shine along the strand.
    let h = normalize(l - view);
    let th = dot(along, h);
    let shine = pow(max(1.0 - th * th, 0.0), 24.0) * (1.0 - f32(packed & 255u) / 255.0) * 0.35 * (1.0 - far);
    col += light.sun_colour * (tuft.lit * shine * v * max(dot(n, l) + 0.3, 0.0));
    // The soft shadow under smooth figures' feet (light.contact).
    col *= 1.0 - 0.7 * contact_shade(tuft.pos.xyz, vec3<f32>(0.0, 1.0, 0.0));
    col += albedo * (f32((packed >> 8u) & 255u) / 255.0 * GLOW_SCALE * light.glow);
    let fog = fog_amount(dist, view);
    col = mix(col, fog_colour(view, fog.y), fog.x);

    out.clip = to_clip(rel);
    out.colour = col;
    out.rel = rel;
    return out;
}

@fragment
fn fs_strand(in: VOut) -> FOut {
    let t = length(in.rel);
    return FOut(vec4<f32>(in.colour, min(t, 65504.0)), t);
}
