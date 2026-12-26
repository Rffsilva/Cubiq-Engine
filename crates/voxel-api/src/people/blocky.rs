//! People as plain boxes made of cubes, about five and a half heads tall:
//! simple faces, one flat colour for each garment and one line where it ends.
//! They have the build of the engine's "human" rig and are drawn cube by
//! cube, as pixel art is, from the same [`Person`] that dresses a realistic
//! one; nothing of a real body is copied.
//!
//! Places are cells of [`CELL`] metres: x forward, y up from the floor, z to
//! the right. Things are made for the right side and mirrored.

use std::collections::HashMap;
use std::ops::Range;

use glam::{IVec3, Vec3};
use voxel_clay::Paint;
use voxel_clay::model::hex;

use super::Person;
use super::armour::{Face, Place};
use super::hair::{Beard, Hair};
use super::print::{Pattern, Print};
use super::wear::{Front, Kind, Neck, Stuff, Wear};

/// Fine voxels to a world voxel.
pub const DETAIL: u8 = 4;
/// Edge of a cell, metres.
pub const CELL: f32 = crate::limits::VOXEL as f32 / DETAIL as f32;

/// The parts a figure is cut into, and what each hangs on.
pub const LIMBS: [(&str, Option<usize>); 17] = [
    ("hips", None),
    ("spine", Some(HIPS)),
    ("chest", Some(SPINE)),
    ("neck", Some(CHEST)),
    ("head", Some(NECK)),
    ("arm_r", Some(CHEST)),
    ("elbow_r", Some(ARM)),
    ("hand_r", Some(ELBOW)),
    ("leg_r", Some(HIPS)),
    ("knee_r", Some(LEG)),
    ("foot_r", Some(KNEE)),
    ("arm_l", Some(CHEST)),
    ("elbow_l", Some(ARM + LEFT)),
    ("hand_l", Some(ELBOW + LEFT)),
    ("leg_l", Some(HIPS)),
    ("knee_l", Some(LEG + LEFT)),
    ("foot_l", Some(KNEE + LEFT)),
];
const HIPS: usize = 0;
const SPINE: usize = 1;
const CHEST: usize = 2;
const NECK: usize = 3;
const HEAD: usize = 4;
const ARM: usize = 5;
const ELBOW: usize = 6;
const HAND: usize = 7;
const LEG: usize = 8;
const KNEE: usize = 9;
const FOOT: usize = 10;
/// From a right limb to the left one.
const LEFT: usize = 6;
const FOOT_L: usize = FOOT + LEFT;

/// Cells of a limb.
pub type Cells = HashMap<IVec3, Paint>;

/// A finished figure.
pub struct Figure {
    /// By [`LIMBS`].
    pub cells: Vec<Cells>,
    /// Where each turns, in cells.
    pub joints: Vec<Vec3>,
    /// How much bigger than on a real body things are that sit on a limb.
    pub grown: Vec<Vec3>,
    /// How much higher things sit on the head than its joint says: on a real
    /// body that lies over the chin, here at it.
    pub lift: f32,
    /// How far below the wrist a hand holds things.
    pub grip: f32,
    /// It wears shoes.
    shod: bool,
    /// The body with the clothes that lie on it, by limb.
    close: Vec<Vec<Block>>,
}

impl Figure {
    /// Whether a cell is the body or lies on it as clothes do, not as a
    /// cape, a pack or a skirt does.
    fn close(&self, limb: usize, c: IVec3) -> bool {
        let c = if limb > FOOT { IVec3::new(c.x, c.y, -1 - c.z) } else { c };
        self.close[if limb > FOOT { limb - LEFT } else { limb }].iter().any(|b| b.has(c))
    }

    /// Takes away what of the body and its clothes would stick out through
    /// armour. `on`: the cells of armour on each limb.
    pub fn under(&mut self, on: &[Cells]) {
        /// How deep armour may lie in the body.
        const DEEP: i32 = 6;
        for limb in 0..LIMBS.len() {
            // A hand holds things; they do not cover it.
            if limb == HAND || limb == HAND + LEFT {
                continue;
            }
            // The trunk's armour lies over all of the trunk.
            let from = if limb <= CHEST { HIPS..CHEST + 1 } else { limb..limb + 1 };
            let plate = |c: IVec3| on[from.clone()].iter().any(|s| s.contains_key(&c));
            if from.clone().all(|k| on[k].is_empty()) {
                continue;
            }
            let mid = self.joints[limb];
            let out: Vec<IVec3> = self.cells[limb]
                .keys()
                .copied()
                .filter(|c| {
                    let d = c.as_vec3() + 0.5 - mid;
                    let ways = [IVec3::X * -d.x.signum() as i32, IVec3::Z * -d.z.signum() as i32];
                    self.close(limb, *c)
                        && !plate(*c)
                        && ways.iter().any(|w| {
                            // Straight in through the body, to a plate.
                            let room = (if w.x != 0 { d.x } else { d.z }).abs() as i32;
                            (1..=DEEP.min(room))
                                .map(|k| *c + *w * k)
                                .take_while(|q| plate(*q) || self.cells[limb].contains_key(q))
                                .any(plate)
                        })
                })
                .collect();
            for c in out {
                self.cells[limb].remove(&c);
            }
            // A bare foot in armour is not bare.
            if matches!(limb, FOOT | FOOT_L) && !self.shod {
                let mut many: HashMap<[u32; 3], (usize, Paint)> = HashMap::new();
                for p in on[limb].values() {
                    many.entry(p.rgb.to_array().map(f32::to_bits)).or_insert((0, *p)).0 += 1;
                }
                if let Some((_, p)) = many.into_values().max_by_key(|m| (m.0, m.1.rgb.to_array().map(f32::to_bits))) {
                    self.cells[limb].values_mut().for_each(|c| *c = p);
                }
            }
        }
    }
}

/// A box with rounded edges, in cells.
#[derive(Clone, Copy, Debug)]
struct Block {
    lo: Vec3,
    hi: Vec3,
    /// How round it is seen from above, and from the side.
    round: f32,
    tip: f32,
    /// How many cells narrower each side (x and z) is at the bottom, or at
    /// the top when less than 0.
    taper: Vec3,
}

impl Block {
    fn new(x: Range<i32>, y: Range<i32>, z: Range<i32>, round: f32) -> Block {
        Block {
            lo: IVec3::new(x.start, y.start, z.start).as_vec3(),
            hi: IVec3::new(x.end, y.end, z.end).as_vec3(),
            round,
            tip: 0.0,
            taper: Vec3::ZERO,
        }
    }
    fn taper(self, x: f32, z: f32) -> Block {
        Block {
            taper: Vec3::new(x, 0.0, z),
            ..self
        }
    }
    fn tip(self, tip: f32) -> Block {
        Block { tip, ..self }
    }
    /// Thicker all round, not longer.
    fn grow(self, by: f32) -> Block {
        let g = Vec3::new(by, 0.0, by);
        Block {
            lo: self.lo - g,
            hi: self.hi + g,
            round: self.round + by * 0.5,
            ..self
        }
    }
    fn grow_all(self, by: f32) -> Block {
        Block {
            lo: self.lo - by,
            hi: self.hi + by,
            round: self.round + by * 0.5,
            tip: self.tip + by * 0.5,
            ..self
        }
    }
    fn has(&self, c: IVec3) -> bool {
        let p = c.as_vec3() + 0.5;
        if p.cmplt(self.lo).any() || p.cmpgt(self.hi).any() {
            return false;
        }
        let (mid, half) = ((self.lo + self.hi) * 0.5, (self.hi - self.lo) * 0.5);
        let down = ((self.hi.y - p.y) / (half.y * 2.0)).clamp(0.0, 1.0);
        let less = self.taper.max(Vec3::ZERO) * down + (-self.taper).max(Vec3::ZERO) * (1.0 - down);
        let half = (half - less).round();
        let q = (p - mid).abs() - half;
        if q.x > 0.0 || q.z > 0.0 {
            return false;
        }
        // Steps of whole cells: an edge loses 1, 2-1, 3-1-1 cells.
        let edge = |a: f32, b: f32, r: f32| {
            let (a, b) = ((a + r).max(0.0), (b + r).max(0.0));
            a * a + b * b > r * r + 0.01
        };
        !(self.round > 0.0 && edge(q.x, q.z, self.round) || self.tip > 0.0 && (edge(q.x, q.y, self.tip) || edge(q.z, q.y, self.tip)))
    }
    fn cells(&self) -> impl Iterator<Item = IVec3> + '_ {
        let (a, b) = (self.lo.floor().as_ivec3(), self.hi.ceil().as_ivec3());
        (a.x..b.x)
            .flat_map(move |x| (a.y..b.y).flat_map(move |y| (a.z..b.z).map(move |z| IVec3::new(x, y, z))))
            .filter(|c| self.has(*c))
    }
}

