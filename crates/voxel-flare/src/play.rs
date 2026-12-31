//! From an effect and a moment to shapes.

use glam::{DVec3, Quat, Vec2, Vec3};

use crate::lang::{Curve, Face, HEIGHT, Ink, Keep, Kind, Line, Paint, Way, Within};
use crate::{Flare, Frame, Lamp, ON_TOP, Painting, Quad, REAL, Shape, Spot, Stage, Stick, View};

/// Seconds in which lasting shapes of a stopped loop vanish.
const LET_GO: f64 = 0.2;

/// One running effect.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    /// Seconds on the viewer's clock.
    pub start: f64,
    /// When it was told to stop: a looping effect then fades out.
    pub stop: Option<f64>,
    pub seed: u32,
    /// Makes every size and distance bigger.
    pub scale: f32,
    /// Colours that replace the effect's own, by their names, linear.
    pub colors: Vec<(String, [f32; 3])>,
}

impl Default for Play {
    fn default() -> Self {
        Self {
            start: 0.0,
            stop: None,
            seed: 1,
            scale: 1.0,
            colors: Vec::new(),
        }
    }
}

impl Play {
    /// Whether nothing more will show.
    pub fn done(&self, flare: &Flare, now: f64) -> bool {
        match (flare.length(), self.stop) {
            (Some(l), _) => now > self.start + l,
            (None, Some(s)) => now > s.max(self.start) + flare.tail().max(LET_GO),
            _ => false,
        }
    }
}

fn hash(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// Dice for one thing: `roll(k)` is the same whenever it is asked.
#[derive(Clone, Copy)]
struct Dice(u32);

impl Dice {
    fn new(parts: &[u32]) -> Self {
        Self(parts.iter().fold(0x9e37_79b9, |h, p| hash(h ^ p.wrapping_mul(0x85eb_ca6b))))
    }
    fn roll(self, k: u32) -> f32 {
        (hash(self.0 ^ k.wrapping_mul(0x632b_e5ab)) >> 8) as f32 / 16_777_216.0
    }
    fn sphere(self, k: u32) -> Vec3 {
        let z = self.roll(k) * 2.0 - 1.0;
        let a = self.roll(k + 1) * std::f32::consts::TAU;
        let s = (1.0 - z * z).max(0.0).sqrt();
        Vec3::new(s * a.cos(), z, s * a.sin())
    }
}

/// Any unit vector square to `v`.
fn aside(v: Vec3) -> Vec3 {
    v.cross(if v.y.abs() < 0.9 { Vec3::Y } else { Vec3::X }).normalize_or(Vec3::X)
}

/// Forward, up, right of a place.
fn basis(s: &Spot) -> [Vec3; 3] {
    let f = s.dir.normalize_or(Vec3::Y);
    let up = (s.up - f * s.up.dot(f)).normalize_or(aside(f));
    if s.dir.y.abs() > 0.99 && s.up.y.abs() > 0.99 {
        // Something without a facing: up is up, forward is anything level.
        return [Vec3::X, Vec3::Y, Vec3::Z];
    }
    [f, up, f.cross(up)]
}

/// Flies `t` seconds with drag `k` and pull `g`.
fn fly(v: Vec3, g: Vec3, k: f32, t: f32) -> Vec3 {
    if k < 1e-4 {
        return v * t + g * (0.5 * t * t);
    }
    let e = (-k * t).exp();
    (v - g / k) * ((1.0 - e) / k) + g * (t / k)
}

struct Paints {
    core: [f32; 4],
    body: [f32; 4],
    edge: [f32; 4],
}

struct Ctx<'a> {
    flare: &'a Flare,
    play: &'a Play,
    view: &'a View,
    stage: &'a dyn Stage,
    /// Named colours after the player's own.
    colors: Vec<[f32; 4]>,
    now: f64,
    /// Seconds since the start, and the same as drawn (stepped).
    age: f32,
    drawn: f32,
}

/// One thing at one moment.
struct Item<'a> {
    l: &'a Line,
    /// Seconds it has lived, share of its life.
    a: f32,
    x: f32,
    dice: Dice,
    /// Body height for `h` numbers, and what metres are multiplied by.
    h: f32,
    s: f32,
    /// Fades of a stopped loop.
    vis: f32,
    born: f64,
    /// How far through its line's stretch it began.
    share: f32,
    /// Its number among the things its line starts.
    nth: u32,
}

impl Item<'_> {
    fn val(&self, c: &crate::lang::Value, k: u32) -> f32 {
        c.at(self.x, self.dice.roll(k), self.h)
    }
    fn num(&self, n: &crate::lang::Num, k: u32) -> f32 {
        n.pick(self.dice.roll(k), self.h)
    }
}

