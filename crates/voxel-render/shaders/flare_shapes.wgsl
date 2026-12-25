// The drawings (voxel-flare's `Shape`). In all of them p runs from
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
    // It sinks into itself as it goes; light has no crumbs.
    let r = length(p) / max(1.0 - q.eaten, 1.0e-3);
    let g = sq(max(1.0 - r * r, 0.0));
    let c = mix(mix(q.edge, q.body, smoothstep(0.0, 0.45, g)), q.core, smoothstep(0.45, 1.0, g));
    let flicker = 1.0 - q.rough * 0.3 * wave1(q.time * 14.0, s);
    return Ink(c, 1.0, g * flicker);
}

fn draw_disc(q: Quad, p0: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 3.0);
    let p = roughen(q, p0, s, cells * 0.7, 0.5);
    let d = 0.95 - length(p);
    let left = left_over(noise2(p0 * cells + s + 7.0) * 0.75 + length(p0) * 0.25, q.eaten);
    return Ink(bands(q, d, 0.14, 0.42), min(d, left * 0.6), 1.0);
}

// Noise round a circle, n cells of it, without a seam.
fn round_noise(turns: f32, n: f32, y: f32, s: f32) -> f32 {
    let k = max(floor(n + 0.5), 2.0);
    let x = turns * k;
    let i = floor(x);
    let f = x - i;
    let u = f * f * (3.0 - 2.0 * f);
    let j = floor(y);
    let g = y - j;
    let i0 = i - floor(i / k) * k;
    let i1 = i + 1.0 - floor((i + 1.0) / k) * k;
    let a = mix(hash21(vec2<f32>(i0 + s, j)), hash21(vec2<f32>(i1 + s, j)), u);
    let b = mix(hash21(vec2<f32>(i0 + s, j + 1.0)), hash21(vec2<f32>(i1 + s, j + 1.0)), u);
    return mix(a, b, g * g * (3.0 - 2.0 * g));
}

fn draw_ring(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 6.0);
    let r = length(p);
    let turns = atan2(p.y, p.x) / TAU + 0.5;
    // Drawn with a brush in one go: a clean outer rim, swelling to one side,
    // bristle marks running round inside it.
    let sway = round_noise(turns, 3.0, 0.5, s);
    let outer = 0.96 - q.rough * 0.2 * round_noise(turns, cells * 1.5, 3.5, s);
    let w = or_usual(q.width, 0.3) * outer;
    let swell = 0.3 + 0.95 * smoothstep(0.15, 0.85, sway);
    let deep = clamp((outer - r) / (w * swell), -0.5, 1.5);
    let hair = round_noise(turns, cells * 1.2, r * 26.0 + 0.31, s + 9.0);
    let worn = deep * deep * (0.7 + 0.4 * q.rough) + q.eaten * 0.95 - 0.12 - 0.3 * smoothstep(0.35, 0.0, deep) * (1.0 - q.eaten);
    let gap = round_noise(turns, cells * 0.8, 9.5, s + 21.0);
    let broken = select(1.0, left_over(gap * 0.75 + 0.25 * hair, q.eaten), q.eaten > 0.0);
    let d = min(min(outer - r, r - outer + w * swell), min((hair - worn) * 0.12, broken * 0.4));
    return Ink(bands(q, 1.0 - deep + (hair - 0.5) * 0.4, 0.38, 0.72), d, 1.0);
}

