//! Work on triangles for people: how open a place is to light, cutting
//! clothes out of the shapes that follow a body, and making them finer.

use std::collections::HashMap;

use glam::{Vec2, Vec3, Vec4};
use voxel_core::smooth::SmoothVertex;

/// One corner with its place in the pose the corners stand in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Corner {
    pub at: Vec3,
    pub normal: Vec3,
    pub tangent: Vec4,
    pub uv: Vec2,
    pub joint: [u8; 4],
    pub weight: [f32; 4],
    pub tint: Vec3,
    pub open: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Shell {
    pub corners: Vec<Corner>,
    pub faces: Vec<[u32; 3]>,
}

impl Corner {
    pub fn packed(&self) -> SmoothVertex {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        // Shares of 255 that add up.
        let mut w = self.weight.map(byte);
        let sum: i32 = w.iter().map(|v| *v as i32).sum();
        let top = (0..4).max_by_key(|i| w[*i]).unwrap_or(0);
        w[top] = (w[top] as i32 + 255 - sum).clamp(0, 255) as u8;
        SmoothVertex {
            at: self.at.into(),
            normal: self.normal.normalize_or(Vec3::Y).into(),
            tangent: self.tangent.into(),
            uv: self.uv.into(),
            joint: self.joint,
            weight: w,
            tint: [byte(self.tint.x), byte(self.tint.y), byte(self.tint.z), byte(self.open)],
        }
    }

    /// A place between two corners.
    pub fn between(a: &Corner, b: &Corner, t: f32) -> Corner {
        let mut w: Vec<(u8, f32)> = Vec::with_capacity(8);
        for (c, k) in [(a, 1.0 - t), (b, t)] {
            for i in 0..4 {
                let s = c.weight[i] * k;
                if s > 0.0 {
                    match w.iter_mut().find(|q| q.0 == c.joint[i]) {
                        Some(q) => q.1 += s,
                        None => w.push((c.joint[i], s)),
                    }
                }
            }
        }
        w.sort_by(|a, b| b.1.total_cmp(&a.1));
        w.truncate(4);
        let sum: f32 = w.iter().map(|q| q.1).sum::<f32>().max(1e-6);
        let mut out = Corner {
            at: a.at.lerp(b.at, t),
            normal: a.normal.lerp(b.normal, t).normalize_or(a.normal),
            tangent: a
                .tangent
                .truncate()
                .lerp(b.tangent.truncate(), t)
                .normalize_or(Vec3::X)
                .extend(a.tangent.w),
            uv: a.uv.lerp(b.uv, t),
            joint: [0; 4],
            weight: [0.0; 4],
            tint: a.tint.lerp(b.tint, t),
            open: a.open + (b.open - a.open) * t,
        };
        for (i, q) in w.iter().enumerate() {
            out.joint[i] = q.0;
            out.weight[i] = q.1 / sum;
        }
        out
    }
}

impl Shell {
    /// Only the corners that are used.
    pub fn tidy(&mut self) {
        let mut to: HashMap<u32, u32> = HashMap::new();
        let mut kept = Vec::new();
        for f in &mut self.faces {
            for i in f {
                *i = *to.entry(*i).or_insert_with(|| {
                    kept.push(self.corners[*i as usize]);
                    kept.len() as u32 - 1
                });
            }
        }
        self.corners = kept;
    }

    /// Joins corners at the same place (parts of a texture's seams).
    pub fn weld(&mut self) {
        let key = |p: Vec3| (p * 20_000.0).round().as_ivec3();
        let mut seen: HashMap<glam::IVec3, u32> = HashMap::new();
        for f in &mut self.faces {
            for i in f {
                *i = *seen.entry(key(self.corners[*i as usize].at)).or_insert(*i);
            }
        }
        self.faces.retain(|f| f[0] != f[1] && f[1] != f[2] && f[0] != f[2]);
        self.tidy();
    }

