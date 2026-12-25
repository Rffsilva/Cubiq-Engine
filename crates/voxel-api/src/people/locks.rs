//! Hair as locks: solid tapering bundles of strands, laid over the skull
//! from a parting or back to a knot. They need no picture to look like hair
//! and are as solid as voxels need.

use glam::Vec3;
use voxel_human::Figure;

use super::hair::{Dice, Hair, Maker, Skull, cap, dir, hairline, knot, maker, roots};
use super::paint::noise;
use super::shape::{Corner, Shell};

/// How the hair is worn, beside its style.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// Metres of what hangs.
    pub long: f32,
    /// -1 a parting on the left, 0 in the middle, 1 on the right.
    pub parting: f32,
    /// 0 none to 1 down to the brows.
    pub fringe: f32,
    /// 0 straight to 1 big waves.
    pub wave: f32,
    /// Has no picture of strands, so its shape and shades show them.
    pub bare: bool,
}

/// Styles made of locks.
pub fn made_of(style: Hair) -> bool {
    use Hair::*;
    matches!(style, Crop | Swept | Bob | Long | Ponytail | Bun | Topknot | Curly | Braids)
}

/// A place on a soft curve through the points, `t` 0 to 1.
fn along(path: &[Vec3], t: f32) -> Vec3 {
    let u = (t * (path.len() - 1) as f32).clamp(0.0, (path.len() - 1) as f32 - 1e-3);
    let at = |i: i32| path[i.clamp(0, path.len() as i32 - 1) as usize];
    let (i, g) = (u as i32, u.fract());
    let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    0.5 * (2.0 * b + (c - a) * g + (2.0 * a - 5.0 * b + 4.0 * c - d) * g * g + (3.0 * (b - c) + d - a) * g * g * g)
}

struct Lock {
    /// Half the width in the middle, and the thickness beside it.
    wide: f32,
    deep: f32,
    /// How wide it begins and ends, beside the middle.
    ends: (f32, f32),
    light: f32,
    seed: f32,
    /// Places across its upper side.
    across: usize,
}

