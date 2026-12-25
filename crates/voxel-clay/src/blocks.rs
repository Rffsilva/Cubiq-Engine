//! A model made ready for voxels of one size, as someone who builds with
//! blocks would redraw it: what is finer than a voxel becomes one voxel
//! wide or goes, rows that are too close lose every second piece, small
//! edges move onto the grid.

use std::collections::{HashMap, HashSet};

use glam::{Affine3A, Mat3A, Vec2, Vec3};

use crate::model::{Colour, Item, Lay, Marks, Model, Op};
use crate::shape::{Plane, Shape};

/// What becomes of a shape that is too fine to be filled as it is.
#[derive(Clone, Debug)]
pub enum Mark {
    Plain,
    /// Thin all along: drawn as a line only.
    Line,
    /// Round, and drawn as a line too where it is thin.
    Rod,
    /// Made one voxel thick: where it was before, and which way and how
    /// thin, in voxels.
    Thick(Vec3, Vec3, Vec3, f32),
}

/// A line of single voxels through some places.
#[derive(Clone, Debug)]
pub struct Line {
    pub item: usize,
    pub through: Vec<Vec3>,
    /// How thick it is, in voxels.
    pub thick: f32,
    /// One of very many: hairs, not scratches.
    pub mass: bool,
}

/// Paint no bigger than a voxel: it colours the one nearest to its middle.
#[derive(Clone, Debug)]
pub struct Dot {
    pub at: Vec3,
    pub colour: usize,
    pub part: usize,
}

pub struct Fit {
    pub model: Model,
    /// For each item of the model.
    pub marks: Vec<Mark>,
    /// Items that show as a few voxels only, and are meant to.
    pub small: Vec<bool>,
    /// Lines much thinner than a voxel.
    pub fine: Vec<bool>,
    pub dots: Vec<Dot>,
    pub lines: Vec<Line>,
}

/// A box around a shape, turned with it. Lengths in voxels.
#[derive(Clone, Copy, Debug)]
struct Size {
    mid: Vec3,
    way: [Vec3; 3],
    long: Vec3,
}

/// Half a voxel is seen, less is not.
const SEEN: f32 = 0.35;
/// Thinner than this share of a voxel, a painted band is left out.
const BAND: f32 = 0.15;
/// A string this thin is still drawn, as one voxel.
const STRING: f32 = 0.03;
/// Something round with a smaller radius may pass between the middles of all
/// voxels around it.
const SLIM: f32 = 0.74;
/// The least free room between two copies, in voxels.
const FREE: f32 = 0.95;
/// Up to here a shape counts as one voxel wide.
const ONE: f32 = 1.25;

fn size_of(i: &Item, cell: f32) -> Size {
    let m = i.frame.matrix3;
    let axes = [m.x_axis, m.y_axis, m.z_axis].map(Vec3::from);
    let len = Vec3::new(axes[0].length(), axes[1].length(), axes[2].length());
    let way = axes.map(|a| a.normalize_or(Vec3::Y));
    let (lo, hi) = i.shape.bounds();
    let mut mid = i.frame.transform_point3((lo + hi) * 0.5);
    let mut long = (hi - lo) * len / cell;
    let mut way = way;
    match &i.shape {
        Shape::Tube { stops, .. } => {
            let (a, b) = (stops[0].at, stops[stops.len() - 1].at);
            let (a, b) = (i.frame.transform_point3(a), i.frame.transform_point3(b));
            let k = i.stretch / cell;
            let (w, t) = stops.iter().fold((0.0f32, 0.0f32), |m, s| (m.0.max(s.wide), m.1.max(s.thin)));
            let bent = stops.windows(2).map(|w| w[0].at.distance(w[1].at)).sum::<f32>() * i.stretch > (b - a).length() * 1.3;
            if !bent && let Some(dir) = (b - a).try_normalize() {
                let side = i.frame.transform_vector3(stops[0].side);
                let side = (side - dir * side.dot(dir)).normalize_or(dir.any_orthonormal_vector());
                way = [dir, side, dir.cross(side)];
                mid = (a + b) * 0.5;
                long = Vec3::new((b - a).length() / cell, 2.0 * w * k, 2.0 * t * k);
            }
        }
        // A slanted strip is as wide as it is across, not as its box.
        Shape::Plate { line, plane, .. } if line.len() > 2 => {
            let n = line.len();
            let (mut area, mut round, mut edge) = (0.0, 0.0, Vec2::ZERO);
            for k in 0..n {
                let (a, b) = (line[k], line[(k + 1) % n]);
                area += a.perp_dot(b) * 0.5;
                round += a.distance(b);
                if (b - a).length_squared() > edge.length_squared() {
                    edge = b - a;
                }
            }
            let (half, area) = (round * 0.25, area.abs());
            let deep = half * half - area;
            if deep > 0.0 {
                let wide = half - deep.sqrt();
                let across = edge.normalize_or(Vec2::X).perp();
                let (a, b) = line
                    .iter()
                    .map(|p| p.dot(across))
                    .fold((f32::MAX, f32::MIN), |m, v| (m.0.min(v), m.1.max(v)));
                if wide * 3.0 < half * 2.0 - wide && b - a < wide * 1.7 {
                    let (e, k) = (edge.normalize_or(Vec2::X), i.stretch / cell);
                    let c = plane.across();
                    way = [plane.back(e, 0.0), plane.back(e.perp(), 0.0), plane.back(Vec2::ZERO, 1.0)]
                        .map(|v| i.frame.transform_vector3(v).normalize_or(Vec3::Y));
                    long = Vec3::new((half * 2.0 - wide) * k, wide * k, long[c]);
                }
            }
        }
        _ => {}
    }
    Size { mid, way, long }
}

