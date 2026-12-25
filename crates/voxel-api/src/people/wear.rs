//! Clothes cut from the shape that follows the body: looser than the body,
//! evened out, creased where limbs bend, with turned hems.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_human::Figure;

use super::armour::{self, Face, Place};
use super::paint::rough;
use super::print::Print;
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
    /// A top worn over another: lapels, open in front, to the hips.
    Jacket,
    /// The same down to the knees.
    Coat,
    /// Top and trousers in one.
    Jumpsuit,
    /// Trousers with a bib and straps over the shoulders.
    Overalls,
    /// Shoes up the calf with a thick sole and a heel.
    Boots,
    /// Soft shoes with a thick pale sole and laces.
    Trainers,
    /// A stiff piece of armour, see `on`.
    Plate,
    /// Over hands and wrists, see `cuffs`.
    Gloves,
    /// Stiff, round the head, see `face`.
    Helmet,
}

impl Kind {
    pub fn shoe(self) -> bool {
        matches!(self, Kind::Shoes | Kind::Boots | Kind::Trainers)
    }
    /// Covers the chest and has sleeves.
    pub fn top(self) -> bool {
        matches!(self, Kind::Top | Kind::Jacket | Kind::Coat | Kind::Jumpsuit)
    }
    /// Has trouser legs.
    pub fn legs(self) -> bool {
        matches!(self, Kind::Trousers | Kind::Jumpsuit | Kind::Overalls)
    }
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
    /// A shirt's: folded over, with two points.
    Collar,
    /// A jacket's: deep, the edges turned back over the chest.
    Lapels,
    /// Round, a hood lying on the back.
    Hood,
}

/// How a top is closed in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Front {
    #[default]
    Plain,
    Buttons,
    Zip,
    /// Not closed: shows what is worn under it, see `gap`.
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stuff {
    #[default]
    Cloth,
    /// Smooth, with a sheen.
    Silk,
    Leather,
    Metal,
}

/// One piece of clothing. Listed from the skin outward.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    pub kind: Kind,
    /// "#rrggbb".
    pub colour: String,
    /// Cloth when nothing is said; plates and helmets metal, gloves leather.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuff: Option<Stuff>,
    /// Where a plate is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Place>,
    /// How thick a plate or a helmet is at its edge, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<f32>,
    /// How much a helmet leaves free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<Face>,
    /// 0 a mirror to 1 dull, and how much it is metal: else as its stuff is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rough: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metal: Option<f32>,
    /// A pattern on the cloth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print: Option<Print>,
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
    /// Round when nothing is said; lapels of a jacket and a coat, a collar
    /// of a jumpsuit.
    #[serde(default)]
    pub neck: Option<Neck>,
    /// How wide a leg or a sleeve ends beside where it starts: 0.5 follows
    /// the body, 0.8 falls straight, 1.25 is wide. A top's trunk goes with
    /// it. Without it a top follows the body and the rest falls straight.
    #[serde(default)]
    pub cut: Option<f32>,
    /// Open for a jacket and a coat when nothing is said, else plain.
    #[serde(default)]
    pub front: Option<Front>,
    /// How far an open front stands open, metres.
    #[serde(default)]
    pub gap: Option<f32>,
    /// Pockets on the chest, 1 or 2; 4: two more at the hips. Of trousers:
    /// 2 in front, 4 two more behind, 6 two more on the thighs.
    #[serde(default)]
    pub pockets: u32,
    /// Height of the sleeves' cuffs, metres.
    #[serde(default)]
    pub cuffs: Option<f32>,
    /// Colour of the buttons or the zip.
    #[serde(default)]
    pub buttons: Option<String>,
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
            Kind::Trainers => 0.010,
            Kind::Boots => 0.011,
            Kind::Jacket => 0.022,
            Kind::Coat => 0.026,
            Kind::Jumpsuit | Kind::Overalls => 0.022,
            Kind::Skirt | Kind::Sleeves => 0.0,
            // Over the edge of the breast plate.
            Kind::Plate if self.on == Some(Place::Shoulders) => 0.028,
            Kind::Plate => 0.020,
            Kind::Gloves => 0.0035,
            Kind::Helmet => 0.012,
        })
    }
    pub fn stuff(&self) -> Stuff {
        self.stuff.unwrap_or(match self.kind {
            Kind::Plate | Kind::Helmet => Stuff::Metal,
            Kind::Gloves => Stuff::Leather,
            _ => Stuff::Cloth,
        })
    }
    pub fn neck(&self) -> Neck {
        self.neck.unwrap_or(match self.kind {
            Kind::Jacket | Kind::Coat => Neck::Lapels,
            Kind::Jumpsuit => Neck::Collar,
            _ => Neck::Round,
        })
    }
    pub fn front(&self) -> Front {
        self.front.unwrap_or(match self.kind {
            Kind::Jacket | Kind::Coat => Front::Open,
            _ => Front::Plain,
        })
    }
    pub fn cuffs(&self) -> f32 {
        let shirt = self.neck() == Neck::Collar && matches!(self.kind, Kind::Top) && self.arms > 0.8;
        let usual = if self.kind == Kind::Gloves { 0.05 } else { 0.0 };
        self.cuffs.unwrap_or(if shirt { 0.055 } else { usual })
    }
    /// How far the lower edge is below the hip joints.
    pub fn low(&self) -> f32 {
        self.low.unwrap_or(match self.kind {
            Kind::Jacket => 0.10,
            Kind::Coat => 0.42,
            _ => 0.05,
        })
    }
    fn cut(&self, over: &[Wear]) -> f32 {
        self.cut.unwrap_or(match self.kind {
            Kind::Top => TIGHT,
            // Under a skirt there is no room.
            _ if over.iter().any(|o| o.kind == Kind::Skirt) => TIGHT,
            _ => 0.8,
        })
    }
    fn legs(&self) -> f32 {
        self.legs.unwrap_or(match self.kind {
            Kind::Trousers | Kind::Jumpsuit | Kind::Overalls => 0.97,
            Kind::Socks => 0.22,
            Kind::Boots => 0.27,
            _ => 0.07,
        })
    }
}

