//! A real human body in a model: every joint of the figure is a part, and
//! the body is there twice, as solid pieces that turn with their joints
//! (for voxels and measures) and as one skin that bends (for faces).

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Affine3A, Mat4, Vec3};
use voxel_human::bust::{Bust, joints, mix, renumber};
use voxel_human::{Check, Figure, Person};

use crate::field::{Field, Paint};
use crate::mesh::{Mesh, spread};
use crate::model::{Colour, Item, Model, Op, Surface};
use crate::shape::Shape;
use crate::skin::Skin;

/// The shape's word of the body's pieces.
pub const WORD: &str = "person";

#[derive(Clone, Debug)]
pub struct Body {
    pub words: String,
    pub figure: Arc<Figure>,
    pub check: Arc<Check>,
    /// The part each joint is; none when the text dropped it.
    pub part: Vec<Option<usize>>,
    /// Skin, suit, iris.
    pub colours: [usize; 3],
    /// For each joint, the one whose solid piece it goes with.
    pub with: Vec<usize>,
    /// Clothes and hair made for this figure, see [`crate::dress`].
    pub outfit: Option<Arc<Outfit>>,
    /// What the left and the right hand do, as `voxel_human::hand` reads
    /// it, when the text says so or they hold something.
    pub hands: [Option<String>; 2],
    /// The mouth is open: teeth and tongue show.
    pub open: bool,
}

/// The layer of what is too small for voxels: brows, lashes.
pub const FINE: u32 = u32::MAX;
/// The layer of hair and the like that would hide in voxels what matters
/// more there: a face, a shoe over its sole.
pub const LOOSE: u32 = FINE - 1;

/// Inside an open mouth.
pub const THROAT: Vec3 = Vec3::new(0.349, 0.152, 0.152);

/// An eye in the model, with its brow.
pub struct Eye {
    /// The middle of the pupil.
    pub at: Vec3,
    pub front: Vec3,
    /// Away from the nose.
    pub out: Vec3,
    pub part: usize,
    /// Three places along the brow, from the nose, and its colour.
    pub brow: Option<([Vec3; 3], Paint)>,
}

/// Clothes and hair as sheets round a figure, bound to its joints as its
/// skin is.
#[derive(Clone, Debug, Default)]
pub struct Outfit {
    pub at: Vec<Vec3>,
    pub normal: Vec<Vec3>,
    pub joint: Vec<[u8; 4]>,
    pub weight: Vec<[f32; 4]>,
    pub paint: Vec<Paint>,
    pub faces: Vec<[u32; 3]>,
    /// By face: which piece it is of, from the skin outward.
    pub layer: Vec<u32>,
    /// By corner of the figure: the skin's colour there (lips, cheeks).
    pub tint: Vec<Vec3>,
    /// By corner of the figure: under cloth, not seen.
    pub hides: Vec<bool>,
    /// The layers under this one are clothes, the others hair.
    pub cloth: u32,
    /// By layer: the garment it is of. None: stiff, or it hangs free.
    pub garments: Vec<Option<crate::joints::Garment>>,
    /// The layers that are soles of shoes.
    pub soles: Vec<u32>,
    /// Stiff plates among them: layer, where it is worn, line of the text.
    pub plates: Vec<(u32, &'static str, usize)>,
    /// Layers that are the trim of a plate.
    pub trims: Vec<u32>,
}

/// The clothes as somebody stands, by limbs as [`Body::skins`].
pub struct Cloth {
    at: Vec<Vec3>,
    normal: Vec<Vec3>,
    skins: Vec<(Vec<[u32; 3]>, Skin)>,
}

impl Cloth {
    /// How far a place is over the outside of the cloth on a limb (below 0
    /// under it), and the way out there. Nothing farther off than `most`.
    pub fn over(&self, limb: usize, p: Vec3, most: f32) -> Option<(f32, Vec3)> {
        let (faces, skin) = &self.skins[limb];
        let (_, f, w) = skin.nearest_within(p, most)?;
        let v = faces[f].map(|i| i as usize);
        let mix = |a: &[Vec3]| a[v[0]] * w.x + a[v[1]] * w.y + a[v[2]] * w.z;
        let way = mix(&self.normal).normalize_or(Vec3::Y);
        Some(((p - mix(&self.at)).dot(way), way))
    }

    /// The same, but a place that sees the lining of a skirt is under it
    /// too. `away`: the way out from the body there.
    pub fn lies(&self, limb: usize, p: Vec3, away: Vec3, most: f32) -> Option<f32> {
        let (d, way) = self.over(limb, p, most)?;
        match way.dot(away) {
            k if k > 0.3 => Some(d),
            k if k < -0.3 => Some(-d),
            _ => None,
        }
    }
}

impl voxel_human::bust::Cut for Outfit {
    fn place(&self, i: u32, rest: &[Mat4]) -> Vec3 {
        let i = i as usize;
        mix(rest, &self.joint[i], &self.weight[i]).transform_point3(self.at[i])
    }

    fn between(&mut self, a: u32, b: u32, t: f32) -> u32 {
        let (a, b) = (a as usize, b as usize);
        self.at.push(self.at[a].lerp(self.at[b], t));
        self.normal
            .push(self.normal[a].lerp(self.normal[b], t).normalize_or(self.normal[a]));
        self.paint.push(self.paint[a]);
        let (j, w) = joints([(a, 1.0 - t), (b, t)].into_iter().map(|(i, k)| (self.joint[i], self.weight[i], k)));
        self.joint.push(j);
        self.weight.push(w);
        self.at.len() as u32 - 1
    }

    fn end(&mut self, of: &[u32], way: Vec3, out: f32, rest: &[Mat4]) -> u32 {
        let n = of.len() as f32;
        let (j, w) = joints(of.iter().map(|i| (self.joint[*i as usize], self.weight[*i as usize], 1.0 / n)));
        let back = mix(rest, &j, &w).inverse();
        let mid = of.iter().map(|i| self.place(*i, rest)).sum::<Vec3>() / n + way * out;
        self.at.push(back.transform_point3(mid));
        self.normal.push(back.transform_vector3(way).normalize_or(way));
        self.paint.push(self.paint[of[0] as usize]);
        self.joint.push(j);
        self.weight.push(w);
        self.at.len() as u32 - 1
    }
}

impl Outfit {
    /// Cuts it as a bust is cut and moves it to where that stands. `hair`:
    /// the first layer that is hair and gets no flat ends.
    pub fn bust(&mut self, bust: &Bust, hair: u32) {
        let (all, layer) = (std::mem::take(&mut self.faces), std::mem::take(&mut self.layer));
        let mut named = layer.clone();
        named.dedup();
        for l in named {
            let mut own: Vec<[u32; 3]> = all.iter().zip(&layer).filter(|f| *f.1 == l).map(|f| *f.0).collect();
            bust.cut(self, &mut own, (l < hair).then(|| 0.0005 * (l + 1) as f32));
            self.layer.extend(own.iter().map(|_| l));
            self.faces.extend(own);
        }
        let old = renumber(self.faces.iter_mut());
        self.at = old.iter().map(|i| self.at[*i] + Vec3::Y * bust.up).collect();
        self.normal = old.iter().map(|i| self.normal[*i]).collect();
        self.paint = old.iter().map(|i| self.paint[*i]).collect();
        self.joint = old.iter().map(|i| self.joint[*i]).collect();
        self.weight = old.iter().map(|i| self.weight[*i]).collect();
    }