    /// Keeps where `inside` is above zero, cutting triangles on the line.
    pub fn cut(&mut self, inside: impl Fn(&Corner) -> f32) {
        let mut v: Vec<f32> = self.corners.iter().map(&inside).collect();
        // No corner exactly on the line: no slivers.
        v.iter_mut().filter(|v| v.abs() < 1e-5).for_each(|v| *v = 1e-5);
        let mut made: HashMap<(u32, u32), u32> = HashMap::new();
        let mut faces = Vec::with_capacity(self.faces.len());
        for f in std::mem::take(&mut self.faces) {
            let n = f.iter().filter(|i| v[**i as usize] > 0.0).count();
            if n == 3 {
                faces.push(f);
            }
            if n == 0 || n == 3 {
                continue;
            }
            let mut poly = Vec::with_capacity(4);
            for k in 0..3 {
                let (a, b) = (f[k], f[(k + 1) % 3]);
                let (va, vb) = (v[a as usize], v[b as usize]);
                if va > 0.0 {
                    poly.push(a);
                }
                if (va > 0.0) != (vb > 0.0) {
                    let key = (a.min(b), a.max(b));
                    let i = *made.entry(key).or_insert_with(|| {
                        let (ca, cb) = (self.corners[key.0 as usize], self.corners[key.1 as usize]);
                        let (x, y) = (v[key.0 as usize], v[key.1 as usize]);
                        self.corners.push(Corner::between(&ca, &cb, x / (x - y)));
                        self.corners.len() as u32 - 1
                    });
                    poly.push(i);
                }
            }
            for k in 1..poly.len().saturating_sub(1) {
                faces.push([poly[0], poly[k], poly[k + 1]]);
            }
        }
        self.faces = faces;
        self.tidy();
    }

    /// Four triangles for each, rounded out where the shape bends.
    pub fn finer(&mut self) {
        let mut made: HashMap<(u32, u32), u32> = HashMap::new();
        let mut faces = Vec::with_capacity(self.faces.len() * 4);
        for f in std::mem::take(&mut self.faces) {
            let m = [0, 1, 2].map(|k| {
                let key = (f[k].min(f[(k + 1) % 3]), f[k].max(f[(k + 1) % 3]));
                *made.entry(key).or_insert_with(|| {
                    let (a, b) = (self.corners[key.0 as usize], self.corners[key.1 as usize]);
                    let mut c = Corner::between(&a, &b, 0.5);
                    // Onto the curve its ends' normals say.
                    let mid = c.at;
                    let onto = |q: &Corner| mid - q.normal * (mid - q.at).dot(q.normal);
                    c.at = mid.lerp((onto(&a) + onto(&b)) * 0.5, 0.75);
                    self.corners.push(c);
                    self.corners.len() as u32 - 1
                })
            });
            faces.extend([[f[0], m[0], m[2]], [m[0], f[1], m[1]], [m[2], m[1], f[2]], [m[0], m[1], m[2]]]);
        }
        self.faces = faces;
    }

    /// Divides edges where `at` says so (a share of the way from the first
    /// to the second), on both sides at once, so that no gap opens.
    fn divide(&mut self, at: impl Fn(&Corner, &Corner) -> Option<f32>) -> bool {
        let mut made: HashMap<(u32, u32), Option<u32>> = HashMap::new();
        let mut out = Vec::with_capacity(self.faces.len() * 2);
        for f in std::mem::take(&mut self.faces) {
            let m = [0, 1, 2].map(|k| {
                let key = (f[k].min(f[(k + 1) % 3]), f[k].max(f[(k + 1) % 3]));
                *made.entry(key).or_insert_with(|| {
                    let (a, b) = (self.corners[key.0 as usize], self.corners[key.1 as usize]);
                    at(&a, &b).map(|t| {
                        self.corners.push(Corner::between(&a, &b, t));
                        self.corners.len() as u32 - 1
                    })
                })
            });
            match m {
                [None, None, None] => out.push(f),
                [Some(a), Some(b), Some(c)] => out.extend([[f[0], a, c], [a, f[1], b], [c, b, f[2]], [a, b, c]]),
                _ => {
                    // Turned so that the first edge is divided and the last
                    // is not.
                    let k = (0..3).find(|k| m[*k].is_some() && m[(k + 2) % 3].is_none()).unwrap_or(0);
                    let v = [f[k], f[(k + 1) % 3], f[(k + 2) % 3]];
                    let Some(a) = m[k] else { continue };
                    match m[(k + 1) % 3] {
                        Some(b) => out.extend([[a, v[1], b], [v[0], a, b], [v[0], b, v[2]]]),
                        None => out.extend([[v[0], a, v[2]], [a, v[1], v[2]]]),
                    }
                }
            }
        }
        self.faces = out;
        made.values().any(Option::is_some)
    }

