//! Exact faces: what the matcher writes where no plain shape fits. Closed
//! skins are solid; open ones count as thin sheets.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI8, Ordering};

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
    /// How thick it is where it is a closed thin sheet, such as a fin.
    pub sheet: Option<f32>,
    /// No place inside is farther from the skin than this.
    pub deepest: f32,
    /// The picture on it, when it is a real thing.
    pub picture: Option<Pictured>,
    nodes: Vec<Node>,
    order: Vec<u32>,
    sides: Option<Arc<Sides>>,
}

/// The colours of a real thing (voxel-real) on its skin.
#[derive(Clone, Debug)]
pub struct Pictured {
    pub real: Arc<voxel_real::Real>,
    /// The thing's own face for each face of the skin.
    pub faces: Vec<u32>,
    /// How much of its own colour it keeps under a given one.
    pub keep: f32,
    /// How light it is all over.
    pub light: f32,
    /// New colours for its main ones (`Real::tones`), where they get any.
    pub new: [Option<Vec3>; 3],
    /// For voxels: where it is not solid it is a shell, at least this thick.
    pub shell: f32,
}

/// Which side of the skin a place is on, told from the nearest place of the
/// skin alone: much faster than going round all of it.
#[derive(Debug)]
struct Sides {
    /// Of each face: the ways out at its corners, at the edges opposite to
    /// them, and its own.
    ways: Vec<[Vec3; 7]>,
    /// How often the skin wraps round the place just outside of each; not
    /// 0 where parts of the skin run into each other.
    outside: Vec<[AtomicI8; 7]>,
}

