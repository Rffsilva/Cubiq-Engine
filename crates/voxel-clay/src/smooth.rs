//! A model as one smooth jointed skin: few faces with fine pictures laid on
//! them, every corner bound to the joints it bends with, and coarser copies
//! for farther away. This is what `output smooth` is drawn from, and what
//! goes into a GLB file for other programs.

use std::collections::HashMap;

use glam::{Affine3A, Mat4, Vec2, Vec3, Vec4};
use serde_json::{Value, json};

use crate::bake::{Baked, bake_from};
use crate::field::Paint;
use crate::mesh::Fine;
use crate::model::Model;
use crate::original::weld;

#[derive(Clone, Debug)]
pub struct Joint {
    /// The part's name: "arm_l".
    pub name: String,
    pub parent: Option<usize>,
    /// From the parent's joint at rest.
    pub at: Vec3,
    /// From where the corners are to the joint's own space at rest.
    pub undo: Mat4,
}

#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub at: Vec3,
    pub normal: Vec3,
    /// Along the picture's u; the fourth number is the side of v.
    pub tangent: Vec4,
    pub uv: Vec2,
    pub joint: [u8; 4],
    pub weight: [f32; 4],
}

/// What a set of faces is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub rough: f32,
    pub metal: f32,
    pub glow: f32,
    /// How much light goes through.
    pub clear: f32,
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub look: Look,
    /// Finest first: near, room, street, far.
    pub levels: [Vec<[u32; 3]>; 4],
}

/// Everything Clay's own shapes make. The human body, if the text starts
/// from one, is `Model::body`: it brings its own faces, on the same joints.
#[derive(Clone, Debug, Default)]
pub struct Smooth {
    pub joints: Vec<Joint>,
    pub corners: Vec<Corner>,
    pub pieces: Vec<Piece>,
    pub width: usize,
    pub height: usize,
    /// sRGB, three bytes a dot.
    pub colour: Vec<u8>,
    /// How the surface leans against the faces: along the tangent, along
    /// the picture's v, and out.
    pub lean: Vec<u8>,
    /// Openness to light, roughness, metal.
    pub shine: Vec<u8>,
    /// How much light goes through, one byte a dot.
    pub clear: Vec<u8>,
}

/// How much work to put in.
#[derive(Clone, Copy, Debug)]
pub struct Care {
    /// Faces of the finest copy.
    pub faces: usize,
    /// Dots along the finest copy's picture.
    pub dots: usize,
    /// How many copies, each coarser than the last: 4 for a game, 1 for a
    /// file to look at.
    pub copies: usize,
}

impl Default for Care {
    fn default() -> Self {
        Care {
            faces: 32_000,
            dots: 2048,
            copies: 4,
        }
    }
}

/// Widths a smooth model's picture may have (`output smooth size=`).
pub const SMOOTH_SIZES: [usize; 5] = [256, 512, 1024, 2048, 4096];

impl Care {
    /// Enough for this model: a cup needs less than a dragon. People and
    /// creatures are looked at closely; things get pictures by their size
    /// (a picture of 2048 dots costs about 60 MB while drawn, one of 1024 a
    /// quarter of that). `output smooth size= faces=` choose for themselves.
    pub fn fit(m: &Model) -> Self {
        let f = crate::field::Field::new(m);
        let long = (f.hi - f.lo).max_element();
        let by_size = if m.alive() {
            Care::default()
        } else if long <= 0.5 {
            Care {
                faces: 10_000,
                dots: 1024,
                ..Care::default()
            }
        } else if long <= 2.5 {
            Care {
                faces: 18_000,
                dots: 1024,
                ..Care::default()
            }
        } else {
            // Houses and lorries have many small parts.
            Care {
                faces: 48_000,
                ..Care::default()
            }
        };
        Care {
            faces: m.smooth_faces.unwrap_or(by_size.faces),
            dots: m.smooth_size.unwrap_or(by_size.dots),
            ..by_size
        }
    }
}

/// The joints of a model: one a part, those of a body first bound as the
/// body is.
pub fn joints(m: &Model) -> Vec<Joint> {
    let mut out: Vec<Joint> = m
        .parts
        .iter()
        .map(|p| Joint {
            name: p.name.clone(),
            parent: p.parent,
            at: p.joint() - p.parent.map_or(Vec3::ZERO, |u| m.parts[u].joint()),
            undo: Mat4::from_translation(-p.joint()),
        })
        .collect();
    if let Some(b) = &m.body {
        for (j, p) in b.figure.joints.iter().zip(&b.part) {
            if let Some(p) = p {
                out[*p].undo = j.undo;
            }
        }
    }
    out
}

type Bound = ([u8; 4], [f32; 4]);

/// The four strongest of many shares, adding up to one.
fn strongest(mut v: Vec<(usize, f32)>) -> Bound {
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(4);
    v.retain(|x| x.1 > 0.004);
    let all: f32 = v.iter().map(|x| x.1).sum::<f32>().max(1e-9);
    let mut out = ([0u8; 4], [0.0f32; 4]);
    for (i, (j, w)) in v.into_iter().enumerate() {
        out.0[i] = j as u8;
        out.1[i] = w / all;
    }
    out
}