    /// The corners and normals when the joints are moved.
    pub fn posed(&self, by: &[Mat4]) -> (Vec<Vec3>, Vec<Vec3>) {
        (0..self.at.len())
            .map(|i| {
                let (j, w) = (self.joint[i], self.weight[i]);
                let k = (0..4).fold(Mat4::ZERO, |s, a| s + by[j[a] as usize] * w[a]);
                (
                    k.transform_point3(self.at[i]),
                    k.transform_vector3(self.normal[i]).normalize_or(Vec3::Y),
                )
            })
            .unzip()
    }

    /// The same on the figure it was made for: it goes in at the shoulders
    /// as the skin does.
    pub fn posed_on(&self, f: &Figure, by: &[Mat4]) -> (Vec<Vec3>, Vec<Vec3>) {
        let shoulders = f.shoulders(by);
        let (mut at, normal) = self.posed(by);
        for (i, p) in at.iter_mut().enumerate() {
            *p = shoulders.settle(*p, &self.joint[i], &self.weight[i]);
        }
        (at, normal)
    }

    /// The joint that moves a face most.
    fn joint_of(&self, t: &[u32; 3]) -> usize {
        let main = |i: u32| {
            let w = self.weight[i as usize];
            let k = (1..4).fold(0, |a, b| if w[b] > w[a] { b } else { a });
            self.joint[i as usize][k] as usize
        };
        let j = t.map(main);
        if j[1] == j[2] { j[1] } else { j[0] }
    }
}

/// The joint that moves a corner most.
pub(crate) fn main_joint(f: &Figure, i: usize) -> usize {
    let w = f.weight[i];
    let k = (1..4).fold(0, |a, b| if w[b] > w[a] { b } else { a });
    f.joint[i][k] as usize
}

/// The joint a face goes with.
pub fn joint_of(f: &Figure, t: &[u32; 3]) -> usize {
    let j = t.map(|i| main_joint(f, i as usize));
    if j[1] == j[2] { j[1] } else { j[0] }
}

/// Colours a person has when the text names none.
pub fn usual(p: &Person) -> [Colour; 3] {
    let all = (p.african + p.asian + p.european).max(1e-6);
    let skin =
        (Vec3::new(0.40, 0.26, 0.19) * p.african + Vec3::new(0.82, 0.63, 0.50) * p.asian + Vec3::new(0.85, 0.65, 0.55) * p.european) / all;
    let mut skin = Colour::plain("skin", skin);
    skin.rough = 0.55;
    skin.surface = Surface::Pores;
    skin.size = Surface::Pores.usual();
    skin.depth = skin.size * 0.12;
    let mut suit = Colour::plain("suit", Vec3::new(0.22, 0.26, 0.31));
    suit.rough = 0.85;
    let mut eyes = Colour::plain("eyes", Vec3::new(0.30, 0.20, 0.13));
    eyes.rough = 0.15;
    [skin, suit, eyes]
}

pub(crate) const WHITE: Vec3 = Vec3::new(0.90, 0.88, 0.85);

/// The colour of one corner of the figure's part `name`.
fn tint(name: &str, front: f32, c: [Vec3; 3]) -> Option<Vec3> {
    Some(match name {
        "bare" | "skin" => c[0],
        "tights" => c[1],
        "lashes" => Vec3::new(0.12, 0.09, 0.07),
        "teeth" => Vec3::new(0.86, 0.83, 0.76),
        "tongue" => Vec3::new(0.66, 0.32, 0.30),
        "eye" if front > 0.97 => Vec3::splat(0.04),
        "eye" if front > 0.86 => c[2],
        "eye" => WHITE,
        _ => return None,
    })
}

/// 1 for what hangs on the left forearm, 2 on the right, 0 for the rest: a
/// belt is on the hips, not on the hands that hang beside them.
pub fn limb(m: &Model, mut i: usize) -> usize {
    loop {
        match (m.parts[i].stem.as_str(), m.parts[i].parent) {
            ("elbow", _) => return if m.parts[i].side == "l" { 1 } else { 2 },
            (_, Some(p)) => i = p,
            _ => return 0,
        }
    }
}

/// The way out of the skin nearest to a place.
pub fn away(skin: &(Vec<[u32; 3]>, Skin), places: &[Vec3], p: Vec3) -> Option<Vec3> {
    let (_, f, _) = skin.1.nearest_within(p, 0.25)?;
    let v = skin.0[f].map(|i| places[i as usize]);
    (v[1] - v[0]).cross(v[2] - v[0]).try_normalize()
}

/// Closes a piece where it was cut from its neighbours.
fn close(points: &mut Vec<Vec3>, faces: &mut Vec<[(u32, u32); 3]>) {
    let mut open: HashMap<(u32, u32), u32> = HashMap::new();
    for f in faces.iter() {
        for k in 0..3 {
            let ((a, c), (b, _)) = (f[k], f[(k + 1) % 3]);
            if open.remove(&(b, a)).is_none() {
                open.insert((a, b), c);
            }
        }
    }
    let mut next: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    let mut edges: Vec<_> = open.into_iter().collect();
    edges.sort_unstable();
    for ((a, b), c) in edges {
        next.entry(a).or_default().push((b, c));
    }
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    for s in starts {
        while let Some((mut b, mut c)) = next.get_mut(&s).and_then(Vec::pop) {
            let mut ring = vec![(s, b, c)];
            while b != s {
                let Some(e) = next.get_mut(&b).and_then(Vec::pop) else { break };
                let a = b;
                (b, c) = e;
                ring.push((a, b, c));
            }
            let mid = ring.iter().map(|r| points[r.0 as usize]).sum::<Vec3>() / ring.len() as f32;
            points.push(mid);
            let m = points.len() as u32 - 1;
            faces.extend(ring.into_iter().map(|(a, b, c)| [(b, c), (a, c), (m, c)]));
        }
    }
}

/// The parts of a figure that are its solid body: the skin, or what shows
/// of it and the suit over the rest.
fn flesh(bare: bool) -> &'static [&'static str] {
    if bare { &["skin"] } else { &["bare", "tights"] }
}

