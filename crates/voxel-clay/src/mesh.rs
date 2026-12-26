//! From distances to faces, and faces made fewer.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use glam::{IVec3, Mat3, Vec3};

use crate::field::{Field, Group, Paint};
use crate::model::{Model, Op};
use crate::shape::Shape;

/// Coloured faces.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub at: Vec<Vec3>,
    pub paint: Vec<Paint>,
    pub faces: Vec<[u32; 3]>,
    /// The part each face belongs to.
    pub part: Vec<u32>,
    /// Look smooth over edges flatter than this, degrees, per face.
    pub crease: Vec<f32>,
    /// Which way faces are lit that say so themselves, as hair does; others
    /// have 0 or none.
    pub way: Vec<Vec3>,
}

impl Mesh {
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.at.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)))
    }

    pub fn add(&mut self, m: &Mesh) {
        let n = self.at.len() as u32;
        self.at.extend(&m.at);
        self.paint.extend(&m.paint);
        self.faces.extend(m.faces.iter().map(|f| f.map(|i| i + n)));
        self.part.extend(&m.part);
        self.crease.extend(&m.crease);
        if !m.way.is_empty() {
            self.way.resize(self.faces.len() - m.faces.len(), Vec3::ZERO);
            self.way.extend(&m.way);
            self.way.resize(self.faces.len(), Vec3::ZERO);
        }
    }

    pub fn corners(&self, f: usize) -> [Vec3; 3] {
        self.faces[f].map(|i| self.at[i as usize])
    }

    pub fn normal(&self, f: usize) -> Vec3 {
        let [a, b, c] = self.corners(f);
        (b - a).cross(c - a)
    }

    /// A normal for each corner: smooth over gentle bends, sharp at edges.
    pub fn normals(&self) -> Vec<[Vec3; 3]> {
        let mut around: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        let (lo, hi) = self.bounds();
        let k = 1e5 / (hi - lo).max_element().max(1e-9);
        let key = |i: u32| ((self.at[i as usize] - lo) * k).round().as_ivec3().to_array();
        let told = |f: usize| self.way.get(f).copied().filter(|w| *w != Vec3::ZERO);
        for (f, c) in self.faces.iter().enumerate().filter(|f| told(f.0).is_none()) {
            for i in c {
                around.entry(key(*i)).or_default().push(f as u32);
            }
        }
        let flat: Vec<Vec3> = (0..self.faces.len()).map(|f| self.normal(f)).collect();
        let unit: Vec<Vec3> = flat.iter().map(|n| n.normalize_or_zero()).collect();
        (0..self.faces.len())
            .map(|f| {
                if let Some(w) = told(f) {
                    return [w; 3];
                }
                let lim = self.crease[f].to_radians().cos();
                self.faces[f].map(|i| {
                    let mut n = Vec3::ZERO;
                    for &g in &around[&key(i)] {
                        if unit[g as usize].dot(unit[f]) >= lim {
                            // Weighted by the corner's angle and the size: a wide
                            // flat side stays flat beside small faces.
                            let c = self.corners(g as usize);
                            let at = self.at[i as usize];
                            let k = (0..3)
                                .min_by(|a, b| (c[*a] - at).length().total_cmp(&(c[*b] - at).length()))
                                .unwrap_or(0);
                            let (u, v) = (
                                (c[(k + 1) % 3] - c[k]).normalize_or_zero(),
                                (c[(k + 2) % 3] - c[k]).normalize_or_zero(),
                            );
                            n += flat[g as usize] * u.dot(v).clamp(-1.0, 1.0).acos();
                        }
                    }
                    n.normalize_or(unit[f])
                })
            })
            .collect()
    }
}

fn solve(a: [[f32; 3]; 3], b: Vec3) -> Vec3 {
    let m = glam::Mat3::from_cols_array_2d(&a);
    m.inverse() * b
}

/// A fast hash for places on a grid, which nobody makes up to do harm.
#[derive(Default)]
struct Stir(u64);

type Quick<K, V> = HashMap<K, V, BuildHasherDefault<Stir>>;