/// The measures of a figure, in cells.
#[derive(Clone, Debug)]
struct Build {
    /// Heights: ankle, knee, crotch, waist, ribs, shoulder (the trunk's
    /// top) and chin.
    ankle: i32,
    knee: i32,
    crotch: i32,
    waist: i32,
    ribs: i32,
    top: i32,
    chin: i32,
    elbow: i32,
    wrist: i32,
    /// Half widths of the trunk.
    chest: i32,
    belly: i32,
    hips: i32,
    /// The trunk's back and front, and how far a belly stands out.
    back: i32,
    front: i32,
    paunch: i32,
    bust: bool,
    arm: i32,
    leg: i32,
    head: IVec3,
    soft: bool,
}

impl Build {
    fn new(p: &voxel_human::Person) -> Build {
        let female = p.female > 0.5;
        let tall = (p.height / CELL).round() as i32;
        let head_y = match tall {
            ..=80 => 17,
            81..=120 => 18,
            _ => 19,
        };
        let of = |share: f32| (tall as f32 * share).round() as i32;
        // Two of the height are hair.
        let chin = tall - head_y - 2;
        let top = chin - 3;
        let crotch = of(if female { 0.475 } else { 0.46 });
        let trunk = top - crotch;
        let strong = (p.muscle > 0.62) as i32;
        let mighty = (p.muscle > 0.85) as i32;
        let slim = (p.weight < 0.38) as i32;
        let heavy = (p.weight > 0.64) as i32;
        let huge = (p.weight > 0.85) as i32;
        let chest = of(0.096) + strong + mighty * 2 - female as i32 - slim + heavy;
        let hips = of(0.087) + heavy + huge;
        let belly = if female { hips - 2 } else { hips.min(chest - 1) } + heavy + huge * 2;
        let ankle = of(0.045);
        let deep = of(0.058);
        Build {
            ankle,
            knee: ankle + (crotch - ankle + 1) / 2,
            crotch,
            waist: crotch + trunk * 4 / 19 + 1,
            ribs: crotch + trunk * 11 / 19,
            top,
            chin,
            elbow: top - of(0.165),
            wrist: top - of(0.30),
            chest,
            belly: belly.max(5),
            hips,
            back: -deep - mighty,
            front: deep + strong,
            paunch: heavy * 3 + huge * 4,
            bust: female && p.age > 14.0,
            arm: (of(0.066) + strong + mighty - female as i32 + huge).max(4),
            leg: hips - 1,
            head: IVec3::new(17, head_y, 18),
            soft: p.soft.unwrap_or(p.female) > 0.5,
        }
    }

    /// The line where shirts end and trousers start.
    fn belt(&self) -> i32 {
        self.crotch + 5
    }

    /// The bare body of a limb of the trunk or the right side.
    fn body(&self, limb: usize) -> Vec<Block> {
        let b = self;
        let trunk = |y: Range<i32>, half: i32, more: i32| Block::new(b.back..b.front + more, y, -half..half, 2.0);
        let (az, aw) = (b.chest, b.arm);
        let ax = b.arm_x();
        let lx = b.leg_x();
        let ribs = b.chest.max(b.belly + 1) - 1;
        match limb {
            HIPS => vec![trunk(b.crotch..b.waist, b.hips, b.paunch / 2).taper(0.0, (b.belly - b.hips).min(0) as f32)],
            SPINE => vec![trunk(b.waist..b.ribs, ribs, b.paunch).taper(0.0, (ribs - b.belly) as f32)],
            CHEST => {
                let mut out = vec![trunk(b.ribs..b.top, b.chest, b.paunch / 2).tip(2.0).taper(0.0, 1.0)];
                // The edge on top only.
                out.push(trunk(b.ribs..b.ribs + 5, b.chest - 1, b.paunch / 2));
                if b.bust {
                    out.push(Block::new(0..b.front + 2, b.ribs + 2..b.ribs + 9, -b.chest + 1..b.chest - 1, 3.0).tip(2.0));
                }
                out
            }
            NECK => vec![Block::new(-4..3, b.top - 1..b.chin + 2, -4..4, 2.0)],
            HEAD => {
                let h = b.head;
                let x = -h.x / 2 + 1..h.x - h.x / 2 + 1;
                vec![Block::new(x, b.chin..b.chin + h.y, -h.z / 2..h.z / 2, 2.0).tip(if b.soft { 2.0 } else { 1.0 })]
            }
            ARM => vec![
                Block::new(ax.clone(), b.top - 8..b.top, az..az + aw, 1.0).tip(1.0),
                Block::new(ax, b.elbow..b.top - 3, az..az + aw, 1.0),
            ],
            ELBOW => vec![Block::new(ax, b.wrist..b.elbow, az..az + aw, 1.0)],
            HAND => {
                let long = b.hand();
                vec![
                    Block::new(-3..4, b.wrist - long..b.wrist, az..az + aw - 1, 1.0).tip(1.0),
                    Block::new(3..6, b.wrist - long / 2 - 2..b.wrist - 2, az..az + 3, 1.0),
                ]
            }
            LEG => vec![Block::new(lx, b.knee..b.crotch + 1, 1..1 + b.leg, 1.0)],
            KNEE => vec![Block::new(lx, b.ankle..b.knee, 1..1 + b.leg, 1.0)],
            FOOT => {
                let long = b.ankle * 2 + 1;
                let x = lx.start;
                vec![
                    Block::new(x..x + b.leg + 1, 1..b.ankle + 1, 1..1 + b.leg, 1.0),
                    Block::new(x..x + b.leg / 2 + long, 0..b.ankle - 1, 1..1 + b.leg, 1.0).tip(1.0),
                    Block::new(x..x + b.leg / 2 + long, 0..2, 1..1 + b.leg, 1.0),
                ]
            }
            _ => vec![],
        }
    }

    fn arm_x(&self) -> Range<i32> {
        let d = self.arm;
        -d / 2..d - d / 2
    }

    fn leg_x(&self) -> Range<i32> {
        let d = self.leg + 1;
        -d / 2..d - d / 2
    }

    /// How long a hand is.
    fn hand(&self) -> i32 {
        self.wrist * 10 / 56 + 1
    }

    fn joint(&self, limb: usize) -> Vec3 {
        let b = self;
        let arm = b.chest as f32 + b.arm as f32 * 0.5;
        let ax = (b.arm_x().start + b.arm_x().end) as f32 * 0.5;
        let leg = 1.0 + b.leg as f32 * 0.5;
        let at = |x: f32, y: i32, z: f32| Vec3::new(x, y as f32, z);
        match limb {
            HIPS => at(0.0, b.crotch + 1, 0.0),
            SPINE => at(0.0, b.waist, 0.0),
            CHEST => at(0.0, b.ribs, 0.0),
            NECK => at(0.0, b.top, 0.0),
            HEAD => at(0.0, b.chin + 1, 0.0),
            // Nearer to the trunk than its middle: it stays on when raised.
            ARM => at(ax, b.top - 4, arm - 0.5),
            ELBOW => at(ax, b.elbow, arm),
            HAND => at(ax, b.wrist, arm),
            LEG => at(0.5, b.crotch, leg),
            KNEE => at(0.5, b.knee, leg),
            _ => at(0.5, b.ankle, leg),
        }
    }
}

fn paint(rgb: Vec3) -> Paint {
    Paint {
        rgb,
        rough: 0.8,
        ..Paint::default()
    }
}

/// The darker tone of a colour, for lines and hems.
fn darker(p: Paint) -> Paint {
    // A black needs a lighter line.
    let dim = p.rgb.max_element() < 0.22;
    Paint {
        rgb: if dim { p.rgb + 0.10 } else { p.rgb * 0.72 },
        ..p
    }
}

fn lighter(p: Paint, by: f32) -> Paint {
    Paint {
        rgb: p.rgb.lerp(Vec3::ONE, by),
        ..p
    }
}

fn rgb(s: &str) -> Vec3 {
    hex(s).unwrap_or(Vec3::splat(0.6))
}

fn stuff(w: &Wear, colour: &str) -> Paint {
    let (rough, metal) = match w.stuff() {
        Stuff::Cloth => (0.85, 0.0),
        Stuff::Silk => (0.4, 0.0),
        Stuff::Leather => (0.55, 0.0),
        Stuff::Metal => (0.35, 0.8),
    };
    Paint {
        rgb: rgb(colour),
        rough: w.rough.unwrap_or(rough),
        metal: w.metal.unwrap_or(metal),
        ..Paint::default()
    }
}

/// Metres on a real person as cells of the figure, at least one.
fn cells(m: f32) -> i32 {
    ((m / CELL).round() as i32).max(1)
}