impl Size {
    fn sorted(&self) -> [f32; 3] {
        let mut v = self.long.to_array();
        v.sort_by(f32::total_cmp);
        v
    }

    /// Free room to the same shape moved by `d` metres, in voxels; with
    /// `least`, as if it were at least that wide.
    fn room(&self, d: Vec3, cell: f32, least: f32) -> f32 {
        (0..3)
            .map(|k| d.dot(self.way[k]).abs() / cell - self.long[k].max(least))
            .fold(f32::MIN, f32::max)
    }
}

impl Size {
    /// The axis along which copies `d` apart are free of each other.
    fn apart(&self, d: Vec3) -> usize {
        let r = [0, 1, 2].map(|k| d.dot(self.way[k]).abs() / self.long[k].max(1e-6));
        Vec3::from_array(r).max_position()
    }
}

/// The model's axis each axis of a frame runs along, if it stands square.
fn square(m: &Mat3A, loose: f32) -> Option<[usize; 3]> {
    let axes = [m.x_axis, m.y_axis, m.z_axis].map(|a| Vec3::from(a).normalize_or_zero());
    let mut out = [0; 3];
    for (o, a) in out.iter_mut().zip(axes) {
        *o = a.abs().max_position();
        if a.abs()[*o] < 1.0 - loose {
            return None;
        }
    }
    (out[0] != out[1] && out[1] != out[2] && out[0] != out[2]).then_some(out)
}

/// Turns a cylinder about its own middle line, which nobody sees, so that it
/// stands square if it can.
fn untwist(i: &mut Item) {
    let m = i.frame.matrix3;
    let up = Vec3::from(m.y_axis);
    let k = up.abs().max_position();
    let mut x = Vec3::ZERO;
    x[(k + 1) % 3] = 1.0;
    let x = (x - up * (x.dot(up) / up.length_squared().max(1e-12))).normalize_or(Vec3::X);
    let hand = m.determinant().signum();
    let z = x.cross(up.normalize_or(Vec3::Y)) * hand;
    let m = Mat3A::from_cols((x * m.x_axis.length()).into(), m.y_axis, (z * m.z_axis.length()).into());
    i.place(Affine3A::from_mat3_translation(m.into(), i.frame.translation.into()));
}

/// The edges of something `n` voxels wide around `mid` (in voxels), the same
/// on both sides of the middle.
fn on_grid(mid: f32, n: f32) -> f32 {
    let from = mid - n * 0.5;
    (from + 0.5 + 1e-3 * if mid < 0.0 { -1.0 } else { 1.0 }).floor() + n * 0.5
}

/// Gives a square shape whole voxels along the axes where `want` says how
/// many, by stretching and moving it.
fn snap(i: &mut Item, axes: [usize; 3], want: [Option<f32>; 3], cell: f32) {
    let (lo, hi) = i.shape.bounds();
    let mid = i.frame.transform_point3((lo + hi) * 0.5);
    let mut f = i.frame;
    let mut to = mid;
    for (own, k) in axes.into_iter().enumerate() {
        let col = Vec3::from(f.matrix3.col(own));
        let len = col.length();
        // Quite square: a slant of a few degrees would step sideways.
        let mut way = Vec3::ZERO;
        way[k] = col[k].signum();
        let now = (hi - lo)[own] * len / cell;
        let grow = match want[k] {
            Some(n) if now > 1e-6 => {
                to[k] = on_grid(mid[k] / cell, n) * cell;
                n / now
            }
            _ => 1.0,
        };
        *f.matrix3.col_mut(own) = (way * len * grow).into();
    }
    let new = Affine3A::from_mat3_translation(f.matrix3.into(), Vec3::ZERO);
    let off = new.transform_point3((lo + hi) * 0.5);
    i.place(Affine3A::from_mat3_translation(f.matrix3.into(), to - off));
}

fn moved(i: &mut Item, by: Vec3) {
    let mut f = i.frame;
    f.translation += glam::Vec3A::from(by);
    i.place(f);
}

/// Copies one line of the text made, in even steps: where they are among the
/// items. Rows of rows come as many lists.
fn rows(all: &[usize], sizes: &[Size]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut step = Vec3::ZERO;
    for &i in all {
        if let Some(row) = out.last_mut() {
            let d = sizes[i].mid - sizes[row[row.len() - 1]].mid;
            if row.len() == 1 || (d - step).length() < step.length() * 0.45 {
                step = d;
                row.push(i);
                continue;
            }
        }
        out.push(vec![i]);
    }
    out
}

