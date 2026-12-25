//! What is carried on the body: pouches, webbing, a backpack, buckles, a
//! chin strap, laces, and a cape that hangs from the shoulders.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};
use voxel_human::Figure;

use super::hair::{Skull, dir};
use super::paint::rough;
use super::shape::{Corner, Rays, Shell};
use super::wear::{Kind, Lay, Map, Wear, sew};

fn soft(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// A box with round edges. `like` gives the joints; `to` its front, up and
/// side; `half` half its size that way.
pub fn slab(like: &Corner, mid: Vec3, to: [Vec3; 3], half: Vec3, round: f32) -> Shell {
    const N: usize = 5;
    let round = round.min(half.min_element());
    // Close together where the edges are.
    let line = |h: f32| [-h, -h + round * 0.4, 0.0, h - round * 0.4, h];
    let mut s = Shell::default();
    for face in 0..6 {
        let (a, b, c) = [(0, 1, 2), (1, 2, 0), (2, 0, 1)][face / 2];
        let sign = [1.0, -1.0][face % 2];
        let from = s.corners.len() as u32;
        for i in 0..N {
            for j in 0..N {
                let mut q = [0.0; 3];
                q[a] = half[a] * sign;
                q[b] = line(half[b])[i];
                q[c] = line(half[c])[j];
                let q = Vec3::from(q);
                let core = q.clamp(round - half, half - round);
                let q = core + (q - core).normalize_or_zero() * round;
                s.corners.push(Corner {
                    at: mid + to[0] * q.x + to[1] * q.y + to[2] * q.z,
                    tint: Vec3::ONE,
                    ..*like
                });
            }
        }
        for i in 0..N as u32 - 1 {
            for j in 0..N as u32 - 1 {
                let id = |i: u32, j: u32| from + i * N as u32 + j;
                let q = [id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)];
                let mut two = [[q[0], q[1], q[2]], [q[0], q[2], q[3]]];
                if sign < 0.0 {
                    two.iter_mut().for_each(|t| t.swap(1, 2));
                }
                s.faces.extend(two);
            }
        }
    }
    s.weld();
    s.normals();
    out_side(&mut s, mid);
    s
}

/// Sides that look out from a middle.
fn out_side(s: &mut Shell, mid: Vec3) {
    let sum: f32 = s.corners.iter().map(|c| c.normal.dot(c.at - mid)).sum();
    if sum < 0.0 {
        s.faces.iter_mut().for_each(|f| f.swap(1, 2));
        s.normals();
    }
}

/// A round cord through places of the cloth.
pub fn cord(line: &[Corner], r: f32) -> Shell {
    const N: usize = 5;
    let mut s = Shell::default();
    if line.len() < 2 {
        return s;
    }
    for (i, c) in line.iter().enumerate() {
        let d = (line[(i + 1).min(line.len() - 1)].at - line[i.saturating_sub(1)].at).normalize_or(Vec3::Y);
        let x = (c.normal - d * c.normal.dot(d)).normalize_or(d.any_orthonormal_vector());
        let y = d.cross(x);
        for k in 0..N {
            let (b, a) = (k as f32 / N as f32 * TAU).sin_cos();
            let n = x * a + y * b;
            s.corners.push(Corner {
                at: c.at + n * r,
                normal: n,
                tint: Vec3::ONE,
                ..*c
            });
        }
    }
    let id = |i: usize, k: usize| (i * N + k % N) as u32;
    for i in 0..line.len() - 1 {
        for k in 0..N {
            s.faces.extend([
                [id(i, k), id(i, k + 1), id(i + 1, k + 1)],
                [id(i, k), id(i + 1, k + 1), id(i + 1, k)],
            ]);
        }
    }
    s
}

/// To ask where a cloth is.
pub struct Surface<'a> {
    s: &'a Shell,
    rays: Rays,
}

