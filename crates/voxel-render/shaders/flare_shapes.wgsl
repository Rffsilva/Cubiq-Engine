// The sixteen drawings (voxel-flare's `Shape`). In all of them p runs from
// -1 to 1 both ways, s is a small number that differs per seed, and the
// answer's d is how far inside the outline a pixel lies.

fn sq(x: f32) -> f32 {
    return x * x;
}

fn or_usual(x: f32, usual: f32) -> f32 {
    return select(usual, x, x > 0.0);
}

// Pixels per unit of p, for shapes that know their own slopes.
fn px_of(p: vec2<f32>) -> f32 {
    let g = max(length(dpdx(p)), length(dpdy(p)));
    return 1.0 / max(g, 1.0e-6);
}

fn draw_glow(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let r = length(p);
    let g = sq(max(1.0 - r * r, 0.0));
    let c = mix(mix(q.edge, q.body, smoothstep(0.0, 0.45, g)), q.core, smoothstep(0.45, 1.0, g));
    let left = left_over(noise2(p * cells_of(q, 3.0) + s), q.eaten);
    return Ink(c, 1.0, g * smoothstep(0.0, 0.12, left));
}

fn draw_disc(q: Quad, p0: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 3.0);
    let p = roughen(q, p0, s, cells * 0.7, 0.5);
    let d = 0.95 - length(p);
    let left = left_over(noise2(p0 * cells + s + 7.0) * 0.75 + length(p0) * 0.25, q.eaten);
    return Ink(bands(q, d, 0.14, 0.42), min(d, left * 0.6), 1.0);
}

fn draw_ring(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 6.0);
    let r = length(p);
    let way = p / max(r, 1.0e-4);
    // A hard outer rim; the inside runs out in brush strokes of uneven length.
    let slow = noise2(way * cells * 0.35 + s);
    let quick = noise2(way * cells * 1.6 + s + 50.0 + r * 0.7);
    let outer = 0.96 - q.rough * 0.22 * slow - q.rough * 0.05 * quick;
    let w = or_usual(q.width, 0.2) * outer;
    let thick = w * mix(1.0, 0.25 + 1.0 * slow, 0.4 + 0.6 * q.rough);
    let inner = outer - thick - w * (quick - 0.35) * (0.35 + q.rough * 0.6);
    let across = (r - inner) / max(outer - inner, 1.0e-3);
    let left = left_over(noise2(way * cells * 0.6 + vec2<f32>(s + 9.0, r * 2.0)) * 0.8 + 0.2 * across, q.eaten);
    let thin = 1.0 - 0.5 * q.eaten;
    let d = min(min(outer - r, r - mix(outer, inner, thin)), left * w * 1.4);
    return Ink(bands(q, across + (quick - 0.5) * 0.3, 0.36, 0.72), d, 1.0);
}

// Three nearest spikes of a star; all stars of one seed share their angles,
// so the bands of colour are smaller stars inside the big one.
fn star(p: vec2<f32>, n: f32, width: f32, s: f32, r: f32, a: f32) -> f32 {
    let i = floor(a);
    var d = width * 0.9 + 0.06 - r;
    for (var k = -1; k <= 1; k++) {
        let id = i + f32(k);
        let m = id - floor(id / n) * n;
        let h = hash1(m * 3.1 + s);
        let g = hash1(m * 5.3 + s + 19.0);
        // Every other spike is long; none is as long as its neighbour.
        let odd = m - floor(m * 0.5) * 2.0;
        let long = mix(0.62 + 0.36 * h, 0.3 + 0.28 * h, odd);
        let da = (a - (id + 0.5 + (g - 0.5) * 0.55)) / n * TAU;
        let x = r * cos(da);
        let y = r * abs(sin(da));
        let t = 1.0 - x / long;
        let base = width * mix(1.0, 0.7, odd) * (0.7 + 0.6 * g);
        d = max(d, select(-1.0, base * t * (0.35 + 0.65 * t) - y, t > 0.0 && x > 0.0));
    }
    return d;
}