    /// Halves the edges that are longer than `most` says of the places on
    /// them. Stops at `faces`.
    pub fn finer_to(&mut self, most: impl Fn(&Corner) -> f32, faces: usize) {
        for _ in 0..4 {
            let more = self.divide(|a, b| {
                let least = most(&Corner::between(a, b, 0.5)).min(most(a)).min(most(b));
                (a.at.distance(b.at) > least * 1.4).then_some(0.5)
            });
            if !more || self.faces.len() > faces {
                return;
            }
        }
    }

    /// Divides triangles where `value` goes through a whole number. An edge
    /// over which it jumps by more than `most` is left alone.
    pub fn score(&mut self, value: impl Fn(&Corner) -> f32, most: f32) {
        self.divide(|a, b| {
            let (x, y) = (value(a), value(b));
            let line = ((x + y) * 0.5).round();
            let (lo, hi) = (x.min(y), x.max(y));
            let line = if (lo..hi).contains(&line) {
                line
            } else if lo.ceil() < hi {
                lo.ceil()
            } else {
                return None;
            };
            (hi - lo < most && line - lo > 0.03 && hi - line > 0.03).then_some((line - x) / (y - x))
        });
    }

    pub fn beside(&self) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); self.corners.len()];
        for f in &self.faces {
            for k in 0..3 {
                for o in [f[(k + 1) % 3], f[(k + 2) % 3]] {
                    let l: &mut Vec<u32> = &mut out[f[k] as usize];
                    if !l.contains(&o) {
                        l.push(o);
                    }
                }
            }
        }
        out
    }

    /// Edges with one triangle, in its order.
    pub fn border(&self) -> Vec<(u32, u32)> {
        let mut n: HashMap<(u32, u32), (u32, u32, u32)> = HashMap::new();
        for f in &self.faces {
            for k in 0..3 {
                let (a, b) = (f[k], f[(k + 1) % 3]);
                n.entry((a.min(b), a.max(b))).or_insert((a, b, 0)).2 += 1;
            }
        }
        let mut out: Vec<_> = n.into_values().filter(|e| e.2 == 1).map(|e| (e.0, e.1)).collect();
        out.sort_unstable();
        out
    }

    /// Evens the shape out; `hold` keeps the border's height on its body.
    pub fn even(&mut self, rounds: usize, by: f32) {
        let near = self.beside();
        let mut rim = vec![false; self.corners.len()];
        let mut along: HashMap<u32, Vec<u32>> = HashMap::new();
        for (a, b) in self.border() {
            rim[a as usize] = true;
            rim[b as usize] = true;
            along.entry(a).or_default().push(b);
            along.entry(b).or_default().push(a);
        }
        for _ in 0..rounds {
            let old: Vec<Vec3> = self.corners.iter().map(|c| c.at).collect();
            for (i, c) in self.corners.iter_mut().enumerate() {
                let l = if rim[i] { &along[&(i as u32)] } else { &near[i] };
                if !l.is_empty() {
                    let m = l.iter().map(|j| old[*j as usize]).sum::<Vec3>() / l.len() as f32;
                    c.at = c.at.lerp(m, by);
                }
            }
        }
    }

    /// Each corner goes with its neighbours' joints a little more, `rounds`
    /// times.
    pub fn share(&mut self, rounds: usize) {
        let near = self.beside();
        for _ in 0..rounds {
            let old: Vec<([u8; 4], [f32; 4])> = self.corners.iter().map(|c| (c.joint, c.weight)).collect();
            for (c, l) in self.corners.iter_mut().zip(&near) {
                if l.is_empty() {
                    continue;
                }
                let mut sum: Vec<(u8, f32)> = Vec::with_capacity(8);
                let mut add = |(joint, weight): ([u8; 4], [f32; 4]), k: f32| {
                    for (j, w) in joint.into_iter().zip(weight).filter(|o| o.1 > 0.0) {
                        match sum.iter_mut().find(|o| o.0 == j) {
                            Some(o) => o.1 += w * k,
                            None => sum.push((j, w * k)),
                        }
                    }
                };
                add((c.joint, c.weight), 0.5);
                l.iter().for_each(|i| add(old[*i as usize], 0.5 / l.len() as f32));
                sum.sort_by(|a, b| b.1.total_cmp(&a.1));
                sum.truncate(4);
                let all: f32 = sum.iter().map(|o| o.1).sum();
                (c.joint, c.weight) = ([0; 4], [0.0; 4]);
                for (i, (j, w)) in sum.into_iter().enumerate() {
                    (c.joint[i], c.weight[i]) = (j, w / all.max(1e-6));
                }
            }
        }
    }

    pub fn normals(&mut self) {
        let mut n = vec![Vec3::ZERO; self.corners.len()];
        for f in &self.faces {
            let p = f.map(|i| self.corners[i as usize].at);
            for k in 0..3 {
                let (u, v) = (p[(k + 1) % 3] - p[k], p[(k + 2) % 3] - p[k]);
                let turn = u.normalize_or_zero().dot(v.normalize_or_zero()).clamp(-1.0, 1.0).acos();
                n[f[k] as usize] += u.cross(v).normalize_or_zero() * turn;
            }
        }
        for (c, n) in self.corners.iter_mut().zip(n) {
            c.normal = n.normalize_or(c.normal);
            let t = c.tangent.truncate();
            c.tangent = (t - c.normal * c.normal.dot(t))
                .normalize_or(c.normal.any_orthonormal_vector())
                .extend(c.tangent.w);
        }
    }

    /// Turns the border inward, so that cloth has a thickness.
    pub fn hem(&mut self, thick: f32, deep: f32) {
        let border = self.border();
        let near = self.beside();
        let mut first: HashMap<u32, [u32; 2]> = HashMap::new();
        for (a, b) in &border {
            for i in [*a, *b] {
                if first.contains_key(&i) {
                    continue;
                }
                let c = self.corners[i as usize];
                // Away from the border, into the cloth.
                let l = &near[i as usize];
                let m = l.iter().map(|j| self.corners[*j as usize].at).sum::<Vec3>() / l.len().max(1) as f32;
                let back = (m - c.at).normalize_or_zero();
                let mut p = c;
                p.at -= c.normal * thick;
                p.normal = (-back * 0.8 - c.normal * 0.2).normalize_or(-c.normal);
                let mut q = p;
                q.at += back * deep - c.normal * thick * 0.5;
                q.normal = -c.normal;
                q.open = c.open * 0.3;
                self.corners.extend([p, q]);
                let n = self.corners.len() as u32;
                first.insert(i, [n - 2, n - 1]);
            }
        }
        for (a, b) in border {
            let ([a1, a2], [b1, b2]) = (first[&a], first[&b]);
            self.faces.extend([[b, a, a1], [b, a1, b1], [b1, a1, a2], [b1, a2, b2]]);
        }
    }

    pub fn join(&mut self, o: Shell) {
        let n = self.corners.len() as u32;
        self.corners.extend(o.corners);
        self.faces.extend(o.faces.into_iter().map(|f| f.map(|i| i + n)));
    }
}

