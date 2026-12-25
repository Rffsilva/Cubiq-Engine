//! Hair as ribbons with strands painted on them, combed over the head they
//! grow on.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::smooth::Rod;
use voxel_human::Figure;

use super::paint::noise;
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
    /// Loose curls all round.
    Curly,
    /// Tight curls standing out as a ball.
    Afro,
    /// Two plaits, one behind each ear.
    Braids,
    /// Many matted ropes that hang.
    Dreads,
}

/// Hair on the face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Beard {
    #[default]
    None,
    Moustache,
    /// Round the mouth and the chin.
    Goatee,
    Full,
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
            Hair::Curly => 0.19,
            Hair::Afro => 0.075,
            Hair::Braids => 0.36,
            Hair::Dreads => 0.30,
        }
    }
    fn tied(self) -> bool {
        matches!(self, Hair::Ponytail | Hair::Bun | Hair::Topknot | Hair::Braids)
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

pub(super) fn turn_up(d: Vec3) -> (f32, f32) {
    (d.z.atan2(d.x), d.y.clamp(-1.0, 1.0).asin())
}

pub fn dir(turn: f32, up: f32) -> Vec3 {
    let (t, u) = (turn.to_radians(), up.to_radians());
    Vec3::new(u.cos() * t.cos(), u.sin(), u.cos() * t.sin())
}

/// Where hair starts, degrees up, by the degrees from the front.
pub(super) fn hairline(t: f32) -> f32 {
    let k = LINE.windows(2).find(|w| t <= w[1].0).unwrap_or(&LINE[9..11]);
    let s = (t - k[0].0) / (k[1].0 - k[0].0);
    k[0].1 + (k[1].1 - k[0].1) * s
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
                // A little off: a ray right along the seam down the middle
                // of the head slips through between two triangles.
                let turn = t as f32 * 360.0 / ROUND as f32 + 0.13;
                let d = dir(turn, -89.9 + 179.8 * u as f32 / UP as f32 + 0.03);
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
        u.to_degrees() - hairline(t.to_degrees().abs())
    }
}

pub(super) struct Dice(pub u32);
impl Dice {
    pub fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mut h = self.0;
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 13;
        (h & 0xff_ffff) as f32 / 16_777_216.0
    }
    pub fn both(&mut self) -> f32 {
        self.roll() * 2.0 - 1.0
    }
}

pub(super) struct Maker<'a> {
    pub skull: &'a Skull,
    rods: Vec<Rod>,
    head: u8,
    neck: u8,
    chest: u8,
    /// A joint of the rig that swings the tail, all of it.
    pub mane: Option<u8>,
    /// Locks without a picture: see `locks::Way`.
    pub bare: bool,
    neck_y: f32,
    chest_y: f32,
    pub out: Shell,
}