impl Surface<'_> {
    pub fn new(s: &Shell) -> Surface<'_> {
        let tris = s.faces.iter().map(|t| t.map(|i| s.corners[i as usize].at)).collect();
        Surface { s, rays: Rays::new(tris) }
    }

    /// The first place of it on a way, with its joints and the way it faces.
    pub fn hit(&self, from: Vec3, way: Vec3, far: f32) -> Option<Corner> {
        if self.s.faces.is_empty() {
            return None;
        }
        let at = from + way * self.rays.first(from, way, far)?;
        let near = |c: &&Corner| (c.at - at).length_squared();
        let like = self.s.corners.iter().min_by(|a, b| near(a).total_cmp(&near(b)))?;
        Some(Corner { at, ..*like })
    }
}

/// The parts of a row of pouches: the bags, their flaps, the buckles.
pub type Row = [Shell; 3];

/// `n` pouches side by side in front, at a height.
pub fn pouches(m: &Map, raw: &Shell, n: u32, y: f32, high: f32) -> Row {
    let k = m.tall / 1.75;
    let on = Surface::new(raw);
    let mut out: Row = Default::default();
    let wide = 0.074 * k;
    for i in 0..n {
        // From the middle of the front to the sides, by how wide each is.
        let turn = (i as f32 - (n as f32 - 1.0) * 0.5) * (wide + 0.007) / (0.155 * k);
        let d = Vec3::new(turn.cos(), 0.0, turn.sin());
        let from = Vec3::new(m.neck.x, y, 0.0) + d * 0.6;
        let Some(c) = on.hit(from, -d, 0.6) else { continue };
        let front = Vec3::new(c.normal.x, 0.0, c.normal.z).normalize_or(d).lerp(d, 0.5).normalize_or(d);
        let to = [front, Vec3::Y, front.cross(Vec3::Y)];
        let deep = 0.019 * k;
        let half = Vec3::new(deep, high * 0.5, wide * 0.5);
        out[0].join(slab(&c, c.at + front * (deep - 0.004), to, half, 0.009 * k));
        let flap = Vec3::new(deep + 0.003, high * 0.19, wide * 0.5 + 0.0025);
        out[1].join(slab(&c, c.at + front * (deep - 0.003) + Vec3::Y * high * 0.33, to, flap, 0.008 * k));
        let lock = Vec3::new(0.0035, 0.011, 0.010) * k;
        out[2].join(slab(
            &c,
            c.at + front * (deep * 2.0 + 0.001) + Vec3::Y * high * 0.11,
            to,
            lock,
            0.002,
        ));
    }
    out
}

/// A backpack's bags; its straps, their buckles; the roll on top; the
/// straps over the shoulders.
pub struct Pack {
    pub bags: Shell,
    pub flaps: Shell,
    pub webs: Shell,
    pub locks: Shell,
    pub roll: Shell,
}

