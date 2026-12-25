//! A bust: head, neck and shoulders, cut flat below and beside the arms,
//! with closed ends, so that it can stand on something.

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};

use crate::figure::Figure;

/// Where a body is cut, as it stands at rest.
#[derive(Clone, Debug)]
pub struct Bust {
    /// Kept is what has `way . place` above the number.
    pub planes: [(Vec3, f32); 3],
    /// How far up all of it goes after that.
    pub up: f32,
    rest: Vec<Mat4>,
}

/// A mesh of any kind that can be cut.
pub trait Cut {
    /// Where a corner is in the body's rest pose.
    fn place(&self, i: u32, rest: &[Mat4]) -> Vec3;
    /// A new corner on the way from `a` to `b`.
    fn between(&mut self, a: u32, b: u32, t: f32) -> u32;
    /// A new corner for a flat end, in the middle of some others and `out`
    /// metres along `way`, where it looks at rest.
    fn end(&mut self, of: &[u32], way: Vec3, out: f32, rest: &[Mat4]) -> u32;
}

/// Numbers the corners anew that some triangles use; gives the old number of
/// each. What is cut off must not count in anyone's measure.
pub fn renumber<'a>(faces: impl Iterator<Item = &'a mut [u32; 3]>) -> Vec<usize> {
    let mut to: HashMap<u32, u32> = HashMap::new();
    let mut old = Vec::new();
    for i in faces.flatten() {
        *i = *to.entry(*i).or_insert_with(|| {
            old.push(*i as usize);
            old.len() as u32 - 1
        });
    }
    old
}

/// `weight` shares of the joints' matrices.
pub fn mix(m: &[Mat4], joint: &[u8; 4], weight: &[f32; 4]) -> Mat4 {
    (0..4).fold(Mat4::ZERO, |s, a| s + m[joint[a] as usize] * weight[a])
}

