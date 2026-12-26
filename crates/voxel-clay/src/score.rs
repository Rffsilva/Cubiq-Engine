//! Faces cut along the rims of lines, paint and thin strokes, so that these
//! are crisp and whole however large the faces around them are.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::field::{Field, Group};
use crate::mesh::spread;
use crate::model::{Lay, Op};
use crate::shape::Shape;

/// Lines are drawn at least this wide, as a share of the model's size: about
/// a dot of a picture of all of it.
pub const THIN: f32 = 0.0012;

/// More faces than this are not cut any finer.
pub const MOST: usize = 600_000;

/// The strokes that the grid of `cell` would break up: the faces are made
/// without them, and [`lift`] presses them in afterwards. `lines` false:
/// those that only the pictures on the faces show.
pub fn fine(f: &Field, g: &Group, cell: f32, lines: bool) -> Vec<usize> {
    let thin = |i: &usize| {
        let it = &f.model.items[*i];
        let Op::Press(by) = it.op else { return false };
        match (it.lay, lines) {
            (Lay::No, true) => matches!(it.shape, Shape::Tube { .. }) && f.width(*i) < cell * 3.0,
            (Lay::No, false) => false,
            (_, true) => true,
            (_, false) => by.abs() < cell * 1.5,
        }
    };
    g.items.iter().copied().filter(thin).collect()
}

/// Whether a stroke goes in so far that a picture on flat faces would not
/// pass for it: a car's grille, a drawer's panel.
fn is_deep(f: &Field, i: usize) -> bool {
    matches!(f.model.items[i].op, Op::Press(by) if by.abs() > f.size * 0.003)
}

/// How far the strokes a group leaves out move places on it. `lines` false:
/// only the deep ones.
pub fn lift(f: &Field, g: &Group, at: &[Vec3], lines: bool) -> Vec<Vec3> {
    let skip: Vec<usize> = g.skip.iter().copied().filter(|i| lines || is_deep(f, *i)).collect();
    if skip.is_empty() {
        return vec![Vec3::ZERO; at.len()];
    }
    let one = |p: &Vec3| {
        let mut by = 0.0;
        let mut pressed = crate::field::Pressed::default();
        for &i in &skip {
            let it = &f.model.items[i];
            if let Op::Press(b) = it.op {
                let felt = f.felt(i, *p);
                if felt > 0.0 {
                    by += pressed.more(it.lay, b * felt);
                }
            }
        }
        if by == 0.0 {
            Vec3::ZERO
        } else {
            f.slope(g, *p, f.size * 2e-4) * by
        }
    };
    spread(at.chunks(2000).collect(), |c| c.iter().map(one).collect::<Vec<_>>()).concat()
}

/// Whether a face is in a pressed line or beside it: its rim is sharp.
pub fn on_line(f: &Field, g: &Group, c: [Vec3; 3]) -> bool {
    let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    g.skip.iter().any(|&i| {
        let (a, b) = f.around_item(i);
        f.model.items[i].lay == Lay::Line && lo.cmple(b).all() && hi.cmpge(a).all() && c.iter().any(|p| f.depth(i, *p) > -0.1)
    })
}

/// A shape whose rim is cut into the faces.
struct Rim {
    item: usize,
    lo: Vec3,
    hi: Vec3,
    /// Its thinnest, and how long faces may be along it.
    wide: f32,
    long: f32,
    /// Along the straight sides of an outline faces may be this long.
    side: f32,
    /// The corners of a flat outline.
    corners: Vec<Vec2>,
    press: bool,
    /// How far in from its rim faces must be small too.
    band: f32,
    /// How deep in to cut: 0 at the rim, 1 in the middle.
    steps: &'static [f32],
}

impl Rim {
    /// How long faces may be that reach `r` around a place.
    fn long(&self, f: &Field, p: Vec3, r: f32) -> f32 {
        let it = f.lies(self.item);
        let Shape::Plate { plane, .. } = &it.shape else { return self.long };
        let q = plane.flat(it.back.transform_point3(p)).0;
        let near = (r * 1.2 + self.band) / it.stretch.max(1e-9);
        if self.corners.iter().any(|c| c.distance_squared(q) < near * near) {
            self.long
        } else {
            self.side
        }
    }