/// Lets go of what only happens to touch at rest: a hand on the thigh. The
/// corners there get one place for each limb.
fn apart(at: Vec<Vec3>, tri: Vec<[u32; 3]>, part: impl Fn(usize) -> usize, m: &Model) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let up = |i: usize| m.parts[i].parent;
    // One hangs on the other, or both on the same.
    let kin = |a: usize, b: usize| {
        a == b
            || up(a) == Some(b)
            || up(b) == Some(a)
            || up(a).is_some() && up(a) == up(b)
            || up(a).and_then(up) == Some(b)
            || up(b).and_then(up) == Some(a)
    };
    let mut meets: Vec<Vec<usize>> = vec![Vec::new(); at.len()];
    for (t, v) in tri.iter().enumerate() {
        for i in v {
            let l = &mut meets[*i as usize];
            if !l.contains(&part(t)) {
                l.push(part(t));
            }
        }
    }
    let mut places = at.clone();
    // For each corner and part: which of its places.
    let mut home: Vec<Vec<(usize, u32)>> = Vec::with_capacity(at.len());
    for (i, parts) in meets.iter().enumerate() {
        let mut set: Vec<usize> = (0..parts.len()).collect();
        for a in 0..parts.len() {
            for b in 0..a {
                if kin(parts[a], parts[b]) {
                    let (x, y) = (set[a], set[b]);
                    set.iter_mut().filter(|s| **s == x).for_each(|s| *s = y);
                }
            }
        }
        let mut id: Vec<(usize, u32)> = Vec::new();
        let mut out = Vec::new();
        for (k, s) in set.iter().enumerate() {
            let place = match id.iter().find(|x| x.0 == *s) {
                Some(x) => x.1,
                None if id.is_empty() => i as u32,
                None => {
                    places.push(at[i]);
                    places.len() as u32 - 1
                }
            };
            id.push((*s, place));
            out.push((parts[k], place));
        }
        home.push(out);
    }
    let tri = tri
        .iter()
        .enumerate()
        .map(|(t, v)| v.map(|i| home[i as usize].iter().find(|h| h.0 == part(t)).map_or(i, |h| h.1)))
        .collect();
    (places, tri)
}

/// Which joints each corner of `b` bends with. Faces that hang together
/// share their joints over a stretch about as long as the limb is thick;
/// what only touches stays stiff. `cloth`: what clings goes with the skin.
fn bind(b: &Baked, m: &Model, own: &[usize], cloth: bool) -> Vec<[Bound; 3]> {
    let (at, tri) = weld(&b.mesh);
    let (at, tri) = apart(at, tri, |t| own[b.mesh.part[t] as usize], m);
    let mut shares: Vec<Vec<(usize, f32)>> = vec![Vec::new(); at.len()];
    let mut beside: Vec<Vec<u32>> = vec![Vec::new(); at.len()];
    for (t, v) in tri.iter().enumerate() {
        let part = own[b.mesh.part[t] as usize];
        for k in 0..3 {
            let s = &mut shares[v[k] as usize];
            match s.iter_mut().find(|s| s.0 == part) {
                Some(s) => s.1 += 1.0,
                None => s.push((part, 1.0)),
            }
            beside[v[k] as usize].extend([v[(k + 1) % 3], v[(k + 2) % 3]]);
        }
    }
    for s in &mut shares {
        let all: f32 = s.iter().map(|s| s.1).sum();
        s.iter_mut().for_each(|s| s.1 /= all.max(1.0));
    }
    for b in &mut beside {
        b.sort_unstable();
        b.dedup();
    }
    // How thick it is where two parts meet: the seam's corners around it.
    let mut seams: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (i, s) in shares.iter().enumerate().filter(|s| s.1.len() == 2) {
        seams.entry((s[0].0.min(s[1].0), s[0].0.max(s[1].0))).or_default().push(i);
    }
    let mut reach = vec![0.0f32; at.len()];
    let mut steps = 0.0f32;
    for on in seams.into_values() {
        let mid = on.iter().map(|i| at[*i]).sum::<Vec3>() / on.len() as f32;
        let r = on.iter().map(|i| at[*i].distance(mid)).sum::<f32>() / on.len() as f32;
        for i in 0..at.len() {
            if at[i].distance(mid) < r * 2.2 {
                reach[i] = reach[i].max(r);
            }
        }
        let long: f32 = on
            .iter()
            .flat_map(|i| beside[*i].iter().map(|k| at[*k as usize].distance(at[*i])))
            .sum::<f32>()
            / on.iter().map(|i| beside[*i].len()).sum::<usize>().max(1) as f32;
        steps = steps.max((r * 0.45 / long.max(1e-6)).powi(2));
    }
    let todo: Vec<usize> = (0..at.len()).filter(|i| reach[*i] > 0.0).collect();
    even(&mut shares, &beside, &todo, steps.ceil().clamp(0.0, 120.0) as usize);
    // Cloth on a body bends as the skin under it does.
    if let Some(body) = m.body.as_ref().filter(|_| cloth && m.parts.iter().any(|p| p.cling)) {
        let f = &body.figure;
        let rest = f.posed(&f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO)).0;
        let skins = body.skins(m, &rest);
        let limb = |i: usize| crate::body::limb(m, i);
        let mut todo: Vec<(usize, usize)> = tri
            .iter()
            .enumerate()
            .filter(|(t, _)| m.parts[b.mesh.part[*t] as usize].cling)
            .flat_map(|(t, v)| v.map(|i| (i as usize, limb(b.mesh.part[t] as usize))))
            .collect();
        todo.sort_unstable();
        todo.dedup_by_key(|t| t.0);
        let mut close: Vec<(usize, f32, Vec<(usize, f32)>)> = Vec::new();
        for (i, k) in &todo {
            let (faces, skin) = &skins[*k];
            let Some((far, face, w)) = skin.nearest(at[*i]) else { continue };
            let mut all: Vec<(usize, f32)> = Vec::new();
            for (c, w) in faces[face].iter().zip(w.to_array()) {
                for a in 0..4 {
                    let part = body.part[f.joint[*c as usize][a] as usize].unwrap_or(0);
                    let w = w * f.weight[*c as usize][a];
                    match all.iter_mut().find(|x| x.0 == part) {
                        Some(x) => x.1 += w,
                        None => all.push((part, w)),
                    }
                }
            }
            close.push((*i, 1.0 - ((far - 0.015) / 0.035).clamp(0.0, 1.0), all.clone()));
            shares[*i] = all;
        }
        // A skirt hangs from one leg to the other without a jump.
        let todo: Vec<usize> = todo.into_iter().map(|t| t.0).collect();
        let (mut long, mut n) = (0.0, 0);
        for i in &todo {
            long += beside[*i].iter().map(|k| at[*k as usize].distance(at[*i])).sum::<f32>();
            n += beside[*i].len();
        }
        let steps = (0.05 / (long / n.max(1) as f32).max(1e-4)).powi(2);
        even(&mut shares, &beside, &todo, steps.ceil().min(150.0) as usize);
        // Where it lies on the skin it goes exactly with it.
        for (i, t, skin) in close.into_iter().filter(|c| c.1 > 0.0) {
            let s = &mut shares[i];
            s.iter_mut().for_each(|s| s.1 *= 1.0 - t);
            for (j, w) in skin {
                match s.iter_mut().find(|s| s.0 == j) {
                    Some(s) => s.1 += w * t,
                    None => s.push((j, w * t)),
                }
            }
        }
    }
    tri.iter().map(|v| v.map(|i| strongest(shares[i as usize].clone()))).collect()
}