impl Hasher for Stir {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes.chunks(4) {
            let mut n = [0u8; 4];
            n[..b.len()].copy_from_slice(b);
            self.write_u32(u32::from_le_bytes(n));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0.rotate_left(5) ^ n as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_i32(&mut self, n: i32) {
        self.write_u32(n as u32);
    }
}

const B: i32 = 8;

/// Faces of one group on a grid of `cell`, lined up with `turn`.
fn contour(f: &Field, g: &Group, cell: Vec3, turn: Mat3) -> Mesh {
    // The grid's own box around the group, tight when it is one shape.
    let back = turn.transpose();
    let (mut a, mut b) = (Vec3::MAX, Vec3::MIN);
    for i in 0..8 {
        let q = back * Vec3::new([g.lo.x, g.hi.x][i & 1], [g.lo.y, g.hi.y][i >> 1 & 1], [g.lo.z, g.hi.z][i >> 2]);
        a = a.min(q);
        b = b.max(q);
    }
    let mut cell = cell;
    if let Some((x, y, pad)) = f.tight(g, back) {
        a = a.max(x);
        b = b.min(y);
        // A shape on its own is felt finely enough across its thin sides,
        // however wide it is: a floor does not vanish.
        let full = y - x - 2.0 * pad;
        cell = cell.min((full / 2.3).max(Vec3::splat(full.max_element() * 1e-5)));
    }
    let lo = a - cell * 0.713;
    let n = ((b - lo) / cell).ceil().as_ivec3() + IVec3::ONE;
    let at = |c: IVec3| turn * (lo + c.as_vec3() * cell);
    let small = cell.min_element();
    // Corners near the surface, block by block.
    let blocks = n / B + IVec3::ONE;
    let reach = cell.length() * B as f32 * 0.5 + cell.length();
    let mut near: Quick<IVec3, f32> = Quick::default();
    let mut todo: Vec<(IVec3, i32)> = Vec::new();
    // Coarse to fine, so empty space costs little.
    let big = 4;
    for z in 0..=blocks.z / big {
        for y in 0..=blocks.y / big {
            for x in 0..=blocks.x / big {
                todo.push((IVec3::new(x, y, z) * big, big));
            }
        }
    }
    let mut live = Vec::new();
    while !todo.is_empty() {
        let kept = spread(todo.chunks(256).collect(), |some| {
            some.iter()
                .filter(|(b, s)| {
                    let mid = at(*b * B) + turn * (cell * (B * s) as f32 * 0.5);
                    let r = reach * *s as f32 * 1.35;
                    f.at_within(g, mid, r).d.abs() <= r
                })
                .copied()
                .collect::<Vec<_>>()
        });
        todo = Vec::new();
        for (b, s) in kept.into_iter().flatten() {
            if s == 1 {
                live.push(b);
                continue;
            }
            let h = s / 2;
            todo.extend((0..8).map(|i| (b + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * h, h)));
        }
    }
    let on: std::collections::HashSet<IVec3, BuildHasherDefault<Stir>> = live.iter().copied().collect();
    let felt = spread(live.chunks(16).collect(), |live| {
        let mut out = Vec::new();
        for b in live {
            // Eight corners at a time: where the surface is far, one look in
            // their middle says on which side of it they all are.
            const H: i32 = (B + 2) / 2;
            for h in 0..H * H * H {
                let h = IVec3::new(h % H, h / H % H, h / H / H) * 2;
                let clear = cell.length() * 0.5 * 1.35 + cell.max_element() * 1.35;
                let mid = f.at_within(g, at(*b * B + h) + turn * (cell * 0.5), clear).d;
                let far = mid.abs() > clear;
                for i in 0..8 {
                    let o = h + IVec3::new(i & 1, i >> 1 & 1, i >> 2);
                    if o.max_element() > B {
                        continue;
                    }
                    // The far sides belong to the next block, where there is one.
                    let next = o / B;
                    if next != IVec3::ZERO && on.contains(&(*b + next)) {
                        continue;
                    }
                    let c = *b * B + o;
                    let d = if far { mid } else { f.at_within(g, at(c), clear).d };
                    out.push((c, if d == 0.0 { 1e-9 } else { d }));
                }
            }
        }
        out
    });
    near.extend(felt.into_iter().flatten());
    // Where edges cross the surface, felt by the four cells around each.
    struct Cell {
        a: [[f32; 3]; 3],
        b: Vec3,
        sum: Vec3,
        n: f32,
    }
    let mut cells: Quick<IVec3, Cell> = Quick::default();
    let mut quads: Vec<([IVec3; 4], bool)> = Vec::new();
    let axes = [IVec3::X, IVec3::Y, IVec3::Z];
    let mut keys: Vec<IVec3> = near.keys().copied().collect();
    keys.sort_unstable_by_key(|k| (k.z, k.y, k.x));
    let found = spread(keys.chunks(4096).collect(), |keys| {
        let mut out = Vec::new();
        for c in keys {
            let d0 = near[c];
            for k in 0..3 {
                let Some(&d1) = near.get(&(*c + axes[k])) else { continue };
                if (d0 < 0.0) == (d1 < 0.0) {
                    continue;
                }
                let (mut a, mut b, mut da, mut db) = (at(*c), at(*c + axes[k]), d0, d1);
                let mut p = a;
                for _ in 0..5 {
                    let t = (da / (da - db)).clamp(0.05, 0.95);
                    p = a + (b - a) * t;
                    let d = f.at(g, p).d;
                    if d.abs() < small * 2e-3 {
                        break;
                    }
                    if (d < 0.0) == (da < 0.0) {
                        (a, da) = (p, d);
                    } else {
                        (b, db) = (p, d);
                    }
                }
                out.push((*c, k, d0 < 0.0, p, back * f.slope(g, p, small * 0.02)));
            }
        }
        out
    });
    for (c, k, inside, p, m) in found.into_iter().flatten() {
        {
            let (u, v) = (axes[(k + 1) % 3], axes[(k + 2) % 3]);
            let ring = [c, c - u, c - u - v, c - v];
            for q in ring {
                let e = cells.entry(q).or_insert(Cell {
                    a: [[0.0; 3]; 3],
                    b: Vec3::ZERO,
                    sum: Vec3::ZERO,
                    n: 0.0,
                });
                let o = back * (p - at(q));
                for i in 0..3 {
                    for j in 0..3 {
                        e.a[i][j] += m[i] * m[j];
                    }
                }
                e.b += m * m.dot(o);
                e.sum += o;
                e.n += 1.0;
            }
            quads.push((ring, inside));
        }
    }
    let mut out = Mesh::default();
    let mut id: Quick<IVec3, u32> = Quick::default();
    let mut place = |c: IVec3, out: &mut Mesh| -> u32 {
        *id.entry(c).or_insert_with(|| {
            let e = &cells[&c];
            let mid = e.sum / e.n;
            let mut a = e.a;
            let l = 0.03 * e.n;
            for (i, r) in a.iter_mut().enumerate() {
                r[i] += l;
            }
            let x = solve(a, e.b + mid * l);
            let m = cell * 0.08;
            let x = if x.is_finite() { x.clamp(-m, cell + m) } else { mid };
            out.at.push(at(c) + turn * x);
            out.at.len() as u32 - 1
        })
    };
    for (r, inside) in quads {
        let v = r.map(|c| place(c, &mut out));
        let v = if inside { v } else { [v[0], v[3], v[2], v[1]] };
        // The shorter diagonal bends less.
        let p = v.map(|i| out.at[i as usize]);
        let t = if (p[0] - p[2]).length() <= (p[1] - p[3]).length() {
            [[v[0], v[1], v[2]], [v[0], v[2], v[3]]]
        } else {
            [[v[0], v[1], v[3]], [v[1], v[2], v[3]]]
        };
        for f in t {
            if f[0] != f[1] && f[1] != f[2] && f[2] != f[0] {
                out.faces.push(f);
            }
        }
    }
    out
}

/// How fine a model is worked out.
#[derive(Clone, Copy, Debug)]
pub struct Fine {
    /// Cells along a group's longest side.
    pub cells: f32,
    pub most: f32,
    /// Lay the style's colours on (off for measuring).
    pub finish: bool,
    /// Cut faces along lines and paint, and press thin strokes into them.
    /// Off where pictures with that detail are laid on the faces.
    pub lines: bool,
    /// Locks of hair stand on furry faces.
    pub fur: bool,
}

impl Default for Fine {
    fn default() -> Self {
        Fine {
            cells: 88.0,
            most: 360.0,
            finish: true,
            lines: true,
            fur: true,
        }
    }
}

/// The smallest faces a group of shapes may get.
pub fn finest(f: &Field, g: &Group) -> f32 {
    ((g.hi - g.lo).max_element() / (Fine::default().most * g.detail)).max(f.size / 1400.0)
}

/// How long faces may be for the finest pattern a group's colours show on
/// them, if any does.
fn busy(f: &Field, g: &Group) -> Option<f32> {
    let grain = f.model.style.get("detail") > 0.0;
    let of = |&i: &usize| {
        let c = &f.model.colours[f.model.items[i].colour];
        let marks = c.marks.map(|(_, _, every, _)| every / 25.0);
        // Things thinner than one bump of the pattern do not show it.
        let waves = c.surface == crate::model::Surface::Corrugated && grain;
        let seen = waves
            || c.surface != crate::model::Surface::Smooth && grain && g.thin > f.pattern(i) * if c.surface.is_deep() { 8.0 } else { 0.7 };
        let bumps = seen.then(|| f.pattern(i) / 8.0);
        // Ragged edges need finer faces than round spots.
        let camo = f
            .model
            .camo(&f.model.items[i])
            .map(|c| (c.patch(f.size) / 14.0).max(f.size / 260.0));
        marks.into_iter().chain(bumps).chain(camo).reduce(f32::min)
    };
    g.items.iter().filter_map(of).reduce(f32::min)
}

fn one(f: &Field, g: &Group, fine: Fine) -> Mesh {
    let m = f.model;
    let st = &m.style;
    let ext = (g.hi - g.lo).max_element();
    // Exact faces alone need no working out.
    if let [i] = g.items[..]
        && let Shape::Skin(s) = &m.items[i].shape
        && s.picture.is_none()
        && st.get("facets") == 0.0
        && st.get("wobble") == 0.0
        && st.get("round") == 0.0
        && m.items[i].hollow == 0.0
    {
        return skin(f, i, s, fine);
    }
    let share = (ext / f.size).clamp(0.0, 1.0);
    // Small things get fewer cells: they are small in the picture too.
    let grainy = st.get("detail") > 0.0 && g.items.iter().any(|&i| m.colours[m.items[i].colour].surface.is_grain());
    let scaly = grainy
        && g.items
            .iter()
            .any(|&i| m.colours[m.items[i].colour].surface == crate::model::Surface::Scales);
    let leather = g
        .items
        .iter()
        .map(|&i| &m.colours[m.items[i].colour])
        .filter(|c| st.get("detail") > 0.0 && c.surface == crate::model::Surface::Leather)
        .map(|c| f.folds(c));
    // The smallest crack or plate of bark and stone here.
    let grown = g
        .items
        .iter()
        .filter(|i| st.get("detail") > 0.0 && m.colours[m.items[**i].colour].surface.is_grown())
        .map(|i| f.pattern(*i))
        .chain(leather)
        .reduce(f32::min);
    let cells = fine.cells
        * share.powf(0.35)
        * g.detail
        * if scaly {
            1.8
        } else if grainy {
            1.5
        } else {
            1.0
        };
    let mut cell = ext / cells;
    if let Some(size) = grown {
        cell = cell.min((size / 5.0).max(ext / (fine.cells * share.sqrt() * g.detail * 2.4)));
    }
    // Letters need faces as fine as their strokes.
    for i in &g.items {
        // Painted ones are cut into the faces afterwards.
        if let (Some(t), true) = (m.items[*i].shape.letters(), m.items[*i].op != Op::Paint) {
            cell = cell.min(t.half * m.items[*i].stretch * 0.45);
        }
    }
    // What mirrors shows every flat bit of it.
    let polished = g.items.iter().any(|&i| {
        let c = &m.colours[m.items[i].colour];
        c.rough < 0.45 && c.metal > 0.5 || c.rough < 0.2
    });
    cell = cell
        .min(g.thin / if polished { 4.0 } else { 1.7 })
        .max(ext / (fine.most * g.detail))
        .max(f.size / 1400.0);
    // A shallow recess needs a step or two of its own.
    for i in g.items.iter().filter(|i| m.items[**i].depth > 0.0) {
        cell = cell.min((m.items[*i].depth / 1.5).max(ext / 180.0));
    }
    let facets = st.get("facets") * f.size;
    // The grid lies along the first shape, so its flat sides stay flat.
    let first = &m.items[g.items[0]];
    let turn = Mat3::from(first.frame.matrix3);
    let turn = Mat3::from_cols(
        turn.x_axis.normalize_or(Vec3::X),
        turn.y_axis.normalize_or(Vec3::Y),
        turn.z_axis.normalize_or(Vec3::Z),
    );
    let turn = if turn.determinant() < 0.0 {
        Mat3::from_cols(turn.x_axis, turn.y_axis, -turn.z_axis)
    } else {
        turn
    };
    let square = turn.x_axis.dot(turn.y_axis).abs() + turn.y_axis.dot(turn.z_axis).abs() < 1e-3;
    let turn = if square { turn } else { Mat3::IDENTITY };
    let mut cells3 = Vec3::splat(cell);
    if let (Shape::Plate { plane, .. }, [_]) = (&first.shape, &g.items[..])
        && square
    {
        // Sheets are fine across and coarse along.
        let wide = (ext / cells).max(cell);
        cells3 = plane.back(glam::Vec2::splat(wide), cell);
    }
    // Wood, veins and stitches as fine as these faces can show.
    let own;
    let patterned = |i: &usize| m.colours[m.items[*i].colour].surface != crate::model::Surface::Smooth;
    let g = if st.get("detail") > 0.0 && g.items.iter().any(patterned) {
        own = {
            let mut own = g.clone();
            own.least = cell;
            own
        };
        &own
    } else {
        g
    };
    // Thin strokes are left out here and pressed into the faces later.
    let skip = crate::score::fine(f, g, cell, fine.lines);
    let pressed;
    let g = if skip.is_empty() {
        g
    } else {
        pressed = {
            let mut own = g.clone();
            own.skip = skip;
            own
        };
        &pressed
    };
    // Short enough to show light and colours change along it.
    let long = if g.thin < f.size / 80.0 { f.size / 18.0 } else { f.size / 45.0 };
    let busy = busy(f, g);
    let known = crate::exact::of(f, g, cell, busy.map_or(long, |b| long.min(cell.max(b))));
    let exact = known.is_some();
    let mut mesh = match known {
        Some((at, faces)) => Mesh {
            at,
            faces,
            ..Mesh::default()
        },
        None => contour(f, g, cells3, turn),
    };
    if mesh.faces.is_empty() {
        return mesh;
    }
    if facets > 0.0 {
        let area: f32 = (0..mesh.faces.len()).map(|t| mesh.normal(t).length() * 0.5).sum();
        // Small things keep a few faces of their own.
        let side = facets.min(ext * 0.3);
        let want = (area / (side * side * 0.43)).max(16.0) as usize;
        let tint: Vec<Vec3> = tints(f, g, &mesh);
        let few = fewer(&mesh.at, &mesh.faces, &|a, b| line(tint[a], tint[b]), want, f32::MAX);
        let mut few = few;
        crate::score::score(f, g, &mut few.0, &mut few.1, false, fine.lines);
        let lift = crate::score::lift(f, g, &few.0, fine.lines);
        let mut o = Mesh::default();
        for t in &few.1 {
            let c = t.map(|i| few.0[i as usize] + lift[i as usize]);
            let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or(Vec3::Y);
            let mid = (c[0] + c[1] + c[2]) / 3.0;
            let (p, item) = f.paint(g, t.iter().map(|i| few.0[*i as usize]).sum::<Vec3>() / 3.0);
            let p = if fine.finish { f.finish(p, mid, n) } else { p };
            let k = o.at.len() as u32;
            o.at.extend(c);
            o.paint.extend([p; 3]);
            o.faces.push([k, k + 1, k + 2]);
            o.part.push(m.items[item].part as u32);
            o.crease.push(1.0);
        }
        return o;
    }
    // Flat and gently bent stretches need few faces.
    let pictured = g.items.iter().any(|i| pictured(&m.items[*i]));
    if !pictured && busy.is_none() && (!exact || mesh.faces.len() > 3000) {
        let tint = if g.items.len() > 1 {
            tints(f, g, &mesh)
        } else {
            vec![Vec3::ZERO; mesh.faces.len()]
        };
        let (p, t, _) = fewer_short(
            &mesh.at,
            &mesh.faces,
            &|a, b| line(tint[a], tint[b]),
            12,
            f.size * if polished { 0.00006 } else { 0.00025 },
            long,
        );
        (mesh.at, mesh.faces) = (p, t);
    }
    crate::score::score(f, g, &mut mesh.at, &mut mesh.faces, !exact, fine.lines);
    if fine.finish && fine.lines && !m.weather.is_empty() {
        wear_out(f, g, &mut mesh, !exact, fine.cells);
    }
    if pictured && fine.lines {
        show(f, g, &mut mesh, fine.cells);
    }
    let mut normal = vec![Vec3::ZERO; mesh.at.len()];
    for t in 0..mesh.faces.len() {
        let n = mesh.normal(t);
        for i in mesh.faces[t] {
            normal[i as usize] += n;
        }
    }
    let mut raw: Vec<(Paint, usize)> = spread(mesh.at.chunks(2000).collect(), |c| {
        c.iter().map(|p| own_paint(f, g, *p)).collect::<Vec<_>>()
    })
    .concat();
    if g.items.len() > 1 {
        apart(f, g, &mut mesh, &mut raw, &mut normal);
    }
    // How far
    let mut lift = crate::score::lift(f, g, &mesh.at, fine.lines);
    let done = |p: Paint, at: Vec3, n: Vec3| {
        let n = n.normalize_or(Vec3::Y);
        match fine.finish {
            // Its picture has the dark of its corners in it.
            true if pictured && m.weather.is_empty() => f.finish_open(p, at, n),
            true => f.finish(p, at, n),
            false => p,
        }
    };
    let each: Vec<usize> = (0..raw.len()).collect();
    mesh.paint = spread(each.chunks(2000).collect(), |c| {
        c.iter()
            .map(|i| done(raw[*i].0, mesh.at[*i] + lift[*i], normal[*i]))
            .collect::<Vec<_>>()
    })
    .concat();
    if fine.finish && fine.lines && !m.weather.is_empty() {
        lift.iter_mut().zip(eaten(f, &mesh.at, &raw, &normal)).for_each(|(l, e)| *l += e);
    }
    // Where two colours meet inside a face, the face is cut along the line.
    let faces = std::mem::take(&mut mesh.faces);
    let mut cuts: HashMap<(u32, u32), Option<(Vec3, u32, u32)>> = HashMap::new();
    let mut out = Vec::with_capacity(faces.len());
    let mut more: Vec<Vec3> = Vec::new();
    for t in &faces {
        let c = t.map(|i| raw[i as usize].0.rgb);
        let sharp = |a: usize, b: usize| line(c[a], c[b]) > 0.0;
        // One corner on its own side of the line.
        let lone = (0..3).find(|&k| sharp(k, (k + 1) % 3) && sharp(k, (k + 2) % 3) && !sharp((k + 1) % 3, (k + 2) % 3));
        let Some(k) = lone.filter(|_| !pictured) else {
            out.push(*t);
            continue;
        };
        let (a, b, d) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
        let mut meet = |x: u32, y: u32| -> Option<(u32, u32)> {
            let e = (x.min(y), x.max(y));
            let got = *cuts.entry(e).or_insert_with(|| {
                let (mut p, mut q) = (mesh.at[e.0 as usize], mesh.at[e.1 as usize]);
                let (cp, cq) = (raw[e.0 as usize].0.rgb, raw[e.1 as usize].0.rgb);
                let (mut lp, mut lq) = (cp, cq);
                for _ in 0..6 {
                    let mid = (p + q) * 0.5;
                    let c = f.paint(g, mid).0.rgb;
                    if (c - cp).length_squared() < (c - cq).length_squared() {
                        (p, lp) = (mid, c);
                    } else {
                        (q, lq) = (mid, c);
                    }
                }
                // A soft change of colour needs no cut.
                if (lp - lq).length() < (cp - cq).length() * 0.6 {
                    return None;
                }
                let mid = (p + q) * 0.5;
                let n = normal[e.0 as usize].normalize_or_zero() + normal[e.1 as usize].normalize_or_zero();
                let i = mesh.at.len() as u32;
                mesh.at.extend([mid; 2]);
                // The face beside it may stay whole, so its side stays straight.
                let (from, to) = (mesh.at[e.0 as usize], mesh.at[e.1 as usize]);
                let far = (mid.distance(from) / from.distance(to).max(1e-12)).min(1.0);
                more.extend([lift[e.0 as usize].lerp(lift[e.1 as usize], far); 2]);
                let mut one = raw[e.0 as usize].0;
                one.rgb = lp;
                let mut two = raw[e.1 as usize].0;
                two.rgb = lq;
                mesh.paint.extend([done(one, mid, n), done(two, mid, n)]);
                Some((mid, i, i + 1))
            });
            got.map(|(_, i, j)| if x < y { (i, j) } else { (j, i) })
        };
        match (meet(a, b), meet(a, d)) {
            (Some((ab, ba)), Some((ad, da))) => out.extend([[a, ab, ad], [ba, b, d], [ba, d, da]]),
            _ => out.push(*t),
        }
    }
    let item = |i: u32| raw.get(i as usize).map(|r| m.items[r.1].part as u32);
    let first = m.items[g.items[0]].part as u32;
    mesh.part = out.iter().map(|t| t.iter().find_map(|i| item(*i)).unwrap_or(first)).collect();
    mesh.crease = vec![42.0; out.len()];
    mesh.faces = out;
    if !g.skip.is_empty() {
        for t in 0..mesh.faces.len() {
            if crate::score::on_line(f, g, mesh.corners(t)) {
                mesh.crease[t] = 24.0;
            }
        }
    }
    for (p, l) in mesh.at.iter_mut().zip(lift.iter().chain(&more)) {
        *p += *l;
    }
    if fine.fur && fine.lines && fine.finish && crate::coat::any(f, g) {
        let hair = crate::coat::grow(f, g, &mesh);
        mesh.add(&hair);
    }
    mesh
}

fn pictured(it: &crate::model::Item) -> bool {
    it.shape.is_pictured()
}

/// [`Field::paint`], much faster where a real thing is all there is.
fn own_paint(f: &Field, g: &Group, p: Vec3) -> (Paint, usize) {
    match g.items[..] {
        [i] if pictured(&f.model.items[i]) => (f.item_paint(i, p, g.least), i),
        _ => f.paint(g, p),
    }
}

/// Halves the faces of a real thing until their corners show what its
/// picture shows, or there are enough.
fn show(f: &Field, g: &Group, mesh: &mut Mesh, cells: f32) {
    let ext = (g.hi - g.lo).max_element();
    let share = (ext / f.size).clamp(0.0, 1.0);
    let many = f.model.items.iter().filter(|i| pictured(i)).count().max(1);
    let most = mesh.faces.len() + (cells * 1700.0 * share.powf(1.2) / (many as f32).sqrt()) as usize;
    let least = f.size / (cells * 4.0);
    let paint = |at: &[Vec3]| {
        spread(at.chunks(1000).collect(), |c| {
            c.iter().map(|p| own_paint(f, g, *p).0.rgb).collect::<Vec<_>>()
        })
        .concat()
    };
    let mut rgb = paint(&mesh.at);
    // Faces that were found to be even need no second look.
    let mut even: std::collections::HashSet<[u32; 3]> = Default::default();
    while mesh.faces.len() < most {
        let ask: Vec<[u32; 3]> = mesh
            .faces
            .iter()
            .filter(|t| {
                let e = crate::score::longest(&mesh.at, t);
                mesh.at[e.0 as usize].distance(mesh.at[e.1 as usize]) > least && !even.contains(*t)
            })
            .copied()
            .collect();
        let places: Vec<Vec3> = ask
            .iter()
            .flat_map(|t| {
                let c = t.map(|i| mesh.at[i as usize]);
                [
                    (c[0] + c[1]) * 0.5,
                    (c[1] + c[2]) * 0.5,
                    (c[2] + c[0]) * 0.5,
                    (c[0] + c[1] + c[2]) / 3.0,
                ]
            })
            .collect();
        let seen = paint(&places);
        let mut marked = HashMap::new();
        for (t, s) in ask.iter().zip(seen.as_chunks::<4>().0) {
            let c = t.map(|i| rgb[i as usize]);
            let meant = [
                (c[0] + c[1]) * 0.5,
                (c[1] + c[2]) * 0.5,
                (c[2] + c[0]) * 0.5,
                (c[0] + c[1] + c[2]) / 3.0,
            ];
            if s.iter().zip(meant).any(|(a, b)| (*a - b).abs().max_element() > 0.035) {
                marked.insert(crate::score::longest(&mesh.at, t), 0);
            } else {
                even.insert(*t);
            }
        }
        if marked.is_empty() {
            return;
        }
        let old = mesh.at.len();
        crate::score::halve_all(&mut mesh.at, &mut mesh.faces, marked, |_, _, mid| mid);
        rgb.extend(paint(&mesh.at[old..]));
    }
}

/// Makes faces small where rust, scratches or other wear begin and end, and
/// leaves them large elsewhere.
fn wear_out(f: &Field, g: &Group, mesh: &mut Mesh, bent: bool, cells: f32) {
    let grain = f.model.weather.iter().map(|w| w.grain(f.size)).fold(f32::MAX, f32::min);
    let least = (grain * 0.45).max(f.size / (cells * 4.0));
    let most = mesh.faces.len() + WORN_FACES;
    let mut look: Vec<(Vec3, f32)> = Vec::new();
    for _ in 0..9 {
        if mesh.faces.len() > most {
            break;
        }
        let from = look.len();
        let mut way = vec![Vec3::ZERO; mesh.at.len()];
        for t in 0..mesh.faces.len() {
            let n = mesh.normal(t);
            mesh.faces[t].iter().for_each(|i| way[*i as usize] += n);
        }
        let new: Vec<usize> = (from..mesh.at.len()).collect();
        look.extend(
            spread(new.chunks(500).collect(), |c| {
                c.iter()
                    .map(|i| {
                        let p = mesh.at[*i];
                        f.wear_at(f.paint(g, p).0.item, p, way[*i].normalize_or(Vec3::Y))
                    })
                    .collect::<Vec<_>>()
            })
            .concat(),
        );
        let mut marked: HashMap<crate::score::Edge, u32> = HashMap::new();
        for t in &mesh.faces {
            let e = crate::score::longest(&mesh.at, t);
            if mesh.at[e.0 as usize].distance(mesh.at[e.1 as usize]) < least * 1.5 {
                continue;
            }
            let v = t.map(|i| look[i as usize]);
            let far = |a: usize, b: usize| (v[a].0 - v[b].0).abs().max_element().max((v[a].1 - v[b].1).abs() / least);
            if far(0, 1).max(far(1, 2)).max(far(2, 0)) > 0.1 {
                marked.insert(e, 0);
            }
        }
        if marked.is_empty() {
            break;
        }
        let e = f.size * 2e-4;
        crate::score::halve_all(&mut mesh.at, &mut mesh.faces, marked, |a, b, mid| {
            if !bent {
                return mid;
            }
            let p = mid - f.slope(g, mid, e) * f.at(g, mid).d * 0.95;
            if p.distance(mid) < a.distance(b) * 0.2 { p } else { mid }
        });
    }
}

/// Wear cuts one group into no more faces than this.
const WORN_FACES: usize = 160_000;

/// How far wear moves each corner. Corners in one place move alike, so that
/// no edge tears open.
fn eaten(f: &Field, at: &[Vec3], raw: &[(Paint, usize)], normal: &[Vec3]) -> Vec<Vec3> {
    let mut way: HashMap<[u32; 3], Vec3> = HashMap::new();
    let key = |p: Vec3| p.to_array().map(f32::to_bits);
    for (p, n) in at.iter().zip(normal) {
        *way.entry(key(*p)).or_default() += *n;
    }
    let each: Vec<usize> = (0..at.len()).collect();
    spread(each.chunks(500).collect(), |c| {
        c.iter()
            .map(|i| {
                let n = way[&key(at[*i])].normalize_or(Vec3::Y);
                n * f.wear_at(raw[*i].0.item, at[*i], n).1
            })
            .collect::<Vec<_>>()
    })
    .concat()
}

/// A corner right on the line between two colours gets each face's own.
fn apart(f: &Field, g: &Group, mesh: &mut Mesh, raw: &mut Vec<(Paint, usize)>, normal: &mut Vec<Vec3>) {
    let tint = tints(f, g, mesh);
    let mut first = vec![usize::MAX; mesh.at.len()];
    let mut edge = vec![false; mesh.at.len()];
    for (t, c) in mesh.faces.iter().enumerate() {
        for i in c.map(|i| i as usize) {
            if first[i] == usize::MAX {
                first[i] = t;
            }
            edge[i] |= line(tint[first[i]], tint[t]) > 0.0;
        }
    }
    let mut kinds: HashMap<u32, Vec<u32>> = HashMap::new();
    let at: Vec<(usize, usize)> = (0..mesh.faces.len())
        .flat_map(|t| (0..3).map(move |k| (t, k)))
        .filter(|(t, k)| edge[mesh.faces[*t][*k] as usize])
        .collect();
    // Felt a little inside the face.
    let felt = |(t, k): &(usize, usize)| {
        let c = mesh.corners(*t);
        f.paint(g, c[*k].lerp((c[0] + c[1] + c[2]) / 3.0, 0.2))
    };
    let owns = spread(at.chunks(1000).collect(), |c| c.iter().map(felt).collect::<Vec<_>>()).concat();
    for ((t, k), own) in at.into_iter().zip(owns) {
        let i = mesh.faces[t][k];
        let kinds = kinds.entry(i).or_default();
        let known = kinds.iter().find(|j| line(raw[**j as usize].0.rgb, own.0.rgb) == 0.0);
        mesh.faces[t][k] = match known {
            Some(j) => *j,
            None if kinds.is_empty() => {
                raw[i as usize] = own;
                kinds.push(i);
                i
            }
            None => {
                let j = mesh.at.len() as u32;
                mesh.at.push(mesh.at[i as usize]);
                normal.push(normal[i as usize]);
                raw.push(own);
                kinds.push(j);
                j
            }
        };
    }
}

/// How much two colours must be kept apart.
fn line(a: Vec3, b: Vec3) -> f32 {
    let d = (a - b).abs().max_element();
    if d > 0.09 { 1.0 } else { 0.0 }
}

fn tints(f: &Field, g: &Group, m: &Mesh) -> Vec<Vec3> {
    let each: Vec<usize> = (0..m.faces.len()).collect();
    spread(each.chunks(2000).collect(), |some| {
        some.iter()
            .map(|t| {
                let c = m.corners(*t);
                f.paint(g, (c[0] + c[1] + c[2]) / 3.0).0.rgb
            })
            .collect::<Vec<_>>()
    })
    .concat()
}

fn skin(f: &Field, i: usize, s: &crate::skin::Skin, fine: Fine) -> Mesh {
    let it = &f.model.items[i];
    let c = &f.model.colours[it.colour];
    let flip = it.frame.matrix3.determinant() < 0.0;
    let mut o = Mesh::default();
    let mut seen: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &s.faces {
        let mut v = t.map(|(p, col)| {
            *seen.entry((p, col)).or_insert_with(|| {
                o.at.push(it.frame.transform_point3(s.points[p as usize]));
                let k = s.colours[col as usize];
                o.paint.push(Paint {
                    rgb: Vec3::new(k[0] as f32, k[1] as f32, k[2] as f32) / 255.0,
                    rough: c.rough,
                    metal: c.metal,
                    glow: c.glow,
                    clear: c.clear,
                    surface: c.surface,
                    coat: Vec3::ZERO,
                    item: i as u32,
                });
                o.at.len() as u32 - 1
            })
        });
        if flip {
            v.swap(1, 2);
        }
        o.faces.push(v);
        o.part.push(it.part as u32);
        o.crease.push(s.crease);
    }
    let plain = crate::style::Style::default();
    if fine.finish && f.model.style.values != plain.values {
        let mut n = vec![Vec3::ZERO; o.at.len()];
        for t in 0..o.faces.len() {
            for i in o.faces[t] {
                n[i as usize] += o.normal(t);
            }
        }
        for k in 0..o.at.len() {
            o.paint[k] = f.finish(o.paint[k], o.at[k], n[k].normalize_or(Vec3::Y));
        }
    }
    o
}

/// Work shared over the machine's cores, answers in order.
pub fn spread<T: Send, R: Send>(jobs: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let n = std::thread::available_parallelism().map_or(1, |n| n.get()).min(jobs.len().max(1));
    if n == 1 {
        return jobs.into_iter().map(work).collect();
    }
    let len = jobs.len();
    let jobs: Vec<std::sync::Mutex<Option<T>>> = jobs.into_iter().map(|j| std::sync::Mutex::new(Some(j))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= len {
                            return mine;
                        }
                        let job = jobs[i].lock().ok().and_then(|mut j| j.take());
                        if let Some(j) = job {
                            mine.push((i, work(j)));
                        }
                    }
                })
            })
            .collect();
        // A panic goes on to the caller: dropped, it would leave holes.
        let done = hands.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        done.flatten().collect()
    });
    out.sort_by_key(|o| o.0);
    out.into_iter().map(|o| o.1).collect()
}

