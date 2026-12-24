//! Clothes cut from the shape that follows the body: looser than the body,
//! evened out, creased where limbs bend, with turned hems.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_human::Figure;

use super::paint::rough;
use super::shape::{Corner, Shell};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Shirts, jackets, kimono tops: chest and arms.
    Top,
    /// Hips and legs.
    Trousers,
    /// A band round the waist: belts, sashes.
    Belt,
    Socks,
    Shoes,
    /// Hangs round the hips, see `hang`: skirts, wide trousers, coat tails.
    Skirt,
    /// Two wide sleeves that hang open under the forearms, see `hang`.
    Sleeves,
}

/// The shape of cloth that hangs. Sizes in metres.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct Drop {
    /// Skirt: how far above the hip joints it starts.
    pub up: f32,
    /// Skirt: from its upper edge down. Sleeves: how far they reach past
    /// the wrist.
    pub length: f32,
    /// Skirt: half depth and half width of the upper edge. Sleeves: how
    /// thick they are at the elbow and the wrist.
    pub top: [f32; 2],
    /// Skirt: the same of the lower edge. Sleeves: how far they hang under
    /// the arm at the elbow and the wrist.
    pub hem: [f32; 2],
    /// Skirt: the part of the way round it covers, degrees: 0 front, 90
    /// right, 180 back.
    pub arc: [f32; 2],
    pub pleats: u32,
    pub pleat_depth: f32,
    /// Joints of the rig that move it, by the start of their names, one for
    /// each row from the top: ["skirt", "hem"]; for sleeves ["sleeve"].
    /// Without them a skirt goes with the legs.
    pub joints: Vec<String>,
}