/// The solid pieces of a body, joint by joint: colour (0 skin, 1 suit, 2
/// eye) and shape, seen from the joint.
pub fn pieces(f: &Figure, colours: [Vec3; 3], skin: &[Vec3]) -> Vec<(usize, usize, Shape)> {
    let m = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    let (at, normal) = f.posed(&m);
    let mut out = Vec::new();
    // Skin and suit together are the solid body.
    for (names, kind) in [(flesh(colours[0] == colours[1]), 0), (&["eye"][..], 2)] {
        type Piece = (Vec<Vec3>, Vec<[(u32, u32); 3]>, Vec<[u8; 3]>, HashMap<[i32; 3], u32>);
        let mut by: HashMap<usize, Piece> = HashMap::new();
        for p in f.parts.iter().filter(|p| names.contains(&p.name.as_str())) {
            for t in &p.levels[0] {
                let j = joint_of(f, t);
                let zero = m[j].transform_point3(f.joints[j].bound);
                let (points, faces, tints, known) = by.entry(j).or_default();
                let v = t.map(|i| {
                    let i = i as usize;
                    let k = (at[i] * 1e5).round().as_ivec3().to_array();
                    let q = *known.entry(k).or_insert_with(|| {
                        points.push(at[i] - zero);
                        points.len() as u32 - 1
                    });
                    let lips = colours[0] * Vec3::new(0.95, 0.80, 0.78);
                    let c = match skin.get(i).filter(|_| p.name == "skin") {
                        // Only voxels are made of these: there an open mouth
                        // is lips, not a hole as large as the chin.
                        Some(c) if *c == THROAT => lips,
                        // In steps, for there is a list of them.
                        Some(c) => (*c * 32.0).round() / 32.0,
                        None if p.name == "tongue" && !skin.is_empty() => lips,
                        None => tint(&p.name, normal[i].x, colours).unwrap_or(WHITE),
                    };
                    let c = (c * 255.0).round().to_array().map(|v| v as u8);
                    let c = tints.iter().position(|x| *x == c).unwrap_or_else(|| {
                        tints.push(c);
                        tints.len() - 1
                    });
                    (q, c as u32)
                });
                if v[0].0 != v[1].0 && v[1].0 != v[2].0 && v[2].0 != v[0].0 {
                    faces.push(v);
                }
            }
        }
        let mut all: Vec<_> = by.into_iter().collect();
        all.sort_by_key(|p| p.0);
        for (j, (mut points, mut faces, tints, _)) in all {
            close(&mut points, &mut faces);
            let suit = faces.iter().filter(|f| tints[f[0].1 as usize] == bytes(colours[1])).count() * 2 > faces.len();
            let kind = if kind == 0 && suit { 1 } else { kind };
            out.push((j, kind, Shape::Skin(Arc::new(Skin::new(points, faces, tints, 0.004, 180.0)))));
        }
    }
    out
}

fn bytes(c: Vec3) -> [u8; 3] {
    (c * 255.0).round().to_array().map(|v| v as u8)
}

const UPPER: [&str; 13] = [
    "upper_long",
    "upper1_front",
    "upper1_back",
    "upper1_out",
    "upper1_in",
    "upper2_front",
    "upper2_back",
    "upper2_out",
    "upper2_in",
    "upper3_front",
    "upper3_back",
    "upper3_out",
    "upper3_in",
];
const FORE: [&str; 13] = [
    "fore_long",
    "fore1_front",
    "fore1_back",
    "fore1_out",
    "fore1_in",
    "fore2_front",
    "fore2_back",
    "fore2_out",
    "fore2_in",
    "fore3_front",
    "fore3_back",
    "fore3_out",
    "fore3_in",
];
const THIGH: [&str; 13] = [
    "thigh_long",
    "thigh1_front",
    "thigh1_back",
    "thigh1_out",
    "thigh1_in",
    "thigh2_front",
    "thigh2_back",
    "thigh2_out",
    "thigh2_in",
    "thigh3_front",
    "thigh3_back",
    "thigh3_out",
    "thigh3_in",
];
const SHIN: [&str; 13] = [
    "shin_long",
    "shin1_front",
    "shin1_back",
    "shin1_out",
    "shin1_in",
    "shin2_front",
    "shin2_back",
    "shin2_out",
    "shin2_in",
    "shin3_front",
    "shin3_back",
    "shin3_out",
    "shin3_in",
];

/// Numbers to place things with, for the text.
pub fn numbers(f: &Figure) -> Vec<(&'static str, f32)> {
    let m = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    let (at, _) = f.posed(&m);
    let joint = |n: &str| f.find(n).map_or(Vec3::ZERO, |j| m[j].transform_point3(f.joints[j].bound));
    let corners: Vec<(usize, Vec3)> = f
        .part("skin")
        .iter()
        .flat_map(|p| p.levels[0].iter().flatten())
        .map(|i| (main_joint(f, *i as usize), at[*i as usize]))
        .collect();
    let top = corners.iter().fold(0.0, |a: f32, c| a.max(c.1.y));
    let (head, jaw, chest, neck) = (f.find("head"), f.find("jaw"), joint("chest"), joint("neck"));
    // The chin: the foremost low place in the middle of the face.
    let low = corners
        .iter()
        .filter(|c| (Some(c.0) == jaw || Some(c.0) == head) && c.1.z.abs() < 0.012 && c.1.x > joint("eye_r").x - 0.03)
        .fold(Vec3::splat(f32::MAX), |a, c| if c.1.y < a.y { c.1 } else { a });
    let around = |from: Vec3, y: f32| {
        corners
            .iter()
            .filter(|c| (c.1.y - y).abs() < 0.025 && c.1.z.abs() < 0.07)
            .fold((0.0f32, 0.0f32), |a, c| (a.0.max(c.1.x - from.x), a.1.min(c.1.x - from.x)))
    };
    let (front, back) = around(chest, chest.y + (neck.y - chest.y) * 0.5);
    let tall = top - low.y;
    let h = joint("head");
    let eye = joint("eye_r") - h;
    let unit = (top - tall) * 1.153;
    let mut limbs = limbs(f, &at);
    let mut out = vec![
        ("head_size", tall),
        ("chin_up", low.y - h.y),
        ("crown_up", top - h.y),
        ("eye_up", eye.y),
        ("eye_front", eye.x),
        ("eye_side", eye.z),
        ("body_unit", unit),
        ("arm_thick", unit),
        ("chest_up", neck.y - chest.y),
        ("chest_front", front),
        ("chest_back", back),
        ("shoulder", joint("arm_r").z),
        ("hip_side", joint("leg_r").z),
        ("leg_long", joint("leg_r").y),
    ];
    out.append(&mut limbs);
    out
}