// The nearest spikes of a star at three sizes (x whole, y and z the bands
// of colour inside): all share their angles.
fn star(n: f32, width: f32, s: f32, r: f32, a: f32) -> vec3<f32> {
    let i = floor(a);
    // The same place in the smaller stars lies farther out.
    let rs = r * vec3<f32>(1.0, 1.35, 2.0);
    var d = width * 0.8 + 0.05 - rs;
    for (var k = -2; k <= 2; k++) {
        let id = i + f32(k);
        let m = id - floor(id / n) * n;
        let h = hash1(m * 3.1 + s);
        let g = hash1(m * 5.3 + s + 19.0);
        // Every other spike is long; none is as long as its neighbour.
        let odd = m - floor(m * 0.5) * 2.0;
        let long = mix(0.6 + 0.37 * h, 0.36 + 0.24 * h, odd);
        let da = (a - (id + 0.5 + (g - 0.5) * 0.6)) / n * TAU;
        if (abs(da) > 1.5) {
            continue;
        }
        let x = rs * cos(da);
        let y = rs * abs(sin(da));
        let t = 1.0 - x / long;
        let base = width * mix(1.0, 0.7, odd) * (0.55 + 0.8 * g);
        // Past its tip: how far away it is.
        let past = -sqrt((x - long) * (x - long) + y * y);
        d = max(d, select(past, base * t * (0.3 + 0.7 * t) - y, t > vec3<f32>(0.0)));
    }
    return d;
}

fn draw_star(q: Quad, p0: vec2<f32>, s: f32) -> Ink {
    let p = roughen(q, p0, s, cells_of(q, 5.0), 0.22);
    let n = max(floor(or_usual(q.points, 13.0) + 0.5), 3.0);
    let w = or_usual(q.width, 0.28) * (1.0 - 0.55 * q.eaten);
    let r = length(p);
    let a = (atan2(p.y, p.x) / TAU + 0.5) * n;
    let all_three = star(n, w, s, r, a);
    let big = all_three.x;
    let mid = all_three.y;
    let hot = all_three.z;
    var c = mix(q.edge, q.body, mix(aa(mid), smoothstep(-0.15, 0.1, mid), q.soft));
    c = mix(c, q.core, mix(aa(hot), smoothstep(-0.2, 0.15, hot), q.soft));
    // It goes from the middle out: the spikes fly on as slivers.
    let ragged = noise2(p0 / max(r, 1.0e-3) * 2.6 + s);
    let hole = r - 0.98 * q.eaten * (0.7 + 0.6 * ragged);
    return Ink(c, select(big, min(big, hole), q.eaten > 0.0), 1.0);
}

// The larger of two, with the notch between them filled over k.
fn join(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / max(k, 1.0e-4);
    return max(a, b) + h * h * k * 0.25;
}

// One tongue: a drop with a drawn-out tip, bent like an S by what rises
// through it. Answers how far inside it (x) and its hot heart (y) lie.
fn tongue(x: f32, y: f32, root: f32, tall: f32, fat: f32, phase: f32, t: f32, sway: f32) -> vec2<f32> {
    let k = y / tall;
    let bend = (sin(k * 4.2 - t * 7.0 + phase) * 0.2 + sin(k * 8.5 - t * 11.0 + phase * 2.3) * 0.075) * k * sway;
    let c = clamp(vec2<f32>(k, (k - 0.05) * 1.35), vec2<f32>(0.0), vec2<f32>(1.0));
    let rest = 1.0 - c;
    let w = fat * vec2<f32>(1.75, 1.26) * sqrt(c) * rest * (0.62 + 0.38 * rest);
    let off = abs(x - root * (1.0 - 0.35 * c.x) - bend);
    let past = max(k - 1.0, -k) * tall;
    return vec2<f32>(select(w.x - off, -length(vec2<f32>(off, past)), past >= 0.0) - 0.006, w.y - off);
}