/// For each group the first one of the same shape: leaves and petals are
/// worked out once, however many there are.
fn twins(f: &Field) -> Vec<usize> {
    let mut out: Vec<usize> = (0..f.groups.len()).collect();
    let st = &f.model.style;
    if out.len() < 64 || !f.model.weather.is_empty() && out.len() < 400 || ["facets", "wobble", "round"].iter().any(|k| st.get(k) != 0.0) {
        return out;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, g) in f.groups.iter().enumerate() {
        let [k] = g.items[..] else { continue };
        let it = &f.model.items[k];
        if it.hollow > 0.0
            || f.model.colours[it.colour].marks.is_some()
            || f.model.camo(it).is_some()
            || f.model.colours[it.colour].surface.is_grain()
            || matches!(it.shape, Shape::Skin(_) | Shape::Many(_))
        {
            continue;
        }
        // Larger ones may need more faces.
        let size = (it.stretch.max(1e-9).log2() * 0.5).round() as i32;
        out[i] = *seen.entry(format!("{size} {} {:?}", it.colour, it.shape)).or_insert(i);
    }
    out
}

/// Group `to` as a copy of the finished group `from`.
fn moved(f: &Field, m: &Mesh, from: usize, to: usize, fine: Fine) -> Mesh {
    let (a, b) = (&f.model.items[f.groups[from].items[0]], &f.model.items[f.groups[to].items[0]]);
    let way = b.frame * a.back;
    let mut o = m.clone();
    for p in &mut o.at {
        *p = way.transform_point3(*p);
    }
    if way.matrix3.determinant() < 0.0 {
        for t in &mut o.faces {
            t.swap(1, 2);
        }
    }
    o.part = vec![b.part as u32; o.faces.len()];
    let mut n = vec![Vec3::ZERO; o.at.len()];
    for t in 0..o.faces.len() {
        for i in o.faces[t] {
            n[i as usize] += o.normal(t);
        }
    }
    for i in 0..o.at.len() {
        let p = f.paint(&f.groups[to], o.at[i]).0;
        o.paint[i] = if fine.finish {
            f.finish(p, o.at[i], n[i].normalize_or(Vec3::Y))
        } else {
            p
        };
    }
    o
}

