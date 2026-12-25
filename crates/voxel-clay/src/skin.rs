//! Exact faces: what the matcher writes where no plain shape fits. Closed
//! skins are solid; open ones count as thin sheets.

use glam::Vec3;

#[derive(Clone, Debug, Default)]
pub struct Skin {
    pub points: Vec<Vec3>,
    /// Corners: point and colour.
    pub faces: Vec<[(u32, u32); 3]>,
    pub colours: Vec<[u8; 3]>,
    pub bounds: (Vec3, Vec3),
    pub closed: bool,
    /// Half thickness of an open skin.
    pub half: f32,
    /// Look smooth over edges flatter than this (degrees).
    pub crease: f32,
    /// No place inside is farther from the skin than this.
    pub deepest: f32,
    nodes: Vec<Node>,
    order: Vec<u32>,
}

#[derive(Clone, Debug)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    /// First child, or first face when `n > 0`.
    first: u32,
    n: u32,
    /// For far away: middle and area-weighted normal.
    mid: Vec3,
    normal: Vec3,
    reach: f32,
}

/// `atan2`, right to 0.004 and much faster: [`Skin::winding`] only has
/// to tell inside from outside.
fn turn(y: f32, x: f32) -> f32 {
    let (a, b) = (x.abs(), y.abs());
    let r = a.min(b) / a.max(b).max(1e-37);
    let t = r * (std::f32::consts::FRAC_PI_4 + 0.273 * (1.0 - r));
    let t = if b > a { std::f32::consts::FRAC_PI_2 - t } else { t };
    let t = if x < 0.0 { std::f32::consts::PI - t } else { t };
    if y < 0.0 { -t } else { t }
}

pub fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, Vec3) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, Vec3::X);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, Vec3::Y);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-20);
        return (a + ab * v, Vec3::new(1.0 - v, v, 0.0));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, Vec3::Z);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-20);
        return (a + ac * w, Vec3::new(1.0 - w, 0.0, w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-20);
        return (b + (c - b) * w, Vec3::new(0.0, 1.0 - w, w));
    }
    let s = va + vb + vc;
    if s.abs() < 1e-30 {
        return (a, Vec3::X);
    }
    let (v, w) = (vb / s, vc / s);
    (a + ab * v + ac * w, Vec3::new(1.0 - v - w, v, w))
}

/// Boxes still to look at. Each split halves the faces, so one way down
/// leaves at most one box a level; a list on the heap makes threads wait
/// for each other.
struct Todo<T> {
    all: [T; 40],
    n: usize,
}

impl<T: Copy> Todo<T> {
    fn new(first: T) -> Todo<T> {
        Todo { all: [first; 40], n: 1 }
    }

    fn push(&mut self, t: T) {
        self.all[self.n] = t;
        self.n += 1;
    }

    fn pop(&mut self) -> Option<T> {
        self.n = self.n.checked_sub(1)?;
        Some(self.all[self.n])
    }
}

fn box_distance2(p: Vec3, lo: Vec3, hi: Vec3) -> f32 {
    (lo - p).max(p - hi).max(Vec3::ZERO).length_squared()
}

impl Skin {
    pub fn new(points: Vec<Vec3>, faces: Vec<[(u32, u32); 3]>, colours: Vec<[u8; 3]>, half: f32, crease: f32) -> Skin {
        let bounds = points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let mut s = Skin {
            points,
            faces,
            colours,
            bounds,
            closed: false,
            half,
            crease,
            deepest: f32::MAX,
            nodes: Vec::new(),
            order: Vec::new(),
        };
        s.closed = s.is_closed();
        if !s.closed {
            s.bounds = (s.bounds.0 - Vec3::splat(half), s.bounds.1 + Vec3::splat(half));
        }
        s.order = (0..s.faces.len() as u32).collect();
        if !s.faces.is_empty() {
            s.nodes.push(s.leaf(0, s.faces.len()));
            s.grow(0, 0, s.faces.len());
        }
        s
    }