fn draw_star(q: Quad, p0: vec2<f32>, s: f32) -> Ink {
    let p = roughen(q, p0, s, cells_of(q, 5.0), 0.22);
    let n = max(floor(or_usual(q.points, 11.0) + 0.5), 3.0);
    let w = or_usual(q.width, 0.28) * (1.0 - 0.55 * q.eaten);
    let r = length(p);
    let a = (atan2(p.y, p.x) / TAU + 0.5) * n;
    let big = star(p, n, w, s, r, a);
    let mid = star(p, n, w, s, r / 0.74, a);
    let hot = star(p, n, w, s, r / 0.5, a);
    var c = mix(q.edge, q.body, mix(aa(mid), smoothstep(-0.15, 0.1, mid), q.soft));
    c = mix(c, q.core, mix(aa(hot), smoothstep(-0.2, 0.15, hot), q.soft));
    // It goes from the middle out: the spikes fly on as slivers.
    let ragged = noise2(p0 / max(r, 1.0e-3) * 2.6 + s);
    let hole = r - 1.15 * q.eaten * (0.65 + 0.6 * ragged);
    return Ink(c, select(big, min(big, hole), q.eaten > 0.0), 1.0);
}

fn draw_flame(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let t = q.time;
    let v = uv.y;
    let cells = cells_of(q, 3.0);
    let tall = max(q.aspect, 1.0);
    var x = uv.x * 2.0 - 1.0;
    // The whole tongue sways, more towards its tip; then noise that rises
    // through it bends it into licks.
    let y = v * tall;
    x += sin(y * 3.1 - t * 5.3 + s) * 0.2 * v + sin(y * 6.7 - t * 9.1 + s * 1.7) * 0.07 * v;
    let rise = vec2<f32>(x * cells * 0.42, y * cells * 0.34 - t * 1.9);
    let n = noise2(rise + s) - 0.5;
    let m = noise2(rise * vec2<f32>(2.3, 1.5) + vec2<f32>(s + 31.0, -t * 0.8)) - 0.5;
    x += (n * 1.5 + m * 0.4 * (0.5 + q.rough)) * (0.15 + v) * (0.55 + 0.6 * q.rough);
    let w = 1.66 * sqrt(v + 0.004) * pow(max(1.0 - v * 0.98, 0.0), 0.95);
    var d = (w - abs(x)) * 0.62;
    // Cuts from the top that split the tip into tongues.
    d -= (0.5 + 1.1 * (noise(vec2<f32>(x * cells * 0.9 + s, y * cells * 0.3 - t * 2.4)) - 0.5)) * v * 0.42;
    let gone = left_over(noise2(rise * 1.7 + s + 11.0) * 0.72 + v * 0.28, q.eaten);
    d = min(d - 0.35 * q.eaten * (1.0 - v), select(1.0, gone * 0.5, q.eaten > 0.0));
    // Colours follow the outline and pool at the root.
    let h = d * 1.9 + 0.2 - v * 0.42;
    return Ink(bands(q, h, 0.2, 0.52), d, 1.0);
}