/// The model as coloured faces.
pub fn mesh(model: &Model, fine: Fine) -> Mesh {
    let block = model.style.get("block");
    if block > 0.0 {
        let size = Field::new(&model.flat()).size;
        return crate::voxels::cubes(model, block * size, fine.finish);
    }
    let mut out = if is_empty(model) && !model.figures.is_empty() {
        Mesh::default()
    } else {
        without_figures(model, fine)
    };
    out.add(&figures(model, fine));
    out
}

/// Only the people who stand in the model.
pub fn figures(model: &Model, fine: Fine) -> Mesh {
    let mut out = Mesh::default();
    for f in &model.figures {
        let mut m = mesh(&f.stand(model), fine);
        m.part.fill(f.part as u32);
        out.add(&m);
    }
    out
}

fn without_figures(model: &Model, fine: Fine) -> Mesh {
    if let Some(b) = &model.body {
        // The body bends as one skin; everything else as ever.
        let mut out = b.mesh(model, fine.finish);
        let rest = crate::body::without(model);
        if !is_empty(&rest) {
            let mut own = mesh(&rest, fine);
            b.fit(model, &mut own);
            out.add(&own);
        }
        return out;
    }
    let f = Field::shown(model, |size| (size * crate::score::THIN, 0.0));
    // Big ones first, so no core is left with one at the end.
    let mut order: Vec<usize> = (0..f.groups.len()).collect();
    let weight = |g: &Group| g.items.len() as f32 * (g.hi - g.lo).max_element();
    order.sort_by(|a, b| weight(&f.groups[*b]).total_cmp(&weight(&f.groups[*a])));
    let twins = twins(&f);
    let mut first: Vec<(usize, Mesh)> = spread(order, |i| {
        (
            i,
            if twins[i] == i {
                one(&f, &f.groups[i], fine)
            } else {
                Mesh::default()
            },
        )
    });
    first.sort_by_key(|p| p.0);
    let mut parts: Vec<(usize, Mesh)> = spread((0..first.len()).collect::<Vec<_>>().chunks(64).collect(), |c| {
        c.iter()
            .filter(|i| twins[**i] != **i)
            .map(|&i| (i, moved(&f, &first[twins[i]].1, twins[i], i, fine)))
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    parts.extend(first.into_iter().filter(|(i, _)| twins[*i] == *i));
    parts.sort_by_key(|p| p.0);
    let mut out = Mesh::default();
    for (_, p) in &parts {
        out.add(p);
    }
    out
}

/// Whether anything is added at all.
pub fn is_empty(model: &Model) -> bool {
    !model.items.iter().any(|i| i.op == Op::Add)
}

#[derive(Clone, Copy, Default)]
struct Quad([f64; 10]);

impl Quad {
    fn plane(n: Vec3, p: Vec3, w: f64) -> Quad {
        let (a, b, c) = (n.x as f64, n.y as f64, n.z as f64);
        let d = -(n.as_dvec3().dot(p.as_dvec3()));
        Quad([a * a, a * b, a * c, a * d, b * b, b * c, b * d, c * c, c * d, d * d].map(|v| v * w))
    }

    fn add(&mut self, o: &Quad) {
        for i in 0..10 {
            self.0[i] += o.0[i];
        }
    }

    fn cost(&self, p: Vec3) -> f64 {
        let q = &self.0;
        let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
        q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9]
    }

    fn best(&self) -> Option<Vec3> {
        let q = &self.0;
        let m = glam::DMat3::from_cols_array(&[q[0], q[1], q[2], q[1], q[4], q[5], q[2], q[5], q[7]]);
        let scale = q[0].abs().max(q[4].abs()).max(q[7].abs());
        if m.determinant().abs() < 1e-7 * scale * scale * scale || scale == 0.0 {
            return None;
        }
        let v = m.inverse() * glam::DVec3::new(-q[3], -q[6], -q[8]);
        v.is_finite().then(|| v.as_vec3())
    }
}

/// The same form with fewer faces: edges that matter least go first, until
/// `want` faces are left or the next step would move the surface by more
/// than `far`. `border(face, face)` says how much the line between two
/// faces must stay where it is (colours meet there).
pub fn fewer(
    at: &[Vec3],
    faces: &[[u32; 3]],
    border: &dyn Fn(usize, usize) -> f32,
    want: usize,
    far: f32,
) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<usize>) {
    fewer_short(at, faces, border, want, far, f32::MAX)
}