fn draw_flame(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let t = q.time;
    let tall = max(q.aspect, 1.0);
    let cells = cells_of(q, 3.0);
    let y = uv.y * tall;
    let grain = noise2(vec2<f32>(uv.x * cells * 1.3 + s, y * cells * 0.8 - t * 3.0)) - 0.5;
    let x = uv.x * 2.0 - 1.0 + grain * (0.08 + 0.32 * q.rough) * uv.y;
    let sway = 1.0 + 0.5 * q.rough;
    // The ball it burns from, a tall tongue out of it and two at each side,
    // melted together at the foot and apart above.
    let foot = vec2<f32>(x, (y - 0.4) * 1.15);
    var d = 0.4 - length(foot);
    var heat = 0.385 - length(foot);
    for (var i = 0; i < 5; i++) {
        let f = f32(i);
        let h = hash1(f * 4.7 + s);
        // They leap and duck in turns.
        let leap = 0.86 + 0.14 * sin(t * (6.0 + 2.0 * h) + f * 2.4 + s);
        let side = select(-1.0, 1.0, (i & 1) == 1) * step(0.5, f);
        let row = f32((i + 1) / 2);
        let high = tall * mix(0.97, 0.42 + 0.14 * h, min(row * 0.62, 1.0)) * leap;
        let fat = 0.66 - 0.19 * row;
        let one = tongue(x, y - 0.09 * row, side * (0.14 + 0.17 * row + 0.05 * h), high, fat, s + f * 1.9, t, sway);
        d = join(d, one.x, 0.12 * (1.0 - uv.y));
        heat = join(heat, one.y, 0.1);
    }
    // Flicks that tear off and fly up.
    for (var i = 0; i < 2; i++) {
        let f = f32(i);
        let run = fract(t * 1.3 + f * 0.5 + hash1(f + s));
        let roll = hash1(f * 9.0 + s + floor(t * 1.3 + f * 0.5 + hash1(f + s)));
        let small = max(1.0 - run * 1.15, 0.0);
        let one = tongue(x, y - tall * (0.5 + 0.36 * run), (roll - 0.5) * 0.9, tall * 0.26 * small + 0.02, 0.14 * small, s + f * 7.0, t, 0.4);
        d = max(d, select(-1.0, one.x, small > 0.12));
    }
    let gone = left_over(noise2(vec2<f32>(x * cells * 0.75 + s + 11.0, y * cells * 0.45 - t * 2.0)) * 0.7 + uv.y * 0.3, q.eaten);
    d = min(d - 0.12 * q.eaten, select(1.0, gone * 0.5, q.eaten > 0.0));
    return Ink(bands(q, heat + grain * 0.12 - 0.12 * uv.y - 0.2 * q.eaten, 0.0, 0.14 + uv.y * 0.25), d, 1.0);
}