/// Adds what `flare` shows at `now` to `out`. Call `out.finish()` after
/// the last effect.
pub fn play(flare: &Flare, play: &Play, now: f64, view: &View, stage: &dyn Stage, out: &mut Frame) {
    let age = now - play.start;
    if age < 0.0 || play.done(flare, now) {
        return;
    }
    let step = |t: f64| {
        if flare.drawn > 0.0 {
            (t * flare.drawn as f64 + 1e-3).floor() / flare.drawn as f64
        } else {
            t
        }
    };
    let c = Ctx {
        flare,
        play,
        view,
        stage,
        colors: flare
            .colors
            .iter()
            .map(|(n, v)| {
                let own = play.colors.iter().find(|p| &p.0 == n || n.rsplit('.').next() == Some(p.0.as_str()));
                own.map_or(*v, |p| [p.1[0], p.1[1], p.1[2], v[3]])
            })
            .collect(),
        now,
        age: age as f32,
        drawn: step(age) as f32,
    };
    let period = flare.seconds;
    for (li, l) in flare.lines.iter().enumerate() {
        if is_ribbon(l) {
            trail(&c, l, li, out);
            continue;
        }
        let span = (l.t1 + l.life.hi) as f64;
        let rounds = if flare.loops {
            let last = (age / period).floor() as i64;
            (((age - span) / period).floor() as i64).max(0)..=last
        } else {
            0..=0
        };
        for k in rounds {
            let base = k as f64 * period;
            births(l, |i, at| {
                let lasting = l.rate == 0.0 && l.every == 0.0;
                let round = if lasting { 0 } else { k as u32 };
                let dice = Dice::new(&[play.seed, li as u32 + 1, l.seed, round, i]);
                let share = (at.0 - l.t0) / (l.t1 - l.t0).max(1e-3);
                let at = base + (at.0 + at.1 * dice.roll(90)) as f64;
                let life = l.life.pick(dice.roll(91), HEIGHT) as f64;
                let gone = play.stop.is_some_and(|s| play.start + at > s);
                if age < at || age - at > life || gone {
                    return;
                }
                // Drawn in steps, but nothing waits for the next step to appear.
                let a = (step(age) - at).clamp(0.0, life) as f32;
                let vis = match play.stop {
                    Some(s) if flare.loops && now > s && lasting => (1.0 - (now - s) / LET_GO).max(0.0) as f32,
                    _ => 1.0,
                };
                let it = Item {
                    l,
                    a,
                    x: a / life as f32,
                    dice,
                    h: HEIGHT,
                    s: play.scale * l.scale,
                    vis,
                    born: play.start + at,
                    share: share.clamp(0.0, 1.0),
                    nth: i,
                };
                show(&c, it, out);
            });
        }
    }
}

/// Follows something's past instead of being born and flying.
fn is_ribbon(l: &Line) -> bool {
    l.kind == Kind::Trail || (l.kind == Kind::Slash && l.arc.lo == 0.0 && l.arc.hi == 0.0)
}

/// Every thing a line starts: its number, and when (seconds, and seconds of luck).
fn births(l: &Line, mut f: impl FnMut(u32, (f32, f32))) {
    if l.rate > 0.0 {
        let n = ((l.t1 - l.t0) * l.rate).round().max(1.0) as u32;
        let step = (l.t1 - l.t0) / n as f32;
        for i in 0..n {
            f(i, (l.t0 + step * i as f32, step));
        }
        return;
    }
    let bursts = if l.every > 0.0 {
        ((l.t1 - l.t0) / l.every + 1e-3).floor() as u32 + 1
    } else {
        1
    };
    let most = l.count.hi.round() as u32;
    for b in 0..bursts {
        let n = l.count.pick(Dice::new(&[b, l.seed, l.at_line as u32]).roll(1), HEIGHT).round() as u32;
        for i in 0..n.min(most) {
            f(b * most + i, (l.t0 + b as f32 * l.every, 0.0));
        }
    }
}