/// Which of `n` copies stay when only every `step`th fits, evenly, as places
/// between the old ones.
fn spaced(n: usize, step: usize, closed: bool) -> Vec<f32> {
    if closed {
        let m = (n / step).max(1);
        return (0..m).map(|k| (k * n / m) as f32).collect();
    }
    let m = (n - 1) / step + 1;
    if m == 1 {
        return vec![(n - 1) as f32 * 0.5];
    }
    (0..m).map(|k| k as f32 * (n - 1) as f32 / (m - 1) as f32).collect()
}

/// Thins rows of thin things that stand closer than voxels can show.
fn thin_out(m: &mut Model, sizes: &mut [Size], gone: &mut [bool], cell: f32) {
    let mut sets: HashMap<(usize, u8, &'static str, usize, bool), Vec<usize>> = HashMap::new();
    let mut order = Vec::new();
    for (k, i) in m.items.iter().enumerate() {
        let op = match i.op {
            _ if i.lay != Lay::No || matches!(i.shape, Shape::Text(_) | Shape::Skin(_) | Shape::Wrap(_)) => continue,
            Op::Add if i.blend > 0.0 => continue,
            Op::Add => 0,
            Op::Cut => 1,
            Op::Paint => 2,
            _ => continue,
        };
        let key = (i.line, op, i.word, i.part, i.frame.matrix3.determinant() < 0.0);
        sets.entry(key)
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(k);
    }
    for key in order {
        let all = &sets[&key];
        if all.len() < 3 {
            continue;
        }
        let add = key.1 == 0;
        let single = rows(all, sizes);
        let mut work = |lists: Vec<Vec<Vec<usize>>>| {
            for row in lists {
                // `row`: items that stay or go together.
                let n = row.len();
                let of = |k: usize| sizes[row[k][0]];
                let step = of(1).mid - of(0).mid;
                let own = of(0);
                let true_room = own.room(step, cell, 0.0);
                // How long each is the way the row goes.
                let wide = own.long[own.apart(step)];
                let close = |d: Vec3| own.room(d, cell, 1.0) < FREE;
                // What touches is one thing.
                if n < 3 || wide > if add { 1.3 } else { 1.8 } || true_room < if add { 0.3 } else { 0.1 } || !close(step) {
                    continue;
                }
                let closed = n > 4 && (of(n - 1).mid - of(0).mid).length() < step.length() * 1.5;
                let Some(s) = (2..n.min(40)).find(|s| !close(of(*s).mid - of(0).mid)) else {
                    continue;
                };
                let keep = spaced(n, s, closed);
                let old: Vec<Vec<(Item, Size)>> = row
                    .iter()
                    .map(|l| l.iter().map(|i| (m.items[*i].clone(), sizes[*i])).collect())
                    .collect();
                for l in &row {
                    for i in l {
                        gone[*i] = true;
                    }
                }
                for (j, t) in keep.iter().enumerate() {
                    let (k, f) = (t.floor() as usize, t.fract());
                    for (e, i) in row[k].iter().enumerate() {
                        let (mut it, mut z) = old[k][e].clone();
                        if let Some((_, next)) = old.get(k + 1).and_then(|o| o.get(e)).filter(|_| f > 1e-3) {
                            let by = (next.mid - z.mid) * f;
                            moved(&mut it, by);
                            z.mid += by;
                        }
                        // Colours take turns as before.
                        if let Some((c, _)) = old[j % n].get(e) {
                            it.colour = c.colour;
                        }
                        (m.items[*i], sizes[*i], gone[*i]) = (it, z, false);
                    }
                }
            }
        };
        // Mostly rows, or thrown about without order?
        let even: usize = single.iter().filter(|r| r.len() > 2).map(|r| r.len()).sum();
        if even * 3 < all.len() * 2 {
            continue;
        }
        let n = single[0].len();
        let grid = single.len() > 2 && single.iter().all(|r| r.len() * 2 > n && r.len() <= n * 2);
        work(
            single
                .iter()
                .filter(|r| r.len() > 2)
                .map(|r| r.iter().map(|i| vec![*i]).collect())
                .collect(),
        );
        if grid {
            work(vec![single.clone()]);
        }
    }
}

/// Marks too fine for voxels get a voxel's width where that is not far
/// from the truth, or run into one shade.
fn wider(c: &mut Colour, cell: f32) {
    let Some((kind, to, every, amount)) = &mut c.marks else { return };
    let share = amount.clamp(0.0, 1.0);
    let need = match kind {
        Marks::Stripes => cell * 1.05 / share.min(1.0 - share).max(0.2),
        _ => cell * 2.4,
    };
    if *every >= need {
        return;
    }
    if *every * 3.2 >= need {
        *every = need;
    } else {
        c.rgb = c.rgb.lerp(*to, share);
        c.marks = None;
    }
}

/// The middle line of something thin all along, in the model.
fn spine(i: &Item, z: &Size, cell: f32) -> Vec<Vec3> {
    match &i.shape {
        Shape::Tube { stops, .. } => stops.iter().map(|s| i.frame.transform_point3(s.at)).collect(),
        Shape::Ring { big, arc, .. } => {
            let n = ((*big * i.stretch / cell * 8.0) as usize).clamp(8, 400);
            let half = arc.to_radians() * 0.5;
            (0..=n)
                .map(|k| {
                    let (s, c) = (half * (k as f32 / n as f32 * 2.0 - 1.0)).sin_cos();
                    i.frame.transform_point3(Vec3::new(c, 0.0, s) * *big)
                })
                .collect()
        }
        _ => {
            let k = z.long.max_position();
            // Its ends reach half a voxel less: that voxel is still filled.
            let half = z.way[k] * ((z.long[k] - 1.0) * 0.5).max(0.0) * cell;
            vec![z.mid - half, z.mid + half]
        }
    }
}

/// The thin stretches of something that is thick elsewhere: the stem of a
/// glass, the tip of a tail.
fn necks(i: &Item, cell: f32) -> Vec<Vec<Vec3>> {
    let k = i.stretch / cell;
    let mut out: Vec<Vec<Vec3>> = Vec::new();
    let mut go = false;
    let mut add = |p: Option<Vec3>| {
        let Some(p) = p else {
            go = false;
            return;
        };
        if !go {
            out.push(vec![]);
        }
        go = true;
        if let Some(l) = out.last_mut() {
            l.push(i.frame.transform_point3(p));
        }
    };
    match &i.shape {
        Shape::Tube { stops, .. } => {
            for s in stops {
                let r = s.wide.max(s.thin) * k;
                add((r < SLIM && r * 2.0 > STRING).then_some(s.at));
            }
        }
        Shape::Lathe { line } => {
            let (lo, hi) = i.shape.bounds();
            let n = ((hi.y - lo.y) * k * 3.0).ceil().clamp(1.0, 600.0);
            for j in 0..=n as usize {
                let y = lo.y + (hi.y - lo.y) * (j as f32 / n).clamp(0.002, 0.998);
                // Where the outline crosses this height.
                let mut cross: Vec<f32> = (0..line.len())
                    .filter_map(|a| {
                        let (a, b) = (line[a], line[(a + 1) % line.len()]);
                        ((a.y > y) != (b.y > y)).then_some(a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
                    })
                    .collect();
                cross.sort_by(f32::total_cmp);
                let r = cross.last().copied().unwrap_or(0.0) * k;
                let solid = i.shape.distance(Vec3::new(0.0, y, 0.0)) < 0.0;
                add((solid && r < SLIM && r * 2.0 > STRING).then_some(Vec3::new(0.0, y, 0.0)));
            }
        }
        _ => {}
    }
    out.retain(|l| l.len() > 1);
    out
}

/// A change of width smaller than this, in voxels, is no taper but a step.
const TAPER: f32 = 1.6;
/// Wider things may keep their steps: they look round or slanted.
const BROAD: f32 = 6.5;

/// How many whole voxels something `wide` gets: an even number if it stands
/// in the middle of the model, so that both sides are alike.
fn whole(wide: f32, mid: f32, axis: usize) -> f32 {
    if axis == 2 && mid.abs() < 0.05 {
        ((wide * 0.5).round() * 2.0).max(2.0)
    } else {
        wide.round().max(1.0)
    }
}

/// Slim things that taper a little become equally wide all along, by whole
/// voxels, and lie on the grid: barrels, grips, handles, legs.
fn even_out(i: &mut Item, cell: f32) {
    let k = i.stretch / cell;
    match &mut i.shape {
        Shape::Box { h, top, .. } => {
            // As the slants of a box go, both ends count half.
            let slant = Vec2::new(h.x, h.z) * (Vec2::ONE - *top).abs() * 2.0 * k;
            let wide = Vec2::new(h.x, h.z) * 2.0 * k;
            if slant == Vec2::ZERO || slant.max_element() > TAPER || wide.max_element() > BROAD {
                return;
            }
            h.x *= (1.0 + top.x) * 0.5;
            h.z *= (1.0 + top.y) * 0.5;
            *top = Vec2::ONE;
        }
        Shape::Cyl { r0, r1, h, .. } => {
            let wide = (*r0 + *r1) * k;
            if (*r0 - *r1).abs() * 2.0 * k > TAPER || !(ONE..BROAD).contains(&wide) || *h * k < wide || r0.min(*r1) * k < 0.3 {
                return;
            }
            let Some(axes) = square(&i.frame.matrix3, 0.002) else { return };
            let mean = (*r0 + *r1) * 0.5;
            (*r0, *r1) = (mean, mean);
            let mid = i.frame.transform_point3(Vec3::ZERO) / cell;
            let mut want = [None; 3];
            for own in [0, 2] {
                want[axes[own]] = Some(whole(wide, mid[axes[own]], axes[own]));
            }
            snap(i, axes, want, cell);
        }
        Shape::Tube { stops, .. } => {
            let (lo, hi) = stops
                .iter()
                .flat_map(|s| [s.wide, s.thin])
                .fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b), a.1.max(b)));
            let mean = stops.iter().map(|s| s.wide + s.thin).sum::<f32>() / (2 * stops.len()) as f32;
            if (hi - lo) * 2.0 * k > TAPER || lo == hi || !(ONE..BROAD).contains(&(mean * 2.0 * k)) || lo * k < 0.3 {
                return;
            }
            let mean = (mean * 2.0 * k).round().max(1.0) * 0.5 / k;
            for s in stops.iter_mut() {
                (s.wide, s.thin) = (mean, mean);
            }
        }
        Shape::Loft { form, .. } => {
            let Some(made) = &form.made else { return };
            let Some(axes) = square(&i.frame.matrix3, 0.002) else { return };
            let [u, v] = match made.plane {
                Plane::Side => [0, 1],
                Plane::Front => [2, 1],
                Plane::Top => [0, 2],
            };
            let ends = |s: &crate::loft::Stop| s.line.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            let wide: Vec<Vec2> = made.stops.iter().map(|s| (ends(s).1 - ends(s).0) * k).collect();
            let (lo, hi) = wide.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            if (hi - lo).max_element() > TAPER || hi.max_element() > BROAD || lo.min_element() < 0.6 {
                return;
            }
            let mean = wide.iter().sum::<Vec2>() / wide.len() as f32;
            let mut stops = made.stops.clone();
            for (axis, own) in [(0, u), (1, v)] {
                let mids: Vec<f32> = stops.iter().map(|s| s.at[own] + (ends(s).0 + ends(s).1)[axis] * 0.5).collect();
                let mid = mids.iter().sum::<f32>() / mids.len() as f32;
                let (a, b) = mids.iter().fold((f32::MAX, f32::MIN), |m, x| (m.0.min(*x), m.1.max(*x)));
                let mut p = Vec3::ZERO;
                p[own] = mid;
                let there = i.frame.transform_point3(p)[axes[own]] / cell;
                let n = whole(mean[axis], there, axes[own]);
                // What does not lean stands on the grid.
                let side = i.frame.matrix3.col(own)[axes[own]].signum();
                let by = if (b - a) * k < 0.3 {
                    (on_grid(there, n) - there) * side / k
                } else {
                    0.0
                };
                for (s, w) in stops.iter_mut().zip(&wide) {
                    let mid = (ends(s).0 + ends(s).1)[axis] * 0.5;
                    s.line.iter_mut().for_each(|p| p[axis] = mid + (p[axis] - mid) * n / w[axis]);
                    s.at[own] += by;
                }
            }
            // So slim, a round one is a square one.
            if mean.max_element() < 3.5 {
                for s in &mut stops {
                    let (a, b) = ends(s);
                    s.line = vec![a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)];
                }
            }
            let smooth = made.smooth && mean.max_element() >= 3.5;
            if let Some(new) = crate::loft::loft(&stops, made.plane, smooth, made.way) {
                *form = std::sync::Arc::new(new);
            }
        }
        _ => {}
    }
}

