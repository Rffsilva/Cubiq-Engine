//! The model as voxels.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use glam::{IVec3, Vec3};

use crate::field::{Field, Group, Paint};
use crate::mesh::Mesh;
use crate::model::Model;

/// Filled cells of a model (or of one part of it).
#[derive(Clone, Debug)]
pub struct Voxels {
    /// Edge of a cell in metres.
    pub cell: f32,
    /// Place of the corner of cell 0,0,0.
    pub origin: Vec3,
    pub size: IVec3,
    /// Colour and part of each filled cell.
    pub cells: Vec<(IVec3, Paint, u32)>,
    /// Cells that another part fills too, once more for each part that is
    /// hidden there: without them it would have a hole when they part.
    pub under: Vec<(IVec3, Paint, u32)>,
}

/// Fills cells of `cell` metres. `paint` false leaves colours plain grey.
pub fn voxels(model: &Model, cell: f32, finish: bool) -> Voxels {
    voxels_in(model, cell, finish, &[], false)
}

/// Like [`voxels`], but only cells with their middle in one of the boxes
/// `within` (none: everywhere), and with `under` also those that another
/// part hides.
pub fn voxels_in(model: &Model, cell: f32, finish: bool, within: &[(Vec3, Vec3)], under: bool) -> Voxels {
    let mut out = own_voxels(model, cell, finish, within, under);
    if model.figures.is_empty() {
        return out;
    }
    // Who stands in it fills cells of the same grid; what is there stays.
    let mut from = (out.origin / cell).round().as_ivec3();
    let mut all: Vec<(IVec3, Paint, u32)> = std::mem::take(&mut out.cells).into_iter().map(|c| (c.0 + from, c.1, c.2)).collect();
    let mut full: HashSet<IVec3> = all.iter().map(|c| c.0).collect();
    for f in &model.figures {
        let v = own_voxels(&f.stand(model), cell, finish, within, false);
        let at = (v.origin / cell).round().as_ivec3();
        all.extend(
            v.cells
                .into_iter()
                .map(|c| (c.0 + at, c.1, f.part as u32))
                .filter(|c| full.insert(c.0)),
        );
    }
    let was = from;
    let (lo, hi) = all.iter().fold((IVec3::MAX, IVec3::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
    if lo.x <= hi.x {
        from = lo - IVec3::ONE;
        out.size = hi - from + IVec3::splat(2);
    }
    out.origin = from.as_vec3() * cell;
    out.cells = all.into_iter().map(|c| (c.0 - from, c.1, c.2)).collect();
    for c in &mut out.under {
        c.0 += was - from;
    }
    out
}

fn own_voxels(model: &Model, cell: f32, finish: bool, within: &[(Vec3, Vec3)], under: bool) -> Voxels {
    if model.items.is_empty() {
        return Voxels {
            cell,
            origin: Vec3::ZERO,
            size: IVec3::ZERO,
            cells: vec![],
            under: vec![],
        };
    }
    let mut f = Field::shown(model, |_| (cell * 1.3, 0.0));
    for g in &mut f.groups {
        g.least = cell;
    }
    let mut worn = model.body.as_ref().and_then(|b| b.worn(model, finish)).unwrap_or_default();
    let mut layers = model.body.as_ref().map_or(Vec::new(), |b| b.layers(model));
    if layers.contains(&crate::body::FINE) {
        let keep: Vec<bool> = layers.iter().map(|l| *l != crate::body::FINE).collect();
        let mut on = keep.iter();
        worn.faces.retain(|_| *on.next().unwrap_or(&true));
        let mut on = keep.iter();
        worn.part.retain(|_| *on.next().unwrap_or(&true));
        let mut on = keep.iter();
        worn.crease.retain(|_| *on.next().unwrap_or(&true));
        layers.retain(|l| *l != crate::body::FINE);
    }
    let (lo, hi) = worn.bounds();
    let lo = (f.lo.min(lo) / cell).floor().as_ivec3() - IVec3::ONE;
    let hi = (f.hi.max(hi) / cell).ceil().as_ivec3() + IVec3::ONE;
    let size = hi - lo;
    let slices: Vec<i32> = (0..size.y).collect();
    let near = |lo: f32, hi: f32, v: f32| lo <= v + cell && hi >= v - cell;
    let slices = crate::mesh::spread(slices, |y| {
        let (mut out, mut covered) = (Vec::new(), Vec::new());
        let yy = (lo.y + y) as f32 * cell + cell * 0.5;
        let level: Vec<&Group> = f.groups.iter().filter(|g| near(g.lo.y, g.hi.y, yy)).collect();
        let mut row: Vec<Filled> = Vec::new();
        for z in 0..size.z {
            let zz = (lo.z + z) as f32 * cell + cell * 0.5;
            // The stretches of this row to fill.
            let stretches: Vec<(f32, f32)> = within
                .iter()
                .filter(|b| b.0.y <= yy && yy <= b.1.y && b.0.z <= zz && zz <= b.1.z)
                .map(|b| (b.0.x, b.1.x))
                .collect();
            if stretches.is_empty() && !within.is_empty() {
                continue;
            }
            let at = |x: i32| Vec3::new((lo.x + x) as f32 * cell + cell * 0.5, yy, zz);
            row.clear();
            for (k, g) in level.iter().enumerate().filter(|(_, g)| near(g.lo.z, g.hi.z, zz)) {
                march(&f, g, k, cell, &at, size.x, &stretches, &mut row);
            }
            // Where glass and what is in it share a cell, the solid one shows.
            row.sort_by_key(|c| (c.x, level[c.group].clear, c.group));
            let mut last: Option<(usize, Paint)> = None;
            for here in row.chunk_by(|a, b| a.x == b.x) {
                let (top, p) = (&here[0], at(here[0].x));
                let g = level[top.group];
                // Deep inside nobody sees the colour: the last one does.
                let paint = match last {
                    Some((was, c)) if top.d < -1.5 * cell && (was == top.group || !g.clear && c.clear <= 0.0) => c,
                    _ => {
                        let c = f.block(g, p, cell).0;
                        if finish { f.finish(c, p, slope(&f, g, p, cell)) } else { c }
                    }
                };
                last = Some((top.group, paint));
                let part = |c: &Filled| model.items[c.item].part;
                out.push((IVec3::new(top.x, y, z), paint, part(top) as u32));
                if !under || here.len() == 1 {
                    continue;
                }
                let skin = here.iter().map(|c| c.d).fold(f32::MAX, f32::min) > -cell;
                for (i, c) in here.iter().enumerate().skip(1) {
                    if here[..i].iter().any(|o| part(o) == part(c)) {
                        continue;
                    }
                    // Two skins in one place look the same, or they would
                    // flicker.
                    let paint = if skin || c.d < -1.5 * cell {
                        paint
                    } else {
                        let g = level[c.group];
                        let own = f.block(g, p, cell).0;
                        if finish {
                            f.finish_open(own, p, slope(&f, g, p, cell))
                        } else {
                            own
                        }
                    };
                    covered.push((IVec3::new(c.x, y, z), paint, part(c) as u32));
                }
            }
        }
        (out, covered)
    });
    let (mut cells, mut covered) = (Vec::new(), Vec::new());
    for (a, b) in slices {
        cells.extend(a);
        covered.extend(b);
    }
    // Parts of the body with nothing else on them, beside each other.
    let bare = |k: u32| {
        let own = |i: &crate::model::Item| i.part == k as usize && i.word != crate::body::WORD && matches!(i.op, crate::model::Op::Add);
        let trunk = ["hips", "spine", "chest", "neck", "collar", "arm", "arm_twist", "leg", "knee"];
        trunk.contains(&model.parts[k as usize].stem.as_str()) && !model.items.iter().any(own)
    };
    let up = |k: u32| model.parts[k as usize].parent;
    let body = |a: u32, b: u32| (a == b || up(a) == Some(b as usize) || up(b) == Some(a as usize)) && bare(a);
    sheets(body, (&worn, &layers), cell, lo, within, &mut cells);
    Voxels {
        cell,
        origin: lo.as_vec3() * cell,
        size,
        cells,
        under: covered,
    }
}

/// Fills every cell that clothes and hair go through: over what is there,
/// for they are outside. Cloth is two cells thick where there is room, so
/// that a slope is closed from every side, from far away too.
fn sheets(
    body: impl Fn(u32, u32) -> bool,
    (worn, layers): (&Mesh, &[u32]),
    cell: f32,
    lo: IVec3,
    within: &[(Vec3, Vec3)],
    cells: &mut Vec<(IVec3, Paint, u32)>,
) {
    if worn.faces.is_empty() {
        return;
    }
    // By cell: the outermost piece in it, how far out it is there, and which
    // corner and face.
    let mut own: HashMap<IVec3, ((u32, f32), usize, usize)> = HashMap::new();
    let mut lining: HashMap<IVec3, (usize, usize, IVec3)> = HashMap::new();
    let wanted = |c: IVec3| {
        let mid = (c.as_vec3() + 0.5) * cell;
        within.is_empty() || within.iter().any(|(l, h)| l.cmple(mid).all() && mid.cmple(*h).all())
    };
    for t in 0..worn.faces.len() {
        let at = worn.corners(t);
        let out = (at[1] - at[0]).cross(at[2] - at[0]).normalize_or_zero();
        let long = at[0].distance(at[1]).max(at[1].distance(at[2])).max(at[2].distance(at[0]));
        let n = ((long / (cell * 0.6)).ceil() as i32).clamp(1, 4096);
        for a in 0..=n {
            for b in 0..=n - a {
                let w = Vec3::new((n - a - b) as f32, a as f32, b as f32) / n as f32;
                let p = at[0] * w.x + at[1] * w.y + at[2] * w.z;
                let near = w.max_position();
                let c = (p / cell).floor().as_ivec3();
                let from = c;
                if wanted(c) {
                    // The outermost, and of one sheet what goes through the
                    // cell's middle, so that a pattern stays even.
                    let v = p - (c.as_vec3() + 0.5) * cell;
                    let up = v.dot(out);
                    let far = (layers.get(t).copied().unwrap_or(0), up - (v - out * up).length());
                    let seen = own.entry(c).or_insert((far, near, t));
                    if far > seen.0 {
                        *seen = (far, near, t);
                    }
                }
                let c = ((p - out * cell) / cell).floor().as_ivec3();
                if wanted(c) {
                    lining.entry(c).or_insert((near, t, from));
                }
            }
        }
    }
    // The inner side of a turned hem has its lining outside: not that one.
    let way = |t: usize| {
        let at = worn.corners(t);
        (at[1] - at[0]).cross(at[2] - at[0]).normalize_or_zero()
    };
    lining.retain(|_, (_, t, from)| own.get(from).is_none_or(|o| o.2 == *t || way(o.2).dot(way(*t)) > 0.0));
    let mut full: HashMap<IVec3, usize> = cells.iter().enumerate().map(|(i, c)| (c.0, i)).collect();
    let new = |c: IVec3, near: usize, t: usize| (c - lo, worn.paint[worn.faces[t][near] as usize], worn.part[t]);
    // The solid body bends in stiff pieces and may stand out through cloth
    // that bends softly: what is just outside a cell of cloth becomes cloth.
    // So does what a piece lies over.
    let mut list: Vec<_> = own.iter().map(|(c, o)| (*c, *o)).collect();
    list.sort_unstable_by_key(|o| o.0.to_array());
    for (c, (rank, near, t)) in list {
        for far in [1.1, 1.8] {
            let q = (c.as_vec3() + 0.5 + way(t) * far).floor().as_ivec3();
            let Some(i) = full.get(&(q - lo)).copied().filter(|_| q != c && !own.contains_key(&q)) else {
                if let Some(o) = own
                    .get_mut(&q)
                    .filter(|o| far < 1.5 && o.0.0 < rank.0 && way(o.2).dot(way(t)) > 0.8 && body(worn.part[o.2], worn.part[t]))
                {
                    *o = (rank, near, t);
                }
                continue;
            };
            if body(cells[i].2, worn.part[t]) {
                cells[i] = new(q, near, t);
            }
        }
    }
    let mut own: Vec<_> = own.into_iter().collect();
    own.sort_unstable_by_key(|o| o.0.to_array());
    for (c, (_, near, t)) in own {
        match full.entry(c - lo) {
            Entry::Occupied(e) => cells[*e.get()] = new(c, near, t),
            Entry::Vacant(e) => {
                e.insert(cells.len());
                cells.push(new(c, near, t));
            }
        }
    }
    let mut lining: Vec<_> = lining.into_iter().filter(|(c, _)| !full.contains_key(&(*c - lo))).collect();
    lining.sort_unstable_by_key(|o| o.0.to_array());
    cells.extend(lining.into_iter().map(|(c, (near, t, _))| new(c, near, t)));
}

/// A cell of a row that a group fills.
struct Filled {
    x: i32,
    /// Its place in the list of groups at this height.
    group: usize,
    d: f32,
    item: usize,
}

/// Which way a group's surface faces near a cell.
fn slope(f: &Field, g: &Group, p: Vec3, cell: f32) -> Vec3 {
    let e = cell * 0.5;
    let d = f.at(g, p).d;
    let s = |v: Vec3| f.at(g, p + v * e).d - d;
    Vec3::new(s(Vec3::X), s(Vec3::Y), s(Vec3::Z)).normalize_or(Vec3::Y)
}

/// Finds the cells one group fills in a row, in leaps where it can.
#[allow(clippy::too_many_arguments)]
fn march(
    f: &Field,
    g: &Group,
    group: usize,
    cell: f32,
    at: &impl Fn(i32) -> Vec3,
    end: i32,
    stretches: &[(f32, f32)],
    row: &mut Vec<Filled>,
) {
    // Thin things may slip between the middles of cells.
    let more = if g.thin < cell * 1.2 {
        // Very thin ones are made about a cell thick, or they have holes.
        (cell * 0.52 - g.thin * 0.2).max(cell * 0.35)
    } else {
        0.0
    };
    let from = at(0).x;
    let mut x = (((g.lo.x - from) / cell).floor() as i32 - 1).max(0);
    let end = (((g.hi.x - from) / cell).ceil() as i32 + 2).min(end);
    let asked = |x: i32| stretches.is_empty() || stretches.iter().any(|r| r.0 <= at(x).x && at(x).x <= r.1);
    while x < end {
        if !asked(x) {
            x += 1;
            continue;
        }
        let hit = f.at(g, at(x));
        let (d, item) = (hit.d - more, hit.item);
        if d >= 0.0 {
            x = x.saturating_add(((d / cell * 0.6) as i32).max(1));
            continue;
        }
        // Well inside, the cells around are inside too.
        let it = &f.model.items[item];
        let room = (-d).min(it.shape.thinnest() * it.stretch * 0.5);
        let run = if g.alone { (room / cell * 0.5) as i32 } else { 0 };
        for k in 0..=run {
            let d = d + k as f32 * cell;
            if k > 0 && (d > -1.5 * cell || x + 1 >= end) {
                break;
            }
            if asked(x) {
                row.push(Filled { x, group, d, item });
            }
            x += 1;
        }
    }
}

/// The model as visible cubes.
pub fn cubes(model: &Model, cell: f32, finish: bool) -> Mesh {
    let v = voxels(model, cell, finish);
    let full: HashMap<IVec3, (bool, u32)> = v.cells.iter().map(|c| (c.0, (c.1.clear > 0.0, c.2))).collect();
    let mut m = Mesh::default();
    for (at, paint, part) in &v.cells {
        for k in 0..6 {
            let (ax, s) = (k / 2, if k % 2 == 0 { 1 } else { -1 });
            let mut n = IVec3::ZERO;
            n[ax] = s;
            // A solid cube shows through a clear one beside it, and water
            // through its glass.
            if full
                .get(&(*at + n))
                .is_some_and(|(clear, of)| !clear || paint.clear > 0.0 && of == part)
            {
                continue;
            }
            let (mut u, mut w) = (Vec3::ZERO, Vec3::ZERO);
            u[(ax + 1) % 3] = 0.5;
            w[(ax + 2) % 3] = 0.5 * s as f32;
            let mid = at.as_vec3() + Vec3::splat(0.5) + n.as_vec3() * 0.5;
            let i = m.at.len() as u32;
            for q in [-u - w, u - w, u + w, -u + w] {
                m.at.push(v.origin + (mid + q) * cell);
                m.paint.push(*paint);
            }
            m.faces.push([i, i + 1, i + 2]);
            m.faces.push([i, i + 2, i + 3]);
            m.part.extend([*part; 2]);
            m.crease.extend([1.0; 2]);
        }
    }
    m
}
