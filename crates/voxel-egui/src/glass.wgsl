// Shapes of game screens (crate voxel-glass): one square per shape, all of
// it worked out per pixel. The arithmetic is that of voxel-glass
// src/paint.rs, so pictures drawn without a GPU look the same: change both.

struct Prim {
    at: vec4<f32>,
    form: vec4<f32>,
    soft: vec4<f32>,
    part: vec4<f32>,
    clip: vec4<f32>,
    fill: array<vec4<f32>, 3>,
    run: vec4<f32>,
    line: array<vec4<f32>, 2>,
    edge: vec4<f32>,
    inner: vec4<f32>,
    pattern: vec4<f32>,
    more: vec4<f32>,
};

struct Locals {
    // Of the target, pixels; where the screen's corner is in it.
    size: vec2<f32>,
    origin: vec2<f32>,
    srgb_target: u32,
    // The world behind can be read (frosted panels).
    behind: u32,
    _pad: vec2<u32>,
};

@group(0) @binding(0) var<uniform> locals: Locals;
@group(0) @binding(1) var<storage, read> prims: array<Prim>;
@group(0) @binding(2) var letters: texture_2d<f32>;
@group(0) @binding(3) var pictures: texture_2d<f32>;
@group(0) @binding(4) var world: texture_2d<f32>;
@group(0) @binding(5) var samp: sampler;

const TAU: f32 = 6.2831855;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VOut {
    let p = prims[i];
    let shape = u32(p.form.z) & 15u;
    var far = p.soft.x + max(p.soft.y, 0.0) + p.soft.z + 1.5;
    if shape == 6u || shape == 7u {
        far = 0.5;
    }
    let hw = p.at.z + far + abs(p.form.y) * p.at.w;
    let hh = p.at.w + far;
    let s = abs(sin(p.form.x));
    let c = abs(cos(p.form.x));
    let w = hw * c + hh * s;
    let h = hw * s + hh * c;
    let lo = max(p.at.xy - vec2<f32>(w, h), p.clip.xy);
    let hi = min(p.at.xy + vec2<f32>(w, h), p.clip.zw);
    var o: VOut;
    o.i = i;
    if any(hi <= lo) {
        o.pos = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        return o;
    }
    let k = vec2<f32>(f32(v & 1u), f32(v >> 1u));
    // Whole pixels, as the pictures without a GPU have them.
    let at = mix(floor(lo), ceil(hi), k) + locals.origin;
    o.pos = vec4<f32>(2.0 * at.x / locals.size.x - 1.0, 1.0 - 2.0 * at.y / locals.size.y, 0.0, 1.0);
    return o;
}

fn hash(x: f32, y: f32) -> f32 {
    var a = fract(x * 0.1031);
    var b = fract(y * 0.1031);
    var c = fract(x * 0.1031);
    let d = a * (b + 33.33) + b * (c + 33.33) + c * (a + 33.33);
    a += d;
    b += d;
    c += d;
    return fract((a + b) * c);
}

fn noise(x: f32, y: f32) -> f32 {
    let i = floor(vec2<f32>(x, y));
    let f = vec2<f32>(x, y) - i;
    let s = f * f * (3.0 - 2.0 * f);
    let a = mix(hash(i.x, i.y), hash(i.x + 1.0, i.y), s.x);
    let b = mix(hash(i.x, i.y + 1.0), hash(i.x + 1.0, i.y + 1.0), s.x);
    return mix(a, b, s.y);
}

fn fbm(x: f32, y: f32) -> f32 {
    return noise(x, y) * 0.5 + noise(x * 2.03 + 17.0, y * 2.03 + 5.0) * 0.3 + noise(x * 4.1 + 3.0, y * 4.1 + 31.0) * 0.2;
}

fn dots(x: f32, y: f32, s: f32) -> f32 {
    return length((fract(vec2<f32>(x, y) / s) - 0.5) * s);
}