fn draw_smoke(q: Quad, p0: vec2<f32>, s: f32, light: vec2<f32>) -> Ink {
    let px = px_of(p0);
    let cells = cells_of(q, 4.0);
    var p = roughen(q, p0, s + q.time * 0.15, cells * 0.5, 0.2);
    // Its billows are never quite round.
    p += (vec2<f32>(noise(p0 * 6.5 + s), noise(p0 * 6.5 + s + 9.7)) - 0.5) * 0.035;
    let grain = (noise2(p0 * cells * 0.9 + s + 5.0) - 0.5) * (0.1 + 0.25 * q.rough);
    // Its shades melt into each other half way; its outline stays crisp.
    let airy = max(q.soft, 0.6);
    var d = -1.0;
    var c = q.edge;
    var go = vec2<f32>(1.0, 0.0);
    // Round lobes, back ones first; each hides what is behind it and has
    // its own light and shade, as a cel painter does it.
    // `points`: how many lobes; few for a puff at a foot.
    let lobes = i32(clamp(or_usual(q.points, 11.0), 3.0, 11.0));
    let fat = sqrt(11.0 / f32(lobes));
    for (var i = 0; i < lobes; i++) {
        let f = f32(i);
        let h = vec3<f32>(hash1(f * 7.7 + s), hash1(f * 3.9 + s + 23.0), hash1(f * 5.1 + s + 61.0));
        // The crown first, on the lit side, then down both flanks to the
        // front: every lobe leans on the one behind it.
        let side = select(-1.0, 1.0, (i & 1) == 1);
        let sway = (0.25 * h.x + 0.6 * (h.y - 0.5) * q.time * side) * 0.9;
        // `go` is the way round so far: cos and sin without the calls.
        let way = normalize(go + sway * vec2<f32>(-go.y, go.x));
        go = vec2<f32>(go.x * 0.9638 - go.y * 0.2667, go.x * 0.2667 + go.y * 0.9638);
        var at = vec2<f32>(light.x * way.x - light.y * way.y * side, light.x * way.y * side + light.y * way.x) * (0.4 + 0.17 * h.y);
        var r = (0.25 + 0.15 * h.z) * min(fat, 1.35);
        if (i == 4 || i == 8) {
            // The bulk behind the front lobes.
            at = (h.xy - 0.5) * 0.24 - light * 0.05;
            r = 0.42 + 0.06 * h.z;
        }
        // Lobes go one after the other, shrinking to nothing.
        let e = clamp(q.eaten * 1.75 - 0.72 * h.x, 0.0, 1.0);
        r *= 1.0 - e * e * (3.0 - 2.0 * e);
        at *= 1.0 + 0.18 * e;
        let to = p - at;
        let far = length(to);
        let di = r - far;
        d = max(d, di);
        if (di * px < -1.0) {
            continue;
        }
        // The puff is lit as one cloud, bright above and dark below; each
        // lobe only bends that a little, or it would look like a stone.
        let bulge = dot(to, light) / max(r, 1.0e-3);
        let wave = (noise(to * 9.0 / max(r, 0.05) * 0.35 + h.xy * 40.0) - 0.5) * 0.1;
        let v = dot(p, light) * 0.62 + bulge * 0.34 + wave + grain;
        let half_lit = v + 0.2;
        let lit = v - 0.3;
        var tone = mix(q.edge, q.body, mix(aa_px(half_lit, px), smoothstep(-0.3, 0.3, half_lit), airy));
        tone = mix(tone, q.core, mix(aa_px(lit, px), smoothstep(-0.3, 0.3, lit), airy));
        if (q.outline > 0.0) {
            // Inside only short strokes along the lit tops, in the shade's
            // own colour.
            let stroke = q.outline * 0.5 * (1.0 - e) * smoothstep(0.1, 0.75, bulge);
            tone = mix(vec4<f32>(mix(q.edge.rgb, q.body.rgb, 0.35), q.edge.a), tone, aa_px(di - stroke, px));
        }
        c = mix(c, tone, mix(aa_px(di, px), smoothstep(0.0, 0.3, di), q.soft));
    }
    // Thinner towards its foot, and as it goes: dust, not stone.
    let foot = smoothstep(-0.75, 0.15, dot(p, light));
    return Ink(c, d, (0.45 + 0.52 * foot) * (1.0 - smoothstep(0.3, 1.0, q.eaten)));
}

fn draw_streak(q: Quad, uv: vec2<f32>) -> Ink {
    // It shortens from the tail as it goes.
    let u = (uv.x - q.eaten) / max(1.0 - q.eaten, 1.0e-3);
    let y = abs(uv.y * 2.0 - 1.0);
    let head = clamp(1.6 / max(q.aspect, 1.0), 0.02, 0.45);
    let k = clamp(u, 0.0, 1.0);
    let w = 0.94 * pow(k, 1.15) * sqrt(max(1.0 - sq(max(k - 1.0 + head, 0.0) / head), 0.0));
    let d = w - y - 0.03;
    return Ink(bands(q, d / max(w, 1.0e-3) * (0.25 + 0.75 * k), 0.2, 0.42), d, 1.0);
}

fn draw_slash(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let u = clamp(uv.x, 0.0, 1.0);
    let cells = cells_of(q, 5.0);
    // Behind the leading rim, shares of the breadth.
    let y = 1.0 - uv.y - 0.01;
    // A crescent: fattest near its new end, a point at both.
    let w = or_usual(q.width, 1.0) * 2.2 * pow(u, 0.85) * pow(1.0 - u, 0.42) * (1.0 - 0.45 * q.eaten);
    let deep = clamp(y / max(w, 1.0e-3), 0.0, 1.5);
    // Bristles: long along the blow, narrow across it.
    let along = u * max(q.aspect, 1.0);
    let hair = noise(vec2<f32>(along * 0.55 + s, uv.y * cells * 3.4 + s)) * 0.62
        + noise(vec2<f32>(along * 1.1 + s + 13.0, uv.y * cells * 8.0 + s)) * 0.38;
    let old = 1.0 - u;
    // The tail and the inside break up; the rim holds longest.
    let hold = 0.42 * smoothstep(0.16, 0.0, deep) * (1.0 - q.eaten);
    let worn = old * old * 0.62 + deep * deep * (0.36 + 0.4 * q.rough) + q.eaten * (0.75 + 0.5 * old) - 0.05 - hold;
    let d = min(min(y, w - y), (hair - worn) * 0.35);
    let h = 1.0 - deep + (hair - 0.5) * 0.55;
    return Ink(bands(q, h, 0.4, 0.84), d, 1.0);
}