/// [`fewer`], where faces with more `care` keep more of their form.
pub fn fewer_with_care(at: &[Vec3], faces: &[[u32; 3]], care: &[f32], want: usize) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<usize>) {
    fewer_all(at, faces, &|_, _| 0.0, want, f32::MAX, f32::MAX, care)
}

/// [`fewer`], making no side longer than `long`.
pub fn fewer_short(
    at: &[Vec3],
    faces: &[[u32; 3]],
    border: &dyn Fn(usize, usize) -> f32,
    want: usize,
    far: f32,
    long: f32,
) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<usize>) {
    fewer_all(at, faces, border, want, far, long, &[])
}

fn fewer_all(
    at: &[Vec3],
    faces: &[[u32; 3]],
    border: &dyn Fn(usize, usize) -> f32,
    want: usize,
    far: f32,
    long: f32,
    care: &[f32],
) -> (Vec<Vec3>, Vec<[u32; 3]>, Vec<usize>) {
    let mut dear = vec![1.0f32; at.len()];
    for (f, c) in faces.iter().zip(care) {
        for i in f {
            dear[*i as usize] = dear[*i as usize].max(*c);
        }
    }
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let mut at = at.to_vec();
    let mut faces: Vec<[u32; 3]> = faces.to_vec();
    let mut alive = vec![true; faces.len()];
    let mut quad = vec![Quad::default(); at.len()];
    let mut area = vec![0.0f64; at.len()];
    let mut near: Vec<Vec<u32>> = vec![Vec::new(); at.len()];
    let mut edges: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (i, f) in faces.iter().enumerate() {
        let c = f.map(|v| at[v as usize]);
        let n = (c[1] - c[0]).cross(c[2] - c[0]);
        let w = n.length() as f64;
        let q = Quad::plane(n.normalize_or_zero(), c[0], w);
        for k in 0..3 {
            quad[f[k] as usize].add(&q);
            area[f[k] as usize] += w;
            near[f[k] as usize].push(i as u32);
            let (a, b) = (f[k], f[(k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(i as u32);
        }
    }
    let way = |f: u32| {
        let c = faces[f as usize].map(|v| at[v as usize]);
        (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero()
    };
    let folded = |x: u32, y: u32| way(x).dot(way(y)) < -0.98;
    for (&(a, b), fs) in &edges {
        let keep = match fs[..] {
            [_] => 1.0,
            // The rim of a sheet with a front and a back is a rim too.
            [x, y] if folded(x, y) => 1.0,
            [x, y] => border(x as usize, y as usize),
            _ => 1.0,
        };
        if keep <= 0.0 {
            continue;
        }
        let (pa, pb) = (at[a as usize], at[b as usize]);
        for &t in fs {
            let c = faces[t as usize].map(|v| at[v as usize]);
            let n = (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero();
            let side = (pb - pa).cross(n).normalize_or_zero();
            let q = Quad::plane(side, pa, (pb - pa).length_squared() as f64 * keep as f64 * 2.0);
            quad[a as usize].add(&q);
            quad[b as usize].add(&q);
        }
    }
    let mut stamp = vec![0u32; at.len()];
    let mut heap: BinaryHeap<Reverse<(u64, u32, u32, u32, u32)>> = BinaryHeap::new();
    let target = |a: u32, b: u32, at: &[Vec3], quad: &[Quad], area: &[f64]| -> (u64, Vec3) {
        let mut q = quad[a as usize];
        q.add(&quad[b as usize]);
        let (pa, pb) = (at[a as usize], at[b as usize]);
        let len = (pa - pb).length();
        let mut best = (f64::MAX, pa);
        let mid = (pa + pb) * 0.5;
        for p in [Some(pa), Some(pb), Some(mid), q.best().filter(|p| (*p - mid).length() < len * 1.5)]
            .into_iter()
            .flatten()
        {
            let c = q.cost(p).max(0.0);
            if c < best.0 {
                best = (c, p);
            }
        }
        // As a distance: how far off, on average, over the faces around.
        let w = (area[a as usize] + area[b as usize]).max(1e-30);
        let d = (best.0 / w).sqrt() + len as f64 * 1e-4;
        let d = d * dear[a as usize].max(dear[b as usize]) as f64;
        ((d * 1e12) as u64, best.1)
    };
    for &(a, b) in edges.keys() {
        let (c, _) = target(a, b, &at, &quad, &area);
        heap.push(Reverse((c, a, b, 0, 0)));
    }
    drop(edges);
    let mut count = faces.len();
    let far = if far == f32::MAX { u64::MAX } else { (far as f64 * 1e12) as u64 };
    while count > want {
        let Some(Reverse((c, a, b, sa, sb))) = heap.pop() else { break };
        if stamp[a as usize] != sa || stamp[b as usize] != sb {
            continue;
        }
        if c > far {
            break;
        }
        let (_, p) = target(a, b, &at, &quad, &area);
        // No face may turn over or fold flat.
        let bad = |v: u32, o: u32| {
            near[v as usize].iter().any(|&f| {
                let t = faces[f as usize];
                if !alive[f as usize] || t.contains(&o) {
                    return false;
                }
                let old = t.map(|i| at[i as usize]);
                let new = t.map(|i| if i == v { p } else { at[i as usize] });
                let (n0, n1) = ((old[1] - old[0]).cross(old[2] - old[0]), (new[1] - new[0]).cross(new[2] - new[0]));
                n1.length() < 1e-14 || n0.normalize_or_zero().dot(n1.normalize_or_zero()) < 0.15
            })
        };
        if long < f32::MAX
            && near[a as usize].iter().chain(&near[b as usize]).any(|&f| {
                alive[f as usize]
                    && faces[f as usize]
                        .iter()
                        .any(|&v| v != a && v != b && (at[v as usize] - p).length() > long)
            })
        {
            continue;
        }
        if bad(a, b) || bad(b, a) {
            continue;
        }
        at[a as usize] = p;
        let q = quad[b as usize];
        quad[a as usize].add(&q);
        area[a as usize] += area[b as usize];
        let moved = std::mem::take(&mut near[b as usize]);
        for f in moved {
            if !alive[f as usize] {
                continue;
            }
            if faces[f as usize].contains(&a) {
                alive[f as usize] = false;
                count -= 1;
            } else {
                for v in &mut faces[f as usize] {
                    if *v == b {
                        *v = a;
                    }
                }
                near[a as usize].push(f);
            }
        }
        near[a as usize].retain(|f| alive[*f as usize]);
        stamp[a as usize] += 1;
        stamp[b as usize] = u32::MAX;
        let mut others: Vec<u32> = near[a as usize]
            .iter()
            .flat_map(|f| faces[*f as usize])
            .filter(|v| *v != a)
            .collect();
        others.sort_unstable();
        others.dedup();
        for o in others {
            let (x, y) = (a.min(o), a.max(o));
            let (c, _) = target(x, y, &at, &quad, &area);
            heap.push(Reverse((c, x, y, stamp[x as usize], stamp[y as usize])));
        }
    }
    let mut map = vec![u32::MAX; at.len()];
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    for (i, f) in faces.iter().enumerate().filter(|(i, _)| alive[*i]) {
        let t = f.map(|v| {
            if map[v as usize] == u32::MAX {
                map[v as usize] = out.0.len() as u32;
                out.0.push(at[v as usize]);
            }
            map[v as usize]
        });
        out.1.push(t);
        out.2.push(i);
    }
    out
}