/// One lock along a path; `out` is away from the head.
fn lock(m: &mut Maker, path: &[Vec3], out: impl Fn(Vec3) -> Vec3, l: Lock, fine: usize) {
    let bare = m.bare && l.across > 5 && fine == 1;
    let top = if bare { 19 } else { l.across.max(3) };
    // More and finer strands, less of a rope.
    let many = if bare { 3.6 } else { 1.0 };
    let rough = if bare { 0.7 } else { 0.9 };
    let l = if bare {
        Lock {
            wide: l.wide * 1.3,
            deep: l.deep * 0.6,
            light: 0.35 + 0.65 * l.light,
            ..l
        }
    } else {
        l
    };
    let all = top + 2;
    let long: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let steps = ((long / if l.across > 5 { 0.014 } else { 0.011 }) as usize / fine).clamp(4, 90);
    let first = m.out.corners.len() as u32;
    let mut side = Vec3::ZERO;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let mid = along(path, t);
        let way = (along(path, (t + 0.03).min(1.0)) - along(path, (t - 0.03).max(0.0))).normalize_or(Vec3::NEG_Y);
        let up = out(mid);
        let s = way.cross(up).normalize_or(side);
        side = if s.dot(side) < 0.0 { -s } else { s };
        let up = side.cross(way);
        let up = if up.dot(out(mid)) < 0.0 { -up } else { up };
        let swell = (std::f32::consts::PI * t.powf(0.8)).sin().max(0.0).sqrt();
        let end = l.ends.0 + (l.ends.1 - l.ends.0) * t;
        let w = l.wide * (end + (1.0 - end) * swell);
        let (joint, weight) = m.weights(mid.y);
        for k in 0..all {
            let (x, h) = if k < top {
                let x = k as f32 / (top - 1) as f32 * 2.0 - 1.0;
                // Strands along it, some higher than others.
                let ridge = noise(Vec3::new(x * 2.6 * many + l.seed, t * 1.6, l.seed), 51) - 0.5;
                (x, (1.0 - x * x).sqrt() * (1.0 + rough * ridge))
            } else {
                (if k == top { 0.5 } else { -0.5 }, if bare { -0.2 } else { -0.5 })
            };
            let strand = noise(Vec3::new(x * 4.2 * many + l.seed, t * 2.5, l.seed * 3.0), 52);
            let mut shade = (0.62 + 0.72 * strand) * (0.72 + 0.28 * (t * 5.0).min(1.0));
            if bare {
                // A band of light round the head, broken up by the strands.
                let high = (mid - m.skull.mid).normalize_or(Vec3::Y).y + 0.16 * (strand - 0.5);
                let band = |at: f32, wide: f32| (-((high - at) / wide).powi(2)).exp();
                shade = (1.0 + 1.5 * (strand - 0.5)).clamp(0.45, 1.5) * (0.80 + 0.20 * (t * 5.0).min(1.0));
                shade *= 0.94 + 0.42 * band(0.66, 0.13) + 0.16 * band(-0.62, 0.10);
            }
            m.out.corners.push(Corner {
                at: mid + side * (x * w) + up * (h * w * l.deep),
                normal: if h < 0.0 { -up } else { (up + side * x * 0.8).normalize_or(up) },
                tangent: way.extend(1.0),
                uv: glam::Vec2::new(x * 0.5 + 0.5, t),
                joint,
                weight,
                tint: Vec3::splat(l.light * shade * if h < 0.0 { 0.65 } else { 1.0 }),
                open: 1.0,
            });
        }
    }
    let flip = {
        // The faces look out.
        let c = &m.out.corners[first as usize..];
        let (a, b, d) = (c[1].at, c[2].at, c[all + 1].at);
        (b - a).cross(d - a).dot(out(a)) < 0.0
    };
    let mut face = |a: u32, b: u32, c: u32| m.out.faces.push(if flip { [a, c, b] } else { [a, b, c] });
    for i in 0..steps as u32 {
        for j in 0..all as u32 {
            let id = |i: u32, j: u32| first + i * all as u32 + j % all as u32;
            face(id(i, j), id(i, j + 1), id(i + 1, j + 1));
            face(id(i, j), id(i + 1, j + 1), id(i + 1, j));
        }
    }
}

/// From one direction to another round the head.
fn over(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    let angle = a.angle_between(b);
    if angle < 1e-3 {
        return a;
    }
    // Straight over the crown when they are opposite.
    let axis = a.cross(b).normalize_or(Vec3::Z);
    glam::Quat::from_axis_angle(axis, angle * t) * a
}

fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the body reaches forward and back at a place beside its middle.
struct Trunk {
    top: f32,
    /// By centimetres down, then centimetres aside: the front, the back.
    far: Vec<[Option<[f32; 2]>; 15]>,
}

impl Trunk {
    fn new(f: &Figure, s: &Skull) -> Trunk {
        let x = f.find("neck").map_or(s.mid.x, |i| f.joints[i].bound.x);
        let skin = f.part("skin").map_or(&[][..], |p| &p.levels[1]);
        let rays = super::shape::Rays::new(skin.iter().map(|t| t.map(|i| f.at[i as usize])).collect());
        let top = s.mid.y - 0.10 * s.size;
        let far = (0..70)
            .map(|i| {
                std::array::from_fn(|j| {
                    let p = Vec3::new(x, top - i as f32 * 0.01, 0.0013 + j as f32 * 0.01);
                    let a = rays.first(p, Vec3::X, 0.3)?;
                    let b = rays.first(p, Vec3::NEG_X, 0.3)?;
                    Some([x + a, x - b])
                })
            })
            .collect();
        Trunk { top, far }
    }