fn draw_smoke(q: Quad, p0: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let px = px_of(p0);
    let cells = cells_of(q, 4.0);
    let p = roughen(q, p0, s + q.time * 0.15, cells * 0.8, 0.3);
    let grain = noise2(p0 * cells * 1.1 + s + 5.0) - 0.5;
    var d = -1.0;
    var c = q.edge;
    // Round lobes, back ones first; each hides what is behind it and has
    // its own light and shade, as a cel painter does it.
    for (var i = 0; i < 9; i++) {
        let f = f32(i);
        let h = vec3<f32>(hash1(f * 7.7 + s), hash1(f * 3.9 + s + 23.0), hash1(f * 5.1 + s + 61.0));
        // The first ones make the crown on the lit side, the last the front.
        let a = f * 2.3999 + h.x * 0.8 + q.time * (h.y - 0.5) * 0.5;
        var at = vec2<f32>(cos(a), sin(a)) * (0.36 + 0.16 * h.y);
        var r = 0.3 + 0.14 * h.z;
        if (i == 8) {
            at = light * -0.12;
            r = 0.45;
        }
        // Lobes go one after the other, thinning into lit crescents.
        let e = clamp(q.eaten * 1.7 - 0.7 * h.x, 0.0, 1.0);
        r *= 1.0 - 0.35 * e;
        let to = p - at;
        var di = r - length(to);
        if (e > 0.0) {
            di = min(di, length(to + light * r * 0.62) - r * 1.62 * e);
        }
        let lit = dot(to / r, light) + grain * 0.5 + (length(to) / r - 0.6) * 0.25;
        var tone = mix(q.edge, q.body, clamp((lit + 0.22) * r * px + 0.5, 0.0, 1.0));
        tone = mix(tone, q.core, clamp((lit - 0.42) * r * px + 0.5, 0.0, 1.0));
        if (q.outline > 0.0) {
            // Thinner lines inside than round the whole.
            tone = mix(vec4<f32>(q.edge.rgb * 0.22, q.edge.a), tone, aa_px(di - q.outline * 0.55, px));
        }
        c = mix(c, tone, mix(aa_px(di, px), smoothstep(0.0, 0.3, di), q.soft));
        d = max(d, di);
    }
    return Ink(c, d, 1.0);
}

fn draw_streak(q: Quad, uv: vec2<f32>) -> Ink {
    // It shortens from the tail as it goes.
    let u = (uv.x - q.eaten) / max(1.0 - q.eaten, 1.0e-3);
    let y = abs(uv.y * 2.0 - 1.0);
    let head = clamp(1.6 / max(q.aspect, 1.0), 0.02, 0.45);
    let k = clamp(u, 0.0, 1.0);
    let w = 0.94 * pow(k, 1.15) * sqrt(max(1.0 - sq(max(k - 1.0 + head, 0.0) / head), 0.0));
    let d = select(-1.0, w - y, u > 0.0);
    return Ink(bands(q, d / max(w, 1.0e-3) * (0.25 + 0.75 * k), 0.2, 0.42), d, 1.0);
}

fn draw_slash(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let u = uv.x;
    let cells = cells_of(q, 5.0);
    // Behind the leading rim, shares of the breadth.
    let y = 1.0 - uv.y - 0.01;
    let nose = sqrt(max(1.0 - sq(max(u - 0.86, 0.0) / 0.14), 0.0));
    let w = or_usual(q.width, 1.0) * 0.98 * pow(max(u, 0.0), 0.7) * nose * (1.0 - 0.35 * q.eaten);
    let deep = y / max(w, 1.0e-3);
    // Bristles: long along the blow, narrow across it.
    let along = u * max(q.aspect, 1.0);
    let hair = noise(vec2<f32>(along * 0.55 + s, uv.y * cells * 3.4 + s)) * 0.62
        + noise(vec2<f32>(along * 1.1 + s + 13.0, uv.y * cells * 8.0 + s)) * 0.38;
    let old = 1.0 - u;
    // The tail and the inside break up; the rim holds longest.
    let hold = 0.42 * smoothstep(0.16, 0.0, deep) * (1.0 - q.eaten);
    let worn = old * old * 0.62 + deep * deep * (0.36 + 0.4 * q.rough) + q.eaten * 1.15 - 0.05 - hold;
    let d = min(min(y, w - y), (hair - worn) * 0.35);
    let h = 1.0 - deep + (hair - 0.5) * 0.55;
    return Ink(bands(q, h, 0.4, 0.86), d, 1.0);
}

fn draw_trail(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let u = uv.x;
    let y = uv.y * 2.0 - 1.0;
    let cells = cells_of(q, 4.0);
    let along = u * max(q.aspect, 1.0);
    let n = noise(vec2<f32>(along * cells * 0.18 - q.time * 1.2 + s, uv.y * cells * 0.7 + s));
    let w = 0.97 * pow(max(u, 0.0), 0.65) * (1.0 - q.rough * 0.55 * n);
    let left = left_over(noise2(vec2<f32>(along * cells * 0.25 + s, uv.y * cells + s)) * 0.7 + 0.3 * u, q.eaten);
    let d = min(w - abs(y), left * 0.8);
    let h = (1.0 - abs(y) / max(w, 1.0e-3)) * (0.35 + 0.65 * u);
    return Ink(bands(q, h, 0.2, 0.52), d, smoothstep(0.0, 0.3, u));
}