    /// More than 0 inside the cut of a step.
    fn inside(&self, f: &Field, step: f32, p: Vec3) -> f32 {
        if self.press {
            f.depth(self.item, p) - step
        } else {
            -f.edge(self.item, p)
        }
    }
}

/// The corners of an outline that turn by more than a little.
fn sharp(line: &[Vec2]) -> Vec<Vec2> {
    let n = line.len();
    (0..n)
        .filter(|i| {
            let (a, p, b) = (line[(i + n - 1) % n], line[*i], line[(i + 1) % n]);
            (p - a).normalize_or_zero().dot((b - p).normalize_or_zero()) < 0.9
        })
        .map(|i| line[i])
        .collect()
}

fn rims(f: &Field, g: &Group, lines: bool) -> Vec<Rim> {
    let mut out = Vec::new();
    for &i in &g.items {
        let it = &f.model.items[i];
        let press = g.skip.contains(&i);
        if !lines && !(press && is_deep(f, i)) {
            continue;
        }
        // The edge of fur is soft.
        let furry = f.model.colours[it.colour].surface == crate::model::Surface::Fur;
        if !press && (it.op != Op::Paint || it.blend > 0.0 || furry) {
            continue;
        }
        let (lo, hi) = f.around_item(i);
        let room = Vec3::splat(f.width(i) * 0.5);
        let wide = f.width(i).max(f.size * THIN);
        let long = if it.lay == Lay::Line {
            // Bends of a line are its own matter; a face may be long along it.
            (wide * 0.8).max(f.size / 170.0).min((hi - lo).max_element() / 8.0).max(wide * 0.5)
        } else if matches!(it.shape, Shape::Tube { .. }) {
            (wide * 0.8).max(f.size / 170.0)
        } else if press {
            // About as fine as its wall is wide, or corners would be cut off it.
            let wall = if let Op::Press(by) = it.op { by.abs() * 1.3 } else { 0.0 };
            wall.min(wide * 0.7).max(f.size / 1000.0)
        } else {
            (wide * 0.7).max(f.size / 700.0)
        };
        // What is pressed in or out is painted to the same rim.
        let twin = |j: &usize| {
            let o = &f.model.items[*j];
            matches!(o.op, Op::Press(_)) && o.lay == it.lay && o.line == it.line && o.frame == it.frame && o.within == it.within
        };
        if !press && it.lay != Lay::No && i > 0 && g.skip.contains(&(i - 1)) && twin(&(i - 1)) {
            continue;
        }
        let (corners, side) = match &it.shape {
            Shape::Plate { line, .. } if press => (sharp(line), (wide * 0.7).min(long * 5.0).max(long)),
            _ => (Vec::new(), long),
        };
        out.push(Rim {
            side,
            corners,
            item: i,
            lo: lo - room,
            hi: hi + room,
            wide,
            long,
            press,
            band: match it.op {
                Op::Press(by) if it.lay.is_pane() => by.abs(),
                Op::Press(_) => wide,
                _ => 0.0,
            },
            steps: match it.lay {
                Lay::Inlay | Lay::Stamp if press => &[0.0, 1.0],
                _ if press => &[0.0, 0.5, 0.84],
                _ => &[0.0],
            },
        });
    }
    out
}

pub type Edge = (u32, u32);

fn edge(a: u32, b: u32) -> Edge {
    (a.min(b), a.max(b))
}

/// The longest side of a face: the same one from both faces beside it.
pub fn longest(at: &[Vec3], t: &[u32; 3]) -> Edge {
    let e = [edge(t[0], t[1]), edge(t[1], t[2]), edge(t[2], t[0])];
    let long = |e: &Edge| at[e.0 as usize].distance_squared(at[e.1 as usize]);
    let (mut best, mut far) = (e[0], long(&e[0]));
    for x in &e[1..] {
        let l = long(x);
        if l > far || l == far && *x > best {
            (best, far) = (*x, l);
        }
    }
    best
}