impl Ctx<'_> {
    fn ink(&self, i: Ink) -> [f32; 4] {
        match i {
            Ink::Named(n) => self.colors.get(n).copied().unwrap_or([1.0; 4]),
            Ink::Fixed(c) => c,
        }
    }

    fn mix(&self, c: &Curve<Ink>, x: f32) -> [f32; 4] {
        let (a, b, f) = c.around(x);
        let (a, b) = (self.ink(a), self.ink(b));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)
    }

    fn paints(&self, l: &Line, x: f32, vis: f32) -> Paints {
        let body = self.mix(&l.color, x);
        let solid = matches!(l.kind, Kind::Smoke | Kind::Shard | Kind::Spray);
        let core = l.core.as_ref().map(|c| self.mix(c, x)).unwrap_or_else(|| {
            let w = if solid { 0.45 } else { 0.88 };
            [0, 1, 2, 3].map(|i| if i < 3 { body[i] + (1.0 - body[i]) * w } else { body[3] })
        });
        let edge = l.edge.as_ref().map(|c| self.mix(c, x)).unwrap_or_else(|| {
            // Darker and richer: the weaker channels go down more.
            let top = body[0].max(body[1]).max(body[2]).max(1e-3);
            [0, 1, 2, 3].map(|i| if i < 3 { body[i] * (0.3 + 0.35 * body[i] / top) } else { body[3] })
        });
        let f = |c: [f32; 4]| [c[0], c[1], c[2], c[3] * vis];
        Paints {
            core: f(core),
            body: f(body),
            edge: f(edge),
        }
    }

    fn spot(&self, name: &str, t: f64) -> Option<Spot> {
        let name = if name.is_empty() { "here" } else { name };
        self.stage
            .spot(name, t)
            .or_else(|| (name != "here").then(|| self.stage.spot("here", t)).flatten())
    }

    /// Moves where something was at `t` as far as its body has walked since:
    /// what drags behind a swing does not drag behind the walk.
    fn walk_on(&self, spot: &mut Spot, t: f64) {
        if let (Some(was), Some(is)) = (self.stage.spot("body", t), self.stage.spot("body", self.now)) {
            let walked = is.pos - was.pos;
            spot.pos += walked;
            spot.line = spot.line.map(|e| e.map(|p| p + walked));
        }
    }

    fn rel(&self, p: DVec3) -> Vec3 {
        (p - self.view.eye).as_vec3()
    }

    /// The settings every shape shares.
    fn quad(&self, it: &Item, shape: Shape) -> Quad {
        let l = it.l;
        let p = self.paints(l, it.x, it.val(&l.fade, 20));
        let boil = if l.boil > 0.0 { (self.age * l.boil).floor() } else { 0.0 };
        Quad {
            core: p.core,
            body: p.body,
            edge: p.edge,
            eaten: it.val(&l.eaten, 21),
            rough: it.val(&l.rough, 22),
            cells: l.cells,
            time: self.drawn * l.flow + it.dice.roll(23) * 10.0,
            width: it.val(&l.width, 24),
            points: it.num(&l.points, 25).round(),
            twist: it.val(&l.twist, 26),
            outline: l.outline,
            soft: l.soft,
            add: l.add,
            warp: it.val(&l.warp, 27) * it.s,
            aspect: 1.0,
            shape: shape as u32,
            flags: if l.on_top { ON_TOP } else { 0 } | if l.real { REAL } else { 0 },
            seed: it.dice.roll(28) * 97.0 + (boil * 7.31) % 89.0,
            ..Default::default()
        }
    }

    fn push(&self, mut q: Quad, corner: [Vec3; 4], fade: [f32; 4], uv: [[f32; 2]; 4], out: &mut Frame) {
        let seen = corner.iter().any(|c| c.dot(self.view.forward) > 0.02);
        let shown = q.core[3].max(q.body[3]).max(q.edge[3]) > 0.002 || q.warp != 0.0;
        if !seen || !shown || q.eaten >= 1.0 || corner.iter().any(|c| !c.is_finite()) {
            return;
        }
        for i in 0..4 {
            q.corner[i] = [corner[i].x, corner[i].y, corner[i].z, fade[i]];
        }
        q.uv = uv;
        if q.depth <= 0.0 {
            q.depth = ((corner[0] + corner[1] + corner[2] + corner[3]) * 0.25).length();
        }
        out.quads.push(q);
    }

    /// A rectangle round `mid` with half axes `u` and `v`.
    fn flat(&self, q: Quad, mid: Vec3, u: Vec3, v: Vec3, out: &mut Frame) {
        const UV: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        self.push(q, [mid - u - v, mid + u - v, mid + u + v, mid - u + v], [1.0; 4], UV, out);
    }

    /// A chain of quads. Each point: its two edges (v 0 and v 1), u, and how visible.
    fn ribbon(&self, mut q: Quad, pts: &[([Vec3; 2], f32, f32)], out: &mut Frame) {
        let Some((first, last)) = pts.first().zip(pts.last()) else { return };
        // One depth for all, so that nothing sorts between its pieces: the
        // same for all that run between the same two places.
        q.depth = ((first.0[0] + first.0[1] + last.0[0] + last.0[1]) * 0.25).length().max(1e-3);
        for w in pts.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            self.push(
                q,
                [a.0[0], b.0[0], b.0[1], a.0[1]],
                [a.2, b.2, b.2, a.2],
                [[a.1, 0.0], [b.1, 0.0], [b.1, 1.0], [a.1, 1.0]],
                out,
            );
        }
    }

    /// A ribbon of breadth `b(u)` along `pts`, turned to the eye.
    fn band(&self, mut q: Quad, pts: &[Vec3], b: impl Fn(f32) -> f32, out: &mut Frame) {
        let n = pts.len();
        if n < 2 {
            return;
        }
        let mut run = vec![0.0f32; n];
        for i in 1..n {
            run[i] = run[i - 1] + pts[i].distance(pts[i - 1]);
        }
        let len = run[n - 1].max(1e-4);
        q.aspect = len / b(0.5).max(1e-3);
        let mut side = self.view.up;
        let chain: Vec<_> = (0..n)
            .map(|i| {
                let along = pts[(i + 1).min(n - 1)] - pts[i.saturating_sub(1)];
                side = along.cross(pts[i]).try_normalize().unwrap_or(side);
                let u = run[i] / len;
                let w = side * (b(u) * 0.5);
                // v 1 is up in the picture when it runs to the right.
                ([pts[i] + w, pts[i] - w], u, 1.0)
            })
            .collect();
        self.ribbon(q, &chain, out);
    }

    /// 1 near the eye, 0 beyond `near`.
    fn notice(&self, p: DVec3, near: f32) -> f32 {
        let d = self.rel(p).length() / near.max(0.1);
        ((1.0 - d) * 2.0).clamp(0.0, 1.0)
    }
}

fn shape_of(k: Kind) -> Shape {
    match k {
        Kind::Glow => Shape::Glow,
        Kind::Ring => Shape::Ring,
        Kind::Star => Shape::Star,
        Kind::Flame => Shape::Flame,
        Kind::Smoke => Shape::Smoke,
        Kind::Spark => Shape::Streak,
        Kind::Slash => Shape::Slash,
        Kind::Trail => Shape::Trail,
        Kind::Beam => Shape::Beam,
        Kind::Bolt => Shape::Bolt,
        Kind::Shard => Shape::Shard,
        Kind::Orb => Shape::Orb,
        Kind::Crack => Shape::Crack,
        Kind::Lines => Shape::Lines,
        Kind::Gleam => Shape::Gleam,
        Kind::Spray => Shape::Spray,
        Kind::Bubble => Shape::Bubble,
        Kind::Curtain => Shape::Curtain,
        Kind::Crust => Shape::Crust,
        Kind::Pool => Shape::Pool,
        _ => Shape::Disc,
    }
}