fn draw_beam(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 3.0);
    let y = uv.y * 2.0 - 1.0;
    // Half breadths along it.
    let x = uv.x * max(q.aspect, 0.1) * 2.0;
    let run = x - q.time * 9.0;
    let side = select(0.0, 40.0, y > 0.0);
    // Round ends, a rim that ripples forward, streaks that run inside.
    let e = min(x, max(q.aspect, 0.1) * 2.0 - x);
    let cap = sqrt(max(1.0 - sq(1.0 - clamp(e, 0.0, 1.0)), 0.0));
    let ripple = noise(vec2<f32>(run * cells * 0.22, side + s)) * 0.7 + noise(vec2<f32>(run * cells * 0.6, side + s + 7.0)) * 0.3;
    let w = cap * (0.96 - (0.1 + 0.5 * q.rough) * ripple) * (1.0 - 0.75 * q.eaten);
    let streak = noise(vec2<f32>(run * 0.35 + s, uv.y * cells * 3.0 + s)) - 0.5;
    let left = left_over(noise2(vec2<f32>(run * 0.4 + s, uv.y * cells * 1.6)), q.eaten);
    let d = min(w - abs(y), left * 0.7);
    let h = 1.0 - abs(y) / max(w, 1.0e-3) + streak * 0.42;
    let core = 1.0 - or_usual(q.width, 0.5);
    return Ink(bands(q, h, core * 0.42, core), d, 1.0);
}

// How far sideways the lightning's path lies at x, zigzag on zigzag.
fn bolt_path(x: f32, s: f32) -> f32 {
    return zig(x, s) + zig(x * 2.7 + 5.0, s + 37.0) * 0.45;
}

fn draw_bolt(q: Quad, uv: vec2<f32>, s0: f32) -> Ink {
    // Drawn anew a dozen times a second.
    let s = s0 + floor(q.time * 12.0) * 7.31;
    let y = uv.y * 2.0 - 1.0;
    let long = max(q.aspect, 1.0) * 2.0;
    let x = uv.x * long;
    let cells = cells_of(q, 6.0) / long;
    // It leaves its ends where they are, so that pieces of a chain join.
    let ends = min(1.0, 4.0 * uv.x * (1.0 - uv.x) * 1.6);
    let sway = clamp(q.rough, 0.0, 1.0) * 1.15;
    let here = bolt_path(x * cells, s) * sway * ends;
    let next = bolt_path((x + 0.05) * cells, s) * sway * ends;
    let lean = 1.0 / sqrt(1.0 + sq((next - here) / 0.05));
    let core_w = or_usual(q.width, 0.12) * (1.0 - 0.85 * q.eaten);
    var off = abs(y - here) * lean;
    var d = core_w * (0.55 + 0.9 * wave1(x * cells * 2.0, s + 3.0)) - off;
    // Forks leave at an angle and thin out.
    let forks = i32(clamp(q.points, 0.0, 5.0));
    for (var i = 0; i < forks; i++) {
        let f = f32(i);
        let start = long * (0.08 + 0.75 * (f + hash1(f * 3.3 + s)) / f32(forks));
        let reach = long * (0.12 + 0.2 * hash1(f + s + 9.0));
        let k = (x - start) / reach;
        let root = bolt_path(start * cells, s) * sway * min(1.0, 6.4 * start / long * (1.0 - start / long));
        let way = select(-1.0, 1.0, root + (hash1(f + s + 4.0) - 0.5) * 0.4 < 0.0);
        let there = root + way * k * 0.85 + zig(k * 4.0, s + f * 11.0) * 0.4 * min(k * 4.0, 1.0);
        let o = abs(y - there) * 0.75;
        if (k > 0.0 && k < 1.0) {
            d = max(d, core_w * 0.6 * (1.0 - k) - o);
            off = min(off, o + k * 0.5);
        }
    }
    // A hard thread, a coloured sheath, and light around.
    let hot = aa(d);
    let sheath = aa(d + core_w * 0.9);
    let halo = sq(max(1.0 - off / 0.95, 0.0)) * smoothstep(1.0, 0.7, abs(y)) * (0.35 + 0.4 * q.soft);
    let thread = mix(q.body, q.core, hot);
    let a = max(sheath * thread.a, halo * q.edge.a) * (1.0 - q.eaten * q.eaten);
    return Ink(vec4<f32>(mix(q.edge.rgb, thread.rgb, sheath), 1.0), 1.0, a);
}