impl Default for Drop {
    fn default() -> Self {
        Drop {
            up: 0.055,
            length: 0.79,
            top: [0.135, 0.158],
            hem: [0.27, 0.32],
            arc: [0.0, 360.0],
            pleats: 0,
            pleat_depth: 0.02,
            joints: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Neck {
    #[default]
    Round,
    /// Open to a point.
    Vee,
    /// One side laid over the other, with a band: kimono, bathrobe.
    Crossed,
    /// Up the neck.
    High,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stuff {
    #[default]
    Cloth,
    /// Smooth, with a sheen.
    Silk,
    Leather,
}

/// One piece of clothing. Listed from the skin outward.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    pub kind: Kind,
    /// "#rrggbb".
    pub colour: String,
    #[serde(default)]
    pub stuff: Stuff,
    /// How far it stands off the body, metres.
    #[serde(default)]
    pub loose: Option<f32>,
    /// Sleeves: 0 none, 1 to the wrist.
    #[serde(default = "one")]
    pub arms: f32,
    /// Trouser legs, socks and shoes: how much of the leg, 0 to 1.
    #[serde(default)]
    pub legs: Option<f32>,
    /// A top: how far it goes below the hip joints. A belt: its height.
    #[serde(default)]
    pub low: Option<f32>,
    #[serde(default)]
    pub neck: Neck,
    /// Creases, 0 to 1.
    #[serde(default = "half")]
    pub creases: f32,
    /// Colour of the collar's band, or a shoe's sole.
    #[serde(default)]
    pub trim: Option<String>,
    /// A skirt's or sleeves' shape.
    #[serde(default)]
    pub hang: Option<Drop>,
}

fn one() -> f32 {
    1.0
}
fn half() -> f32 {
    0.5
}

impl Wear {
    pub fn loose(&self) -> f32 {
        self.loose.unwrap_or(match self.kind {
            Kind::Top => 0.016,
            Kind::Trousers => 0.020,
            Kind::Belt => 0.010,
            Kind::Socks => 0.002,
            Kind::Shoes => 0.007,
            Kind::Skirt | Kind::Sleeves => 0.0,
        })
    }
    fn legs(&self) -> f32 {
        self.legs.unwrap_or(match self.kind {
            Kind::Trousers => 0.97,
            Kind::Socks => 0.22,
            _ => 0.07,
        })
    }
}

/// Places on a body that clothes are cut by.
pub struct Map {
    hip: f32,
    waist: f32,
    foot: f32,
    neck: Vec3,
    chest: Vec3,
    /// Shoulder, elbow, wrist of the right side.
    arm: [Vec3; 3],
    knee: Vec3,
    pub tall: f32,
    arms: Vec<bool>,
    crotch: f32,
    torso: Hang,
    legs: [Hang; 2],
}

/// How far cloth stands out round a trunk or a leg: straight from one high
/// place to the next, and falling from what sticks out.
#[derive(Default)]
struct Hang {
    low: f32,
    step: f32,
    mid: Vec<Vec2>,
    out: Vec<[f32; HANG]>,
}

const HANG: usize = 72;

impl Hang {
    fn new(points: &[Vec3], low: f32, high: f32, mid: impl Fn(f32) -> Vec2, slope: f32) -> Hang {
        let step = 0.012;
        let n = (((high - low) / step).ceil() as usize).max(2);
        let mut h = Hang {
            low,
            step,
            mid: (0..n).map(|i| mid(low + (i as f32 + 0.5) * step)).collect(),
            out: vec![[0.0; HANG]; n],
        };
        for i in 0..n {
            let y = low + (i as f32 + 0.5) * step;
            let c = h.mid[i];
            let mut p: Vec<Vec2> = points
                .iter()
                .filter(|p| (p.y - y).abs() < step * 1.3)
                .map(|p| Vec2::new(p.x, p.z) - c)
                .collect();
            p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
            // The outline a string pulled tight would have.
            let side = |list: &mut dyn Iterator<Item = Vec2>| {
                let mut out: Vec<Vec2> = Vec::new();
                for q in list {
                    while out.len() > 1 && (out[out.len() - 1] - out[out.len() - 2]).perp_dot(q - out[out.len() - 1]) <= 0.0 {
                        out.pop();
                    }
                    out.push(q);
                }
                out.pop();
                out
            };
            let mut line = side(&mut p.iter().copied());
            line.extend(side(&mut p.iter().rev().copied()));
            for (a, out) in h.out[i].iter_mut().enumerate() {
                let t = a as f32 * std::f32::consts::TAU / HANG as f32;
                let d = Vec2::new(t.cos(), t.sin());
                for k in 0..line.len() {
                    let (q, e) = (line[k], line[(k + 1) % line.len()] - line[k]);
                    let w = d.perp_dot(e);
                    if w.abs() > 1e-9 {
                        let far = q.perp_dot(e) / w;
                        let on = q.perp_dot(d) / w;
                        if far > 0.0 && (-1e-3..=1.001).contains(&on) {
                            *out = out.max(far);
                        }
                    }
                }
            }
        }
        for i in (0..n - 1).rev() {
            for a in 0..HANG {
                h.out[i][a] = h.out[i][a].max(h.out[i + 1][a] - slope * step);
            }
        }
        h
    }

    /// Metres to move out from the middle line at a place.
    fn push(&self, p: Vec3) -> Vec3 {
        let n = self.out.len();
        let y = ((p.y - self.low) / self.step - 0.5).clamp(0.0, n as f32 - 1.001);
        let (i, f) = (y as usize, y.fract());
        let d = Vec2::new(p.x, p.z) - self.mid[i].lerp(self.mid[i + 1], f);
        let a = (d.y.atan2(d.x) / std::f32::consts::TAU).rem_euclid(1.0) * HANG as f32;
        let (j, g) = (a as usize % HANG, a.fract());
        let at = |i: usize| self.out[i][j] * (1.0 - g) + self.out[i][(j + 1) % HANG] * g;
        let want = at(i) * (1.0 - f) + at(i + 1) * f;
        let u = d.normalize_or_zero() * (want - d.length()).max(0.0);
        Vec3::new(u.x, 0.0, u.y)
    }
}

fn segment(p: Vec3, a: Vec3, b: Vec3) -> (f32, f32) {
    let ab = b - a;
    let k = (p - a).dot(ab) / ab.length_squared().max(1e-9);
    (k, (p - a - ab * k.clamp(0.0, 1.0)).length())
}

impl Map {
    pub fn new(f: &Figure) -> Map {
        let at = |n: &str| f.find(n).map(|i| f.joints[i].bound).unwrap_or(Vec3::ZERO);
        let tights: Vec<Vec3> = {
            let arm = |i: usize| {
                (0..4)
                    .filter(|k| {
                        let n = &f.joints[f.joint[i][*k] as usize].name;
                        ["arm", "elbow", "hand"].iter().any(|s| n.starts_with(s))
                    })
                    .map(|k| f.weight[i][k])
                    .sum::<f32>()
            };
            let used: std::collections::BTreeSet<u32> = f
                .part("tights")
                .map(|p| p.levels[0].iter().flatten().copied().collect())
                .unwrap_or_default();
            used.into_iter()
                .map(|i| i as usize)
                .filter(|i| arm(*i) < 0.35)
                .map(|i| f.at[i])
                .collect()
        };
        let (hip, knee, foot, chest, neck) = (at("hips"), at("knee_r"), at("foot_r"), at("chest"), at("neck"));
        let leg = at("leg_r");
        let crotch = tights
            .iter()
            .filter(|p| p.z.abs() < 0.012 && p.y > knee.y)
            .map(|p| p.y)
            .fold(hip.y, f32::min);
        let torso = Hang::new(
            &tights,
            crotch - 0.16,
            neck.y,
            |y| Vec2::new(hip.x + (chest.x - hip.x) * ((y - hip.y) / (chest.y - hip.y)).clamp(0.0, 1.0), 0.0),
            0.16,
        );
        let legs = [-1.0f32, 1.0].map(|s| {
            let p: Vec<Vec3> = tights.iter().copied().filter(|p| p.z * s > 0.0 && p.y < crotch + 0.03).collect();
            let mid = |y: f32| {
                let v = if y > knee.y {
                    knee.lerp(leg, ((y - knee.y) / (leg.y - knee.y)).min(1.0))
                } else {
                    foot.lerp(knee, ((y - foot.y) / (knee.y - foot.y)).max(0.0))
                };
                Vec2::new(v.x, v.z * s)
            };
            Hang::new(&p, foot.y + 0.03, crotch, mid, 0.10)
        });
        Map {
            crotch,
            torso,
            legs,
            hip: at("hips").y,
            waist: at("spine").y,
            foot: at("foot_r").y,
            neck: at("neck"),
            chest: at("chest"),
            arm: [at("arm_r"), at("elbow_r"), at("hand_r")],
            knee: at("knee_r"),
            tall: f.at.iter().map(|p| p.y).fold(0.0, f32::max),
            arms: f
                .joints
                .iter()
                .map(|j| {
                    ["arm", "elbow", "hand", "thumb", "index", "middle", "ring", "little"]
                        .iter()
                        .any(|s| j.name.starts_with(s))
                })
                .collect(),
        }
    }

    /// 1 at a shoulder, 0 a hand's breadth away from it.
    fn shoulder(&self, p: Vec3) -> f32 {
        let d = (Vec3::new(p.x, p.y, p.z.abs()) - self.arm[0]).length() / self.tall;
        let k = ((0.105 - d) / 0.05).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    }

    fn arm_share(&self, c: &Corner) -> f32 {
        (0..4).filter(|i| self.arms[c.joint[*i] as usize]).map(|i| c.weight[i]).sum()
    }

    /// Metres down the arm, and the arm's length.
    fn down_arm(&self, p: Vec3) -> (f32, f32) {
        let q = Vec3::new(p.x, p.y, p.z.abs());
        let [s, e, h] = self.arm;
        let (upper, lower) = ((e - s).length(), (h - e).length());
        let ((a, da), (b, db)) = (segment(q, s, e), segment(q, e, h));
        let along = if da < db && a < 1.0 {
            a * upper
        } else {
            upper + b.max(0.0) * lower
        };
        (along, upper + lower)
    }

    /// The height of a neckline over a place: cloth is under it.
    fn neckline(&self, n: Neck, p: Vec3) -> f32 {
        let t = self.tall;
        let f = ((p.x - (self.neck.x + 0.004 * t)) / (0.028 * t)).clamp(0.0, 1.0);
        let f = f * f * (3.0 - 2.0 * f);
        let z = p.z.abs();
        let wide = 0.046 * t;
        let slope = 0.85 * (z - wide).max(0.0);
        let (back, front) = match n {
            Neck::High => (self.neck.y + 0.022 * t, self.neck.y + 0.004 * t),
            Neck::Round => (
                self.neck.y + 0.004 * t,
                self.neck.y - 0.034 * t + 0.030 * t * (z / wide).powi(2).min(1.6),
            ),
            Neck::Vee => (self.neck.y + 0.006 * t, self.neck.y - 0.095 * t + 0.098 * t * (z / wide)),
            Neck::Crossed => (self.neck.y - 0.002 * t, self.neck.y - 0.105 * t + 0.110 * t * (z / (wide * 1.05))),
        };
        back + (front - back) * f + slope
    }

    /// Metres inside a piece's edge at a place; below zero is outside.
    pub fn inside(&self, w: &Wear, c: &Corner) -> f32 {
        let p = c.at;
        let leg = |share: f32| self.hip - share * (self.hip - self.foot);
        match w.kind {
            Kind::Top => {
                let (along, all) = self.down_arm(p);
                let sleeve = w.arms * all * 1.0 + 0.004 - along;
                let up = (self.neckline(w.neck, p) - p.y) * 0.8;
                let low = p.y - (self.hip - w.low.unwrap_or(0.05) * 1.0);
                if self.arm_share(c) > 0.5 && along > 0.01 {
                    sleeve
                } else {
                    up.min(low)
                }
            }
            Kind::Skirt | Kind::Sleeves => -1.0,
            _ if self.arm_share(c) > 0.3 => -1.0,
            Kind::Trousers => (self.waist + 0.012 * self.tall - p.y).min(p.y - leg(w.legs())),
            Kind::Belt => {
                let h = w.low.unwrap_or(0.035) * 0.5;
                h - (p.y - (self.waist + 0.012 * self.tall)).abs()
            }
            Kind::Socks | Kind::Shoes => leg(1.0) + w.legs() * (self.hip - self.foot) - p.y,
        }
    }

    /// Out to where cloth hangs.
    fn hang(&self, kind: Kind, c: &Corner, arm: f32) -> Vec3 {
        let p = c.at;
        let trunk = 1.0 - (arm * 2.5).min(1.0);
        let fade = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            v * v * (3.0 - 2.0 * v)
        };
        // Not over the shoulders.
        let trunk = trunk * fade((self.arm[0].y - 0.02 - p.y) / 0.08);
        match kind {
            Kind::Trousers => {
                let up = fade((p.y - self.crotch) / 0.05);
                let leg = self.legs[(p.z > 0.0) as usize].push(p) * fade((self.crotch - p.y) / 0.10);
                self.torso.push(p) * up * 0.95 + leg * 0.8
            }
            _ => self.torso.push(p) * trunk * 0.95,
        }
    }

    /// Where cloth folds, 0 to 1, and the way it runs there.
    fn bends(&self, p: Vec3, arm: bool) -> (f32, Vec3) {
        let q = Vec3::new(p.x, p.y, p.z.abs());
        let near = |c: Vec3, r: f32| (-(q - c).length_squared() / (r * r * self.tall * self.tall)).exp();
        let [s, e, h] = self.arm;
        if arm {
            let k = 0.25 + 0.9 * near(e, 0.055) + 0.5 * near(h, 0.05) + 0.7 * near(s, 0.05);
            return (k.min(1.0), (h - s).normalize_or(Vec3::Y));
        }
        let waist = (-((p.y - self.waist) / (0.05 * self.tall)).powi(2)).exp();
        let k = 0.16
            + 0.75 * waist
            + 0.8 * near(s - Vec3::Y * 0.03, 0.055)
            + 0.8 * near(self.knee, 0.06)
            + 0.6 * near(Vec3::new(0.0, self.foot + 0.02, self.knee.z), 0.06);
        (k.min(1.0), Vec3::Y)
    }
}

/// Cuts and shapes one piece. `gap`: least distance from the body.
/// `level` 0 has the finest triangles.
pub fn cut(f: &Figure, all: &[Corner], m: &Map, w: &Wear, over: &[Wear], gap: f32, level: usize) -> Shell {
    if matches!(w.kind, Kind::Skirt | Kind::Sleeves) {
        return hung(f, w, level);
    }
    let mut s = Shell {
        corners: all.to_vec(),
        faces: f.part("tights").map(|p| p.levels[level].clone()).unwrap_or_default(),
    };
    s.weld();
    for _ in 0..[1, 1, 0, 0][level] {
        s.finer();
    }
    s.cut(|c| m.inside(w, c));
    if s.faces.is_empty() {
        return s;
    }
    let body = s.corners.clone();
    let shoe = w.kind == Kind::Shoes;
    let loose = w.loose().max(gap);
    // How much a piece worn over this one presses it flat, 0 to 1.
    let press: Vec<f32> = body
        .iter()
        .map(|b| {
            let k = over
                .iter()
                .map(|o| (m.inside(o, b) + 0.03) / 0.03)
                .fold(0.0, f32::max)
                .clamp(0.0, 1.0);
            k * k * (3.0 - 2.0 * k)
        })
        .collect();
    let flat = gap + 0.0012;
    // Cloth lies on the shoulders and hangs free below; trouser legs stand
    // off the most at the foot.
    let free: Vec<f32> = body
        .iter()
        .map(|b| {
            let hang = 0.35 + 0.65 * (1.0 - b.normal.y.max(0.0));
            let leg = if w.kind == Kind::Trousers {
                1.0 + 0.7 * ((m.knee.y + 0.05 - b.at.y) / 0.3).clamp(0.0, 1.0)
            } else {
                1.0
            };
            gap + (loose - gap) * hang * leg
        })
        .collect();
    let cloth = matches!(w.kind, Kind::Top | Kind::Trousers);
    for (i, (c, b)) in s.corners.iter_mut().zip(&body).enumerate() {
        if cloth || w.kind == Kind::Belt {
            c.at += m.hang(w.kind, b, m.arm_share(b)) * (1.0 - press[i]);
        }
        c.at += b.normal * (free[i] + (flat - free[i]) * press[i]);
    }
    let (times, rounds) = match w.kind {
        Kind::Belt => (6, 10),
        Kind::Shoes => (3, 12),
        Kind::Socks => (3, 5),
        _ => (8, 6),
    };
    for _ in 0..times {
        s.even(rounds, 0.5);
        for (i, (c, b)) in s.corners.iter_mut().zip(&body).enumerate() {
            let d = (c.at - b.at).dot(b.normal);
            // Taut from one high place to the next, not into the hollows.
            let least = if cloth {
                gap + (free[i] - gap) * 0.45 * (1.0 - press[i])
            } else {
                gap
            };
            // The figure is cut with half raised arms: cloth drawn taut over
            // the hollows round a shoulder would puff up when they hang.
            let puff = if w.kind == Kind::Top {
                (d - free[i] - 0.001).max(0.0) * m.shoulder(b.at)
            } else {
                0.0
            };
            if d < least {
                c.at += b.normal * (least - d);
            } else if puff > 0.0 {
                c.at -= b.normal * puff;
            } else if press[i] > 0.0 {
                let most = flat + (1.0 - press[i]) * 0.05;
                c.at -= b.normal * (d - most).max(0.0) * press[i];
            }
        }
    }
    s.even(2, 0.35);
    if shoe {
        // A flat sole under it all.
        for c in &mut s.corners {
            if c.at.y < 0.012 {
                c.at.y = c.at.y.min(0.0) - 0.002;
            }
        }
    }
    if level == 0 && w.creases > 0.0 {
        let mut pressed = s.clone();
        for (c, k) in pressed.corners.iter_mut().zip(&press) {
            c.open = *k;
        }
        pressed.finer();
        s = pressed;
        s.normals();
        let deep = w.creases * (0.0035 + loose * 0.22).min(0.010);
        for c in &mut s.corners {
            let p = c.at;
            let arm = m.arm_share(c) > 0.5;
            let (k, way) = m.bends(p, arm);
            // Nothing folds where a belt holds it.
            let k = k * (1.0 - c.open);
            c.open = 1.0;
            // Folds run across a limb, wandering.
            let along = p.dot(way);
            let bent = p + Vec3::splat((rough(p * 9.0, 61) - 0.5) * 0.07);
            let q = (bent - way * along) * 9.0 + way * (bent.dot(way) * 34.0 + p.z * 9.0);
            let ridge = 1.0 - ((rough(q, 71) - 0.5) * 4.4).abs().min(1.0);
            let ridge = ridge * ridge * (3.0 - 2.0 * ridge);
            c.at += c.normal * (deep * k * (ridge - 0.25)).max(gap - loose);
            // Hollows are darker.
            c.tint *= 1.0 - 0.16 * k * w.creases * (1.0 - ridge);
        }
    }
    s.normals();
    // A weave that keeps its size: from the place, by which way it faces.
    for c in &mut s.corners {
        c.uv = if m.arm_share(c) > 0.5 {
            Vec2::new(c.at.x, m.down_arm(c.at).0)
        } else {
            Vec2::new(c.at.z + c.at.x, c.at.y)
        };
    }
    if level < 2 {
        s.hem((loose * 0.4).clamp(0.0015, 0.004), 0.012);
    }
    s
}

/// The band round a neckline, a little over the piece it edges.
pub fn band(f: &Figure, all: &[Corner], m: &Map, w: &Wear, over: &[Wear], gap: f32, level: usize) -> Shell {
    let mut plain = w.clone();
    plain.creases = 0.0;
    let wide = if w.neck == Neck::Crossed { 0.021 } else { 0.012 } * m.tall / 1.7;
    let n = w.neck;
    plain.loose = Some(w.loose() + 0.0035 + 0.004 * w.creases);
    let mut s = cut(f, all, m, &plain, over, gap + 0.0018, level);
    s.cut(|c| {
        if m.arm_share(c) > 0.5 {
            return -1.0;
        }
        let under = (m.neckline(n, c.at) - c.at.y) * 0.78;
        let mut on = wide - under;
        if n == Neck::Crossed && c.at.x > m.chest.x + 0.02 {
            // The upper side goes on down to the belt.
            let t = m.tall;
            let line = m.neck.y - 0.105 * t - 0.110 * t * (c.at.z / (0.0483 * t));
            let d = (line - c.at.y) * 0.4;
            if c.at.z > -0.002 {
                on = on.max((wide - d).min(d));
            }
        }
        // Ends where something is worn over it.
        for o in over {
            on = on.min(0.012 - m.inside(o, c));
        }
        on
    });
    s.normals();
    s.hem(0.003, 0.006);
    s
}

/// A shoe's sole: the outline of the shoe, pressed flat.
pub fn sole(shoe: &Shell) -> Shell {
    let mut s = shoe.clone();
    s.cut(|c| 0.016 - c.at.y);
    for c in &mut s.corners {
        let out = Vec3::new(c.normal.x, 0.0, c.normal.z).normalize_or_zero();
        c.at += out * 0.003;
    }
    s.normals();
    s
}

/// Where joints stand among the corners, for cloth laid out as a body
/// stands at rest, arms hanging.
struct Lay {
    /// From the corners' space to the standing body, for each joint.
    to: Vec<glam::Mat4>,
    back: Vec<glam::Mat4>,
}

impl Lay {
    fn new(f: &Figure) -> Lay {
        let to = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
        Lay {
            back: to.iter().map(|m| m.inverse()).collect(),
            to,
        }
    }
    fn joint(&self, f: &Figure, i: usize) -> Vec3 {
        self.to[i].transform_point3(f.joints[i].bound)
    }
    /// A corner at a place of the standing body.
    fn corner(&self, p: Vec3, uv: Vec2, mut on: Vec<(usize, f32)>) -> Corner {
        on.sort_by(|a, b| b.1.total_cmp(&a.1));
        on.truncate(4);
        let sum: f32 = on.iter().map(|o| o.1).sum::<f32>().max(1e-6);
        let mut c = Corner {
            uv,
            tint: Vec3::ONE,
            open: 1.0,
            tangent: Vec3::X.extend(1.0),
            normal: Vec3::Y,
            ..Default::default()
        };
        for (k, (j, w)) in on.iter().enumerate() {
            c.joint[k] = *j as u8;
            c.weight[k] = w / sum;
            c.at += self.back[*j].transform_point3(p) * (w / sum);
        }
        c
    }
}

fn soft(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// A net of corners as cloth, with hems.
fn net(corners: Vec<Corner>, cols: usize, rows: usize, closed: bool, thick: f32) -> Shell {
    let mut s = Shell {
        corners,
        faces: Vec::new(),
    };
    for r in 0..rows - 1 {
        for c in 0..if closed { cols } else { cols - 1 } {
            let id = |c: usize, r: usize| (r * cols + c % cols) as u32;
            let q = [id(c, r), id(c + 1, r), id(c + 1, r + 1), id(c, r + 1)];
            s.faces.extend([[q[0], q[2], q[1]], [q[0], q[3], q[2]]]);
        }
    }
    s.normals();
    let mid = s.corners.iter().map(|c| c.at).sum::<Vec3>() / s.corners.len().max(1) as f32;
    let out: f32 = s.corners.iter().map(|c| (c.at - mid).dot(c.normal)).sum();
    if out < 0.0 {
        s.faces.iter_mut().for_each(|f| f.swap(1, 2));
        s.normals();
    }
    s.hem(thick, 0.010);
    s
}

/// Cloth that hangs: a skirt, or both sleeves.
pub fn hung(f: &Figure, w: &Wear, level: usize) -> Shell {
    let d = w.hang.clone().unwrap_or_default();
    let lay = Lay::new(f);
    let fine = [1, 1, 2, 4][level];
    if w.kind == Kind::Skirt {
        skirt(f, &lay, &d, w.creases, fine)
    } else {
        let mut s = sleeve(f, &lay, w, &d, "_r", fine);
        s.join(sleeve(f, &lay, w, &d, "_l", fine));
        s
    }
}

fn skirt(f: &Figure, lay: &Lay, d: &Drop, creases: f32, fine: usize) -> Shell {
    let Some(hips) = f.find("hips") else { return Shell::default() };
    let mid = lay.joint(f, hips) - Vec3::X * 0.012;
    let rows_of: Vec<Vec<(usize, f32, f32)>> = d
        .joints
        .iter()
        .map(|start| {
            let mut l: Vec<(usize, f32, f32)> = (0..f.joints.len())
                .filter(|i| f.joints[*i].name.starts_with(start.as_str()))
                .map(|i| {
                    let p = lay.joint(f, i) - mid;
                    (i, p.z.atan2(p.x).rem_euclid(std::f32::consts::TAU), p.y)
                })
                .collect();
            l.sort_by(|a, b| a.1.total_cmp(&b.1));
            l
        })
        .filter(|l| !l.is_empty())
        .collect();
    let share = (d.arc[1] - d.arc[0]).abs() / 360.0;
    let closed = share > 0.997;
    let per = (d.pleats.max(12) as f32 * 8.0).clamp(96.0, 200.0);
    let cols = ((per * share) as usize / fine).max(8);
    let rows = (40 / fine).max(6);
    let (stand, _) = f.posed(&lay.to);
    let skin: Vec<(Vec3, usize)> = stand
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let y = p.y - mid.y;
            let trunk = |k: usize| ["hips", "spine", "chest"].contains(&f.joints[f.joint[*i][k] as usize].name.as_str());
            y > d.up - 0.15 && y < d.up + 0.03 && (0..4).all(|k| f.weight[*i][k] < 0.02 || trunk(k))
        })
        .map(|(i, p)| (*p, i))
        .collect();
    // Without panels: the trunk and legs it hangs over.
    let below = |n: &str| ["hips", "spine", "chest", "leg_l", "leg_r"].contains(&n);
    let body: Vec<(Vec3, usize)> = stand
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let y = p.y - mid.y;
            let own = |k: usize| f.weight[*i][k] < 0.02 || below(&f.joints[f.joint[*i][k] as usize].name);
            rows_of.is_empty() && y > -0.35 && y < d.up + 0.05 && (0..4).all(own)
        })
        .map(|(i, p)| (*p, i))
        .collect();
    let mut out = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        let y = d.up - d.length * t;
        for c in 0..cols {
            let k = c as f32 / if closed { cols } else { cols - 1 } as f32;
            let a = (d.arc[0] + (d.arc[1] - d.arc[0]) * k).to_radians();
            let turn = a.rem_euclid(std::f32::consts::TAU);
            let wave = (a * d.pleats as f32).cos();
            // Pressed folds: flat outside, a sharp line inside.
            let fold = (1.0 - (0.5 - 0.5 * wave).powi(3) * 2.0) * d.pleat_depth * soft(t * 1.4 + 0.12);
            let free = (rough(Vec3::new(a.cos() * 2.2, t * 1.2, a.sin() * 2.2), 91) - 0.5) * 0.05 * creases * t;
            let size = |i: usize| d.top[i] + (d.hem[i] - d.top[i]) * t.powf(0.9) + fold + free;
            let flat = Vec3::new(size(0) * a.cos(), y, size(1) * a.sin());
            // Outside the hips and what is worn there, however it was cut.
            let (way, own) = (Vec2::new(flat.x, flat.z).normalize_or(Vec2::X), Vec2::new(flat.x, flat.z).length());
            let need = body.iter().map(|q| {
                let q = q.0 - mid;
                let side = way.perp_dot(Vec2::new(q.x, q.z)).abs() + (q.y - y).abs();
                way.dot(Vec2::new(q.x, q.z)) + 0.027 - 0.25 * side
            });
            let p = mid + flat + Vec3::new(way.x, 0.0, way.y) * (need.fold(own, f32::max) - own);
            // Which panels hold it: the two beside it, of the rows by it.
            let mut on: Vec<(usize, f32)> = Vec::new();
            let mut add = |j: usize, w: f32| {
                if w > 0.0 {
                    match on.iter_mut().find(|o| o.0 == j) {
                        Some(o) => o.1 += w,
                        None => on.push((j, w)),
                    }
                }
            };
            if rows_of.is_empty() {
                // It goes with the body behind it, or a thigh would come
                // through; lower down with more of it, so that it stays
                // one cloth between the legs.
                let wide = 0.02 + 0.09 * t;
                let far = |q: &(Vec3, usize)| (q.0 - p).length_squared();
                let near = body.iter().map(far).fold(f32::MAX, f32::min);
                for q in &body {
                    let k = (-(far(q) - near) / (wide * wide)).exp();
                    if k > 0.01 {
                        (0..4).for_each(|i| add(f.joint[q.1][i] as usize, f.weight[q.1][i] * k));
                    }
                }
                if on.is_empty() {
                    on.push((hips, 1.0));
                }
            } else {
                let belt = 1.0 - soft((d.up - y - 0.03) / 0.09);
                if belt > 0.0 {
                    // Held at the waist: bends with the body there.
                    let near = skin
                        .iter()
                        .min_by(|a, b| (a.0 - p).length_squared().total_cmp(&(b.0 - p).length_squared()));
                    match near {
                        Some((_, v)) => (0..4).for_each(|k| add(f.joint[*v][k] as usize, f.weight[*v][k] * belt)),
                        None => add(hips, belt),
                    }
                }
                // Rows change over round the joint of the next one.
                let mut left = 1.0 - belt;
                for (k, row) in rows_of.iter().enumerate() {
                    let share = match rows_of.get(k + 1) {
                        Some(next) => left * (1.0 - soft((next[0].2 - y) / 0.16 + 0.5)),
                        None => left,
                    };
                    left -= share;
                    let n = row.len();
                    let i = row.partition_point(|q| q.1 <= turn);
                    let (a, b) = (row[(i + n - 1) % n], row[i % n]);
                    let wide = (b.1 - a.1).rem_euclid(std::f32::consts::TAU).max(1e-3);
                    let u = soft((turn - a.1).rem_euclid(std::f32::consts::TAU) / wide);
                    add(a.0, share * (1.0 - u));
                    add(b.0, share * u);
                }
            }
            let mut c = lay.corner(p, Vec2::new(a * 0.25, y), on);
            c.tint = Vec3::splat(1.0 - 0.45 * (0.5 - 0.5 * wave).powi(6) * soft(t * 3.0 + 0.3) * (d.pleats > 0) as u8 as f32);
            out.push(c);
        }
    }
    net(out, cols, rows, closed, 0.003)
}