/// How long the parts of the right arm and leg are, how far foot and trunk
/// reach, and how thick each is in three places, from its joint: forward,
/// back, out and in. Armour is fitted with these.
fn limbs(f: &Figure, at: &[Vec3]) -> Vec<(&'static str, f32)> {
    let m = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    let joint = |n: &str| f.find(n).map_or(Vec3::ZERO, |j| m[j].transform_point3(f.joints[j].bound));
    let faces: Vec<(usize, [Vec3; 3])> = f
        .part("skin")
        .iter()
        .flat_map(|p| p.levels[0].iter())
        .map(|t| (main_joint(f, t[0] as usize), t.map(|i| at[i as usize])))
        .collect();
    // Forward, back, right and left of a joint, where a level cut at a
    // height goes through the faces of some joints.
    let round = |from: Vec3, y: f32, on: &[&str]| {
        let on: Vec<usize> = on.iter().filter_map(|n| f.find(n)).collect();
        faces
            .iter()
            .filter(|t| on.contains(&t.0))
            .flat_map(|t| [(0, 1), (1, 2), (2, 0)].map(|(i, j)| (t.1[i], t.1[j])))
            .filter(|(a, b)| (a.y > y) != (b.y > y))
            .map(|(a, b)| a.lerp(b, (y - a.y) / (b.y - a.y)) - from)
            .fold([0.0f32; 4], |a, p| [a[0].max(p.x), a[1].min(p.x), a[2].max(p.z), a[3].min(p.z)])
    };
    let mut out = Vec::new();
    for (names, from, to, on) in [
        (&UPPER, "arm_r", "elbow_r", &["arm_r", "arm_twist_r", "elbow_r"][..]),
        (
            &FORE,
            "elbow_r",
            "hand_r",
            &["elbow_r", "elbow_twist_r", "arm_twist_r", "hand_r"][..],
        ),
        (&THIGH, "leg_r", "knee_r", &["leg_r", "knee_r"][..]),
        (&SHIN, "knee_r", "foot_r", &["knee_r", "leg_r", "foot_r"][..]),
    ] {
        let (a, b) = (joint(from), joint(to));
        out.push((names[0], a.y - b.y));
        for (k, t) in [0.2, 0.5, 0.85].into_iter().enumerate() {
            let y = a.y + (b.y - a.y) * t;
            let sides = round(a, y, on);
            out.extend((0..4).map(|i| (names[1 + k * 4 + i], sides[i])));
        }
    }
    let (hips, chest) = (joint("hips"), joint("chest"));
    let trunk = ["hips", "spine", "chest", "leg_r", "leg_l"];
    let hip = round(hips, joint("leg_r").y, &trunk);
    let waist = round(hips, (hips.y + chest.y) * 0.5, &trunk);
    let breast = round(chest, chest.y + (joint("neck").y - chest.y) * 0.3, &trunk);
    let foot = round(joint("foot_r"), 0.02, &["foot_r", "toe_r"]);
    out.extend([
        ("chest_wide", breast[2]),
        ("hip_front", hip[0]),
        ("hip_back", hip[1]),
        ("hip_wide", hip[2]),
        ("waist_up", (chest.y - hips.y) * 0.5),
        ("waist_front", waist[0]),
        ("waist_back", waist[1]),
        ("waist_wide", waist[2]),
        ("foot_front", foot[0]),
        ("foot_back", foot[1]),
        ("foot_out", foot[2]),
        ("foot_in", foot[3]),
        ("foot_down", -joint("foot_r").y),
    ]);
    out
}

/// For each joint, the nearest one at or above it with a solid piece:
/// lashes and teeth go with the head.
pub fn with(f: &Figure, solid: &[usize]) -> Vec<usize> {
    (0..f.joints.len())
        .map(|j| {
            let mut k = j;
            while !solid.contains(&k) {
                match f.joints[k].parent {
                    Some(u) => k = u,
                    None => return j,
                }
            }
            k
        })
        .collect()
}

/// Gives the cloth finer triangles where the text paints on it, or letters
/// and badges would blur.
fn finer_paint(m: &Model, o: &mut Outfit) {
    const FINEST: f32 = 0.0026;
    const MOST: usize = 60_000;
    let m = &m.posed();
    let Some(body) = &m.body else { return };
    let paints = m.items.iter().filter(|i| i.op == Op::Paint && i.word != WORD);
    let near = Vec3::splat(0.03);
    let works: Vec<(Vec3, Vec3)> = paints.map(Item::bounds).map(|(a, b)| (a - near, b + near)).collect();
    if works.is_empty() || o.cloth == 0 {
        return;
    }
    let (by, figure) = (body.moves(m), body.figure.clone());
    let mut more = 0;
    for _ in 0..3 {
        let at = o.posed_on(&figure, &by).0;
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let (faces, layers) = (std::mem::take(&mut o.faces), std::mem::take(&mut o.layer));
        for (t, l) in faces.into_iter().zip(layers) {
            let p = t.map(|i| at[i as usize]);
            let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
            let long = p[0].distance(p[1]).max(p[1].distance(p[2])).max(p[2].distance(p[0]));
            let hit = || works.iter().any(|(a, b)| lo.cmple(*b).all() && hi.cmpge(*a).all());
            if l >= o.cloth || long < FINEST || more > MOST || !hit() {
                o.faces.push(t);
                o.layer.push(l);
                continue;
            }
            more += 3;
            let [a, b, c] = [0, 1, 2].map(|k| {
                let (i, j) = (t[k], t[(k + 1) % 3]);
                *mid.entry((i.min(j), i.max(j)))
                    .or_insert_with(|| voxel_human::bust::Cut::between(o, i, j, 0.5))
            });
            o.faces.extend([[t[0], a, c], [a, t[1], b], [c, b, t[2]], [a, b, c]]);
            o.layer.extend([l; 4]);
        }
    }
}