fn draw_shard(q: Quad, p: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let h = vec4<f32>(hash1(s), hash1(s + 1.7), hash1(s + 3.1), hash1(s + 5.9));
    let w = or_usual(q.width, 0.6);
    let grow = 1.0 - 0.8 * q.eaten;
    // Top, right, bottom, left corners and where the four facets meet.
    let a = vec2<f32>((h.x - 0.5) * 0.3, 0.96) * grow;
    let b = vec2<f32>(w * (0.75 + 0.4 * h.y), 0.35 * (h.z - 0.3)) * grow;
    let c = vec2<f32>((h.y - 0.5) * 0.4, -0.96) * grow;
    let e = vec2<f32>(-w * (0.75 + 0.4 * h.w), 0.35 * (h.x - 0.6)) * grow;
    let m = vec2<f32>((h.z - 0.5) * w * 0.8, (h.w - 0.35) * 0.4) * grow;
    var corners = array<vec2<f32>, 4>(a, b, c, e);
    var d = 1.0;
    for (var i = 0; i < 4; i++) {
        let g = corners[(i + 1) & 3] - corners[i];
        d = min(d, dot(p - corners[i], vec2<f32>(g.y, -g.x)) / length(g));
    }
    var col = q.body;
    let px = px_of(p);
    for (var i = 0; i < 4; i++) {
        let g0 = corners[i] - m;
        let g1 = corners[(i + 1) & 3] - m;
        // Inside the wedge between two ridges.
        let o = p - m;
        let i0 = dot(o, vec2<f32>(g0.y, -g0.x)) / length(g0);
        let i1 = -dot(o, vec2<f32>(g1.y, -g1.x)) / length(g1);
        let face = normalize(g0 + g1);
        let l = dot(face, light) + 0.35 * (h[i] - 0.5);
        let tone = select(select(q.edge, q.body, l > -0.35), q.core, l > 0.4);
        col = mix(col, tone, aa_px(min(i0, i1), px));
    }
    return Ink(col, d, 1.0);
}

fn draw_orb(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 2.6);
    let r = length(p);
    let way = p / max(r, 1.0e-4);
    // Its rim boils a little, and with `rough` throws off licks.
    let lick = noise2(way * 2.2 + vec2<f32>(s, s - q.time * 1.3)) - 0.3;
    let rad = 0.76 + 0.02 * sin(q.time * 9.0) + q.rough * 0.3 * lick;
    let d = rad - r;
    let k = r / rad;
    // Swirls wind up towards the middle and turn.
    let w = turn(p, q.time * 2.6 + (2.8 / (0.35 + k)));
    let n = noise2(w * cells + s);
    let vein = abs(n - 0.5);
    var c = mix(q.body, q.edge, aa(n - 0.58) * aa(k - 0.4) * 0.9);
    c = mix(c, q.core, aa(0.035 * smoothstep(0.2, 0.9, k) + 0.012 - vein));
    // White heart, uneven like a flame; bright rim, thicker on one side.
    let heart = 0.46 + 0.16 * (noise(w * 2.2 + s + 8.0) - 0.5);
    c = mix(c, q.core, mix(aa(heart - k), smoothstep(heart + 0.3, heart - 0.2, k), max(q.soft, 0.0)));
    c = mix(c, q.core, aa(k - 0.93 + 0.05 * dot(way, vec2<f32>(sin(q.time * 1.7 + s), cos(q.time * 1.7 + s)))));
    let left = left_over(noise2(w * cells * 1.2 + s + 20.0) * 0.7 + 0.3 * k, q.eaten);
    let inside = min(d, left * 0.6);
    let cover = mix(aa(inside), smoothstep(0.0, 0.4, inside), q.soft);
    // Light around it.
    let halo = sq(max(1.0 - max(r - rad, 0.0) / (0.99 - min(rad, 0.9)), 0.0)) * 0.42 * (1.0 - q.eaten) * step(-0.2, d) * smoothstep(1.0, 0.9, r);
    let a = cover * c.a + (1.0 - cover) * halo * q.edge.a;
    return Ink(vec4<f32>(mix(q.edge.rgb, c.rgb, cover * c.a / max(a, 1.0e-4)), 1.0), select(1.0, d, q.outline > 0.0 && d > 0.0), a);
}