/// Spreads the shares of the corners `todo` among their neighbours.
fn even(shares: &mut [Vec<(usize, f32)>], beside: &[Vec<u32>], todo: &[usize], steps: usize) {
    for _ in 0..steps {
        let was = &*shares;
        let new = crate::mesh::spread(todo.chunks(2000).collect(), |c| {
            c.iter()
                .map(|&i| {
                    let n = beside[i].len().max(1) as f32;
                    let mut out: Vec<(usize, f32)> = was[i].iter().map(|s| (s.0, s.1 * 0.5)).collect();
                    for k in &beside[i] {
                        for (j, w) in &was[*k as usize] {
                            match out.iter_mut().find(|o| o.0 == *j) {
                                Some(o) => o.1 += w * 0.5 / n,
                                None => out.push((*j, w * 0.5 / n)),
                            }
                        }
                    }
                    out.retain(|o| o.1 > 1e-4);
                    out
                })
                .collect::<Vec<_>>()
        });
        for (i, s) in todo.iter().zip(new.into_iter().flatten()) {
            shares[*i] = s;
        }
    }
}

/// The faces' own frame at a corner.
fn frame(b: &Baked, t: usize) -> [Vec4; 3] {
    let [p, q, r] = b.mesh.corners(t);
    let [a, c, d] = b.uv[t];
    let (e, f, g, h) = (q - p, r - p, c - a, d - a);
    let k = g.perp_dot(h);
    let s = if k < 0.0 { -1.0 } else { 1.0 };
    let (u, v) = ((e * h.y - f * g.y) * s, (f * g.x - e * h.x) * s);
    b.normals[t].map(|n| {
        let x = (u - n * n.dot(u)).normalize_or(n.any_orthonormal_vector());
        x.extend(if n.cross(x).dot(v) < 0.0 { -1.0 } else { 1.0 })
    })
}

/// The picture's normals against the faces, so that they turn with them.
fn lean(b: &Baked, frames: &[[Vec4; 3]]) -> Vec<u8> {
    let n = b.size;
    let mut out = vec![0u8; n * n * 3];
    let mut has = vec![false; n * n];
    let mut put = |x: usize, y: usize, v: Vec3| {
        let i = y * n + x;
        out[i * 3..i * 3 + 3].copy_from_slice(&v.to_array().map(|v| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8));
        has[i] = true;
    };
    for t in 0..b.mesh.faces.len() {
        let q = b.uv[t].map(|u| u * n as f32);
        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
        if area.abs() < 1e-9 {
            continue;
        }
        let (lo, hi) = (q[0].min(q[1]).min(q[2]).floor(), q[0].max(q[1]).max(q[2]).ceil());
        for y in lo.y.max(0.0) as usize..(hi.y as usize).min(n) {
            for x in lo.x.max(0.0) as usize..(hi.x as usize).min(n) {
                let s = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w1 = (s - q[0]).perp_dot(q[2] - q[0]) / area;
                let w2 = (q[1] - q[0]).perp_dot(s - q[0]) / area;
                let w = [1.0 - w1 - w2, w1, w2];
                if w.iter().any(|w| *w < -1e-4) {
                    continue;
                }
                let mix = |v: [Vec3; 3]| (v[0] * w[0] + v[1] * w[1] + v[2] * w[2]).normalize_or(Vec3::Y);
                let out = mix(b.normals[t]);
                let u = mix(frames[t].map(|f| f.truncate()));
                let v = out.cross(u) * frames[t][0].w;
                let i = (y * n + x) * 3;
                let d = Vec3::new(b.normal[i] as f32, b.normal[i + 1] as f32, b.normal[i + 2] as f32) / 127.5 - 1.0;
                put(x, y, Vec3::new(d.dot(u), d.dot(v), d.dot(out).max(0.05)).normalize_or(Vec3::Z));
            }
        }
    }
    // A few dots past the edges, then flat.
    let mut edge: Vec<usize> = (0..n * n).filter(|i| has[*i]).collect();
    for _ in 0..12 {
        let mut new = Vec::new();
        for i in edge {
            let (x, y) = (i % n, i / n);
            for (ok, j) in [
                (x > 0, i.wrapping_sub(1)),
                (x + 1 < n, i + 1),
                (y > 0, i.wrapping_sub(n)),
                (y + 1 < n, i + n),
            ] {
                if ok && !has[j] {
                    has[j] = true;
                    out.copy_within(i * 3..i * 3 + 3, j * 3);
                    new.push(j);
                }
            }
        }
        edge = new;
    }
    for i in (0..n * n).filter(|i| !has[*i]) {
        out[i * 3..i * 3 + 3].copy_from_slice(&[128, 128, 255]);
    }
    out
}

/// Rough, metal, glowing, and how clear in twentieths.
type Kind = (u8, bool, bool, u8);

/// A piece of face `t`: its corners as shares of the face's.
type Cut = ([Vec3; 3], Kind);

