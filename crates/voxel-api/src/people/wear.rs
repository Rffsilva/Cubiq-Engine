//! Clothes cut from the shape that follows the body: looser than the body,
//! evened out, creased where limbs bend, with turned hems.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_human::Figure;

use super::armour::{self, Face, Place};
use super::folds;
use super::gear;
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
    /// A top and a skirt in one, see `ends`, `flare` and `folds`.
    Dress,
    /// Low shoes on a high heel, see `high`.
    Heels,
    /// The same without a heel.
    Flats,
    /// A sole and straps.
    Sandals,
    /// Over the head, down to the shoulders.
    Hood,
    /// A padded vest that carries things, see `pouches`.
    Vest,
    /// On the back, with straps over the shoulders, see `roll` and `size`.
    Backpack,
    /// Hangs from the shoulders down the back, see `ends` and `folds`.
    Cape,
}

impl Kind {
    pub fn shoe(self) -> bool {
        matches!(self, Kind::Shoes | Kind::Boots | Kind::Trainers) || self.low_shoe()
    }
    /// Leaves the back of the foot free.
    pub fn low_shoe(self) -> bool {
        matches!(self, Kind::Heels | Kind::Flats | Kind::Sandals)
    }
    /// Covers the chest and has sleeves.
    pub fn top(self) -> bool {
        matches!(self, Kind::Top | Kind::Jacket | Kind::Coat | Kind::Jumpsuit | Kind::Dress)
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
    /// A dress or a skirt with `flare`: how high its hem is, 0 the floor to
    /// 1 the hip joints. It wins over `low`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<f32>,
    /// The same in metres from the waist down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long: Option<f32>,
    /// How much further the hem stands out than the hips, metres. A skirt
    /// that has it is cut on the body, without `hang`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flare: Option<f32>,
    /// Soft folds round the hem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folds: Option<u32>,
    /// How far the hem is torn, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ragged: Option<f32>,
    /// How high the heels of heels, boots and sandals are, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high: Option<f32>,
    /// Lines along the seams of a top, trousers or a jumpsuit, and panels
    /// down its sides, in these colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seams: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panels: Option<String>,
    /// Pouches side by side on a vest or a belt.
    #[serde(default, skip_serializing_if = "none")]
    pub pouches: u32,
    /// A rolled mat of this colour on top of a backpack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roll: Option<String>,
    /// How large a backpack is: 1 as most are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
}

fn none(v: &u32) -> bool {
    *v == 0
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
            Kind::Skirt if self.flare.is_some() => 0.010,
            Kind::Skirt | Kind::Sleeves => 0.0,
            Kind::Dress => 0.009,
            Kind::Heels | Kind::Flats | Kind::Sandals => 0.004,
            Kind::Hood => 0.026,
            // Over the edge of the breast plate.
            Kind::Plate if self.on == Some(Place::Shoulders) => 0.028,
            Kind::Plate => 0.020,
            Kind::Gloves => 0.0035,
            Kind::Vest => 0.030,
            Kind::Backpack | Kind::Cape => 0.0,
            Kind::Helmet if self.face == Some(Face::Combat) => 0.021,
            Kind::Helmet => 0.012,
        })
    }
    pub fn stuff(&self) -> Stuff {
        self.stuff.unwrap_or(match self.kind {
            Kind::Helmet if self.face == Some(super::armour::Face::Combat) => Stuff::Cloth,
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
            Kind::Dress | Kind::Skirt | Kind::Cape => 0.42,
            _ => 0.05,
        })
    }
    /// A skirt or sleeves that are not cut on the body.
    pub fn hung(&self) -> bool {
        self.kind == Kind::Sleeves || self.kind == Kind::Skirt && self.flare.is_none()
    }
    /// How it bends with the body; None for what is stiff or hangs free.
    pub fn garment(&self, id: usize) -> Option<voxel_clay::joints::Garment> {
        let stiff = matches!(
            self.kind,
            Kind::Vest | Kind::Plate | Kind::Helmet | Kind::Hood | Kind::Backpack | Kind::Cape
        );
        (!stiff && !self.hung() && !self.kind.low_shoe()).then(|| voxel_clay::joints::Garment {
            id: id as u32,
            legs: self.kind.legs() || self.kind.shoe() || self.kind == Kind::Socks,
        })
    }
    /// Metres outward for each down, of a skirt that long.
    fn widens(&self, long: f32) -> f32 {
        self.flare.unwrap_or(0.10) / long.max(0.1)
    }
    /// Hangs round both legs.
    fn round(&self) -> bool {
        self.kind == Kind::Dress || self.kind == Kind::Skirt && self.flare.is_some()
    }
    /// A belt with pouches.
    pub fn hangs(&self) -> bool {
        self.pouches > 0
    }
    /// How high the heels are that it stands on.
    pub fn high(&self) -> f32 {
        match self.kind {
            Kind::Heels => self.high.unwrap_or(voxel_clay::lang::HEELS),
            Kind::Boots | Kind::Sandals => self.high.unwrap_or(0.0),
            _ => 0.0,
        }
        .clamp(0.0, 0.12)
    }
    pub fn cut(&self, over: &[Wear]) -> f32 {
        self.cut.unwrap_or(match self.kind {
            Kind::Top | Kind::Dress => TIGHT,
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

/// Metres down an arm where a sleeve is set in.
pub const ARMHOLE: f32 = 0.012;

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
    /// Where the trunk ends between the legs.
    fork: f32,
    torso: Hang,
    legs: [Hang; 2],
    /// How thick the upper arm is.
    sleeve: f32,
    /// The outline of each foot, without the hollows between the toes.
    feet: [Hang; 2],
    /// The lowest place of a foot, by steps of 5 mm from its heel to the
    /// toes, and where the first is.
    under: (f32, Vec<f32>),
    /// Where the toes begin.
    ball: Vec3,
    /// The height of the right foot over the floor, by place.
    instep: std::collections::HashMap<(i32, i32), f32>,
    /// How the figure stands, when that is known: skirts hang straight
    /// down in that pose and clear of its legs.
    pub stands: Option<Vec<glam::Mat4>>,
    /// How far what is worn on the trunk so far stands off it, metres.
    pub bulk: std::cell::Cell<f32>,
    /// For a picture, not for a game: seams and folds get finer triangles.
    pub fine: bool,
}

/// How one piece hangs on a body.
struct Fall {
    torso: Hang,
    /// Where a belt holds it: over the hollows, but falling from nothing.
    held: Hang,
    legs: Option<[Hang; 2]>,
    cut: f32,
    /// Metres outward for each down, below the waist.
    widens: f32,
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
        // Strong thighs touch below it.
        let fork = f
            .part("tights")
            .iter()
            .flat_map(|p| p.levels[0].iter().flatten())
            .map(|i| *i as usize)
            .filter(|i| f.at[*i].z.abs() < 0.012 && f.at[*i].y > crotch - 0.001)
            .filter(|i| {
                let on = (0..4).filter(|k| f.joints[f.joint[*i][*k] as usize].name.starts_with("leg"));
                on.map(|k| f.weight[*i][k]).sum::<f32>() < 0.5
            })
            .map(|i| f.at[i].y)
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
        let foot_of = on_foot(1.0);
        let back = foot_of.iter().map(|p| p.x).fold(f32::MAX, f32::min);
        let tip = foot_of.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        let steps = (((tip - back) / 0.005).max(1.0) as usize).min(200);
        let under: Vec<f32> = (0..=steps)
            .map(|i| {
                let x = back + i as f32 * 0.005;
                let near = foot_of.iter().filter(|p| (p.x - x).abs() < 0.012).map(|p| p.y);
                near.fold(f32::MAX, f32::min).min(1.0)
            })
            .collect();
        let even = |v: &[f32]| -> Vec<f32> {
            (0..v.len())
                .map(|i| {
                    let l = &v[i.saturating_sub(3)..(i + 4).min(v.len())];
                    l.iter().sum::<f32>() / l.len() as f32
                })
                .collect()
        };
        let mut m = Map {
            under: (back, even(&under)),
            ball: at("toe_r"),
            stands: None,
            bulk: std::cell::Cell::new(0.0),
            fine: false,
            feet,
            instep,
            sleeve: 0.0,
            crotch,
            fork,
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
            widens: if w.round() {
                w.widens(self.edge(w) - (self.hip - w.low()))
            } else {
                0.0
            },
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

    /// Metres inside the edge of a vest: wide holes for the arms, a deep
    /// round neck, down to the belt.
    fn vest(&self, c: &Corner) -> f32 {
        let (p, t) = (c.at, self.tall);
        let q = Vec3::new(p.x, p.y, p.z.abs());
        let s = self.arm[0];
        let arm = self.arm_share(c);
        let hole = Vec2::new((q.y - s.y + 0.012 * t) * 0.92, q.z - s.z - 0.004 * t).length() - 0.066 * t;
        let hole = if q.z > s.z - 0.010 * t { hole.min(-0.01) } else { hole };
        (self.neckline(Neck::Round, p) - 0.012 * t - p.y)
            .min(p.y - self.waist - 0.004 * t)
            .min(hole)
            .min((0.35 - arm) * 0.1)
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

    /// Where the toes of the right foot begin.
    pub fn ball(&self) -> Vec3 {
        self.ball
    }

    /// How far from the middle the line runs that halves a foot and the leg
    /// over it.
    pub fn foot_line(&self, p: Vec3) -> f32 {
        let up = ((p.y - self.foot) / (self.knee.y - self.foot)).max(0.0);
        let on_leg = self.heel.z + (self.knee.z - self.heel.z) * up;
        let ahead = ((p.x - self.heel.x) / (self.ball.x - self.heel.x).max(0.01)).clamp(0.0, 1.4);
        let on_foot = self.heel.z + (self.ball.z - self.heel.z) * ahead;
        let k = soft((p.y - self.foot + 0.02) / 0.04);
        on_foot + (on_leg - on_foot) * k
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

    /// The height of the foot's sole at a place.
    pub fn under(&self, x: f32) -> f32 {
        let (back, l) = &self.under;
        let k = ((x - back) / 0.005).clamp(0.0, l.len() as f32 - 1.0);
        let (i, f) = (k as usize, k.fract());
        l[i] + (l[(i + 1).min(l.len() - 1)] - l[i]) * f
    }

    /// How high the heel is over the ball of the foot.
    pub fn raised(&self) -> f32 {
        (self.under(self.under.0 + 0.03) - self.under(self.ball.x)).max(0.0)
    }

    /// Metres inside the edge of heels, flats and sandals.
    fn low_shoe(&self, kind: Kind, p: Vec3) -> f32 {
        let up = p.y - self.under(p.x);
        if p.y > self.foot + 0.05 {
            return -1.0;
        }
        let (back, ball) = (self.under.0, self.ball.x);
        if kind != Kind::Sandals {
            // High at the heel, low at the sides, closed over the toes.
            let heel = 1.0 - soft((p.x - back - 0.02) / 0.07);
            let toes = soft((p.x - ball + 0.012) / 0.030);
            return 0.028 + 0.026 * heel + 0.09 * toes - up;
        }
        // Two bands over the toes.
        let band = |x: f32, half: f32| half - (p.x - x).abs();
        band(ball + 0.010, 0.008).max(band(ball - 0.016, 0.008))
    }

    /// The same piece with the height of its hem in metres.
    pub fn settled(&self, w: &Wear) -> Wear {
        let mut w = w.clone();
        if let Some(l) = w.long.filter(|_| w.kind == Kind::Cape) {
            (w.long, w.ends) = (None, None);
            w.low = Some(l - (self.neck.y - self.hip));
        }
        if let Some(e) = w.ends.take() {
            w.low = Some(self.hip * (1.0 - e));
        }
        if let Some(l) = w.long.take() {
            w.low = Some(l - (self.waist + 0.012 * self.tall - self.hip));
        }
        w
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
            Kind::Skirt if w.flare.is_some() && self.arm_share(c) < 0.3 => (self.waist + 0.012 * self.tall - p.y).min(p.y - self.edge(w)),
            Kind::Skirt | Kind::Sleeves | Kind::Helmet | Kind::Hood | Kind::Backpack | Kind::Cape => -1.0,
            Kind::Vest => self.vest(c),
            Kind::Plate => self.plate(w.on.unwrap_or(Place::Chest), c),
            Kind::Gloves if self.arm_share(c) < 0.6 => -1.0,
            Kind::Gloves => {
                let (along, all) = self.down_arm(p);
                along - all + w.cuffs()
            }
            _ if self.arm_share(c) > 0.3 => -1.0,
            k if k.low_shoe() => self.low_shoe(k, p),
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
        (self.hip - w.low()).max(self.crotch + 0.045).max(self.fork + 0.022)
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
        if !(w.kind.top() || w.round())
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
            if fall.widens > 0.0 {
                // A flared skirt starts to widen at the waist.
                let down = (self.waist - 0.015 * self.tall - p.y).max(0.0);
                let from = Vec3::new(p.x - self.neck.x, 0.0, p.z).normalize_or_zero();
                out += from * (down.powi(2) / (down + 0.10) * fall.widens * trunk);
            }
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
    fn shoe(&self, c: &Corner, boots: bool) -> Vec3 {
        let p = c.at;
        if p.y > self.foot {
            if !boots {
                return Vec3::ZERO;
            }
            // A boot stands round the ankle, it does not cling to it.
            let (k, up) = (self.tall / 1.75, p.y - self.foot);
            let (mid, _) = self.middle(p, true);
            let v = Vec3::new(p.x - mid.x, 0.0, p.z - mid.z);
            let want = 0.049 * k + 0.010 * k * soft(up / (0.16 * k));
            return v.normalize_or_zero() * ((want - v.length()).max(0.0) * soft(up / (0.025 * k)));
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

    /// The ways round an arm: to the front, and up.
    pub fn round_arm(&self) -> (Vec3, Vec3) {
        let d = (self.arm[2] - self.arm[0]).normalize_or(Vec3::NEG_Y);
        let x = (Vec3::X - d * d.x).normalize_or(Vec3::X);
        let y = x.cross(d);
        (x, if y.y < 0.0 { -y } else { y })
    }

    /// Metres from the shoulder to the elbow.
    pub fn upper_arm(&self) -> f32 {
        (self.arm[1] - self.arm[0]).length()
    }

    /// Heights: the knee, the end of a piece's legs, the top of a boot.
    pub fn knee_up(&self) -> f32 {
        self.knee.y
    }
    pub fn leg_end(&self, w: &Wear) -> f32 {
        self.hip - w.legs() * (self.hip - self.foot)
    }
    pub fn leg_top(&self, w: &Wear) -> f32 {
        self.foot + w.legs() * (self.hip - self.foot)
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
    if w.kind == Kind::Vest {
        if level < 3 {
            s.hem(0.013, 0.012);
        }
        return;
    }
    if w.kind == Kind::Backpack {
        return;
    }
    if matches!(w.kind, Kind::Hood | Kind::Cape) {
        s.hem(0.005, 0.016);
        return;
    }
    if w.kind.low_shoe() {
        s.hem(0.0014, 0.004);
        return;
    }
    if level < 2 && !w.hung() {
        s.hem((w.loose() * 0.4).clamp(0.0015, 0.004), 0.012);
    }
}

/// The same without turned hems.
pub fn sew(f: &Figure, all: &[Corner], m: &Map, w: &Wear, over: &[Wear], gap: f32, level: usize) -> Shell {
    if w.hung() {
        return hung(f, w, level);
    }
    if w.kind.low_shoe() {
        let used = f.part("tights").map_or(&[][..], |p| &p.levels[0]);
        return upper(all, used, m, w, gap, level);
    }
    if w.kind == Kind::Hood {
        return armour::hood(f, m, w, level);
    }
    if w.kind == Kind::Cape {
        return gear::cape(f, m, w, level);
    }
    if w.kind == Kind::Backpack {
        return gear::backpack(f, all, m, w).bags;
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
    let cloth = w.kind.top() || w.kind.legs() || w.round();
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
                let out = m.shoe(b, w.kind == Kind::Boots);
                let k = soft(out.length() / 0.006);
                return (out, b.normal.lerp(out.normalize_or(b.normal), k).normalize_or(b.normal));
            }
            if w.on == Some(Place::Chest) || w.kind == Kind::Vest {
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
            if matches!(w.kind, Kind::Plate | Kind::Vest) {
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
    let sides = if w.kind == Kind::Gloves {
        gear::finger_sides(f, &body)
    } else {
        Vec::new()
    };
    let thin = |i: usize| sides.get(i).map_or(1.0, |s| 1.0 - 0.92 * s);
    let apart = |c: &mut Corner, b: &Corner| {
        // The legs do not go through each other.
        if w.kind.legs() && b.at.y < m.crotch && b.at.z.abs() > 0.004 {
            let side = b.at.z.signum();
            c.at.z = side * (c.at.z * side).max(0.0025);
        }
    };
    for (i, (c, b)) in s.corners.iter_mut().zip(&body).enumerate() {
        c.at += push[i];
        c.at += way[i] * (free[i] + (flat - free[i]) * press[i]) * thin(i);
        apart(c, b);
    }
    let (times, rounds) = match w.kind {
        Kind::Belt => (6, 10),
        k if k.shoe() => (3, 12),
        Kind::Socks => (3, 5),
        Kind::Plate | Kind::Vest => (6, 10),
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
                gap * thin(i)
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
    let long = w.kind.top() && w.kind != Kind::Jumpsuit && !over.iter().any(|o| o.kind.legs() || o.round());
    if (long || w.round()) && m.hip - w.low() < m.edge(w) - 0.01 {
        if w.round() {
            s.even(2, 0.35);
        }
        tail(f, &mut s, &body, m, w, fall.cut, gap);
        press.resize(s.corners.len(), 0.0);
    }
    if !w.round() {
        s.even(2, 0.35);
    }
    if w.kind.shoe() {
        // A flat sole under it all.
        for c in &mut s.corners {
            let floor = m.under(c.at.x);
            if c.at.y < floor + 0.012 {
                c.at.y = c.at.y.min(floor) - 0.002;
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
    if level == 0 && w.creases > 0.0 && cloth {
        for (c, k) in s.corners.iter_mut().zip(&press) {
            c.open = *k;
        }
        if !m.fine {
            s.finer();
        }
        folds::lay(f, m, w, over, &mut s, gap);
    }
    if level < 2 && m.fine && matches!(w.kind, Kind::Boots | Kind::Shoes | Kind::Trainers) {
        let k = m.tall / 1.75;
        s.normals();
        s.finer_to(|c| if c.at.y < m.foot + 0.10 * k { 0.0055 * k } else { 0.009 * k }, 60_000);
        gear::walked(m, w, &mut s);
    }
    if level == 0 && m.fine && w.kind == Kind::Gloves {
        s.normals();
        s.finer_to(|_| 0.0040, 40_000);
        let shade = gear::between_fingers(f, &s.corners, false);
        for (c, k) in s.corners.iter_mut().zip(shade) {
            c.tint *= k;
        }
    }
    if level < 2 && w.kind == Kind::Vest {
        // Padding, quilted a little.
        s.finer_to(|_| 0.009, 40_000);
        for c in &mut s.corners {
            c.tint *= 1.0 + (rough(c.at * 120.0, 7) - 0.5) * 0.14;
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
    let posed = m.stands.is_some() && w.round();
    let lay = match &m.stands {
        Some(by) if posed => Lay::posed(by),
        _ => Lay::new(f),
    };
    let mid = lay.joint(f, hips);
    let long = edge - (m.hip - w.low());
    let below = |n: &str| ["hips", "leg_l", "leg_r", "knee_l", "knee_r"].iter().any(|k| n.starts_with(k)) || posed && n.starts_with("foot");
    let (stand, _) = f.posed(&lay.to);
    let floor = stand.iter().map(|p| p.y).fold(f32::MAX, f32::min) + 0.012;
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
    let mut at_hem = f32::MAX;
    // It widens as it is cut; the straight legs under it need room.
    let flare = if w.round() {
        w.widens(long)
    } else {
        ((cut - 0.45) * 0.30).max(0.02)
    };
    let folds = if w.round() { w.folds.unwrap_or(9) } else { 0 };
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
            let y = (start.y - long * t).max(floor);
            at_hem = at_hem.min(y);
            let room = room - 0.020 * (1.0 - soft(long * t / 0.12));
            let need = legs.iter().filter(|q| (q.0.y - y).abs() < 0.03).map(|q| {
                let q = Vec2::new(q.0.x - mid.x, q.0.z - mid.z);
                way.dot(q) + room - 0.35 * way.perp_dot(q).abs()
            });
            // Never in again: it hangs from the widest place.
            far = need.fold(far + flare * long / rows as f32, f32::max);
            // Folds are as deep as there is cloth for, and wander a little.
            let turn = way.y.atan2(way.x);
            let wave = (turn * folds as f32 + (rough(Vec3::new(way.x * 1.5, t * 1.5, way.y * 1.5), 37) - 0.5) * 2.2).cos();
            let deep = if folds > 0 {
                (far / folds as f32 * 1.5).min(0.055) * soft(t * 1.15)
            } else {
                0.0
            };
            let ridge = 0.5 + 0.5 * wave;
            let p = far + deep * ridge;
            let p = Vec3::new(mid.x + way.x * p, y, mid.z + way.y * p);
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
            let mut c = lay.corner(p, Vec2::ZERO, on);
            c.tint *= 1.0 - (deep * 9.0).min(0.28) * (1.0 - ridge);
            s.corners.push(c);
        }
        ids.insert(i, column);
    }
    for (a, b) in border {
        for r in 0..rows {
            let q = [ids[&b][r], ids[&a][r], ids[&a][r + 1], ids[&b][r + 1]];
            s.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
    }
    if !w.round() {
        s.even(10, 0.4);
        return;
    }
    // Evened out as it hangs, together with the cloth just over it.
    let mix = |c: &Corner| (0..4).fold(glam::Mat4::ZERO, |m, k| m + lay.to[c.joint[k] as usize] * c.weight[k]);
    let mut at: Vec<Vec3> = s.corners.iter().map(|c| mix(c).transform_point3(c.at)).collect();
    let near = s.beside();
    let mut rim: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    for (a, b) in s.border() {
        rim.entry(a).or_default().push(b);
        rim.entry(b).or_default().push(a);
    }
    let moves: Vec<usize> = (0..at.len())
        .filter(|i| body.get(*i).is_none_or(|b| b.at.y < edge + 0.05 && m.arm_share(b) < 0.3))
        .collect();
    for _ in 0..14 {
        let old = at.clone();
        for &i in &moves {
            let l = rim.get(&(i as u32)).unwrap_or(&near[i]);
            let mid = l.iter().map(|j| old[*j as usize]).sum::<Vec3>() / l.len().max(1) as f32;
            at[i] = if l.is_empty() { old[i] } else { old[i].lerp(mid, 0.4) };
        }
    }
    for &i in &moves {
        let by = mix(&s.corners[i]);
        if by.determinant().abs() > 0.2 {
            s.corners[i].at = by.inverse().transform_point3(at[i]);
        }
    }
    if let Some(torn) = w.ragged.filter(|r| *r > 0.0) {
        // Slits of all widths and depths, up from the hem.
        const SLITS: f32 = 17.0;
        s.cut(|c| {
            let p = mix(c).transform_point3(c.at);
            let turn = ((p.z - mid.z).atan2(p.x - mid.x) / std::f32::consts::TAU).rem_euclid(1.0);
            // Not one as wide as the next.
            let turn = turn * SLITS
                + (rough(
                    Vec3::new(
                        (turn * std::f32::consts::TAU).cos() * 2.5,
                        (turn * std::f32::consts::TAU).sin() * 2.5,
                        3.0,
                    ),
                    7,
                ) - 0.5)
                    * 5.0;
            let k = turn.floor();
            let own = |n: u32| rough(Vec3::new(k * 7.3 + 0.5, 0.5, 0.5), n);
            let half = 0.25 + 0.25 * own(5);
            let near = 1.0 - (turn - k - 0.5).abs() / half;
            let small = (rough(Vec3::new(turn * 3.0, 0.0, 0.0), 9) - 0.3).max(0.0) * 0.12;
            let slit = near.max(0.0) * (0.25 + 1.1 * own(6)) * 0.55 + small;
            (p.y - (at_hem - 0.002) - slit * torn * long.min(0.8)) * 0.5
        });
    }
    s.normals();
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
    if w.kind.low_shoe() || w.high() > 0.0 && m.raised() > 0.012 {
        return raised(all, used, m, w, gap, level);
    }
    let (high, out, heel) = match w.kind {
        Kind::Boots => (0.030, 0.0015, 0.014),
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
                // Lugs under a boot.
                let lug = w.kind == Kind::Boots && up < 0.6 && n == HANG && k % 4 < 2;
                let q = mid + p + Vec2::new(way.y, -way.x) * (off + more - if lug { 0.0035 } else { 0.0 });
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
                c.tint = Vec3::splat(if lug { 0.55 } else { 1.0 });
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

/// The outline from above of what is low in a foot, from its middle, by
/// directions.
fn outline(own: &[&Corner], m: &Map) -> (Vec2, Vec<Vec2>) {
    let flat: Vec<Vec3> = own
        .iter()
        .filter(|c| c.at.y < m.under(c.at.x) + 0.03)
        .map(|c| Vec3::new(c.at.x, 0.006, c.at.z))
        .collect();
    let (lo, hi) = flat.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    let mid = Vec2::new((lo.x + hi.x) * 0.5, (lo.z + hi.z) * 0.5);
    let foot = Hang::new(&flat, 0.0, 0.024, |_| mid, 0.0);
    let mut line: Vec<Vec2> = (0..HANG)
        .map(|a| {
            let d = Vec2::from_angle(a as f32 * std::f32::consts::TAU / HANG as f32);
            // A little room before the toes, which rounds it.
            d * (foot.out[0][a] + 0.012 * d.x.max(0.0).powi(10))
        })
        .collect();
    for _ in 0..3 {
        let old = line.clone();
        for (i, p) in line.iter_mut().enumerate() {
            *p = (old[(i + HANG - 1) % HANG] + old[i] * 2.0 + old[(i + 1) % HANG]) * 0.25;
        }
    }
    (mid, line)
}

/// The corners of one foot.
fn one_foot<'a>(all: &'a [Corner], used: &[[u32; 3]], m: &Map, side: f32, high: f32) -> Vec<&'a Corner> {
    let on = used.iter().flatten().map(|i| &all[*i as usize]);
    on.filter(|c| c.at.z * side > 0.0 && c.at.y < high.max(m.foot)).collect()
}

/// What is above the sole of heels, flats and sandals: a smooth cover of
/// the foot, cut out or cut to straps.
fn upper(all: &[Corner], used: &[[u32; 3]], m: &Map, w: &Wear, gap: f32, level: usize) -> Shell {
    let off = gap.max(w.loose());
    let fine = [1, 1, 2, 3][level];
    let (cols, rows) = (HANG * 2 / fine, 36 / fine);
    let mut out = Shell::default();
    for side in [-1.0f32, 1.0] {
        let own = one_foot(all, used, m, side, m.foot + 0.04);
        if own.is_empty() {
            continue;
        }
        let (mid, line) = outline(&own, m);
        let near = |p: Vec3| {
            let c = own
                .iter()
                .min_by(|a, b| (a.at - p).length_squared().total_cmp(&(b.at - p).length_squared()));
            let mut c = **c.expect("a foot");
            (c.at, c.uv, c.tint) = (p, Vec2::new(p.x, p.z), Vec3::ONE);
            c
        };
        // The top of the foot over a place.
        let top = |q: Vec2| {
            let key = ((q.x / 0.004).round() as i32, (q.y.abs() / 0.004).round() as i32);
            let near = (-2..=2).flat_map(|a| (-2..=2).map(move |b| (a, b)));
            let near: Vec<f32> = near.filter_map(|(a, b)| m.instep.get(&(key.0 + a, key.1 + b)).copied()).collect();
            (!near.is_empty()).then(|| near.iter().sum::<f32>() / near.len() as f32)
        };
        let mut s = Shell::default();
        for r in 0..=rows {
            let t = r as f32 / rows as f32;
            // Many rows for the wall, fewer for the roof.
            let (wide, up) = ((1.0 - t.powf(3.0)).max(0.0), t);
            for c in 0..cols {
                let k = c as f32 * HANG as f32 / cols as f32;
                let (i, g) = (k as usize, k.fract());
                let edge = line[i].lerp(line[(i + 1) % HANG], g);
                let way = (line[(i + 2) % HANG] - line[(i + HANG - 1) % HANG]).normalize_or(Vec2::X);
                let q = mid + (edge + Vec2::new(way.y, -way.x) * off) * wide;
                let floor = m.under(q.x);
                // The wall is as high as the foot a little further in, but
                // the roof follows what is under it.
                let inner = top(mid + edge * (wide * 0.86)).unwrap_or(floor + 0.016);
                let here = top(q).unwrap_or(floor + 0.012);
                let roof = inner.min(here + 0.010).max(floor + 0.014) - floor + off;
                let y = floor - 0.001 + (1.0 - (1.0 - up).powi(3)) * roof;
                s.corners.push(near(Vec3::new(q.x, y, q.y)));
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                let id = |c: usize, r: usize| (r * cols + c % cols) as u32;
                let q = [id(c, r), id(c, r + 1), id(c + 1, r + 1), id(c + 1, r)];
                s.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            }
        }
        s.even(6, 0.5);
        s.cut(|c| m.low_shoe(w.kind, c.at));
        s.normals();
        if w.kind == Kind::Sandals {
            // Round the ankle, higher in front.
            let at = m.foot + 0.012;
            let there: Vec<Vec3> = own.iter().map(|c| c.at).filter(|p| (p.y - at).abs() < 0.02).collect();
            let sum = there.iter().sum::<Vec3>() / there.len().max(1) as f32;
            let mid = Vec2::new(sum.x, sum.z);
            let ring = Hang::new(&there, at - 0.012, at + 0.012, |_| mid, 0.0);
            let n = s.corners.len() as u32;
            for up in [-0.005, 0.005] {
                for a in 0..HANG {
                    let far = ring.out.iter().map(|o| o[a]).fold(0.0, f32::max) + 0.0025;
                    let p = mid + Vec2::from_angle(a as f32 * std::f32::consts::TAU / HANG as f32) * far;
                    s.corners.push(near(Vec3::new(p.x, at + up, p.y)));
                }
            }
            for a in 0..HANG as u32 {
                let b = (a + 1) % HANG as u32;
                let h = HANG as u32;
                s.faces.extend([[n + a, n + h + a, n + h + b], [n + a, n + h + b, n + b]]);
            }
            // And up to it behind the heel.
            let n = s.corners.len() as u32;
            let high = s.corners[n as usize - HANG / 2].at;
            let low = Vec3::new(m.under.0 - 0.001, m.under(m.under.0), high.z);
            for r in 0..=8 {
                let t = r as f32 / 8.0;
                let back = (t * std::f32::consts::PI).sin() * 0.007;
                let p = low.lerp(high, t) - Vec3::X * back;
                s.corners.extend([-0.006, 0.006].map(|z| near(p + Vec3::Z * z)));
            }
            for r in 0..8 {
                let q = [0, 1, 3, 2].map(|k| n + r * 2 + k);
                s.faces.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
            }
        }
        out.join(s);
    }
    out.normals();
    out.tidy();
    out
}

/// Thin soles that follow a raised foot, with a heel under each.
fn raised(all: &[Corner], used: &[[u32; 3]], m: &Map, w: &Wear, gap: f32, level: usize) -> Shell {
    let boots = w.kind == Kind::Boots;
    let off = gap.max(w.loose()) + if boots { 0.004 } else { 0.0015 };
    let thick = if boots { 0.012 } else { 0.006 };
    let n = [HANG, HANG, HANG / 2, HANG / 4][level];
    let mut s = Shell::default();
    for side in [-1.0f32, 1.0] {
        let own = one_foot(all, used, m, side, 0.0);
        let near: Vec<&Corner> = own.iter().copied().filter(|c| c.at.y < m.under(c.at.x) + 0.02).collect();
        if near.is_empty() {
            continue;
        }
        let (mid, line) = outline(&own, m);
        let ring = |s: &mut Shell, p: Vec3| {
            let c = near
                .iter()
                .min_by(|a, b| (a.at - p).length_squared().total_cmp(&(b.at - p).length_squared()));
            let mut c = **c.expect("a foot");
            (c.at, c.uv, c.tint) = (p, Vec2::new(p.x, p.z), Vec3::ONE);
            s.corners.push(c);
        };
        let tie = |s: &mut Shell, first: u32, rows: u32, n: u32, ends: [Vec3; 2], like: Corner| {
            for r in 0..rows - 1 {
                for i in 0..n {
                    let id = |i: u32, r: u32| first + r * n + i % n;
                    s.faces.extend([
                        [id(i, r), id(i, r + 1), id(i + 1, r + 1)],
                        [id(i, r), id(i + 1, r + 1), id(i + 1, r)],
                    ]);
                }
            }
            for (k, at) in ends.into_iter().enumerate() {
                let c = s.corners.len() as u32;
                s.corners.push(Corner { at, ..like });
                let r = first + if k == 0 { 0 } else { (rows - 1) * n };
                s.faces.extend((0..n).map(|i| {
                    let (a, b) = (r + i, r + (i + 1) % n);
                    if k == 0 { [c, a, b] } else { [c, b, a] }
                }));
            }
        };
        let first = s.corners.len() as u32;
        const RINGS: [(f32, f32); 4] = [(0.0, -0.0025), (0.25, 0.0), (0.9, 0.0), (1.0, -0.002)];
        let floor = |x: f32| m.under(x) - 0.002;
        for (up, more) in RINGS {
            for i in 0..n {
                let k = i * HANG / n;
                let way = (line[(k + 1) % HANG] - line[(k + HANG - 1) % HANG]).normalize_or(Vec2::X);
                let q = mid + line[k] + Vec2::new(way.y, -way.x) * (off + more);
                ring(&mut s, Vec3::new(q.x, floor(q.x) - thick * (1.0 - up) + 0.003 * up, q.y));
            }
        }
        let like = s.corners[first as usize];
        let middle = Vec3::new(mid.x, floor(mid.x), mid.y);
        tie(
            &mut s,
            first,
            RINGS.len() as u32,
            n as u32,
            [middle - Vec3::Y * thick, middle + Vec3::Y * 0.003],
            like,
        );
        let high = m.raised();
        if high < 0.012 {
            continue;
        }
        // The heel: as wide as the foot above, narrow at the floor.
        let first = s.corners.len() as u32;
        let back = m.under.0;
        let z = own.iter().filter(|c| c.at.x < back + 0.045).map(|c| c.at.z);
        let (a, b) = z.fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
        let (z, half) = ((a + b) * 0.5, (b - a) * 0.5 * 0.86);
        let slim = if boots { 0.72 } else { 0.24 + 0.4 * (1.0 - high / 0.07).max(0.0) };
        const ROWS: usize = 7;
        let n = 20 / [1, 1, 2, 2][level];
        let mut ends = [Vec3::ZERO; 2];
        for r in 0..ROWS {
            let t = r as f32 / (ROWS - 1) as f32;
            // Wide only close to the foot.
            let k = slim + (1.0 - slim) * t.powf(2.2);
            let (wide, deep) = (half * k, 0.034 * k);
            let x = back + 0.034 * (0.55 + 0.45 * t) + 0.006;
            for i in 0..n {
                let d = Vec2::from_angle(i as f32 / n as f32 * std::f32::consts::TAU);
                let (px, pz) = (x + d.x * deep, z + d.y * wide);
                let top = floor(px) - thick * 0.5;
                ring(&mut s, Vec3::new(px, -0.002 - thick + (top + thick + 0.002) * t, pz));
            }
            if r == 0 || r == ROWS - 1 {
                let top = floor(x) - thick * 0.5;
                ends[(r > 0) as usize] = Vec3::new(x, -0.002 - thick + (top + thick + 0.002) * t, z);
            }
        }
        let like = s.corners[first as usize];
        tie(&mut s, first, ROWS as u32, n as u32, ends, like);
    }
    s.normals();
    s
}

/// Where joints stand among the corners, for cloth laid out as a body
/// stands at rest, arms hanging.
pub struct Lay {
    /// From the corners' space to the standing body, for each joint.
    pub to: Vec<glam::Mat4>,
    back: Vec<glam::Mat4>,
}

impl Lay {
    pub fn posed(by: &[glam::Mat4]) -> Lay {
        Lay {
            back: by.iter().map(|m| m.inverse()).collect(),
            to: by.to_vec(),
        }
    }
    pub fn new(f: &Figure) -> Lay {
        let to = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
        Lay {
            back: to.iter().map(|m| m.inverse()).collect(),
            to,
        }
    }
    pub fn joint(&self, f: &Figure, i: usize) -> Vec3 {
        self.to[i].transform_point3(f.joints[i].bound)
    }
    /// A corner at a place of the standing body.
    pub fn corner(&self, p: Vec3, uv: Vec2, mut on: Vec<(usize, f32)>) -> Corner {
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
        // Exactly there, where the joints it goes with do not turn apart.
        let all = on.iter().fold(glam::Mat4::ZERO, |m, (j, w)| m + self.to[*j] * (w / sum));
        if all.determinant().abs() > 0.3 {
            c.at = all.inverse().transform_point3(p);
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