fn draw_crack(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let n = max(floor(or_usual(q.points, 7.0) + 0.5), 3.0);
    let r = length(p);
    let a = (atan2(p.y, p.x) / TAU + 0.5) * n;
    let i = floor(a);
    let cells = cells_of(q, 5.0);
    let w = or_usual(q.width, 0.07) * (1.0 - 0.7 * q.eaten);
    let whole = 1.0 - 0.45 * q.eaten;
    var d = -1.0;
    var h = 0.0;
    for (var k = -1; k <= 1; k++) {
        let id = i + f32(k);
        let m = id - floor(id / n) * n;
        let g = vec3<f32>(hash1(m * 3.7 + s), hash1(m * 7.1 + s + 12.0), hash1(m * 1.9 + s + 45.0));
        let long = (0.6 + 0.38 * g.x) * whole;
        // Each runs out in straight strokes with sudden turns.
        let bend = (zig(r * cells, m * 13.0 + s) * 1.0 + zig(r * cells * 2.6, m * 17.0 + s) * 0.4) * min(r * 4.0, 1.0);
        let mid = id + 0.5 + (g.y - 0.5) * 0.5;
        let da = (a - mid) / n * TAU - bend * 0.36 / (0.35 + r);
        let off = r * abs(sin(clamp(da, -1.5, 1.5)));
        let hw = w * pow(max(1.0 - r / long, 0.0), 0.8) * (0.75 + 0.8 * g.z);
        let one = select(-1.0, hw * (1.0 + 0.7 * zig(r * 9.0, m + s)) - off * 0.9, r < long);
        if (one > d) {
            d = one;
            h = one / max(hw, 1.0e-4);
        }
        // A branch from a third of the way.
        let rb = long * (0.28 + 0.25 * g.z);
        let way = select(-1.0, 1.0, g.x > 0.5);
        let db = da - way * (r - rb) * (1.0 + g.y) - zig(r * cells * 1.7, m * 5.0 + s + 70.0) * 0.12;
        let hb = w * 0.6 * max(1.0 - (r - rb) / (long - rb), 0.0);
        let two = select(-1.0, hb - r * abs(sin(clamp(db, -1.5, 1.5))) * 0.8, r > rb && r < long);
        if (two > d) {
            d = two;
            h = two / max(hb, 1.0e-4);
        }
    }
    // Where the blow fell.
    let pit = w * 1.7 * (0.8 + 0.9 * zig(a / n * 9.0, s + 90.0)) - r;
    if (pit > d) {
        d = pit;
        h = 1.0;
    }
    return Ink(bands(q, h, 0.3, 0.66), d, 1.0);
}