/// Cuts a face up where metal or light begins in the middle of it, as each
/// piece of a model has one kind of surface.
fn pieces(b: &Baked, t: usize, at: [Vec3; 3], deep: u32, out: &mut Vec<Cut>) {
    let mid = |i: usize, j: usize| (at[i] + at[j]) * 0.5;
    let all = (at[0] + at[1] + at[2]) / 3.0;
    let spots = [all, mid(0, 1), mid(1, 2), mid(2, 0)]
        .into_iter()
        .chain(at)
        // Dots on an edge may be a neighbour's.
        .map(|w| b.look(t, (w * 0.94 + all * 0.06).to_array()).0);
    let (mut rough, mut metal, mut glow, mut n) = (0.0, 0, 0, 0);
    let (mut clear, mut through) = (0, 0.0f32);
    for p in spots {
        rough += p.rough;
        metal += (p.metal > 0.5) as usize;
        glow += (p.glow > 0.25) as usize;
        clear += (p.clear > 0.02) as usize;
        // Dots beside the edge of a glass are part of what it is.
        through = p.clear.max(through);
        n += 1;
    }
    let long = {
        let q = at.map(|w| b.uv[t][0] * w.x + b.uv[t][1] * w.y + b.uv[t][2] * w.z);
        (0..3).map(|k| q[k].distance(q[(k + 1) % 3])).fold(0.0, f32::max) * b.size as f32
    };
    let mixed = |k: usize| k != 0 && k != n;
    if deep > 0 && long > 6.0 && (mixed(metal) || mixed(glow) || mixed(clear)) {
        let (p, q, r) = (mid(0, 1), mid(1, 2), mid(2, 0));
        for at in [[at[0], p, r], [p, at[1], q], [r, q, at[2]], [p, q, r]] {
            pieces(b, t, at, deep - 1, out);
        }
        return;
    }
    let kind = ((rough / n as f32).clamp(0.0, 0.99) * 12.0) as u8;
    let through = if clear * 2 > n {
        (through * 20.0).round().max(1.0) as u8
    } else {
        0
    };
    out.push((at, (kind, metal * 2 > n, glow * 2 > n, through)));
}

/// Is `p` this part, or does it hang on it?
fn on(m: &Model, mut p: usize, part: usize) -> bool {
    while p != part {
        match m.parts[p].parent {
            Some(u) => p = u,
            None => return false,
        }
    }
    true
}

/// What a part is, however it is written: "arm" for "arm_r" and "arm3_l".
fn kind(p: &crate::model::Part) -> &str {
    let s = p.stem.as_str();
    s.strip_suffix("_l")
        .or(s.strip_suffix("_r"))
        .unwrap_or(s)
        .trim_end_matches(|c: char| c.is_ascii_digit())
}

/// What lies against something else has no surface there, and a hole when it
/// moves away. So arms that hang down are worked out held away from the
/// body: for each part, how it is moved for that. None without such arms.
fn lift(rest: &Model) -> Option<Vec<Affine3A>> {
    let mut out = vec![Affine3A::IDENTITY; rest.parts.len()];
    let arms: Vec<usize> = (0..rest.parts.len())
        .filter(|a| {
            let p = &rest.parts[*a];
            let low = (0..rest.parts.len())
                .find(|i| rest.parts[*i].parent == Some(*a) && matches!(kind(&rest.parts[*i]), "elbow" | "hand" | "arm_twist"));
            let way = low.map_or(Vec3::ZERO, |l| (rest.parts[l].joint() - p.joint()).normalize_or_zero());
            kind(p) == "arm" && way.y < -0.7
        })
        .collect();
    if arms.is_empty() {
        return None;
    }
    for side in [1.0, -1.0] {
        let mut arms: Vec<usize> = arms
            .iter()
            .copied()
            .filter(|a| (rest.parts[*a].joint().z < 0.0) == (side > 0.0))
            .collect();
        // More arms on a side are fanned out, the highest the farthest.
        arms.sort_by(|a, b| rest.parts[*a].joint().y.total_cmp(&rest.parts[*b].joint().y));
        for (n, a) in arms.into_iter().enumerate() {
            let j = rest.parts[a].joint();
            let turn =
                Affine3A::from_translation(j) * Affine3A::from_rotation_x(side * (0.7 + 0.5 * n as f32)) * Affine3A::from_translation(-j);
            for i in (0..out.len()).filter(|i| on(rest, *i, a)) {
                out[i] = turn;
            }
        }
    }
    Some(out)
}

/// Moves each part of a model.
fn moved(m: &Model, by: &[Affine3A]) -> Model {
    let mut m = m.clone();
    for i in &mut m.items {
        i.place(by[i.part] * i.frame);
    }
    for (p, t) in m.parts.iter_mut().zip(by) {
        p.frame = *t * p.frame;
    }
    m
}