pub fn backpack(f: &Figure, all: &[Corner], m: &Map, w: &Wear) -> Pack {
    let k = m.tall / 1.75 * (w.size.unwrap_or(1.0)).clamp(0.4, 1.6);
    let chest = f.find("chest").unwrap_or(0) as u8;
    let like = Corner {
        joint: [chest, 0, 0, 0],
        weight: [1.0, 0.0, 0.0, 0.0],
        tint: Vec3::ONE,
        open: 1.0,
        tangent: Vec3::Z.extend(1.0),
        ..Corner::default()
    };
    let (high, wide, deep) = (0.42 * k, 0.30 * k, 0.15 * k);
    let top = m.neck.y - 0.045 * m.tall;
    let y = top - high * 0.5;
    let near = all
        .iter()
        .filter(|c| m.arm_share(c) < 0.2 && c.at.z.abs() < 0.10 && (top - 0.22 * k..top).contains(&c.at.y));
    let back = near.map(|c| c.at.x).fold(f32::MAX, f32::min) - m.bulk.get() - 0.004;
    let to = [Vec3::NEG_X, Vec3::Y, Vec3::Z];
    let bag = |x: f32, up: f32, z: f32, half: [f32; 3], round: f32| {
        slab(&like, Vec3::new(back - x, y + up, z), to, Vec3::from(half), round)
    };
    let mut p = Pack {
        bags: bag(deep * 0.5, 0.0, 0.0, [deep * 0.5, high * 0.5, wide * 0.5], 0.042 * k),
        flaps: bag(
            deep * 0.52,
            high * 0.45,
            0.0,
            [deep * 0.56, 0.048 * k, wide * 0.52],
            0.034 * k,
        ),
        webs: Shell::default(),
        locks: Shell::default(),
        roll: Shell::default(),
    };
    let pocket = 0.036 * k;
    p.bags.join(bag(
        deep + pocket * 0.5,
        -high * 0.22,
        0.0,
        [pocket, high * 0.21, wide * 0.36],
        0.022 * k,
    ));
    p.flaps.join(bag(
        deep + pocket * 0.6,
        -high * 0.055,
        0.0,
        [pocket * 1.02, 0.030 * k, wide * 0.375],
        0.016 * k,
    ));
    for s in [-1.0f32, 1.0] {
        p.bags.join(bag(
            deep * 0.5,
            -high * 0.20,
            s * (wide * 0.5 + 0.022 * k),
            [deep * 0.36, high * 0.22, 0.034 * k],
            0.022 * k,
        ));
        p.flaps.join(bag(
            deep * 0.5,
            -high * 0.005,
            s * (wide * 0.5 + 0.022 * k),
            [deep * 0.38, 0.022 * k, 0.037 * k],
            0.014 * k,
        ));
        // Down over the lid to the bottom.
        let z = s * wide * 0.25;
        p.webs.join(bag(
            deep + 0.001,
            high * 0.10,
            z,
            [0.006 * k, high * 0.36, 0.011 * k],
            0.003,
        ));
        p.webs.join(bag(
            deep * 0.56 + deep * 0.52,
            high * 0.44,
            z,
            [0.007 * k, 0.050 * k, 0.011 * k],
            0.003,
        ));
        p.locks
            .join(bag(deep + 0.010 * k, high * 0.27, z, [0.006 * k, 0.016 * k, 0.015 * k], 0.003));
        p.locks.join(bag(
            deep + pocket * 1.62,
            -high * 0.11,
            z * 0.7,
            [0.004 * k, 0.012 * k, 0.011 * k],
            0.002,
        ));
    }
    if w.roll.is_some() {
        let r = 0.060 * k;
        p.roll = bag(deep * 0.55, high * 0.5 + 0.045 * k + r * 0.75, 0.0, [r, r, wide * 0.68], r);
        for s in [-1.0f32, 1.0] {
            p.webs.join(bag(
                deep * 0.55,
                high * 0.5 + 0.045 * k + r * 0.75,
                s * wide * 0.36,
                [r + 0.003, r + 0.003, 0.011 * k],
                0.010 * k,
            ));
        }
    }
    p
}

/// The two straps of a pack: over the shoulder and down to the ribs.
pub fn straps(f: &Figure, all: &[Corner], m: &Map, w: &Wear, level: usize) -> Shell {
    let t = m.tall;
    let mut like = w.clone();
    like.kind = Kind::Vest;
    like.loose = Some(m.bulk.get() + 0.007);
    let mut s = sew(f, all, m, &like, &[], 0.004, level);
    s.cut(|c| {
        let (z, down) = (c.at.z.abs(), (m.neck.y - c.at.y) / t);
        let ahead = c.at.x > m.neck.x;
        // Outward to the arm as it goes down the chest.
        let mid = 0.066 * t + if ahead { 0.016 * t * soft((down - 0.05) / 0.12) } else { 0.0 };
        (0.0145 * t - (z - mid).abs()).min(if ahead {
            (0.185 - down) * t
        } else {
            (0.10 - down) * t
        })
    });
    s.normals();
    if level < 3 {
        s.hem(0.007, 0.010);
    }
    s
}

/// Bands of webbing sewn on a vest, one under another.
pub fn webbing(m: &Map, c: &Corner) -> f32 {
    let k = m.tall / 1.75;
    let down = (m.neck.y - 0.115 * m.tall - c.at.y) / (0.047 * k);
    let band = 0.0115 * k - (down - down.round()).abs() * 0.047 * k;
    let side = 0.118 * k - c.at.z.abs();
    let facing = c.normal.x.abs() - 0.45;
    band.min(side).min(facing * 0.1).min((down + 0.4) * 0.02)
}

