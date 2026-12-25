//! A real human body in a model: every joint of the figure is a part, and
//! the body is there twice, as solid pieces that turn with their joints
//! (for voxels and measures) and as one skin that bends (for faces).

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Affine3A, Mat4, Vec3};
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
    /// By corner of the figure: under cloth, not seen.
    pub hides: Vec<bool>,
}

impl Outfit {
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
fn main_joint(f: &Figure, i: usize) -> usize {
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

const WHITE: Vec3 = Vec3::new(0.90, 0.88, 0.85);

/// The colour of one corner of the figure's part `name`.
fn tint(name: &str, front: f32, c: [Vec3; 3]) -> Option<Vec3> {
    Some(match name {
        "bare" => c[0],
        "tights" => c[1],
        "lashes" => Vec3::new(0.12, 0.09, 0.07),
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

/// The solid pieces of a body, joint by joint: colour (0 skin, 1 suit, 2
/// eye) and shape, seen from the joint.
pub fn pieces(f: &Figure, colours: [Vec3; 3]) -> Vec<(usize, usize, Shape)> {
    let m = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
    let (at, normal) = f.posed(&m);
    let mut out = Vec::new();
    // Skin and suit together are the solid body.
    for (names, kind) in [(&["bare", "tights"][..], 0), (&["eye"][..], 2)] {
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
                    let c = tint(&p.name, normal[i].x, colours).unwrap_or(WHITE);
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
    vec![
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
    ]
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

/// Puts an outfit on the model's person. `bare`: the skin shows where
/// nothing covers it; otherwise a plain suit does.
pub fn put_on(m: &mut Model, outfit: Outfit, bare: bool) {
    let Some(body) = &mut m.body else { return };
    body.outfit = Some(Arc::new(outfit));
    if bare {
        body.colours[1] = body.colours[0];
    }
    let body = body.clone();
    // The solid pieces have their colours in them.
    for (j, kind, shape) in pieces(&body.figure, body.colours.map(|c| m.colours[c].rgb)) {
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
        let (at, normal) = o.posed(&self.moves(m));
        let mut paint = o.paint.clone();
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
            part: faces.iter().map(|t| self.part_of(o.joint_of(t)) as u32).collect(),
            crease: vec![180.0; faces.len()],
            at,
            paint,
            faces,
        })
    }

    /// The layer of each face of [`Self::worn`].
    pub fn layers(&self, m: &Model) -> Vec<u32> {
        let Some(o) = &self.outfit else { return Vec::new() };
        let shown = self.shown(m);
        let on = o.faces.iter().enumerate().filter(|(_, t)| shown[self.with[o.joint_of(t)]]);
        on.map(|(i, _)| o.layer.get(i).copied().unwrap_or(0)).collect()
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
        for p in &f.parts {
            for i in p.levels[0].iter().flatten().map(|i| *i as usize) {
                let Some(rgb) = tint(&p.name, rest[i].x, c.map(|c| c.rgb)) else {
                    continue;
                };
                let of = match p.name.as_str() {
                    "bare" | "lashes" => c[0],
                    "tights" => c[1],
                    _ => c[2],
                };
                used[i] = true;
                skin[i] = matches!(p.name.as_str(), "bare" | "tights");
                paint[i] = Paint {
                    rgb,
                    rough: of.rough,
                    metal: of.metal,
                    glow: of.glow,
                    clear: 0.0,
                    surface: of.surface,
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
        let all = [self.faces(&shown, "bare", 0), self.faces(&shown, "tights", 0)].concat();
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
                    (up < want && far < 0.08).then(|| (*i, p + way * (want - up)))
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
        for name in ["bare", "tights", "eye", "lashes"] {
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