/// A figure being drawn: the trunk and the right side; the left is mirrored
/// as it goes.
struct Pen {
    b: Build,
    cells: Vec<Cells>,
    /// How many cells of clothes there are on each limb.
    thick: [i32; 11],
}

impl Pen {
    /// Fills cells of a limb where `f` gives a colour. A right limb's are
    /// filled on the left too.
    fn fill(&mut self, limb: usize, blocks: &[Block], mut f: impl FnMut(IVec3) -> Option<Paint>) {
        for b in blocks {
            for c in b.cells() {
                if let Some(p) = f(c) {
                    self.set(limb, c, p);
                }
            }
        }
    }

    fn set(&mut self, limb: usize, c: IVec3, p: Paint) {
        self.cells[limb].insert(c, p);
        if limb >= ARM {
            self.cells[limb + LEFT].insert(IVec3::new(c.x, c.y, -1 - c.z), p);
        }
    }

    /// Both sides of something on the head or the trunk.
    fn both(&mut self, limb: usize, blocks: &[Block], mut f: impl FnMut(IVec3) -> Option<Paint>) {
        for b in blocks {
            for c in b.cells() {
                if let Some(p) = f(c) {
                    self.cells[limb].insert(c, p);
                    self.cells[limb].insert(IVec3::new(c.x, c.y, -1 - c.z), p);
                }
            }
        }
    }

    /// A limb's body with `grow` cells of cloth on it.
    fn worn(&self, limb: usize, grow: i32) -> Vec<Block> {
        self.b.body(limb).into_iter().map(|b| b.grow(grow as f32)).collect()
    }

    /// The surface in front at this height and side, outermost.
    fn front(&self, limb: usize, y: i32, z: i32) -> Option<i32> {
        (-16..24).rev().find(|x| self.cells[limb].contains_key(&IVec3::new(*x, y, z)))
    }

    /// Colours the cell in front.
    fn dot(&mut self, limb: usize, y: i32, z: i32, p: Paint) {
        if let Some(x) = self.front(limb, y, z) {
            self.cells[limb].insert(IVec3::new(x, y, z), p);
        }
    }

    /// The trunk's limb at a height.
    fn trunk(&self, y: i32) -> usize {
        if y < self.b.waist {
            HIPS
        } else if y < self.b.ribs {
            SPINE
        } else {
            CHEST
        }
    }
}

/// The colour of printed cloth at a cell. `round`: how far round it is.
fn printed(p: Option<&Print>, base: Paint, c: IVec3, round: i32) -> Paint {
    let Some(p) = p else { return base };
    let every = cells(p.every * 1.6).max(2);
    let wide = ((every as f32 * p.amount).round() as i32).clamp(1, every - 1);
    let other = Paint {
        rgb: rgb(&p.colour),
        ..base
    };
    let on = |x: i32| x.rem_euclid(every) < wide;
    match p.pattern {
        Pattern::Stripes => {
            if on(if p.up { round } else { c.y }) {
                other
            } else {
                base
            }
        }
        Pattern::Chevron => {
            let every = every.max(4);
            let zig = (round.rem_euclid(8) - 4).abs();
            if (c.y + zig).rem_euclid(every) < wide { other } else { base }
        }
        Pattern::Check => match (on(c.y), on(round)) {
            (true, true) => other,
            (false, false) => base,
            _ => Paint {
                rgb: (base.rgb + other.rgb) * 0.5,
                ..base
            },
        },
        Pattern::Spots | Pattern::Flowers => {
            let every = every.max(4);
            let row = c.y.div_euclid(every);
            let (u, v) = ((round + row * (every / 2)).rem_euclid(every), c.y.rem_euclid(every));
            let flower = p.pattern == Pattern::Flowers;
            if u < 2 && v < 2 && !flower {
                other
            } else if flower && (u == 1 && v < 3 || v == 1 && u < 3) {
                if u == 1 && v == 1 { lighter(other, 0.7) } else { other }
            } else {
                base
            }
        }
        Pattern::Camo => {
            let mut out = base;
            for (i, col) in std::iter::once(&p.colour).chain(&p.more).enumerate() {
                let at = Vec3::new(round as f32, c.y as f32 * 1.4, 7.7 * i as f32) / 3.6;
                if super::paint::noise(at, 31 + i as u32 * 7) > 0.60 {
                    out.rgb = rgb(col);
                }
            }
            out
        }
    }
}

/// How far round a limb a cell is, in cells: across in front and behind,
/// along at the sides.
fn round(c: IVec3, half: i32) -> i32 {
    if (c.z >= half - 3 || c.z < -half + 3) && c.x.abs() < 4 {
        c.x + half
    } else {
        c.z
    }
}

/// The figure of a person whose body is `who`.
pub fn draw(p: &Person, who: &voxel_human::Person) -> Figure {
    let b = Build::new(who);
    let mut pen = Pen {
        cells: vec![Cells::new(); LIMBS.len()],
        thick: [0; 11],
        b: b.clone(),
    };
    let skin = paint(rgb(&p.skin));
    for limb in 0..=FOOT {
        let body = b.body(limb);
        pen.fill(limb, &body, |_| Some(skin));
    }
    face(&mut pen, p, who, skin);
    let covered = p.wear.iter().any(|w| matches!(w.kind, Kind::Helmet | Kind::Hood));
    hair(&mut pen, p, covered, who.open > 0.25);
    for w in &p.wear {
        put_on(&mut pen, w, skin);
    }
    let mut out = finish(pen);
    out.shod = p.wear.iter().any(|w| w.kind.shoe());
    out
}

fn face(pen: &mut Pen, p: &Person, who: &voxel_human::Person, skin: Paint) {
    let y0 = pen.b.chin;
    let soft = pen.b.soft;
    let dark = paint(Vec3::new(0.10, 0.08, 0.10));
    let white = paint(Vec3::splat(0.97));
    let iris = paint(rgb(&p.eyes));
    let deep = Paint {
        rgb: iris.rgb * 0.45,
        ..iris
    };
    let hair = paint(rgb(&p.hair_colour));
    let brow = p.brow_colour.as_ref().map_or(
        Paint {
            rgb: hair.rgb * 0.85,
            ..hair
        },
        |c| paint(rgb(c)),
    );
    // Ears.
    let side = pen.b.head.z / 2;
    pen.both(HEAD, &[Block::new(-1..2, y0 + 7..y0 + 11, side..side + 1, 0.0)], |c| {
        Some(if c.x == 0 && (y0 + 8..y0 + 10).contains(&c.y) {
            darker(skin)
        } else {
            skin
        })
    });
    let two = |pen: &mut Pen, y: i32, z: i32, c: Paint| {
        pen.dot(HEAD, y0 + y, z, c);
        pen.dot(HEAD, y0 + y, -1 - z, c);
    };
    // Eyes: from the nose outward, from below up. They stand open: a lid on
    // the eye's edge would look sleepy.
    let painted = soft || p.lashes.unwrap_or(0.0) > 0.5 || p.liner > 0.3;
    for z in 2..6 {
        for y in 7..10 {
            let c = match (z, y) {
                (2 | 5, _) => white,
                (4, 9) => white,
                (_, 7) => iris,
                (_, 8) => deep,
                _ => dark,
            };
            two(pen, y, z, c);
        }
    }
    if painted {
        (2..7).for_each(|z| two(pen, 10, z, dark));
        two(pen, 9, 6, dark);
    }
    if let Some(c) = &p.shadow {
        (2..6).for_each(|z| two(pen, 11, z, paint(rgb(c))));
    }
    // Brows: slanted by the mood.
    let mood = who.smile;
    let high = 11 + painted as i32;
    if p.brows > 0.05 {
        for z in if painted { 3..6 } else { 2..6 } {
            let up = if mood < -0.15 {
                (z >= 4) as i32
            } else if mood > 0.4 {
                (z == 3 || z == 4) as i32
            } else {
                0
            };
            two(pen, high + up, z, brow);
            if p.brows > 0.75 && !soft {
                two(pen, high + 1 + up, z, brow);
            }
        }
    }
    // Cheeks.
    let pink = Paint {
        rgb: skin.rgb.lerp(Vec3::new(0.93, 0.35, 0.35), 0.22 + 0.4 * p.blush),
        ..skin
    };
    if soft || p.blush > 0.0 {
        (5..7).for_each(|z| two(pen, 5, z, pink));
    }
    if p.freckles > 0.2 {
        two(pen, 6, 3, darker(skin));
        two(pen, 6, 5, darker(skin));
        two(pen, 5, 4, darker(skin));
    }
    if p.stubble > 0.15 {
        let c = Paint {
            rgb: skin.rgb.lerp(hair.rgb, 0.18 + 0.2 * p.stubble),
            ..skin
        };
        for y in 0..6 {
            for z in 0..9 {
                if y < 5 || z > 5 {
                    two(pen, y, z, c);
                }
            }
        }
    }
    // Mouth.
    let lip = p.lips.as_ref().map_or(
        Paint {
            rgb: skin.rgb * Vec3::new(0.62, 0.42, 0.42),
            ..skin
        },
        |c| paint(rgb(c)),
    );
    if who.open > 0.25 {
        for z in 0..3 {
            two(pen, 4, z, if z < 2 { white } else { dark });
            if z < 2 {
                two(pen, 3, z, dark);
            }
        }
    } else {
        for z in 0..if soft { 2 } else { 3 } {
            two(pen, 3, z, lip);
        }
        let z = if soft { 2 } else { 3 };
        if mood > 0.1 {
            two(pen, 4, z, lip);
        } else if mood < -0.15 {
            two(pen, 2, z, lip);
        }
    }
    // Nose.
    let nose = pen.front(HEAD, y0 + 6, 0).unwrap_or(8) + 1;
    let high = if soft { 1 } else { 2 };
    pen.both(HEAD, &[Block::new(nose..nose + 1, y0 + 5..y0 + 5 + high, 0..1, 0.0)], |_| {
        Some(Paint {
            rgb: skin.rgb.lerp(pink.rgb, 0.3) * 0.96,
            ..skin
        })
    });
}