    /// The outermost of the body there and a little lower.
    fn at(&self, y: f32, z: f32, front: bool) -> Option<f32> {
        let j = ((z.abs() * 100.0) as usize).min(14);
        let i = ((self.top - y) * 100.0).max(0.0) as usize;
        let own = self.far.iter().skip(i).take(7).filter_map(|r| r[j]);
        own.map(|v| if front { v[0] } else { v[1] })
            .reduce(|a, b| if front { a.max(b) } else { a.min(b) })
    }
}

/// A place along the parting: 0 at the brow to 1 at the crown.
fn part_at(s: f32, parting: f32) -> Vec3 {
    let a = (35.0 + 74.0 * s).to_radians();
    Vec3::new(a.cos(), a.sin(), parting * 0.36 * (1.0 - 0.6 * s).max(0.0)).normalize()
}

/// The path of a lock that starts on the parting, lies over the skull and
/// hangs down at `turn` degrees from the front. `end`: how high it ends.
#[allow(clippy::too_many_arguments)]
fn curtain(m: &Maker, body: &Trunk, from: Vec3, turn: f32, off: f32, end: f32, wave: f32, phase: f32) -> Vec<Vec3> {
    let s = m.skull;
    let k = s.size;
    let to = dir(turn, -6.0);
    let mut out: Vec<Vec3> = (0..=9)
        .map(|i| {
            let t = i as f32 / 9.0;
            let d = over(from, to, t);
            s.mid + d * (s.far(d) + 0.0015 + off * soft(t * 1.4) + 0.004 * k * d.y.max(0.0))
        })
        .take_while(|p| p.y > end)
        .collect();
    let mut p = *out.last().unwrap_or(&s.mid);
    // Before the shoulders or behind them.
    let front = turn.abs() < 96.0;
    let side = turn.signum();
    let step = 0.020 * k;
    let hangs = out.len();
    while p.y > end + step * 0.4 && out.len() < 60 {
        let mut q = p - Vec3::Y * step.min(p.y - end);
        let low = soft((s.mid.y - 0.06 * k - q.y) / (0.12 * k));
        // In to the neck a little.
        let z = if front {
            p.z.abs().clamp(0.070 * k, 0.092 * k)
        } else {
            p.z.abs().min(0.105 * k)
        };
        q.z += (side * z - q.z) * 0.12 * low;
        // Some between the two lie on the shoulder and end there.
        let rests = off < 0.004 * k && (82.0..112.0).contains(&turn.abs());
        if rests {
            q.z = p.z;
        } else if let Some(x) = body.at(q.y, q.z, front) {
            // Over the chest or the back, and what is worn there.
            let x = x + if front { 0.010 + off } else { -0.012 - off };
            let need = if front { (x - q.x).max(0.0) } else { (x - q.x).min(0.0) };
            q.x += need.clamp(-step * 0.75, step * 0.75);
        } else if !front {
            q.x += (s.mid.x - 0.075 * k - q.x).max(-0.02) * 0.08 * low;
        }
        p = q;
        out.push(p);
    }
    for _ in 0..4 {
        let old = out.clone();
        for i in hangs.saturating_sub(4).max(1)..out.len().saturating_sub(1) {
            out[i] = old[i] * 0.5 + (old[i - 1] + old[i + 1]) * 0.25;
        }
    }
    let n = out.len() as f32;
    for (i, p) in out.iter_mut().enumerate() {
        let t = i as f32 / n;
        let d = Vec3::new(p.x - s.mid.x, 0.0, p.z).normalize_or(Vec3::Z);
        let a = (s.mid.y - p.y) / (0.105 * k) * std::f32::consts::TAU + phase;
        let much = wave * 0.013 * k * soft((t - 0.15) * 2.5);
        *p += d.cross(Vec3::Y) * (a.sin() * much) + d * ((a * 1.0 + 1.6).sin() * much * 0.6 + much * 0.6);
    }
    out
}