fn pattern(kind: u32, x: f32, y: f32, size: f32, t: f32, w: f32, time: f32) -> f32 {
    let s = max(size, 1.0);
    switch kind {
        case 1u: { return saturate(abs(fract((x + y) / s) - 0.5) * s - s * 0.25 + 0.5); }
        case 2u: { return saturate(s * 0.18 - dots(x, y, s) + 0.5); }
        case 3u: { return saturate(1.0 - min(fract(x / s) * s, fract(y / s) * s)); }
        case 4u: { return saturate(abs(fract(y / s) - 0.5) * s - s * 0.25 + 0.5); }
        case 5u: { return hash(floor(x), floor(y)); }
        case 6u: {
            let h = vec2<f32>(1.0, 1.7320508);
            let q = vec2<f32>(x, y) / s;
            let a = (fract(q / h) - 0.5) * h;
            let b = (fract(q / h + 0.5) - 0.5) * h;
            let g = abs(select(b, a, dot(a, a) < dot(b, b)));
            let d = max(g.x, g.x * 0.5 + g.y * 0.8660254);
            return saturate((d - 0.5) * s + 1.5);
        }
        case 7u: { return saturate((fbm(x / s, y / s) - 0.45) * 3.0) * 0.7 + 0.3 * noise(x / 1.7, y / 1.7); }
        case 8u: { return saturate(s * 0.72 * t - dots((x + y) * 0.707, (x - y) * 0.707, s) + 0.5); }
        case 9u: {
            let at = (fract(time / s) * 3.0 - 0.5) * w * 2.0 - w;
            let k = saturate(1.0 - abs(x + y * 0.5 - at) / max(w * 0.22, 1.0));
            return k * k;
        }
        case 10u: { return saturate((fbm(x / (s * 9.0), y / s * 1.6) - 0.42) * 4.0); }
        case 11u: {
            let k = floor(x / s) + floor(y / s);
            return select(0.0, 1.0, floor(k * 0.5) * 2.0 == k);
        }
        case 12u: { return saturate(abs(fract(atan2(y, x) / TAU * s) - 0.5) * 6.0 - 1.0); }
        default: { return 0.0; }
    }
}

fn letter(u: f32, v: f32) -> f32 {
    return textureSampleLevel(letters, samp, vec2<f32>(u, v) / vec2<f32>(textureDimensions(letters)), 0.0).r;
}

fn distance_to(p: Prim, q: vec2<f32>) -> f32 {
    let hw = p.at.z;
    let hh = p.at.w;
    let bits = u32(p.form.z);
    var corner = 1u;
    if q.y < 0.0 { corner = select(2u, 1u, q.x < 0.0); } else { corner = select(4u, 8u, q.x < 0.0); }
    var r = select(0.0, p.form.w, ((bits >> 4u) & corner) != 0u);
    let a = abs(q);
    switch bits & 15u {
        case 3u: {
            let k = length(a / max(vec2<f32>(hw, hh), vec2<f32>(0.01)));
            let g = length(a / max(vec2<f32>(hw * hw, hh * hh), vec2<f32>(0.01)));
            if g < 1e-6 { return -min(hw, hh); }
            return k * (k - 1.0) / g;
        }
        case 4u: {
            let l = length(q);
            let wide = p.part.z * 0.5;
            let ring = abs(l - (hw - wide)) - wide;
            let h = p.part.y * 0.5;
            if h > 3.1415 { return ring; }
            let s = sin(p.part.x + h);
            let c = cos(p.part.x + h);
            let along = q.x * c + q.y * s;
            let my = q.x * s - q.y * c;
            var d = max(ring, abs(along) * cos(h) - my * sin(h));
            if p.part.w > 1.5 {
                let ang = atan2(along, my) + h;
                let step = p.part.y / p.part.w;
                let k = abs(fract(ang / step) - 0.5) * step * l;
                d = max(d, k - step * l * 0.5 + wide * 0.22);
            }
            return d;
        }
        case 5u: {
            let e = min(max(p.form.w, 1.0), hw);
            let n = length(vec2<f32>(hh, e));
            return max(a.y - hh, (a.x - hw) * hh / n + a.y * e / n);
        }
        case 8u: {
            let n = max(length(vec2<f32>(hw, hh)), 0.01);
            return (a.x * hh + a.y * hw - hw * hh) / n;
        }
        case 6u: {
            if a.x > hw || a.y > hh { return 1e6; }
            let uv = p.part.xy + (q / p.at.zw * 0.5 + 0.5) * (p.part.zw - p.part.xy);
            return (0.5 - letter(uv.x, uv.y)) * 2.0 * p.more.z;
        }
        case 1u: {
            let b = max(a.x - hw, a.y - hh);
            return max(b, (a.x - hw + a.y - hh + r) * 0.70710677);
        }
        case 2u: {
            let b = max(a.x - hw, a.y - hh);
            if r > 0.0 { return max(b, r - length(a - p.at.zw)); }
            return b;
        }
        default: {
            r = min(r, min(hw, hh));
            let e = a - p.at.zw + r;
            return length(max(e, vec2<f32>(0.0))) + min(max(e.x, e.y), 0.0) - r;
        }
    }
}