fn hair(pen: &mut Pen, p: &Person, covered: bool, open: bool) {
    let y0 = pen.b.chin;
    let base = paint(rgb(&p.hair_colour));
    let low = darker(base);
    let skull = pen.b.body(HEAD)[0];
    let (hz, hy) = (pen.b.head.z / 2, pen.b.head.y);
    let front = pen.b.head.x / 2 + 1;
    let back = front - pen.b.head.x;
    beard(pen, p, open);
    let style = p.hair;
    if style == Hair::None || covered {
        return;
    }
    let shell = |side: f32, up: f32| {
        let mut b = skull.grow(side);
        b.hi.y += up;
        b.tip += 0.5;
        b
    };
    // Above the brows when it hangs over the forehead.
    let fringe = if p.fringe > 0.6 {
        11
    } else if p.fringe > 0.2 {
        12
    } else {
        15
    };
    let part = (p.parting * 4.0).round() as i32;
    // Where hair starts on the head at rest: by side and from front to back.
    let line = move |c: IVec3, side: i32, behind: i32| {
        let y = c.y - y0;
        let z = if c.z < 0 { -1 - c.z } else { c.z };
        if c.x >= front - 3 && z < hz - 2 {
            // Locks of uneven length.
            let lock = [0, 0, 1, 0, 1, 1, 0, 1, 0][(c.z + part).rem_euclid(9) as usize];
            y >= fringe + if fringe < 15 { lock } else { (z < 5) as i32 }
        } else if c.x >= 0 {
            y >= if c.x >= front - 3 { side.max(11) } else { side }
        } else {
            y >= behind
        }
    };
    let strand = move |c: IVec3| {
        let y = c.y - y0;
        // A few darker locks near the lower edge.
        let u = if c.x <= back { c.z } else { c.x * 2 + 1 };
        if u.rem_euclid(4) == 0 && y < 14 { low } else { base }
    };
    let cap = |pen: &mut Pen, side: f32, up: f32, by: i32, behind: i32| {
        pen.fill(HEAD, &[shell(side, up)], |c| {
            (!skull.has(c) && line(c, by, behind)).then(|| strand(c))
        });
    };
    let long = p.hair_length.unwrap_or(style.length());
    let hang = cells(long * 0.9);
    match style {
        Hair::None => {}
        Hair::Crop => cap(pen, 1.0, 2.0, 11, 6),
        Hair::Swept => {
            cap(pen, 1.0, 2.0, 11, 4);
            // Higher in front, falling back.
            pen.fill(
                HEAD,
                &[Block::new(back + 2..front + 1, y0 + hy + 1..y0 + hy + 4, -hz + 2..hz - 2, 2.0).tip(1.0)],
                |c| (c.y - y0 - hy <= 1 + (c.x - back) / 5).then_some(if c.z.rem_euclid(5) == 2 { low } else { base }),
            );
        }
        Hair::Bob => {
            cap(pen, 1.0, 2.0, 0, 0);
            pen.fill(
                HEAD,
                &[Block::new(back - 1..front - 3, y0 - 1..y0 + 13, -hz - 2..hz + 2, 2.0)],
                |c| (!skull.has(c) && (c.x < front - 5 || c.y > y0)).then(|| strand(c)),
            );
        }
        Hair::Long => {
            cap(pen, 1.0, 2.0, 0, 0);
            pen.fill(HEAD, &[Block::new(back - 2..front - 5, y0..y0 + 13, -hz - 2..hz + 2, 2.0)], |c| {
                (!skull.has(c)).then(|| strand(c))
            });
            let end = y0 - hang + 6;
            pen.fill(HEAD, &[Block::new(back - 2..back + 1, end..y0 + 3, -hz..hz, 1.0)], |c| {
                (c.y >= end + [0, 1, 1, 0, 2, 1][c.z.rem_euclid(6) as usize]).then(|| strand(c))
            });
        }
        Hair::Ponytail => {
            cap(pen, 1.0, 1.0, 10, 5);
            let top = y0 + hy - 1;
            pen.fill(HEAD, &[Block::new(back - 3..back, top - 3..top, -2..2, 0.0)], |c| {
                Some(if c.x == back - 2 { low } else { base })
            });
            pen.fill(
                HEAD,
                &[Block::new(back - 5..back - 1, top - hang.max(6)..top + 1, -3..3, 1.0).tip(1.0)],
                |c| Some(strand(c)),
            );
        }
        Hair::Bun => {
            cap(pen, 1.0, 1.0, 10, 5);
            pen.fill(
                HEAD,
                &[Block::new(back - 4..back + 2, y0 + hy - 3..y0 + hy + 4, -4..4, 2.0).tip(2.0)],
                |c| Some(if c.x == back + 1 { low } else { base }),
            );
        }
        Hair::Topknot => {
            cap(pen, 1.0, 1.0, 11, 6);
            let y = y0 + hy + 1;
            pen.fill(HEAD, &[Block::new(-4..0, y..y + 6, -3..3, 2.0)], |c| {
                Some(if c.y == y + 1 { low } else { base })
            });
        }
        Hair::Curly => {
            let curl = |c: IVec3| super::paint::noise(c.as_vec3() / 2.2, 5);
            pen.fill(HEAD, &[shell(3.0, 4.0)], |c| {
                let q = shell(2.0, 3.0);
                (!skull.has(c) && line(c, 5, 1) && (q.has(c) || curl(c) > 0.5) && c.x < front + 2)
                    .then(|| if curl(c + IVec3::splat(9)) > 0.62 { low } else { base })
            });
        }
        Hair::Afro => {
            cap(pen, 1.0, 1.0, 6, 1);
            let mid = Vec3::new(-0.5, y0 as f32 + hy as f32 * 0.68, 0.0);
            let r = Vec3::new(12.0, 11.0, 13.5);
            pen.fill(HEAD, &[skull.grow_all(8.0)], |c| {
                let d = ((c.as_vec3() + 0.5 - mid) / r).length();
                (d < 1.0 && !skull.has(c) && line(c, 6, 1) && (c.x < front || c.y - y0 >= 15)).then_some(base)
            });
        }
        Hair::Braids => {
            cap(pen, 1.0, 1.0, 7, 4);
            let y = y0 + 5;
            pen.both(HEAD, &[Block::new(-4..0, y - hang.max(8)..y, hz + 1..hz + 5, 1.0)], |c| {
                let k = (y - 1 - c.y).rem_euclid(3);
                let last = c.y < y - hang.max(8) + 3;
                if last && k == 0 {
                    return Some(paint(Vec3::new(0.80, 0.22, 0.25)));
                }
                Some(if k == 2 { low } else { base })
            });
        }
        Hair::Dreads => {
            cap(pen, 1.0, 2.0, 5, 0);
            let y = y0 + 13;
            pen.fill(
                HEAD,
                &[Block::new(back - 2..front - 4, y - hang.max(8)..y, -hz - 2..hz + 2, 2.0)],
                |c| {
                    let side = c.z < -hz || c.z >= hz;
                    let u = if side { c.x } else { c.z };
                    let len = hang.max(8) - (u.div_euclid(3)).rem_euclid(3);
                    (!skull.has(c) && (side || c.x < back) && u.rem_euclid(3) != 0 && c.y >= y - len).then_some(base)
                },
            );
        }
    }
}