fn show(c: &Ctx, mut it: Item, out: &mut Frame) {
    let l = it.l;
    let lone = l.count.hi <= 1.0 && l.rate == 0.0 && l.speed.is_none();
    let follow = l.follow.unwrap_or(lone);
    // Going along only partly: it is where the place was a little earlier.
    let late = if follow { it.a as f64 * (1.0 - l.along as f64) } else { 0.0 };
    let t = if follow { c.now - late } else { it.born };
    let Some(mut spot) = c.spot(&l.on, t) else { return };
    if late > 0.0 {
        c.walk_on(&mut spot, t);
    }
    if spot.height > 0.0 {
        it.h = spot.height;
    }
    if l.kind.is_screen() {
        return screen(c, &it, &spot, out);
    }
    let [f, u, r] = basis(&spot);
    // A place that travels: with the stretch, or with the life of one thing.
    let gone = if l.rate > 0.0 || l.every > 0.0 { it.share } else { it.x };
    let pos = [0, 1, 2].map(|i| {
        let p = it.num(&l.pos[i], 30 + i as u32);
        let to = l.pos_to.map_or(p, |t| it.num(&t[i], 30 + i as u32));
        (p + (to - p) * gone) * it.s
    });
    let mid = spot.pos + (f * pos[0] + u * pos[1] + r * pos[2]).as_dvec3();
    if l.kind == Kind::Figure {
        return figure(c, &it, &spot, t, pos, out);
    }

    // Where in the area it starts.
    let reach = it.num(&l.area, 33) * it.s;
    let any = it.dice.sphere(34);
    let turn = it.dice.roll(36) * std::f32::consts::TAU;
    let level = Vec3::new(turn.cos(), 0.0, turn.sin());
    let (off, out_dir) = match l.within {
        Within::Ball => (any * reach * it.dice.roll(37).cbrt(), any),
        Within::Shell => (any * reach, any),
        Within::Floor => (level * reach * it.dice.roll(37).sqrt(), level),
        Within::Rim => (level * reach, level),
        Within::Blade => match spot.line {
            Some([a, b]) => {
                // One after the other they fall in the widest gaps, so that
                // fire covers the whole blade without a hole.
                let along = (it.nth as f32 * 0.618_034 + it.dice.roll(38) * 0.1).fract();
                let end = |v: &crate::lang::Value, k| v.at(0.0, it.dice.roll(k), it.h);
                let (from, to) = (end(&l.from, 51), end(&l.reach, 52));
                let share = from + (to - from) * along;
                ((a.lerp(b, share as f64) - spot.pos).as_vec3() + any * reach * it.dice.roll(37), any)
            }
            None => (any * reach * it.dice.roll(37).cbrt(), any),
        },
        Within::Body => {
            let limbs = c.stage.limbs(body_of(&l.on), t);
            if limbs.is_empty() {
                let y = it.dice.roll(38) * it.h;
                (Vec3::Y * y + level * (it.h * 0.14 + reach), level)
            } else {
                let b = limbs[(it.dice.roll(38) * limbs.len() as f32) as usize % limbs.len()];
                let p = b.ends[0].lerp(b.ends[1], it.dice.roll(39) as f64);
                ((p - spot.pos).as_vec3() + any * (b.radius + reach), any)
            }
        }
    };

    // Which way it goes.
    let target = |name: &str, t: f64| c.stage.spot(if name.is_empty() { "target" } else { name }, t);
    let mut dir = match l.dir {
        Way::Out => out_dir,
        Way::In => -out_dir,
        Way::Up => Vec3::Y,
        Way::Down => Vec3::NEG_Y,
        Way::Ahead => c
            .stage
            .spot("ahead", t)
            .or_else(|| c.stage.spot("body", t))
            .map_or(spot.dir, |s| s.dir),
        Way::Forward => spot.dir,
        Way::Back => -spot.dir,
        Way::Front => spot.front,
        Way::Target => target(&l.to, t).map_or(spot.dir, |s| (s.pos - mid).as_vec3().normalize_or(spot.dir)),
        Way::Any => any,
        Way::Fixed(v) => (f * v[0] + u * v[1] + r * v[2]).normalize_or(f),
    };
    if l.spread > 0.0 {
        let cos = 1.0 - it.dice.roll(40) * (1.0 - l.spread.to_radians().cos());
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        let a = it.dice.roll(41) * std::f32::consts::TAU;
        let x = aside(dir);
        dir = dir * cos + (x * a.cos() + dir.cross(x) * a.sin()) * sin;
    }
    let speed = l.speed.map(|s| it.num(&s, 42) * it.s);
    let pull = Vec3::Y * (it.num(&l.rise, 43) * it.s);
    let place = |a: f32| -> Vec3 {
        let mut p = match (l.dir, speed) {
            (Way::In, None) => off * (1.0 - (a / it.a.max(1e-6) * it.x).min(1.0)),
            _ => off + fly(dir * speed.unwrap_or(0.0), pull, l.drag, a),
        };
        let orbit = it.num(&l.orbit, 44);
        if orbit != 0.0 {
            p = Quat::from_axis_angle(u, orbit.to_radians() * a) * p;
        }
        p
    };
    let mut flown = place(it.a);
    let mut a_now = it.a;
    if l.lands {
        let floor = c.stage.spot("ground", it.born).unwrap_or(spot).pos.y;
        let gap = |p: Vec3| mid.y + p.y as f64 - floor;
        if gap(flown) < 0.0 && gap(off) > 0.0 {
            let (mut lo, mut hi) = (0.0, it.a);
            for _ in 0..14 {
                let m = (lo + hi) * 0.5;
                if gap(place(m)) > 0.0 { lo = m } else { hi = m }
            }
            a_now = lo;
            flown = place(lo) + Vec3::Y * 0.02;
        }
    }
    let vel = {
        let d = 0.004;
        ((place(a_now + d) - place((a_now - d).max(0.0))) / d).normalize_or(dir)
    };
    let world = mid + flown.as_dvec3();
    let mut p = c.rel(world);
    if l.behind != 0.0 {
        let d = p.length().max(1e-3);
        p *= ((d + l.behind * it.s) / d).max(0.05);
    }

    // A lasting thing that is stopped shrinks away.
    let size = it.val(&l.size, 45) * it.s * if l.kind == Kind::Light { 1.0 } else { it.vis };
    if l.kind == Kind::Light {
        let col = c.mix(&l.color, it.x);
        let strength = it.val(&l.amount, 46) * it.vis * it.val(&l.fade, 20);
        if strength > 0.0 && size > 0.0 {
            out.lamps.push(Lamp {
                pos: world,
                radius: size,
                color: [col[0], col[1], col[2]],
                strength,
            });
        }
        return;
    }
    if size <= 0.0 {
        return;
    }
    let long = size * it.val(&l.stretch, 47);
    let mut q = c.quad(&it, shape_of(l.kind));
    let roll = l.turn.map_or(it.dice.roll(48) * 360.0, |t| it.num(&t, 48)) + it.num(&l.spin, 49) * a_now;
    let (rs, rc) = roll.to_radians().sin_cos();
    let eye = p.normalize_or(c.view.forward);

    match l.kind {
        Kind::Beam | Kind::Bolt => {
            let to = if l.to.is_empty() { None } else { target(&l.to, c.now) };
            let end = to.map_or(p + dir * it.num(&l.long, 50) * it.s, |s| {
                let mut e = s.pos;
                // A body: its middle, not its feet.
                if l.to == "target" && s.line.is_none() {
                    e.y += s.height as f64 * 0.6;
                }
                c.rel(e)
            });
            let (a, b) = (it.val(&l.from, 51), it.val(&l.reach, 52));
            if b <= a {
                return;
            }
            let (mut p0, mut p1) = (p.lerp(end, a), p.lerp(end, b));
            if let (Within::Blade, Some([root, tip])) = (l.within, spot.line) {
                // It is the blade: from the grip to the tip.
                let near = |p: Vec3| p * ((p.length() + l.behind * it.s) / p.length().max(1e-3)).max(0.05);
                p0 = near(c.rel(root.lerp(tip, a as f64)));
                p1 = near(c.rel(root.lerp(tip, b as f64)));
            }
            if l.kind == Kind::Beam {
                let n = 12;
                let pts: Vec<Vec3> = (0..=n).map(|i| p0.lerp(p1, i as f32 / n as f32)).collect();
                let wide = |u: f32| size * (1.0 + (l.open - 1.0) * (a + (b - a) * u));
                if l.face == Face::Ground {
                    // Lies on the floor.
                    q.aspect = p0.distance(p1) / size.max(1e-3);
                    let side = (p1 - p0).cross(Vec3::Y).normalize_or(Vec3::Z) * 0.5;
                    let chain: Vec<_> = pts
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let u = i as f32 / n as f32;
                            let (p, w) = (*p + Vec3::Y * 0.04, side * wide(u));
                            ([p + w, p - w], u, 1.0)
                        })
                        .collect();
                    c.ribbon(q, &chain, out);
                } else {
                    c.band(q, &pts, wide, out);
                }
            } else {
                let len = p0.distance(p1);
                let x = aside((p1 - p0).normalize_or(Vec3::Y));
                let y = (p1 - p0).normalize_or(Vec3::Y).cross(x);
                // Bends anew with each drawing.
                let beat = (c.age * if l.boil > 0.0 { l.boil } else { 12.0 }) as u32;
                let d = Dice::new(&[it.dice.0, beat]);
                let n = 7;
                let pts: Vec<Vec3> = (0..=n)
                    .map(|i| {
                        let f = i as f32 / n as f32;
                        let stray = if i == 0 || i == n { 0.0 } else { l.jag * len };
                        let (a, b) = (d.roll(i * 2) - 0.5, d.roll(i * 2 + 1) - 0.5);
                        p0.lerp(p1, f) + (x * a + y * b) * stray
                    })
                    .collect();
                q.seed += beat as f32 * 3.7 % 71.0;
                c.band(q, &pts, |_| size, out);
            }
        }
        Kind::Slash => {
            // An arc cut in the air round `mid`: size is its radius.
            let arc = it.num(&l.arc, 53);
            let tilt = it.num(&l.tilt, 54).to_radians();
            let (from, reach) = (it.val(&l.from, 51), it.val(&l.reach, 52));
            if reach <= from {
                return;
            }
            let width = it.val(&l.width, 24);
            let share = if width > 0.0 { width } else { 0.45 };
            q.width = 0.0;
            // Level: swings from the left to the right in front; tilt lifts the right side.
            let side = r * tilt.cos() + u * tilt.sin();
            // A place without a facing: forward is level.
            let ahead = if l.dir == Way::Forward && dir.y.abs() > 0.99 { f } else { dir };
            let (ahead, side) = if l.face == Face::Ground {
                let ahead = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::X);
                (ahead, ahead.cross(Vec3::Y) * tilt.cos() + Vec3::Y * tilt.sin())
            } else {
                (ahead, (side - ahead * side.dot(ahead)).normalize_or(aside(ahead)))
            };
            // Turns in its own plane.
            let (ahead, side) = (ahead * rc + side * rs, side * rc - ahead * rs);
            let n = ((arc.abs() * (reach - from) / 3.0).ceil() as usize).clamp(8, 120);
            let radius = size;
            q.aspect = radius * (arc.abs() * (reach - from)).to_radians() / (radius * share).max(1e-3);
            let pts: Vec<_> = (0..=n)
                .map(|i| {
                    let g = i as f32 / n as f32;
                    let a = ((from + (reach - from) * g) - 0.5) * arc.to_radians();
                    let d = ahead * a.cos() + side * a.sin();
                    ([p + d * radius * (1.0 - share), p + d * radius], g, 1.0)
                })
                .collect();
            c.ribbon(q, &pts, out);
        }
        Kind::Spark => {
            q.aspect = (long / size).max(1.0);
            // Its head is where it is; it never reaches back past its start.
            let len = long.min((a_now * speed.unwrap_or(1e6)).max(size));
            let side = vel.cross(eye).normalize_or(c.view.up) * size * 0.5;
            c.flat(q, p - vel * len * 0.5, vel * len * 0.5, side, out);
        }
        _ => {
            q.aspect = long / size;
            let (x, y) = match l.face {
                Face::Eye => (c.view.right, c.view.up),
                Face::Ground => (Vec3::X, Vec3::Z),
                Face::Dir => {
                    // Seen edge-on a hoop is a line: it leans to the eye a little.
                    let k = dir.dot(eye);
                    let lean = if k.abs() < 0.24 {
                        eye * (0.24f32.copysign(k) - k)
                    } else {
                        Vec3::ZERO
                    };
                    let dir = (dir + lean).normalize_or(dir);
                    let x = aside(dir);
                    (x, x.cross(dir))
                }
                Face::Stand => {
                    let x = eye.cross(dir).normalize_or(c.view.right);
                    (x, dir)
                }
            };
            let (x, y) = if l.face == Face::Stand {
                // Leans in the picture by its turn, from its root.
                let lean = x * rs + y * rc;
                (x * rc - y * rs, lean)
            } else {
                (x * rc + y * rs, y * rc - x * rs)
            };
            let half = y * long * 0.5;
            let lift = if l.face == Face::Ground { Vec3::Y * 0.04 } else { Vec3::ZERO };
            let mid = if l.face == Face::Stand { p + half } else { p + lift };
            c.flat(q, mid, x * size * 0.5, half, out);
        }
    }
}