    /// Every edge is shared by two faces going opposite ways.
    fn is_closed(&self) -> bool {
        let key = |p: Vec3| (p * 1e5).round().as_ivec3().to_array();
        let mut edges: std::collections::HashMap<([i32; 3], [i32; 3]), i32> = Default::default();
        for f in &self.faces {
            for k in 0..3 {
                let (a, b) = (key(self.points[f[k].0 as usize]), key(self.points[f[(k + 1) % 3].0 as usize]));
                if a < b {
                    *edges.entry((a, b)).or_default() += 1;
                } else if a > b {
                    *edges.entry((b, a)).or_default() -= 1;
                }
            }
        }
        edges.values().filter(|n| **n != 0).count() * 50 <= edges.len()
    }

    pub fn corners(&self, f: usize) -> [Vec3; 3] {
        self.faces[f].map(|(p, _)| self.points[p as usize])
    }

    fn leaf(&self, a: usize, b: usize) -> Node {
        let (mut lo, mut hi, mut mid, mut normal, mut area) = (Vec3::MAX, Vec3::MIN, Vec3::ZERO, Vec3::ZERO, 0.0);
        for &f in &self.order[a..b] {
            let c = self.corners(f as usize);
            let n = (c[1] - c[0]).cross(c[2] - c[0]) * 0.5;
            let w = n.length();
            for p in c {
                lo = lo.min(p);
                hi = hi.max(p);
            }
            mid += (c[0] + c[1] + c[2]) / 3.0 * w;
            normal += n;
            area += w;
        }
        let mid = if area > 0.0 { mid / area } else { (lo + hi) * 0.5 };
        Node {
            lo,
            hi,
            first: a as u32,
            n: (b - a) as u32,
            mid,
            normal,
            reach: (hi - mid).max(mid - lo).length(),
        }
    }

    fn grow(&mut self, node: usize, a: usize, b: usize) {
        if b - a <= 4 {
            return;
        }
        let e = self.nodes[node].hi - self.nodes[node].lo;
        let axis = if e.x >= e.y && e.x >= e.z {
            0
        } else if e.y >= e.z {
            1
        } else {
            2
        };
        let mut part = self.order[a..b].to_vec();
        part.sort_by(|&x, &y| {
            let m = |f: u32| self.corners(f as usize).iter().map(|p| p[axis]).sum::<f32>();
            m(x).total_cmp(&m(y))
        });
        self.order[a..b].copy_from_slice(&part);
        let mid = (a + b) / 2;
        let first = self.nodes.len();
        let (l, r) = (self.leaf(a, mid), self.leaf(mid, b));
        self.nodes.push(l);
        self.nodes.push(r);
        self.nodes[node].first = first as u32;
        self.nodes[node].n = 0;
        self.grow(first, a, mid);
        self.grow(first + 1, mid, b);
    }

    /// Nearest place on the skin: distance, face and corner weights.
    pub fn nearest(&self, p: Vec3) -> Option<(f32, usize, Vec3)> {
        self.nearest_within(p, f32::MAX)
    }

    /// The same, or nothing when all of it is farther off than `most`.
    pub fn nearest_within(&self, p: Vec3, most: f32) -> Option<(f32, usize, Vec3)> {
        let none = usize::MAX;
        let limit = if most < 1e9 { most * most } else { f32::MAX };
        let mut best = (limit, none, Vec3::X);
        if self.nodes.is_empty() {
            return None;
        }
        let mut stack = Todo::new((0usize, 0.0f32));
        while let Some((i, d)) = stack.pop() {
            if d >= best.0 {
                continue;
            }
            let n = &self.nodes[i];
            if n.n > 0 {
                for &f in &self.order[n.first as usize..(n.first + n.n) as usize] {
                    let [a, b, c] = self.corners(f as usize);
                    let (q, w) = closest(p, a, b, c);
                    let d = (q - p).length_squared();
                    if d < best.0 {
                        best = (d, f as usize, w);
                    }
                }
            } else {
                let (l, r) = (n.first as usize, n.first as usize + 1);
                let dl = box_distance2(p, self.nodes[l].lo, self.nodes[l].hi);
                let dr = box_distance2(p, self.nodes[r].lo, self.nodes[r].hi);
                if dl < dr {
                    stack.push((r, dr));
                    stack.push((l, dl));
                } else {
                    stack.push((l, dl));
                    stack.push((r, dr));
                }
            }
        }
        (best.1 != none).then(|| (best.0.sqrt(), best.1, best.2))
    }