fn beard(pen: &mut Pen, p: &Person, open: bool) {
    let y0 = pen.b.chin;
    let base = paint(rgb(p.beard_colour.as_ref().unwrap_or(&p.hair_colour)));
    let skull = pen.b.body(HEAD)[0];
    let front = pen.b.head.x / 2 + 1;
    let long = p.beard_length.map_or(1, |l| cells(l * 0.9)).clamp(1, 24);
    let moustache = |pen: &mut Pen| {
        pen.both(HEAD, &[Block::new(front..front + 1, y0 + 4..y0 + 5, 0..4, 0.0)], |_| Some(base));
        pen.both(HEAD, &[Block::new(front..front + 1, y0 + 3..y0 + 4, 3..4, 0.0)], |_| Some(base));
    };
    match p.beard {
        Beard::None => {}
        Beard::Moustache => moustache(pen),
        Beard::Goatee => {
            moustache(pen);
            pen.both(HEAD, &[Block::new(front - 3..front + 1, y0 - long..y0 + 2, 0..3, 0.0)], |c| {
                (!skull.has(c)).then_some(base)
            });
        }
        Beard::Full => {
            let mut b = skull.grow(1.0);
            b.lo.y -= long as f32;
            b.tip = 2.0;
            pen.fill(HEAD, &[b], |c| {
                let (y, z) = (c.y - y0, if c.z < 0 { -1 - c.z } else { c.z });
                let mouth = z < 3 && (y == 3 || y == 4 && open);
                let on = y < 5 && c.x >= 2 || y < 10 && (2..6).contains(&c.x) && z >= 8;
                // Narrower as it goes down.
                let ends = y >= 0 || z < 8 + y * 6 / long.max(3) && c.x > 2 - y;
                (on && !mouth && ends && !skull.has(c)).then_some(if (c.z + 20) % 4 == 0 && y < 1 { darker(base) } else { base })
            });
        }
    }
}

/// What part of a leg or an arm a garment covers, down to a height.
struct Reach {
    /// The lowest row it covers.
    end: i32,
    grow: i32,
}

fn put_on(pen: &mut Pen, w: &Wear, skin: Paint) {
    let b = pen.b.clone();
    let base = stuff(w, &w.colour);
    let line = darker(base);
    let trim = w.trim.as_ref().map(|c| stuff(w, c));
    let print = w.print.as_ref();
    let hem = trim.unwrap_or(line);
    let grow = match w.kind {
        Kind::Jacket | Kind::Coat | Kind::Vest => 1,
        _ if w.loose.is_some_and(|l| l > 0.032) => 1,
        _ => 0,
    };
    // Over what is there already.
    let over = |pen: &Pen, limbs: &[usize], own: i32| limbs.iter().map(|l| pen.thick[*l]).max().unwrap_or(0).max(own);
    match w.kind {
        Kind::Top | Kind::Jacket | Kind::Coat | Kind::Jumpsuit | Kind::Dress => {
            let g = if grow > 0 {
                over(pen, &[SPINE, CHEST], grow)
            } else {
                over(pen, &[SPINE, CHEST], 0)
            };
            let end = match w.kind {
                Kind::Jumpsuit => b.crotch,
                Kind::Dress => b.crotch,
                _ => b.belt() - ((w.low() - 0.05) / 0.86 * b.crotch as f32).round() as i32,
            };
            trunk(pen, w, end.max(b.crotch), g, base, hem);
            if end < b.crotch {
                skirt(pen, w, end, g, 2, base, hem, w.front() == Front::Open);
            }
            sleeves(pen, w, g, base, hem);
            if w.kind == Kind::Jumpsuit {
                legs(pen, w, g, base, hem);
            }
            if w.kind == Kind::Dress {
                let end = (w.ends.unwrap_or(0.5) * b.crotch as f32).round() as i32;
                skirt(pen, w, end, g, 2 + cells(w.flare.unwrap_or(0.1) * 0.7), base, hem, false);
            }
            neck(pen, w, g, base, trim, skin);
        }
        Kind::Trousers | Kind::Overalls => {
            let g = over(pen, &[HIPS, LEG], grow);
            let body = pen.worn(HIPS, g);
            let top = b.belt() + if w.kind == Kind::Overalls { 3 } else { 1 };
            pen.fill(HIPS, &body, |c| (c.y < top).then(|| printed(print, base, c, round(c, b.hips))));
            legs(pen, w, g, base, hem);
            pen.thick[HIPS] = g;
            if w.kind == Kind::Overalls {
                let g = pen.thick[CHEST].max(g);
                for limb in [HIPS, SPINE, CHEST] {
                    let body = pen.worn(limb, g);
                    let bib = b.ribs + (b.top - b.ribs) / 2;
                    pen.fill(limb, &body, |c| {
                        let z = if c.z < 0 { -1 - c.z } else { c.z };
                        let front = c.x >= b.front - 1;
                        let strap = (3..5).contains(&z);
                        let on = c.y < top || front && c.y < bib && z < 5 || strap && c.y >= bib || strap && c.x < b.back + 1;
                        (on).then_some(if front && c.y == bib - 1 && strap { hem_button(w) } else { base })
                    });
                }
            }
        }
        Kind::Belt => {
            let y = b.belt() - 1;
            let g = (pen.thick[HIPS].max(pen.thick[SPINE]) + 1).min(2);
            let tall = cells(w.low.unwrap_or(0.05)).clamp(3, 8);
            let blocks = [Block::new(b.back..b.front + b.paunch / 2, y..y + tall, -b.hips..b.hips, 2.0).grow(g as f32)];
            pen.fill(HIPS, &blocks, |_| Some(base));
            let buckle = trim.unwrap_or(Paint {
                rgb: Vec3::new(0.93, 0.76, 0.33),
                rough: 0.4,
                metal: 0.6,
                ..base
            });
            for dy in 0..2 {
                for z in -2..2 {
                    pen.dot(HIPS, y + (tall - 2) / 2 + dy, z, buckle);
                }
            }
            for k in 0..w.pouches.min(6) as i32 {
                let z = b.hips - 3 - (k / 2) * 4;
                let x = b.front + b.paunch / 2 + g;
                let at = if k % 2 == 0 { z } else { -z - 3 };
                pen.fill(HIPS, &[Block::new(x - 1..x + 2, y - 3..y + 1, at..at + 3, 0.0)], |c| {
                    Some(if c.y == y { line } else { base })
                });
            }
        }
        Kind::Socks => {
            let end = ((w.legs.unwrap_or(0.22)) * b.crotch as f32 * 1.1).round() as i32;
            let (foot, knee) = (pen.worn(FOOT, 0), pen.worn(KNEE, pen.thick[KNEE]));
            pen.fill(FOOT, &foot, |_| Some(base));
            pen.fill(KNEE, &knee, |c| (c.y < end).then_some(if c.y == end - 1 { hem } else { base }));
        }
        k if k.shoe() => shoes(pen, w, base, trim, skin),
        Kind::Skirt => {
            let end = match (w.ends, &w.hang) {
                (Some(e), _) => (e * b.crotch as f32).round() as i32,
                (_, Some(h)) => b.belt() - (h.length / 0.92 * (b.crotch as f32 + 2.0)).round() as i32,
                _ => b.knee,
            };
            let g = over(pen, &[HIPS], 0);
            let body = pen.worn(HIPS, g);
            pen.fill(HIPS, &body, |c| {
                (c.y <= b.belt()).then(|| printed(print, base, c, round(c, b.hips)))
            });
            let wide = w.flare.map_or(3, |f| 2 + cells(f * 0.7));
            skirt(pen, w, end.max(1), g, wide, base, hem, false);
        }
        Kind::Sleeves => {
            // They hang behind the forearm.
            let g = 1;
            let body = pen.worn(ELBOW, g);
            pen.fill(ELBOW, &body, |c| Some(printed(print, base, c, c.z)));
            let a = b.arm;
            let bag = [Block::new(-13..4, b.wrist..b.elbow - 3, b.chest - 1..b.chest + a + 1, 1.0)];
            pen.fill(ELBOW, &bag, |c| {
                (c.x > -14 + (c.y - b.wrist) / 2).then(|| if c.y == b.wrist { hem } else { printed(print, base, c, c.z) })
            });
        }
        Kind::Plate => plate(pen, w, base, trim),
        Kind::Gloves => {
            let hand = pen.worn(HAND, 0);
            pen.fill(HAND, &hand, |_| Some(base));
            let g = (pen.thick[ELBOW] + 1).min(2);
            let up = b.wrist + cells(w.cuffs()).max(5);
            let cuff = pen.worn(ELBOW, g);
            pen.fill(ELBOW, &cuff, |c| (c.y < up).then_some(if c.y == up - 1 { line } else { base }));
        }
        Kind::Helmet => helmet(pen, w, base, trim),
        Kind::Hood => {
            let skull = b.body(HEAD)[0];
            let mut s = skull.grow(2.0);
            s.hi.y += 2.0;
            let front = b.head.x / 2 + 1;
            pen.fill(HEAD, &[s], |c| {
                let z = if c.z < 0 { -1 - c.z } else { c.z };
                let open = c.x >= front - 3 && z < 8 && c.y < b.chin + 15;
                (!skull.has(c) && !open).then_some(if c.x >= front - 1 { line } else { base })
            });
            let g = pen.thick[CHEST] + 1;
            pen.fill(
                CHEST,
                &[Block::new(b.back - g..b.front + g, b.top - 3..b.top + 1, -b.chest..b.chest, 3.0).tip(1.0)],
                |_| Some(base),
            );
        }
        Kind::Vest => {
            let g = over(pen, &[SPINE, CHEST], 0) + 1;
            trunk(pen, w, b.belt() + 1, g, base, line);
            neck(pen, w, g, base, trim, skin);
            let x = b.front + b.paunch + g;
            for k in 0..w.pouches.min(6) as i32 {
                let (row, col) = (k / 3, k % 3 - 1);
                let y = b.waist + 1 + row * 8;
                let limb = pen.trunk(y);
                pen.fill(limb, &[Block::new(x - 2..x + 3, y..y + 7, col * 7 - 3..col * 7 + 3, 0.0)], |c| {
                    Some(if c.y >= y + 5 { line } else { base })
                });
            }
        }
        Kind::Backpack => {
            let s = w.size.unwrap_or(1.0);
            let (d, h, z) = ((10.0 * s) as i32, (26.0 * s) as i32, (9.0 * s) as i32);
            let x = b.back - pen.thick[CHEST];
            let y = b.top - 1;
            pen.fill(CHEST, &[Block::new(x - d..x, y - h..y, -z..z, 1.0).tip(1.0)], |c| {
                Some(if c.y == y - 8 { line } else { base })
            });
            pen.fill(CHEST, &[Block::new(x - d - 3..x - d, y - h + 2..y - 12, -z + 2..z - 2, 0.0)], |c| {
                Some(if c.y == y - 14 { line } else { base })
            });
            let g = pen.thick[CHEST] + 1;
            for limb in [SPINE, CHEST] {
                let body = pen.worn(limb, g);
                pen.fill(limb, &body, |c| {
                    let z = if c.z < 0 { -1 - c.z } else { c.z };
                    ((3..5).contains(&z) && c.x >= b.front && c.y > b.waist + 2).then_some(trim.unwrap_or(line))
                });
            }
            if let Some(r) = &w.roll {
                let c0 = paint(rgb(r));
                pen.fill(CHEST, &[Block::new(x - 8..x, y..y + 7, -z - 1..z + 1, 0.0).tip(1.0)], |c| {
                    Some(if c.z == -5 || c.z == 4 { line } else { c0 })
                });
            }
        }
        Kind::Cape => {
            let end = (w.ends.unwrap_or(0.3) * b.crotch as f32).round() as i32;
            let g = pen.thick[CHEST] + 1;
            let x = b.back - g;
            let rows = (b.top - end).max(1);
            pen.fill(
                CHEST,
                &[Block::new(x - 14..x + 1, end..b.top + 1, -b.chest - 9..b.chest + 9, 0.0)],
                |c| {
                    let down = b.top - c.y;
                    let out = x - down * 9 / rows;
                    let half = b.chest + 2 + down * 7 / rows;
                    let fold = (down > 6 && c.z.rem_euclid(6) < 2) as i32;
                    (c.x <= out + fold && c.x > out - 2 + fold && c.z >= -half && c.z < half)
                        .then(|| if c.y == end { hem } else { printed(print, base, c, c.z) })
                },
            );
            // Round the shoulders, closed in front.
            pen.fill(
                CHEST,
                &[Block::new(b.back - g..b.front + g, b.top - 2..b.top + 1, -b.chest..b.chest, 3.0)],
                |c| (c.y >= b.top - 1 || c.x < b.front - 1).then_some(base),
            );
            let gold = w.buttons.as_ref().map_or(paint(Vec3::new(0.93, 0.76, 0.33)), |c| paint(rgb(c)));
            for z in -1..1 {
                pen.dot(CHEST, b.top - 1, z, gold);
            }
        }
        _ => {}
    }
}