impl Maker<'_> {
    /// Out of the head and the body, `off` clear of them.
    pub fn clear(&self, p: Vec3, off: f32) -> Vec3 {
        let mut p = p;
        let v = p - self.skull.mid;
        // Lets go bit by bit below the skull, or the hair there kinks.
        let hold = ((v.y / self.skull.size + 0.115) / 0.05).clamp(0.0, 1.0);
        if hold > 0.0 {
            let d = v.normalize_or(Vec3::Y);
            let r = (self.skull.far(d) + off) * (0.7 + 0.3 * hold);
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
        let n = ((long / if weight > 20.0 { 0.024 } else { 0.032 }) as usize).clamp(4, 16);
        // Heavy hair is long: it hangs, and must not fly off to the side.
        let hangs = weight > 20.0;
        let up = (root - self.skull.mid).normalize_or(Vec3::Y);
        let mut d = (up * lift + comb).normalize_or(up);
        // The parting shows where hair begins, so it begins on the skin.
        let mut p = root + up * if hangs { 0.001 } else { -0.002 };
        let mut out = vec![p];
        for i in 0..n {
            let t = i as f32 / n as f32;
            // Short steps over the skull, where long ones would cut through it.
            let step = long / n as f32 * if hangs { 0.35 + 1.3 * (i as f32 + 0.5) / n as f32 } else { 1.0 };
            let near = (p - self.skull.mid).normalize_or(Vec3::Y);
            let keep = if hangs { 0.10 * near.y.max(0.0) } else { 0.25 * (1.0 - t) };
            d = (d + Vec3::NEG_Y * (weight * step * (0.35 + t)) + comb * keep).normalize_or(d);
            if hangs {
                // Along the head while on it, then straight down.
                let out = Vec3::new(near.x, 0.0, near.z).normalize_or(near);
                d = (d - out * (d.dot(out).max(0.0) * (1.0 - near.y.max(0.0)) * 0.8)).normalize_or(d);
            }
            // Lies down on what is under it.
            let free = p + d * step - near * step * if hangs { 0.25 * near.y.max(0.0) } else { 0.1 };
            let q = self.clear(
                free,
                off * (0.3 + 0.7 * ((i + 1) as f32 / 4.0).min(1.0)) + if hangs { 0.0015 } else { 0.0 },
            );
            // Moves over for the neck and the shoulders little by little.
            let aside = (q - free).length();
            let q = if hangs && near.y < -0.3 && aside > step * 0.35 {
                free + (q - free) * (step * 0.35 / aside)
            } else {
                q
            };
            let went = (q - p).normalize_or(d);
            // Pushed aside, hanging hair still goes down.
            d = if hangs && near.y < 0.2 { (went + d).normalize_or(d) } else { went };
            p = q;
            out.push(p);
        }
        out
    }

    pub fn weights(&self, y: f32) -> ([u8; 4], [f32; 4]) {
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
        // How dark it is where it starts, under the hair before it.
        root: f32,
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
                    tint: Vec3::splat(light * (root + (1.0 - root) * (t * 3.5).min(1.0))),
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
pub(super) fn roots(f: &Figure, s: &Skull, many: usize, dice: &mut Dice) -> Vec<Vec3> {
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

pub(super) fn maker<'a>(f: &Figure, s: &'a Skull) -> Maker<'a> {
    let id = |n: &str| f.find(n).unwrap_or(0) as u8;
    let y = |n: &str| f.find(n).map_or(0.0, |i| f.joints[i].bound.y);
    let still = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    Maker {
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
        bare: false,
        neck_y: y("neck"),
        chest_y: y("chest"),
        out: Shell::default(),
    }
}

/// Where a plait starts.
fn plait(s: &Skull, side: f32) -> Vec3 {
    let to = dir(side * 128.0, -14.0);
    s.mid + to * (s.far(to) + 0.008 * s.size)
}

/// A skin of hair over the whole scalp, `thick` metres over it by the
/// direction and the degrees inside the hairline.
pub(super) fn cap(
    f: &Figure,
    s: &Skull,
    cols: usize,
    rows: usize,
    thick: impl Fn(Vec3, f32) -> f32,
    tint: impl Fn(Vec3, f32) -> f32,
) -> Shell {
    let head = f.find("head").unwrap_or(0) as u8;
    let mut out = Shell::default();
    for r in 0..=rows {
        for c in 0..cols {
            let turn = c as f32 * 360.0 / cols as f32;
            let half = if turn > 180.0 { 360.0 - turn } else { turn };
            let line = hairline(half);
            // Closer together near the line, where it curves in.
            let t = r as f32 / rows as f32;
            let in_ = (89.9 - line) * t.powf(1.4);
            let d = dir(turn, line + in_);
            let up = thick(d, in_);
            // What stands out also hangs over the line a little.
            let p = s.mid + d * (s.far(d) + up) - Vec3::Y * (up * 0.35 * (1.0 - (in_ / 60.0).min(1.0)));
            out.corners.push(Corner {
                at: p,
                normal: d,
                tangent: d.any_orthonormal_vector().extend(1.0),
                uv: Vec2::new(turn / 60.0, t),
                joint: [head, 0, 0, 0],
                weight: [1.0, 0.0, 0.0, 0.0],
                tint: Vec3::splat(tint(p, up)),
                open: 1.0,
            });
        }
    }
    for r in 0..rows {
        for c in 0..cols {
            let id = |c: usize, r: usize| (r * cols + c % cols) as u32;
            let q = [id(c, r), id(c, r + 1), id(c + 1, r + 1), id(c + 1, r)];
            out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    out.normals();
    out
}

/// Thin hair right on the scalp, so that no skin shows between ribbons.
pub fn scalp(f: &Figure, s: &Skull) -> Shell {
    cap(f, s, 96, 24, |_, in_| -0.001 + 0.0035 * (in_ / 5.0).min(1.0), |_, _| 0.62)
}

/// Hair as a solid shape: the ball of an afro, what is under curls, plaits.
pub fn solid(f: &Figure, s: &Skull, style: Hair, long: f32, level: usize) -> Shell {
    let k = s.size;
    let fine = [1, 2, 3, 5][level.min(3)];
    let curls = |p: Vec3, size: f32| {
        let q = p / (size * k);
        (0.62 * noise(q, 31) + 0.38 * noise(q * 2.1, 32)).clamp(0.0, 1.0)
    };
    let edge = |in_: f32, wide: f32| (1.0 - (1.0 - (in_ / wide).min(1.0)).powi(2)).sqrt();
    match style {
        Hair::Afro => cap(
            f,
            s,
            220 / fine,
            100 / fine,
            |d, in_| {
                let p = s.mid + d * (0.09 + long);
                long * k * edge(in_, 34.0) * (0.90 + 0.10 * d.y) + 0.013 * k * (curls(p, 0.011) - 0.4) * edge(in_, 6.0)
            },
            |p, _| 0.55 + 0.75 * curls(s.mid + (p - s.mid).normalize_or(Vec3::Y) * (0.09 + long), 0.011),
        ),
        Hair::Curly => cap(
            f,
            s,
            160 / fine,
            70 / fine,
            |d, in_| (0.010 * edge(in_, 12.0) + 0.010 * curls(s.mid + d * 0.1, 0.014) * edge(in_, 8.0)) * k,
            |p, _| 0.4 + 0.5 * curls(s.mid + (p - s.mid).normalize_or(Vec3::Y) * 0.1, 0.014),
        ),
        Hair::Braids => {
            let mut m = maker(f, s);
            for side in [-1.0f32, 1.0] {
                let from = plait(s, side);
                let comb = Vec3::new(-0.10, -1.0, 0.45 * side);
                let path = m.fall(from, comb, long, 0.016, 0.0, 40.0);
                three(&mut m, &path, k, [1, 1, 2, 4][level.min(3)]);
            }
            m.out
        }
        Hair::Dreads => {
            let mut m = maker(f, s);
            let mut dice = Dice(11);
            // Roots a finger's breadth apart.
            let mut list: Vec<Vec3> = Vec::new();
            for r in roots(f, s, 1400, &mut dice) {
                if s.grows(r) > 2.0 && list.iter().all(|o| o.distance(r) > 0.0165 * k) {
                    list.push(r);
                }
            }
            // From the nape up: what grows higher lies over the rest.
            list.sort_by(|a, b| a.y.total_cmp(&b.y));
            let many = list.len().max(1) as f32;
            for (i, r) in list.iter().enumerate() {
                let v = (*r - s.mid).normalize_or(Vec3::Y);
                let over = i as f32 / many;
                // Out of the face, to the sides and back.
                let ahead = v.x.max(0.0);
                let side = if v.z.abs() > 0.02 { v.z.signum() } else { dice.both().signum() };
                let comb = Vec3::new(-0.35 - 1.1 * ahead, -0.25, side * (0.35 + 0.8 * ahead)) + Vec3::splat(dice.both() * 0.08);
                let far = long * (0.85 + 0.25 * dice.roll()) + 0.09 * k * v.y.max(0.0);
                let path = m.fall(*r, comb, far, (0.005 + 0.016 * over) * k, 0.25, 40.0);
                rope(&mut m, &path, (0.0062 + 0.0018 * dice.roll()) * k, dice.roll() * 50.0, fine);
            }
            m.out
        }
        _ => Shell::default(),
    }
}

/// One matted rope along a path, knobbly and closed at its end.
fn rope(m: &mut Maker, path: &[Vec3], thick: f32, seed: f32, fine: usize) {
    const N: usize = 7;
    let long: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let steps = ((long / 0.009) as usize / fine).max(5);
    let first = m.out.corners.len() as u32;
    let get = |t: f32| {
        let u = (t * (path.len() - 1) as f32).clamp(0.0, (path.len() - 1) as f32 - 1e-3);
        let at = |i: i32| path[i.clamp(0, path.len() as i32 - 1) as usize];
        let (i, g) = (u as i32, u.fract());
        // A soft curve through the middles.
        let (a, b, c) = (at(i - 1).lerp(at(i), 0.5), at(i), at(i).lerp(at(i + 1), 0.5));
        let (d, e) = (at(i + 1), at(i + 1).lerp(at(i + 2), 0.5));
        if g < 0.5 {
            let t = g + 0.5;
            a.lerp(b, t).lerp(b.lerp(c, t), t)
        } else {
            let t = g - 0.5;
            c.lerp(d, t).lerp(d.lerp(e, t), t)
        }
    };
    let mut side = Vec3::Z;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let mid = get(t);
        let along = (get((t + 0.03).min(1.0)) - get((t - 0.03).max(0.0))).normalize_or(Vec3::NEG_Y);
        side = (side - along * side.dot(along)).normalize_or(along.any_orthonormal_vector());
        let up = side.cross(along);
        let knob = noise(Vec3::new(seed, t * long / 0.016, 0.0), 41);
        let round = (1.0 - ((t - 0.96) / 0.04).max(0.0).powi(2)).max(0.0).sqrt().max(0.15);
        let r = thick * (0.80 + 0.40 * knob) * (1.0 - 0.18 * t) * round;
        let (joint, weight) = m.weights(mid.y);
        for j in 0..N {
            let a = j as f32 / N as f32 * std::f32::consts::TAU;
            let n = side * a.cos() + up * a.sin();
            m.out.corners.push(Corner {
                at: mid + n * r,
                normal: n,
                tangent: along.extend(1.0),
                uv: Vec2::new(j as f32 / N as f32, t * 4.0),
                joint,
                weight,
                tint: Vec3::splat(0.55 + 0.65 * knob),
                open: 1.0,
            });
        }
    }
    for i in 0..steps as u32 {
        for j in 0..N as u32 {
            let id = |i: u32, j: u32| first + i * N as u32 + j % N as u32;
            let q = [id(i, j), id(i, j + 1), id(i + 1, j + 1), id(i + 1, j)];
            m.out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
}

/// Three strands laid over each other along a path.
fn three(m: &mut Maker, path: &[Vec3], k: f32, fine: usize) {
    let long: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let steps = ((long / 0.005) as usize / fine).max(6);
    let at = |s: f32| {
        // Evened over two pieces, so that it bends without corners.
        let u = {
            let mut left = s * long;
            let mut u = 0.0;
            for w in path.windows(2) {
                let d = w[0].distance(w[1]).max(1e-6);
                u += (left / d).min(1.0);
                left -= d;
                if left <= 0.0 {
                    break;
                }
            }
            u
        };
        let get = |u: f32| {
            let u = u.clamp(0.0, (path.len() - 1) as f32 - 1e-3);
            path[u as usize].lerp(path[u as usize + 1], u.fract())
        };
        (get(u - 0.6) + get(u) * 2.0 + get(u + 0.6)) * 0.25
    };
    const N: usize = 8;
    for strand in 0..3 {
        let first = m.out.corners.len() as u32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let mid = at(t);
            let along = (at((t + 0.02).min(1.0)) - at((t - 0.02).max(0.0))).normalize_or(Vec3::NEG_Y);
            let v = mid - m.skull.mid;
            let out = Vec3::new(v.x, 0.0, v.z).normalize_or(Vec3::NEG_X);
            let side = along.cross(out).normalize_or(Vec3::Z);
            let out = side.cross(along).normalize_or(out);
            // Tied near its end; the rest is a tuft.
            let tie = ((t - 0.88).abs() / 0.03).min(1.0);
            let size = k * (1.0 - 0.35 * t) * (0.45 + 0.55 * tie) * if t > 0.97 { 0.35 } else { 1.0 };
            let a = t * long / 0.052 * std::f32::consts::TAU + strand as f32 * std::f32::consts::TAU / 3.0;
            let c = mid + side * (a.sin() * 0.0105 * size) + out * ((a * 2.0).sin() * 0.0055 * size);
            let (joint, weight) = m.weights(mid.y);
            for j in 0..N {
                let b = j as f32 / N as f32 * std::f32::consts::TAU;
                let n = side * b.cos() + out * b.sin();
                m.out.corners.push(Corner {
                    at: c + n * (0.0088 * size),
                    normal: n,
                    tangent: along.extend(1.0),
                    uv: Vec2::new(j as f32 / N as f32, t * 4.0),
                    joint,
                    weight,
                    tint: Vec3::splat((0.80 + 0.30 * (a * 2.0).sin()) * (0.25 + 0.75 * tie)),
                    open: 1.0,
                });
            }
        }
        for i in 0..steps as u32 {
            for j in 0..N as u32 {
                let id = |i: u32, j: u32| first + i * N as u32 + j % N as u32;
                let q = [id(i, j), id(i, j + 1), id(i + 1, j + 1), id(i + 1, j)];
                m.out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            }
        }
    }
}

/// Hair on the face, as thick as it is `long` (metres), longest at the chin.
pub fn beard(f: &Figure, s: &Skull, all: &[Corner], style: Beard, long: f32, level: usize) -> Shell {
    if style == Beard::None {
        return Shell::default();
    }
    let find = |n: &str| f.find(n).map(|i| f.joints[i].bound).unwrap_or(Vec3::ZERO);
    let (eye, jaw, head) = ((find("eye_l") + find("eye_r")) * 0.5, find("jaw"), find("head"));
    let Some(part) = f.part("skin") else { return Shell::default() };
    let nose = part.levels[0]
        .iter()
        .flatten()
        .map(|i| f.at[*i as usize])
        .filter(|p| p.y < eye.y && p.y > jaw.y && p.z.abs() < 0.015)
        .fold(eye, |a, b| if b.x > a.x { b } else { a });
    let k = s.size;
    let mouth = nose.y - 0.036 * k;
    let chin = mouth - 0.045 * k;
    // Metres inside the place where it grows.
    let inside = |p: Vec3| {
        let z = p.z.abs();
        let lips = ((z / 0.029).powi(2) + ((p.y - mouth) / (0.0105 * k)).powi(2)).sqrt() - 1.0;
        let lips = lips * 0.010;
        let lip = (0.034 * k - z)
            .min(nose.y - 0.013 * k - 0.35 * z - p.y)
            .min(p.y - mouth + 0.45 * z)
            // Not on the tip of the nose.
            .min(nose.x - 0.009 * k - p.x + (mouth + 0.012 * k - p.y).max(0.0) * 3.0)
            .min(lips);
        let front = p.x - (nose.x - 0.075 * k);
        let kept = match style {
            Beard::Moustache => lip,
            Beard::Goatee => lip.max((0.033 * k - z).min(mouth + 0.012 * k - p.y).min(p.y - chin + 0.014 * k).min(lips)),
            _ => {
                let back = (nose.x - 0.045 * k - p.x).max(0.0);
                let line = mouth - 0.004 + back * 0.95 - (0.040 * k - z).max(0.0) * 0.25;
                let under = p.y - (chin - 0.022 * k + (nose.x - 0.05 * k - p.x).max(0.0) * 0.45);
                lip.max((line - p.y).min(under).min(p.x - head.x - 0.006).min(lips))
            }
        };
        kept.min(front)
    };
    let mut out = Shell {
        corners: all.to_vec(),
        faces: part.levels[level.min(1)].clone(),
    };
    out.weld();
    out.cut(|c| inside(c.at) + 0.004);
    for _ in 0..[2, 1, 0, 0][level.min(3)] {
        out.finer();
    }
    for c in &mut out.corners {
        let p = c.at;
        let deep = (inside(p) / 0.010).clamp(-0.4, 1.0);
        let strand = noise(Vec3::new(p.x * 260.0, p.y * 60.0, p.z * 260.0), 77);
        let low = ((mouth - 0.012 * k - p.y) / (0.030 * k)).clamp(0.0, 1.0);
        let up = if deep < 0.0 {
            0.004 * deep
        } else {
            (0.0025 + 0.30 * long) * deep.sqrt() * (0.70 + 0.6 * strand)
        };
        c.at += c.normal * up;
        let hang = low * deep.max(0.0) * (1.0 - (p.z / (0.05 * k)).powi(2)).max(0.15);
        c.at += Vec3::new(0.12, -1.0, 0.0) * (long * hang * (0.75 + 0.5 * strand));
        c.tint = Vec3::splat(0.60 + 0.65 * strand);
        c.open = 1.0;
    }
    out.normals();
    out
}

/// `level` 0 is the fullest; farther away fewer and wider ribbons.
pub fn grow(f: &Figure, s: &Skull, style: Hair, long: f32, level: usize) -> Shell {
    if matches!(style, Hair::None | Hair::Dreads) {
        return Shell::default();
    }
    let (share, wider) = [(1.0, 1.0), (0.42, 1.7), (0.16, 2.8), (0.07, 4.2)][level.min(3)];
    let mut m = maker(f, s);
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
        let braids = style == Hair::Braids;
        let to = dir(turn, up);
        let knot = mid + to * (s.far(to) + 0.010 * k);
        let list = roots(f, s, count(if level == 0 { 1050.0 } else { 620.0 }), &mut dice);
        for (i, r) in list.iter().enumerate() {
            let a = round(*r);
            // To the plait of its side.
            let (to, up) = if braids {
                (dir(a.z.signum() * 128.0, -14.0), 60.0)
            } else {
                (to, up)
            };
            let layer = i as f32 / list.len() as f32;
            let edge = (s.grows(*r) / 14.0).clamp(0.0, 1.0);
            // The first ones lie on the skin and close every gap.
            let under = layer < 0.4;
            let off = (0.0010 + 0.0040 * layer * edge) * k;
            let puff = if under { 0.0 } else { (0.001 + 0.0035 * layer) * k * edge };
            let n = if level == 0 { 18 } else { 14 };
            let side = dice.both() * 0.05;
            let path: Vec<Vec3> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    // Along the head, bowing down a little before the knot.
                    let d = a.lerp(to, t * t * (3.0 - 2.0 * t) * 0.5 + t * 0.5).normalize_or(to);
                    let d = (d + Vec3::new(0.0, -0.10, side) * (4.0 * t * (1.0 - t)) * (1.0 - up / 90.0)).normalize_or(to);
                    let lift = off * (t * 3.5).min(1.0) + puff * (std::f32::consts::PI * t).sin() + 0.011 * k * t.powi(4);
                    mid + d * (s.far(d) + 0.0016 + lift)
                })
                .collect();
            let light = 0.72 + 0.56 * dice.roll();
            // Whole ribbons would start as a row of blocks at the line.
            let kind = if edge < 0.2 {
                // The line in front of the ears is thin; the brow's is not.
                let temple = (a.y < 0.42 && a.x > 0.0) as u32;
                1 + temple + (dice.roll() * 2.0) as u32
            } else if layer < 0.55 {
                0
            } else {
                1 + (dice.roll() * 1.6) as u32
            };
            // Close up many narrow ones: wide ones show as flat strips.
            let fine = if level == 0 && !under { 0.62 } else { 1.0 };
            let fine = fine * if edge < 0.2 { 0.7 } else { 1.0 };
            let wide = (0.013 + 0.007 * dice.roll()) * fine * wider * k;
            m.ribbon(
                &path,
                |t| wide * (1.0 - 0.62 * t * t),
                kind,
                light,
                (0.9, 0.9),
                0.3 + 0.5 * (1.0 - edge),
                round,
                dice.roll() < 0.5,
            );
        }
        // Short soft hairs along the line.
        let list = roots(f, s, count(if level == 0 { 3600.0 } else { 1500.0 }), &mut dice);
        for r in list.iter().filter(|r| s.grows(**r) < 3.5) {
            let a = round(*r);
            let to = if braids { dir(a.z.signum() * 128.0, -14.0) } else { to };
            let comb = (to - a * a.dot(to)).normalize_or(Vec3::Y) + Vec3::new(0.0, dice.both() * 0.5, dice.both() * 0.5);
            let long = (0.02 + 0.025 * dice.roll()) * k;
            let path = m.fall(*r, comb, long, 0.0015, 0.25, 0.5);
            m.ribbon(&path, |_| 0.006 * wider * k, 3, 0.9, (0.9, 0.9), 1.0, round, dice.roll() < 0.5);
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
                    1.0,
                    move |p| (Vec3::new(p.x - c.x - 0.02, 0.0, p.z * 1.4)).normalize_or(Vec3::NEG_X),
                    dice.roll() < 0.5,
                );
            }
        } else if !braids {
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
                    1.0,
                    move |p| (p - c).normalize_or(Vec3::Y),
                    dice.roll() < 0.5,
                );
            }
        }
        m.mane = None;
        // Locks loose in front of the ears.
        if !matches!(style, Hair::Topknot | Hair::Braids) {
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
                        0.8,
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
        // Its ball is solid; these break its outline.
        Hair::Afro => 900.0,
        Hair::Curly if level == 0 => 620.0,
        Hair::Curly => 420.0,
        _ if level == 0 => 1500.0,
        _ => 900.0,
    };
    let list = roots(f, s, count(many), &mut dice);
    let part = 0.006 * k;
    let self_long = long;
    for (i, r) in list.iter().enumerate() {
        let a = round(*r);
        let layer = i as f32 / list.len() as f32;
        let edge = (s.grows(*r) / 16.0).clamp(0.0, 1.0);
        let side = if r.z + 0.003 * dice.both() * k > part { 1.0 } else { -1.0 };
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
            Hair::Afro => (wild, 0.02, 0.0, 1.0, 0.0, 0.006),
            Hair::Curly => {
                // Off the face, to both sides.
                let ahead = ((a.x - 0.25) / 0.4).clamp(0.0, 1.0);
                let c = Vec3::new(0.55 * a.x - 0.15 - 0.7 * ahead, -0.35, 0.8 * a.z + 0.9 * side * ahead);
                (
                    c + wild * 0.45,
                    long * (0.45 + 0.75 * dice.roll()) * (1.0 - 0.60 * ahead * (1.0 - a.z.abs())),
                    0.006 + 0.022 * layer,
                    0.45,
                    17.0,
                    0.0085,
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
                // Behind the crown it falls straight down the back.
                let back = ((0.15 - a.x) / 0.5).clamp(0.0, 1.0);
                let c = Vec3::new(-0.35 - 0.35 * a.x.max(0.0), -0.15, side * (0.4 + top));
                let c = c.lerp(Vec3::new(-0.9 * top, -1.0, a.z * 0.9), back);
                (
                    c + wild * 0.07,
                    long * (0.86 + 0.2 * dice.roll()),
                    0.002 + 0.011 * layer,
                    0.25 * top,
                    34.0,
                    if level == 0 { 0.012 } else { 0.017 },
                )
            }
        };
        let comb = (comb - a * a.dot(comb)).normalize_or(Vec3::NEG_X);
        let path = match style {
            // Short bows out of the ball.
            Hair::Afro => {
                let out = s.far(a) + self_long * k * (0.80 + 0.22 * layer) * (edge * 1.6).min(1.0).sqrt();
                let x = comb * (0.010 * k);
                (0..=4)
                    .map(|i| {
                        let t = i as f32 / 4.0;
                        mid + a * (out + 0.014 * k * (std::f32::consts::PI * t).sin()) + x * (t - 0.5)
                    })
                    .collect()
            }
            Hair::Curly => spiral(&m.fall(*r, comb, long * k, off * k, lift, weight), 0.0085 * k, dice.roll(), &round),
            _ => m.fall(*r, comb, long * k, off * k, lift, weight),
        };
        let wide = wide * (0.8 + 0.5 * dice.roll()) * wider * k;
        let kind = match style {
            Hair::Crop => 2 + (dice.roll() * 1.5) as u32,
            Hair::Curly | Hair::Afro => 1,
            _ if layer < 0.35 => 0,
            _ => 1 + (dice.roll() * 2.0) as u32,
        };
        let c = Vec3::new(mid.x, 0.0, 0.0);
        let low = mid.y - 0.03;
        let about = move |p: Vec3| {
            let hangs = ((low - p.y) / 0.07 + 0.5).clamp(0.0, 1.0);
            let aside = Vec3::new(p.x - c.x, 0.15, p.z).normalize_or(Vec3::NEG_X);
            round(p).lerp(aside, hangs).normalize_or(aside)
        };
        let near = 0.55 + 0.45 * layer;
        m.ribbon(
            &path,
            |t| wide * (0.75 + 0.5 * t - 0.7 * t * t * t),
            kind,
            0.8 + 0.35 * dice.roll(),
            (near * 0.85, 0.3 + 0.7 * near),
            0.75,
            about,
            dice.roll() < 0.5,
        );
    }
    m.out
}