/// Halves a face along its marked sides, the longest first.
fn halve(at: &[Vec3], marked: &HashMap<Edge, u32>, t: [u32; 3], out: &mut Vec<[u32; 3]>) {
    let mut best: Option<(f32, usize, u32)> = None;
    for k in 0..3 {
        let e = edge(t[k], t[(k + 1) % 3]);
        if let Some(m) = marked.get(&e) {
            let l = at[e.0 as usize].distance_squared(at[e.1 as usize]);
            if best.is_none_or(|b| l > b.0) {
                best = Some((l, k, *m));
            }
        }
    }
    let Some((_, k, m)) = best else {
        out.push(t);
        return;
    };
    let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
    halve(at, marked, [a, m, c], out);
    halve(at, marked, [m, b, c], out);
}

/// Halves the faces along the marked sides and all that must go with them.
/// `middle` says where the new corner between two others lies.
pub fn halve_all(
    at: &mut Vec<Vec3>,
    faces: &mut Vec<[u32; 3]>,
    mut marked: HashMap<Edge, u32>,
    middle: impl Fn(Vec3, Vec3, Vec3) -> Vec3 + Sync,
) {
    // A face is only ever cut across its longest side first.
    loop {
        let more: Vec<Edge> = faces
            .iter()
            .filter(|t| (0..3).any(|k| marked.contains_key(&edge(t[k], t[(k + 1) % 3]))))
            .map(|t| longest(at, t))
            .filter(|e| !marked.contains_key(e))
            .collect();
        if more.is_empty() {
            break;
        }
        marked.extend(more.into_iter().map(|e| (e, 0)));
    }
    let mut list: Vec<Edge> = marked.keys().copied().collect();
    list.sort_unstable();
    let one = |e: &Edge| {
        let (a, b) = (at[e.0 as usize], at[e.1 as usize]);
        middle(a, b, (a + b) * 0.5)
    };
    let new = spread(list.chunks(500).collect(), |c| c.iter().map(one).collect::<Vec<_>>()).concat();
    for (e, p) in list.into_iter().zip(new) {
        marked.insert(e, at.len() as u32);
        at.push(p);
    }
    let mut out = Vec::with_capacity(faces.len() + marked.len() * 2);
    for t in faces.iter() {
        halve(at, &marked, *t, &mut out);
    }
    *faces = out;
}

/// Cuts the faces of a group. `bent`: new corners go onto the surface; else
/// flat faces stay flat. `lines` false: only along what goes in deep.
pub fn score(f: &Field, g: &Group, at: &mut Vec<Vec3>, faces: &mut Vec<[u32; 3]>, bent: bool, lines: bool) {
    let rims = rims(f, g, lines);
    if rims.is_empty() {
        return;
    }
    let ends = |at: &[Vec3], t: &[u32; 3]| {
        let c = t.map(|i| at[i as usize]);
        (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]))
    };
    let meets = |a: &(Vec3, Vec3), r: &Rim| a.0.cmple(r.hi).all() && a.1.cmpge(r.lo).all();
    // Faces near a rim made small enough to follow it.
    for _ in 0..16 {
        if faces.len() > MOST {
            break;
        }
        let long = |t: &[u32; 3]| {
            let b = ends(at, t);
            let c = t.map(|i| at[i as usize]);
            let mid = (c[0] + c[1] + c[2]) / 3.0;
            let r = c.iter().map(|p| p.distance(mid)).fold(0.0, f32::max);
            let l = c[0].distance(c[1]).max(c[1].distance(c[2])).max(c[2].distance(c[0]));
            rims.iter().any(|k| {
                l > k.long && meets(&b, k) && {
                    let d = f.edge(k.item, mid);
                    d < r * 1.3 && d > -r * 1.3 - k.band && l > k.long(f, mid, r)
                }
            })
        };
        let todo: Vec<bool> = spread(faces.chunks(1000).collect(), |c| c.iter().map(long).collect::<Vec<_>>()).concat();
        let mut marked: HashMap<Edge, u32> = HashMap::new();
        for (t, _) in faces.iter().zip(&todo).filter(|t| *t.1) {
            marked.insert(longest(at, t), 0);
        }
        if marked.is_empty() {
            break;
        }
        let e = f.size * 2e-4;
        halve_all(at, faces, marked, |a, b, mid| {
            if !bent {
                return mid;
            }
            let mut p = mid;
            for _ in 0..2 {
                p -= f.slope(g, p, e) * f.at(g, p).d * 0.95;
            }
            if p.distance(mid) < a.distance(b) * 0.2 { p } else { mid }
        });
    }
    for r in &rims {
        for step in r.steps {
            cut(f, r, *step, at, faces);
        }
    }
}