fn draw_trail(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let u = clamp(uv.x, 0.0, 1.0);
    let y = uv.y * 2.0 - 1.0;
    let cells = cells_of(q, 4.0);
    let along = u * max(q.aspect, 1.0);
    let n = noise(vec2<f32>(along * cells * 0.18 - q.time * 1.2 + s, uv.y * cells * 0.7 + s));
    let hair = noise(vec2<f32>(along * 0.5 - q.time * 0.8 + s, uv.y * cells * 2.6 + s)) - 0.5;
    let w = 0.97 * pow(u, 0.65) * (1.0 - q.rough * 0.55 * n);
    let left = left_over(noise2(vec2<f32>(along * cells * 0.13 + s, uv.y * cells + s)) * 0.7 + 0.3 * u, q.eaten);
    let d = min(w - abs(y), left * 0.8);
    let h = (1.0 - clamp(abs(y) / max(w, 1.0e-3), 0.0, 1.5)) * (0.35 + 0.65 * u) + hair * 0.4;
    return Ink(bands(q, h, 0.24, 0.62), d, smoothstep(0.0, 0.3, u));
}

fn draw_beam(q: Quad, uv: vec2<f32>, s: f32) -> Ink {
    let cells = cells_of(q, 3.0);
    let y = uv.y * 2.0 - 1.0;
    // Half breadths along it.
    let x = uv.x * max(q.aspect, 0.1) * 2.0;
    let run = x - q.time * 14.0;
    let side = select(0.0, 40.0, y > 0.0);
    // Round ends, a rim that ripples forward, streaks that run inside.
    let e = min(x, max(q.aspect, 0.1) * 2.0 - x);
    let cap = sqrt(max(1.0 - sq(1.0 - clamp(e, 0.0, 1.0)), 0.0));
    let ripple = noise(vec2<f32>(run * cells * 0.2, side + s)) * 0.65 + noise(vec2<f32>(run * cells * 0.55, side + s + 7.0)) * 0.35;
    let w = cap * (0.97 - (0.12 + 0.5 * q.rough) * ripple) * (1.0 - 0.8 * q.eaten);
    let streak = noise(vec2<f32>(run * 0.28 + s, uv.y * cells * 4.0 + s)) * 0.65
        + noise(vec2<f32>(run * 0.6 + s + 5.0, uv.y * cells * 9.0 + s)) * 0.35 - 0.5;
    let left = left_over(noise2(vec2<f32>(run * 0.3 + s, uv.y * cells * 2.2)), q.eaten);
    let d = min(w - abs(y), left * 0.7);
    let h = 1.0 - clamp(abs(y) / max(w, 1.0e-3), 0.0, 1.5) + streak * 0.7;
    let core = 1.0 - or_usual(q.width, 0.5);
    return Ink(bands(q, h, core * 0.45, core), d, 1.0);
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
    let cells = cells_of(q, 7.0) / long;
    // It leaves its ends where they are, so that pieces of a chain join.
    let ends = min(1.0, 6.4 * uv.x * (1.0 - uv.x));
    let sway = clamp(q.rough, 0.0, 1.0) * 1.1;
    let here = bolt_path(x * cells, s) * sway * ends;
    let next = bolt_path((x + 0.05) * cells, s) * sway * ends;
    let lean = 1.0 / sqrt(1.0 + sq((next - here) / 0.05));
    // A point at each end of the whole.
    let ends_w = min(1.0, min(uv.x, 1.0 - uv.x) * 14.0);
    let core_w = or_usual(q.width, 0.1) * (1.0 - 0.85 * q.eaten) * ends_w;
    var off = abs(y - here) * lean;
    // Thick and thin by turns, like a pen pressed and lifted.
    let full = core_w * (0.35 + 1.2 * wave1(x * cells * 1.5, s + 3.0));
    var d = full - off;
    var wrap = d + full * 0.9 + core_w * 0.12 - 0.004;
    // Forks leave at an angle and run out to a point.
    let forks = i32(clamp(q.points, 0.0, 5.0));
    for (var i = 0; i < forks; i++) {
        let f = f32(i);
        let start = long * (0.06 + 0.72 * (f + hash1(f * 3.3 + s)) / f32(forks));
        let reach = long * (0.1 + 0.14 * hash1(f + s + 9.0));
        let k = clamp((x - start) / reach, 0.0, 1.0);
        let root = bolt_path(start * cells, s) * sway * min(1.0, 6.4 * start / long * (1.0 - start / long));
        let way = select(-1.0, 1.0, root + (hash1(f + s + 4.0) - 0.5) * 0.4 < 0.0);
        let there = root + (way * 0.94 - root) * k * (0.75 + 0.25 * k) + zig(k * 4.0, s + f * 11.0) * 0.42 * k * (1.0 - k) * 4.0;
        let o = length(vec2<f32>(x - start - k * reach, (y - there) * 0.75));
        let one = core_w * 0.75 * (1.0 - k) - o;
        d = max(d, one);
        wrap = max(wrap, one + core_w * (0.75 * (1.0 - k) + 0.12) - 0.004);
        off = min(off, o + k * 0.35);
    }
    // A hard thread, a coloured sheath, and light around.
    let hot = aa(d);
    let sheath = aa(wrap);
    let halo = sq(max(1.0 - off / 0.9, 0.0)) * smoothstep(1.0, 0.6, abs(y)) * (0.35 + 0.4 * q.soft) * ends_w;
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
        // Light from above and a little to one side.
        let l = dot(face, light) + 0.75 * dot(face, vec2<f32>(-light.y, light.x)) + 0.3 * (h[i] - 0.5);
        let tone = select(select(q.edge, q.body, l > -0.5), q.core, l > 0.6);
        // Half a pixel over, so that no seam shows between equals.
        col = mix(col, tone, aa_px(min(i0, i1) + 0.5 / px, px));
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
    if (q.outline > 0.0) {
        c = mix(vec4<f32>(q.edge.rgb * 0.08, 1.0), c, aa(inside - q.outline));
    }
    // Light around it.
    let halo = sq(max(1.0 - max(r - rad, 0.0) / (0.99 - min(rad, 0.9)), 0.0)) * 0.42 * sq(1.0 - q.eaten) * smoothstep(1.0, 0.9, r) * smoothstep(0.7, 1.0, k);
    let a = cover * c.a + (1.0 - cover) * halo * q.edge.a;
    return Ink(vec4<f32>(mix(q.edge.rgb, c.rgb, cover * c.a / max(a, 1.0e-4)), 1.0), 1.0, a);
}