/// The cut that follows the body.
const TIGHT: f32 = 0.5;

/// Places on a body that clothes are cut by.
pub struct Map {
    pub hip: f32,
    pub waist: f32,
    pub foot: f32,
    pub neck: Vec3,
    pub chest: Vec3,
    /// Shoulder, elbow, wrist of the right side.
    arm: [Vec3; 3],
    knee: Vec3,
    heel: Vec3,
    pub tall: f32,
    arms: Vec<bool>,
    pub crotch: f32,
    torso: Hang,
    legs: [Hang; 2],
    /// How thick the upper arm is.
    sleeve: f32,
    /// The outline of each foot, without the hollows between the toes.
    feet: [Hang; 2],
    /// The height of the right foot over the floor, by place.
    instep: std::collections::HashMap<(i32, i32), f32>,
}

/// How one piece hangs on a body.
struct Fall {
    torso: Hang,
    /// Where a belt holds it: over the hollows, but falling from nothing.
    held: Hang,
    legs: Option<[Hang; 2]>,
    cut: f32,
}

/// How deep lapels open, of the body's height.
pub const LAPEL: f32 = 0.17;

/// How far cloth stands out round a trunk or a leg: straight from one high
/// place to the next, and falling from what sticks out.
#[derive(Clone, Default)]
struct Hang {
    low: f32,
    step: f32,
    mid: Vec<Vec2>,
    out: Vec<[f32; HANG]>,
    /// Before it fell.
    raw: Vec<[f32; HANG]>,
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
            raw: Vec::new(),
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
        h.raw = h.out.clone();
        h.falls(slope)
    }

    /// Falls from what sticks out, `slope` metres inward for each down.
    fn falls(mut self, slope: f32) -> Hang {
        self.out = self.raw.clone();
        for i in (0..self.out.len() - 1).rev() {
            for a in 0..HANG {
                self.out[i][a] = self.out[i][a].max(self.out[i + 1][a] - slope * self.step);
            }
        }
        self
    }

    /// A trouser leg from its widest place at `top` down to `low`, where it
    /// is `cut` times as wide, and rounder.
    fn leg(mut self, cut: f32, top: f32, low: f32) -> Hang {
        let from = ((top - self.low) / self.step) as usize;
        let from = from.min(self.out.len() - 1);
        let first = self.out[from];
        let mean = first.iter().sum::<f32>() / HANG as f32;
        for i in 0..from {
            let y = self.low + (i as f32 + 0.5) * self.step;
            let t = ((top - y) / (top - low).max(0.1)).clamp(0.0, 1.0);
            // Narrows down to the knee, then falls straight; wide ones
            // widen all the way.
            let u = if cut < 1.0 { soft(t * 1.7) } else { t };
            for a in 0..HANG {
                let k = first[a] + (mean - first[a]) * u * 0.6;
                self.out[i][a] = self.out[i][a].max(k * (1.0 + (cut - 1.0) * u));
            }
        }
        self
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
        let on_foot = |s: f32| -> Vec<Vec3> { tights.iter().copied().filter(|p| p.z * s > 0.0 && p.y < foot.y + 0.02).collect() };
        let feet = [-1.0f32, 1.0].map(|s| {
            let p = on_foot(s);
            let (lo, hi) = p.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
            let mid = Vec2::new((lo.x + hi.x) * 0.5, (lo.z + hi.z) * 0.5);
            Hang::new(&p, 0.0, foot.y, |_| mid, 0.05)
        });
        let mut instep = std::collections::HashMap::new();
        for p in on_foot(1.0) {
            let (x, z) = ((p.x / 0.004).round() as i32, (p.z / 0.004).round() as i32);
            for (a, b) in (-4..=4)
                .flat_map(|a| (-4..=4).map(move |b| (a, b)))
                .filter(|(a, b)| a * a + b * b < 17)
            {
                let far = ((a * a + b * b) as f32).sqrt() * 0.004;
                let e: &mut f32 = instep.entry((x + a, z + b)).or_insert(0.0);
                *e = e.max(p.y - far * far * 14.0);
            }
        }
        let mut m = Map {
            feet,
            instep,
            sleeve: 0.0,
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
            heel: foot,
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
        };
        let used = f.part("tights").map(|p| p.levels[0].iter().flatten().copied());
        let used: std::collections::BTreeSet<u32> = used.into_iter().flatten().collect();
        let mut thick: Vec<f32> = used
            .into_iter()
            .map(|i| i as usize)
            .filter(|i| {
                (0..4)
                    .filter(|k| m.arms[f.joint[*i][*k] as usize])
                    .map(|k| f.weight[*i][k])
                    .sum::<f32>()
                    > 0.8
            })
            .filter_map(|i| {
                let (along, all) = m.down_arm(f.at[i]);
                (0.2..0.4).contains(&(along / all)).then(|| m.off_arm(f.at[i]).length())
            })
            .collect();
        thick.sort_by(f32::total_cmp);
        m.sleeve = thick.get(thick.len() * 7 / 10).copied().unwrap_or(0.05);
        m
    }

    /// From the middle of the arm to a place beside it.
    pub fn off_arm(&self, p: Vec3) -> Vec3 {
        let q = Vec3::new(p.x, p.y, p.z.abs());
        let [s, e, h] = self.arm;
        let near = |a: Vec3, b: Vec3| {
            let ab = b - a;
            q - (a + ab * ((q - a).dot(ab) / ab.length_squared().max(1e-9)).max(0.0))
        };
        let (a, b) = (near(s, e), near(e, h));
        // Turns over from one bone to the other without a step.
        let k = soft((q - e).dot((h - s).normalize_or(Vec3::Y)) / 0.05 + 0.5);
        let v = a.lerp(b, k);
        Vec3::new(v.x, v.y, if p.z < 0.0 { -v.z } else { v.z })
    }

    fn fall(&self, w: &Wear, over: &[Wear]) -> Fall {
        let cut = w.cut(over);
        let loose = cut > TIGHT + 0.01;
        Fall {
            held: self.torso.clone().falls(9.0),
            torso: if loose {
                self.torso.clone().falls(if w.kind.legs() { 0.16 } else { 0.30 - 0.30 * cut })
            } else {
                self.torso.clone()
            },
            legs: w.kind.legs().then(|| {
                self.legs.clone().map(|h| {
                    if loose {
                        h.leg(cut, self.crotch - 0.06, self.foot + 0.05)
                    } else {
                        h
                    }
                })
            }),
            cut,
        }
    }

    /// 1 at a shoulder, 0 a hand's breadth away from it.
    fn shoulder(&self, p: Vec3) -> f32 {
        let d = (Vec3::new(p.x, p.y, p.z.abs()) - self.arm[0]).length() / self.tall;
        let k = ((0.105 - d) / 0.05).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    }

    /// The middle of the trunk or a leg at a place's height, and about how
    /// thick it is there.
    pub fn middle(&self, p: Vec3, legs: bool) -> (Vec3, f32) {
        if legs && p.y < self.crotch {
            let k = ((p.y - self.foot) / (self.knee.y - self.foot)).max(0.0);
            let mut v = self.heel.lerp(self.knee, k);
            v.z *= p.z.signum();
            return (v, 0.075);
        }
        (Vec3::new(self.neck.x, 0.0, 0.0), 0.155)
    }

    /// Metres inside the edge of a plate.
    fn plate(&self, on: Place, c: &Corner) -> f32 {
        let (p, t) = (c.at, self.tall);
        let q = Vec3::new(p.x, p.y, p.z.abs());
        let [s, e, h] = self.arm;
        let arm = self.arm_share(c);
        let (along, all) = self.down_arm(p);
        let upper = (e - s).length();
        // Down to a height, with a side that faces forward or out.
        let limb = |low: f32, high: f32, open: f32| {
            if arm > 0.3 {
                return -1.0;
            }
            let (mid, r) = self.middle(p, true);
            let v = (p - mid).normalize_or_zero();
            let turn = Vec2::new(v.x, v.z * p.z.signum()).normalize_or_zero().dot(Vec2::new(0.88, 0.47));
            (p.y - low).min(high - p.y).min((turn - open) * r)
        };
        match on {
            Place::Chest => {
                let hole = Vec2::new(q.y - s.y, q.z - s.z).length() - 0.062 * t;
                let hole = if q.z > s.z - 0.012 * t { hole.min(-0.01) } else { hole };
                (self.neckline(Neck::Round, p) - 0.004 * t - p.y)
                    .min(p.y - self.waist + 0.012 * t)
                    .min(hole)
                    .min((0.35 - arm) * 0.1)
            }
            Place::Shoulders => {
                let mid = s + (e - s).normalize_or_zero() * 0.020 * t;
                0.068 * t - (q - mid).length()
            }
            Place::Forearms if arm < 0.6 => -1.0,
            Place::Forearms => (along - upper - 0.045 * t)
                .min(all - 0.012 * t - along)
                .min((h - q).length() - 0.01),
            Place::Thighs => limb(self.knee.y + 0.040 * t, self.crotch - 0.012 * t, -0.35),
            Place::Shins => limb(self.foot + 0.030 * t, self.knee.y + 0.004 * t, -0.55),
        }
    }

    /// The right ankle.
    pub fn ankle(&self) -> Vec3 {
        self.heel
    }

    pub fn arm_share(&self, c: &Corner) -> f32 {
        (0..4).filter(|i| self.arms[c.joint[*i] as usize]).map(|i| c.weight[i]).sum()
    }

    /// Metres down the arm, and the arm's length.
    pub fn down_arm(&self, p: Vec3) -> (f32, f32) {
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

    /// Metres down the arm without a step at the elbow.
    pub fn along_arm(&self, p: Vec3) -> f32 {
        let [s, e, h] = self.arm;
        let way = (h - s) / (h - s).length_squared().max(1e-9);
        (Vec3::new(p.x, p.y, p.z.abs()) - s).dot(way) * ((e - s).length() + (h - e).length())
    }

    /// The height of a neckline over a place: cloth is under it.
    pub fn neckline(&self, n: Neck, p: Vec3) -> f32 {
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
            Neck::Collar => (self.neck.y + 0.010 * t, self.neck.y - 0.016 * t + 0.022 * t * (z / wide)),
            Neck::Hood => (
                self.neck.y - 0.002 * t,
                self.neck.y - 0.030 * t + 0.030 * t * (z / wide).powi(2).min(1.6),
            ),
            Neck::Lapels => (self.neck.y + 0.004 * t, self.neck.y - LAPEL * t + (LAPEL + 0.003) * t * (z / wide)),
            Neck::Crossed => (self.neck.y - 0.002 * t, self.neck.y - 0.105 * t + 0.110 * t * (z / (wide * 1.05))),
        };
        back + (front - back) * f + slope
    }

    /// Metres inside a piece's edge at a place; below zero is outside.
    pub fn inside(&self, w: &Wear, c: &Corner) -> f32 {
        let p = c.at;
        let leg = |share: f32| self.hip - share * (self.hip - self.foot);
        match w.kind {
            _ if w.kind.top() => {
                let (along, all) = self.down_arm(p);
                let sleeve = w.arms * all * 1.0 + 0.004 - along;
                let up = (self.neckline(w.neck(), p) - p.y) * 0.8;
                let low = if w.kind == Kind::Jumpsuit {
                    p.y - leg(w.legs())
                } else {
                    p.y - self.edge(w)
                };
                if self.arm_share(c) > 0.5 && along > 0.01 {
                    sleeve
                } else {
                    up.min(low).min(self.opening(w, p))
                }
            }
            Kind::Skirt | Kind::Sleeves | Kind::Helmet => -1.0,
            Kind::Plate => self.plate(w.on.unwrap_or(Place::Chest), c),
            Kind::Gloves if self.arm_share(c) < 0.6 => -1.0,
            Kind::Gloves => {
                let (along, all) = self.down_arm(p);
                along - all + w.cuffs()
            }
            _ if self.arm_share(c) > 0.3 => -1.0,
            Kind::Trousers => (self.waist + 0.012 * self.tall - p.y).min(p.y - leg(w.legs())),
            Kind::Overalls => {
                let trousers = (self.waist + 0.012 * self.tall - p.y).min(p.y - leg(w.legs()));
                let (t, z) = (self.tall, p.z.abs());
                let front = (p.x - self.neck.x) / 0.02;
                let above = p.y - (self.waist + 0.005 * t);
                // The bib narrows upward; behind, the straps come together.
                let bib = (0.085 * t - 0.12 * above - z)
                    .min(self.neck.y - 0.115 * t - p.y)
                    .min(p.x - self.neck.x - 0.01);
                let mid = if front > 0.0 {
                    0.058 * t
                } else {
                    0.010 * t + 0.048 * t * soft((p.y - self.waist) / (self.neck.y - self.waist) * 1.1)
                };
                let strap = 0.013 * t - (z - mid).abs() * 0.95;
                trousers.max(bib.max(strap).min(above + 0.02))
            }
            Kind::Belt => {
                let h = w.low.unwrap_or(0.035) * 0.5;
                h - (p.y - (self.waist + 0.012 * self.tall)).abs()
            }
            _ => leg(1.0) + w.legs() * (self.hip - self.foot) - p.y,
        }
    }

    /// Where the lower edge of a top is on the body: what is longer hangs
    /// free from there, or it would go between the legs.
    fn edge(&self, w: &Wear) -> f32 {
        (self.hip - w.low()).max(self.crotch + 0.045)
    }

    /// Metres beside the opening of a front that is not closed.
    pub fn opening(&self, w: &Wear, p: Vec3) -> f32 {
        if w.front() != Front::Open {
            return 1.0;
        }
        let half = w.gap.unwrap_or(0.12) * 0.5;
        // Wider toward the hem.
        let down = ((self.neck.y - p.y) / (self.neck.y - self.hip)).clamp(0.0, 1.6);
        p.z.abs() - half * (0.6 + 0.4 * down) + (self.neck.x + 0.02 - p.x).max(0.0) * 3.0
    }

    /// The same for what lies under it: the free part of a long top holds
    /// it down too, until it hangs wide enough.
    fn covers(&self, w: &Wear, c: &Corner) -> f32 {
        let edge = self.edge(w);
        let more = edge - (self.hip - w.low());
        if !w.kind.top()
            || w.kind == Kind::Jumpsuit
            || more < 0.01
            || c.at.y > edge + 0.05
            || c.at.y < edge - 0.10
            || self.arm_share(c) > 0.3
        {
            return self.inside(w, c);
        }
        (c.at.y - edge + more.min(0.07)).min(self.opening(w, c.at))
    }

    /// Out to where cloth hangs.
    fn hang(&self, kind: Kind, fall: &Fall, loose: f32, c: &Corner) -> Vec3 {
        let p = c.at;
        let arm = self.arm_share(c);
        let trunk = 1.0 - (arm * 2.5).min(1.0);
        // Not over the shoulders.
        let trunk = trunk * soft((self.arm[0].y - 0.02 - p.y) / 0.08);
        let mut out = Vec3::ZERO;
        if let Some(legs) = &fall.legs {
            let up = soft((p.y - self.crotch + 0.06) / 0.11);
            let k = if fall.cut > TIGHT + 0.01 { 1.0 } else { 0.8 };
            out += legs[(p.z > 0.0) as usize].push(p) * ((1.0 - up) * k * soft((self.crotch + 0.02 - p.y) / 0.03));
            let whole = self.torso_push(kind, fall, p);
            // Between the legs it stays where it is.
            let ahead = soft(c.normal.dot(whole.normalize_or_zero()) * 2.0);
            let ahead = ahead + (1.0 - ahead) * soft((p.y - self.crotch - 0.03) / 0.05);
            out += whole * (up * ahead * if kind == Kind::Trousers { 1.0 } else { trunk });
        } else {
            out += self.torso_push(kind, fall, p) * trunk;
        }
        if kind.top() && fall.cut > TIGHT + 0.01 && arm > 0.5 {
            // The sleeve falls from the thick of the upper arm.
            let (along, all) = self.down_arm(p);
            let t = along / all;
            let want = self.sleeve * (1.0 + (fall.cut - 1.0) * soft(t * 1.3)) + loose * 0.35;
            let v = self.off_arm(p);
            out += v.normalize_or_zero() * ((want - v.length()).max(0.0) * soft((t - 0.16) / 0.22));
        }
        out
    }

    /// Leather goes over the toes, not between them.
    fn shoe(&self, c: &Corner) -> Vec3 {
        let p = c.at;
        if p.y > self.foot {
            return Vec3::ZERO;
        }
        let out = self.feet[(p.z > 0.0) as usize].push(p);
        let ahead = soft(c.normal.dot(out.normalize_or_zero()) * 2.5) * soft((self.foot - p.y) / 0.03);
        let key = ((p.x / 0.004).round() as i32, (p.z.abs() / 0.004).round() as i32);
        let up = self.instep.get(&key).map_or(0.0, |y| (y - p.y).max(0.0));
        // Not the sole.
        let over = soft((c.normal.y + 0.35) / 0.3) * (1.0 - ahead) * soft((p.x - self.heel.x - 0.03) / 0.03);
        out * ahead + Vec3::Y * (up * over)
    }

    fn torso_push(&self, kind: Kind, fall: &Fall, p: Vec3) -> Vec3 {
        // A bib and its straps lie on the chest.
        if kind == Kind::Overalls && p.y > self.waist + 0.05 {
            return self.torso.push(p);
        }
        fall.torso.push(p)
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
    let mut s = sew(f, all, m, w, over, gap, level);
    hem(&mut s, w, level);
    s
}