const UNKNOWN: i8 = i8::MIN;
const UNCLEAR: i8 = i8::MAX;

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
            sheet: None,
            picture: None,
            nodes: Vec::new(),
            order: Vec::new(),
            sides: None,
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
        if s.closed {
            s.sides = s.find_sides().map(Arc::new);
        }
        s
    }

    /// Says that it is a thin sheet, however wide it is: twice its volume
    /// over its area is how thick.
    pub fn as_sheet(mut self) -> Skin {
        let (mut volume, mut area) = (0.0, 0.0);
        for f in 0..self.faces.len() {
            let [a, b, c] = self.corners(f).map(|p| p - self.bounds.0);
            volume += a.dot(b.cross(c)) / 6.0;
            area += (b - a).cross(c - a).length() * 0.5;
        }
        self.sheet = Some(2.0 * volume.abs() / area.max(1e-12));
        self
    }

    /// Places on an edge that has not just two faces going opposite ways get
    /// no way out: there the slow way decides.
    fn find_sides(&self) -> Option<Sides> {
        type Key = [i32; 3];
        let key = |p: Vec3| -> Key { (p * 1e5).round().as_ivec3().to_array() };
        let mut corner: HashMap<Key, Vec3> = HashMap::new();
        let mut edge: HashMap<(Key, Key), (Vec3, i32, i32)> = HashMap::new();
        let way = |f: usize| {
            let [a, b, c] = self.corners(f);
            (b - a).cross(c - a).normalize_or_zero()
        };
        for f in 0..self.faces.len() {
            let (at, n) = (self.corners(f), way(f));
            let k = at.map(key);
            for i in 0..3 {
                let (j, l) = ((i + 1) % 3, (i + 2) % 3);
                let turn = (at[j] - at[i]).normalize_or_zero().dot((at[l] - at[i]).normalize_or_zero());
                *corner.entry(k[i]).or_default() += n * turn.clamp(-1.0, 1.0).acos();
                if k[j] == k[l] {
                    continue;
                }
                let (e, to) = if k[j] < k[l] { ((k[j], k[l]), 1) } else { ((k[l], k[j]), -1) };
                let e = edge.entry(e).or_default();
                *e = (e.0 + n, e.1 + to, e.2 + 1);
            }
        }
        let mut torn = 0;
        for (k, e) in &mut edge {
            if e.1 != 0 || e.2 != 2 {
                e.0 = Vec3::ZERO;
                corner.insert(k.0, Vec3::ZERO);
                corner.insert(k.1, Vec3::ZERO);
                torn += 1;
            }
        }
        if torn * 5 > edge.len() {
            return None;
        }
        let ways = (0..self.faces.len()).map(|f| {
            let k = self.corners(f).map(key);
            let mut w = [way(f); 7];
            for i in 0..3 {
                let (a, b) = (k[(i + 1) % 3], k[(i + 2) % 3]);
                w[i] = corner[&k[i]];
                w[3 + i] = edge.get(&(a.min(b), a.max(b))).map_or(Vec3::ZERO, |e| e.0);
            }
            w
        });
        Some(Sides {
            ways: ways.collect(),
            outside: self.faces.iter().map(|_| [UNKNOWN; 7].map(AtomicI8::new)).collect(),
        })
    }

    /// Whether a place is inside, given the nearest place of the skin.
    fn holds(&self, p: Vec3, (d, f, w): (f32, usize, Vec3)) -> bool {
        let slow = || self.winding(p).abs() > 0.5;
        let Some(s) = &self.sides else { return slow() };
        let [a, b, c] = self.corners(f);
        let to = p - (a * w.x + b * w.y + c * w.z);
        // On a corner two weights are 0, on an edge the one opposite to it.
        let none = w.to_array().map(|v| v == 0.0);
        let k = match none.iter().filter(|n| **n).count() {
            0 => 6,
            1 => 3 + none.iter().position(|n| *n).unwrap_or(0),
            _ => none.iter().position(|n| !*n).unwrap_or(0),
        };
        let way = s.ways[f][k].normalize_or_zero();
        let up = to.dot(way);
        // Where the skin folds sharply the face and its corner may differ.
        if up.abs() < d * 0.1 || d < 1e-7 || up * to.dot(s.ways[f][6]) <= 0.0 {
            return slow();
        }
        let mut out = s.outside[f][k].load(Ordering::Relaxed);
        if out == UNKNOWN {
            let off = (b - a).cross(c - a).length().sqrt() * 0.02;
            // The same all over it, or else other faces run through it.
            let one = [a, b, c];
            let (x, y) = (one[(k + 1) % 3], one[(k + 2) % 3]);
            let spread = match k {
                0..3 => vec![one[k]],
                3..6 => [0.1, 0.35, 0.65, 0.9].map(|t| x.lerp(y, t)).to_vec(),
                _ => {
                    let mid = (a + b + c) / 3.0;
                    let far = one.map(|q| mid.lerp(q, 0.85));
                    let half = one.map(|q| mid.lerp(q, 0.45));
                    let side = one.map(|q| mid.lerp(q, -0.45));
                    [&[mid][..], &far, &half, &side].concat()
                }
            };
            let first = self.winding(spread[0] + way * off).round();
            let clear = spread.iter().all(|at| {
                let (over, under) = [off, -off].map(|o| self.winding(at + way * o)).into();
                (over - first).abs() < 0.1 && (under - first - 1.0).abs() < 0.1
            });
            out = if clear { first.clamp(-100.0, 100.0) as i8 } else { UNCLEAR };
            s.outside[f][k].store(out, Ordering::Relaxed);
        }
        if out == UNCLEAR {
            return slow();
        }
        out + (up < 0.0) as i8 != 0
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

    fn boxed(&self, p: Vec3) -> bool {
        p.cmpge(self.bounds.0).all() && p.cmple(self.bounds.1).all()
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        let Some(near) = self.nearest(p) else { return 1e9 };
        let d = near.0;
        if let Some(shell) = self.shell() {
            return self.shelled(p, near, shell);
        }
        if self.closed {
            if d <= self.deepest && self.boxed(p) && self.holds(p, near) {
                -d
            } else {
                d
            }
        } else {
            d - self.half
        }
    }

    /// The distance, or something at least as big as `most` if it is not
    /// nearer than that.
    pub fn distance_within(&self, p: Vec3, most: f32) -> f32 {
        if let Some(shell) = self.shell() {
            let near = self.nearest_within(p, most);
            // Far from the skin, but it may be deep inside.
            let near = near.or_else(|| self.boxed(p).then(|| self.nearest(p)).flatten());
            return near.map_or(most, |n| self.shelled(p, n, shell));
        }
        if !self.closed {
            return self.nearest_within(p, most + self.half).map_or(most, |n| n.0 - self.half);
        }
        match self.nearest_within(p, most) {
            Some(near) if near.0 <= self.deepest && self.boxed(p) && self.holds(p, near) => -near.0,
            Some((d, _, _)) => d,
            // Far from the skin, but it may be deep inside.
            None if most < self.deepest && self.boxed(p) && self.winding(p).abs() > 0.5 => self.distance(p),
            None => most,
        }
    }

    fn shell(&self) -> Option<f32> {
        self.picture.as_ref().map(|o| o.shell).filter(|s| *s > 0.0)
    }

    /// Scanned and built things are often open below or made of single
    /// sheets: solid where the skin goes well round a place, else a shell
    /// that lies behind the skin.
    fn shelled(&self, p: Vec3, (d, f, w): (f32, usize, Vec3), shell: f32) -> f32 {
        if self.boxed(p) && self.winding(p).abs() > 0.5 {
            return -d;
        }
        let [a, b, c] = self.corners(f);
        let to = p - (a * w.x + b * w.y + c * w.z);
        if to.dot((b - a).cross(c - a)) <= 0.0 {
            (d - shell).max(-d)
        } else {
            d
        }
    }

    /// What the picture shows at a place, no finer than `dot`, on a thing of
    /// the colour `given`.
    pub fn pictured(&self, p: Vec3, dot: f32, given: Vec3) -> Option<voxel_real::Look> {
        let o = self.picture.as_ref()?;
        let (_, f, w) = self.nearest(p)?;
        let mut look = o.real.look(o.faces[f] as usize, w, dot);
        if o.keep < 1.0 {
            // Each of its main colours may get one of its own.
            let around = o.real.around(o.faces[f] as usize, w);
            let given = match &o.new {
                [None, None, None] => Some((given, o.light)),
                new => {
                    let k = o.real.tone(look.rgb.lerp(around, 0.3));
                    let was = o.real.tones.get(k).map_or(o.light, |t| voxel_real::light(t.0));
                    new.get(k).copied().flatten().map(|c| (c, was))
                }
            };
            if let Some((given, was)) = given {
                // Its small lights and darks stay: carving, seams and dirt.
                // Large ones, such as another stuff beside it, only a little.
                let (here, around) = (voxel_real::light(look.rgb) + 0.02, voxel_real::light(around) + 0.02);
                let shade = (here / around).powf(0.8) * (around / (was + 0.02)).powf(0.35);
                look.rgb = (given * shade.clamp(0.25, 2.0)).min(Vec3::ONE).lerp(look.rgb, o.keep);
            }
        }
        Some(look)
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

    /// Two boxes that run into each other, and one with a sharp dent.
    #[test]
    fn the_nearest_face_tells_inside_from_outside() {
        let (a, mut b) = (cube(Vec3::new(1.0, 0.5, 0.6)), cube(Vec3::new(0.4, 1.0, 0.3)));
        b.points.iter_mut().for_each(|p| *p += Vec3::new(0.37, 0.21, 0.13));
        let mut points = a.points.clone();
        points.extend(&b.points);
        let mut faces = a.faces.clone();
        faces.extend(b.faces.iter().map(|f| f.map(|c| (c.0 + 8, 0))));
        let both = Skin::new(points, faces, vec![[0; 3]], 0.0, 0.0);
        let mut dent = cube(Vec3::ONE);
        let last = dent.points.len() as u32;
        // The face on +z sinks to a point near the back.
        let quad: Vec<_> = dent.faces.drain(2..4).collect();
        let round = [quad[0][0], quad[0][1], quad[0][2], quad[1][2]];
        dent.points.push(Vec3::new(0.2, 0.1, -0.8));
        for k in 0..4 {
            dent.faces.push([round[k], round[(k + 1) % 4], (last, 0)]);
        }
        let dent = Skin::new(dent.points, dent.faces, vec![[0; 3]], 0.0, 0.0);
        for (n, s) in [both, dent].iter().enumerate() {
            assert!(s.sides.is_some());
            for i in 0..20000u32 {
                let r = |k: u32| (i.wrapping_mul(0x9E37_79B1).rotate_left(k * 9) % 1000) as f32 / 1000.0 - 0.5;
                let p = Vec3::new(r(0), r(1), r(2)) * 2.6;
                let near = s.nearest(p).unwrap();
                if near.0 > 1e-3 {
                    assert_eq!(s.holds(p, near), s.winding(p).abs() > 0.5, "{n} {p}");
                }
            }
        }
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