/// The four strongest of several corners' joints, each with a share.
pub fn joints(of: impl Iterator<Item = ([u8; 4], [f32; 4], f32)>) -> ([u8; 4], [f32; 4]) {
    let mut all: Vec<(u8, f32)> = Vec::with_capacity(8);
    for (j, w, k) in of {
        for i in 0..4 {
            match all.iter_mut().find(|a| a.0 == j[i]) {
                Some(a) => a.1 += w[i] * k,
                None => all.push((j[i], w[i] * k)),
            }
        }
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    all.resize(4, (0, 0.0));
    let sum = all.iter().map(|a| a.1).sum::<f32>().max(1e-6);
    (std::array::from_fn(|i| all[i].0), std::array::from_fn(|i| all[i].1 / sum))
}

impl Bust {
    /// `stand`: the height of its lower end afterwards.
    pub fn new(whole: &Figure, stand: f32) -> Bust {
        let rest = whole.pose(|_| Quat::IDENTITY, Vec3::ZERO);
        let at = |n: &str| {
            whole
                .find(n)
                .map_or(Vec3::ZERO, |j| rest[j].transform_point3(whole.joints[j].bound))
        };
        let tall = whole.at.iter().map(|p| p.y).fold(0.0, f32::max);
        let low = at("neck").y - 0.118 * tall;
        let wide = at("arm_r").z + 0.012 * tall;
        Bust {
            planes: [(Vec3::Y, low), (Vec3::NEG_Z, -wide), (Vec3::Z, -wide)],
            up: stand - low,
            rest,
        }
    }

    /// Cuts the triangles of a mesh. `close`: also makes flat ends, `out`
    /// metres outside the cut, so that one end lies over another.
    pub fn cut<M: Cut>(&self, m: &mut M, faces: &mut Vec<[u32; 3]>, close: Option<f32>) {
        for (way, far) in self.planes {
            let mut deep: HashMap<u32, f32> = HashMap::new();
            for i in faces.iter().flatten() {
                deep.entry(*i).or_insert_with(|| {
                    let d = m.place(*i, &self.rest).dot(way) - far;
                    if d.abs() < 1e-6 { 1e-6 } else { d }
                });
            }
            let mut made: HashMap<(u32, u32), u32> = HashMap::new();
            // The edges on the cut, in the order of their triangles.
            let mut rim: Vec<(u32, u32)> = Vec::new();
            let mut kept = Vec::with_capacity(faces.len());
            for f in faces.iter() {
                let v = f.map(|i| deep[&i]);
                match v.iter().filter(|v| **v > 0.0).count() {
                    0 => continue,
                    3 => {
                        kept.push(*f);
                        continue;
                    }
                    _ => {}
                }
                let mut poly = Vec::with_capacity(4);
                let (mut leaves, mut comes) = (0, 0);
                for k in 0..3 {
                    let (a, b) = (f[k], f[(k + 1) % 3]);
                    let (va, vb) = (v[k], v[(k + 1) % 3]);
                    if va > 0.0 {
                        poly.push(a);
                    }
                    if (va > 0.0) != (vb > 0.0) {
                        let (x, y) = (a.min(b), a.max(b));
                        let i = *made.entry((x, y)).or_insert_with(|| {
                            let (p, q) = (deep[&x], deep[&y]);
                            m.between(x, y, p / (p - q))
                        });
                        if va > 0.0 {
                            leaves = i
                        } else {
                            comes = i
                        }
                        poly.push(i);
                    }
                }
                rim.push((leaves, comes));
                for k in 1..poly.len() - 1 {
                    kept.push([poly[0], poly[k], poly[k + 1]]);
                }
            }
            *faces = kept;
            if let Some(out) = close {
                self.close(m, faces, &rim, -way, out);
            }
        }
    }

    fn close<M: Cut>(&self, m: &mut M, faces: &mut Vec<[u32; 3]>, rim: &[(u32, u32)], way: Vec3, out: f32) {
        // Corners at one place are one, or the seams of a texture would
        // break the ring.
        const NEAR: f32 = 5e-5;
        const GAP: f32 = 0.012;
        let mut cells: HashMap<glam::IVec3, Vec<(Vec3, u32)>> = HashMap::new();
        let mut one: HashMap<u32, u32> = HashMap::new();
        for i in rim.iter().flat_map(|e| [e.0, e.1]) {
            if one.contains_key(&i) {
                continue;
            }
            let p = m.place(i, &self.rest);
            let c = (p / NEAR).floor().as_ivec3();
            let around = (0..27).map(|k| c + glam::IVec3::new(k % 3, k / 3 % 3, k / 9) - 1);
            let found = around.filter_map(|c| cells.get(&c)).flatten().find(|q| q.0.distance(p) < NEAR);
            let to = found.map_or(i, |q| q.1);
            if to == i {
                cells.entry(c).or_default().push((p, i));
            }
            one.insert(i, to);
        }
        let key = |i: u32| one[&i];
        let mut next: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
        for (a, b) in rim {
            let (p, q) = (key(*a), key(*b));
            if p != q {
                next.entry(p).or_default().push((*a, *b));
            }
        }
        let mut starts: Vec<u32> = next.keys().copied().collect();
        // First those no edge comes to: where a cap lies a little off the
        // cloth its ring has gaps.
        let ends: std::collections::HashSet<u32> = rim
            .iter()
            .map(|e| (key(e.0), key(e.1)))
            .filter(|e| e.0 != e.1)
            .map(|e| e.1)
            .collect();
        starts.sort_unstable_by_key(|s| (ends.contains(s), *s));
        for s in starts {
            while let Some(first) = next.get_mut(&s).and_then(Vec::pop) {
                let mut ring = vec![first.0];
                let mut at = first.1;
                while key(at) != s {
                    ring.push(at);
                    let k = key(at);
                    match next.get_mut(&k).and_then(Vec::pop) {
                        Some(e) => at = e.1,
                        None => {
                            let p = m.place(at, &self.rest);
                            let gap = |k: u32| m.place(k, &self.rest).distance(p);
                            let on = next.iter().filter(|n| !n.1.is_empty() && !ends.contains(n.0));
                            let near = on.map(|n| (gap(*n.0), *n.0)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                            let Some((_, to)) = near.filter(|n| n.0 < GAP.min(gap(s))) else {
                                break;
                            };
                            match next.get_mut(&to).and_then(Vec::pop) {
                                Some(e) => {
                                    ring.push(e.0);
                                    at = e.1;
                                }
                                None => break,
                            }
                        }
                    }
                }
                if ring.len() < 3 {
                    continue;
                }
                let mid = m.end(&ring, way, out, &self.rest);
                let edge: Vec<u32> = ring.iter().map(|i| m.end(&[*i], way, out, &self.rest)).collect();
                for i in 0..edge.len() {
                    faces.push([edge[(i + 1) % edge.len()], edge[i], mid]);
                }
            }
        }
    }

    /// The figure, cut, with its lower end at the height to stand on.
    pub fn figure(&self, mut f: Figure) -> Figure {
        let mut parts = std::mem::take(&mut f.parts);
        for p in &mut parts {
            // Only what is a closed body gets ends.
            let close = matches!(p.name.as_str(), "skin" | "tights").then_some(0.0);
            for l in &mut p.levels {
                self.cut(&mut f, l, close);
            }
        }
        let old = renumber(parts.iter_mut().flat_map(|p| &mut p.levels).flatten());
        f.at = old.iter().map(|i| f.at[*i]).collect();
        f.normal = old.iter().map(|i| f.normal[*i]).collect();
        f.tangent = old.iter().map(|i| f.tangent[*i]).collect();
        f.uv = old.iter().map(|i| f.uv[*i]).collect();
        f.joint = old.iter().map(|i| f.joint[*i]).collect();
        f.weight = old.iter().map(|i| f.weight[*i]).collect();
        f.parts = parts;
        self.lift(&mut f);
        f
    }

    /// Moves joints and corners up to where it stands.
    pub fn lift(&self, f: &mut Figure) {
        let up = Vec3::Y * self.up;
        f.at.iter_mut().for_each(|p| *p += up);
        for j in &mut f.joints {
            j.bound += up;
            j.end = j.end.map(|e| e + up);
            j.undo *= Mat4::from_translation(-up);
            if j.parent.is_none() {
                j.at += up;
            }
        }
    }
}

impl Cut for Figure {
    fn place(&self, i: u32, rest: &[Mat4]) -> Vec3 {
        let i = i as usize;
        mix(rest, &self.joint[i], &self.weight[i]).transform_point3(self.at[i])
    }

    fn between(&mut self, a: u32, b: u32, t: f32) -> u32 {
        let (a, b) = (a as usize, b as usize);
        self.at.push(self.at[a].lerp(self.at[b], t));
        self.normal
            .push(self.normal[a].lerp(self.normal[b], t).normalize_or(self.normal[a]));
        let (p, q) = (self.tangent[a], self.tangent[b]);
        self.tangent
            .push(p.truncate().lerp(q.truncate(), t).normalize_or(p.truncate()).extend(p.w));
        self.uv.push(self.uv[a].lerp(self.uv[b], t));
        let (j, w) = joints([(a, 1.0 - t), (b, t)].into_iter().map(|(i, k)| (self.joint[i], self.weight[i], k)));
        self.joint.push(j);
        self.weight.push(w);
        self.at.len() as u32 - 1
    }

    fn end(&mut self, of: &[u32], way: Vec3, out: f32, rest: &[Mat4]) -> u32 {
        let n = of.len() as f32;
        let of: Vec<usize> = of.iter().map(|i| *i as usize).collect();
        // The middle one goes where it lies flat at rest.
        let (j, w) = joints(of.iter().map(|i| (self.joint[*i], self.weight[*i], 1.0 / n)));
        let back = mix(rest, &j, &w).inverse();
        let mid = of.iter().map(|i| self.place(*i as u32, rest)).sum::<Vec3>() / n + way * out;
        self.at.push(back.transform_point3(mid));
        let normal = back.transform_vector3(way).normalize_or(way);
        self.normal.push(normal);
        self.tangent.push(normal.any_orthonormal_vector().extend(1.0));
        self.uv.push(of.iter().map(|i| self.uv[*i]).sum::<glam::Vec2>() / n);
        self.joint.push(j);
        self.weight.push(w);
        self.at.len() as u32 - 1
    }
}
