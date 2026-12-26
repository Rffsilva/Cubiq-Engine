//! The model as voxels.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use glam::{Affine3A, IVec3, Vec3};

use crate::blocks::{Fit, Mark};
use crate::field::{Field, Group, Paint};
use crate::joints::{Garment, Sheet};
use crate::mesh::Mesh;
use crate::model::{Model, Op, Surface};
use crate::shape::Shape;
use crate::tidy::{self, Grid, Look, Told};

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
    /// Cells at the edge of a garment, each with a part beside its own that
    /// must not have it too: see [`crate::joints`].
    pub alone: Vec<(IVec3, u32)>,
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
    for c in &mut out.alone {
        c.0 += was - from;
    }
    out
}

fn own_voxels(model: &Model, cell: f32, finish: bool, within: &[(Vec3, Vec3)], under: bool) -> Voxels {
    let clean = model.clean;
    let aside = if clean > 0.0 {
        crate::blocks::aside(model, cell)
    } else {
        Vec3::ZERO
    };
    if aside == Vec3::ZERO {
        return placed_voxels(model, cell, finish, within, under);
    }
    // Half a voxel to the side its middle lies in the middle of voxels.
    let by = aside;
    let to = Affine3A::from_translation(by);
    let mut m = model.clone();
    for i in &mut m.items {
        i.place(to * i.frame);
    }
    for p in &mut m.parts {
        p.frame = to * p.frame;
    }
    let within: Vec<_> = within.iter().map(|b| (b.0 + by, b.1 + by)).collect();
    let mut v = placed_voxels(&m, cell, finish, &within, under);
    v.origin -= by;
    v
}

fn pictured(it: &crate::model::Item) -> bool {
    it.shape.is_pictured()
}

fn walls(model: &Model, cell: f32) -> Model {
    let mut m = model.clone();
    let mut made: HashMap<(usize, u32), std::sync::Arc<crate::skin::Skin>> = HashMap::new();
    for it in m.items.iter_mut() {
        let shell = cell / it.stretch.max(1e-9);
        if let Shape::Skin(s) = &mut it.shape
            && s.picture.is_some()
        {
            let key = (std::sync::Arc::as_ptr(s) as usize, shell.to_bits());
            let new = made.entry(key).or_insert_with(|| {
                let mut new = (**s).clone();
                if let Some(o) = &mut new.picture {
                    o.shell = shell;
                }
                std::sync::Arc::new(new)
            });
            *s = new.clone();
        }
    }
    m
}