fn draw_crack(q: Quad, p: vec2<f32>, s: f32) -> Ink {
    let n = max(floor(or_usual(q.points, 7.0) + 0.5), 3.0);
    let r = length(p);
    let a = (atan2(p.y, p.x) / TAU + 0.5) * n;
    let i = floor(a);
    let cells = cells_of(q, 5.0);
    let w = or_usual(q.width, 0.055) * (1.0 - 0.7 * q.eaten);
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
        let one = hw * (1.0 + 0.7 * zig(r * 9.0, m + s)) - length(vec2<f32>(off * 0.9, max(r - long, 0.0)));
        if (one > d) {
            d = one;
            h = one / max(hw, 1.0e-4);
        }
        // A branch from a third of the way.
        let rb = long * (0.28 + 0.25 * g.z);
        let way = select(-1.0, 1.0, g.x > 0.5);
        let db = da - way * (r - rb) / max(r, 0.05) * (0.6 + 0.4 * g.y) - zig(r * cells * 1.7, m * 5.0 + s + 70.0) * 0.12;
        let hb = w * 0.6 * max(1.0 - (r - rb) / (long - rb), 0.0);
        let two = hb * step(rb, r) - length(vec2<f32>(r * sin(clamp(db, -1.5, 1.5)) * 0.8, max(max(rb - r, r - long), 0.0)));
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
    return Ink(bands(q, h, 0.4, 0.7), d, 1.0);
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
        // Every line shoots in from the rim, over and over: its tip first,
        // then its tail catches up.
        let run = fract(q.time * (1.6 + 1.2 * g.x) + g.y);
        let room = 1.0 - empty;
        let tip = 0.98 - room * (0.9 - 0.45 * g.z * g.z) * sqrt(min(run * 2.2, 1.0));
        let tail = 0.98 - (0.98 - tip) * 0.8 * sq(max(run * 1.6 - 0.6, 0.0));
        let long = max(tail - tip, 1.0e-3);
        let t = clamp((r - tip) / long, 0.0, 1.0);
        let off = r * abs(a - (id + 0.5 + (g.x - 0.5) * 0.7)) / n * TAU;
        // A long point inward, a short one outward.
        let hw = (0.2 + 0.8 * g.z) * 2.3 / n * min(t, (1.0 - t) * 3.5) * min(long * 3.0, 1.0) * (1.0 - q.eaten);
        let one = hw - length(vec2<f32>(off, max(max(tip - r, r - tail), 0.0)));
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
    let w = or_usual(q.width, 0.14) * (1.0 - 0.8 * q.eaten);
    let away = max(1.0 - q.eaten * q.eaten, 1.0e-3);
    let x = abs(p.x) / away;
    let y = abs(p.y) / away;
    let short = select(0.95, 0.42, k < 1.5);
    // Two strokes whose sides curve in, and a small knot where they cross.
    let one = w * pow(max(1.0 - x, 0.0), 2.5) - y;
    let two = w * 0.85 * pow(max(1.0 - y / short, 0.0), 2.5) - x * k;
    let far = length(vec2<f32>(x * k, y));
    let d = max(max(one, two), w * 1.25 - far);
    let c = bands(q, d / max(w, 1.0e-4) + 0.3, 0.32, 0.42);
    let cover = aa(d);
    let halo = sq(max(1.0 - far / 0.85, 0.0)) * (0.35 + 0.5 * q.soft) * (1.0 - q.eaten);
    let a = cover * c.a + (1.0 - cover) * halo * q.edge.a;
    return Ink(vec4<f32>(mix(q.edge.rgb, c.rgb, cover * c.a / max(a, 1.0e-4)), 1.0), 1.0, a);
}