/// The strap that holds a helmet, along the jaw and under the chin.
pub fn chin_strap(f: &Figure, w: &Wear) -> Shell {
    let s = Skull::new(f);
    let head = f.find("head").unwrap_or(0) as u8;
    let Some(skin) = f.part("skin") else { return Shell::default() };
    let near = |t: &&[u32; 3]| (f.at[t[0] as usize] - s.mid).length() < 0.24;
    let tris = skin.levels[1].iter().filter(near).map(|t| t.map(|i| f.at[i as usize])).collect();
    let rays = Rays::new(tris);
    let line: &[(f32, f32)] = &[
        (84.0, -4.0),
        (80.0, -20.0),
        (73.0, -34.0),
        (62.0, -46.0),
        (46.0, -55.0),
        (26.0, -60.5),
        (0.0, -62.0),
    ];
    let mut turns: Vec<(f32, f32)> = line.to_vec();
    turns.extend(line.iter().rev().skip(1).map(|p| (-p.0, p.1)));
    let mut rows: Vec<(Vec3, Vec3)> = Vec::new();
    for (i, (turn, up)) in turns.iter().enumerate() {
        let d = dir(*turn, *up);
        // From outside inward, or it would find the mouth.
        let Some(far) = rays.first(s.mid + d * 0.24, -d, 0.24).map(|t| 0.24 - t) else {
            continue;
        };
        let off = if i == 0 || i + 1 == turns.len() { w.loose() } else { 0.0045 };
        rows.push((s.mid + d * (far + off), d));
    }
    // Taut from one place to the next.
    for _ in 0..2 {
        let old = rows.clone();
        for i in 1..rows.len().saturating_sub(1) {
            let mid = (old[i - 1].0 + old[i + 1].0) * 0.5;
            let (p, d) = rows[i];
            rows[i].0 = p + d * (mid - p).dot(d).max(0.0);
        }
    }
    let mut out = Shell::default();
    for (i, (p, d)) in rows.iter().enumerate() {
        let along = (rows[(i + 1).min(rows.len() - 1)].0 - rows[i.saturating_sub(1)].0).normalize_or(Vec3::Z);
        let wide = along.cross(*d).normalize_or(Vec3::X);
        for e in [-1.0f32, 1.0] {
            out.corners.push(Corner {
                at: *p + wide * (e * 0.0085),
                normal: *d,
                tangent: along.extend(1.0),
                joint: [head, 0, 0, 0],
                weight: [1.0, 0.0, 0.0, 0.0],
                tint: Vec3::ONE,
                open: 1.0,
                ..Corner::default()
            });
        }
    }
    for i in 0..(rows.len() as u32).saturating_sub(1) {
        let a = i * 2;
        out.faces.extend([[a, a + 1, a + 3], [a, a + 3, a + 2]]);
    }
    let up: f32 = out
        .faces
        .iter()
        .map(|t| {
            let p = t.map(|i| out.corners[i as usize]);
            (p[1].at - p[0].at).cross(p[2].at - p[0].at).dot(p[0].normal)
        })
        .sum();
    if up < 0.0 {
        out.faces.iter_mut().for_each(|t| t.swap(1, 2));
    }
    out.normals();
    out.hem(0.0025, 0.004);
    out
}

/// Rows of corners from the neck to the hem of a cape.
pub fn cape_rows(level: usize) -> usize {
    84 / [1, 2, 3, 6][level.min(3)]
}