fn hem_button(w: &Wear) -> Paint {
    w.buttons.as_ref().map_or(paint(Vec3::new(0.93, 0.80, 0.45)), |c| paint(rgb(c)))
}

/// The trunk of a top down to a row.
fn trunk(pen: &mut Pen, w: &Wear, end: i32, g: i32, base: Paint, hem: Paint) {
    let b = pen.b.clone();
    let open = w.front() == Front::Open;
    let gap = w.gap.map_or(2, |g| cells(g / 2.0).clamp(1, 5));
    let seam = w.seams.as_ref().map(|c| paint(rgb(c)));
    let panel = w.panels.as_ref().map(|c| paint(rgb(c)));
    for limb in [HIPS, SPINE, CHEST] {
        let body = pen.worn(limb, g);
        let half = [b.hips, b.belly, b.chest][limb];
        pen.fill(limb, &body, |c| {
            let z = if c.z < 0 { -1 - c.z } else { c.z };
            let front = c.x >= b.front - 1;
            if c.y < end || open && front && z < gap {
                return None;
            }
            // Loose cloth has its end on show; tight cloth ends at a line
            // by its colour alone.
            let edge = c.y == end && (g > 0 || w.trim.is_some()) || open && front && z == gap;
            Some(if edge {
                hem
            } else if let Some(p) = panel.filter(|_| z >= half - 2) {
                p
            } else if let Some(s) = seam.filter(|_| z == half - 3) {
                s
            } else {
                printed(w.print.as_ref(), base, c, round(c, half))
            })
        });
        pen.thick[limb] = g;
    }
    let button = w.buttons.as_ref().map_or(lighter(base, 0.75), |c| paint(rgb(c)));
    for y in end + 1..b.top - 1 {
        let limb = pen.trunk(y);
        match w.front() {
            Front::Buttons if (y - end) % 6 == 3 => pen.dot(limb, y, 0, button),
            Front::Zip => pen.dot(limb, y, 0, button),
            _ => {}
        }
    }
    let line = darker(base);
    let mut pocket = |y: i32, z: i32| {
        for dz in 0..4 {
            for z in [z + dz, -1 - z - dz] {
                let limb = pen.trunk(y);
                pen.dot(limb, y, z, line);
            }
        }
    };
    if w.pockets >= 1 && w.kind.top() {
        pocket(b.ribs + 9, 3);
    }
    if w.pockets >= 4 && w.kind.top() {
        pocket(b.belt() + 3, 3);
    }
}

fn sleeves(pen: &mut Pen, w: &Wear, g: i32, base: Paint, hem: Paint) {
    let b = pen.b.clone();
    if w.arms <= 0.02 {
        return;
    }
    let end = b.top - ((b.top - b.wrist) as f32 * w.arms.min(1.0)).round() as i32;
    let reach = Reach { end, grow: g };
    let wide = w.cut.is_some_and(|c| c > 1.1);
    for limb in [ARM, ELBOW] {
        let flare = (wide && limb == ELBOW) as i32;
        let body = pen.worn(limb, reach.grow + flare);
        // The top of a shoulder goes with the trunk.
        pen.fill(limb, &body, |c| {
            (c.y >= reach.end).then(|| {
                let shown = g > 0 || w.trim.is_some() || w.arms < 0.9;
                if c.y == reach.end && shown || w.cuffs() > 0.0 && c.y < reach.end + 2 {
                    hem
                } else {
                    printed(w.print.as_ref(), base, c, c.x)
                }
            })
        });
        if end < if limb == ARM { b.top } else { b.elbow } {
            pen.thick[limb] = reach.grow + flare;
        }
    }
}

fn legs(pen: &mut Pen, w: &Wear, g: i32, base: Paint, hem: Paint) {
    let b = pen.b.clone();
    let share = w.legs.unwrap_or(0.97).clamp(0.0, 1.0);
    let end = if share > 0.9 {
        b.ankle - 1
    } else {
        (b.crotch as f32 * (1.0 - share)).round() as i32
    };
    let wide = w.cut.is_some_and(|c| c > 1.1);
    let panel = w.panels.as_ref().map(|c| paint(rgb(c)));
    for limb in [LEG, KNEE] {
        let flare = (wide && limb == KNEE) as i32;
        let body = pen.worn(limb, g + flare);
        pen.fill(limb, &body, |c| {
            // The inside stays where it is, or the legs run into each other.
            (c.y >= end && c.z >= 1).then(|| {
                if c.y == end.max(b.ankle) && (share < 0.9 || w.trim.is_some()) {
                    hem
                } else if let Some(p) = panel.filter(|_| c.z >= b.leg - 1) {
                    p
                } else {
                    printed(w.print.as_ref(), base, c, c.z)
                }
            })
        });
        if end < if limb == LEG { b.crotch } else { b.knee } {
            pen.thick[limb] = g + flare;
        }
    }
    if w.pockets >= 6 {
        let x = b.leg + g + 1;
        pen.fill(LEG, &[Block::new(-2..3, b.knee + 1..b.knee + 5, x..x + 1, 0.0)], |c| {
            Some(if c.y == b.knee + 4 { hem } else { base })
        });
    }
}

