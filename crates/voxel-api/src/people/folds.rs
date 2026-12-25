//! What makes cloth look like cloth: folds that gather where the body bends
//! and where something holds the cloth, seams, and hems with a stitch line.
//! All of it is worked out from places on the body, so it fits everyone.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Vec3};
use voxel_human::Figure;

use super::paint::rough;
use super::shape::{Corner, Shell};
use super::wear::{ARMHOLE, Kind, Map, Neck, Wear};

/// How far the joints of the left and the right side are bent, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bent {
    pub elbow: [f32; 2],
    pub knee: [f32; 2],
    /// Thighs lifted forward, as somebody sits.
    pub hip: [f32; 2],
    /// Arms that hang (0) or are lifted to the side or over the head (1).
    pub lift: [f32; 2],
}

impl Bent {
    /// Somebody who moves all the time.
    const MOVES: Bent = Bent {
        elbow: [0.35; 2],
        knee: [0.25; 2],
        hip: [0.1; 2],
        lift: [0.2; 2],
    };

    pub fn new(f: &Figure, stands: Option<&[Mat4]>) -> Bent {
        let Some(by) = stands else { return Bent::MOVES };
        let at = |n: String| f.find(&n).map(|j| by[j].transform_point3(f.joints[j].bound));
        let turn = |a: &str, b: &str, c: &str, s: &str| {
            let (Some(a), Some(b), Some(c)) = (at(format!("{a}{s}")), at(format!("{b}{s}")), at(format!("{c}{s}"))) else {
                return 0.0;
            };
            (b - a).angle_between(c - b)
        };
        let down = |a: &str, b: &str, s: &str| match (at(format!("{a}{s}")), at(format!("{b}{s}"))) {
            (Some(a), Some(b)) => (b - a).angle_between(Vec3::NEG_Y),
            _ => 0.0,
        };
        let both = |f: &dyn Fn(&str) -> f32| ["_l", "_r"].map(|s| f(s).clamp(0.0, 1.0));
        Bent {
            elbow: both(&|s| (turn("arm", "elbow", "hand", s) - 0.15) / 1.4),
            knee: both(&|s| (turn("leg", "knee", "foot", s) - 0.08) / 1.4),
            hip: both(&|s| (down("leg", "knee", s) - 0.15) / 1.3),
            lift: both(&|s| (down("arm", "elbow", s) - 0.25) / 1.2),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Limb {
    Arm(usize),
    Leg(usize),
    Trunk,
}

/// Where a corner is on its limb: the way round it (0 front, a quarter turn
/// outward), the middle's distance, and metres down it.
fn place(m: &Map, w: &Wear, c: &Corner) -> (Limb, f32, f32, f32) {
    let p = c.at;
    let side = (p.z > 0.0) as usize;
    let sign = [-1.0, 1.0][side];
    if w.kind.top() && m.arm_share(c) > 0.5 {
        let v = m.off_arm(p);
        let (x, y) = m.round_arm();
        let v = Vec3::new(v.x, v.y, v.z * sign);
        return (Limb::Arm(side), v.dot(y).atan2(v.dot(x)), v.length(), m.along_arm(p));
    }
    let (mid, _) = m.middle(p, w.kind.legs());
    let v = p - mid;
    if w.kind.legs() && p.y < m.crotch {
        return (
            Limb::Leg(side),
            (v.z * sign).atan2(v.x),
            glam::Vec2::new(v.x, v.z).length(),
            m.crotch - p.y,
        );
    }
    (Limb::Trunk, v.z.atan2(v.x), glam::Vec2::new(v.x, v.z).length(), m.neck.y - p.y)
}

/// One fold: a ridge with a hollow beside it that runs out at both ends.
#[derive(Clone, Copy, Debug)]
struct Fold {
    on: Limb,
    round: f32,
    down: f32,
    /// Radians from the way round the limb.
    way: f32,
    /// Half its length and half its width, metres.
    long: f32,
    wide: f32,
    /// How far its ends bend down.
    bow: f32,
    high: f32,
}

impl Fold {
    fn at(&self, round: f32, r: f32, down: f32) -> f32 {
        let u = (round - self.round + PI).rem_euclid(TAU) - PI;
        // Round the limb it is never longer than the limb.
        let (u, v) = (u * r.clamp(0.03, 0.17), down - self.down);
        let (s, c) = self.way.sin_cos();
        let (a, b) = (u * c + v * s, v * c - u * s);
        let t = a / self.long;
        if t.abs() >= 1.0 {
            return 0.0;
        }
        let b = (b - self.bow * t * t) / (self.wide * (1.0 - 0.45 * t * t));
        if b.abs() > 3.4 {
            return 0.0;
        }
        let ends = (1.0 - t * t).powf(1.4);
        let hollow = |x: f32| (-(x / 0.75).powi(2)).exp();
        self.high * ends * ((-b * b).exp() - 0.50 * hollow(b - 1.55) - 0.18 * hollow(b + 1.7))
    }
}

/// The same numbers for the same piece every time.
struct Dice(u32);
impl Dice {
    /// From -1 to 1.
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(1);
        let h = self.0.wrapping_mul(0x9e37_79b9);
        let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        let h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// All folds of a piece.
fn folds(m: &Map, w: &Wear, over: &[Wear], b: &Bent) -> Vec<Fold> {
    let mut out = Vec::new();
    let k = m.tall / 1.75;
    let tight = w.cut(over) < 0.55;
    // Cloth that lies close folds finely.
    let size = k * if tight { 0.72 } else { 1.0 };
    let mut d = Dice(w.kind as u32 * 7919 + 13);
    let mut add = |on: Limb, d: &mut Dice, v: [f32; 8]| {
        // round, down, way (degrees), long, wide, bow, high, how uneven
        let u = v[7];
        out.push(Fold {
            on,
            round: v[0].to_radians() + d.roll() * 0.35 * u,
            down: v[1] + d.roll() * 0.012 * u * k,
            way: (v[2] + d.roll() * 13.0 * u).to_radians(),
            long: v[3] * size * (1.0 + 0.30 * d.roll() * u),
            wide: v[4] * size * (1.0 + 0.30 * d.roll() * u),
            bow: v[5] * size * (1.0 + 0.5 * d.roll() * u),
            high: v[6] * (1.0 + 0.25 * d.roll() * u),
        });
    };
    if w.kind.top() && w.arms > 0.05 {
        let (_, all) = m.down_arm(m.neck);
        let end = w.arms * all;
        let elbow = m.upper_arm();
        for side in 0..2 {
            let on = Limb::Arm(side);
            let (e, up) = (b.elbow[side], b.lift[side]);
            // Pulled out of the armpit, more when the arm hangs.
            for i in 0..4 {
                let i = i as f32;
                let high = 0.75 - 0.35 * up;
                add(
                    on,
                    &mut d,
                    [
                        -60.0 + 40.0 * i,
                        (0.045 + 0.022 * i) * k,
                        20.0 - 12.0 * i,
                        0.055,
                        0.010,
                        0.010,
                        high,
                        1.0,
                    ],
                );
                add(
                    on,
                    &mut d,
                    [
                        -120.0 - 35.0 * i,
                        (0.05 + 0.02 * i) * k,
                        -20.0 + 12.0 * i,
                        0.050,
                        0.010,
                        0.010,
                        high * 0.8,
                        1.0,
                    ],
                );
            }
            if end > elbow - 0.03 {
                // Pressed together in the crook of the arm, drawn out from
                // its point.
                for i in 0..5 {
                    let t = i as f32 - 2.0;
                    let high = 0.45 + 0.95 * e;
                    add(
                        on,
                        &mut d,
                        [
                            0.0,
                            elbow + t * (0.026 - 0.006 * e) * k,
                            4.0 * t,
                            0.062,
                            0.0085,
                            0.016 * t,
                            high,
                            0.8,
                        ],
                    );
                }
                for (r, s) in [(105.0, 1.0), (-105.0, -1.0)] {
                    for t in [-1.0f32, -0.45, 0.5, 1.05] {
                        let down = elbow + t * 0.052 * k;
                        add(
                            on,
                            &mut d,
                            [r, down, -s * t.signum() * 34.0, 0.060, 0.0095, 0.008, 0.55 + 0.4 * e, 1.0],
                        );
                    }
                }
            }
            // It turns round the arm as it falls.
            let n = (end / (0.055 * k)) as usize;
            for i in 0..n {
                let down = (i as f32 + 0.8) * 0.055 * k;
                let r = d.roll() * 180.0;
                let way = if i % 2 == 0 { 42.0 } else { -48.0 };
                add(on, &mut d, [r, down, way, 0.066, 0.012, 0.012, 0.50, 1.0]);
            }
            if end > elbow + 0.08 {
                // Too long: it lies in rings over the cuff.
                for i in 0..6 {
                    let down = end - w.cuffs() - (0.018 + 0.017 * i as f32) * k;
                    let r = i as f32 * 137.0;
                    add(
                        on,
                        &mut d,
                        [
                            r,
                            down,
                            if i % 2 == 0 { 9.0 } else { -11.0 },
                            0.050,
                            0.0080,
                            0.006,
                            0.80 - 0.07 * i as f32,
                            0.8,
                        ],
                    );
                }
            }
        }
    }
    if w.kind.top() || w.kind == Kind::Overalls {
        let waist = m.neck.y - m.waist;
        let belt = over.iter().any(|o| o.kind == Kind::Belt || o.kind.legs());
        let on = Limb::Trunk;
        for side in [-1.0f32, 1.0] {
            let up = b.lift[(side > 0.0) as usize];
            // From the armpit over the chest and the back.
            for i in 0..4 {
                let i = i as f32;
                add(
                    on,
                    &mut d,
                    [
                        side * (58.0 - 3.0 * i),
                        (0.125 + 0.030 * i) * k,
                        side * (-28.0 + 22.0 * i),
                        0.062,
                        0.011,
                        0.006,
                        0.42 + 0.3 * up,
                        1.0,
                    ],
                );
                add(
                    on,
                    &mut d,
                    [
                        side * (125.0 + 4.0 * i),
                        (0.13 + 0.034 * i) * k,
                        side * (32.0 - 24.0 * i),
                        0.070,
                        0.012,
                        0.006,
                        0.45 + 0.3 * up,
                        1.0,
                    ],
                );
            }
            // Down the sides to the waist.
            for i in 0..5 {
                let i = i as f32;
                let way = side * if i % 2.0 == 0.0 { 38.0 } else { -30.0 };
                add(
                    on,
                    &mut d,
                    [
                        side * (72.0 + 12.0 * i),
                        waist - (0.025 + 0.028 * i) * k,
                        way,
                        0.072,
                        0.012,
                        0.010,
                        0.62,
                        1.0,
                    ],
                );
            }
        }
        // Blouses over what holds it, or hangs.
        let n = if belt { 22 } else { 13 };
        for i in 0..n {
            let r = i as f32 * 360.0 / n as f32;
            let (up, high) = if belt { (0.030, 0.75) } else { (0.045, 0.42) };
            add(
                on,
                &mut d,
                [
                    r,
                    waist - (0.010 + up) * k,
                    if i % 3 == 0 { 62.0 } else { 98.0 },
                    0.040,
                    0.0095,
                    0.004,
                    high,
                    1.0,
                ],
            );
            if m.hip - w.low() < m.waist - 0.10 {
                add(
                    on,
                    &mut d,
                    [
                        r + 8.0,
                        waist + (0.055 + up) * k,
                        if i % 2 == 0 { 84.0 } else { 100.0 },
                        0.052,
                        0.011,
                        0.004,
                        high * 0.8,
                        1.0,
                    ],
                );
            }
        }
    }
    if w.kind.legs() {
        let (knee, end) = (m.crotch - m.knee_up(), m.crotch - m.leg_end(w));
        for side in 0..2 {
            let on = Limb::Leg(side);
            let (n, h) = (b.knee[side], b.hip[side]);
            // From between the legs outward, in front and behind.
            for i in 0..5 {
                let i = i as f32;
                add(
                    on,
                    &mut d,
                    [
                        -58.0 + 10.0 * i,
                        (0.018 + 0.022 * i) * k,
                        -36.0 + 14.0 * i,
                        0.070,
                        0.011,
                        0.008,
                        0.72 + 0.3 * h,
                        1.0,
                    ],
                );
                add(
                    on,
                    &mut d,
                    [
                        -125.0 - 9.0 * i,
                        (0.02 + 0.026 * i) * k,
                        38.0 - 13.0 * i,
                        0.070,
                        0.012,
                        0.010,
                        0.70,
                        1.0,
                    ],
                );
            }
            // The back of the knee, and from the kneecap down.
            for i in 0..5 {
                let t = i as f32 - 2.0;
                add(
                    on,
                    &mut d,
                    [
                        180.0,
                        knee + t * 0.030 * k,
                        4.0 * t,
                        0.080,
                        0.0105,
                        0.018 * t,
                        0.55 + 0.8 * n,
                        0.9,
                    ],
                );
            }
            for s in [-1.0f32, 1.0] {
                for (t, way) in [(-0.075, 30.0), (0.045, -26.0), (0.075, -40.0), (0.115, 24.0)] {
                    add(
                        on,
                        &mut d,
                        [
                            s * 58.0,
                            knee + t * k,
                            s * way,
                            0.062,
                            0.011,
                            0.010,
                            0.60 + 0.35 * n,
                            1.0,
                        ],
                    );
                }
            }
            let steps = (end / (0.075 * k)) as usize;
            for i in 0..steps {
                let down = (i as f32 + 0.9) * 0.075 * k;
                let r = d.roll() * 180.0;
                let way = if i % 2 == 0 { 58.0 } else { -50.0 };
                add(on, &mut d, [r, down, way, 0.085, 0.014, 0.014, 0.45, 1.0]);
            }
            if end > knee + 0.12 {
                // Folded over the shoe, or where a boot holds it.
                let boot = over.iter().filter(|o| o.kind == Kind::Boots);
                let held = boot.map(|o| m.crotch - m.leg_top(o)).fold(end, f32::min);
                for i in 0..9 {
                    let down = held - (0.012 + 0.019 * i as f32) * k;
                    let r = i as f32 * 137.0 + side as f32 * 60.0;
                    add(
                        on,
                        &mut d,
                        [
                            r,
                            down,
                            if i % 2 == 0 { 13.0 } else { -15.0 },
                            0.068,
                            0.0098,
                            0.010,
                            (1.0 - 0.07 * i as f32).max(0.45),
                            0.8,
                        ],
                    );
                }
            }
        }
        // The seat and the lap.
        for i in 0..8 {
            let r = 25.0 + i as f32 * 45.0;
            add(
                Limb::Trunk,
                &mut d,
                [
                    r,
                    m.neck.y - m.crotch - (0.045 + 0.012 * (i % 3) as f32) * k,
                    if i % 2 == 0 { 24.0 } else { -24.0 },
                    0.060,
                    0.012,
                    0.008,
                    0.45 + 0.4 * (b.hip[0] + b.hip[1]) * 0.5,
                    1.0,
                ],
            );
        }
    }
    out
}

/// Metres from the nearest seam, and the same from a line of stitches.
fn sewn(m: &Map, w: &Wear, c: &Corner) -> (f32, f32) {
    let t = m.tall / 1.75;
    let (on, round, r, down) = place(m, w, c);
    let p = c.at;
    let from = |a: f32| ((round - a + PI).rem_euclid(TAU) - PI).abs() * r;
    let mut seam = f32::MAX;
    let mut stitch = f32::MAX;
    match on {
        Limb::Arm(_) => {
            seam = seam.min((down - ARMHOLE).abs()).min(from(-FRAC_PI_2));
            let (along, all) = m.down_arm(p);
            let end = w.arms * all + 0.004 - along;
            if w.cuffs() <= 0.0 {
                stitch = stitch.min((end - 0.022 * t).abs());
            }
        }
        Limb::Leg(_) => {
            seam = seam.min(from(FRAC_PI_2)).min(from(-FRAC_PI_2));
            stitch = stitch.min((p.y - m.leg_end(w) - 0.024 * t).abs());
        }
        Limb::Trunk => {
            if w.kind.legs() && p.y < m.waist {
                seam = seam.min(from(FRAC_PI_2)).min(from(-FRAC_PI_2)).min(p.z.abs());
                // The fly, and the band it hangs on.
                let front = if p.x > m.neck.x { 0.0 } else { 1.0 };
                let bend = ((m.crotch + 0.075 * t - p.y) / (0.05 * t)).clamp(0.0, 1.0);
                stitch = stitch.min((p.z - 0.032 * t * (1.0 - bend * bend)).abs() + front);
            }
            if w.kind.top() && down > 0.0 {
                let side = if p.y < m.chest.y { 0.0 } else { 1.0 };
                seam = seam
                    .min(from(FRAC_PI_2) + side)
                    .min(from(-FRAC_PI_2) + side)
                    .min((down - ARMHOLE).abs().max(1.0));
                // Over the shoulders, where the front and the back meet.
                let top = (c.normal.y - 0.45).max(0.0);
                if top > 0.0 {
                    seam = seam.min((p.x - m.neck.x - 0.004).abs());
                }
                if w.kind != Kind::Jumpsuit && !matches!(w.kind, Kind::Dress) {
                    stitch = stitch.min((p.y - (m.hip - w.low()) - 0.020 * t).abs());
                }
                if w.neck() == Neck::Round || w.neck() == Neck::Collar {
                    let up = (m.neckline(w.neck(), p) - p.y) * 0.8;
                    stitch = stitch.min((up - 0.022 * t).abs());
                }
            }
        }
    }
    (seam, stitch)
}

/// Folds and seams of a piece that hangs as it will be worn. `press`: in
/// `open` of each corner, how much something worn over it holds it flat.
pub fn lay(f: &Figure, m: &Map, w: &Wear, over: &[Wear], s: &mut Shell, gap: f32) {
    let bent = Bent::new(f, m.stands.as_deref());
    let fine = m.fine;
    if fine {
        let k = m.tall / 1.75;
        s.finer_to(|_| 0.0085 * k, 60_000);
        s.finer_to(
            |c| {
                let (a, b) = sewn(m, w, c);
                if a.min(b) < 0.006 { 0.0030 * k } else { 0.0085 * k }
            },
            110_000,
        );
    }
    s.normals();
    let loose = w.loose().max(gap);
    let list = folds(m, w, over, &bent);
    let deep = w.creases * (0.0065 + loose * 0.30).min(0.0125);
    let shown = |c: &Corner| over.iter().all(|o| m.inside(o, c) < 0.01);
    let moved: Vec<(Vec3, Vec3)> = s
        .corners
        .iter()
        .map(|c| {
            let hold = 1.0 - c.open;
            let (on, round, r, down) = place(m, w, c);
            let mut h = 0.0;
            for q in list.iter().filter(|q| q.on == on) {
                h += q.at(round, r, down);
            }
            // Where a sleeve or a leg begins the folds of both run out.
            let edge = match on {
                Limb::Trunk if w.kind.top() => 1.0 - (m.arm_share(c) * 2.0).min(1.0),
                Limb::Arm(_) => ((m.arm_share(c) - 0.5) * 4.0).clamp(0.0, 1.0),
                Limb::Leg(_) => (down / 0.03).clamp(0.0, 1.0),
                _ => 1.0,
            };
            let h = (h * edge * hold).clamp(-0.85, 1.35);
            let (seam, stitch) = if fine && shown(c) { sewn(m, w, c) } else { (1.0, 1.0) };
            let line = |d: f32, wide: f32| (-(d / wide).powi(2)).exp();
            let at_seam = line(seam, 0.0030);
            // A seam draws the cloth in, and it puckers beside it.
            let pucker = line(seam, 0.012) * (rough(c.at * 75.0, 91) - 0.5) * 0.10;
            let up = (deep * h + deep * pucker * 2.0).max(gap - loose) - 0.0012 * at_seam * w.creases.min(1.0);
            // Hollows are darker, ridges worn a little paler.
            let shade = w.creases.min(1.0).sqrt() * (0.34 * (-h).max(0.0) - 0.085 * h.max(0.0));
            let cloth = (rough(c.at * 30.0, 5) - 0.5) * 0.10 + (rough(c.at * 170.0, 7) - 0.5) * 0.12;
            let light = (1.0 - shade).clamp(0.55, 1.1)
                * (1.0 + cloth * w.creases.min(1.0))
                * (1.0 - 0.38 * at_seam * w.creases.min(1.0).sqrt())
                * (1.0 - 0.20 * line(stitch, 0.0028) * w.creases.min(1.0).sqrt());
            (c.at + c.normal * up, c.tint * light)
        })
        .collect();
    for (c, (at, tint)) in s.corners.iter_mut().zip(moved) {
        c.at = at;
        c.tint = tint;
        c.open = 1.0;
    }
}