/// A cape: round the neck, over the shoulders, down behind in folds.
pub fn cape(f: &Figure, m: &Map, w: &Wear, level: usize) -> Shell {
    let k = m.tall / 1.75;
    let lay = match &m.stands {
        Some(by) => Lay::posed(by),
        None => Lay::new(f),
    };
    let (Some(chest), Some(spine), Some(hips), Some(neck)) = (f.find("chest"), f.find("spine"), f.find("hips"), f.find("neck")) else {
        return Shell::default();
    };
    let (stand, _) = f.posed(&lay.to);
    // What it hangs over: the trunk, the upper arms and the legs.
    let under = |n: &str| ["chest", "spine", "hips", "collar", "arm", "leg", "knee", "neck", "breast"].iter().any(|k| n.starts_with(k));
    let used: std::collections::BTreeSet<u32> = f
        .part("tights")
        .map(|p| p.levels[1].iter().flatten().copied().collect())
        .unwrap_or_default();
    let body: Vec<Vec3> = used
        .into_iter()
        .map(|i| i as usize)
        .filter(|i| (0..4).all(|j| f.weight[*i][j] < 0.05 || under(&f.joints[f.joint[*i][j] as usize].name)))
        .map(|i| stand[i])
        .collect();
    let top = lay.joint(f, neck) + Vec3::new(-0.006 * k, -0.010 * k, 0.0);
    // Upright, however the back leans.
    let floor = stand.iter().map(|p| p.y).fold(f32::MAX, f32::min) + 0.015;
    let hem = (lay.joint(f, hips).y - w.low()).max(floor);
    let long = (top.y - hem).max(0.15);
    let (cols, rows) = (2 * cape_rows(level), cape_rows(level));
    let folds = w.folds.unwrap_or(8) as f32;
    let room = m.bulk.get() + 0.020;
    let mut s = Shell::default();
    for c in 0..=cols {
        let turn = 24.0 + 312.0 * c as f32 / cols as f32;
        let side = turn.min(360.0 - turn);
        let way = Vec2::from_angle(turn.to_radians());
        // In front it is short, and falls back over the arm.
        let part = soft((side - 24.0) / 78.0).powf(1.6);
        let own = 0.075 * k + (long - 0.075 * k) * part;
        let mut far = 0.062 * k + room * 0.4;
        for r in 0..=rows {
            let t = r as f32 / rows as f32;
            let y = top.y + 0.012 * k * (1.0 - t * 12.0).max(0.0) - own * (0.35 * t + 0.65 * t * t);
            let need = body.iter().filter(|p| (p.y - y).abs() < 0.022).map(|p| {
                let q = Vec2::new(p.x - top.x, p.z - top.z);
                way.dot(q) + room - 0.55 * way.perp_dot(q).abs()
            });
            let step = own * (0.35 + 1.3 * t) / rows as f32;
            far = need.fold(far + step * (0.03 + w.flare.unwrap_or(0.10) * 0.9), f32::max);
            let down = (top.y - y) / long;
            let a = turn.to_radians();
            let wander = (rough(Vec3::new(way.x * 1.7, down * 1.3, way.y * 1.7), 37) - 0.5) * 2.6;
            let wave = 0.5 + 0.5 * (a * folds + wander).cos();
            // Rounded ridges, narrow hollows.
            let ridge = wave.powf(0.65);
            let deep = 0.060 * k * soft((down - 0.04) * 1.35);
            let p = far + deep * ridge;
            let at = Vec3::new(top.x + way.x * p, y, top.z + way.y * p);
            let up = |a: f32, b: f32| soft((y - a) / (b - a).max(0.02));
            let (ys, yc) = (lay.joint(f, spine).y, lay.joint(f, chest).y);
            let on_chest = up(ys, yc);
            let on_spine = (1.0 - on_chest) * up(lay.joint(f, hips).y - 0.05, ys);
            let mut corner = lay.corner(
                at,
                Vec2::new(a * 0.25, y),
                vec![
                    (chest, on_chest.max(1e-4)),
                    (spine, on_spine),
                    (hips, (1.0 - on_chest - on_spine).max(0.0)),
                ],
            );
            corner.tint = Vec3::splat(1.0 - 0.42 * (1.0 - ridge) * soft((down - 0.04) * 2.5));
            corner.tangent = Vec3::Z.extend(1.0);
            corner.open = 1.0;
            s.corners.push(corner);
        }
    }
    let id = |c: usize, r: usize| (c * (rows + 1) + r) as u32;
    for c in 0..cols {
        for r in 0..rows {
            let q = [id(c, r), id(c, r + 1), id(c + 1, r + 1), id(c + 1, r)];
            s.faces.extend([[q[0], q[2], q[1]], [q[0], q[3], q[2]]]);
        }
    }
    s.even([10, 5, 2, 0][level.min(3)], 0.5);
    s.normals();
    // Its outside looks away from the neck.
    let mid = Vec3::new(m.neck.x, m.hip, 0.0);
    let sum: f32 = s
        .corners
        .iter()
        .map(|c| Vec2::new(c.normal.x, c.normal.z).dot(Vec2::new(c.at.x - mid.x, c.at.z - mid.z)))
        .sum();
    if sum < 0.0 {
        s.faces.iter_mut().for_each(|t| t.swap(1, 2));
        s.normals();
    }
    s
}