/// A ringlet round a path: narrow at the root, `r` wide lower down.
fn spiral(path: &[Vec3], r: f32, from: f32, out: &impl Fn(Vec3) -> Vec3) -> Vec<Vec3> {
    let long: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let turns = long / (r * 2.9);
    let n = ((turns * 7.0) as usize).max(6);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = (t * (path.len() - 1) as f32).min(path.len() as f32 - 1.001);
            let (a, b) = (path[u as usize], path[u as usize + 1]);
            let along = (b - a).normalize_or(Vec3::NEG_Y);
            let x = along.cross(out(a)).normalize_or(Vec3::Z);
            let y = x.cross(along);
            let w = (from + t * turns) * std::f32::consts::TAU;
            a.lerp(b, u.fract()) + (x * w.cos() + y * (w.sin() + 0.6)) * (r * (t * 6.0).min(1.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn woman() -> (Figure, Skull) {
        let f = Figure::new(&voxel_human::parse("woman").unwrap());
        let s = Skull::new(&f);
        (f, s)
    }

    /// Once a stripe down the middle stayed bald.
    #[test]
    fn hair_grows_in_the_middle_too() {
        let (f, s) = woman();
        let all = roots(&f, &s, 1500, &mut Dice(7));
        let top = |lo: f32, hi: f32| {
            let on = |p: &&Vec3| p.x > s.mid.x && p.z >= lo && p.z < hi;
            all.iter().filter(on).count()
        };
        let (left, mid, right) = (top(-0.03, -0.01), top(-0.01, 0.01), top(0.01, 0.03));
        assert!(mid * 10 > (left + right) * 3, "{left} {mid} {right}");
    }

    /// Hair that starts under the skin leaves its parting bare.
    #[test]
    fn loose_hair_starts_on_the_skin_and_hangs() {
        let (f, s) = woman();
        let hair = grow(&f, &s, Hair::Long, 0.4, 0);
        let start = |c: &&[Corner]| c[0].uv.y < 0.02 && c[0].at.y > s.mid.y + 0.05;
        let mut many = 0;
        for c in hair.corners.chunks(2).filter(start) {
            let v = (c[0].at + c[1].at) * 0.5 - s.mid;
            let above = v.length() - s.far(v.normalize());
            assert!(above > -0.002, "{above}");
            many += 1;
        }
        assert!(many > 300, "{many}");
        // It does not fly off to the sides.
        let wide = hair.corners.iter().map(|c| c.at.z.abs()).fold(0.0, f32::max);
        assert!(wide < 0.24, "{wide}");
    }
}