/// Moves something round by a quarter of a voxel at most, so that its middle
/// lies between voxels or in one: else its two sides differ.
fn centre(i: &mut Item, cell: f32) {
    // Of something flat, a screw's head, one sees the round side: it is too
    // small to be more than a square.
    let (lo, hi) = i.shape.bounds();
    if !matches!(i.shape, Shape::Lathe { .. } | Shape::Cyl { .. }) || (hi.y - lo.y) < (hi.x - lo.x) * 1.5 {
        return;
    }
    let Some(axes) = square(&i.frame.matrix3, 0.002) else { return };
    let mut by = Vec3::ZERO;
    for own in [0, 2] {
        let k = axes[own];
        let at = i.frame.translation[k] / cell * 2.0;
        by[k] = (at.round() - at) * 0.5 * cell;
    }
    moved(i, by);
}

/// Bright bits of metal much smaller than a voxel, bolts and pins, take on
/// some of the colour around them: a whole voxel of theirs would be a speck.
fn quiet(m: &mut Model, sizes: &[Size]) {
    let light = |c: Vec3| c.dot(Vec3::new(0.3, 0.59, 0.11));
    for k in 0..m.items.len() {
        let (i, e) = (&m.items[k], sizes[k].sorted());
        let seen = e[1] * e[2];
        if i.op != Op::Add || seen > 0.9 || e[2] > 1.6 || m.colours[i.colour].metal < 0.3 {
            continue;
        }
        let near = (0..m.items.len())
            .filter(|j| m.items[*j].op == Op::Add && m.items[*j].part == i.part && sizes[*j].sorted()[1] > 1.6)
            .min_by(|a, b| {
                let far = |j: &usize| {
                    let (lo, hi) = m.items[*j].bounds();
                    (lo - sizes[k].mid).max(sizes[k].mid - hi).max(Vec3::ZERO).length()
                };
                far(a).total_cmp(&far(b))
            });
        let Some(near) = near else { continue };
        let (own, on) = (&m.colours[i.colour], &m.colours[m.items[near].colour]);
        if light(own.rgb) < light(on.rgb) + 0.08 {
            continue;
        }
        let mut c = own.clone();
        c.rgb = on.rgb.lerp(own.rgb, (seen / 0.9).clamp(0.25, 1.0));
        c.name = String::new();
        m.colours.push(c);
        m.items[k].colour = m.colours.len() - 1;
    }
}