/// The clasp that closes a cape in front of the neck: its cord and its pin.
pub fn clasp(raw: &Shell, rows: usize) -> Option<(Shell, Shell)> {
    let (a, b) = (raw.corners.first()?, raw.corners.get(raw.corners.len().checked_sub(rows + 1)?)?);
    let mid = Corner::between(a, b, 0.5);
    let ahead = Corner {
        at: mid.at + Vec3::X * 0.012,
        normal: Vec3::X,
        ..mid
    };
    let to = [Vec3::X, Vec3::Y, Vec3::Z];
    let pin = |c: &Corner| slab(c, c.at + c.normal * 0.004, to, Vec3::new(0.006, 0.019, 0.019), 0.006);
    let mut pins = pin(&Corner { normal: Vec3::X, ..*a });
    pins.join(pin(&Corner { normal: Vec3::X, ..*b }));
    Some((cord(&[*a, ahead, *b], 0.0035), pins))
}

/// Metres to the side of the middle of a foot, how far a place is behind the
/// toes, and how far over the ankle.
fn on_foot(m: &Map, p: Vec3) -> (f32, f32, f32) {
    let up = p.y - m.foot;
    let mid = m.foot_line(p);
    (p.z.abs() - mid, m.ball().x - p.x, up)
}

/// Parts of laced boots and shoes, metres inside them.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Tongue,
    /// The two edges with the holes for the laces.
    Edges,
    Cap,
    Heel,
    /// The padded upper edge.
    Rim,
}

pub fn part(m: &Map, w: &Wear, what: Part, c: &Corner) -> f32 {
    let k = m.tall / 1.75;
    let (side, back, up) = on_foot(m, c.at);
    let top = m.leg_top(w) - m.foot - up;
    let ahead = if up > 0.03 * k { c.normal.x } else { c.normal.x.max(c.normal.y) } - 0.12;
    let laced = (back - 0.006 * k).min(top - 0.012 * k).min(ahead * 0.05);
    match what {
        Part::Tongue => (0.0125 * k - side.abs()).min((back - 0.002 * k).min(top).min(ahead * 0.05)),
        Part::Edges => (side.abs() - 0.0125 * k).min(0.030 * k - side.abs()).min(laced),
        Part::Cap => (-back - 0.022 * k - 0.35 * side.abs()).min(c.normal.y * 0.05 + 0.03),
        Part::Heel => (m.ankle().x - 0.004 * k - c.at.x).min(0.042 * k - up),
        Part::Rim => 0.024 * k - top,
    }
}