/// A rough tube, to stand in a ray's way.
pub fn tube(a: Vec3, b: Vec3, r: f32) -> Vec<[Vec3; 3]> {
    let d = (b - a).normalize_or(Vec3::Y);
    let (x, y) = (d.any_orthonormal_vector(), d.cross(d.any_orthonormal_vector()));
    let (a, b) = (a - d * r * 0.7, b + d * r * 0.7);
    (0..8)
        .flat_map(|i| {
            let p = [i, i + 1].map(|i| {
                let t = i as f32 * std::f32::consts::FRAC_PI_4;
                (x * t.cos() + y * t.sin()) * r
            });
            [[a + p[0], a + p[1], b + p[1]], [a + p[0], b + p[1], b + p[0]]]
        })
        .collect()
}

/// Triangles in boxes in boxes, to ask what a ray meets.
pub struct Rays {
    nodes: Vec<(Vec3, Vec3, u32, u32)>,
    tris: Vec<[Vec3; 3]>,
}

impl Rays {
    pub fn new(mut tris: Vec<[Vec3; 3]>) -> Rays {
        let mut nodes = vec![(Vec3::ZERO, Vec3::ZERO, 0, 0)];
        let mut work = vec![(0usize, 0usize, tris.len())];
        while let Some((n, a, b)) = work.pop() {
            let (lo, hi) = tris[a..b]
                .iter()
                .flatten()
                .fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
            if b - a <= 4 {
                nodes[n] = (lo, hi, a as u32, (b - a) as u32);
                continue;
            }
            let e = hi - lo;
            let k = if e.x > e.y && e.x > e.z {
                0
            } else if e.y > e.z {
                1
            } else {
                2
            };
            let m = (a + b) / 2;
            let mid = |t: &[Vec3; 3]| t[0][k] + t[1][k] + t[2][k];
            tris[a..b].select_nth_unstable_by(m - a, |p, q| mid(p).total_cmp(&mid(q)));
            let l = nodes.len();
            nodes.push((Vec3::ZERO, Vec3::ZERO, 0, 0));
            nodes.push((Vec3::ZERO, Vec3::ZERO, 0, 0));
            nodes[n] = (lo, hi, l as u32, 0);
            work.push((l, a, m));
            work.push((l + 1, m, b));
        }
        Rays { nodes, tris }
    }