/// Redraws a model for voxels of `cell` metres.
pub fn fit(model: &Model, cell: f32) -> Fit {
    let mut m = model.clone();
    for c in &mut m.colours {
        wider(c, cell);
    }
    for i in &mut m.items {
        if let Shape::Cyl { .. } = i.shape
            && (i.frame.matrix3.x_axis.length() - i.frame.matrix3.z_axis.length()).abs() < 1e-5
        {
            untwist(i);
        }
    }
    for i in &mut m.items {
        if i.op == Op::Add && i.lay == Lay::No && i.hollow == 0.0 {
            even_out(i, cell);
            centre(i, cell);
        }
    }
    let mut sizes: Vec<Size> = m.items.iter().map(|i| size_of(i, cell)).collect();
    quiet(&mut m, &sizes);
    let mut gone = vec![false; m.items.len()];
    thin_out(&mut m, &mut sizes, &mut gone, cell);
    let mut many: HashMap<(usize, &'static str), usize> = HashMap::new();
    for i in &m.items {
        *many.entry((i.line, i.word)).or_default() += 1;
    }
    let adds: Vec<(usize, Size)> = (0..m.items.len())
        .filter(|k| m.items[*k].op == Op::Add)
        .map(|k| (m.items[k].part, sizes[k]))
        .collect();
    // The sides paint may lie on.
    let hosts: Vec<(usize, (Vec3, Vec3))> = m.items.iter().filter(|i| i.op == Op::Add).map(|i| (i.part, i.bounds())).collect();
    let mut marks = vec![Mark::Plain; m.items.len()];
    let mut small = vec![false; m.items.len()];
    let mut dots = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    for k in 0..m.items.len() {
        if gone[k] || matches!(m.items[k].shape, Shape::Skin(_)) {
            continue;
        }
        let (i, z) = (&mut m.items[k], sizes[k]);
        let e = z.sorted();
        if let Shape::Wrap(w) = &mut i.shape {
            // The axis stays; only letters are drawn anew on the sheet.
            let big = w.stretch * i.stretch;
            if let Shape::Text(t) = &w.what {
                let high = t.height * big / cell;
                if high < 0.6 {
                    gone[k] = true;
                } else if high < 6.6 {
                    let unit = cell / big;
                    let (new, _) = t.squares(unit, if high >= 3.3 { 1.35 } else { 0.0 }, t.deep.max(unit * 0.5));
                    w.what = Shape::Text(std::sync::Arc::new(new));
                }
            }
            small[k] = true;
            continue;
        }
        if let Shape::Text(t) = &i.shape {
            let axes = square(&i.frame.matrix3, 0.01);
            let high = t.height * i.stretch / cell;
            if high < 0.6 {
                gone[k] = true;
            } else if high < 6.6 {
                let unit = cell / i.stretch;
                let deep = if i.op == Op::Add { unit * 0.5 } else { t.deep.max(unit * 0.5) };
                let (new, n) = t.squares(unit, if high >= 3.3 { 1.35 } else { 0.0 }, deep);
                i.shape = Shape::Text(std::sync::Arc::new(new));
                if let Some(axes) = axes {
                    let mut want = [None; 3];
                    want[axes[0]] = Some(n[0] as f32);
                    want[axes[1]] = Some(n[1] as f32);
                    if i.op == Op::Add {
                        want[axes[2]] = Some(1.0);
                    }
                    snap(i, axes, want, cell);
                }
                small[k] = true;
            }
            continue;
        }
        small[k] = e[0] * e[1] <= 12.0 && e[1] <= 5.0 || e[0] < ONE;
        if i.lay != Lay::No {
            let wide = i.shape.thinnest() * i.stretch / cell;
            if i.lay.is_pane() && i.op == Op::Paint && e[1] < 1.8 && e[2] < 2.6 {
                // A lamp or an eye this small must not fall between voxels.
                dots.push(Dot {
                    at: z.mid,
                    colour: i.colour,
                    part: i.part,
                });
            }
            if i.lay == Lay::Line && wide < 0.3 {
                // On a feather or a blade it would be all there is to see.
                let mid = z.mid;
                let on = adds
                    .iter()
                    .filter(|a| a.0 == i.part)
                    .map(|a| (((mid - a.1.mid).length() / cell - a.1.sorted()[2] * 0.5).max(0.0), a.1.sorted()[1]))
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
                gone[k] = on.is_some_and(|o| o.1 < 2.6);
            }
            continue;
        }
        let works = matches!(i.op, Op::Paint | Op::Cut);
        let plain = matches!(i.shape, Shape::Ball { .. } | Shape::Box { .. } | Shape::Cyl { .. });
        if works && i.blend < cell * 0.2 {
            // Ornament in numbers must be bigger than the one eye of a face.
            let least = if many[&(i.line, i.word)] >= 8 { 0.7 } else { 0.2 };
            let slit = i.op == Op::Cut && many[&(i.line, i.word)] < 8 && e[1] > 1.0;
            if !slit && (e[1] < SEEN || e[0] < BAND || e[0] * e[1] < least && e[1] < 1.6) {
                gone[k] = true;
                continue;
            }
            if i.op == Op::Cut && e[0] < 1.1 && many[&(i.line, i.word)] < 8 && !plain {
                // A slit stays open: the eyes of a mask, a pair of lids.
                let long = z.long.to_array().map(|l| (1.15 / l.max(0.3)).max(1.0));
                let (lo, hi) = i.shape.bounds();
                let mid = (lo + hi) * 0.5;
                if z.way
                    .iter()
                    .zip([i.frame.x_axis, i.frame.y_axis, i.frame.z_axis])
                    .all(|(a, b)| a.dot(b.into()) > 0.0)
                {
                    let f = i.frame
                        * Affine3A::from_translation(mid)
                        * Affine3A::from_scale(Vec3::from_array(long))
                        * Affine3A::from_translation(-mid);
                    i.place(f);
                }
                continue;
            }
            if i.op == Op::Paint && e[2] < 1.7 {
                dots.push(Dot {
                    at: z.mid,
                    colour: i.colour,
                    part: i.part,
                });
                gone[k] = true;
                continue;
            }
            let loose = if e[2] > e[1] * 3.0 { 0.01 } else { 0.002 };
            if plain
                && e[2] > e[0].max(1.0) * 1.8
                && let Some(axes) = square(&i.frame.matrix3, loose)
            {
                let mut want = [None; 3];
                for (own, a) in axes.into_iter().enumerate() {
                    let long = z.long[own];
                    // Paint laid on a flat side stays on it: moved out by
                    // half a voxel it would colour nothing.
                    if i.op == Op::Paint && long < 1.0 {
                        let (lo, hi) = i.bounds();
                        let side = |s: f32| lo[a] < s && s < hi[a];
                        if hosts
                            .iter()
                            .any(|(part, (from, to))| *part == i.part && (side(from[a]) || side(to[a])))
                        {
                            continue;
                        }
                    }
                    // The longest one runs into the model.
                    if long < 4.6 && long < e[2] * 0.99 {
                        let mut n = long.round().max(1.0);
                        if (z.mid[a] / cell).abs() < 0.05 && a == 2 {
                            n = ((long * 0.5).round() * 2.0).max(2.0);
                        }
                        want[a] = Some(n);
                    }
                }
                snap(i, axes, want, cell);
            } else if i.op == Op::Cut && e[0] < 1.2 && many[&(i.line, i.word)] >= 8 {
                // Askew and this narrow, a hole is only a ragged spot.
                gone[k] = true;
            }
            continue;
        }
        if i.op != Op::Add {
            continue;
        }
        if i.hollow > 0.0 || i.blend > cell * 0.5 && e[1] > 0.6 {
            continue;
        }
        let line = matches!(
            i.shape,
            Shape::Tube { .. } | Shape::Box { .. } | Shape::Cyl { .. } | Shape::Ball { .. } | Shape::Hull { .. } | Shape::Plate { .. }
        );
        let ring = match &i.shape {
            Shape::Ring { big, wide, tall, .. } => {
                let k = i.stretch / cell;
                2.0 * wide.max(*tall) * k < ONE && big * k > 1.0
            }
            Shape::Tube { stops, .. } => {
                let k = 2.0 * i.stretch / cell;
                stops.iter().all(|s| s.wide.max(s.thin) * k < ONE)
            }
            _ => false,
        };
        if line && e[1] < ONE || ring {
            let wide = match &i.shape {
                Shape::Tube { stops, .. } => stops.iter().map(|s| s.wide.max(s.thin)).fold(0.0, f32::max) * 2.0 * i.stretch / cell,
                Shape::Ring { wide, tall, .. } => 2.0 * wide.max(*tall) * i.stretch / cell,
                _ => e[1],
            };
            // Hundreds of hairs are a brow, not scratches.
            let mass = many[&(i.line, i.word)] >= 60;
            if wide < STRING || !mass && e[2] < 1.0 && (e[2] < 0.4 || wide < 0.3) {
                gone[k] = true;
            } else {
                marks[k] = Mark::Line;
                lines.push(Line {
                    item: k,
                    through: spine(i, &z, cell),
                    thick: wide,
                    mass,
                });
            }
            continue;
        }
        let round = matches!(&i.shape, Shape::Tube { stops, .. } if stops.iter().all(|s| s.wide.max(s.thin) < s.wide.min(s.thin) * 1.6));
        for through in necks(i, cell) {
            if round {
                marks[k] = Mark::Rod;
            }
            lines.push(Line {
                item: k,
                through,
                thick: 0.5,
                mass: false,
            });
        }
        // Boards and panes are one voxel thick, and lie on the grid.
        if e[0] < 1.0 {
            let (lo, hi) = i.bounds();
            let thin = z.way[z.long.min_position()];
            let thick = match &mut i.shape {
                Shape::Plate {
                    half, bevel, curve, plane, ..
                } if curve.abs() * i.stretch < cell * 0.3 => {
                    *half = cell * 0.5 / i.stretch;
                    *bevel = 0.0;
                    Some(plane.across())
                }
                Shape::Box { h, round, .. } => {
                    let a = h.min_position();
                    h[a] = cell * 0.5 / i.stretch;
                    *round = 0.0;
                    Some(a)
                }
                Shape::Cyl { h, round, .. } if z.long.min_position() == 1 => {
                    let was = *h;
                    *h = cell / i.stretch;
                    *round = 0.0;
                    let f = i.frame * Affine3A::from_translation(Vec3::new(0.0, (was - *h) * 0.5, 0.0));
                    i.place(f);
                    Some(1)
                }
                _ => None,
            };
            if let (Some(own), Some(axes)) = (thick, square(&i.frame.matrix3, 0.002)) {
                let mut want = [None; 3];
                want[axes[own]] = Some(1.0);
                snap(i, axes, want, cell);
            }
            if thick.is_some() {
                marks[k] = Mark::Thick(lo, hi, thin, e[0]);
            }
        }
    }
    // Without what is gone; a model of dust stays as it is.
    let kept = |op: bool| (0..gone.len()).any(|k| !gone[k] && (!op || m.items[k].op == Op::Add));
    if !kept(true) {
        gone.fill(false);
        marks.fill(Mark::Plain);
        m.items.clone_from(&model.items);
        dots.clear();
        lines.clear();
    }
    let stay: Vec<usize> = (0..gone.len()).filter(|k| !gone[*k]).collect();
    lines.retain(|l| !gone[l.item]);
    for l in &mut lines {
        l.item = stay.partition_point(|k| *k < l.item);
    }
    let m0 = std::mem::take(&mut m.items);
    m.items = stay.iter().map(|k| m0[*k].clone()).collect();
    Fit {
        model: m,
        marks: stay.iter().map(|k| marks[*k].clone()).collect(),
        small: stay.iter().map(|k| small[*k]).collect(),
        fine: stay
            .iter()
            .map(|k| {
                let i = &m0[*k];
                i.lay == Lay::Line && matches!(i.op, Op::Paint | Op::Press(_)) && i.shape.thinnest() * i.stretch < cell * 0.4
            })
            .collect(),
        dots,
        lines,
    }
}

/// How far to move a model to the right so that what stands in its middle
/// is an odd number of voxels wide where that suits it better: half a voxel
/// or none. The voxels of a smooth model stay where they are: they stand in
/// for its skin when something is touched or bumped into.
pub fn aside(m: &Model, cell: f32) -> Vec3 {
    if m.smooth || m.body.is_some() || !m.figures.is_empty() {
        return Vec3::ZERO;
    }
    Vec3::new(aside_along(m, cell, 0), 0.0, aside_along(m, cell, 2))
}

fn aside_along(m: &Model, cell: f32, k: usize) -> f32 {
    let (mut odd, mut even) = (0.0f32, 0.0f32);
    for i in m.items.iter().filter(|i| i.op == Op::Add) {
        let (lo, hi) = i.bounds();
        let (lo, hi) = (lo / cell, hi / cell);
        let wide = hi[k] - lo[k];
        let much = (hi - lo).length().min(200.0);
        if (lo[k] + hi[k]).abs() < 0.1 && wide < 5.6 {
            if wide < 1.4 || (wide - 1.0).rem_euclid(2.0) < 0.5 || (wide - 1.0).rem_euclid(2.0) > 1.5 {
                odd += much;
            } else {
                even += much;
            }
        }
    }
    // Only for things that are thin themselves.
    let (lo, hi) = m
        .items
        .iter()
        .filter(|i| i.op == Op::Add)
        .map(|i| i.bounds())
        .fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0[k]), a.1.max(b.1[k])));
    if odd > even && (hi - lo) < cell * 24.0 { cell * 0.5 } else { 0.0 }
}

/// The voxels a line goes through, each beside the next, none twice.
pub fn along(line: &[Vec3], cell: f32) -> Vec<(glam::IVec3, Vec3)> {
    let at = |p: Vec3| {
        let v = p / cell;
        // On an edge of the grid the two halves of a model step apart alike.
        let side = if v.z < 0.0 { -1e-3 } else { 1e-3 };
        (v + Vec3::new(1e-3, 1e-3, side)).floor().as_ivec3()
    };
    let mut out: Vec<(glam::IVec3, Vec3)> = vec![(at(line[0]), line[0])];
    let mut seen = HashSet::from([out[0].0]);
    for w in line.windows(2) {
        let n = ((w[1] - w[0]).length() / (cell * 0.2)).ceil().clamp(1.0, 100_000.0) as usize;
        for k in 1..=n {
            let p = w[0].lerp(w[1], k as f32 / n as f32);
            let c = at(p);
            if !seen.insert(c) {
                continue;
            }
            // No thicker than one at its bends.
            if out.len() > 1 {
                let d = (c - out[out.len() - 2].0).abs();
                if d.max_element() <= 1 && d.element_sum() <= 2 {
                    out.pop();
                }
            }
            out.push((c, p));
        }
    }
    out
}