fn draw_lines(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let n = max(floor(or_usual(q.points, 46.0) + 0.5), 4.0);
    let r = length(p);
    let a = (atan2(p.y, p.x) / TAU + 0.5) * n;
    let i = floor(a);
    let empty = clamp(or_usual(q.width, 0.35), 0.02, 0.95);
    var d = -1.0;
    var h = 0.0;
    for (var k = -1; k <= 1; k++) {
        let id = i + f32(k);
        let m = id - floor(id / n) * n;
        let g = vec3<f32>(hash1(m * 2.9 + s), hash1(m * 6.1 + s + 15.0), hash1(m * 1.3 + s + 52.0));
        // Every line starts at the rim and shoots inward, over and over.
        let run = fract(q.time * (1.6 + 1.2 * g.x) + g.y);
        let tip = mix(1.0, empty * (0.9 + 0.35 * g.z), sqrt(run));
        let tail = min(tip + 0.2 + 0.5 * g.x, 0.985) - 0.35 * run * run * (1.0 - empty);
        let long = max(tail - tip, 1.0e-3);
        let t = (r - tip) / long;
        let off = r * abs(a - (id + 0.5 + (g.x - 0.5) * 0.7)) / n * TAU;
        // A long point inward, a short one outward.
        let hw = (0.25 + 0.75 * g.z) * 1.5 / n * min(t, (1.0 - t) * 3.0) * (1.0 - q.eaten);
        let one = select(-1.0, hw - off, t > 0.0 && t < 1.0);
        if (one > d) {
            d = one;
            h = one / max(hw, 1.0e-4);
        }
    }
    return Ink(bands(q, h, 0.25, 0.6), d, 1.0);
}

fn draw_gleam(q: Quad, p: vec2<f32>) -> Ink {
    // Shares of the breadth, so that both strokes are equally thin.
    let k = max(q.aspect, 1.0);
    let w = or_usual(q.width, 0.1) * (1.0 - q.eaten);
    let x = abs(p.x);
    let y = abs(p.y);
    let short = select(1.0, 0.42, k < 1.5);
    let one = w * sq(max(1.0 - x, 0.0)) - y;
    let tx = max(1.0 - y / short, 0.0);
    let two = w * 0.85 * sq(tx) - x * k;
    let ball = w * 2.4 - length(vec2<f32>(x * k, y));
    let d = max(max(one, two), ball);
    let h = d / max(w, 1.0e-4) + 0.25;
    let c = bands(q, h, 0.3, 0.45);
    let cover = aa(d);
    let far = length(vec2<f32>(x * k, y));
    let halo = sq(max(1.0 - far / 0.8, 0.0)) * (0.3 + 0.5 * q.soft) * (1.0 - q.eaten);
    let a = cover * c.a + (1.0 - cover) * halo * q.edge.a;
    return Ink(vec4<f32>(mix(q.edge.rgb, c.rgb, cover * c.a / max(a, 1.0e-4)), 1.0), 1.0, a);
}

fn shape(q: Quad, uv: vec2<f32>, light: vec2<f32>) -> Ink {
    let s = fract(q.seed * 0.6180339) * 97.0 + 3.0;
    var p = uv * 2.0 - 1.0;
    if (q.twist != 0.0) {
        p = turn(p, q.twist * TAU * (1.0 - min(length(p), 1.0)));
    }
    var i: Ink;
    switch q.shape {
        case GLOW: { i = draw_glow(q, p, s); }
        case DISC: { i = draw_disc(q, p, s); }
        case RING: { i = draw_ring(q, p, s); }
        case STAR: { i = draw_star(q, p, s); }
        case FLAME: { i = draw_flame(q, uv, s); }
        case SMOKE: { i = draw_smoke(q, p, s, light); }
        case STREAK: { i = draw_streak(q, uv); }
        case SLASH: { i = draw_slash(q, uv, s); }
        case TRAIL: { i = draw_trail(q, uv, s); }
        case BEAM: { i = draw_beam(q, uv, s); }
        case BOLT: { i = draw_bolt(q, uv, s); }
        case SHARD: { i = draw_shard(q, p, s, light); }
        case ORB: { i = draw_orb(q, p, s); }
        case CRACK: { i = draw_crack(q, p, s); }
        case LINES: { i = draw_lines(q, p, s); }
        default: { i = draw_gleam(q, p); }
    }
    if (q.outline > 0.0) {
        let line = vec4<f32>(q.edge.rgb * 0.08, max(q.edge.a, q.body.a));
        i.c = mix(line, i.c, aa(i.d - q.outline));
    }
    // Drawings that make their own edge say d = 1.
    let edge = mix(aa(i.d), smoothstep(0.0, 0.45, i.d), q.soft);
    i.a *= select(1.0, edge, i.d < 1.0);
    return i;
}