fn linear_from_gamma(s: vec3<f32>) -> vec3<f32> {
    let lo = s / 12.92;
    let hi = pow((s + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, s < vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
    let p = prims[in.i];
    let at = in.pos.xy - locals.origin;
    let s = sin(p.form.x);
    let c = cos(p.form.x);
    let e = at - p.at.xy;
    var q = vec2<f32>(e.x * c + e.y * s, e.y * c - e.x * s);
    q.x += p.form.y * q.y;
    let hw = p.at.z;
    let hh = p.at.w;
    let shape = u32(p.form.z) & 15u;
    var d = distance_to(p, q) - p.soft.y;
    if p.soft.z > 0.0 {
        let k = max(p.soft.z * 2.2, 3.0);
        d += (fbm(q.x / k + p.soft.w, q.y / k + p.soft.w * 1.7) - 0.3) * p.soft.z * 2.0;
    }
    if shape < 4u || shape == 5u || shape == 8u {
        d = max(max(d, p.part.x - q.x), q.x - p.part.y);
        if p.part.z > 1.5 {
            let step = (hw * 2.0 + p.part.w) / p.part.z;
            let k = fract((q.x + hw) / step) * step;
            d = max(max(d, k - (step - p.part.w)), -k);
        }
    }
    let lean = 1.0 / sqrt(1.0 + p.form.y * p.form.y);
    var cover = saturate(0.5 - d * lean);
    if p.soft.x > 0.0 {
        let k = saturate(1.0 - max(d, 0.0) / p.soft.x);
        cover = k * k;
        if shape == 4u { cover *= saturate(1.5 - (d - p.soft.x)); }
    }
    if cover <= 0.0 { discard; }
    var t = saturate(q.x * p.run.x + q.y * p.run.y + p.run.z);
    if p.run.w < 0.0 {
        t = saturate(length(q / max(p.at.zw, vec2<f32>(0.01))) * 0.8);
    }
    let m = clamp(abs(p.run.w), 0.001, 0.999);
    var col = mix(p.fill[1], p.fill[2], (t - m) / (1.0 - m));
    if t < m { col = mix(p.fill[0], p.fill[1], t / m); }
    let down = saturate(q.y / max(hh * 2.0, 0.01) + 0.5);
    if shape == 7u {
        let uv = p.part.xy + vec2<f32>(q.x / hw * 0.5 + 0.5, down) * (p.part.zw - p.part.xy);
        // Half a pixel inside, so that neighbours do not shine in.
        let near = clamp(uv, p.part.xy + 0.5, p.part.zw - 0.5);
        col *= textureSampleLevel(pictures, samp, near / vec2<f32>(textureDimensions(pictures)), 0.0);
    }
    let kind = u32(p.edge.z);
    if kind > 0u {
        let k = pattern(kind, q.x, q.y, p.edge.w, down, hw, p.more.w) * p.pattern.a;
        let a = k + col.a * (1.0 - k);
        if a > 0.0 {
            let empty = col.a <= 0.0;
            let w = select(k / a, 1.0, empty);
            col = vec4<f32>(mix(col.rgb, p.pattern.rgb, w), select(max(a, col.a), k, empty));
        }
    }
    if p.edge.y > 0.0 {
        let i = saturate(1.0 + d / p.edge.y);
        let k = i * i * p.inner.a;
        let a = k + col.a * (1.0 - k);
        if a > 0.0 {
            col = vec4<f32>((p.inner.rgb * k + col.rgb * col.a * (1.0 - k)) / a, a);
        }
    }
    if p.more.y > 0.0 && locals.behind == 1u {
        let b = textureSampleLevel(world, samp, in.pos.xy / locals.size, 0.0).rgb;
        let k = p.more.y * (1.0 - col.a);
        let a = col.a + k;
        if a > 0.0 {
            col = vec4<f32>((col.rgb * col.a + b * k) / a, a);
        }
    }
    var out = vec4<f32>(col.rgb * col.a, col.a);
    if p.edge.x > 0.0 {
        let w = p.edge.x * 0.5;
        let l = mix(p.line[0], p.line[1], down);
        let k = saturate(0.5 - (abs(d + w) - w) * lean) * l.a;
        out = vec4<f32>(l.rgb * k, k) + out * (1.0 - k);
    }
    out *= cover * p.more.x;
    if locals.srgb_target == 1u && out.a > 0.0 {
        return vec4<f32>(linear_from_gamma(out.rgb / out.a) * out.a, out.a);
    }
    return out;
}

// The world made small and soft, for frosted panels.
@group(0) @binding(0) var from_tex: texture_2d<f32>;
@group(0) @binding(1) var from_samp: sampler;

struct Full {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) v: u32) -> Full {
    let k = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
    var o: Full;
    o.uv = k;
    o.pos = vec4<f32>(k.x * 2.0 - 1.0, 1.0 - k.y * 2.0, 0.0, 1.0);
    return o;
}

@fragment
fn fs_soft(i: Full) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(from_tex));
    var c = vec3<f32>(0.0);
    for (var y = -1.5; y < 2.0; y += 1.0) {
        for (var x = -1.5; x < 2.0; x += 1.0) {
            c += textureSampleLevel(from_tex, from_samp, i.uv + vec2<f32>(x, y) * px * 1.33, 0.0).rgb;
        }
    }
    return vec4<f32>(c / 16.0, 1.0);
}