/// Laces crossing over the tongue, and the holes they go through.
pub fn laces(m: &Map, w: &Wear, raw: &Shell) -> (Shell, Shell) {
    let k = m.tall / 1.75;
    let on = Surface::new(raw);
    let (mut cords, mut holes) = (Shell::default(), Shell::default());
    let (ball, ankle) = (m.ball(), m.ankle());
    for side in [-1.0f32, 1.0] {
        // Up the foot, then up the leg.
        let mut rows: Vec<[Option<Corner>; 3]> = Vec::new();
        let zs = [-0.0205, 0.0, 0.0205].map(|z| z * k);
        let mut x = ball.x - 0.014 * k;
        while x > ankle.x + 0.058 * k {
            rows.push(zs.map(|z| {
                let mid = m.foot_line(Vec3::new(x, 0.0, side));
                on.hit(Vec3::new(x, m.foot + 0.07 * k, side * (mid + z)), Vec3::NEG_Y, 0.2)
            }));
            x -= 0.0175 * k;
        }
        let mut y = m.foot + 0.040 * k;
        while y < m.leg_top(w) - 0.016 * k {
            rows.push(zs.map(|z| {
                let mid = m.foot_line(Vec3::new(ankle.x, y, side));
                on.hit(Vec3::new(ankle.x + 0.2, y, side * (mid + z)), Vec3::NEG_X, 0.3)
            }));
            y += 0.021 * k;
        }
        let rows: Vec<[Corner; 3]> = rows
            .into_iter()
            .filter_map(|[a, b, c]| Some([a?, b?, c?]))
            .map(|r| {
                r.map(|c| Corner {
                    at: c.at + c.normal * 0.0042,
                    ..c
                })
            })
            .collect();
        for (i, r) in rows.iter().enumerate() {
            for c in [&r[0], &r[2]] {
                let mut hole = *c;
                hole.at -= c.normal * 0.0025;
                holes.join(super::tailor::button(&hole, 0.0036 * k, 0.0022));
            }
            if i == 0 {
                cords.join(cord(&[r[0], r[1], r[2]], 0.0021 * k));
            }
            let Some(n) = rows.get(i + 1) else { continue };
            for (a, b) in [(r[0], n[2]), (r[2], n[0])] {
                let mut mid = Corner::between(&r[1], &n[1], 0.5);
                mid.at += mid.normal * 0.0012;
                cords.join(cord(&[a, mid, b], 0.0021 * k));
            }
        }
        // A bow at the top.
        if let Some(r) = rows.last() {
            for z in [-1.0f32, 1.0] {
                let go = |out: f32, down: f32, up: f32| Corner {
                    at: r[1].at + r[1].normal * up + Vec3::new(0.0, -down, z * out) * k,
                    ..r[1]
                };
                cords.join(cord(
                    &[
                        go(0.0, 0.0, 0.002),
                        go(0.016, -0.004, 0.006),
                        go(0.030, 0.010, 0.005),
                        go(0.018, 0.014, 0.004),
                        go(0.0, 0.002, 0.003),
                    ],
                    0.0019 * k,
                ));
                cords.join(cord(
                    &[go(0.0, 0.0, 0.003), go(0.008, 0.020, 0.005), go(0.012, 0.042, 0.003)],
                    0.0019 * k,
                ));
            }
        }
    }
    (cords, holes)
}

/// Leather that has been walked in: thick over the toes, creased where the
/// foot bends and round the ankle.
pub fn walked(m: &Map, w: &Wear, s: &mut Shell) {
    let k = m.tall / 1.75;
    s.normals();
    let boots = w.kind == Kind::Boots;
    let worn = w.creases.min(1.0) * 2.0;
    for c in &mut s.corners {
        let p = c.at;
        let (side, back, up) = on_foot(m, p);
        let ahead = soft((p.x - m.ankle().x) / (0.03 * k) + 0.5);
        let over = soft(c.normal.y * 1.4 + 0.1);
        let wobble = (rough(p * 45.0, 17) - 0.5) * 0.012 * k;
        let line = |at: f32, wide: f32, v: f32| (-((v - at * k) / (wide * k)).powi(2)).exp();
        let mut h = 0.0;
        // Across the toes.
        let near = if up < 0.03 * k { over } else { 0.0 };
        for (at, high) in [(0.004, -1.0), (0.013, 0.7), (0.021, -0.9), (0.030, 0.5)] {
            h += high * line(at, 0.0045, back + wobble + side.abs() * 0.12) * near;
        }
        if boots {
            for (i, at) in [0.012, 0.027, 0.041, 0.056, 0.074].into_iter().enumerate() {
                let lean = (i as f32 * 2.1).sin() * 0.35 * side;
                let high = [0.9, -1.0, 1.0, -0.9, 0.6][i];
                h += high * line(at, 0.0068, up + wobble * 1.4 + lean + (1.0 - ahead) * 0.012 * k) * (0.45 + 0.55 * ahead);
            }
            h += (rough(p * 28.0, 19) - 0.5) * 0.9 * soft(up / (0.09 * k));
        }
        let toe = soft((-back + 0.012 * k) / (0.03 * k)) * over * if boots { 0.0085 } else { 0.003 };
        c.at += c.normal * (0.0030 * k * h * worn) + Vec3::Y * (toe * k);
        let dirt = 0.16 * soft(1.0 - (p.y - m.under(p.x)) / (0.03 * k));
        let shine = 0.10 * toe / 0.0085 * (1.0 - side.abs() / (0.04 * k)).max(0.0);
        let shade = 1.0 - (0.26 * (-h).max(0.0) - 0.07 * h.max(0.0)) * worn - dirt + shine;
        c.tint *= shade.clamp(0.5, 1.15) * (1.0 + (rough(p * 60.0, 21) - 0.5) * 0.12);
    }
}