    /// How many times the skin wraps around a place: 1 inside, 0 outside.
    pub fn winding(&self, p: Vec3) -> f32 {
        let mut sum = 0.0;
        let mut stack = Todo::new(0usize);
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i) else { break };
            let v = n.mid - p;
            let d = v.length();
            if d > n.reach * 2.3 {
                sum += v.dot(n.normal) / (d * d * d);
            } else if n.n > 0 {
                for &f in &self.order[n.first as usize..(n.first + n.n) as usize] {
                    let [a, b, c] = self.corners(f as usize).map(|q| q - p);
                    let (la, lb, lc) = (a.length(), b.length(), c.length());
                    let den = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
                    sum += 2.0 * turn(a.dot(b.cross(c)), den);
                }
            } else {
                stack.push(n.first as usize);
                stack.push(n.first as usize + 1);
            }
        }
        sum / (4.0 * std::f32::consts::PI)
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        let Some((d, _, _)) = self.nearest(p) else { return 1e9 };
        if self.closed {
            if d <= self.deepest && self.winding(p).abs() > 0.5 { -d } else { d }
        } else {
            d - self.half
        }
    }

    /// The distance, or something at least as big as `most` if it is not
    /// nearer than that.
    pub fn distance_within(&self, p: Vec3, most: f32) -> f32 {
        if !self.closed {
            return self.nearest_within(p, most + self.half).map_or(most, |n| n.0 - self.half);
        }
        match self.nearest_within(p, most) {
            Some((d, _, _)) if d <= self.deepest && self.winding(p).abs() > 0.5 => -d,
            Some((d, _, _)) => d,
            // Far from the skin, but it may be deep inside.
            None if most < self.deepest && self.winding(p).abs() > 0.5 => self.distance(p),
            None => most,
        }
    }

    pub fn colour(&self, p: Vec3) -> [f32; 3] {
        let Some((_, f, w)) = self.nearest(p) else { return [0.5; 3] };
        let c = self.faces[f].map(|(_, c)| self.colours.get(c as usize).copied().unwrap_or([128; 3]));
        [0, 1, 2].map(|k| (c[0][k] as f32 * w.x + c[1][k] as f32 * w.y + c[2][k] as f32 * w.z) / 255.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of 12 faces.
    fn cube(h: Vec3) -> Skin {
        let points = (0..8)
            .map(|i| h * Vec3::new([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1 & 1], [-1.0, 1.0][i >> 2]))
            .collect();
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let faces = quads
            .iter()
            .flat_map(|q: &[u32; 4]| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]].map(|f| f.map(|i| (i, 0))));
        Skin::new(points, faces.collect(), vec![[0; 3]], 0.0, 0.0)
    }

    #[test]
    fn a_bounded_distance_agrees_with_the_full_one() {
        let mut thin = cube(Vec3::new(1.0, 0.02, 0.6));
        thin.deepest = 0.04;
        for s in [cube(Vec3::new(1.0, 0.5, 0.6)), thin] {
            assert!(s.closed);
            for i in 0..4000u32 {
                let r = |k: u32| (i.wrapping_mul(0x9E37_79B1).rotate_left(k * 9) % 1000) as f32 / 1000.0 - 0.5;
                let (p, most) = (Vec3::new(r(0), r(1), r(2)) * 3.0, (r(3) + 0.5) * 0.8);
                let (full, near) = (s.distance(p), s.distance_within(p, most));
                if full < most {
                    assert!((full - near).abs() < 1e-5, "{p}: {full} {near}");
                } else {
                    assert!(near >= most - 1e-5, "{p}: {near} is under {most}");
                }
            }
        }
    }
}