fn placed_voxels(model: &Model, cell: f32, finish: bool, within: &[(Vec3, Vec3)], under: bool) -> Voxels {
    if model.items.is_empty() {
        return Voxels {
            cell,
            origin: Vec3::ZERO,
            size: IVec3::ZERO,
            cells: vec![],
            under: vec![],
            alone: vec![],
        };
    }
    // Open skins of real things get walls a voxel thick.
    let walled = model.items.iter().any(pictured).then(|| walls(model, cell));
    let model = walled.as_ref().unwrap_or(model);
    let clean = model.clean;
    let tidy = clean > 0.0;
    // Its colours are the model's own, not those of what is redrawn below.
    let mut worn = model.body.as_ref().and_then(|b| b.worn(model, finish)).unwrap_or_default();
    let fitted = tidy.then(|| crate::blocks::fit(model, cell));
    let model = fitted.as_ref().map_or(model, |f| &f.model);
    let line = |item: usize| fitted.as_ref().map_or(&Mark::Plain, |f| &f.marks[item]);
    let mut f = Field::shown(model, |_| (cell * if tidy { 1.15 } else { 1.3 }, 0.0));
    f.grid = cell;
    if tidy {
        f.calm = cell * 0.55;
    }
    for g in &mut f.groups {
        g.least = cell;
    }
    let mut layers = model.body.as_ref().map_or(Vec::new(), |b| b.layers(model));
    if layers.iter().any(|l| *l >= crate::body::LOOSE) {
        let keep: Vec<bool> = layers.iter().map(|l| *l < crate::body::LOOSE).collect();
        let mut on = keep.iter();
        worn.faces.retain(|_| *on.next().unwrap_or(&true));
        let mut on = keep.iter();
        worn.part.retain(|_| *on.next().unwrap_or(&true));
        let mut on = keep.iter();
        worn.crease.retain(|_| *on.next().unwrap_or(&true));
        layers.retain(|l| *l < crate::body::LOOSE);
    }
    let (lo, hi) = worn.bounds();
    let lo = (f.lo.min(lo) / cell).floor().as_ivec3() - IVec3::ONE;
    let hi = (f.hi.max(hi) / cell).ceil().as_ivec3() + IVec3::ONE;
    let size = hi - lo;
    let slices: Vec<i32> = (0..size.y).collect();
    let near = |lo: f32, hi: f32, v: f32| lo <= v + cell && hi >= v - cell;
    let slices = crate::mesh::spread(slices, |y| {
        let (mut out, mut told, mut covered) = (Vec::new(), Vec::new(), Vec::new());
        let yy = (lo.y + y) as f32 * cell + cell * 0.5;
        let level: Vec<(usize, &Group)> = f.groups.iter().enumerate().filter(|(_, g)| near(g.lo.y, g.hi.y, yy)).collect();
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
            for (k, g) in level.iter().enumerate().filter(|(_, g)| near(g.1.lo.z, g.1.hi.z, zz)) {
                march(&f, g.1, k, (cell, tidy), &line, &at, size.x, &stretches, &mut row);
            }
            // Where glass and what is in it share a cell, the solid one shows.
            row.sort_by_key(|c| (c.x, level[c.group].1.clear, c.group));
            let mut last: Option<(usize, Paint)> = None;
            for here in row.chunk_by_mut(|a, b| a.x == b.x) {
                let p = at(here[0].x);
                if tidy && here.len() > 1 {
                    outermost(&f, &level, here, p, cell, fitted.as_ref());
                }
                let here = &*here;
                let top = &here[0];
                let g = level[top.group].1;
                let mut by = top.item;
                // Deep inside nobody sees the colour: the last one does.
                let paint = match last {
                    Some((was, c)) if top.d < -1.5 * cell && (was == top.group || !g.clear && c.clear <= 0.0) => c,
                    _ => {
                        if tidy {
                            let n = slope(&f, g, p, cell);
                            let q = onto(p, n, top.d, cell);
                            let (mut c, mut i) = f.block(g, q, cell);
                            // A wall of one voxel shows what is on its outer
                            // side, not what hollowed it.
                            if let Some((q, s)) = outside(&f, g, p, q, cell) {
                                // Paint as thin as this may end just there.
                                for by in [0.0, 0.05, -0.05] {
                                    (c, i) = f.block(g, q + s * (cell * by), cell);
                                    if model.items[i].op == Op::Paint {
                                        break;
                                    }
                                }
                            }
                            by = i;
                            // What is only a few voxels big has clear colours.
                            let small = fitted.as_ref().is_some_and(|f| f.small[i]);
                            match finish {
                                true if small => f.finish_open(c, q, n),
                                true => f.finish(c, q, n),
                                false => c,
                            }
                        } else {
                            let c = f.block(g, p, cell).0;
                            if finish { f.finish(c, p, slope(&f, g, p, cell)) } else { c }
                        }
                    }
                };
                last = Some((top.group, paint));
                let part = |c: &Filled| model.items[c.item].part;
                out.push((IVec3::new(top.x, y, z), paint, part(top) as u32));
                told.push(Told {
                    by: by as u32,
                    group: level[top.group].0 as u32,
                    fixed: false,
                });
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
                        let g = level[c.group].1;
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
        (out, told, covered)
    });
    let (mut cells, mut told, mut covered) = (Vec::new(), Vec::new(), Vec::new());
    for (a, b, c) in slices {
        cells.extend(a);
        told.extend(b);
        covered.extend(c);
    }
    let wanted = |c: IVec3| {
        let mid = ((c + lo).as_vec3() + 0.5) * cell;
        within.is_empty() || within.iter().any(|(l, h)| l.cmple(mid).all() && mid.cmple(*h).all())
    };
    if let Some(fit) = &fitted {
        thin(
            &f,
            fit,
            (cell, lo, size),
            finish,
            &wanted,
            &mut cells,
            &mut told,
            under.then_some(&mut covered),
        );
    }
    let bare_colours: Vec<Vec3> = if worn.faces.is_empty() {
        vec![]
    } else {
        cells.iter().map(|c| c.1.rgb).collect()
    };
    // Parts of the body with nothing else on them, beside each other.
    let bare = |k: u32| {
        let own = |i: &crate::model::Item| i.part == k as usize && i.word != crate::body::WORD && matches!(i.op, crate::model::Op::Add);
        let trunk = ["hips", "spine", "chest", "neck", "collar", "arm", "arm_twist", "leg", "knee"];
        trunk.contains(&model.parts[k as usize].stem.as_str()) && !model.items.iter().any(own)
    };
    let up = |k: u32| model.parts[k as usize].parent;
    let body = |a: u32, b: u32| (a == b || up(a) == Some(b as usize) || up(b) == Some(a as usize)) && bare(a);
    let outfit = model.body.as_ref().and_then(|b| b.outfit.as_ref());
    let cloth = outfit.map_or(0, |o| o.cloth);
    // In large voxels a sole is one row of them, whatever its thickness.
    let soles = outfit.filter(|_| cell > 0.012).map_or(&[][..], |o| &o.soles);
    let garment = |layer: u32| outfit.filter(|_| layer < cloth).and_then(|o| *o.garments.get(layer as usize)?);
    let mut sheet = sheets(body, (&worn, &layers, cloth, soles), garment, cell, lo, within, &mut cells);
    if let Some(fit) = &fitted {
        for (i, was) in bare_colours.iter().enumerate() {
            if cells[i].1.rgb != *was {
                told[i].by = Told::WORN;
            }
        }
        let worn = Told {
            by: Told::WORN,
            group: 0,
            fixed: false,
        };
        told.resize(cells.len(), worn);
        settle(&f, fit, (cell, lo, size), finish, &mut cells, &mut told);
        let colour = |i: u32| model.items[i as usize].colour as u32;
        let grain = |i: u32| {
            let c = &model.colours[model.items[i as usize].colour];
            c.surface != Surface::Smooth
        };
        let small = |i: u32| fit.small[i as usize];
        let look = Look {
            colour: &colour,
            grain: &grain,
            small: &small,
        };
        let cuts: Vec<_> = (0..model.items.len())
            .filter(|i| model.items[*i].op == Op::Cut)
            .map(|i| (i, f.around_item(i)))
            .collect();
        let dug = |c: IVec3| {
            let p = ((c + lo).as_vec3() + 0.5) * cell;
            !wanted(c)
                || cuts
                    .iter()
                    .any(|(i, (a, b))| a.cmple(p + cell).all() && b.cmpge(p - cell).all() && f.lies(*i).distance(p) < cell * 0.3)
        };
        if clean >= 0.5 && walled.is_some() {
            let real = |t: &Told| t.by != Told::WORN && pictured(&model.items[t.by as usize]);
            tidy::even(&mut cells, &mut told, size, real, dug);
        }
        if clean >= 0.5 {
            tidy::shape(&mut cells, &mut told, size, &look, dug);
        }
        let was: HashMap<IVec3, Vec3> = covered.iter().map(|c| (c.0, Vec3::ZERO)).collect();
        let mut was = was;
        for c in cells.iter().filter(|_| !covered.is_empty()) {
            if let Some(w) = was.get_mut(&c.0) {
                *w = c.1.rgb;
            }
        }
        if let Some(b) = &model.body {
            features(&f, b, (cell, lo, size), finish, &mut cells, &mut told);
        }
        tidy::colours(&mut cells, &told, size, &look, clean);
        if let Some(n) = model.tones {
            tidy::fewer(&mut cells, n);
        }
        // Two skins in one place still look the same.
        if !covered.is_empty() {
            let now: HashMap<IVec3, Vec3> = cells.iter().filter(|c| was.contains_key(&c.0)).map(|c| (c.0, c.1.rgb)).collect();
            for c in &mut covered {
                if was.get(&c.0) == Some(&c.1.rgb)
                    && let Some(n) = now.get(&c.0)
                {
                    c.1.rgb = *n;
                }
            }
        }
    } else if let Some(n) = model.tones {
        tidy::fewer(&mut cells, n);
    }
    let alone = if under {
        crate::joints::dress(model, cell, &mut sheet, &mut cells, &mut covered)
    } else {
        vec![]
    };
    Voxels {
        cell,
        origin: lo.as_vec3() * cell,
        size,
        cells,
        under: covered,
        alone,
    }
}

/// One colour, only lighter or darker.
fn alike(a: Vec3, b: Vec3) -> bool {
    let of = |c: Vec3| c / c.max_element().max(1e-3);
    (of(a) - of(b)).abs().max_element() < 0.12
}

/// Fills every cell that clothes and hair go through: over what is there,
/// for they are outside. Cloth is two cells thick where there is room, so
/// that a slope is closed from every side, from far away too. Gives
/// the cells they fill.
fn sheets(
    body: impl Fn(u32, u32) -> bool,
    (worn, layers, cloth, soles): (&Mesh, &[u32], u32, &[u32]),
    garment: impl Fn(u32) -> Option<Garment>,
    cell: f32,
    lo: IVec3,
    within: &[(Vec3, Vec3)],
    cells: &mut Vec<(IVec3, Paint, u32)>,
) -> HashMap<IVec3, Sheet> {
    let mut sheet = HashMap::new();
    if worn.faces.is_empty() {
        return sheet;
    }
    // By cell: the outermost piece in it, how far out it is there, and which
    // corner and face.
    let mut own: HashMap<IVec3, ((u32, f32), usize, usize)> = HashMap::new();
    let mut lining: HashMap<IVec3, (usize, usize, IVec3)> = HashMap::new();
    // How light a colour is by cell and piece, the sum of all in it: single
    // hairs and folds are too fine to show.
    let mut light: HashMap<(IVec3, u32), Vec<(Vec3, f32, f32)>> = HashMap::new();
    let taken: HashSet<IVec3> = cells.iter().map(|c| c.0).collect();
    let wanted = |c: IVec3| {
        let mid = (c.as_vec3() + 0.5) * cell;
        within.is_empty() || within.iter().any(|(l, h)| l.cmple(mid).all() && mid.cmple(*h).all())
    };
    let mut under: HashMap<IVec3, (usize, usize)> = HashMap::new();
    for t in 0..worn.faces.len() {
        let at = worn.corners(t);
        let out = (at[1] - at[0]).cross(at[2] - at[0]).normalize_or_zero();
        let sole = layers.get(t).is_some_and(|l| soles.contains(l));
        if sole && out.y > -0.5 {
            continue;
        }
        let long = at[0].distance(at[1]).max(at[1].distance(at[2])).max(at[2].distance(at[0]));
        let n = ((long / (cell * 0.6)).ceil() as i32).clamp(1, 4096);
        for a in 0..=n {
            for b in 0..=n - a {
                let w = Vec3::new((n - a - b) as f32, a as f32, b as f32) / n as f32;
                let p = at[0] * w.x + at[1] * w.y + at[2] * w.z;
                let near = w.max_position();
                if sole {
                    let c = (p / cell + Vec3::Y * 0.5).floor().as_ivec3();
                    under.entry(c).or_insert((near, t));
                    continue;
                }
                let mut c = (p / cell).floor().as_ivec3();
                // A cell that the cloth only grazes is outside of it: the one
                // behind shows the cloth, or everything would be swollen.
                let depth = (p - (c.as_vec3() + 0.5) * cell).dot(out);
                if depth < -0.12 * cell {
                    let behind = ((p - out * (cell * 0.75)) / cell).floor().as_ivec3();
                    // Hair does not grow into a cheek.
                    if layers.get(t).is_none_or(|l| *l < cloth) || !taken.contains(&(behind - lo)) {
                        c = behind;
                    }
                }
                let from = c;
                if wanted(c) {
                    // The outermost, and of one sheet what goes through the
                    // cell's middle, so that a pattern stays even.
                    let v = p - (c.as_vec3() + 0.5) * cell;
                    let up = v.dot(out);
                    let far = (layers.get(t).copied().unwrap_or(0), up - (v - out * up).length());
                    let rgb = worn.paint[worn.faces[t][near] as usize].rgb;
                    let sums = light.entry((c, far.0)).or_default();
                    match sums.iter_mut().find(|s| alike(s.0, rgb)) {
                        Some(s) => (s.1, s.2) = (s.1 + rgb.max_element(), s.2 + 1.0),
                        None => sums.push((rgb, rgb.max_element(), 1.0)),
                    }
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
    let mut new = |c: IVec3, near: usize, t: usize| {
        let layer = layers.get(t).copied().unwrap_or(0);
        let (out, of) = (way(t), garment(layer));
        sheet.insert(c - lo, Sheet { layer, out, of });
        let mut paint = worn.paint[worn.faces[t][near] as usize];
        let sums = light.get(&(c, layers.get(t).copied().unwrap_or(0)));
        if let Some(s) = sums.and_then(|s| s.iter().find(|s| alike(s.0, paint.rgb))) {
            paint.rgb = (paint.rgb * (s.1 / s.2 / paint.rgb.max_element().max(1e-3))).min(Vec3::ONE);
        }
        (c - lo, paint, worn.part[t])
    };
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
    // What lies between two pieces has the colour of the inner one: a shoe
    // reaches down to its sole.
    for (c, (near, t, from)) in &mut lining {
        let layer = |t: usize| layers.get(t).copied().unwrap_or(0);
        if let Some(o) = own.get(&(*c * 2 - *from)).filter(|o| *c != *from && layer(o.2) != layer(*t)) {
            (*near, *t) = (o.1, o.2);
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
    if under.is_empty() {
        return sheet;
    }
    // The row on the ground is sole, right to the edge of the shoe over it.
    let under_at: HashSet<IVec3> = under.keys().copied().collect();
    let mut list: Vec<_> = under.into_iter().filter(|(c, _)| wanted(*c)).collect();
    list.sort_unstable_by_key(|o| o.0.to_array());
    // Nothing hangs out below it.
    let low = |c: IVec3| {
        let q = c + lo;
        let sole = |k: IVec3| under_at.contains(&k);
        let round = [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
        !sole(q) && round.iter().any(|s| sole(q + *s + IVec3::Y) || sole(q + *s + IVec3::Y * 2)) && !sole(q - IVec3::Y)
    };
    let low: Vec<bool> = cells.iter().map(|c| low(c.0)).collect();
    let mut gone = low.iter();
    cells.retain(|_| !*gone.next().unwrap_or(&false));
    let mut full: HashMap<IVec3, usize> = cells.iter().enumerate().map(|(i, c)| (c.0, i)).collect();
    for (c, (near, t)) in &list {
        match full.entry(*c - lo) {
            Entry::Occupied(e) => cells[*e.get()] = new(*c, *near, *t),
            Entry::Vacant(e) => {
                e.insert(cells.len());
                cells.push(new(*c, *near, *t));
            }
        }
    }
    for (c, (near, t)) in &list {
        for side in (0..9).map(|k| IVec3::new(k % 3 - 1, 0, k / 3 - 1)) {
            if let Some(i) = full.get(&(*c + side - lo)) {
                cells[*i] = new(*c + side, *near, *t);
            }
        }
    }
    sheet
}

/// A cell of a row that a group fills.
struct Filled {
    x: i32,
    /// Its place in the list of groups at this height.
    group: usize,
    d: f32,
    item: usize,
}

/// From the middle of a cell onto the surface, straight along the axis it
/// faces most: so an edge that runs along the grid stays on it.
fn onto(p: Vec3, n: Vec3, d: f32, cell: f32) -> Vec3 {
    let k = n.abs().max_position();
    let mut q = p;
    q[k] -= (d / n[k]).clamp(-cell, cell);
    q
}

/// For a cell in a wall thinner than itself: the place on the wall's outer
/// side and the way out there, when `q`, the nearest on its surface, is in the hollow or in no
/// place at all because both sides are as near.
fn outside(f: &Field, g: &Group, p: Vec3, q: Vec3, cell: f32) -> Option<(Vec3, Vec3)> {
    let cuts: Vec<usize> = g.items.iter().copied().filter(|i| f.model.items[*i].op == Op::Cut).collect();
    let hollow = |q: Vec3| cuts.iter().any(|i| f.lies(*i).distance(q).abs() < cell * 0.1);
    if cuts.is_empty() || !hollow(q) && f.at(g, q).d.abs() < cell * 0.1 {
        return None;
    }
    [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, Vec3::Y, Vec3::NEG_Y]
        .into_iter()
        .find_map(|s| {
            let far = p + s * cell;
            let d = f.at(g, far).d;
            let q = far - s * d;
            (d > 0.0 && !hollow(q) && f.at(g, q).d.abs() < cell * 0.1).then_some((q, s))
        })
}

/// Puts the shape first that one sees from outside where several share a
/// cell: a badge on a door, not the door.
fn outermost(f: &Field, level: &[(usize, &Group)], here: &mut [Filled], p: Vec3, cell: f32, fit: Option<&Fit>) {
    let thick = |item: usize| match fit.map(|f| &f.marks[item]) {
        Some(Mark::Thick(lo, hi, way, thin)) => Some((*lo, *hi, *way, *thin)),
        _ => None,
    };
    let mut top = 0;
    for i in 1..here.len() {
        let (a, g, h) = (&here[top], level[here[top].group].1, level[here[i].group].1);
        if h.clear && !g.clear || a.d < -1.3 * cell {
            continue;
        }
        let n = slope(f, g, p, cell);
        let q = onto(p, n, a.d, cell) + n * (cell * 0.03);
        let k = n.abs().max_position();
        // How far out it really goes, before it was made a voxel thick.
        let out = |b: (Vec3, Vec3, Vec3, f32)| if n[k] > 0.0 { b.1[k] } else { -b.0[k] };
        let (old, new) = (thick(a.item), thick(here[i].item));
        let top_out = old.map_or(q[k] * n[k].signum(), out);
        let over = match new {
            // Seen from its thin side it is a line, too fine to show.
            Some(b) if b.3 < 0.35 && b.2.dot(n).abs() < 0.5 => false,
            Some(b) => out(b) > top_out,
            None => {
                let mut q = q;
                q[k] = (top_out + cell * 0.02) * n[k].signum();
                f.at(h, q).d < 0.0
            }
        };
        let hidden = old.is_some_and(|b| b.3 < 0.35 && b.2.dot(n).abs() < 0.5);
        if over || hidden && !h.clear {
            top = i;
        }
    }
    here[..=top].rotate_right(1);
}

/// Draws lines and dots that no cell's middle would meet.
#[allow(clippy::too_many_arguments)]
fn thin(
    f: &Field,
    fit: &Fit,
    (cell, lo, size): (f32, IVec3, IVec3),
    finish: bool,
    wanted: &(impl Fn(IVec3) -> bool + Sync),
    cells: &mut Vec<(IVec3, Paint, u32)>,
    told: &mut Vec<Told>,
    mut covered: Option<&mut Vec<(IVec3, Paint, u32)>>,
) {
    if fit.dots.is_empty() && fit.lines.is_empty() {
        return;
    }
    let mut grid = Grid::new(size, cells);
    // Groups of more than thin lines.
    let solid: Vec<bool> = f
        .groups
        .iter()
        .map(|g| {
            g.items
                .iter()
                .any(|i| f.model.items[*i].op == Op::Add && !matches!(fit.marks[*i], Mark::Line))
        })
        .collect();
    let inside = |c: IVec3| c.cmpge(IVec3::ZERO).all() && c.cmplt(size).all();
    let mut home = vec![0usize; f.model.items.len()];
    for (k, g) in f.groups.iter().enumerate() {
        for i in &g.items {
            home[*i] = k;
        }
    }
    // What does not hang on the other lines comes first, on all cores.
    let jobs: Vec<&[crate::blocks::Line]> = fit.lines.chunks(32).collect();
    let felt = crate::mesh::spread(jobs, |lines| {
        let mut out = Vec::new();
        for line in lines {
            let (thick, k) = (line.thick, home[line.item]);
            let g = &f.groups[k];
            for (c, q) in crate::blocks::along(&line.through, cell) {
                let c = c - lo;
                if !inside(c) || !wanted(c) {
                    continue;
                }
                let hit = f.at(g, q);
                // Cut away here, or sunk into the shapes it is one with.
                if hit.d > cell * 0.25 || hit.d < -cell * (thick * 0.5 + 0.5) {
                    continue;
                }
                // On something bigger, a line this fine is no more than a
                // scratch, and a thicker one lies in its skin.
                let on = if thick < 0.5 { f.near(q, cell * 0.4) } else { vec![] };
                let mut under = None;
                if let Some(o) = on.iter().find(|o| **o != k && solid[**o]) {
                    if thick < 0.3 && !line.mass {
                        continue;
                    }
                    let o = &f.groups[*o];
                    let n = f.slope(o, q, cell * 0.25);
                    under = Some(((q - n * (f.at(o, q).d + cell * 0.4)) / cell).floor().as_ivec3() - lo);
                }
                let n = slope(f, g, q, cell);
                let p = q - n * hit.d;
                let (c0, by) = f.block(g, p, cell);
                let paint = if finish { f.finish_open(c0, p, n) } else { c0 };
                out.push((line, k, c, q, under, paint, by));
            }
        }
        out
    });
    for (line, k, mut c, q, under, paint, by) in felt.into_iter().flatten() {
        let g = &f.groups[k];
        if let Some(under) = under.filter(|_| grid.get(c).is_none()) {
            if inside(under) && wanted(under) && grid.get(under).is_some() {
                c = under;
            } else if line.mass {
                continue;
            }
        }
        let was = grid.get(c);
        if let Some(j) = was {
            let other = &f.groups[told[j].group as usize];
            let deep = other.items[0] != g.items[0] && f.at(other, q).d < -cell * (line.thick * 0.5 + if line.mass { 0.4 } else { 0.1 });
            if deep || g.clear && !other.clear {
                continue;
            }
        }
        let one = (c, paint, f.model.items[line.item].part as u32);
        let t = Told {
            by: by as u32,
            group: k as u32,
            fixed: true,
        };
        match was {
            Some(j) => {
                if let Some(v) = covered.as_deref_mut().filter(|_| cells[j].2 != one.2) {
                    v.push(cells[j]);
                }
                (cells[j], told[j]) = (one, t);
            }
            None => {
                grid.set(c, cells.len());
                cells.push(one);
                told.push(t);
            }
        }
    }
    for d in &fit.dots {
        let near = f.near(d.at, cell * 2.0);
        let Some(g) = near
            .into_iter()
            .map(|g| &f.groups[g])
            .find(|g| g.items.iter().any(|i| f.model.items[*i].part == d.part))
        else {
            continue;
        };
        let n = f.slope(g, d.at, cell * 0.25);
        let p = d.at - n * (f.at(g, d.at).d + cell * 0.3);
        let c = &f.model.colours[d.colour];
        let mut paint = Paint {
            rgb: c.rgb,
            rough: c.rough,
            metal: c.metal,
            glow: c.glow,
            clear: c.clear,
            surface: Surface::Smooth,
            coat: Vec3::ZERO,
            item: u32::MAX,
        };
        if finish {
            paint = f.finish_open(paint, p + n * (cell * 0.3), n);
        }
        let free = (1..=6).all(|k| f.whole(p + n * (cell * (0.35 + 0.25 * k as f32)), cell) > 0.0);
        // In the very middle it is on both sides.
        let twin = d.at.z.abs() < cell * 0.05;
        for side in if twin { &[-0.3f32, 0.3][..] } else { &[0.0] } {
            let at = ((p + Vec3::Z * *side * cell) / cell).floor().as_ivec3() - lo;
            let step = n.abs().max_position();
            let mut s = IVec3::ZERO;
            s[step] = n[step].signum() as i32;
            let mut found = grid.get(at).or_else(|| grid.get(at - s));
            // Where nothing really covers it, no voxel does either.
            for k in 1..=2 {
                found = grid.get(at + s * k).filter(|_| free).or(found);
            }
            if let Some(j) = found {
                (cells[j].1, told[j].fixed) = (paint, true);
            }
        }
    }
}

/// A person's eyes and brows in whole cells, the same on both sides: they
/// make a face, and are finer than most voxels.
fn features(
    f: &Field,
    body: &crate::body::Body,
    (cell, lo, size): (f32, IVec3, IVec3),
    finish: bool,
    cells: &mut [(IVec3, Paint, u32)],
    told: &mut [Told],
) {
    // Finer voxels show the real eyes, but still need the brows.
    if !(0.002..0.05).contains(&cell) {
        return;
    }
    let real = cell < 0.005;
    let m = f.model;
    let eyes = body.eyes(m);
    if eyes.is_empty() {
        return;
    }
    let grid = Grid::new(size, cells);
    let own = |i: usize| told[i].by == Told::WORN || m.items[told[i].by as usize].word == crate::body::WORD;
    // The outermost cell in front of a place, if it is the person's own.
    let skin = |p: Vec3, front: Vec3| {
        let k = front.abs().max_position();
        let mut step = IVec3::ZERO;
        step[k] = front[k].signum() as i32;
        let c = (p / cell).floor().as_ivec3() - lo;
        let hit = (-2..=3).rev().find_map(|n| grid.get(c + step * n).map(|i| (n, i)))?;
        (hit.0 <= 1 && own(hit.1)).then_some((hit.1, c + step * hit.0))
    };
    let iris = &m.colours[body.colours[2]];
    let one = |rgb: Vec3, rough: f32, p: Vec3, n: Vec3| {
        let c = Paint {
            rgb,
            rough,
            glow: iris.glow,
            ..Paint::default()
        };
        if finish { f.finish_open(c, p, n) } else { c }
    };
    let mut new: Vec<(usize, Paint)> = Vec::new();
    for e in &eyes {
        // Seen from afar an iris and its pupil are one dark spot.
        let dark = one(iris.rgb * if cell > 0.01 { 0.55 } else { 0.75 }, 0.2, e.at, e.front);
        let white = one(crate::body::WHITE, 0.3, e.at, e.front);
        let Some((i, mid)) = skin(e.at, e.front) else { continue };
        let side = |n: i32| {
            let k = e.out.abs().max_position();
            let mut s = IVec3::ZERO;
            s[k] = e.out[k].signum() as i32 * n;
            let p = ((mid + s + lo).as_vec3() + 0.5) * cell;
            skin(p, e.front).map(|s| s.0)
        };
        // The outer corner first, the inner one where there is room.
        if !real && cell < 0.0165 {
            new.extend(side(1).map(|i| (i, white)));
        }
        if !real && cell < 0.0105 {
            new.extend(side(-1).map(|i| (i, white)));
        }
        if real {
            // They keep each of their colours.
            let far = (0.014 / cell).ceil() as i32;
            for k in 0..(2 * far + 1).pow(3) {
                let n = 2 * far + 1;
                let q = mid + IVec3::new(k % n, k / n % n, k / n / n) - far;
                if let Some(j) = grid.get(q).filter(|j| own(*j)) {
                    new.push((j, cells[j].1));
                }
            }
        } else {
            new.push((i, dark));
        }
        let Some((line, colour)) = &e.brow else { continue };
        if cell > 0.017 {
            continue;
        }
        let ink = if finish {
            f.finish_open(*colour, line[1], e.front)
        } else {
            *colour
        };
        let inner = if cell < 0.0105 { -cell * 1.6 } else { -cell * 0.6 };
        for (_, p) in crate::blocks::along(line, cell) {
            // Two brows, not one across the nose.
            if let Some((i, at)) = skin(p, e.front).filter(|_| (p - e.at).dot(e.out) > inner)
                && at.y > mid.y
            {
                new.push((i, ink));
            }
        }
    }
    for (i, p) in new {
        cells[i].1 = p;
        told[i].fixed = true;
    }
}

/// Gives cells back to the ground they lie on: the rim of a hole, which one
/// sees from outside, not from in the hole; and fine lines that would cover
/// most of a narrow piece once they are a cell wide.
fn settle(f: &Field, fit: &Fit, (cell, lo, size): (f32, IVec3, IVec3), finish: bool, cells: &mut [(IVec3, Paint, u32)], told: &mut [Told]) {
    let m = f.model;
    let mut fine: HashMap<(u32, usize), usize> = HashMap::new();
    let mut all: HashMap<u32, usize> = HashMap::new();
    let item = |t: &Told| (t.by != Told::WORN).then(|| &m.items[t.by as usize]);
    let is_fine = |t: &Told| t.by != Told::WORN && fit.fine[t.by as usize];
    for t in told.iter() {
        *all.entry(t.group).or_default() += 1;
        if let Some(i) = item(t).filter(|_| is_fine(t)) {
            *fine.entry((t.group, i.line)).or_default() += 1;
        }
    }
    let cut = |t: &Told| item(t).is_some_and(|i| i.op == Op::Cut);
    if fine.is_empty() && !told.iter().any(&cut) {
        return;
    }
    let grid = Grid::new(size, cells);
    let sides = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
    let mut lost = vec![false; cells.len()];
    for (i, t) in told.iter().enumerate() {
        let Some(it) = item(t) else { continue };
        lost[i] = if t.fixed {
            // Paint put there on purpose.
            false
        } else if is_fine(t) {
            fine[&(t.group, it.line)] * 5 > all[&t.group]
        } else if it.op == Op::Cut {
            sides.iter().any(|s| {
                let q = cells[i].0 + *s;
                grid.get(q).is_none() && f.lies(t.by as usize).distance(((q + lo).as_vec3() + 0.5) * cell) > cell * 0.2
            })
        } else {
            false
        };
    }
    // From the edges inward, each like the most of those beside it.
    for _ in 0..3 {
        let mut new: Vec<(usize, Paint, u32)> = Vec::new();
        for i in (0..cells.len()).filter(|i| lost[*i]) {
            let mut best: Vec<(u32, usize, usize)> = Vec::new();
            for k in (0..27).filter(|k| *k != 13) {
                let s = IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1);
                let near = 4 - s.abs().element_sum() as usize;
                let Some(j) = grid.get(cells[i].0 + s) else { continue };
                if lost[j] || cut(&told[j]) || told[j].fixed || told[j].group != told[i].group {
                    continue;
                }
                match best.iter_mut().find(|b| b.0 == told[j].by) {
                    Some(b) => b.1 += near,
                    None => best.push((told[j].by, near, j)),
                }
            }
            if let Some(b) = best.iter().max_by_key(|b| (b.1, b.0)) {
                new.push((i, cells[b.2].1, b.0));
            }
        }
        if new.is_empty() {
            break;
        }
        for (i, p, by) in new {
            cells[i].1 = p;
            told[i].by = by;
            lost[i] = false;
        }
    }
    // All of it was lines: then it shows the shape they are drawn on.
    for i in 0..cells.len() {
        if !lost[i] || !is_fine(&told[i]) {
            continue;
        }
        let p = ((cells[i].0 + lo).as_vec3() + 0.5) * cell;
        let g = &f.groups[told[i].group as usize];
        let own = g
            .items
            .iter()
            .filter(|k| m.items[**k].op == Op::Add && m.items[**k].part == cells[i].2 as usize);
        let far = |k: usize| m.items[k].shape.distance(m.items[k].back.transform_point3(p)) * m.items[k].stretch;
        let Some(k) = own.copied().min_by(|a, b| far(*a).total_cmp(&far(*b))) else {
            continue;
        };
        let c = f.item_paint(k, p, cell);
        cells[i].1 = if finish { f.finish_open(c, p, slope(f, g, p, cell)) } else { c };
        told[i].by = k as u32;
    }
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
fn march<'m>(
    f: &Field,
    g: &Group,
    group: usize,
    (cell, tidy): (f32, bool),
    mark: &impl Fn(usize) -> &'m Mark,
    at: &impl Fn(i32) -> Vec3,
    end: i32,
    stretches: &[(f32, f32)],
    row: &mut Vec<Filled>,
) {
    // Thin things may slip between the middles of cells.
    // A real thing has thin and thick places.
    let varied = |i: &usize| f.model.items[*i].op == Op::Cut || pictured(&f.model.items[*i]);
    let slips = g.thin < cell * 1.2 || tidy && g.items.iter().any(varied);
    let more = if slips && !tidy {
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
        let (mut d, item) = (hit.d - more, hit.item);
        if tidy && matches!(mark(item), Mark::Line) && d < cell {
            // Drawn later, as a line.
            x += 1;
            continue;
        }
        if tidy && slips && d >= 0.0 && d < cell * 0.5 && !matches!(mark(item), Mark::Rod) && f.model.items[item].shape.letters().is_none()
        {
            // How thick it is just here: felt from half a cell inside it.
            let e = (d * 0.5).clamp(cell * 0.03, cell * 0.25);
            let n = f.slope(g, at(x), e);
            let thick = cell * 0.5 - f.at(g, at(x) - n * (d + cell * 0.5)).d;
            if d < (cell * 1.12 - thick) * 0.5 {
                d = -cell * 1e-3;
            }
        }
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
    faces(&v.cells, v.origin, cell)
}

/// Cells (each with its colour and part) as visible cubes; cell 0,0,0
/// begins at `origin`.
pub fn faces(cells: &[(IVec3, Paint, u32)], origin: Vec3, cell: f32) -> Mesh {
    let full: HashMap<IVec3, (bool, u32)> = cells.iter().map(|c| (c.0, (c.1.clear > 0.0, c.2))).collect();
    let mut m = Mesh::default();
    for (at, paint, part) in cells {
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
                m.at.push(origin + (mid + q) * cell);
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
