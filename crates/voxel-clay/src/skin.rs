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
        let mut best = (f32::MAX, 0usize, Vec3::X);
        if self.nodes.is_empty() {
            return None;
        }
        let mut stack = vec![(0usize, 0.0f32)];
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
        Some((best.0.sqrt(), best.1, best.2))
    }

    /// How many times the skin wraps around a place: 1 inside, 0 outside.
    pub fn winding(&self, p: Vec3) -> f32 {
        let mut sum = 0.0;
        let mut stack = vec![0usize];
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
                    sum += 2.0 * a.dot(b.cross(c)).atan2(den);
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
            if self.winding(p).abs() > 0.5 { -d } else { d }
        } else {
            d - self.half
        }
    }

    pub fn colour(&self, p: Vec3) -> [f32; 3] {
        let Some((_, f, w)) = self.nearest(p) else { return [0.5; 3] };
        let c = self.faces[f].map(|(_, c)| self.colours.get(c as usize).copied().unwrap_or([128; 3]));
        [0, 1, 2].map(|k| (c[0][k] as f32 * w.x + c[1][k] as f32 * w.y + c[2][k] as f32 * w.z) / 255.0)
    }
}