fn body_of(on: &str) -> &str {
    if on == "target" { "target" } else { "body" }
}

/// A body drawn from energy: each limb a band, a flame, a bolt.
fn figure(c: &Ctx, it: &Item, spot: &Spot, t: f64, pos: [f32; 3], out: &mut Frame) {
    let l = it.l;
    let name = body_of(&l.on);
    let ago = l.ago as f64;
    let limbs = c.stage.limbs(name, t - ago);
    let Some(feet) = c.stage.spot(name, t - ago) else { return };
    let [f, u, r] = basis(spot);
    let grow = it.val(&l.size, 45) * it.s;
    let away = 1.0 - it.vis;
    let shift = f * pos[0] + u * pos[1] + r * pos[2];
    let move_to = |p: DVec3| {
        let v = c.rel(feet.pos + (p - feet.pos) * grow as f64) + shift;
        let d = v.length().max(1e-3);
        v * ((d + l.behind * it.s) / d).max(0.05)
    };
    let shape = shape_of(l.of);
    for (i, b) in limbs.iter().enumerate() {
        let mut q = c.quad(it, shape);
        q.eaten = q.eaten.max(away);
        q.seed += i as f32 * 5.3;
        let (p0, p1) = (move_to(b.ends[0]), move_to(b.ends[1]));
        let breadth = b.radius * 2.0 * grow * (1.0 + 0.6 * q.rough);
        let along = (p1 - p0).normalize_or(Vec3::Y);
        let cap = along * breadth * 0.45;
        match shape {
            Shape::Flame => {
                // Flames root in the limb and lick up.
                for (k, g) in [0.1f32, 0.5, 0.9].into_iter().enumerate() {
                    let p = p0.lerp(p1, g);
                    let x = p.normalize_or(c.view.forward).cross(Vec3::Y).normalize_or(c.view.right);
                    let half = Vec3::Y * breadth * 1.25;
                    q.seed += k as f32 * 3.1;
                    q.aspect = 1.6;
                    c.flat(q, p - Vec3::Y * breadth * 0.5 + half, x * breadth * 0.8, half, out);
                }
            }
            Shape::Smoke | Shape::Glow => {
                for g in [0.0f32, 0.5, 1.0] {
                    q.seed += 2.7;
                    c.flat(q, p0.lerp(p1, g), c.view.right * breadth * 0.8, c.view.up * breadth * 0.8, out);
                }
            }
            _ => c.band(q, &[p0 - cap, p0.lerp(p1, 0.5), p1 + cap], |_| breadth, out),
        }
    }
}