fn away(s: &Skull) -> impl Fn(Vec3) -> Vec3 + Copy + use<> {
    let (mid, k) = (s.mid, s.size);
    move |p: Vec3| {
        let v = p - mid;
        let hangs = ((-v.y / k) / 0.08).clamp(0.0, 1.0);
        v.normalize_or(Vec3::Y).lerp(Vec3::new(v.x, 0.0, v.z).normalize_or(Vec3::X), hangs)
    }
}

/// A ringlet round a path.
fn coil(path: &[Vec3], r: f32, from: f32, out: impl Fn(Vec3) -> Vec3) -> Vec<Vec3> {
    let long: f32 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    let turns = long / (r * 3.4);
    let n = ((turns * 6.0) as usize).clamp(6, 90);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let c = along(path, t);
            let way = (along(path, (t + 0.04).min(1.0)) - along(path, (t - 0.04).max(0.0))).normalize_or(Vec3::NEG_Y);
            let x = way.cross(out(c)).normalize_or(Vec3::Z);
            let y = x.cross(way);
            let w = (from + t * turns) * std::f32::consts::TAU;
            c + (x * w.cos() + y * w.sin()) * (r * soft(t * 5.0) * (1.0 - 0.3 * t))
        })
        .collect()
}

/// A ball of hair, or a tie round it: a ring about `axis`.
fn ball(m: &mut Maker, at: Vec3, axis: Vec3, r: f32, flat: f32, hole: Option<f32>, light: f32) {
    let first = m.out.corners.len() as u32;
    const N: usize = 16;
    const R: usize = 8;
    let x = axis.any_orthonormal_vector();
    let y = axis.cross(x);
    let (joint, weight) = m.weights(at.y);
    for i in 0..=R {
        for j in 0..N {
            let a = j as f32 / N as f32 * std::f32::consts::TAU;
            let ring = x * a.cos() + y * a.sin();
            let (p, n) = match hole {
                Some(h) => {
                    let b = i as f32 / R as f32 * std::f32::consts::TAU;
                    let n = ring * b.cos() + axis * b.sin();
                    (ring * h + n * r, n)
                }
                None => {
                    let b = i as f32 / R as f32 * std::f32::consts::PI;
                    let n = ring * b.sin() + axis * b.cos();
                    (r * (ring * b.sin() + axis * (b.cos() * flat)), n)
                }
            };
            m.out.corners.push(Corner {
                at: at + p,
                normal: n,
                tangent: ring.extend(1.0),
                joint,
                weight,
                tint: Vec3::splat(light),
                open: 1.0,
                ..Corner::default()
            });
        }
    }
    for i in 0..R as u32 {
        for j in 0..N as u32 {
            let id = |i: u32, j: u32| first + i * N as u32 + j % N as u32;
            let q = [id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)];
            m.out.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
}

/// All locks of a style. `level` 0 is the fullest.
pub fn grow(f: &Figure, s: &Skull, style: Hair, w: Way, level: usize) -> Shell {
    let mut m = maker(f, s);
    m.bare = w.bare;
    let mut dice = Dice(19);
    let k = s.size;
    let fine = [1, 2, 3, 4][level.min(3)];
    let round = away(s);
    let body = Trunk::new(f, s);
    let side = |d: &mut Dice, n: i32, i: i32| (i as f32 + 0.5 + 0.55 * d.both()) / n as f32;
    match style {
        Hair::Long | Hair::Bob | Hair::Curly => {
            let curly = style == Hair::Curly;
            let end = s.mid.y - (w.long - 0.06) * k;
            let layers = [3, 3, 2, 1][level.min(3)];
            // A soft body under them, so that no light shines through.
            m.out.join(cap(
                f,
                s,
                72 / fine.min(2),
                24 / fine.min(2),
                |_, i| 0.005 * k * soft(i / 14.0),
                |_, _| 0.45,
            ));
            for layer in 0..layers {
                let many = if curly { 34 } else { 38 } / fine.min(2) as i32;
                let off = (0.003 + 0.0055 * layer as f32) * k * if curly { 1.9 } else { 1.0 };
                for i in 0..many {
                    let t = side(&mut dice, many, i);
                    // Closer together before the ears.
                    let turn = (t * 2.0 - 1.0) * 180.0;
                    let turn = turn.signum() * (53.0 + turn.abs() * (127.0 / 180.0)) + 4.0 * dice.both();
                    let back = soft((turn.abs() - 58.0) / 65.0);
                    let from = part_at((back + 0.10 * dice.both()).clamp(0.0, 1.0), w.parting);
                    let from = (from + Vec3::Z * turn.signum() * (0.012 + 0.25 * back * dice.roll())).normalize();
                    let up = end + (0.010 + 0.030 * dice.roll() * layer as f32 + if curly { 0.05 * dice.roll() } else { 0.0 }) * k;
                    let path = curtain(&m, &body, from, turn, off, up, w.wave, turn * 0.03 + dice.roll());
                    if curly {
                        let path = coil(&path, (0.0105 + 0.004 * dice.roll()) * k, dice.roll(), round);
                        let l = Lock {
                            wide: 0.0072 * k * if fine > 1 { 1.5 } else { 1.0 },
                            deep: 0.8,
                            ends: (0.6, 0.45),
                            light: 0.62 + 0.18 * layer as f32 + 0.15 * dice.both(),
                            seed: dice.roll() * 90.0,
                            across: 4,
                        };
                        lock(&mut m, &path, round, l, fine);
                        continue;
                    }
                    let l = Lock {
                        wide: (0.0130 + 0.006 * dice.roll()) * k * if fine > 1 { 1.7 } else { 1.0 },
                        deep: 0.24,
                        ends: (0.45, 0.12),
                        light: 0.60 + 0.17 * layer as f32 + 0.12 * dice.both(),
                        seed: dice.roll() * 90.0,
                        across: 7,
                    };
                    lock(&mut m, &path, round, l, fine);
                }
            }
            // Loose thin ones over it.
            let bare = w.bare && fine == 1;
            for _ in 0..if curly { 0 } else { 26 / (fine * fine) * if bare { 5 } else { 1 } } {
                let turn = dice.both().signum() * (54.0 + 120.0 * dice.roll());
                let from = part_at(soft((turn.abs() - 58.0) / 65.0), w.parting);
                let up = end + 0.05 * k * dice.roll();
                let path = curtain(&m, &body, from, turn, (0.015 + 0.003 * dice.roll()) * k, up, w.wave, turn * 0.03);
                let l = Lock {
                    wide: if bare { 0.0011 + 0.0012 * dice.roll() } else { 0.004 } * k,
                    deep: 0.5,
                    ends: (0.4, 0.1),
                    light: 1.0 + 0.2 * dice.both(),
                    seed: dice.roll() * 90.0,
                    across: if bare { 3 } else { 7 },
                };
                lock(&mut m, &path, round, l, fine);
            }
        }
        Hair::Ponytail | Hair::Bun | Hair::Topknot | Hair::Braids => {
            combed(&mut m, f, style, w, fine, &mut dice);
        }
        Hair::Swept => {
            m.out.join(cap(
                f,
                s,
                72 / fine.min(2),
                24 / fine.min(2),
                |_, i| 0.006 * k * soft(i / 14.0),
                |_, _| 0.5,
            ));
            for layer in 0..5 {
                let many = (40 - 4 * layer) / fine as i32;
                for i in 0..many {
                    // Forward ones first go up; all go back and then down.
                    let turn = (side(&mut dice, many, i) * 2.0 - 1.0) * 112.0;
                    let mut d = dir(turn, hairline(turn.abs()) + 1.0);
                    let step = 0.10;
                    let go = |d: Vec3| {
                        let way = Vec3::new(-1.0, 0.10 - 0.9 * (0.3 - d.x).clamp(0.0, 1.0), -0.12 * d.z);
                        (d + (way - d * d.dot(way)).normalize_or(Vec3::NEG_Y) * step).normalize()
                    };
                    for _ in 0..((layer as f32 + 0.6 * dice.roll()) * 4.6) as usize * (layer > 0) as usize {
                        d = go(d);
                    }
                    let many = ((w.long * (0.8 + 0.3 * dice.roll()) / (0.095 * step)) as usize).clamp(4, 40);
                    let mut path = Vec::new();
                    for i in 0..=many {
                        let t = i as f32 / many as f32;
                        if s.grows(s.mid + d * 0.1) < -8.0 && i > 3 {
                            break;
                        }
                        let high = (0.005 + 0.012 * soft((d.y - 0.3) / 0.5)) * k;
                        let lift = 0.0015 * k + high * soft(t * 3.0) + 0.001 * k * layer as f32;
                        path.push(s.mid + d * (s.far(d) + if layer > 0 { lift.max(high * 0.6) } else { lift }));
                        d = go(d);
                    }
                    let l = Lock {
                        wide: (0.0125 + 0.004 * dice.roll()) * k * fine as f32,
                        deep: 0.28,
                        ends: (0.55, 0.12),
                        light: 0.7 + 0.13 * layer as f32 + 0.12 * dice.both(),
                        seed: dice.roll() * 90.0,
                        across: 7,
                    };
                    lock(&mut m, &path, round, l, fine);
                }
            }
        }
        Hair::Crop => {
            m.out.join(cap(
                f,
                s,
                72 / fine.min(2),
                24 / fine.min(2),
                |d, i| (0.002 + 0.006 * d.y.max(0.0)) * k * soft(i / 10.0),
                |_, _| 0.55,
            ));
            let far = [0.0072, 0.0115, 0.02, 0.03][level.min(3)] * k;
            let mut list: Vec<Vec3> = Vec::new();
            for r in roots(f, s, 6000, &mut dice) {
                if list.iter().all(|o| o.distance(r) > far) {
                    list.push(r);
                }
            }
            // The crown's lie over the nape's.
            list.sort_by(|a, b| a.y.total_cmp(&b.y));
            for r in list {
                let a = (r - s.mid).normalize_or(Vec3::Y);
                let top = soft((a.y - 0.30) / 0.5);
                let way = Vec3::new(0.62, -0.1, -0.45) * top + Vec3::new(-0.35, -0.95, 0.0) * (1.0 - top);
                let way = way + Vec3::new(dice.both(), dice.both(), dice.both()) * 0.22;
                let way = (way - a * a.dot(way)).normalize_or(Vec3::NEG_Y);
                let long = w.long * k * (0.60 + 0.45 * top) * (0.8 + 0.4 * dice.roll());
                let lift = (0.0015 + 0.010 * top) * k;
                let path: Vec<Vec3> = (0..=5)
                    .map(|i| {
                        let t = i as f32 / 5.0;
                        let d = (a * 0.095 + way * (long / k * t)).normalize_or(a);
                        s.mid + d * (s.far(d) + lift * (t * 2.5).sin().max(0.0) + 0.001 + 0.0025 * t * k)
                    })
                    .collect();
                let l = Lock {
                    wide: far * 0.58,
                    deep: 0.35,
                    ends: (0.6, 0.05),
                    light: 0.72 + 0.35 * dice.roll(),
                    seed: dice.roll() * 90.0,
                    across: 3,
                };
                lock(&mut m, &path, round, l, fine + 1);
            }
        }
        _ => {}
    }
    let high = if w.bare { 0.0065 } else { 0.012 };
    if w.fringe > 0.0 && !matches!(style, Hair::Crop | Hair::Swept) {
        for layer in 0..2 {
            let many = 17 / fine.min(2) as i32;
            for i in 0..many {
                let turn = (side(&mut dice, many, i) * 2.0 - 1.0) * 46.0;
                let from = dir(turn * 0.8, 58.0 + 6.0 * dice.roll());
                let low = 33.0 + (5.5 - 33.0) * w.fringe + 3.0 * dice.both();
                let to = dir(turn * 1.05 - w.parting * 9.0, low - 0.10 * turn.abs());
                let path: Vec<Vec3> = (0..=8)
                    .map(|i| {
                        let t = i as f32 / 8.0;
                        let d = over(from, to, t);
                        s.mid + d * (s.far(d) + 0.002 + (high + 0.003 * layer as f32) * k * soft(t * 2.5))
                    })
                    .collect();
                let l = Lock {
                    wide: 0.0115 * k * if fine > 1 { 1.8 } else { 1.0 },
                    deep: 0.26,
                    ends: (0.5, 0.25),
                    light: 0.8 + 0.12 * layer as f32 + 0.12 * dice.both(),
                    seed: dice.roll() * 90.0,
                    across: 7,
                };
                lock(&mut m, &path, round, l, fine);
            }
        }
    }
    m.out.normals();
    m.out
}

/// Combed back from the hairline to a knot, and what hangs or is wound
/// there.
fn combed(m: &mut Maker, f: &Figure, style: Hair, w: Way, fine: usize, dice: &mut Dice) {
    let s = m.skull;
    let k = s.size;
    let round = away(s);
    let braids = style == Hair::Braids;
    m.out.join(cap(
        f,
        s,
        72 / fine.min(2),
        24 / fine.min(2),
        |_, i| 0.0035 * k * soft(i / 14.0),
        |_, _| 0.5,
    ));
    let at = knot(s, style);
    let goal = |turn: f32| match at {
        Some(p) => (p - s.mid).normalize_or(Vec3::NEG_X),
        None => dir(if turn < 0.0 { -128.0 } else { 128.0 }, -14.0),
    };
    for layer in 0..3 {
        let many = 46 / fine as i32;
        for i in 0..many {
            let turn = (i as f32 + 0.5 + 0.4 * dice.both()) / many as f32 * 360.0 - 180.0;
            let to = goal(turn);
            let a = if braids && layer > 0 {
                // From the parting down to the plait.
                let s = (i % (many / 2).max(1)) as f32 / (many / 2).max(1) as f32;
                let p = part_at(s * 2.4, w.parting * (1.0 - s).max(0.0));
                (p + Vec3::Z * turn.signum() * 0.012).normalize()
            } else {
                dir(turn, hairline(turn.abs()) + 0.8 + 1.2 * dice.roll())
            };
            let from = if braids {
                a
            } else {
                over(a, to, layer as f32 * 0.10 * dice.roll())
            };
            let path: Vec<Vec3> = (0..=10)
                .map(|i| {
                    let t = i as f32 / 10.0;
                    let d = over(from, to, t * 0.97);
                    let lift =
                        (0.0015 + 0.0016 * layer as f32) * k * soft(t * 4.0) + 0.004 * k * (t * 3.1).sin().max(0.0) + 0.008 * k * t.powi(5);
                    s.mid + d * (s.far(d) + 0.0008 + lift)
                })
                .collect();
            let l = Lock {
                wide: (0.0085 + 0.0035 * dice.roll()) * k * fine as f32,
                deep: 0.22,
                ends: (0.75, 0.35),
                light: 0.72 + 0.10 * layer as f32 + 0.14 * dice.both(),
                seed: dice.roll() * 90.0,
                across: 7,
            };
            lock(m, &path, round, l, fine);
        }
    }
    let Some(knot) = at else { return };
    let to = (knot - s.mid).normalize_or(Vec3::NEG_X);
    if style == Hair::Ponytail {
        m.mane = f.find("mane").map(|j| j as u8);
        ball(m, knot + to * 0.010 * k, to, 0.0055 * k, 1.0, Some(0.0145 * k), 0.25);
        let many = 34 / fine.min(3);
        for i in 0..many {
            let layer = i as f32 / many as f32;
            let a = i as f32 * 2.4;
            let v = Vec3::new(a.cos() * 0.6, 0.0, a.sin()) * (0.35 + 0.65 * layer);
            let far = w.long * k * (0.80 + 0.20 * dice.roll());
            let free = m.mane.is_some();
            let path: Vec<Vec3> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0;
                    // Out of the tie in a bow, a bundle that narrows to its end.
                    let thick = 0.008 + 0.030 * (std::f32::consts::PI * t.powf(0.55)).sin().max(0.0) + 0.004 * t;
                    let bow = 0.010 + 0.050 * (1.0 - (-t * 6.0).exp());
                    let fall = far * t - 0.030 * k * (1.0 - (2.0 * (t * 6.0).min(1.0) - 1.0).powi(2));
                    let a = fall / (0.11 * k) * std::f32::consts::TAU + a * 0.2;
                    let wavy = Vec3::new(a.cos(), 0.0, a.sin()) * (w.wave * 0.012 * soft(t * 2.0));
                    let p = knot + (to * bow + v * thick + wavy) * k - Vec3::Y * fall;
                    if free { p } else { m.clear(p, 0.004) }
                })
                .collect();
            let c = knot + to * 0.05 * k;
            let l = Lock {
                wide: (0.0115 + 0.004 * dice.roll()) * k * if fine > 1 { 1.6 } else { 1.0 },
                deep: 0.35,
                ends: (0.5, 0.08),
                light: 0.62 + 0.30 * layer + 0.12 * dice.both(),
                seed: dice.roll() * 90.0,
                across: 7,
            };
            lock(
                m,
                &path,
                move |p| Vec3::new(p.x - c.x, 0.0, p.z - c.z).normalize_or(Vec3::NEG_X),
                l,
                fine,
            );
        }
        m.mane = None;
    } else {
        let big = if style == Hair::Bun { 0.036 } else { 0.022 } * k;
        let c = knot + to * big * 0.55;
        ball(m, c, to, big * 0.93, 0.80, None, 0.55);
        // Two rows wound round it, and a few across.
        for i in 0..26 / fine {
            let layer = i % 3;
            let tilt = [0.05, 0.62, 1.05][layer] + 0.10 * dice.both();
            let x = to.any_orthonormal_vector();
            let z = to.cross(x);
            let from = dice.roll() * std::f32::consts::TAU;
            let sweep = 1.6 + 1.2 * dice.roll();
            let path: Vec<Vec3> = (0..=10)
                .map(|i| {
                    let t = i as f32 / 10.0;
                    let a = from + sweep * t;
                    let h = tilt + 0.35 * (t - 0.5);
                    c + ((x * a.cos() + z * a.sin()) * h.cos() + to * (h.sin() * 0.80)) * big * 1.02
                })
                .collect();
            let l = Lock {
                wide: big * 0.30 * if fine > 1 { 1.4 } else { 1.0 },
                deep: 0.42,
                ends: (0.35, 0.25),
                light: 0.75 + 0.30 * dice.roll(),
                seed: dice.roll() * 90.0,
                across: 7,
            };
            lock(m, &path, move |p| (p - c).normalize_or(Vec3::Y), l, fine);
        }
    }
    // A loose tress before each ear.
    if style != Hair::Topknot {
        let body = Trunk::new(f, s);
        for side in [-1.0f32, 1.0] {
            for i in 0..2 {
                let from = dir(side * (57.0 + 5.0 * i as f32), 30.0);
                let end = s.mid.y - (0.085 + 0.02 * dice.roll()) * k;
                let path = curtain(
                    m,
                    &body,
                    from,
                    side * (60.0 + 6.0 * i as f32),
                    0.007 * k,
                    end,
                    w.wave.max(0.35),
                    i as f32,
                );
                let l = Lock {
                    wide: 0.0034 * k,
                    deep: 0.6,
                    ends: (0.5, 0.1),
                    light: 0.95,
                    seed: dice.roll() * 90.0,
                    across: 7,
                };
                lock(m, &path, round, l, fine);
            }
        }
    }
}