/// Works the model out at rest. Takes seconds to a minute.
pub fn smooth(model: &Model, care: Care) -> Result<Smooth, String> {
    let mut m = model.clone();
    m.poses.clear();
    m.figures.clear();
    if m.parts.len() > 256 {
        return Err(format!("a smooth model has at most 256 joints, and this one has {}", m.parts.len()));
    }
    let mut out = Smooth {
        joints: joints(&m),
        ..Smooth::default()
    };
    let mut rest = crate::body::without(&m);
    // People look at heads and hands: these get more faces and more dots.
    for i in 0..rest.parts.len() {
        let own = matches!(kind(&rest.parts[i]), "head" | "hand");
        let up = rest.parts[i].parent.map_or(1.0, |p| rest.parts[p].care);
        if rest.parts[i].care == 1.0 {
            rest.parts[i].care = if own { up.max(3.0) } else { up };
        }
        // Cloth is thin, and its hem is a line people see.
        if rest.parts[i].cling && rest.parts[i].detail == 1.0 {
            rest.parts[i].detail = 2.5;
            rest.parts[i].care = rest.parts[i].care.max(1.6);
        }
    }
    if crate::mesh::is_empty(&rest) {
        return Ok(out);
    }
    // The faces of the finest copy decide how much each thing needs.
    let own: Vec<usize> = (0..m.parts.len()).collect();
    let forth: Vec<Mat4> = out
        .joints
        .iter()
        .zip(&m.parts)
        .map(|(j, p)| Mat4::from_translation(p.joint()) * j.undo)
        .collect();
    let n = care.dots.next_power_of_two().clamp(64, 4096);
    // The coarser copies' pictures stand in a row under the first.
    let copies = care.copies.clamp(1, 4);
    (out.width, out.height) = (n, if copies > 1 { n + n / 2 } else { n });
    let size = out.width * out.height * 3;
    (out.colour, out.lean, out.shine) = (vec![0; size], vec![128; size], vec![255; size]);
    out.clear = vec![0; size / 3];
    let mut looks: Vec<(Kind, usize)> = Vec::new();
    let lifted = lift(&rest);
    let shape = lifted.as_ref().map_or(rest.clone(), |by| moved(&rest, by));
    let mut from_x = 0;
    let mut full: Option<(f32, crate::mesh::Mesh)> = None;
    for level in 0..copies {
        let dots = n >> level;
        let faces = (care.faces as f32 * [1.0, 0.33, 0.1, 0.03][level]) as usize;
        let fine = Fine {
            finish: false,
            cells: [88.0, 88.0, 60.0, 40.0][level],
            ..Fine::default()
        };
        let known = full.take().filter(|f| f.0 == fine.cells);
        let known = known.unwrap_or_else(|| (fine.cells, crate::bake::all_faces(&shape, fine)));
        let mut b = bake_from(&shape, &known.1, faces.max(12), dots);
        full = Some(known);
        let mut frames: Vec<[Vec4; 3]> = (0..b.mesh.faces.len()).map(|t| frame(&b, t)).collect();
        let leans = lean(&b, &frames);
        if let Some(by) = &lifted {
            let bound = bind(&b, &shape, &own, false);
            let by: Vec<Mat4> = by.iter().map(|m| Mat4::from(*m)).collect();
            for t in 0..b.mesh.faces.len() {
                for k in 0..3 {
                    let (joint, weight) = bound[t][k];
                    let back = (0..4).fold(Mat4::ZERO, |s, a| s + by[joint[a] as usize] * weight[a]).inverse();
                    let at = &mut b.mesh.at[b.mesh.faces[t][k] as usize];
                    *at = back.transform_point3(*at);
                    let n = &mut b.normals[t][k];
                    *n = back.transform_vector3(*n).normalize_or(Vec3::Y);
                    let f = &mut frames[t][k];
                    *f = back.transform_vector3(f.truncate()).normalize_or(Vec3::X).extend(f.w);
                }
            }
        }
        if let Some(body) = &m.body
            && body.fit(&m, &mut b.mesh)
        {
            b.normals = b.mesh.normals();
            frames = (0..b.mesh.faces.len()).map(|t| frame(&b, t)).collect();
        }
        let (x0, y0) = if level == 0 { (0, 0) } else { (from_x, n) };
        if level > 0 {
            from_x += dots;
        }
        for y in 0..dots {
            let to = ((y0 + y) * n + x0) * 3;
            let row = y * dots * 3..(y + 1) * dots * 3;
            for (a, v) in [(&mut out.colour, &b.colour), (&mut out.lean, &leans), (&mut out.shine, &b.shine)] {
                a[to..to + dots * 3].copy_from_slice(&v[row.clone()]);
            }
            out.clear[to / 3..to / 3 + dots].copy_from_slice(&b.clear[y * dots..(y + 1) * dots]);
        }
        let bound = bind(&b, &m, &own, true);
        let mut known: HashMap<[u32; 13], u32> = HashMap::new();
        let mut cuts = Vec::new();
        let clears: Vec<u8> = m
            .colours
            .iter()
            .filter(|c| c.clear > 0.0)
            .map(|c| (c.clear * 20.0).round().max(1.0) as u8)
            .collect();
        for t in 0..b.mesh.faces.len() {
            cuts.clear();
            pieces(&b, t, [Vec3::X, Vec3::Y, Vec3::Z], 4, &mut cuts);
            // As clear as one of the colours, not something between two.
            for (_, k) in cuts.iter_mut().filter(|c| c.1.3 > 0) {
                k.3 = clears.iter().copied().min_by_key(|c| c.abs_diff(k.3)).unwrap_or(k.3);
            }
            for (at, kind) in &cuts {
                let v = at.map(|w| {
                    let w = w.to_array();
                    let (joint, weight) = match w.iter().position(|w| *w == 1.0) {
                        Some(k) => bound[t][k],
                        None => {
                            let mut all: Vec<(usize, f32)> = Vec::new();
                            for (b, w) in bound[t].iter().zip(w) {
                                for a in 0..4 {
                                    match all.iter_mut().find(|x| x.0 == b.0[a] as usize) {
                                        Some(x) => x.1 += b.1[a] * w,
                                        None => all.push((b.0[a] as usize, b.1[a] * w)),
                                    }
                                }
                            }
                            strongest(all)
                        }
                    };
                    let mix = |v: [Vec3; 3]| v[0] * w[0] + v[1] * w[1] + v[2] * w[2];
                    let uv = b.uv[t][0] * w[0] + b.uv[t][1] * w[1] + b.uv[t][2] * w[2];
                    let uv = (uv * dots as f32 + Vec2::new(x0 as f32, y0 as f32)) / Vec2::new(n as f32, out.height as f32);
                    let (at, normal) = (mix(b.mesh.corners(t)), mix(b.normals[t]).normalize_or(Vec3::Y));
                    let tangent = mix(frames[t].map(|f| f.truncate())).extend(frames[t][0].w);
                    // To where the body's corners are bound: arms half raised.
                    let back = (0..4).fold(Mat4::ZERO, |s, a| s + forth[joint[a] as usize] * weight[a]).inverse();
                    let mut id = [0u32; 13];
                    let own = at
                        .to_array()
                        .into_iter()
                        .chain(normal.to_array())
                        .chain(uv.to_array())
                        .chain(weight);
                    for (i, v) in own.enumerate() {
                        id[i] = v.to_bits();
                    }
                    id[12] = u32::from_le_bytes(joint);
                    *known.entry(id).or_insert_with(|| {
                        out.corners.push(Corner {
                            at: back.transform_point3(at),
                            normal: back.transform_vector3(normal).normalize_or(Vec3::Y),
                            tangent: back.transform_vector3(tangent.truncate()).normalize_or(Vec3::X).extend(tangent.w),
                            uv,
                            joint,
                            weight,
                        });
                        out.corners.len() as u32 - 1
                    })
                });
                let i = match looks.iter().find(|l| l.0 == *kind) {
                    Some(l) => l.1,
                    None => {
                        out.pieces.push(Piece {
                            look: Look {
                                rough: (kind.0 as f32 + 0.5) / 12.0,
                                metal: kind.1 as u8 as f32,
                                glow: kind.2 as u8 as f32,
                                clear: kind.3 as f32 / 20.0,
                            },
                            levels: Default::default(),
                        });
                        looks.push((*kind, out.pieces.len() - 1));
                        out.pieces.len() - 1
                    }
                };
                out.pieces[i].levels[level].push(v);
            }
        }
    }
    Ok(out)
}

