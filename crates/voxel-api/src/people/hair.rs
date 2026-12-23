//! Hair as ribbons with strands painted on them, combed over the head they
//! grow on.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::smooth::Rod;
use voxel_human::Figure;

use super::shape::{Corner, Rays, Shell};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Hair {
    /// Shaved.
    None,
    /// Short all over, a little longer on top.
    #[default]
    Crop,
    /// Combed back over the head.
    Swept,
    /// Down to the jaw.
    Bob,
    /// Falls over the shoulders.
    Long,
    /// Combed back and tied, the rest hangs down.
    Ponytail,
    /// Combed up and tied in a knot at the back.
    Bun,
    /// A samurai's: combed up into a small knot on top.
    Topknot,
}

impl Hair {
    pub fn length(self) -> f32 {
        match self {
            Hair::None => 0.0,
            Hair::Crop => 0.045,
            Hair::Swept => 0.13,
            Hair::Bob => 0.24,
            Hair::Long => 0.46,
            Hair::Ponytail => 0.42,
            Hair::Bun => 0.05,
            Hair::Topknot => 0.10,
        }
    }
    fn tied(self) -> bool {
        matches!(self, Hair::Ponytail | Hair::Bun | Hair::Topknot)
    }
}

const ROUND: usize = 96;
const UP: usize = 48;

/// The shape of the head under the hair.
pub struct Skull {
    pub mid: Vec3,
    /// 1 for a head 21 cm from chin to crown.
    pub size: f32,
    far: Vec<f32>,
}

/// Where hair starts, degrees up from the head's middle, by the turn from
/// the front.
const LINE: [(f32, f32); 11] = [
    (0.0, 33.0),
    (22.0, 33.5),
    (40.0, 28.0),
    (54.0, 17.0),
    (64.0, 3.0),
    (74.0, -12.0),
    (82.0, 0.0),
    (96.0, 8.0),
    (112.0, -14.0),
    (135.0, -36.0),
    (180.0, -44.0),
];

fn turn_up(d: Vec3) -> (f32, f32) {
    (d.z.atan2(d.x), d.y.clamp(-1.0, 1.0).asin())
}

pub fn dir(turn: f32, up: f32) -> Vec3 {
    let (t, u) = (turn.to_radians(), up.to_radians());
    Vec3::new(u.cos() * t.cos(), u.sin(), u.cos() * t.sin())
}

impl Skull {
    pub fn new(f: &Figure) -> Skull {
        let at = |n: &str| f.find(n).map(|i| f.joints[i].bound).unwrap_or(Vec3::ZERO);
        let eye = (at("eye_l") + at("eye_r")) * 0.5;
        let skin = &f.part("skin").expect("skin").levels[0];
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for i in skin.iter().flatten() {
            let p = f.at[*i as usize];
            if p.y > eye.y + 0.02 {
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        let size = (hi.y - eye.y) / 0.106;
        let mid = Vec3::new((lo.x + hi.x) * 0.5, eye.y + 0.02 * size, 0.0);
        let rays = Rays::new(skin.iter().map(|t| t.map(|i| f.at[i as usize])).collect());
        let mut far = vec![0.09 * size; ROUND * (UP + 1)];
        for u in 0..=UP {
            for t in 0..ROUND {
                let d = dir(t as f32 * 360.0 / ROUND as f32, -90.0 + 180.0 * u as f32 / UP as f32);
                if let Some(k) = rays.first(mid, d, 0.3) {
                    far[u * ROUND + t] = k;
                }
            }
        }
        Skull { mid, size, far }
    }

    /// From the head's middle to the skin along `d`.
    pub fn far(&self, d: Vec3) -> f32 {
        let (t, u) = turn_up(d);
        let x = (t / std::f32::consts::TAU).rem_euclid(1.0) * ROUND as f32;
        let y = (u / std::f32::consts::PI + 0.5) * UP as f32;
        let (x0, y0) = (x.floor(), y.floor().min(UP as f32 - 1.0));
        let (fx, fy) = (x - x0, y - y0);
        let g = |x: usize, y: usize| self.far[y * ROUND + x % ROUND];
        let (i, j) = (x0 as usize, y0 as usize);
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        l(l(g(i, j), g(i + 1, j), fx), l(g(i, j + 1), g(i + 1, j + 1), fx), fy)
    }

    /// Degrees inside the hairline.
    pub fn grows(&self, p: Vec3) -> f32 {
        let d = (p - self.mid).normalize_or(Vec3::Y);
        let (t, u) = turn_up(d);
        let (t, u) = (t.to_degrees().abs(), u.to_degrees());
        let k = LINE.windows(2).find(|w| t <= w[1].0).unwrap_or(&LINE[9..11]);
        let s = (t - k[0].0) / (k[1].0 - k[0].0);
        u - (k[0].1 + (k[1].1 - k[0].1) * s)
    }
}

struct Dice(u32);
impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut h = self.0;
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 13;
        (h & 0xff_ffff) as f32 / 16_777_216.0
    }
    fn both(&mut self) -> f32 {
        self.roll() * 2.0 - 1.0
    }
}