pub fn hem(s: &mut Shell, w: &Wear, level: usize) {
    if matches!(w.kind, Kind::Plate | Kind::Helmet) {
        if level < 3 {
            s.hem(w.edge.unwrap_or(0.005), 0.012);
        }
        return;
    }
    if level < 2 && !matches!(w.kind, Kind::Skirt | Kind::Sleeves) {
        s.hem((w.loose() * 0.4).clamp(0.0015, 0.004), 0.012);
    }
}

/// The same without turned hems.
pub fn sew(f: &Figure, all: &[Corner], m: &Map, w: &Wear, over: &[Wear], gap: f32, level: usize) -> Shell {
    if matches!(w.kind, Kind::Skirt | Kind::Sleeves) {
        return hung(f, w, level);
    }
    if w.kind == Kind::Helmet {
        return armour::helmet(f, w, level);
    }
    // Pieces that show another through an opening keep their edges from far
    // away too.
    let open = |w: &Wear| matches!(w.kind, Kind::Jacket | Kind::Coat | Kind::Overalls);
    let mesh = if open(w) || over.iter().any(open) { level.min(2) } else { level };
    let mut s = Shell {
        corners: all.to_vec(),
        faces: f
            .part(if w.kind == Kind::Gloves { "skin" } else { "tights" })
            .map(|p| p.levels[mesh].clone())
            .unwrap_or_default(),
    };
    if w.kind == Kind::Gloves {
        s.faces.retain(|t| t.iter().all(|i| m.inside(w, &s.corners[*i as usize]) > -0.03));
    }
    s.weld();
    if w.kind != Kind::Gloves {
        s.finer();
    }
    s.cut(|c| m.inside(w, c));
    if s.faces.is_empty() {
        return s;
    }
    let body = s.corners.clone();
    let loose = w.loose().max(gap);
    let cloth = w.kind.top() || w.kind.legs();
    let fall = m.fall(w, over);
    // How much a piece worn over this one presses it flat, 0 to 1.
    let under = |b: &Corner| over.iter().map(|o| m.inside(o, b)).fold(-1.0, f32::max);
    let press: Vec<f32> = body
        .iter()
        .map(|b| soft((over.iter().map(|o| m.covers(o, b)).fold(-1.0, f32::max) + 0.03) / 0.03))
        .collect();
    // A belt presses it flat, but does not pull it into the hollows.
    let sunk = |b: &Corner| {
        let on = over.iter().filter(|o| o.kind != Kind::Belt).map(|o| m.covers(o, b));
        soft((on.fold(-1.0, f32::max) + 0.03) / 0.03)
    };
    let flat = gap + 0.0012;
    // Out to where it hangs, and the way it faces there: over a hollow the
    // cloth looks straight out, not into the hollow.
    let (push, way): (Vec<Vec3>, Vec<Vec3>) = body
        .iter()
        .map(|b| {
            if w.kind.shoe() {
                let out = m.shoe(b);
                let k = soft(out.length() / 0.006);
                return (out, b.normal.lerp(out.normalize_or(b.normal), k).normalize_or(b.normal));
            }
            if w.on == Some(Place::Chest) {
                // Over all hollows, as a barrel.
                let out = m.torso.push(b.at);
                return (
                    out,
                    b.normal
                        .lerp(out.normalize_or(b.normal), soft(out.length() / 0.014) * 0.85)
                        .normalize_or(b.normal),
                );
            }
            if !cloth && w.kind != Kind::Belt {
                return (Vec3::ZERO, b.normal);
            }
            let mut out = m.hang(w.kind, &fall, loose, b) * (1.0 - sunk(b));
            let belt = over.iter().filter(|o| o.kind == Kind::Belt);
            let belt = belt.map(|o| soft((m.inside(o, b) + 0.05) / 0.05)).fold(0.0, f32::max);
            let belt = if w.kind == Kind::Belt { 1.0 } else { belt };
            if belt > 0.0 {
                out = out.lerp(fall.held.push(b.at) * (1.0 - sunk(b)), belt);
            }
            let far = out.length();
            let way = b.normal.lerp(out / far.max(1e-6), soft(far / 0.014) * 0.85).normalize_or(b.normal);
            (out, way)
        })
        .unzip();
    // Cloth lies on the shoulders and hangs free below; trouser legs stand
    // off the most at the foot.
    let free: Vec<f32> = body
        .iter()
        .map(|b| {
            if w.kind == Kind::Plate {
                return loose;
            }
            let hang = 0.35 + 0.65 * (1.0 - b.normal.y.max(0.0));
            let leg = if w.kind.legs() && fall.cut < TIGHT + 0.01 {
                1.0 + 0.7 * ((m.knee.y + 0.05 - b.at.y) / 0.3).clamp(0.0, 1.0)
            } else {
                1.0
            };
            // Thick cloth is not thicker over the shoulders.
            let cap = (0.012 / loose.max(0.016) - 0.75) * m.shoulder(b.at) * 1.4;
            gap + (loose - gap) * hang * leg * (1.0 + cap).max(0.4)
        })
        .collect();
    let apart = |c: &mut Corner, b: &Corner| {
        // The legs do not go through each other.
        if w.kind.legs() && b.at.y < m.crotch && b.at.z.abs() > 0.004 {
            let side = b.at.z.signum();
            c.at.z = side * (c.at.z * side).max(0.0025);
        }
    };
    for (i, (c, b)) in s.corners.iter_mut().zip(&body).enumerate() {
        c.at += push[i];
        c.at += way[i] * (free[i] + (flat - free[i]) * press[i]);
        apart(c, b);
    }
    let (times, rounds) = match w.kind {
        Kind::Belt => (6, 10),
        k if k.shoe() => (3, 12),
        Kind::Socks => (3, 5),
        Kind::Plate => (6, 10),
        Kind::Gloves => (1, 2),
        _ => (8, 6),
    };
    // Far fewer corners: as many rounds would shrink it.
    let rounds = (rounds / [1, 1, 2, 5][mesh]).max(1);
    for _ in 0..times {
        s.even(rounds, 0.5);
        for (i, (c, b)) in s.corners.iter_mut().zip(&body).enumerate() {
            let base = b.at + push[i] * 0.95;
            let d = (c.at - base).dot(way[i]);
            // Taut from one high place to the next, not into the hollows.
            let least = if cloth {
                gap + (free[i] - gap) * 0.45 * (1.0 - press[i])
            } else {
                gap
            };
            // The figure is cut with half raised arms: cloth drawn taut over
            // the hollows round a shoulder would puff up when they hang.
            let puff = if w.kind.top() {
                (d - free[i] - 0.001).max(0.0) * m.shoulder(b.at)
            } else {
                0.0
            };
            if d < least {
                c.at += way[i] * (least - d);
            } else if puff > 0.0 {
                c.at -= way[i] * puff;
            } else if press[i] > 0.0 {
                let most = flat + (1.0 - press[i]) * 0.05;
                c.at -= way[i] * (d - most).max(0.0) * press[i];
            }
            apart(c, b);
        }
    }
    // Wide cloth does not bend sharply where a joint is.
    if cloth && fall.cut > TIGHT + 0.01 {
        s.share(12);
    }
    // What is well under another piece is never seen, and must not show
    // through it when both bend.
    let hidden: Vec<bool> = body.iter().map(|b| under(b) > 0.05).collect();
    s.faces.retain(|f| !f.iter().all(|i| hidden[*i as usize]));
    let mut press = press;
    if w.kind.top() && w.kind != Kind::Jumpsuit && m.hip - w.low() < m.edge(w) - 0.01 && !over.iter().any(|o| o.kind.legs()) {
        tail(f, &mut s, &body, m, w, fall.cut, gap);
        press.resize(s.corners.len(), 0.0);
    }
    s.even(2, 0.35);
    if w.kind.shoe() {
        // A flat sole under it all.
        for c in &mut s.corners {
            if c.at.y < 0.012 {
                c.at.y = c.at.y.min(0.0) - 0.002;
            }
        }
    }
    if let Some(on) = w.on {
        // Metres from the edge, for its trim.
        for (c, b) in s.corners.iter_mut().zip(&body) {
            c.uv = Vec2::new(m.inside(w, b), 0.0);
        }
        // Hard edges do not wave.
        s.even(10, 0.5);
        armour::stiffen(f, &mut s, on);
        s.tidy();
        return s;
    }
    if level == 0 && w.creases > 0.0 && w.kind != Kind::Gloves {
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
    s.tidy();
    s
}

/// The part of a long top below the hips: hangs from its lower edge as one
/// cloth round both legs, open in front when the top is.
fn tail(f: &Figure, s: &mut Shell, body: &[Corner], m: &Map, w: &Wear, cut: f32, gap: f32) {
    let edge = m.edge(w);
    let low = |i: u32| body.get(i as usize).is_some_and(|b| (b.at.y - edge).abs() < 2e-4);
    let border: Vec<(u32, u32)> = s.border().into_iter().filter(|(a, b)| low(*a) && low(*b)).collect();
    let (Some(hips), false) = (f.find("hips"), border.is_empty()) else {
        return;
    };
    let lay = Lay::new(f);
    let mid = lay.joint(f, hips);
    let long = edge - (m.hip - w.low());
    let below = |n: &str| ["hips", "leg_l", "leg_r", "knee_l", "knee_r"].iter().any(|k| n.starts_with(k));
    let (stand, _) = f.posed(&lay.to);
    let used: std::collections::BTreeSet<u32> = f
        .part("tights")
        .map(|p| p.levels[0].iter().flatten().copied().collect())
        .unwrap_or_default();
    let legs: Vec<(Vec3, usize)> = used
        .into_iter()
        .map(|i| i as usize)
        .filter(|i| (0..4).all(|k| f.weight[*i][k] < 0.02 || below(&f.joints[f.joint[*i][k] as usize].name)))
        .map(|i| (stand[i], i))
        .collect();
    let rows = ((long / 0.022).ceil() as usize).max(2);
    // It widens as it is cut; the straight legs under it need room.
    let flare = ((cut - 0.45) * 0.30).max(0.02);
    let room = gap + 0.034;
    let mut ids: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
    for i in border.iter().flat_map(|(a, b)| [*a, *b]) {
        if ids.contains_key(&i) {
            continue;
        }
        let first = s.corners[i as usize];
        let start = (0..4).fold(Vec3::ZERO, |p, k| {
            p + lay.to[first.joint[k] as usize].transform_point3(first.at) * first.weight[k]
        });
        let flat = Vec2::new(start.x - mid.x, start.z - mid.z);
        let (way, own) = (flat.normalize_or(Vec2::X), flat.length());
        let mut far = own;
        let mut column = vec![i];
        for r in 1..=rows {
            let t = r as f32 / rows as f32;
            let y = start.y - long * t;
            let room = room - 0.020 * (1.0 - soft(long * t / 0.12));
            let need = legs.iter().filter(|q| (q.0.y - y).abs() < 0.03).map(|q| {
                let q = Vec2::new(q.0.x - mid.x, q.0.z - mid.z);
                way.dot(q) + room - 0.35 * way.perp_dot(q).abs()
            });
            // Never in again: it hangs from the widest place.
            far = need.fold(far + flare * long / rows as f32, f32::max);
            let p = Vec3::new(mid.x + way.x * far, y, mid.z + way.y * far);
            let wide = 0.02 + 0.07 * (long * t / 0.3).min(1.0);
            let dist = |q: &(Vec3, usize)| (q.0 - p).length_squared();
            let near = legs.iter().map(dist).fold(f32::MAX, f32::min);
            let mut on: Vec<(usize, f32)> = Vec::new();
            let mut add = |j: usize, w: f32| match on.iter_mut().find(|o| o.0 == j) {
                Some(o) => o.1 += w,
                None => on.push((j, w)),
            };
            // As its edge is held, then more and more as the legs move.
            let held = 1.0 - soft(long * t / 0.08);
            let mut sum = 0.0;
            let close: Vec<(usize, f32)> = legs
                .iter()
                .map(|q| (q.1, (-(dist(q) - near) / (wide * wide)).exp()))
                .filter(|q| q.1 > 0.01)
                .inspect(|q| sum += q.1)
                .collect();
            for (v, k) in close {
                (0..4).for_each(|i| add(f.joint[v][i] as usize, f.weight[v][i] * k / sum * (1.0 - held)));
            }
            (0..4).for_each(|k| add(first.joint[k] as usize, first.weight[k] * held));
            on.retain(|o| o.1 > 1e-4);
            column.push(s.corners.len() as u32);
            s.corners.push(lay.corner(p, Vec2::ZERO, on));
        }
        ids.insert(i, column);
    }
    for (a, b) in border {
        for r in 0..rows {
            let q = [ids[&b][r], ids[&a][r], ids[&a][r + 1], ids[&b][r + 1]];
            s.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    s.even(10, 0.4);
}

/// The band round a neckline, a little over the piece it edges.
pub fn band(f: &Figure, all: &[Corner], m: &Map, w: &Wear, over: &[Wear], gap: f32, level: usize) -> Shell {
    let mut plain = w.clone();
    plain.creases = 0.0;
    let wide = if w.neck() == Neck::Crossed { 0.021 } else { 0.012 } * m.tall / 1.7;
    let n = w.neck();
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

/// The soles of both shoes: the outline of the foot, a little wider than
/// the shoe, straight up from the floor.
pub fn sole(all: &[Corner], used: &[[u32; 3]], m: &Map, w: &Wear, gap: f32, level: usize) -> Shell {
    let (high, out, heel) = match w.kind {
        Kind::Boots => (0.026, 0.0045, 0.011),
        Kind::Trainers => (0.026, 0.003, 0.0),
        _ => (0.015, 0.0045, 0.006),
    };
    let off = gap.max(w.loose()) * 1.15 + out;
    let n = [HANG, HANG, HANG / 2, HANG / 4][level];
    let mut s = Shell::default();
    for side in [-1.0f32, 1.0] {
        let foot = &m.feet[(side > 0.0) as usize];
        let near: Vec<&Corner> = used
            .iter()
            .flatten()
            .map(|i| &all[*i as usize])
            .filter(|c| c.at.z * side > 0.0 && c.at.y < 0.03)
            .collect();
        if near.is_empty() || foot.out.len() < 3 {
            continue;
        }
        let mid = foot.mid[0];
        let mut line: Vec<Vec2> = (0..HANG)
            .map(|a| {
                let t = a as f32 * std::f32::consts::TAU / HANG as f32;
                let far = foot.out[..3].iter().map(|o| o[a]).fold(0.0, f32::max);
                Vec2::new(t.cos(), t.sin()) * far
            })
            .collect();
        for _ in 0..3 {
            let old = line.clone();
            for (i, p) in line.iter_mut().enumerate() {
                *p = (old[(i + HANG - 1) % HANG] + old[i] * 2.0 + old[(i + 1) % HANG]) * 0.25;
            }
        }
        let (lo, hi) = line.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.x), h.max(p.x)));
        let first = s.corners.len() as u32;
        // Lower edge, sides, upper edge, and back in to the shoe.
        const RINGS: [(f32, f32); 6] = [
            (0.0, -0.002),
            (0.04, 0.0),
            (0.30, 0.001),
            (0.85, 0.001),
            (1.0, -0.002),
            (0.96, -0.016),
        ];
        for (up, more) in RINGS {
            for i in 0..n {
                let k = i * HANG / n;
                let p = line[k];
                let way = (line[(k + 1) % HANG] - line[(k + HANG - 1) % HANG]).normalize_or(Vec2::X);
                let q = mid + p + Vec2::new(way.y, -way.x) * (off + more);
                // Raised between the heel and the ball of the foot.
                let t = (p.x - lo) / (hi - lo).max(0.01);
                let arch = heel * soft((t - 0.27) / 0.03) * (1.0 - soft((t - 0.36) / 0.22));
                let y = -0.004 + (high + 0.004) * up + arch * (1.0 - up * 2.0).max(0.0);
                let at = Vec3::new(q.x, y, q.y);
                let c = near
                    .iter()
                    .min_by(|a, b| (a.at - at).length_squared().total_cmp(&(b.at - at).length_squared()));
                let mut c = **c.expect("a foot");
                c.at = at;
                c.uv = q;
                c.tint = Vec3::ONE;
                s.corners.push(c);
            }
        }
        let n = n as u32;
        for r in 0..RINGS.len() as u32 - 1 {
            for i in 0..n {
                let id = |i: u32, r: u32| first + r * n + i % n;
                s.faces.extend([
                    [id(i, r), id(i, r + 1), id(i + 1, r + 1)],
                    [id(i, r), id(i + 1, r + 1), id(i + 1, r)],
                ]);
            }
        }
        // Closed below.
        let mut c = s.corners[first as usize];
        c.at = Vec3::new(mid.x, -0.004 + heel, mid.y);
        let at = s.corners.len() as u32;
        s.corners.push(c);
        s.faces.extend((0..n).map(|i| [at, first + i, first + (i + 1) % n]));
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