/// Cuts all faces along one line where a rim is felt equally.
fn cut(f: &Field, r: &Rim, step: f32, at: &mut Vec<Vec3>, faces: &mut Vec<[u32; 3]>) {
    if faces.len() > MOST {
        return;
    }
    let near: Vec<usize> = (0..faces.len())
        .filter(|t| {
            let c = faces[*t].map(|i| at[i as usize]);
            c[0].min(c[1]).min(c[2]).cmple(r.hi).all() && c[0].max(c[1]).max(c[2]).cmpge(r.lo).all()
        })
        .collect();
    let mut corner: HashMap<u32, bool> = HashMap::new();
    // How far outside of the shape each corner is.
    let mut off: HashMap<u32, f32> = HashMap::new();
    let mut sides: Vec<Edge> = Vec::new();
    for t in &near {
        let v = faces[*t];
        for k in 0..3 {
            corner.entry(v[k]).or_insert_with(|| {
                let p = at[v[k] as usize];
                let d = f.edge(r.item, p);
                off.insert(v[k], d);
                d < 0.0 && r.inside(f, step, p) > 0.0
            });
            sides.push(edge(v[k], v[(k + 1) % 3]));
        }
    }
    sides.sort_unstable();
    sides.dedup();
    // Near the middle of a stroke the two sides of a cut lie close together.
    let gap = r.wide * if r.press { (1.0 - step) * 0.6 } else { 0.25 }.clamp(0.06, 0.25);
    // Where each side crosses the line, from its first corner on.
    let cross = |e: &Edge| -> Vec<Vec3> {
        let (a, b) = (at[e.0 as usize], at[e.1 as usize]);
        let long = a.distance(b);
        // Too far off, both of them, for the line to come between.
        if off[&e.0].min(off[&e.1]) > 0.0 && off[&e.0] + off[&e.1] > long * 1.2 {
            return Vec::new();
        }
        let n = (long / gap).ceil().clamp(2.0, 60.0) as usize;
        let last = corner[&e.1];
        let mut was = (0.0f32, corner[&e.0]);
        let mut out = Vec::new();
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let now = if i == n { last } else { r.inside(f, step, a.lerp(b, t)) > 0.0 };
            if now != was.1 {
                let (mut lo, mut hi) = (was.0, t);
                for _ in 0..9 {
                    let mid = (lo + hi) * 0.5;
                    if (r.inside(f, step, a.lerp(b, mid)) > 0.0) == was.1 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                out.push(a.lerp(b, ((lo + hi) * 0.5).clamp(0.004, 0.996)));
            }
            was = (t, now);
        }
        out
    };
    let found = spread(sides.chunks(500).collect(), |c| c.iter().map(&cross).collect::<Vec<_>>()).concat();
    let mut points: HashMap<Edge, Vec<u32>> = HashMap::new();
    for (e, p) in sides.into_iter().zip(found) {
        if !p.is_empty() {
            let from = at.len() as u32;
            points.insert(e, (from..from + p.len() as u32).collect());
            at.extend(p);
        }
    }
    let mut more: Vec<[u32; 3]> = Vec::new();
    for t in near {
        let v = faces[t];
        // All around the face: the corners, and the crossings between them.
        let mut ring: Vec<(u32, Option<bool>)> = Vec::new();
        for k in 0..3 {
            let (a, b) = (v[k], v[(k + 1) % 3]);
            ring.push((a, Some(corner[&a])));
            if let Some(p) = points.get(&edge(a, b)) {
                let new = |i: &u32| (*i, None);
                if a < b {
                    ring.extend(p.iter().map(new));
                } else {
                    ring.extend(p.iter().rev().map(new));
                }
            }
        }
        if ring.len() == 3 {
            continue;
        }
        let first = ring.iter().position(|r| r.1.is_none()).unwrap_or(0);
        ring.rotate_left(first);
        let all: Vec<Vec3> = ring.iter().filter(|r| r.1.is_none()).map(|r| at[r.0 as usize]).collect();
        let heart = all.iter().sum::<Vec3>() / all.len() as f32;
        let inner = r.inside(f, step, heart) > 0.0;
        // What lies on the other side than the middle is cut off.
        let mut core = Vec::new();
        let mut out: Vec<[u32; 3]> = Vec::new();
        let n = ring.len();
        let starts: Vec<usize> = (0..n).filter(|i| ring[*i].1.is_none()).collect();
        // Between two crossings without a corner it is the other side than
        // before; with one the corner tells.
        let known = starts.iter().enumerate().find_map(|(k, s)| Some((k, ring[(s + 1) % n].1?)));
        for (k, s) in starts.iter().enumerate() {
            let end = starts.get(k + 1).copied().unwrap_or(n);
            let arc: Vec<u32> = (*s..=end).map(|i| ring[i % n].0).collect();
            let inside = known.is_some_and(|(j, side)| side == (k.abs_diff(j) % 2 == 0));
            if inside == inner {
                core.extend(&arc[..arc.len() - 1]);
            } else {
                core.push(arc[0]);
                fan(at, &arc, &mut out);
            }
        }
        fan(at, &core, &mut out);
        if let Some((first, rest)) = out.split_first() {
            faces[t] = *first;
            more.extend(rest);
        }
    }
    faces.extend(more);
}