    /// Is there something within `far` along `d`?
    pub fn meets(&self, o: Vec3, d: Vec3, far: f32) -> bool {
        self.ask(o, d, far, true).is_some()
    }

    /// How far to the first thing along `d`.
    pub fn first(&self, o: Vec3, d: Vec3, far: f32) -> Option<f32> {
        self.ask(o, d, far, false)
    }

    fn ask(&self, o: Vec3, d: Vec3, far: f32, any: bool) -> Option<f32> {
        let inv = d.recip();
        let mut stack = [0u32; 48];
        let mut n = 1;
        let (mut far, mut best) = (far, None);
        while n > 0 {
            n -= 1;
            let (lo, hi, a, c) = self.nodes[stack[n] as usize];
            let (t0, t1) = ((lo - o) * inv, (hi - o) * inv);
            if t0.min(t1).max_element().max(0.0) > t0.max(t1).min_element().min(far) {
                continue;
            }
            if c == 0 {
                stack[n] = a;
                stack[n + 1] = a + 1;
                n += 2;
                continue;
            }
            for t in &self.tris[a as usize..(a + c) as usize] {
                let (e, f) = (t[1] - t[0], t[2] - t[0]);
                let p = d.cross(f);
                let k = e.dot(p);
                if k.abs() < 1e-12 {
                    continue;
                }
                let s = (o - t[0]) / k;
                let u = s.dot(p);
                let q = s.cross(e);
                let v = d.dot(q);
                let at = f.dot(q);
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (1e-5..far).contains(&at) {
                    best = Some(at);
                    if any {
                        return best;
                    }
                    far = at;
                }
            }
        }
        best
    }

    /// Share of the light from all round that reaches each corner, with
    /// what is within `far` in the way.
    pub fn open(&self, c: &mut [Corner], off: f32, far: f32, rays: usize) {
        let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
        let each = c.len().div_ceil(jobs).max(1);
        std::thread::scope(|s| {
            for some in c.chunks_mut(each) {
                s.spawn(move || {
                    for c in some {
                        let mut free = 0;
                        for i in 0..rays {
                            // Even over the half ball, more straight up.
                            let u = (i as f32 + 0.5) / rays as f32;
                            let a = i as f32 * 2.399_963;
                            let (r, z) = (u.sqrt(), (1.0 - u).sqrt());
                            let x = c.normal.any_orthonormal_vector();
                            let d = x * (r * a.cos()) + c.normal.cross(x) * (r * a.sin()) + c.normal * z;
                            free += !self.meets(c.at + c.normal * off, d, far) as usize;
                        }
                        c.open = free as f32 / rays as f32;
                    }
                });
            }
        });
    }
}