fn sleeve(f: &Figure, lay: &Lay, w: &Wear, d: &Drop, end: &str, fine: usize) -> Shell {
    let find = |n: &str| f.find(&format!("{n}{end}"));
    let (Some(arm), Some(elbow), Some(hand)) = (find("arm"), find("elbow"), find("hand")) else {
        return Shell::default();
    };
    let own = d.joints.first().and_then(|s| {
        f.joints
            .iter()
            .position(|j| j.name.starts_with(s.as_str()) && j.name.ends_with(end))
    });
    let (s, e, h) = (lay.joint(f, arm), lay.joint(f, elbow), lay.joint(f, hand));
    let (cols, rows) = (48 / fine, 30 / fine);
    let upper = (s - e) * 0.62;
    let whole = upper.length() + (h - e).length() + d.length;
    let mut out = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let t = r as f32 / (rows - 1) as f32;
        // From the upper arm over the elbow and past the wrist.
        let far = whole * t - upper.length();
        let mid = if far < 0.0 {
            e + upper.normalize() * -far
        } else {
            e + (h - e).normalize() * far
        };
        let low = soft((far + 0.05) / 0.20);
        // Its upper end closes in on the arm, under what covers the shoulder.
        let thick = (d.top[0] + (d.top[1] - d.top[0]) * t) * (0.70 + 0.30 * soft((far + upper.length()) / 0.17));
        let drop = d.hem[0] * low + (d.hem[1] - d.hem[0]) * soft(far / (whole - upper.length()));
        for c in 0..cols {
            let a = c as f32 / cols as f32 * std::f32::consts::TAU;
            // A loop: round over the arm, a flat bag under it. At rest
            // under is behind.
            let under = 0.5 - 0.5 * a.cos();
            let bag = under * under;
            let x = thick * a.cos() - drop * bag;
            let flat = 1.0 - 0.72 * soft(bag * 1.6) * low;
            let wave = (rough(Vec3::new(x * 9.0, far * 7.0, a.sin().signum() * 2.0), 93) - 0.5) * 0.045 * w.creases * bag * low;
            let z = thick * a.sin() * flat + wave;
            let p = mid + Vec3::new(x, 0.0, z);
            let loose = soft((-x - thick * 0.6) / 0.12) * low;
            let fore = soft(far / 0.07 + 0.5);
            let wrist = soft((far - (h - e).length()) / 0.10 + 0.5) * 0.5;
            let mut on = vec![(arm, 1.0 - fore), (elbow, fore * (1.0 - wrist)), (hand, fore * wrist)];
            if let Some(j) = own {
                on.iter_mut().for_each(|o| o.1 *= 1.0 - loose);
                on.push((j, loose));
            }
            on.retain(|o| o.1 > 0.0);
            out.push(lay.corner(p, Vec2::new(a * 0.12 + x, far), on));
        }
    }
    net(out, cols, rows, true, 0.0025)
}