/// What the joints do together to a corner.
fn blend(by: &[Mat4], joint: [u8; 4], weight: [f32; 4]) -> Mat4 {
    (0..4).fold(Mat4::ZERO, |s, a| s + by[joint[a] as usize] * weight[a])
}

impl Smooth {
    /// One matrix a joint, for corners as they are bound, when the parts of
    /// the model stand as in `posed`.
    pub fn moves(&self, model: &Model, posed: &Model) -> Vec<Mat4> {
        posed
            .parts
            .iter()
            .zip(&model.parts)
            .zip(&self.joints)
            .map(|((now, was), j)| {
                // What the part does to things at rest, then to its joint's space.
                let by: Affine3A = now.frame * was.frame.inverse();
                Mat4::from(by) * Mat4::from_translation(was.joint()) * j.undo
            })
            .collect()
    }

    /// The corners and normals when the joints are moved.
    pub fn posed(&self, by: &[Mat4]) -> Vec<(Vec3, Vec3)> {
        self.corners
            .iter()
            .map(|c| {
                let k = blend(by, c.joint, c.weight);
                (k.transform_point3(c.at), k.transform_vector3(c.normal).normalize_or(Vec3::Y))
            })
            .collect()
    }
}

/// Coloured faces by what they are made of: first what is no metal, then
/// metals from polished to dull. Without this armour would be grey plaster.
fn kinds(faces: &[[u32; 3]], paint: &[Paint]) -> Vec<(Value, Vec<[u32; 3]>)> {
    const STEPS: usize = 5;
    let mut out: Vec<Vec<[u32; 3]>> = vec![vec![]; STEPS + 1];
    for t in faces {
        let mean = |f: fn(&Paint) -> f32| t.iter().map(|i| f(&paint[*i as usize])).sum::<f32>() / 3.0;
        let k = if mean(|p| p.metal) > 0.5 {
            1 + ((mean(|p| p.rough) * STEPS as f32) as usize).min(STEPS - 1)
        } else {
            0
        };
        out[k].push(*t);
    }
    out.into_iter()
        .enumerate()
        .filter(|(k, f)| *k == 0 || !f.is_empty())
        .map(|(k, f)| {
            let rough = if k == 0 { 0.8 } else { (k as f32 - 0.5) / STEPS as f32 };
            (json!({"metallicFactor": (k > 0) as u8, "roughnessFactor": rough}), f)
        })
        .collect()
}

/// Packed harder than pictures to look at: these are kept in files.
fn png(width: usize, height: usize, rgb: Vec<u8>) -> Vec<u8> {
    png_of(png::ColorType::Rgb, width, height, &rgb)
}

fn png_of(kind: png::ColorType, width: usize, height: usize, dots: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, width as u32, height as u32);
    e.set_color(kind);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::High);
    let ok = e.write_header().and_then(|mut w| w.write_image_data(dots));
    debug_assert!(ok.is_ok());
    out
}

fn jpeg(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    use image::ImageEncoder;
    let e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    let ok = e.write_image(rgb, width as u32, height as u32, image::ExtendedColorType::Rgb8);
    debug_assert!(ok.is_ok());
    out
}

/// Numbers from 0 to 1 as bytes, adding up as they did.
fn unit_bytes(w: [f32; 4]) -> [u8; 4] {
    let mut b = w.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8);
    // Rounding may lose or add a little: the largest takes it.
    let sum: i32 = b.iter().map(|x| *x as i32).sum();
    if sum > 0 && sum != 255 {
        let k = (0..4).max_by_key(|i| b[*i]).unwrap_or(0);
        b[k] = (b[k] as i32 + 255 - sum).clamp(0, 255) as u8;
    }
    b
}

/// Small whole numbers that stand for fractions, as plain glTF allows for
/// weights and picture places (normals and tangents must stay floats).
fn quantized(o: &mut voxel_human::glb::File, bytes: Vec<u8>, count: usize, kind: &str, of: u32) -> usize {
    let slot = o.put(bytes, count, kind, of, Some(34962));
    o.slots[slot]["normalized"] = true.into();
    slot
}

/// All of a smooth model as one jointed GLB file, the body too: a mesh for
/// each piece, the coarser copies as `NAME.1` to `NAME.3` outside the scene.
/// `body`: a person's own body, and what they wear, too; false when someone
/// else draws those on the same joints.
/// `middle`: of the box that stands for the model elsewhere. It is written
/// as a note, with how the joints stand when the model takes its own pose.
pub fn glb(m: &Model, s: &Smooth, body: bool, middle: Option<Vec3>) -> Vec<u8> {
    file(m, s, body, middle, None)
}

/// The same for looking at: it stands as it is, without joints. Pose the
/// model before `s` is made from it.
pub fn still(m: &Model, s: &Smooth) -> Vec<u8> {
    file(m, s, false, None, Some(&s.moves(m, m)))
}