fn shape(q: Quad, uv: vec2<f32>, light: vec2<f32>) -> Ink {
    let s = fract(q.seed * 0.6180339) * 97.0 + 3.0;
    var p = uv * 2.0 - 1.0;
    if (q.twist != 0.0) {
        p = turn(p, q.twist * TAU * (1.0 - min(length(p), 1.0)));
    }
    // Spray and bubbles are lifelike only.
    if (((q.flags & REAL) != 0u && has_real(q.shape)) || q.shape >= SPRAY) {
        return real_shape(q, uv, p, s, light);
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
    if (q.outline > 0.0 && i.d < 1.0) {
        // Wisps of smoke and thin things want a finer pen.
        let pen = q.outline * select(select(select(1.0, 0.5, q.shape == RING || q.shape == STAR), 0.2, q.shape == LINES), 1.0 - 0.75 * q.eaten, q.shape == SMOKE);
        let line = vec4<f32>(q.edge.rgb * select(0.08, 0.75, q.shape == SMOKE), max(q.edge.a, q.body.a));
        i.c = mix(line, i.c, aa(i.d - pen));
    }
    // Drawings that make their own edge say d = 1.
    let edge = mix(aa(i.d), smoothstep(0.0, 0.45, i.d), q.soft);
    i.a *= select(1.0, edge, i.d < 1.0);
    return i;
}