/// Ribbons that follow where something was.
fn trail(c: &Ctx, l: &Line, li: usize, out: &mut Frame) {
    let start = c.play.start;
    let born = start + l.t0 as f64;
    if c.now < born {
        return;
    }
    // A line without a stretch follows as long as the effect lasts.
    let mut end = if l.t1 > l.t0 {
        start + l.t1 as f64
    } else if c.flare.loops {
        f64::MAX
    } else {
        start + (c.flare.seconds - l.life.hi as f64).max(l.t0 as f64)
    };
    if let Some(s) = c.play.stop {
        end = end.min(s);
    }
    let after = (c.now - end).max(0.0) as f32;
    let x = after / l.life.hi.max(1e-3);
    if x >= 1.0 {
        return;
    }
    let head = c.now.min(end);
    let dice = Dice::new(&[c.play.seed, li as u32 + 1, l.seed]);
    let long = l.long.pick(dice.roll(1), 1.0) as f64;
    // Once it is over, its tail catches up.
    let tail = (head - long * (1.0 - x as f64)).max(born);
    if head - tail < 0.004 {
        return;
    }
    let mut it = Item {
        l,
        a: after,
        x,
        dice,
        h: HEIGHT,
        s: c.play.scale * l.scale,
        vis: 1.0,
        born,
        share: 0.0,
        nth: 0,
    };
    let n = (((head - tail) * 120.0).ceil() as usize).clamp(4, 60);
    let mut spots = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = tail + (head - tail) * i as f64 / n as f64;
        if let Some(mut s) = c.spot(&l.on, t) {
            if l.follow == Some(true) {
                c.walk_on(&mut s, t);
            }
            spots.push(s);
        }
    }
    let Some(last) = spots.last() else { return };
    if last.height > 0.0 {
        it.h = last.height;
    }
    let q = c.quad(&it, shape_of(l.kind));
    let back = |p: Vec3| {
        let d = p.length().max(1e-3);
        p * ((d + l.behind * it.s) / d).max(0.05)
    };
    let offset = |s: &Spot| {
        let [f, u, r] = basis(s);
        let p = [0, 1, 2].map(|i| it.num(&l.pos[i], 30 + i as u32) * it.s);
        (f * p[0] + u * p[1] + r * p[2]).as_dvec3()
    };
    let edged = l.kind == Kind::Slash && spots.iter().all(|s| s.line.is_some());
    if !edged {
        let size = it.val(&l.size, 45) * it.s;
        let mut pts: Vec<Vec3> = spots
            .iter()
            .map(|s| back(c.rel(s.line.map_or(s.pos, |e| e[1]) + offset(s))))
            .collect();
        pts.dedup_by(|a, b| a.distance(*b) < 0.004);
        c.band(q, &smooth(&pts), |u| size * (0.25 + 0.75 * u), out);
        return;
    }
    // The blade itself paints: from part way up to its tip, and `size` past it.
    let share = if l.width.most() > 0.0 { it.val(&l.width, 24) } else { 0.75 };
    let mut q = q;
    q.width = 0.0;
    let past = it.val(&l.size, 45) * it.s;
    let ends: Vec<[Vec3; 2]> = spots
        .iter()
        .filter_map(|s| {
            let [a, b] = s.line?;
            let o = offset(s);
            let tip = b + (b - a).normalize_or(DVec3::Y) * past as f64;
            Some([back(c.rel(b.lerp(a, share as f64) + o)), back(c.rel(tip + o))])
        })
        .collect();
    let tips = smooth(&ends.iter().map(|e| e[1]).collect::<Vec<_>>());
    let roots = smooth(&ends.iter().map(|e| e[0]).collect::<Vec<_>>());
    let len: f32 = tips.windows(2).map(|w| w[0].distance(w[1])).sum();
    if len < 0.05 {
        return;
    }
    q.aspect = len / tips[0].distance(roots[0]).max(1e-3);
    let mut run = 0.0;
    let chain: Vec<_> = (0..tips.len())
        .map(|i| {
            if i > 0 {
                run += tips[i].distance(tips[i - 1]);
            }
            ([roots[i], tips[i]], run / len, 1.0)
        })
        .collect();
    c.ribbon(q, &chain, out);
}