/// Cloth round both legs, stiff on the hips. The legs under it have its
/// colour, so that a knee that comes through is the cloth it pushes out.
#[allow(clippy::too_many_arguments)]
fn skirt(pen: &mut Pen, w: &Wear, end: i32, g: i32, wide: i32, base: Paint, hem: Paint, open: bool) {
    let b = pen.b.clone();
    let top = b.crotch + 1;
    let rows = (top - end).max(1);
    let folds = w.folds.unwrap_or(0) > 0 || w.hang.as_ref().is_some_and(|h| h.pleats > 0);
    let ragged = w.ragged.unwrap_or(0.0);
    for y in end..top {
        let out = g + 1 + (top - y) * (wide - 1) / rows;
        // Longer than wide going down: legs swing forward and back.
        let room = ((top - y) / 3).min(wide - 2).max(0);
        let ring = Block::new(b.back - room..b.front + room, y..y + 1, -b.hips..b.hips, 2.0).grow(out as f32);
        let inner = Block::new(b.back - room..b.front + room, y..y + 1, -b.hips..b.hips, 2.0).grow(out as f32 - 2.0);
        pen.fill(HIPS, &[ring], |c| {
            let u = round(c, b.hips + out);
            let z = if c.z < 0 { -1 - c.z } else { c.z };
            let solid = y >= top - 2;
            if inner.has(c) && !solid || open && c.x >= b.front && z < 2 {
                return None;
            }
            if ragged > 0.1 && y - end < [0, 2, 1, 3, 0, 1, 2][u.rem_euclid(7) as usize] {
                return None;
            }
            Some(if y == end {
                hem
            } else if folds && u.rem_euclid(4) == 0 && y < top - 2 {
                darker(base)
            } else {
                printed(w.print.as_ref(), base, c, u)
            })
        });
    }
    for limb in [LEG, KNEE] {
        let body = pen.worn(limb, pen.thick[limb]);
        pen.fill(limb, &body, |c| (c.y > end && c.z >= 1).then_some(base));
    }
}

fn neck(pen: &mut Pen, w: &Wear, g: i32, base: Paint, trim: Option<Paint>, skin: Paint) {
    let b = pen.b.clone();
    let line = darker(base);
    let band = trim.unwrap_or(line);
    let over = pen.thick[CHEST] > 0 && w.front() == Front::Open;
    let two = |pen: &mut Pen, y: i32, z: i32, c: Paint| {
        pen.dot(CHEST, y, z, c);
        pen.dot(CHEST, y, -1 - z, c);
    };
    match w.neck() {
        Neck::Round => {
            if w.trim.is_some() {
                for z in 0..5 {
                    two(pen, b.top - 1 - (z < 3) as i32, z, band);
                }
            }
            if !over {
                for z in 0..3 {
                    two(pen, b.top - 1, z, skin);
                }
            }
        }
        Neck::Vee => {
            for k in 0..4 {
                for z in 0..4 - k {
                    two(pen, b.top - 1 - k, z, skin);
                }
                two(pen, b.top - 1 - k, 4 - k, band);
            }
            two(pen, b.top - 5, 0, band);
        }
        Neck::Crossed => {
            // The left side over the right.
            for k in 0..(b.top - b.belt()) {
                let y = b.top - 1 - k;
                let limb = pen.trunk(y);
                let z = 4 - k * 2 / 3;
                for d in 0..2 {
                    pen.dot(limb, y, z + d, band);
                }
                if k < 6 {
                    for q in -5 + k..z {
                        pen.dot(limb, y, q, if q < -3 + k { band } else { skin });
                    }
                }
            }
        }
        Neck::High => {
            let block = [Block::new(-4..4, b.top - 1..b.chin + 1, -5..5, 1.5)];
            pen.fill(NECK, &block, |_| Some(band));
        }
        Neck::Collar => {
            for k in 0..3 {
                for z in 0..3 - k {
                    two(pen, b.top - 1 - k, z, skin);
                }
                for z in 3 - k..6 - k {
                    two(pen, b.top - 1 - k, z, trim.unwrap_or(lighter(base, 0.25)));
                }
            }
            pen.fill(NECK, &[Block::new(-4..2, b.top..b.top + 1, -5..5, 1.5)], |_| {
                Some(trim.unwrap_or(lighter(base, 0.25)))
            });
        }
        Neck::Lapels => {
            for k in 0..14 {
                let y = b.top - 1 - k;
                let limb = pen.trunk(y);
                let open = (5 - k / 3).max(0);
                for z in open..open + 4 - k / 5 {
                    pen.dot(limb, y, z, band);
                    pen.dot(limb, y, -1 - z, band);
                }
            }
            pen.fill(NECK, &[Block::new(-4..1, b.top..b.top + 1, -5..5, 1.5)], |_| Some(band));
        }
        Neck::Hood => {
            let x = b.back - g;
            pen.fill(
                CHEST,
                &[Block::new(x - 3..x + 2, b.top - 8..b.top + 2, -7..7, 1.0).tip(1.0)],
                |_| Some(line),
            );
            for z in 0..3 {
                two(pen, b.top - 1, z, skin);
            }
            for y in 1..5 {
                two(pen, b.top - 1 - y, 1, lighter(base, 0.7));
            }
        }
    }
}

fn shoes(pen: &mut Pen, w: &Wear, base: Paint, trim: Option<Paint>, skin: Paint) {
    let b = pen.b.clone();
    let foot = pen.worn(FOOT, 0);
    let sole = trim.unwrap_or(match w.kind {
        Kind::Trainers => paint(Vec3::splat(0.93)),
        _ => darker(base),
    });
    pen.fill(FOOT, &foot, |c| {
        Some(match w.kind {
            Kind::Sandals => {
                if c.y == 0 {
                    sole
                } else if (4..6).contains(&c.x) || c.x < b.leg_x().start + 2 && c.y == 4 || c.y == 5 {
                    base
                } else {
                    skin
                }
            }
            Kind::Flats | Kind::Heels => {
                if c.y == 0 {
                    sole
                } else if c.y == 1 || c.y == 2 && !(-2..6).contains(&c.x) {
                    base
                } else {
                    return None;
                }
            }
            Kind::Trainers if c.y <= 1 => sole,
            Kind::Trainers if c.y >= 3 && c.x > b.leg_x().end && c.x % 2 == 0 => lighter(base, 0.75),
            _ if c.y == 0 => sole,
            _ => base,
        })
    });
    if w.kind == Kind::Boots {
        let end = (w.legs.unwrap_or(0.27) * b.crotch as f32 * 1.45).round() as i32;
        let g = (pen.thick[KNEE] + 1).min(2);
        let body = pen.worn(KNEE, g);
        pen.fill(KNEE, &body, |c| {
            (c.y < end && c.z >= 1).then_some(if c.y >= end - 3 {
                trim.unwrap_or(lighter(base, 0.12))
            } else {
                base
            })
        });
        pen.thick[KNEE] = g;
    }
}

fn plate(pen: &mut Pen, w: &Wear, base: Paint, trim: Option<Paint>) {
    let b = pen.b.clone();
    let edge = trim.unwrap_or(darker(base));
    match w.on.unwrap_or(Place::Chest) {
        Place::Chest => {
            let g = (pen.thick[CHEST] + 1).min(2);
            for limb in [SPINE, CHEST] {
                let body = pen.worn(limb, g);
                pen.fill(limb, &body, |c| {
                    let z = if c.z < 0 { -1 - c.z } else { c.z };
                    let front = c.x >= b.front - 1;
                    let neck = c.y >= b.top - 2 && z < 5;
                    if neck && front {
                        return None;
                    }
                    let line = c.y == b.waist || c.y == b.ribs && front || c.y == b.top - 3 && z < 5 && front || c.y >= b.top - 2 && z == 5;
                    Some(if line { edge } else { base })
                });
                pen.thick[limb] = g;
            }
            // A ridge down the middle.
            for y in b.ribs + 1..b.top - 3 {
                pen.dot(CHEST, y, 0, lighter(base, 0.3));
                pen.dot(CHEST, y, -1, lighter(base, 0.3));
            }
        }
        Place::Shoulders => {
            let g = pen.thick[ARM] + 1;
            let ax = b.arm_x();
            let pad = Block::new(
                ax.start - g..ax.end + g,
                b.top - 9..b.top + 2,
                b.chest - 2..b.chest + b.arm + g,
                2.0,
            )
            .tip(3.0);
            pen.fill(ARM, &[pad], |c| Some(if c.y <= b.top - 8 { edge } else { base }));
        }
        place => {
            let (limb, y) = match place {
                Place::Forearms => (ELBOW, b.wrist + 1..b.elbow - 1),
                Place::Thighs => (LEG, b.knee + 1..b.crotch - 1),
                _ => (KNEE, b.ankle..b.knee),
            };
            let g = (pen.thick[limb] + 1).min(2);
            let body = pen.worn(limb, g);
            pen.fill(limb, &body, |c| {
                (y.contains(&c.y) && (limb == ELBOW || c.z >= 1)).then_some(if c.y == y.start || c.y == y.end - 1 { edge } else { base })
            });
            if limb == KNEE {
                pen.fill(
                    KNEE,
                    &[Block::new(
                        b.leg_x().end - 1..b.leg_x().end + g + 2,
                        b.knee - 3..b.knee + 3,
                        2..b.leg,
                        1.0,
                    )],
                    |_| Some(lighter(base, 0.15)),
                );
            }
        }
    }
}