/// Lays the wear of the text on the metal somebody wears: plates, helmets,
/// buckles. Cloth stays clean. Hollows and edges are felt from the faces
/// around each corner.
fn wear_metal(m: &Model, o: &Outfit, at: &[Vec3], normal: &[Vec3], paint: &mut [Paint]) {
    let (lo, hi) = at.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let whole = (hi - lo).max_element().max(1e-3);
    // The mean of what lies around, by corner; twins at a seam share it.
    let key = |i: u32| at[i as usize].to_array().map(|v| (v * 2e4).round() as i32);
    let mut near: HashMap<[i32; 3], (Vec3, f32, f32)> = HashMap::new();
    for t in &o.faces {
        for k in 0..3 {
            if paint[t[k] as usize].metal < 0.3 {
                continue;
            }
            let e = near.entry(key(t[k])).or_default();
            for j in [t[(k + 1) % 3], t[(k + 2) % 3]] {
                e.0 += at[j as usize];
                e.1 += 1.0;
                e.2 += at[j as usize].distance(at[t[k] as usize]);
            }
        }
    }
    let mut done = vec![false; at.len()];
    for i in o.faces.iter().flatten().copied() {
        let c = &mut paint[i as usize];
        if std::mem::replace(&mut done[i as usize], true) || c.metal < 0.3 {
            continue;
        }
        let (p, n) = (at[i as usize], normal[i as usize]);
        let Some((sum, many, long)) = near.get(&key(i)) else { continue };
        let up = (*sum / *many - p).dot(n) / (long / many).max(1e-6);
        let round = crate::field::Around {
            low: (up * 5.0).clamp(0.0, 1.0),
            out: (-up * 3.5 - 0.15).clamp(0.0, 1.0),
            pit: (up * 5.0).clamp(0.0, 1.0),
            ..Default::default()
        };
        for w in m.weather.iter().filter(|w| w.on.is_empty()) {
            // As large as the faces can show it.
            w.over(c, p, n, &round, whole, (long / many) * 0.4);
        }
    }
}

/// Puts an outfit on the model's person. `bare`: the skin shows where
/// nothing covers it; otherwise a plain suit does.
pub fn put_on(m: &mut Model, mut outfit: Outfit, bare: bool) {
    finer_paint(m, &mut outfit);
    let Some(body) = &mut m.body else { return };
    body.outfit = Some(Arc::new(outfit));
    if bare {
        body.colours[1] = body.colours[0];
    }
    let body = body.clone();
    let skin = body.outfit.as_ref().map_or(&[][..], |o| &o.tint);
    // The solid pieces have their colours in them.
    for (j, kind, shape) in pieces(&body.figure, body.colours.map(|c| m.colours[c].rgb), skin) {
        let eye = |i: &Item| i.colour == body.colours[2];
        if let Some(part) = body.part[j]
            && let Some(i) = m
                .items
                .iter_mut()
                .find(|i| i.word == WORD && i.part == part && eye(i) == (kind == 2))
        {
            i.shape = shape;
            i.colour = body.colours[kind];
        }
    }
}

/// Joints that a text paints on: smaller ones, as fingers and the jaw, go
/// with the one they hang on.
const PAINTED: &[&str] = &[
    "hips", "spine", "chest", "neck", "head", "collar", "arm", "elbow", "hand", "leg", "knee", "foot", "toe",
];

impl Body {
    /// Clothes hide enough: no suit is worn under them.
    pub fn bare(&self) -> bool {
        self.colours[0] == self.colours[1]
    }