/// How much each corner is on the side of a finger, 0 to 1: a glove is thin
/// there, or two fingers would be one.
pub fn finger_sides(f: &Figure, corners: &[Corner]) -> Vec<f32> {
    let across = ["_l", "_r"].map(|s| {
        let at = |n: &str| f.find(&format!("{n}{s}")).map_or(Vec3::ZERO, |j| f.joints[j].bound);
        (at("little") - at("index")).normalize_or_zero()
    });
    let part = |n: &str| {
        let hand = n.ends_with("_r") as usize;
        let on = ["index", "middle", "ring", "little"].iter().any(|k| n.starts_with(k));
        on.then_some(across[hand])
    };
    corners
        .iter()
        .map(|c| {
            (0..4)
                .filter_map(|i| part(&f.joints[c.joint[i] as usize].name).map(|a| (c.normal.dot(a).abs() * 1.4).min(1.0) * c.weight[i]))
                .sum()
        })
        .collect()
}

/// Fingers that can be told apart: darker between them, seams from the
/// knuckles to the wrist. `skin`: only a little darker between.
pub fn between_fingers(f: &Figure, corners: &[Corner], skin: bool) -> Vec<f32> {
    let mut hands = Vec::new();
    for s in ["_l", "_r"] {
        let at = |n: &str| f.find(&format!("{n}{s}")).map(|j| f.joints[j].bound);
        let (Some(wrist), Some(a), Some(b), Some(c), Some(d)) = (at("hand"), at("index"), at("middle"), at("ring"), at("little")) else {
            continue;
        };
        let across = (d - a).normalize_or(Vec3::X);
        let down = ((b + c) * 0.5 - wrist).normalize_or(Vec3::NEG_Y);
        let mut back = across.cross(down).normalize_or(Vec3::Y);
        // The back of the hand looks up and out with half raised arms.
        if back.y < 0.0 {
            back = -back;
        }
        hands.push((s, wrist, [a, b, c, d], across, back));
    }
    let finger = |n: &str| ["index", "middle", "ring", "little"].iter().position(|k| n.starts_with(k));
    corners
        .iter()
        .map(|c| {
            let k = (1..4).fold(0, |a, b| if c.weight[b] > c.weight[a] { b } else { a });
            let name = f.joints[c.joint[k] as usize].name.as_str();
            let Some((_, wrist, roots, across, back)) = hands.iter().find(|h| name.ends_with(h.0)) else {
                return 1.0;
            };
            let side = c.normal.dot(*across).abs();
            let mut dark = 0.0f32;
            if finger(name).is_some() {
                dark = soft((side - 0.45) / 0.5) * if skin { 0.26 } else { 0.55 };
            }
            if !skin && c.normal.dot(*back) > 0.3 {
                // Three seams on the back, and the knuckles stand out.
                for i in 0..3 {
                    let from = (roots[i] + roots[i + 1]) * 0.5;
                    let v = *wrist - from;
                    let t = ((c.at - from).dot(v) / v.length_squared()).clamp(0.0, 0.62);
                    let q = c.at - from - v * t;
                    let q = q - *back * q.dot(*back);
                    dark = dark.max(0.45 * (-(q.length() / 0.0022).powi(2)).exp());
                }
                let knuckle = roots.iter().map(|r| {
                    let q = c.at - *r;
                    (q - *back * q.dot(*back)).length()
                });
                let near = knuckle.fold(1.0, f32::min);
                dark -= 0.16 * (-(near / 0.009).powi(2)).exp();
            }
            1.0 - dark
        })
        .collect()
}