struct Maker<'a> {
    skull: &'a Skull,
    rods: Vec<Rod>,
    head: u8,
    neck: u8,
    chest: u8,
    /// A joint of the rig that swings the tail, all of it.
    mane: Option<u8>,
    neck_y: f32,
    chest_y: f32,
    out: Shell,
}

impl Maker<'_> {
    /// Out of the head and the body, `off` clear of them.
    fn clear(&self, p: Vec3, off: f32) -> Vec3 {
        let mut p = p;
        let v = p - self.skull.mid;
        if v.y > -0.085 * self.skull.size {
            let d = v.normalize_or(Vec3::Y);
            let r = self.skull.far(d) + off;
            if v.length() < r {
                p = self.skull.mid + d * r;
            }
        }
        for r in &self.rods {
            let ab = r.b - r.a;
            let q = r.a + ab * ((p - r.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
            let v = p - q;
            let need = r.r * 1.04 + off;
            if v.length() < need {
                p = q + v.normalize_or(Vec3::NEG_X) * need;
            }
        }
        p
    }

    /// Falls from a root: first the way it is combed, then down.
    fn fall(&self, root: Vec3, comb: Vec3, long: f32, off: f32, lift: f32, weight: f32) -> Vec<Vec3> {
        // About a bend every 3 cm.
        let n = ((long / 0.032) as usize).clamp(4, 14);
        let step = long / n as f32;
        let up = (root - self.skull.mid).normalize_or(Vec3::Y);
        let mut d = (up * lift + comb).normalize_or(up);
        let mut p = root - up * 0.002;
        let mut out = vec![p];
        for i in 0..n {
            let t = i as f32 / n as f32;
            d = (d + Vec3::NEG_Y * (weight * step * (0.35 + t)) + comb * (0.25 * (1.0 - t))).normalize_or(d);
            let near = (p - self.skull.mid).normalize_or(Vec3::Y);
            // Lies down on what is under it.
            let q = self.clear(
                p + d * step - near * step * 0.1,
                off * (0.3 + 0.7 * ((i + 1) as f32 / 4.0).min(1.0)),
            );
            d = (q - p).normalize_or(d);
            p = q;
            out.push(p);
        }
        out
    }

    fn weights(&self, y: f32) -> ([u8; 4], [f32; 4]) {
        if let Some(j) = self.mane {
            return ([j, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
        }
        let low = self.skull.mid.y - 0.10 * self.skull.size;
        let a = ((low - y) / (low - self.neck_y).max(0.01)).clamp(0.0, 1.0);
        let b = ((self.neck_y - y) / (self.neck_y - self.chest_y).max(0.01) * 3.0).clamp(0.0, 1.0);
        let head = 1.0 - a * 0.6;
        let chest = b * 0.55;
        let head = head * (1.0 - chest);
        (
            [self.head, self.neck, self.chest, 0],
            [head, (1.0 - head - chest).max(0.0), chest, 0.0],
        )
    }

    /// `kind`: 0 full to 3 loose. `out_from`: what the ribbon lies round.
    #[allow(clippy::too_many_arguments)]
    fn ribbon(
        &mut self,
        path: &[Vec3],
        wide: impl Fn(f32) -> f32,
        kind: u32,
        light: f32,
        open: (f32, f32),
        round: impl Fn(Vec3) -> Vec3,
        flip: bool,
    ) {
        let n = path.len();
        let first = self.out.corners.len() as u32;
        let mut side = Vec3::ZERO;
        for i in 0..n {
            let t = i as f32 / (n - 1) as f32;
            let along = (path[(i + 1).min(n - 1)] - path[i.saturating_sub(1)]).normalize_or(Vec3::NEG_Y);
            let up = round(path[i]);
            let s = along.cross(up).normalize_or(side);
            side = if s.dot(side) < 0.0 { -s } else { s };
            let normal = side.cross(along).normalize_or(up);
            let normal = if normal.dot(up) < 0.0 { -normal } else { normal };
            let (joint, weight) = self.weights(path[i].y);
            for k in [-1.0f32, 1.0] {
                let u = if flip { -k } else { k };
                self.out.corners.push(Corner {
                    at: path[i] + side * (k * wide(t) * 0.5) - normal * (wide(t) * 0.10),
                    normal: (up + normal * 0.25 + side * (k * 0.10)).normalize(),
                    tangent: along.extend(1.0),
                    uv: Vec2::new((kind as f32 + 0.5 + u * 0.45) * 0.25, t * 0.98 + 0.01),
                    joint,
                    weight,
                    tint: Vec3::splat(light),
                    open: open.0 + (open.1 - open.0) * (t * 2.0).min(1.0),
                });
            }
        }
        for i in 0..n as u32 - 1 {
            let a = first + i * 2;
            self.out.faces.extend([[a, a + 1, a + 2], [a + 1, a + 3, a + 2]]);
        }
    }
}

/// Roots evenly over the scalp, always the same ones.
fn roots(f: &Figure, s: &Skull, many: usize, dice: &mut Dice) -> Vec<Vec3> {
    let mut sum = 0.0;
    let list: Vec<([Vec3; 3], f32)> = f.part("skin").expect("skin").levels[0]
        .iter()
        .map(|t| t.map(|i| f.at[i as usize]))
        .filter(|t| {
            let c = (t[0] + t[1] + t[2]) / 3.0;
            let v = c - s.mid;
            // The skull, not the ears.
            c.y > s.mid.y - 0.12 && s.grows(c) > -2.0 && v.length() < s.far(v.normalize_or(Vec3::Y)) + 0.004
        })
        .map(|t| {
            sum += (t[1] - t[0]).cross(t[2] - t[0]).length();
            (t, sum)
        })
        .collect();
    let mut out = Vec::with_capacity(many);
    let mut tries = 0;
    while out.len() < many && tries < many * 20 && !list.is_empty() {
        tries += 1;
        let g = dice.roll() * sum;
        let t = &list[list.partition_point(|t| t.1 < g).min(list.len() - 1)].0;
        let (a, b) = (dice.roll(), dice.roll());
        let (a, b) = if a + b > 1.0 { (1.0 - a, 1.0 - b) } else { (a, b) };
        let p = t[0] + (t[1] - t[0]) * a + (t[2] - t[0]) * b;
        // Thinner toward the line, so that it has no hard edge.
        if s.grows(p) > dice.roll() * 3.0 {
            out.push(p);
        }
    }
    out
}

/// Where a tail or a knot is tied, for styles that have one.
pub fn knot(s: &Skull, style: Hair) -> Option<Vec3> {
    let up = match style {
        Hair::Topknot => 62.0,
        Hair::Bun => 26.0,
        Hair::Ponytail => 22.0,
        _ => return None,
    };
    let to = dir(180.0, up);
    Some(s.mid + to * (s.far(to) + 0.010 * s.size))
}

/// `level` 0 is the fullest; farther away fewer and wider ribbons.
pub fn grow(f: &Figure, s: &Skull, style: Hair, long: f32, level: usize) -> Shell {
    if style == Hair::None {
        return Shell::default();
    }
    let (share, wider) = [(1.0, 1.0), (0.42, 1.7), (0.16, 2.8), (0.07, 4.2)][level.min(3)];
    let id = |n: &str| f.find(n).unwrap_or(0) as u8;
    let y = |n: &str| f.find(n).map_or(0.0, |i| f.joints[i].bound.y);
    let still = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    let mut m = Maker {
        skull: s,
        // Without the head's own rod.
        rods: {
            let mut r = super::rods(f, &still);
            r.pop();
            r
        },
        head: id("head"),
        neck: id("neck"),
        chest: id("chest"),
        mane: None,
        neck_y: y("neck"),
        chest_y: y("chest"),
        out: Shell::default(),
    };
    let k = s.size;
    let mut dice = Dice(7);
    let count = |n: f32| (n * share) as usize;
    let mid = s.mid;
    let round = move |p: Vec3| (p - mid).normalize_or(Vec3::Y);
    if style.tied() {
        let (turn, up) = match style {
            Hair::Topknot => (180.0, 62.0),
            Hair::Bun => (180.0, 26.0),
            _ => (180.0, 22.0),
        };
        let to = dir(turn, up);
        let knot = mid + to * (s.far(to) + 0.010 * k);
        let list = roots(f, s, count(620.0), &mut dice);
        for (i, r) in list.iter().enumerate() {
            let a = round(*r);
            let layer = i as f32 / list.len() as f32;
            let edge = (s.grows(*r) / 14.0).clamp(0.0, 1.0);
            let off = (0.0015 + 0.0075 * layer * edge) * k;
            let puff = (0.002 + 0.007 * layer) * k * edge;
            let n = 14;
            let side = dice.both() * 0.05;
            let path: Vec<Vec3> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    // Along the head, bowing down a little before the knot.
                    let d = a.lerp(to, t * t * (3.0 - 2.0 * t) * 0.5 + t * 0.5).normalize_or(to);
                    let d = (d + Vec3::new(0.0, -0.10, side) * (4.0 * t * (1.0 - t)) * (1.0 - up / 90.0)).normalize_or(to);
                    let lift = off * (t * 7.0).min(1.0) + puff * (std::f32::consts::PI * t).sin() + 0.011 * k * t.powi(4);
                    mid + d * (s.far(d) + lift)
                })
                .collect();
            let light = 0.88 + 0.24 * dice.roll();
            // Whole ribbons would start as a row of blocks at the line.
            let kind = if edge < 0.2 {
                2
            } else if layer < 0.55 {
                0
            } else {
                1 + (dice.roll() * 1.6) as u32
            };
            let wide = (0.013 + 0.007 * dice.roll()) * wider * k;
            m.ribbon(
                &path,
                |t| wide * (1.0 - 0.62 * t * t),
                kind,
                light,
                (0.9, 0.9),
                round,
                dice.roll() < 0.5,
            );
        }
        // Short soft hairs along the line.
        let list = roots(f, s, count(1500.0), &mut dice);
        for r in list.iter().filter(|r| s.grows(**r) < 3.5) {
            let a = round(*r);
            let comb = (to - a * a.dot(to)).normalize_or(Vec3::Y) + Vec3::new(0.0, dice.both() * 0.5, dice.both() * 0.5);
            let long = (0.02 + 0.025 * dice.roll()) * k;
            let path = m.fall(*r, comb, long, 0.0015, 0.25, 0.5);
            m.ribbon(&path, |_| 0.006 * wider * k, 3, 0.9, (0.9, 0.9), round, dice.roll() < 0.5);
        }
        if style == Hair::Ponytail {
            m.mane = f.find("mane").map(|j| j as u8);

            for i in 0..count(150.0) {
                let v = Vec3::new(dice.both(), dice.both(), dice.both()).normalize_or(Vec3::Z);
                let from = knot + to * 0.012 * k + v * 0.009 * k;
                let comb = (to * 1.2 + v * 0.35 + Vec3::Y * 0.15).normalize_or(to);
                let layer = i as f32 / (150.0 * share);
                let far = long * (0.75 + 0.3 * dice.roll());
                let path = if m.mane.is_some() {
                    // A bundle: thickest a third of the way down.
                    let v = Vec3::new(v.x, 0.0, v.z) * (0.4 + 0.6 * layer);
                    (0..=12)
                        .map(|i| {
                            let t = i as f32 / 12.0;
                            let thick = 0.007 + 0.034 * (std::f32::consts::PI * t.powf(0.6)).sin() + 0.006 * t;
                            let out = to * (0.012 + 0.045 * (1.0 - (-t * 7.0).exp()));
                            knot + (out + v * thick) * k + Vec3::NEG_Y * (far * t - 0.012 * (1.0 - t))
                        })
                        .collect()
                } else {
                    m.fall(from, comb, far, 0.006 + 0.022 * layer, 0.0, 30.0)
                };
                let wide = (0.014 + 0.012 * dice.roll()) * wider * k;
                let c = knot;
                m.ribbon(
                    &path,
                    |t| wide * (0.6 + 1.6 * t * (1.0 - t) + 0.2 * t),
                    1 + (layer * 2.2) as u32,
                    0.7 + 0.5 * dice.roll(),
                    (0.5, 0.55 + 0.45 * layer),
                    move |p| (Vec3::new(p.x - c.x - 0.02, 0.0, p.z * 1.4)).normalize_or(Vec3::NEG_X),
                    dice.roll() < 0.5,
                );
            }
        } else {
            // The knot: ribbons wound round a flat ball.
            let big = if style == Hair::Bun { 0.036 } else { 0.024 } * k;
            let c = knot + to * big * 0.62;
            let flat = |v: Vec3| v - to * v.dot(to) * 0.28;
            for i in 0..count(120.0) {
                let layer = (i as f32 / (120.0 * share)).sqrt();
                let axis = (to + Vec3::new(dice.both(), dice.both(), dice.both()) * 0.75).normalize_or(to);
                let x = axis.any_orthonormal_vector();
                let z = axis.cross(x);
                let (from, sweep) = (dice.roll() * std::f32::consts::TAU, 3.2 + 1.6 * dice.roll());
                let tilt = dice.both() * 0.55;
                let r = big * (0.80 + 0.20 * layer);
                let path: Vec<Vec3> = (0..=14)
                    .map(|i| {
                        let a = from + sweep * i as f32 / 14.0;
                        let h = tilt + 0.25 * (a * 0.5).sin();
                        c + flat((x * a.cos() + z * a.sin()) * h.cos() + axis * h.sin()) * r
                    })
                    .collect();
                let wide = big * (0.45 + 0.3 * dice.roll()) * wider.min(1.6);
                let kind = if layer < 0.75 { 0 } else { 1 };
                m.ribbon(
                    &path,
                    |t| wide * (0.55 + 1.8 * t * (1.0 - t)),
                    kind,
                    0.7 + 0.5 * dice.roll(),
                    (0.55 + 0.4 * layer, 0.55 + 0.4 * layer),
                    move |p| (p - c).normalize_or(Vec3::Y),
                    dice.roll() < 0.5,
                );
            }
        }
        m.mane = None;
        // Locks loose in front of the ears.
        if style != Hair::Topknot {
            for side in [-1.0f32, 1.0] {
                // One tress a side, not quite the same: it leaves the
                // combed hair, bows out over the temple and ends in a point.
                let turn = side * (60.0 + 5.0 * dice.roll());
                let whole = (0.16 + 0.03 * dice.roll()) * k;
                for i in 0..count(7.0).max(2) {
                    let d = dir(turn + 5.0 * dice.both(), 40.0 + 5.0 * dice.both());
                    let root = mid + d * s.far(d);
                    let comb = Vec3::new(0.35, -1.0, side * 0.30);
                    let long = whole * (0.5 + 0.5 * dice.roll());
                    let mut path = m.fall(root, comb, long, 0.0095 + 0.0004 * i as f32, 0.10, 14.0);
                    let last = path.len() - 1;
                    let (wave, off) = (0.004 * k, 0.0025 * dice.both() * k);
                    for (i, p) in path.iter_mut().enumerate() {
                        let t = i as f32 / last as f32;
                        p.x += wave * (t * 5.0).sin() * t + off * (std::f32::consts::PI * t).sin();
                    }
                    m.ribbon(
                        &path,
                        |t| 0.0058 * wider * k * (1.0 - 0.85 * t * t),
                        1 + (i % 2) as u32,
                        0.8 + 0.4 * dice.roll(),
                        (0.85, 1.0),
                        round,
                        i % 4 < 2,
                    );
                }
            }
        }
        return m.out;
    }
    let many = match style {
        Hair::Crop => 2600.0,
        Hair::Swept => 1000.0,
        _ => 900.0,
    };
    let list = roots(f, s, count(many), &mut dice);
    let part = 0.012 * k;
    for (i, r) in list.iter().enumerate() {
        let a = round(*r);
        let layer = i as f32 / list.len() as f32;
        let edge = (s.grows(*r) / 16.0).clamp(0.0, 1.0);
        let side = if r.z > part { 1.0 } else { -1.0 };
        let top = ((a.y - 0.35) / 0.5).clamp(0.0, 1.0);
        let wild = Vec3::new(dice.both(), dice.both(), dice.both());
        let (comb, long, off, lift, weight, wide) = match style {
            Hair::Crop => {
                // Forward and aside on top, down at the sides.
                let c = Vec3::new(0.62, -0.1, -0.55) * top + Vec3::new(-0.35, -0.9, 0.0) * (1.0 - top);
                let long = long * (0.42 + 0.75 * top) * (0.75 + 0.4 * dice.roll());
                (
                    c + wild * 0.28,
                    long,
                    (0.002 + 0.010 * layer * (0.35 + 0.65 * top)) * edge.max(0.15),
                    0.15 + 0.30 * top,
                    5.0,
                    0.0075,
                )
            }
            Hair::Swept => {
                let c = Vec3::new(-1.0, 0.10 - 0.5 * (1.0 - top), 0.25 * side);
                (
                    c + wild * 0.10,
                    long * (0.8 + 0.4 * dice.roll()),
                    (0.002 + 0.013 * layer) * edge.max(0.15),
                    0.5 * top + 0.1,
                    6.0,
                    0.013,
                )
            }
            _ => {
                // From a parting, to both sides and back, then down.
                let c = Vec3::new(-0.35 - 0.35 * a.x.max(0.0), -0.15, side * (0.4 + top));
                (
                    c + wild * 0.07,
                    long * (0.86 + 0.2 * dice.roll()),
                    0.003 + 0.017 * layer,
                    0.25 * top,
                    22.0,
                    0.017,
                )
            }
        };
        let comb = (comb - a * a.dot(comb)).normalize_or(Vec3::NEG_X);
        let path = m.fall(*r, comb, long * k, off * k, lift, weight);
        let wide = wide * (0.8 + 0.5 * dice.roll()) * wider * k;
        let kind = match style {
            Hair::Crop => 2 + (dice.roll() * 1.5) as u32,
            _ if layer < 0.5 => 0,
            _ => 1 + (dice.roll() * 2.0) as u32,
        };
        let c = Vec3::new(mid.x, 0.0, 0.0);
        let low = mid.y - 0.03;
        let about = move |p: Vec3| {
            if p.y > low {
                round(p)
            } else {
                Vec3::new(p.x - c.x, 0.15, p.z).normalize_or(Vec3::NEG_X)
            }
        };
        let near = 0.55 + 0.45 * layer;
        m.ribbon(
            &path,
            |t| wide * (0.75 + 0.5 * t - 0.7 * t * t * t),
            kind,
            0.8 + 0.35 * dice.roll(),
            (near * 0.85, 0.3 + 0.7 * near),
            about,
            dice.roll() < 0.5,
        );
    }
    m.out
}