/// Pieces between two samples of a ribbon.
const FINE: usize = 3;

/// Rounds the corners a frame rate leaves in a fast swing.
fn smooth(p: &[Vec3]) -> Vec<Vec3> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let n = p.len();
    let mut q = p.to_vec();
    for i in 1..n - 1 {
        q[i] = p[i] * 0.5 + (p[i - 1] + p[i + 1]) * 0.25;
    }
    // A curve through them, finer where it turns.
    let mut out = vec![q[0]];
    for i in 0..n - 1 {
        let (a, b) = (q[i], q[i + 1]);
        let (before, after) = (q[i.saturating_sub(1)], q[(i + 2).min(n - 1)]);
        for k in 1..=FINE {
            let t = k as f32 / FINE as f32;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                (a * 2.0 + (b - before) * t + (before * 2.0 - a * 5.0 + b * 4.0 - after) * t2 + (a * 3.0 - before - b * 3.0 + after) * t3)
                    * 0.5,
            );
        }
    }
    out
}

fn screen(c: &Ctx, it: &Item, spot: &Spot, out: &mut Frame) {
    let l = it.l;
    let mut k = c.notice(spot.pos, l.near) * it.vis;
    if l.kind == Kind::Backdrop && k > 0.0 {
        // Near enough to see it at all is near enough to see it whole.
        k = 1.0;
    }
    let amount = it.val(&l.amount, 46) * k;
    if amount <= 0.0 {
        return;
    }
    let mut mid = spot.pos;
    if spot.line.is_none() && !l.on.is_empty() {
        mid.y += spot.height as f64 * 0.55;
    }
    let centre = c.view.project(mid).unwrap_or([0.5; 2]).map(|v| v.clamp(-0.5, 1.5));
    if out.bodies.is_empty() && (l.bodies.is_some() || (l.kind == Kind::Dim && l.keep == Keep::Body)) {
        out.bodies = Stick::all(&c.stage.bodies(c.now), c.view.eye);
    }
    let s = &mut out.screen;
    let col = c.mix(&l.color, it.x);
    let rate = match l.paint {
        Paint::Burst if l.boil < 0.0 => 12.0,
        _ => l.boil,
    };
    let boil = if rate > 0.0 { (c.age * rate).floor() } else { 0.0 };
    match l.kind {
        Kind::Flash => {
            let a = (amount * col[3]).min(1.0);
            let keep = s.flash[3] * (1.0 - a);
            let total = a + keep;
            if total > 0.0 {
                for (f, c) in s.flash.iter_mut().zip(&col[..3]) {
                    *f = (c * a + *f * keep) / total;
                }
                s.flash[3] = total;
            }
        }
        Kind::Impact if amount >= s.impact => {
            s.impact = amount.min(1.0);
            let (i, p) = (c.ink(l.ink), c.ink(l.paper));
            s.ink = [i[0], i[1], i[2]];
            s.paper = [p[0], p[1], p[2]];
            s.cut = l.cut;
            s.bodies = l.bodies.map_or([0.0; 4], |b| {
                let b = c.ink(b);
                [b[0], b[1], b[2], 1.0]
            });
            s.keep = (l.keep == Keep::Effects) as u8 as f32;
        }
        Kind::Backdrop => {
            let ahead = match l.dir {
                // Sparks rise unless told otherwise.
                Way::Ahead if l.paint == Paint::Embers => Vec3::Y,
                Way::Ahead => c
                    .stage
                    .spot("ahead", c.now)
                    .or_else(|| c.stage.spot("body", c.now))
                    .map_or(spot.dir, |s| s.dir),
                Way::Up => Vec3::Y,
                Way::Down => Vec3::NEG_Y,
                Way::Back => -spot.dir,
                Way::Front => spot.front,
                Way::Target => c.stage.spot("target", c.now).map_or(spot.dir, |s| (s.pos - spot.pos).as_vec3()),
                Way::Fixed(v) => {
                    let [f, u, r] = basis(spot);
                    f * v[0] + u * v[1] + r * v[2]
                }
                _ => spot.dir,
            };
            // Straight into the picture there is no way in it: to the right.
            let way = Vec2::new(ahead.dot(c.view.right), ahead.dot(c.view.up));
            let way = if way.length() > 0.2 * ahead.length() {
                way.normalize()
            } else {
                Vec2::X
            };
            let turn = l.turn.map_or(0.0, |t| it.num(&t, 48)).to_radians();
            let way = Vec2::from_angle(turn).rotate(way);
            let p = c.paints(l, it.x, 1.0);
            let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
            let mut new = Painting {
                kind: l.paint as u32,
                full: false,
                core: rgb(p.core),
                body: rgb(p.body),
                edge: rgb(p.edge),
                reach: it.val(&l.reach, 52),
                eaten: it.val(&l.eaten, 21),
                fade: (it.val(&l.fade, 20) * p.body[3]).min(1.0),
                centre,
                way: way.into(),
                time: c.drawn * l.flow,
                seed: it.dice.roll(28) * 97.0 + (boil * 7.31) % 89.0,
                points: it.num(&l.points, 25).round(),
                rough: it.val(&l.rough, 22),
                hole: l.hole,
            };
            new.full = new.reach >= 1.0 && new.eaten <= 0.0 && new.fade >= 1.0;
            if new.reach <= 0.0 || new.eaten >= 1.0 || new.fade <= 0.0 {
                return;
            }
            // The one that covers more wins; the later of two alike.
            if s.backdrop.is_none_or(|old| new.full || !old.full) {
                s.backdrop = Some(new);
            }
            if !new.full {
                let more = Stick::all(&c.stage.stay(c.now), c.view.eye);
                out.stay.extend(more);
            }
        }
        Kind::Dim => {
            if amount >= s.dim {
                s.spare = (l.keep == Keep::Body) as u8 as f32;
            }
            s.dim = s.dim.max(amount.min(1.0));
        }
        Kind::Blur => {
            if amount > s.blur {
                s.centre = centre;
            }
            s.blur = s.blur.max(amount);
        }
        Kind::Split => s.split = s.split.max(amount),
        Kind::Focus if amount >= s.lines[3] => {
            s.lines = [col[0], col[1], col[2], (amount * col[3]).min(1.0)];
            s.hole = l.hole;
            s.lines_seed = boil + it.dice.roll(60) * 50.0;
            s.centre = centre;
        }
        Kind::Shake => {
            // Quick and uneven, but smooth between two pictures.
            let t = (c.now - it.born) as f32;
            let life = l.life.hi.max(1e-3);
            let raw = l.amount.at((t / life).min(1.0), it.dice.roll(46), it.h) * k;
            let w = |f: f32, p: u32| (t * f * std::f32::consts::TAU + it.dice.roll(p) * std::f32::consts::TAU).sin();
            s.shake[0] += raw * (w(13.0, 61) * 0.65 + w(21.0, 62) * 0.35);
            s.shake[1] += raw * (w(15.0, 63) * 0.65 + w(23.0, 64) * 0.35);
            s.shake[2] += raw * 0.6 * w(9.0, 65);
        }
        _ => {}
    }
}