    /// The parts of the figure that are drawn.
    pub fn drawn(&self) -> impl Iterator<Item = &'static str> {
        let mouth: &[&str] = if self.open { &["teeth", "tongue"] } else { &[] };
        let mouth = mouth.iter().copied();
        // Who is dressed has lashes among the hair.
        let lashes = self.outfit.is_none().then_some("lashes");
        flesh(self.bare()).iter().copied().chain(["eye"]).chain(lashes).chain(mouth)
    }

    /// The part whose paint a joint of the figure takes.
    fn limb_of(&self, m: &Model, j: usize) -> usize {
        let mut p = self.part_of(j);
        while !PAINTED.contains(&m.parts[p].stem.as_str()) {
            let Some(up) = m.parts[p].parent else { break };
            p = up;
        }
        p
    }

    /// The part that moves a joint of the figure.
    fn part_of(&self, mut j: usize) -> usize {
        while self.part[j].is_none() {
            let Some(u) = self.figure.joints[j].parent else { break };
            j = u;
        }
        self.part[j].unwrap_or(0)
    }

    /// The clothes and hair as faces, bent as the model stands.
    pub fn worn(&self, m: &Model, finish: bool) -> Option<Mesh> {
        let o = self.outfit.as_ref()?;
        let (at, normal) = o.posed_on(&self.figure, &self.moves(m));
        let mut paint = o.paint.clone();
        self.paint_cloth(m, o, &at, &normal, &mut paint);
        if !m.weather.is_empty() {
            wear_metal(m, o, &at, &normal, &mut paint);
        }
        if finish && m.style.values != crate::style::Style::default().values {
            let field = Field::new(m);
            let todo: Vec<usize> = (0..at.len()).collect();
            paint = spread(todo.chunks(200).collect(), |t| {
                t.iter().map(|&i| field.finish(paint[i], at[i], normal[i])).collect::<Vec<_>>()
            })
            .concat();
        }
        let shown = self.shown(m);
        let faces: Vec<[u32; 3]> = o.faces.iter().filter(|t| shown[self.with[o.joint_of(t)]]).copied().collect();
        Some(Mesh {
            way: vec![],
            part: faces.iter().map(|t| self.part_of(o.joint_of(t)) as u32).collect(),
            crease: vec![180.0; faces.len()],
            at,
            paint,
            faces,
        })
    }

    /// The clothes alone, to lay things on them.
    pub fn cloth(&self, m: &Model) -> Option<Cloth> {
        self.cloth_of(m, |_| true)
    }

    /// How much of a plate's outside lies under soft cloth it is worn over (a
    /// skirt put on later may hide it), 0 to 1, and how
    /// deep at most: of each side of it, the one that is cut the most evenly.
    pub fn plate_under(&self, m: &Model, layer: u32, soft: &[(u32, Cloth)]) -> (f32, f32) {
        let Some(o) = &self.outfit else { return (0.0, 0.0) };
        let at = o.posed_on(&self.figure, &self.moves(m)).0;
        let places = self.figure.posed(&self.moves(m)).0;
        let skins = self.skins(m, &places);
        let under_it: Vec<_> = soft.iter().filter(|c| c.0 < layer).collect();
        let mut worst = (0.0f32, 0.0);
        for side in [-1.0f32, 1.0] {
            let (mut n, mut under, mut deep) = (0, 0, 0.0f32);
            for (t, _) in o.faces.iter().zip(&o.layer).filter(|f| *f.1 == layer).step_by(5) {
                let p = t.map(|i| at[i as usize]);
                let mid = (p[0] + p[1] + p[2]) / 3.0;
                let joint = &self.figure.joints[o.joint_of(t)].name;
                if joint.ends_with(if side > 0.0 { "_l" } else { "_r" }) {
                    continue;
                }
                let on = limb(m, self.part_of(o.joint_of(t)));
                let Some(away) = away(&skins[on], &places, mid) else { continue };
                // The inside of the plate is always over something.
                if (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Y).dot(away) < 0.3 {
                    continue;
                }
                n += 1;
                let up = under_it.iter().filter_map(|c| c.1.lies(on, mid, away, 0.15)).fold(0.0, f32::min);
                if up < -0.002 {
                    under += 1;
                    deep = deep.max(-up);
                }
            }
            let share = under as f32 / n.max(1) as f32;
            if share.min(1.0 - share) >= worst.0.min(1.0 - worst.0) && share > 0.0 {
                worst = (share, deep);
            }
        }
        worst
    }

    /// Each piece of the clothes that is no plate nor the trim of one, with
    /// its layer.
    pub fn soft_cloths(&self, m: &Model) -> Vec<(u32, Cloth)> {
        let Some(o) = &self.outfit else { return Vec::new() };
        let hard = |l: u32| o.trims.contains(&l) || o.plates.iter().any(|p| p.0 == l);
        (0..o.cloth)
            .filter(|l| !hard(*l))
            .filter_map(|l| Some((l, self.cloth_of(m, |k| k == l)?)))
            .collect()
    }

    fn cloth_of(&self, m: &Model, keep: impl Fn(u32) -> bool) -> Option<Cloth> {
        let o = self.outfit.as_ref().filter(|o| o.cloth > 0)?;
        let (at, normal) = o.posed_on(&self.figure, &self.moves(m));
        let layers = o.faces.iter().zip(&o.layer);
        let all: Vec<[u32; 3]> = layers.filter(|f| *f.1 < o.cloth && keep(*f.1)).map(|f| *f.0).collect();
        let skins = (0..3)
            .map(|k| {
                let upper = ["", "arm_l", "arm_r"][k];
                let on = |t: &&[u32; 3]| {
                    let j = o.joint_of(t);
                    limb(m, self.part_of(j)) == k || self.figure.joints[j].name == upper
                };
                let faces: Vec<[u32; 3]> = all.iter().filter(on).copied().collect();
                let index = faces.iter().map(|t| t.map(|i| (i, 0))).collect();
                (faces, Skin::new(at.clone(), index, vec![[0; 3]], 0.0, 180.0))
            })
            .collect();
        Some(Cloth { at, normal, skins })
    }

    /// What the text paints on a part colours the cloth over it too, but not
    /// what is on a head: a hat is not a face.
    fn paint_cloth(&self, m: &Model, o: &Outfit, at: &[Vec3], normal: &[Vec3], paint: &mut [Paint]) {
        let mut own = m.clone();
        own.body = None;
        own.items.retain(|i| i.word != WORD && i.op == Op::Paint);
        if own.items.is_empty() || o.cloth == 0 {
            return;
        }
        let works: Vec<(Vec3, Vec3)> = own.items.iter().map(Item::bounds).collect();
        let field = Field::new(&own);
        let mut on: HashMap<usize, usize> = HashMap::new();
        for (t, _) in o.faces.iter().zip(&o.layer).filter(|f| *f.1 < o.cloth) {
            let part = self.limb_of(m, o.joint_of(t));
            if m.parts[part].stem != "head" {
                t.iter().for_each(|i| {
                    on.entry(*i as usize).or_insert(part);
                });
            }
        }
        // Cloth stands off the skin that the text means.
        const DEEP: [f32; 3] = [0.0, 0.012, 0.024];
        let todo: Vec<(usize, usize)> = on
            .into_iter()
            .filter(|(i, _)| works.iter().any(|(a, b)| (*a - at[*i]).max(at[*i] - *b).max_element() < 0.03))
            .collect();
        let old = &*paint;
        let new = spread(todo.chunks(200).collect(), |t| {
            t.iter()
                .filter_map(|&(i, part)| {
                    DEEP.iter().find_map(|d| {
                        let c = field.worked(at[i] - normal[i] * *d, old[i], part).1;
                        (c != old[i]).then_some((i, c))
                    })
                })
                .collect::<Vec<_>>()
        });
        for (i, c) in new.into_iter().flatten() {
            paint[i] = c;
        }
    }

    /// The layer of each face of [`Self::worn`].
    pub fn layers(&self, m: &Model) -> Vec<u32> {
        let Some(o) = &self.outfit else { return Vec::new() };
        let shown = self.shown(m);
        let on = o.faces.iter().enumerate().filter(|(_, t)| shown[self.with[o.joint_of(t)]]);
        on.map(|(i, _)| o.layer.get(i).copied().unwrap_or(0)).collect()
    }

    /// Where the eyes and brows of a (posed) model are.
    pub fn eyes(&self, m: &Model) -> Vec<Eye> {
        let f = &self.figure;
        let shown = self.shown(m);
        let to = self.moves(m);
        let rest = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
        let Some(part) = f.part("eye") else { return vec![] };
        let (at, _) = f.posed(&to);
        let (still, normal) = f.posed(&rest);
        // The middles of the faces of brows; lashes are of the same layer.
        let brows: Vec<(Vec3, Paint)> = self.outfit.as_ref().map_or(vec![], |o| {
            let all = o.posed_on(f, &to).0;
            let own = o.faces.iter().zip(&o.layer).filter(|(_, l)| **l == FINE);
            own.map(|(t, _)| (t.iter().map(|i| all[*i as usize]).sum::<Vec3>() / 3.0, o.paint[t[0] as usize]))
                .collect()
        });
        let mut out = Vec::new();
        for side in [1.0f32, -1.0] {
            let mut pupil: Vec<usize> = part.levels[0].iter().flatten().map(|i| *i as usize).collect();
            pupil.retain(|i| still[*i].z * side > 0.0 && normal[*i].x > 0.97);
            pupil.sort_unstable();
            pupil.dedup();
            let Some(first) = pupil.first() else { continue };
            let j = main_joint(f, *first);
            if !shown[self.with[j]] {
                continue;
            }
            let turn = to[j] * rest[j].inverse();
            let way = |v: Vec3| turn.transform_vector3(v).normalize_or(v);
            let mid = pupil.iter().map(|i| at[*i]).sum::<Vec3>() / pupil.len() as f32;
            let (front, up, out_way) = (way(Vec3::X), way(Vec3::Y), way(Vec3::Z * side));
            let near: Vec<(Vec3, Paint)> = brows
                .iter()
                .map(|(p, c)| (*p - mid, *c))
                .filter(|(p, _)| (0.014..0.05).contains(&p.dot(up)) && p.dot(out_way).abs() < 0.04)
                .map(|(p, c)| (Vec3::new(p.dot(front), p.dot(up), p.dot(out_way)), c))
                .collect();
            let brow = (near.len() > 3).then(|| {
                let (a, b) = near.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.0.z), m.1.max(p.0.z)));
                let bins = [0.1f32, 0.5, 0.9].map(|t| {
                    let z = a + (b - a) * t;
                    let k = near.iter().map(|p| (1.0 / ((p.0.z - z).abs() + 0.001), p.0));
                    let (n, s) = k.fold((0.0, Vec3::ZERO), |m, (w, p)| (m.0 + w, m.1 + p * w));
                    let q = s / n;
                    mid + front * q.x + up * q.y + out_way * z
                });
                // Skin shows between the hairs: the darkest are the brow.
                let mut inks: Vec<Vec3> = near.iter().map(|p| p.1.rgb).collect();
                inks.sort_by(|a, b| a.element_sum().total_cmp(&b.element_sum()));
                inks.truncate(near.len().div_ceil(10));
                let rgb = inks.iter().sum::<Vec3>() / inks.len() as f32;
                (bins, Paint { rgb, ..near[0].1 })
            });
            out.push(Eye {
                at: mid,
                front,
                out: out_way,
                part: self.part_of(j),
                brow,
            });
        }
        out
    }

    /// Which joints still have their piece of the body.
    pub fn shown(&self, m: &Model) -> Vec<bool> {
        let mut has = vec![false; m.parts.len()];
        for i in m.items.iter().filter(|i| i.word == WORD) {
            has[i.part] = true;
        }
        self.part.iter().map(|p| p.is_some_and(|p| has[p])).collect()
    }

    /// Triangles of a part of the figure, without what was taken off.
    pub fn faces(&self, shown: &[bool], part: &str, level: usize) -> Vec<[u32; 3]> {
        let f = &self.figure;
        let Some(p) = f.part(part) else { return vec![] };
        p.levels[level]
            .iter()
            .filter(|t| shown[self.with[joint_of(f, t)]])
            .copied()
            .collect()
    }

    /// Where the parts of a (posed) model take the joints: one matrix each.
    pub fn moves(&self, m: &Model) -> Vec<Mat4> {
        let mut out: Vec<Mat4> = Vec::new();
        for (j, p) in self.figure.joints.iter().zip(&self.part) {
            out.push(match p {
                Some(p) => {
                    let part = &m.parts[*p];
                    let mut frame = part.frame;
                    if part.side == "l" {
                        frame *= Affine3A::from_scale(Vec3::new(1.0, 1.0, -1.0));
                    }
                    Mat4::from(frame) * j.undo
                }
                None => j.parent.map_or(Mat4::IDENTITY, |u| out[u]),
            });
        }
        out
    }

    /// The corners with their normals and colours, after what the text
    /// raises, dents and paints on them. `finish`: with the style's light.
    pub fn corners(&self, m: &Model, finish: bool) -> (Vec<Vec3>, Vec<Vec3>, Vec<Paint>) {
        let f = &self.figure;
        let (mut at, normal) = f.posed(&self.moves(m));
        let rest = f.posed(&f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO)).1;
        let c = self.colours.map(|c| &m.colours[c]);
        let mut paint = vec![Paint::default(); at.len()];
        let mut used = vec![false; at.len()];
        let mut skin = vec![false; at.len()];
        // The skin shares corners with what shows beside a suit.
        for p in self
            .drawn()
            .chain(self.outfit.is_some().then_some("lashes"))
            .filter_map(|n| f.part(n))
        {
            for i in p.levels[0].iter().flatten().map(|i| *i as usize) {
                let Some(rgb) = tint(&p.name, rest[i].x, c.map(|c| c.rgb)) else {
                    continue;
                };
                let of = match p.name.as_str() {
                    "bare" | "skin" | "lashes" => c[0],
                    "tights" => c[1],
                    _ => c[2],
                };
                // Who is dressed has the ring of the eyes as a shape of its own.
                let rgb = if p.name == "eye" && self.outfit.is_some() {
                    WHITE * 0.94
                } else {
                    rgb
                };
                let own = self.outfit.as_ref().and_then(|o| o.tint.get(i));
                let rgb = own.filter(|_| p.name == "skin").copied().unwrap_or(rgb);
                used[i] = true;
                skin[i] = matches!(p.name.as_str(), "bare" | "skin" | "tights");
                paint[i] = Paint {
                    rgb,
                    rough: of.rough,
                    metal: of.metal,
                    glow: of.glow,
                    clear: 0.0,
                    surface: of.surface,
                    coat: Vec3::ZERO,
                    item: u32::MAX,
                };
            }
        }
        let mut own = m.clone();
        own.body = None;
        let mut has = vec![false; m.parts.len()];
        m.items.iter().filter(|i| i.word == WORD).for_each(|i| has[i.part] = true);
        own.items
            .retain(|i| i.word == WORD || has[i.part] && matches!(i.op, Op::Paint | Op::Press(_)));
        let works: Vec<(Vec3, Vec3)> = own.items.iter().filter(|i| i.word != WORD).map(Item::bounds).collect();
        if !works.is_empty() {
            let field = Field::new(&own);
            let todo: Vec<usize> = (0..at.len())
                .filter(|i| skin[*i] && works.iter().any(|(a, b)| (*a - at[*i]).max(at[*i] - *b).max_element() < 0.03))
                .collect();
            let new = spread(todo.chunks(200).collect(), |t| {
                t.iter()
                    .map(|&i| {
                        let (up, c) = field.worked(at[i], paint[i], self.limb_of(m, main_joint(f, i)));
                        (i, at[i] + normal[i] * up.clamp(-0.03, 0.03), c)
                    })
                    .collect::<Vec<_>>()
            });
            for (i, p, c) in new.into_iter().flatten() {
                at[i] = p;
                paint[i] = c;
            }
        }
        if finish && m.style.values != crate::style::Style::default().values {
            let field = Field::new(m);
            let todo: Vec<usize> = (0..at.len()).filter(|i| used[*i]).collect();
            let new = spread(todo.chunks(200).collect(), |t| {
                t.iter().map(|&i| (i, field.finish(paint[i], at[i], normal[i]))).collect::<Vec<_>>()
            });
            for (i, c) in new.into_iter().flatten() {
                paint[i] = c;
            }
        }
        (at, normal, paint)
    }

    /// How far below the skin the parts' joints lie at rest: the solid
    /// pieces meet there, so the pieces themselves cannot tell.
    pub fn depths(&self, m: &Model) -> Vec<f32> {
        let f = &self.figure;
        let at = f.posed(&f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO)).0;
        let skins = self.skins(m, &at);
        let mut out = vec![0.0; m.parts.len()];
        for p in self.part.iter().flatten() {
            if let Some((d, ..)) = skins[limb(m, *p)].1.nearest(m.parts[*p].joint()) {
                out[*p] = d;
            }
        }
        out
    }

    /// The skin by limbs, for corners `at` of the figure: the trunk with
    /// head and legs, then each arm (see [`limb`]).
    pub fn skins(&self, m: &Model, at: &[Vec3]) -> Vec<(Vec<[u32; 3]>, Skin)> {
        let f = &self.figure;
        // What is seen: the suit stands off the skin in places.
        let shown = self.shown(m);
        let all: Vec<_> = flesh(self.bare()).iter().flat_map(|n| self.faces(&shown, n, 0)).collect();
        (0..3)
            .map(|k| {
                let upper = ["", "arm_l", "arm_r"][k];
                let on = |t: &&[u32; 3]| {
                    let j = joint_of(f, t);
                    limb(m, self.part[j].unwrap_or(0)) == k || f.joints[j].name == upper
                };
                let faces: Vec<[u32; 3]> = all.iter().filter(on).copied().collect();
                let skin = Skin::new(
                    at.to_vec(),
                    faces.iter().map(|t| t.map(|i| (i, 0))).collect(),
                    vec![[0; 3]],
                    0.0,
                    180.0,
                );
                (faces, skin)
            })
            .collect()
    }

    /// Moves cloth that lies in the body or too close to it out over the
    /// skin, each clinging part a little outside the one before.
    pub fn fit(&self, m: &Model, mesh: &mut Mesh) -> bool {
        let mut n = 0;
        let layer: Vec<Option<f32>> = m
            .parts
            .iter()
            .map(|p| {
                p.cling.then(|| {
                    n += 1;
                    0.003 + 0.004 * n.min(8) as f32
                })
            })
            .collect();
        if n == 0 {
            return false;
        }
        let (at, normal) = self.figure.posed(&self.moves(m));
        let skins = self.skins(m, &at);
        let cloth = self.cloth(m);
        let mut todo: HashMap<u32, (usize, bool)> = HashMap::new();
        for (t, v) in mesh.faces.iter().enumerate() {
            let part = mesh.part[t] as usize;
            if layer[part].is_some() {
                let out = mesh.normal(t);
                for i in v {
                    todo.entry(*i).or_insert_with(|| {
                        let near = skins[limb(m, part)].1.nearest(mesh.at[*i as usize]);
                        let way = near.map_or(Vec3::Y, |(_, f, _)| normal[skins[limb(m, part)].0[f][0] as usize]);
                        (part, out.dot(way) >= 0.0)
                    });
                }
            }
        }
        let todo: Vec<(u32, (usize, bool))> = todo.into_iter().collect();
        let places = &mesh.at;
        let new = spread(todo.chunks(500).collect(), |c| {
            c.iter()
                .filter_map(|(i, (part, outer))| {
                    let p = places[*i as usize];
                    let (faces, skin) = &skins[limb(m, *part)];
                    let (far, f, w) = skin.nearest(p)?;
                    let v = faces[f].map(|i| i as usize);
                    let mix = |a: &[Vec3]| a[v[0]] * w.x + a[v[1]] * w.y + a[v[2]] * w.z;
                    let (on, way) = (mix(&at), mix(&normal).normalize_or(Vec3::Y));
                    let up = (p - on).dot(way);
                    let want = layer[*part]? + if *outer { 0.003 } else { 0.0 };
                    let mut to = if up < want && far < 0.08 { p + way * (want - up) } else { p };
                    // Over what is worn there, by as much as things lie
                    // over each other.
                    let over = cloth.as_ref().and_then(|c| c.over(limb(m, *part), to, 0.06));
                    if let Some((up, out)) = over.filter(|o| o.1.dot(way) > 0.3) {
                        let want = want - 0.005;
                        to += out * (want - up).max(0.0);
                    }
                    (to != p).then_some((*i, to))
                })
                .collect::<Vec<_>>()
        });
        // Corners at one place stay together, or a seam would open there: all
        // go with the one that is moved the farthest.
        let key = |p: Vec3| p.to_array().map(|v| (v * 1e5).round() as i32);
        let mut goes: HashMap<[i32; 3], (f32, Vec3)> = HashMap::new();
        for (i, p) in new.into_iter().flatten() {
            let was = mesh.at[i as usize];
            let far = p.distance(was);
            let e = goes.entry(key(was)).or_insert((far, p));
            if far > e.0 {
                *e = (far, p);
            }
        }
        for p in &mut mesh.at {
            if let Some((_, to)) = goes.get(&key(*p)) {
                *p = *to;
            }
        }
        true
    }

    /// The body as faces, bent as the model stands.
    pub fn mesh(&self, m: &Model, finish: bool) -> Mesh {
        let (at, _, paint) = self.corners(m, finish);
        let mut o = Mesh {
            at,
            paint,
            ..Mesh::default()
        };
        let shown = self.shown(m);
        for name in self.drawn() {
            for t in self.faces(&shown, name, 0) {
                let hidden = |i: &u32| self.outfit.as_ref().is_some_and(|o| o.hides.get(*i as usize) == Some(&true));
                if t.iter().all(hidden) {
                    continue;
                }
                o.faces.push(t);
                o.part.push(self.part_of(joint_of(&self.figure, &t)) as u32);
                o.crease.push(180.0);
            }
        }
        if let Some(worn) = self.worn(m, finish) {
            o.add(&worn);
        }
        o
    }
}

/// Paint on a hand goes on its fingers' own pieces too, as on the skin.
pub fn paint_small(m: &mut Model) {
    let Some(body) = m.body.clone() else { return };
    let mut goes: Vec<(usize, usize)> = Vec::new();
    for (j, p) in body.part.iter().enumerate() {
        if let Some(p) = p {
            let on = body.limb_of(m, j);
            if on != *p {
                goes.push((on, *p));
            }
        }
    }
    let body_there = |m: &Model, p: usize| m.items.iter().any(|i| i.part == p && i.word == WORD);
    goes.retain(|g| body_there(m, g.0) && body_there(m, g.1));
    let mut out = Vec::with_capacity(m.items.len());
    for i in std::mem::take(&mut m.items) {
        if i.op == Op::Paint {
            out.extend(goes.iter().filter(|g| g.0 == i.part).map(|g| Item { part: g.1, ..i.clone() }));
        }
        out.push(i);
    }
    m.items = out;
}

/// The model without the solid pieces of its body.
pub fn without(m: &Model) -> Model {
    let mut m = m.clone();
    m.items.retain(|i| i.word != WORD);
    m.body = None;
    m
}