fn file(m: &Model, s: &Smooth, body: bool, middle: Option<Vec3>, still: Option<&[Mat4]>) -> Vec<u8> {
    use voxel_human::glb::{File, turn};
    let mut o = File::default();
    let list = |v: &mut dyn Iterator<Item = f32>| v.flat_map(f32::to_le_bytes).collect::<Vec<u8>>();
    let mut meshes: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = s
        .joints
        .iter()
        .enumerate()
        .map(|(i, j)| {
            let kids: Vec<usize> = (0..s.joints.len()).filter(|k| s.joints[*k].parent == Some(i)).collect();
            let mut v = json!({"name": j.name, "translation": turn(j.at).to_array()});
            if !kids.is_empty() {
                v["children"] = json!(kids);
            }
            v
        })
        .collect();
    let mut roots: Vec<usize> = (0..s.joints.len()).filter(|i| s.joints[*i].parent.is_none()).collect();
    let mut materials: Vec<Value> = Vec::new();
    let mut add = |o: &mut File, name: &str, attributes: &Value, levels: &[Vec<[u32; 3]>; 4], material: usize| {
        for (l, tris) in levels.iter().enumerate().filter(|l| !l.1.is_empty()) {
            let bytes = tris.iter().flatten().flat_map(|i| i.to_le_bytes()).collect();
            let list = o.put(bytes, tris.len() * 3, "SCALAR", 5125, Some(34963));
            let name = if l == 0 { name.to_string() } else { format!("{name}.{l}") };
            meshes.push(json!({"name": name, "primitives": [{"attributes": attributes, "indices": list, "material": material}]}));
            if l == 0 {
                roots.push(nodes.len());
            }
            let mut node = json!({"name": name, "mesh": meshes.len() - 1});
            if still.is_none() {
                node["skin"] = 0.into();
            }
            nodes.push(node);
        }
    };
    let corners = |o: &mut File, at: Vec<Vec3>, normal: Vec<Vec3>, joint: Vec<[u8; 4]>, weight: Vec<[f32; 4]>| -> Value {
        const V: Option<u32> = Some(34962);
        let n = at.len();
        let (mut at, mut normal) = (at, normal);
        if let Some(by) = still {
            for i in 0..n {
                let k = blend(by, joint[i], weight[i]);
                at[i] = k.transform_point3(at[i]);
                normal[i] = k.transform_vector3(normal[i]).normalize_or(Vec3::Y);
            }
        }
        let at: Vec<Vec3> = at.into_iter().map(turn).collect();
        let (lo, hi) = at.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let pos = o.put(list(&mut at.iter().flat_map(|p| p.to_array())), n, "VEC3", 5126, V);
        o.slots[pos]["min"] = json!(lo.to_array());
        o.slots[pos]["max"] = json!(hi.to_array());
        let normal = o.put(list(&mut normal.iter().flat_map(|p| turn(*p).to_array())), n, "VEC3", 5126, V);
        let mut all = json!({"POSITION": pos, "NORMAL": normal});
        if still.is_none() {
            all["JOINTS_0"] = o.put(joint.concat(), n, "VEC4", 5121, V).into();
            let weight = weight.iter().flat_map(|w| unit_bytes(*w)).collect();
            all["WEIGHTS_0"] = quantized(o, weight, n, "VEC4", 5121).into();
        }
        all
    };
    let lin = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    if let Some(b) = m.body.as_ref().filter(|_| body) {
        let f = &b.figure;
        let rest = Model {
            poses: vec![],
            ..m.clone()
        };
        let (_, _, paint) = b.corners(&rest, false);
        let joint = f.joint.iter().map(|j| j.map(|j| b.part[j as usize].unwrap_or(0) as u8)).collect();
        let mut attributes = corners(&mut o, f.at.clone(), f.normal.clone(), joint, f.weight.clone());
        let c = list(&mut paint.iter().flat_map(|p| p.rgb.to_array()).map(lin));
        attributes["COLOR_0"] = o.put(c, paint.len(), "VEC3", 5126, Some(34962)).into();
        let shown = b.shown(m);
        for (name, rough) in [
            ("skin", 0.55),
            ("bare", 0.55),
            ("tights", 0.85),
            ("eye", 0.1),
            ("lashes", 0.6),
            ("teeth", 0.25),
            ("tongue", 0.4),
        ] {
            if !b.drawn().any(|n| n == name) {
                continue;
            }
            materials.push(json!({"name": name, "doubleSided": name == "lashes",
                "pbrMetallicRoughness": {"metallicFactor": 0, "roughnessFactor": rough}}));
            let levels = [0, 1, 2, 3].map(|l| b.faces(&shown, name, l));
            add(&mut o, name, &attributes, &levels, materials.len() - 1);
        }
        if let Some(w) = &b.outfit {
            let joint = w.joint.iter().map(|j| j.map(|j| b.part[j as usize].unwrap_or(0) as u8)).collect();
            let mut attributes = corners(&mut o, w.at.clone(), w.normal.clone(), joint, w.weight.clone());
            let c = list(&mut w.paint.iter().flat_map(|p| p.rgb.to_array()).map(lin));
            attributes["COLOR_0"] = o.put(c, w.paint.len(), "VEC3", 5126, Some(34962)).into();
            for (k, (kind, faces)) in kinds(&w.faces, &w.paint).into_iter().enumerate() {
                let name = if k == 0 { "wear".to_string() } else { format!("wear_metal{k}") };
                materials.push(json!({"name": name, "doubleSided": true, "pbrMetallicRoughness": kind}));
                add(&mut o, &name, &attributes, &[faces, vec![], vec![], vec![]], materials.len() - 1);
            }
        }
    }
    // Who stands still in it: coloured faces that go with one joint.
    let mut who = crate::mesh::figures(m, Fine::default());
    if let Some(b) = m.body.as_ref().filter(|_| still.is_some()) {
        who.add(&b.mesh(m, true));
    }
    if !who.faces.is_empty() {
        let to: Vec<Mat4> = s
            .joints
            .iter()
            .zip(&m.parts)
            .map(|(j, p)| (Mat4::from_translation(p.joint()) * j.undo).inverse())
            .collect();
        let n = who.faces.len() as u32;
        let (mut at, mut normal, mut paint, mut joint) = (vec![], vec![], vec![], vec![]);
        for (t, normals) in who.normals().iter().enumerate() {
            let part = who.part[t] as usize;
            for (p, n) in who.corners(t).iter().zip(normals) {
                at.push(to[part].transform_point3(*p));
                normal.push(to[part].transform_vector3(*n).normalize_or(Vec3::Y));
                joint.push([part as u8, 0, 0, 0]);
            }
            paint.extend(who.faces[t].iter().flat_map(|v| who.paint[*v as usize].rgb.to_array()).map(lin));
        }
        let count = at.len();
        let mut attributes = corners(&mut o, at, normal, joint, vec![[1.0, 0.0, 0.0, 0.0]; count]);
        attributes["COLOR_0"] = o.put(list(&mut paint.into_iter()), count, "VEC3", 5126, Some(34962)).into();
        let own: Vec<Paint> = who.faces.iter().flat_map(|t| t.map(|i| who.paint[i as usize])).collect();
        let faces: Vec<[u32; 3]> = (0..n).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
        for (k, (kind, faces)) in kinds(&faces, &own).into_iter().enumerate() {
            let (name, mesh) = if k == 0 {
                ("tights".to_string(), "figures".to_string())
            } else {
                (format!("metal{k}"), format!("figures_metal{k}"))
            };
            materials.push(json!({"name": name, "doubleSided": true, "pbrMetallicRoughness": kind}));
            add(&mut o, &mesh, &attributes, &[faces, vec![], vec![], vec![]], materials.len() - 1);
        }
    }
    let mut images: Vec<Value> = Vec::new();
    if !s.corners.is_empty() {
        let get = |f: fn(&Corner) -> Vec3| s.corners.iter().map(f).collect::<Vec<Vec3>>();
        let (joint, weight) = s.corners.iter().map(|c| (c.joint, c.weight)).unzip();
        let mut attributes = corners(&mut o, get(|c| c.at), get(|c| c.normal), joint, weight);
        let n = s.corners.len();
        let t = list(&mut s.corners.iter().flat_map(|c| {
            let t = c.tangent.truncate();
            let t = still.map_or(t, |by| blend(by, c.joint, c.weight).transform_vector3(t).normalize_or(Vec3::X));
            turn(t).extend(c.tangent.w).to_array()
        }));
        attributes["TANGENT"] = o.put(t, n, "VEC4", 5126, Some(34962)).into();
        let t: Vec<u8> = s
            .corners
            .iter()
            .flat_map(|c| {
                c.uv.to_array()
                    .map(|x| ((x.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes())
            })
            .flatten()
            .collect();
        attributes["TEXCOORD_0"] = quantized(&mut o, t, n, "VEC2", 5123).into();
        // The colour as a JPEG when that is smaller (fine shading; flat
        // colours pack better as PNG); the others stay exact (a shine of 0
        // says that the dot glows).
        let (jpg, png_colour) = (jpeg(s.width, s.height, &s.colour), png(s.width, s.height, s.colour.clone()));
        let (colour, kind) = if jpg.len() < png_colour.len() {
            (jpg, "image/jpeg")
        } else {
            (png_colour, "image/png")
        };
        images.push(json!({"bufferView": o.view(colour), "mimeType": kind}));
        for rgb in [&s.lean, &s.shine] {
            let bytes = png(s.width, s.height, rgb.clone());
            images.push(json!({"bufferView": o.view(bytes), "mimeType": "image/png"}));
        }
        // Glass has a picture of its own that says how solid each dot is.
        if s.pieces.iter().any(|p| p.look.clear > 0.0) {
            let dots: Vec<u8> = (s.colour.as_chunks::<3>().0.iter().zip(&s.clear))
                .flat_map(|(c, t)| if *t > 0 { [c[0], c[1], c[2], 255 - t] } else { [0; 4] })
                .collect();
            let bytes = png_of(png::ColorType::Rgba, s.width, s.height, &dots);
            images.push(json!({"bufferView": o.view(bytes), "mimeType": "image/png"}));
        }
        for (i, p) in s.pieces.iter().enumerate() {
            materials.push(json!({"name": format!("clay{i}"),
                "extras": {"rough": p.look.rough, "metal": p.look.metal},
                "emissiveFactor": [p.look.glow, p.look.glow, p.look.glow], "emissiveTexture": {"index": 0},
                "normalTexture": {"index": 1}, "occlusionTexture": {"index": 2},
                "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 2}}}));
            if p.look.clear > 0.0
                && let Some(m) = materials.last_mut()
            {
                m["alphaMode"] = "BLEND".into();
                m["extras"]["clear"] = p.look.clear.into();
                m["pbrMetallicRoughness"]["baseColorTexture"]["index"] = 3.into();
            }
            add(&mut o, &format!("clay{i}"), &attributes, &p.levels, materials.len() - 1);
        }
    }
    if still.is_some() {
        // Only the faces are left, each in its place.
        let first = s.joints.len();
        nodes.drain(..first);
        let mut j = json!({
            "asset": {"version": "2.0", "generator": "Clay"},
            "scene": 0, "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
            "nodes": nodes, "meshes": meshes, "materials": materials,
        });
        if m.body.is_some() {
            j["asset"]["copyright"] = "Base human: MakeHuman, CC0".into();
        }
        pictures(&mut j, images);
        return o.finish(j);
    }
    let undo = o.undo(s.joints.iter().map(|j| j.undo));
    let all: Vec<usize> = (0..s.joints.len()).collect();
    let mut j = json!({
        "asset": {"version": "2.0", "generator": "Clay"},
        "scene": 0, "scenes": [{"nodes": roots}], "nodes": nodes, "meshes": meshes, "materials": materials,
        "skins": [{"joints": all, "inverseBindMatrices": undo}],
    });
    let stand: Vec<[f32; 16]> = s.moves(m, &m.posed()).iter().map(|m| m.to_cols_array()).collect();
    j["asset"]["extras"] = json!({"stand": stand, "middle": middle.map(|v| v.to_array()), "person": m.body.is_some()});
    if m.body.is_some() {
        j["asset"]["copyright"] = "Base human: MakeHuman, CC0".into();
    }
    pictures(&mut j, images);
    o.finish(j)
}

fn pictures(j: &mut Value, images: Vec<Value>) {
    if !images.is_empty() {
        j["textures"] = (0..images.len()).map(|i| json!({"source": i})).collect::<Vec<_>>().into();
        j["images"] = images.into();
    }
}