/// Fills a flat piece that bulges nowhere inward, as evenly as it can.
fn fan(at: &[Vec3], ring: &[u32], out: &mut Vec<[u32; 3]>) {
    let n = ring.len();
    if n < 3 {
        return;
    }
    let good = |a: usize, b: usize, c: usize| {
        let p = [a, b, c].map(|i| at[ring[i] as usize]);
        let long = p[0]
            .distance_squared(p[1])
            .max(p[1].distance_squared(p[2]))
            .max(p[2].distance_squared(p[0]));
        (p[1] - p[0]).cross(p[2] - p[0]).length() / long.max(1e-20)
    };
    // The best way to fill the points from i to j, from few to many.
    let mut best = vec![(f32::MAX, 0usize); n * n];
    for wide in 2..n {
        for i in 0..n - wide {
            let j = i + wide;
            let mut b = (-1.0, i + 1);
            for k in i + 1..j {
                let q = good(i, k, j).min(best[i * n + k].0).min(best[k * n + j].0);
                if q > b.0 {
                    b = (q, k);
                }
            }
            best[i * n + j] = b;
        }
    }
    let mut todo = vec![(0, n - 1)];
    while let Some((i, j)) = todo.pop() {
        if j - i < 2 {
            continue;
        }
        let k = best[i * n + j].1;
        if good(i, k, j) > 1e-5 || n == 3 {
            out.push([ring[i], ring[k], ring[j]]);
        }
        todo.extend([(i, k), (k, j)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_with_points_on_its_sides_is_filled_whole() {
        let at = [Vec3::ZERO, Vec3::X * 0.3, Vec3::X * 0.7, Vec3::X, Vec3::Y, Vec3::Y * 0.5];
        let mut out = Vec::new();
        fan(&at, &[0, 1, 2, 3, 4, 5], &mut out);
        let area = |t: &[u32; 3]| {
            let c = t.map(|i| at[i as usize]);
            (c[1] - c[0]).cross(c[2] - c[0]).z * 0.5
        };
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|t| area(t) > 1e-3));
        assert!((out.iter().map(area).sum::<f32>() - 0.5).abs() < 1e-6);
    }
}