fn helmet(pen: &mut Pen, w: &Wear, base: Paint, trim: Option<Paint>) {
    let b = pen.b.clone();
    let edge = trim.unwrap_or(darker(base));
    let skull = b.body(HEAD)[0];
    let front = b.head.x / 2 + 1;
    let face = w.face.unwrap_or_default();
    let mut s = skull.grow(if face == Face::Combat { 2.0 } else { 1.0 });
    s.hi.y += 2.0;
    s.tip += 1.0;
    let y0 = b.chin;
    let dark = paint(Vec3::new(0.06, 0.06, 0.08));
    pen.fill(HEAD, &[s], |c| {
        let (y, z) = (c.y - y0, if c.z < 0 { -1 - c.z } else { c.z });
        let ahead = c.x >= front - 3 && z < 8;
        let brim = 12;
        let shut = match face {
            Face::Closed => true,
            Face::Cheeks => !ahead || y >= brim || z >= 6,
            Face::Nasal => !ahead || y >= brim || z < 1 && y >= 6,
            Face::Combat => y >= if ahead { brim } else { 6 },
            Face::Open => !ahead && y >= 3 || y >= brim,
        };
        if !shut {
            return None;
        }
        if skull.has(c) {
            return None;
        }
        if face == Face::Closed && ahead && (7..10).contains(&y) && z < 7 {
            return (y != 9 || z > 0).then_some(dark);
        }
        if face == Face::Closed && ahead && (2..5).contains(&y) && z % 2 == 1 && z < 6 {
            return Some(dark);
        }
        let ridge = z < 1 && face != Face::Combat && y > 13;
        Some(if (ahead && y == brim) || ridge || !ahead && y == 3 {
            edge
        } else {
            base
        })
    });
    // Ears are under it.
    pen.cells[HEAD].retain(|c, _| s.has(*c) || (-b.head.z / 2..b.head.z / 2).contains(&c.z) || c.y >= y0 + 12);
}

/// Mirrors nothing any more: shares cells at the joints, so that a bend
/// opens no gap, and gives every limb its joint.
fn finish(mut pen: Pen) -> Figure {
    let b = &pen.b;
    let joints: Vec<Vec3> = (0..LIMBS.len())
        .map(|i| {
            if i > FOOT {
                b.joint(i - LEFT) * Vec3::new(1.0, 1.0, -1.0)
            } else {
                b.joint(i)
            }
        })
        .collect();
    let mut more: Vec<(usize, IVec3, Paint)> = Vec::new();
    for (i, (_, up)) in LIMBS.iter().enumerate() {
        let Some(up) = *up else { continue };
        let right = if i > FOOT { i - LEFT } else { i };
        let r = match right {
            ARM | ELBOW => b.arm as f32 * 0.5 - 0.3,
            HAND => b.arm as f32 * 0.5 - 0.6,
            LEG | KNEE => b.leg as f32 * 0.5 - 0.5,
            FOOT => b.leg as f32 * 0.5 - 1.0,
            _ => 0.0,
        };
        let j = joints[i];
        let near = |c: &IVec3| {
            let d = c.as_vec3() + 0.5 - j;
            if r > 0.0 {
                return d.length() < r;
            }
            // The trunk's pieces reach into each other, a cell inside.
            d.y.abs() < 5.0
        };
        let whole = |k: usize, c: IVec3| {
            r > 0.0
                || [IVec3::X, IVec3::Z].iter().all(|s| {
                    let has = |c: IVec3| pen.cells[k].contains_key(&c);
                    has(c + *s) && has(c - *s)
                })
        };
        if matches!(right, NECK | HEAD) {
            continue;
        }
        for (from, to) in [(i, up), (up, i)] {
            for (c, p) in &pen.cells[from] {
                if near(c) && !pen.cells[to].contains_key(c) && whole(from, *c) {
                    more.push((to, *c, *p));
                }
            }
        }
    }
    for (i, c, p) in more {
        pen.cells[i].entry(c).or_insert(p);
    }
    let b = &pen.b;
    let grown = (0..LIMBS.len())
        .map(|i| match if i > FOOT { i - LEFT } else { i } {
            HEAD | NECK => Vec3::new(1.55, b.head.y as f32 * CELL / 0.215, 1.55),
            // Along what it holds, and across it.
            HAND => Vec3::new(1.3, 1.1, 1.3),
            _ => Vec3::splat(1.1),
        })
        .collect();
    let close = (0..=FOOT)
        .map(|l| {
            let mut out = pen.worn(l, pen.thick[l]);
            if l == HEAD {
                // With its hair.
                out[0] = out[0].grow(1.0);
                out[0].hi.y += 2.0;
            }
            out
        })
        .collect();
    Figure {
        shod: false,
        lift: 4.0,
        grip: b.hand() as f32 * 0.5,
        close,
        cells: pen.cells,
        joints,
        grown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tied_hair_stands_out() {
        for (hair, way) in [("ponytail", IVec3::NEG_X), ("topknot", IVec3::Y), ("bun", IVec3::NEG_X)] {
            let p: Person = serde_json::from_value(serde_json::json!({"body": "man", "hair": hair})).unwrap();
            let bald: Person = serde_json::from_value(serde_json::json!({"body": "man", "hair": "none"})).unwrap();
            let who = voxel_human::parse("man").unwrap();
            let far = |p: &Person| draw(p, &who).cells[HEAD].keys().map(|c| c.dot(way)).max().unwrap();
            assert!(far(&p) > far(&bald) + 3, "{hair}: {} {}", far(&p), far(&bald));
        }
    }

    fn figure(wear: serde_json::Value) -> Figure {
        let p: Person = serde_json::from_value(serde_json::json!({"body": "man", "wear": wear})).unwrap();
        draw(&p, &voxel_human::parse("man").unwrap())
    }

    #[test]
    fn a_shirt_ends_in_one_line() {
        let red = rgb("#ff0000");
        let f = figure(serde_json::json!([{"kind": "trousers", "colour": "#0000ff"}, {"kind": "top", "colour": "#ff0000"}]));
        // Every column of the trunk goes over from one to the other at the
        // same height, and shows no skin between.
        let mut ends = std::collections::BTreeSet::new();
        for c in f.cells[HIPS].keys().filter(|c| c.x == 0) {
            let up = f.cells[HIPS].get(&(*c + IVec3::Y));
            if f.cells[HIPS][c].rgb != red && up.is_some_and(|p| p.rgb == red) {
                ends.insert(c.y);
            }
        }
        assert_eq!(ends.len(), 1, "{ends:?}");
    }

    #[test]
    fn the_body_does_not_stick_out_through_armour() {
        let mut f = figure(serde_json::json!([{"kind": "top", "colour": "#ff0000"}]));
        // A plate that lies two cells deep in the chest, and a cape's worth
        // of cells behind it that is no part of the body.
        let front = f.cells[CHEST].keys().filter(|c| c.z == 0).map(|c| c.x).max().unwrap();
        let y = f.cells[CHEST].keys().map(|c| c.y).max().unwrap() - 6;
        let (deep, before) = (front - 2, IVec3::new(front, y, 0));
        assert!(f.cells[CHEST].contains_key(&before));
        let mut on = vec![Cells::new(); LIMBS.len()];
        on[CHEST].insert(IVec3::new(deep, y, 0), paint(Vec3::ONE));
        let beside = IVec3::new(front, y, 4);
        f.under(&on);
        assert!(!f.cells[CHEST].contains_key(&before) && !f.cells[CHEST].contains_key(&(before - IVec3::X)));
        assert!(f.cells[CHEST].contains_key(&beside), "only what is over the plate goes");
        assert!(f.cells[CHEST].contains_key(&IVec3::new(deep - 1, y, 0)), "what is under it stays");
    }
}
