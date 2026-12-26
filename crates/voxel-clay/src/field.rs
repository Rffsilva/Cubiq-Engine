//! The whole model as one distance, with its colours.

use std::sync::atomic::{AtomicU32, Ordering};

use glam::{IVec3, Vec3};

use crate::model::*;
use crate::noise;
use crate::shape::Shape;

/// What a place on the surface is made of. sRGB, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub rgb: Vec3,
    pub rough: f32,
    pub metal: f32,
    pub glow: f32,
    /// How much light goes through: 0 solid, 1 not there.
    pub clear: f32,
    /// What it feels like: engines with textures can show it.
    pub surface: Surface,
    /// Hair on it: how wide a lock is, how long, how flat. No fur: 0.
    pub coat: Vec3,
    /// The item that gave it, for wear that keeps to some.
    pub item: u32,
}

impl Default for Paint {
    fn default() -> Self {
        Paint {
            rgb: Vec3::splat(0.7),
            rough: 0.75,
            metal: 0.0,
            glow: 0.0,
            clear: 0.0,
            surface: Surface::Smooth,
            coat: Vec3::ZERO,
            item: u32::MAX,
        }
    }
}

impl Paint {
    pub fn mix(self, b: Paint, t: f32) -> Paint {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Paint {
            rgb: self.rgb.lerp(b.rgb, t),
            rough: l(self.rough, b.rough),
            metal: l(self.metal, b.metal),
            glow: l(self.glow, b.glow),
            clear: l(self.clear, b.clear),
            surface: if t < 0.5 { self.surface } else { b.surface },
            item: if t < 0.5 { self.item } else { b.item },
            // Fur ends where another surface begins.
            coat: match (self.coat.x > 0.0, b.coat.x > 0.0) {
                (true, true) => self.coat.lerp(b.coat, t),
                _ if t < 0.5 => self.coat,
                _ => b.coat,
            },
        }
    }
}

/// Shapes worked out together: they blend into or cut each other.
#[derive(Clone, Debug)]
pub struct Group {
    pub items: Vec<usize>,
    pub lo: Vec3,
    pub hi: Vec3,
    /// Its thinnest shape.
    pub thin: f32,
    pub detail: f32,
    /// All its shapes are of one part.
    pub alone: bool,
    /// All its shapes let light through.
    pub clear: bool,
    /// Size of the faces or voxels it is made of: finer patterns are drawn
    /// larger. 0 when it is felt exactly.
    pub least: f32,
    /// Room its box keeps around the shapes.
    pad: f32,
    /// Strokes that are left out for now: the faces get them later.
    pub skip: Vec<usize>,
    steps: Vec<Step>,
    grid: Option<Grid>,
}

/// Which steps can be felt in each cell of a grid over a big group.
#[derive(Clone, Debug)]
struct Grid {
    lo: Vec3,
    cell: Vec3,
    n: usize,
    lists: Vec<Vec<u32>>,
}

/// A box around some groups: one of them, or two smaller boxes.
#[derive(Clone, Debug)]
struct Branch {
    lo: Vec3,
    hi: Vec3,
    next: Result<usize, (usize, usize)>,
}

impl Group {
    fn clone_steps(&self) -> Group {
        Group {
            grid: None,
            ..self.clone()
        }
    }

    fn near(&self, p: Vec3) -> Walk<'_> {
        let list = self.grid.as_ref().and_then(|g| {
            let c = ((p - g.lo) / g.cell).floor();
            let n = g.n as f32;
            (c.min_element() >= 0.0 && c.max_element() < n)
                .then(|| g.lists[(c.z as usize * g.n + c.y as usize) * g.n + c.x as usize].as_slice())
        });
        Walk {
            steps: &self.steps,
            list,
            at: 0,
        }
    }
}

struct Walk<'a> {
    steps: &'a [Step],
    list: Option<&'a [u32]>,
    at: usize,
}

impl<'a> Walk<'a> {
    fn step(&mut self) -> Option<&'a Step> {
        let i = match self.list {
            Some(l) => *l.get(self.at)? as usize,
            None => self.at,
        };
        self.at += 1;
        self.steps.get(i)
    }

    /// Goes on after step `end`.
    fn past(&mut self, end: usize) {
        match self.list {
            Some(l) => {
                while l.get(self.at).is_some_and(|i| *i as usize <= end) {
                    self.at += 1;
                }
            }
            None => self.at = end + 1,
        }
    }
}

/// A group's shapes in order, with kit pieces worked out on their own.
#[derive(Clone, Debug)]
enum Step {
    Item(usize),
    /// Start of a piece: its box, how it joins, and where it ends.
    In(Vec3, Vec3, f32, usize),
    Out(f32),
}

/// What stands around a place, each from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    /// Light kept away, near and far.
    pub hid: f32,
    /// Deep in a corner.
    pub corner: f32,
    /// Out on a ridge.
    pub ridge: f32,
    /// Right beside something that stands up: where dirt stays.
    pub tight: f32,
    /// For wear: low between other surfaces, out on an edge, and under a
    /// ledge that water drips from.
    pub low: f32,
    pub out: f32,
    pub drip: f32,
    /// Metres to the nearest sharp edge, where one is close by, how much of
    /// the way out is shut right here, as in a groove, and the finest that
    /// can be shown. Felt for each dot, not spread over a face.
    pub rim: Option<f32>,
    pub pit: f32,
    pub least: f32,
}

impl Around {
    pub fn mix(all: [Around; 3], w: [f32; 3]) -> Around {
        let f = |v: fn(&Around) -> f32| all.iter().zip(w).map(|(a, w)| v(a) * w).sum::<f32>();
        Around {
            hid: f(|a| a.hid),
            corner: f(|a| a.corner),
            ridge: f(|a| a.ridge),
            tight: f(|a| a.tight),
            low: f(|a| a.low),
            out: f(|a| a.out),
            drip: f(|a| a.drip),
            ..Around::default()
        }
    }
}

pub struct Field<'a> {
    pub model: &'a Model,
    pub groups: Vec<Group>,
    pub lo: Vec3,
    pub hi: Vec3,
    pub size: f32,
    boxes: Vec<(Vec3, Vec3)>,
    /// Bounds of each part's own shapes, and how far they reach from the joint.
    parts: Vec<(Vec3, Vec3, f32)>,
    round: f32,
    wobble: f32,
    detail: f32,
    /// How grain and boards lie on each item.
    lie: Vec<crate::grain::Lie>,
    /// Which way fur lies.
    coat: crate::coat::Coat,
    /// Strokes laid onto the skin they press, by item.
    laid: Vec<Option<Item>>,
    /// How thin each shape is, as it lies there.
    slim: Vec<f32>,
    /// Lines and paint are at least this wide, so that they never break up:
    /// a little more than a voxel, a dot of a picture or a thousandth of
    /// the model.
    least: f32,
    /// Painted edges are this soft: a dot of a picture.
    soft: f32,
    /// Bumps lower than this are left out: they would only make a flat side
    /// of voxels ragged. 0 but for tidy voxels.
    pub calm: f32,
    /// Size of the voxels that wear is shown in, 0 without.
    pub grid: f32,
    tree: Vec<Branch>,
    /// Distances on a coarse grid, worked out where they are asked for.
    coarse: std::sync::OnceLock<Vec<AtomicU32>>,
}

/// Lines and inlays find a skin this far off, as a share of the model.
const LINE_REACH: f32 = 0.15;

/// Takes out stops that lie between their neighbours anyway: each one costs
/// time wherever the line is felt.
fn few_stops(stops: &mut Vec<crate::shape::Stop>, off: f32) {
    let old = std::mem::take(stops);
    let mut from = 0;
    stops.push(old[0]);
    while from + 1 < old.len() {
        let fits = |to: usize| {
            let (a, b) = (old[from], old[to]);
            let way = b.at - a.at;
            old[from + 1..to].iter().all(|s| {
                let t = (s.at - a.at).dot(way) / way.length_squared().max(1e-12);
                (0.0..=1.0).contains(&t)
                    && (a.at + way * t).distance(s.at) < off
                    && (a.thin + (b.thin - a.thin) * t - s.thin).abs() < s.thin * 0.1
                    && (a.wide + (b.wide - a.wide) * t - s.wide).abs() < a.wide.max(b.wide) * 0.04
                    && s.side.dot(a.side) > 0.995
            }) && b.side.dot(a.side) > 0.995
        };
        let mut to = from + 1;
        while to + 1 < old.len() && fits(to + 1) {
            to += 1;
        }
        stops.push(old[to]);
        from = to;
    }
}

/// What strokes that cross have lifted and pressed so far: two lines, or two
/// shapes of one drawing, are no higher where they meet.
#[derive(Default)]
pub struct Pressed(f32, f32);

impl Pressed {
    /// How much a stroke adds to what is there.
    pub fn more(&mut self, lay: Lay, by: f32) -> f32 {
        if !matches!(lay, Lay::Line | Lay::Stamp) {
            return by;
        }
        let (most, by, way) = if by > 0.0 {
            (&mut self.0, by, 1.0)
        } else {
            (&mut self.1, -by, -1.0)
        };
        let more = (by - *most).max(0.0);
        *most += more;
        more * way
    }
}

/// Four feelers in a corner-wise star tell a slope.
const STAR: [Vec3; 4] = [
    Vec3::new(1.0, -1.0, -1.0),
    Vec3::new(-1.0, -1.0, 1.0),
    Vec3::new(-1.0, 1.0, -1.0),
    Vec3::new(1.0, 1.0, 1.0),
];

/// Which way a sheet looks that is thinner than its waves are long.
pub fn sheet_axis(it: &Item, wave: f32) -> Option<Vec3> {
    let (lo, hi) = it.shape.bounds();
    let m = &it.frame.matrix3;
    let axes = [Vec3::from(m.x_axis), Vec3::from(m.y_axis), Vec3::from(m.z_axis)];
    let k = (0..3).min_by(|a, b| ((hi - lo)[*a] * axes[*a].length()).total_cmp(&((hi - lo)[*b] * axes[*b].length())))?;
    ((hi - lo)[k] * axes[k].length() < wave * 1.5).then(|| axes[k].normalize_or_zero())
}

/// A place in a shape's own frame, in the middle between the sides of the
/// sheet that is thin along `thin`: both sides have the same waves.
fn across_sheet(it: &Item, q: Vec3, thin: Vec3) -> Vec3 {
    let n = it.back.transform_vector3(thin).normalize_or_zero();
    q - n * q.dot(n)
}

/// Height (-1 to 1) and tint of a surface at a place.
fn relief(s: Surface, p: Vec3, run: Option<usize>) -> (f32, f32) {
    match s {
        Surface::Corrugated => {
            // Its waves lie across the way the ridges run: up, or as told.
            let across = match run {
                Some(0) => p.z + p.y,
                Some(2) => p.x + p.y,
                _ => p.x + p.z,
            };
            let h = (across * std::f32::consts::TAU).sin();
            (h, h * 0.22)
        }
        Surface::Smooth => (0.0, 0.0),
        Surface::Rough => {
            let n = noise::rough(p, 11);
            (n, n * 0.25)
        }
        Surface::Bricks => {
            let row = (p.y * 2.0).floor();
            let u = p.x + p.z + if row.rem_euclid(2.0) < 1.0 { 0.5 } else { 0.0 };
            let (fu, fv) = (u - u.floor(), p.y * 2.0 - row);
            let g = (0.5 - (fu - 0.5).abs()).min((0.5 - (fv - 0.5).abs()) * 0.5);
            let h = -(1.0 - (g * 12.0).min(1.0));
            (h, h * 0.45 + (noise::hash1(row * 7.3 + u.floor()) - 0.5) * 0.4)
        }
        Surface::Hammered => {
            let (a, _, _) = noise::cells(p, 13);
            let h = a.min(1.0) - 0.6;
            (h, h * 0.15)
        }
        Surface::Cloth => {
            let n = (p.x * 9.0).sin() * (p.y * 9.0).sin();
            (n * 0.5 + noise::smooth(p * 0.8, 51), n * 0.08 + noise::smooth(p, 52) * 0.1)
        }
        deep => (0.0, crate::deep::broad(deep, p)),
    }
}

pub struct Hit {
    pub d: f32,
    /// The shape that is felt here.
    pub item: usize,
}

impl<'a> Field<'a> {
    pub fn new(model: &'a Model) -> Field<'a> {
        Field::shown(model, |_| (0.0, 0.0))
    }

    /// Made to be shown in cells or dots of a size. `show` gets the size of
    /// the model and says how wide lines and paint are at least, and how
    /// soft painted edges are.
    pub fn shown(model: &'a Model, show: impl Fn(f32) -> (f32, f32)) -> Field<'a> {
        let st = &model.style;
        let boxes: Vec<(Vec3, Vec3)> = model.items.iter().map(|i| i.bounds()).collect();
        let mut parts = vec![(Vec3::MAX, Vec3::MIN, 0.0f32); model.parts.len()];
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for (i, b) in model.items.iter().zip(&boxes) {
            if i.op != Op::Add {
                continue;
            }
            let p = &mut parts[i.part];
            p.0 = p.0.min(b.0);
            p.1 = p.1.max(b.1);
            lo = lo.min(b.0);
            hi = hi.max(b.1);
        }
        for (p, m) in parts.iter_mut().zip(&model.parts) {
            let j = m.joint();
            p.2 = (p.1 - j).abs().max((j - p.0).abs()).length().max(1e-4);
        }
        let size = (hi - lo).max_element().max(1e-6);
        let (least, soft) = show(size);
        // Which group a part's shapes start in: melting parts join their parent.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut root: Vec<usize> = (0..model.parts.len()).collect();
        for i in 0..model.parts.len() {
            if let (Some(p), true) = (model.parts[i].parent, model.parts[i].melt > 0.0) {
                root[i] = root[p];
            }
        }
        let melted: Vec<bool> = (0..root.len())
            .map(|i| root.iter().enumerate().any(|(j, r)| j != i && *r == root[i]))
            .collect();
        for r in 0..model.parts.len() {
            let mine: Vec<usize> = (0..model.items.len()).filter(|&i| root[model.items[i].part] == r).collect();
            if mine.is_empty() {
                continue;
            }
            // Up to the last cut or paint everything belongs together.
            let last = mine.iter().rposition(|&i| model.items[i].op != Op::Add).map_or(0, |i| i + 1);
            let last = if melted[r] {
                mine.iter()
                    .rposition(|&i| model.items[i].blend > 0.0 || model.parts[model.items[i].part].melt > 0.0)
                    .map_or(last, |i| last.max(i + 1))
            } else {
                last
            };
            let mut cur: Vec<usize> = mine[..last].to_vec();
            for &i in &mine[last..] {
                if model.items[i].blend <= 0.0 && !cur.is_empty() {
                    groups.push(std::mem::take(&mut cur));
                }
                cur.push(i);
            }
            groups.push(cur);
        }
        let coat = crate::coat::Coat::new(model, &parts);
        let lie = (0..model.items.len())
            .map(|k| {
                let i = &model.items[k];
                let mid = match &i.shape {
                    Shape::Tube { stops, .. } => stops[stops.len() / 2].at,
                    s => (s.bounds().0 + s.bounds().1) * 0.5,
                };
                let mid = i.frame.transform_point3(mid);
                let way = coat.way(model, k, mid);
                crate::grain::Lie::new(i, &model.colours[i.colour], i.back.transform_vector3(way))
            })
            .collect();
        let mut f = Field {
            model,
            groups: vec![],
            lo,
            hi,
            size,
            boxes,
            parts,
            round: st.get("round") * size,
            wobble: st.get("wobble") * size,
            detail: st.get("detail"),
            lie,
            coat,
            laid: vec![None; model.items.len()],
            slim: model.items.iter().map(|i| i.shape.thinnest()).collect(),
            least,
            soft,
            calm: 0.0,
            grid: 0.0,
            tree: vec![],
            coarse: Default::default(),
        };
        for g in groups {
            let adds = || g.iter().filter(|&&i| model.items[i].op == Op::Add);
            if adds().count() == 0 {
                continue;
            }
            let (mut a, mut b, mut thin, mut pad, mut detail) = (Vec3::MAX, Vec3::MIN, f32::MAX, 0.0f32, 1.0f32);
            for &i in adds() {
                let it = &model.items[i];
                a = a.min(f.boxes[i].0);
                b = b.max(f.boxes[i].1);
                let t = it.shape.thinnest() * it.stretch;
                thin = thin.min(if it.hollow > 0.0 { it.hollow } else { model.wall(i).unwrap_or(t) });
                let c = &model.colours[it.colour];
                pad = pad.max(it.blend * 0.3 + c.depth * f.detail);
                detail = detail.max(model.parts[it.part].detail);
            }
            for &i in &g {
                if let Op::Press(by) = model.items[i].op {
                    pad = pad.max(by);
                }
            }
            let pad = Vec3::splat(pad + f.wobble * 1.5 + f.round.min(thin) * 0.4 + size * 1e-3);
            let steps = f.steps(&g);
            let alone = g.iter().all(|i| model.items[*i].part == model.items[g[0]].part);
            let clear = adds().all(|i| model.colours[model.items[*i].colour].clear > 0.0);
            f.groups.push(Group {
                items: g,
                lo: a - pad,
                hi: b + pad,
                thin,
                detail,
                alone,
                clear,
                least: 0.0,
                pad: pad.x,
                skip: vec![],
                steps,
                grid: None,
            });
            f.lay();
            f.part_thin();
        }
        let mut all: Vec<usize> = (0..f.groups.len()).collect();
        if !all.is_empty() {
            f.halve(&mut all);
        }
        f
    }

    /// Thin shapes with faces of their own leave the newest group, with the
    /// paint and strokes laid on them, when they neither blend with others
    /// nor are cut. Then what is left is divided.
    fn part_thin(&mut self) {
        let last = self.groups.len() - 1;
        let m = self.model;
        let g = &self.groups[last];
        let adds = g.items.iter().filter(|i| m.items[**i].op == Op::Add).count();
        let bent = self.round > 0.0 || self.wobble > 0.0 || m.style.get("facets") > 0.0;
        let real = |i: usize| m.items[i].shape.is_pictured();
        if adds < 2 || bent && !g.items.iter().any(|i| real(*i)) {
            return self.divide();
        }
        let joins = |i: usize| m.items[i].blend > 0.0 || m.parts[m.items[i].part].melt > 0.0;
        let meets = |a: usize, b: usize, room: f32| {
            let (p, q) = (&self.boxes[a], &self.boxes[b]);
            (p.0 - room).cmple(q.1).all() && (p.1 + room).cmpge(q.0).all()
        };
        let mut left = adds;
        let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
        for (at, &i) in g.items.iter().enumerate() {
            if left < 2 || m.items[i].op != Op::Add || joins(i) || !real(i) && (bent || !crate::exact::is_thin(&m.items[i])) {
                continue;
            }
            let free = g.items.iter().enumerate().all(|(k, &j)| {
                let o = &m.items[j];
                k == at
                    || match o.op {
                        Op::Add => !joins(j) || !meets(i, j, o.blend.max(m.parts[o.part].melt)),
                        // Their faces are cut one by one.
                        _ if real(i) => true,
                        Op::Cut => k < at || !meets(i, j, o.blend),
                        Op::Keep => k < at,
                        _ => true,
                    }
            });
            if free {
                let on = g.items[at + 1..].iter().copied().filter(|&j| match m.items[j].op {
                    Op::Add => false,
                    Op::Keep => real(i) && m.items[i].within.starts_with(&m.items[j].within),
                    Op::Cut => real(i) && meets(i, j, 0.0) && m.items[i].within.starts_with(&m.items[j].within),
                    _ => meets(i, j, self.least + m.items[j].blend),
                });
                out.push((i, std::iter::once(i).chain(on).collect()));
                left -= 1;
            }
        }
        if out.is_empty() {
            return self.divide();
        }
        let old = self.groups.remove(last);
        let rest: Vec<usize> = old.items.iter().copied().filter(|i| !out.iter().any(|o| o.0 == *i)).collect();
        for items in std::iter::once(rest).chain(out.into_iter().map(|o| o.1)) {
            let (mut a, mut b, mut thin) = (Vec3::MAX, Vec3::MIN, f32::MAX);
            for &i in items.iter().filter(|i| m.items[**i].op == Op::Add) {
                a = a.min(self.boxes[i].0);
                b = b.max(self.boxes[i].1);
                let it = &m.items[i];
                thin = thin.min(if it.hollow > 0.0 {
                    it.hollow
                } else if let Some(wall) = m.wall(i) {
                    wall
                } else {
                    it.shape.thinnest() * it.stretch
                });
            }
            let adds = || items.iter().map(|i| &m.items[*i]).filter(|i| i.op == Op::Add);
            let clear = adds().all(|i| m.colours[i.colour].clear > 0.0);
            let alone = items.iter().all(|i| m.items[*i].part == m.items[items[0]].part);
            let steps = self.steps(&items);
            self.groups.push(Group {
                lo: a - old.pad,
                hi: b + old.pad,
                thin,
                alone,
                clear,
                steps,
                items,
                ..old.clone()
            });
            self.divide();
        }
    }

    /// Lists for each corner of the newest group what can be felt there, so
    /// that hundreds of shapes cost no more than a few.
    fn divide(&mut self) {
        let g = &self.groups[self.groups.len() - 1];
        if g.steps.len() < 24 {
            return;
        }
        let soft = self.soften(g) * 1.5;
        // How far each step joins, its piece's join counted in.
        let mut reach = vec![0.0f32; g.steps.len()];
        let mut open: Vec<f32> = Vec::new();
        for (i, s) in g.steps.iter().enumerate() {
            match s {
                Step::In(_, _, k, _) => open.push(k.max(soft)),
                Step::Out(_) => {
                    open.pop();
                }
                Step::Item(j) => {
                    let it = &self.model.items[*j];
                    let k = it.blend.max(self.model.parts[it.part].melt).max(soft);
                    reach[i] = open.iter().fold(k, |a, b| a.max(*b)) + self.size * 0.01 + self.least;
                }
            }
        }
        // What comes later may join what it finds here from farther off.
        let mut later = 0.0f32;
        for r in reach.iter_mut().rev() {
            let own = *r;
            *r += later * 1.25;
            later = later.max(own);
        }
        let split = |lo: Vec3, cell: Vec3, n: usize, from: &(dyn Fn(usize, usize, usize) -> Vec<u32> + Sync)| {
            let r = cell.length() * 0.5;
            let rows: Vec<(usize, usize)> = (0..n * n).map(|i| (i / n, i % n)).collect();
            crate::mesh::spread(rows.chunks(n).collect(), |row| {
                let mut out = Vec::new();
                for (z, y) in row {
                    for x in 0..n {
                        let mid = lo + (Vec3::new(x as f32, *y as f32, *z as f32) + 0.5) * cell;
                        let all = from(x, *y, *z);
                        let mut here = g.clone_steps();
                        here.grid = Some(Grid {
                            lo: mid - cell,
                            cell: cell * 2.0,
                            n: 1,
                            lists: vec![all.clone()],
                        });
                        // Rough surfaces are felt at 0.8 of their distance.
                        let hit = self.at(&here, mid);
                        let d = hit.d.max(0.0) * 1.15 / 0.8;
                        out.push(
                            all.into_iter()
                                .filter(|i| {
                                    let Step::Item(j) = &g.steps[*i as usize] else { return true };
                                    let (a, b) = self.boxes[*j];
                                    let far = (a - mid).max(mid - b).max(Vec3::ZERO).length();
                                    match self.model.items[*j].op {
                                        Op::Add => *j == hit.item || d > 1e6 || far < d + r * 2.3 + reach[*i as usize],
                                        Op::Keep => true,
                                        _ => far < r * 1.05 + reach[*i as usize],
                                    }
                                })
                                .collect::<Vec<u32>>(),
                        );
                    }
                }
                out
            })
            .concat()
        };
        let size = g.hi - g.lo;
        let every: Vec<u32> = (0..g.steps.len() as u32).collect();
        let rough = split(g.lo, size / 8.0, 8, &|_, _, _| every.clone());
        let lists = split(g.lo, size / 32.0, 32, &|x, y, z| rough[(z / 4 * 8 + y / 4) * 8 + x / 4].clone());
        let grid = Grid {
            lo: g.lo,
            cell: size / 32.0,
            n: 32,
            lists,
        };
        let last = self.groups.len() - 1;
        self.groups[last].grid = Some(grid);
    }

    /// Strokes that raise or dent need not be placed exactly: every bit of
    /// them slides to the nearest skin of the newest group.
    fn lay(&mut self) {
        let g = self.groups[self.groups.len() - 1].clone();
        let m = self.model;
        let mut bare = g.clone();
        bare.steps
            .retain(|s| !matches!(s, Step::Item(i) if matches!(m.items[*i].op, Op::Press(_))));
        let lines = |i: &usize| m.items[*i].lay != Lay::No;
        if bare.steps.len() == g.steps.len() && !g.items.iter().any(lines) {
            return;
        }
        // Leaving steps out moves the ends of the pieces.
        let mut open = Vec::new();
        for i in 0..bare.steps.len() {
            match bare.steps[i] {
                Step::In(..) => open.push(i),
                Step::Out(_) => {
                    if let Some(j) = open.pop()
                        && let Step::In(_, _, _, e) = &mut bare.steps[j]
                    {
                        *e = i;
                    }
                }
                Step::Item(_) => {}
            }
        }
        let e = self.size * 2e-4;
        let slide = |p: Vec3, far: f32| {
            let mut q = p;
            for _ in 0..5 {
                let d = self.at(&bare, q).d;
                if d.abs() > far {
                    return p;
                }
                q -= self.slope(&bare, q, e) * d * 0.9;
            }
            if (q - p).length() < far { q } else { p }
        };
        let mut done = Vec::new();
        for &i in &g.items {
            let it = &m.items[i];
            match it.lay {
                Lay::Line => {
                    done.push((i, self.run(&bare, it, e)));
                    continue;
                }
                Lay::Inlay => {
                    done.push((i, self.sink(&bare, it)));
                    continue;
                }
                Lay::Stamp => {
                    done.push((i, it.clone()));
                    continue;
                }
                Lay::No => {}
            }
            if !matches!(it.op, Op::Press(_)) {
                continue;
            }
            let mut new = it.clone();
            let far = (self.slim[i] * it.stretch * 4.0).max(self.size * 0.03);
            if let Shape::Tube { stops, .. } = &mut new.shape {
                // How far each stop slid, evened out along the stroke.
                let mut way: Vec<Vec3> = stops
                    .iter()
                    .map(|s| {
                        let p = it.frame.transform_point3(s.at);
                        slide(p, far) - p
                    })
                    .collect();
                for _ in 0..4 {
                    let old = way.clone();
                    for i in 0..old.len() {
                        let (a, b) = (old[i.saturating_sub(1)], old[(i + 1).min(old.len() - 1)]);
                        way[i] = old[i] * 0.5 + (a + b) * 0.25;
                    }
                }
                for (s, w) in stops.iter_mut().zip(way) {
                    s.at = it.back.transform_point3(it.frame.transform_point3(s.at) + w);
                }
            } else {
                let mid = it.frame.transform_point3(Vec3::ZERO);
                let mut f = it.frame;
                f.translation += glam::Vec3A::from(slide(mid, far) - mid);
                new.place(f);
            }
            done.push((i, new));
        }
        for (i, new) in done {
            self.boxes[i] = new.bounds();
            self.slim[i] = new.shape.thinnest();
            self.laid[i] = Some(new);
        }
    }

    /// A line laid onto the skin of a group: a flat band that goes deep
    /// enough to be felt a little beside the skin too.
    fn run(&self, bare: &Group, it: &Item, e: f32) -> Item {
        let mut new = it.clone();
        let far = self.size * LINE_REACH;
        // The nearest skin, and which way it faces.
        let slide = |p: Vec3| {
            let mut q = p;
            for _ in 0..16 {
                let d = self.at(bare, q).d;
                if d.abs() < e * 0.5 {
                    break;
                }
                q -= self.slope(bare, q, e) * d * 0.9;
            }
            ((q - p).length() <= far && self.at(bare, q).d.abs() < e * 8.0).then_some(q)
        };
        let Shape::Tube { stops, flat } = &mut new.shape else { return new };
        let own = |s: &crate::shape::Stop| (s.wide * it.stretch).max(self.least * 0.5);
        let half = stops.iter().map(own).fold(0.0, f32::max);
        let closed = stops.len() > 2 && stops[0].at.distance(stops[stops.len() - 1].at) < 1e-6;
        let mut on: Vec<Vec3> = Vec::with_capacity(stops.len());
        let mut wide: Vec<f32> = Vec::with_capacity(stops.len());
        for s in stops.iter() {
            if let Some(q) = slide(it.frame.transform_point3(s.at)) {
                on.push(q);
                wide.push(own(s));
            }
        }
        if on.len() < 2 {
            return new;
        }
        // Even steps, and corners the slide made taken out again.
        for _ in 0..2 {
            let old = on.clone();
            let n = old.len();
            for i in 0..n {
                let (a, b) = match (i, closed) {
                    (0, true) => (old[n - 2], old[1]),
                    (i, true) if i == n - 1 => (old[n - 2], old[1]),
                    (0, _) => continue,
                    (i, _) if i == n - 1 => continue,
                    _ => (old[i - 1], old[i + 1]),
                };
                // Where the text has a corner, it stays.
                if (old[i] - a).normalize_or_zero().dot((b - old[i]).normalize_or_zero()) > 0.8 {
                    let q = old[i] * 0.5 + (a + b) * 0.25;
                    on[i] = slide(q).unwrap_or(q);
                }
            }
        }
        let mut k = 0;
        for i in 1..on.len() {
            if on[i].distance(on[k]) >= e {
                k += 1;
                (on[k], wide[k]) = (on[i], wide[i]);
            }
        }
        on.truncate(k + 1);
        if on.len() < 2 {
            return new;
        }
        let deep = (self.size * 0.004).max(half * 2.0).max(self.least * 3.0).max(match it.op {
            Op::Press(by) => by.abs() * 3.0,
            _ => 0.0,
        }) + self.model.style.get("facets") * self.size * 0.5;
        let k = 1.0 / it.stretch.max(1e-9);
        let last = on.len() - 1;
        *flat = !closed;
        *stops = (0..=last)
            .map(|i| {
                let way = match (i, closed) {
                    (0, true) => on[1] - on[last - 1],
                    (i, true) if i == last => on[1] - on[last - 1],
                    _ => on[(i + 1).min(last)] - on[i.saturating_sub(1)],
                };
                let n = self.slope(bare, on[i], e.max(half * 0.3));
                // Not through to the other side of a thin wall.
                let mut thin = deep;
                for _ in 0..4 {
                    if thin <= self.least * 3.0 || self.at(bare, on[i] - n * thin).d < -thin * 0.2 {
                        break;
                    }
                    thin *= 0.5;
                }
                crate::shape::Stop {
                    at: it.back.transform_point3(on[i]),
                    wide: wide[i] * k,
                    thin: thin.max(half * 0.5) * k,
                    side: it.back.transform_vector3(way.cross(n)).normalize_or(Vec3::Z),
                }
            })
            .collect();
        few_stops(stops, e * 0.3 * k);
        new
    }

    /// An inlay moved straight in or out until its middle is on the skin.
    fn sink(&self, bare: &Group, it: &Item) -> Item {
        let mut new = it.clone();
        if matches!(it.shape, Shape::Wrap(_)) {
            // It goes through the skin all around already.
            return new;
        }
        let (lo, hi) = it.shape.bounds();
        let mid = it.frame.transform_point3((lo + hi) * 0.5);
        let e = self.size * 2e-4;
        let way = match &it.shape {
            Shape::Plate { plane, .. } => it.frame.transform_vector3(plane.back(glam::Vec2::ZERO, 1.0)),
            Shape::Text(_) => it.frame.transform_vector3(Vec3::Z),
            _ => self.slope(bare, mid, e),
        }
        .normalize_or(Vec3::Y);
        let far = self.size * LINE_REACH;
        let ends = [1.0f32, -1.0].map(|side| {
            let mut t = 0.0;
            for _ in 0..200 {
                let d = self.at(bare, mid + way * t * side).d.abs();
                if d < e {
                    return t;
                }
                t += d.max(e) * 0.9;
                if t > far {
                    break;
                }
            }
            f32::MAX
        });
        let t = if ends[0] <= ends[1] { ends[0] } else { -ends[1] };
        if t.abs() <= far {
            let mut f = it.frame;
            f.translation += glam::Vec3A::from(way * t);
            new.place(f);
            self.deepen(bare, &mut new, way);
        }
        new
    }

    /// A pane that is as deep as the skin under it bends, so that none of it
    /// is lost where a body curves away sharply.
    fn deepen(&self, bare: &Group, it: &mut Item, way: Vec3) {
        let (line, half, back): (Vec<glam::Vec2>, f32, Box<dyn Fn(glam::Vec2) -> Vec3>) = match &it.shape {
            Shape::Plate { line, half, plane, .. } => {
                let plane = *plane;
                (line.clone(), *half, Box::new(move |q| plane.back(q, 0.0)))
            }
            Shape::Text(t) => {
                // All along the top and the foot of the words.
                let (lo, hi) = t.bounds();
                let x = |k: i32| lo.x + (hi.x - lo.x) * k as f32 / 8.0;
                let foot = (0..9).map(|k| glam::Vec2::new(x(k), lo.y));
                let top = (0..9).rev().map(|k| glam::Vec2::new(x(k), hi.y));
                (foot.chain(top).collect(), t.deep, Box::new(|q| q.extend(0.0)))
            }
            _ => return,
        };
        let e = self.size * 2e-4;
        let was = half * it.stretch;
        let n = line.len() as f32;
        let heart = line.iter().sum::<glam::Vec2>() / n;
        let from = it.frame.transform_point3(back(heart));
        let face = self.slope(bare, from, e).dot(way).signum();
        let (lo, hi) = line
            .iter()
            .fold((glam::Vec2::MAX, glam::Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let far = ((hi - lo).min_element() * it.stretch * 1.5).min(self.size * LINE_REACH);
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for (i, k) in line.iter().enumerate() {
            let next = line[(i + 1) % line.len()];
            for q in [heart.lerp(*k, 0.97), heart.lerp(k.lerp(next, 0.5), 0.97), heart.lerp(*k, 0.6)] {
                let p = it.frame.transform_point3(back(q));
                // Out of the body the skin lies behind, in it before.
                let mut t = 0.0;
                for _ in 0..60 {
                    let d = self.at(bare, p + way * t).d;
                    if d.abs() < e * 2.0 {
                        if self.slope(bare, p + way * t, e).dot(way) * face > 0.2 {
                            (a, b) = (a.min(t), b.max(t));
                        }
                        break;
                    }
                    t -= face * d * 0.9;
                    if t.abs() > far {
                        break;
                    }
                }
            }
        }
        let room = (b - a) * 0.5 + was * 0.25;
        if room <= was && a > -was * 0.8 && b < was * 0.8 {
            return;
        }
        let k = 1.0 / it.stretch.max(1e-9);
        match &mut it.shape {
            Shape::Plate { half, .. } => *half = room.max(was) * k,
            Shape::Text(t) => std::sync::Arc::make_mut(t).deep = room.max(was) * k,
            _ => {}
        }
        let mut f = it.frame;
        f.translation += glam::Vec3A::from(way * (a + b) * 0.5);
        it.place(f);
    }

    /// The shape as it lies on the skin.
    pub fn lies(&self, i: usize) -> &Item {
        self.laid[i].as_ref().unwrap_or(&self.model.items[i])
    }

    /// How wide a stroke or a painted shape is at its thinnest, as shown.
    pub fn width(&self, i: usize) -> f32 {
        let it = self.lies(i);
        (self.slim[i] * it.stretch).max(self.least)
    }

    /// The distance to the edge of a painted shape, as wide as it is shown.
    pub fn edge(&self, i: usize, p: Vec3) -> f32 {
        let it = self.lies(i);
        let d = it.distance(p);
        // Letters that grow into each other cannot be read.
        // Nor do the stems and leaves of a drawing: thin ones show in places.
        let fine = it.lay == Lay::Stamp && self.calm > 0.0;
        if self.least <= 0.0 || fine || it.lay == Lay::Line || it.shape.letters().is_some() {
            return d;
        }
        let own = match it.shape {
            // Tidied for voxels, these may be stretched one way.
            Shape::Box { .. } | Shape::Ball { .. } | Shape::Cyl { .. } if self.calm > 0.0 => {
                let (lo, hi) = it.shape.bounds();
                let m = &it.frame.matrix3;
                let long = Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length());
                // Whole voxels need no more.
                ((hi - lo) * long).min_element() * 1.2
            }
            _ => self.slim[i] * it.stretch,
        };
        d - ((self.least - own) * 0.5).max(0.0)
    }

    /// How far in from the rim of a stroke a place is: 0 there, 1 where it
    /// is felt in full.
    pub fn depth(&self, i: usize, p: Vec3) -> f32 {
        let it = self.lies(i);
        let full = match it.lay {
            Lay::Inlay | Lay::Stamp => {
                let by = if let Op::Press(by) = it.op { by.abs() } else { 0.0 };
                (by * 0.6).min(self.slim[i] * it.stretch * 0.25)
            }
            _ => it.shape.thickness(it.back.transform_point3(p)) * it.stretch,
        };
        -it.distance(p) / full.max(1e-6)
    }

    /// Whether a shape that paints, presses or cuts comes to any surface.
    pub fn reaches(&self, g: &Group, i: usize) -> bool {
        let mut g = g.clone();
        g.skip = g
            .items
            .iter()
            .copied()
            .filter(|k| matches!(self.model.items[*k].op, Op::Press(_)))
            .collect();
        let it = self.lies(i);
        let e = self.size * 2e-4;
        let on = |p: Vec3| {
            let mut q = p;
            for _ in 0..12 {
                q -= self.slope(&g, q, e) * self.at(&g, q).d * 0.9;
            }
            self.at(&g, q).d.abs() < e * 8.0 && self.edge(i, q) < e
        };
        if let Shape::Tube { stops, .. } = &it.shape {
            let near = |s: &crate::shape::Stop| on(it.frame.transform_point3(s.at));
            if stops.iter().any(near) || it.lay == Lay::Line {
                return stops.iter().any(near);
            }
        }
        let (a, b) = it.shape.bounds();
        let (mut inside, mut outside) = (false, false);
        let mut close: Vec<(f32, Vec3)> = Vec::new();
        for k in 0..343 {
            let t = Vec3::new((k % 7) as f32, (k / 7 % 7) as f32, (k / 49) as f32) / 6.0 * 0.98 + 0.01;
            let p = it.frame.transform_point3(a + (b - a) * t);
            if it.distance(p) > 0.0 {
                continue;
            }
            let d = self.at(&g, p).d;
            (inside, outside) = (inside || d <= 0.0, outside || d >= 0.0);
            if inside && outside || it.op == Op::Cut && inside {
                return true;
            }
            close.push((d.abs(), p));
        }
        // Too small, or what it works on too thin, to have caught both sides.
        close.sort_by(|a, b| a.0.total_cmp(&b.0));
        on(it.frame.transform_point3((a + b) * 0.5)) || close.iter().take(16).any(|p| on(p.1))
    }

    /// How strongly a stroke is felt at a place, 0 to 1.
    pub fn felt(&self, i: usize, p: Vec3) -> f32 {
        let (lo, hi) = self.boxes[i];
        if p.cmplt(lo).any() || p.cmpgt(hi).any() {
            return 0.0;
        }
        let Some(it) = &self.laid[i] else { return 0.0 };
        if it.lay.is_pane() {
            return self.depth(i, p).clamp(0.0, 1.0);
        }
        // Off the stroke is nearly everywhere: found out quickly.
        let d = it.distance_within(p, 0.0);
        if d >= 0.0 {
            return 0.0;
        }
        let (half, most) = match &it.shape {
            // Its width just here: what the middle line would feel.
            Shape::Tube { stops, .. } => (
                it.shape.thickness(it.back.transform_point3(p)) * it.stretch,
                stops.iter().map(|s| s.wide.min(s.thin)).fold(0.0, f32::max) * it.stretch,
            ),
            _ => (self.slim[i] * 0.5 * it.stretch, 0.0),
        };
        let t = (-d / half.max(1e-6)).clamp(0.0, 1.0);
        // Thin ends press less.
        let weak = if most > 0.0 { half / most } else { 1.0 };
        t * t * (3.0 - 2.0 * t) * weak
    }

    fn steps(&self, items: &[usize]) -> Vec<Step> {
        let m = self.model;
        // Only pieces that cut or paint need to stand alone.
        let mut sharp: Vec<u32> = items
            .iter()
            .filter(|&&i| m.items[i].op != Op::Add)
            .flat_map(|&i| m.items[i].within.clone())
            .collect();
        sharp.sort_unstable();
        sharp.dedup();
        let mut out: Vec<Step> = Vec::new();
        let mut open: Vec<(u32, usize)> = Vec::new();
        let close = |out: &mut Vec<Step>, open: &mut Vec<(u32, usize)>| {
            if let Some((_, at)) = open.pop() {
                let end = out.len();
                if let Step::In(_, _, k, e) = &mut out[at] {
                    *e = end;
                    let k = *k;
                    out.push(Step::Out(k));
                }
            }
        };
        for &i in items {
            let it = &m.items[i];
            let path: Vec<u32> = it.within.iter().copied().filter(|w| sharp.binary_search(w).is_ok()).collect();
            while open.len() > path.len() || open.iter().zip(&path).any(|(a, b)| a.0 != *b) {
                close(&mut out, &mut open);
            }
            for w in &path[open.len()..] {
                let k = it.blend.max(m.parts[it.part].melt);
                open.push((*w, out.len()));
                out.push(Step::In(Vec3::MAX, Vec3::MIN, k, 0));
            }
            if it.op == Op::Add {
                for (_, at) in &open {
                    if let Step::In(lo, hi, ..) = &mut out[*at] {
                        *lo = lo.min(self.boxes[i].0);
                        *hi = hi.max(self.boxes[i].1);
                    }
                }
            }
            out.push(Step::Item(i));
        }
        while !open.is_empty() {
            close(&mut out, &mut open);
        }
        out
    }

    /// The box of a group of one shape, in a turned frame, and how much of it
    /// is room around the shape.
    pub fn tight(&self, g: &Group, back: glam::Mat3) -> Option<(Vec3, Vec3, f32)> {
        let [i] = g.items[..] else { return None };
        let it = &self.model.items[i];
        let (a, b) = it.shape.bounds();
        let pad = (g.hi - self.boxes[i].1).max_element();
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for k in 0..8 {
            let q = back
                * it.frame
                    .transform_point3(Vec3::new([a.x, b.x][k & 1], [a.y, b.y][k >> 1 & 1], [a.z, b.z][k >> 2]));
            lo = lo.min(q);
            hi = hi.max(q);
        }
        Some((lo - Vec3::splat(pad), hi + Vec3::splat(pad), pad))
    }

    /// How high the topmost surface under a place is, 0 where there is none.
    pub fn floor(&self, p: Vec3) -> f32 {
        let mut best = 0.0f32;
        for g in &self.groups {
            if p.x < g.lo.x || p.x > g.hi.x || p.z < g.lo.z || p.z > g.hi.z || g.lo.y > p.y || g.hi.y < best {
                continue;
            }
            let mut q = Vec3::new(p.x, p.y.min(g.hi.y), p.z);
            for _ in 0..400 {
                let d = self.at(g, q).d;
                if d < self.size * 1e-4 {
                    best = best.max(q.y);
                    break;
                }
                q.y -= (d * 0.8).max(self.size * 5e-5);
                if q.y < g.lo.y.max(best) {
                    break;
                }
            }
        }
        best
    }

    /// Rounding grows small things a little too: that is what makes them bold.
    fn soften(&self, g: &Group) -> f32 {
        self.round.min(g.thin * 0.3)
    }

    pub fn at(&self, g: &Group, p: Vec3) -> Hit {
        self.at_within(g, p, f32::MAX)
    }

    /// Like [`Field::at`], but only as far as `most`: a group that is
    /// farther off may seem farther still, which costs less to find out.
    pub fn at_within(&self, g: &Group, p: Vec3, most: f32) -> Hit {
        let most = most + g.pad * 3.0;
        let q = if self.wobble > 0.0 {
            let k = 5.5 / self.size;
            p + Vec3::new(noise::smooth(p * k, 1), noise::smooth(p * k, 2), noise::smooth(p * k, 3)) * self.wobble
        } else {
            p
        };
        let soft = self.soften(g);
        let m = self.model;
        let mut d = 1e9f32;
        // The nearest shape's own distance: joins swell `d`, and must not
        // make what comes later look farther off than it is.
        let mut own = 1e9f32;
        let mut item = g.items[0];
        let mut pressed = Pressed::default();
        let mut outer: Vec<(f32, f32, usize)> = Vec::new();
        let mut walk = g.near(q);
        while let Some(step) = walk.step() {
            let i = match step {
                Step::Item(i) => *i,
                Step::In(lo, hi, k, end) => {
                    if (*lo - q).max(q - *hi).max(Vec3::ZERO).length() > d + k.max(soft * 1.5) {
                        walk.past(*end);
                    } else {
                        outer.push((std::mem::replace(&mut d, 1e9), std::mem::replace(&mut own, 1e9), item));
                    }
                    continue;
                }
                Step::Out(k) => {
                    if let Some((e, mine, was)) = outer.pop() {
                        let k = k.max(soft * 1.5);
                        if mine < own {
                            (own, item) = (mine, was);
                        }
                        d = if k > 0.0 && d < 1e8 && e < 1e8 {
                            let h = (k - (d - e).abs()).max(0.0) / k;
                            d.min(e) - h * h * k * 0.25
                        } else {
                            d.min(e)
                        };
                    }
                    continue;
                }
            };
            let it = &m.items[i];
            if it.op == Op::Paint {
                continue;
            }
            let (lo, hi) = self.boxes[i];
            let far = (lo - q).max(q - hi).max(Vec3::ZERO).length();
            // Joints melt over the longer of the two distances.
            let k = it.blend.max(if it.op == Op::Add {
                m.parts[it.part].melt.max(soft * 1.5)
            } else {
                0.0
            });
            match it.op {
                Op::Add => {
                    let near = d.min(most) + k;
                    if far > near {
                        continue;
                    }
                    let e = it.distance_within(q, near);
                    if e < own {
                        (own, item) = (e, i);
                    }
                    d = if k > 0.0 && d < 1e8 {
                        let h = (k - (d - e).abs()).max(0.0) / k;
                        d.min(e) - h * h * k * 0.25
                    } else {
                        d.min(e)
                    };
                }
                Op::Cut => {
                    if d > 1e8 || far > 0.0 && k - far < d {
                        continue;
                    }
                    // The rounding added at the end must not fill the cut.
                    let e = soft * 0.35 - it.distance(q);
                    // A recess: its floor lies so far under the skin.
                    let e = if it.depth > 0.0 { e.min(d + it.depth) } else { e };
                    let h = if k > 0.0 { (k - (d - e).abs()).max(0.0) / k } else { 0.0 };
                    if e > d {
                        item = if it.colour == m.items[item].colour { item } else { i };
                    }
                    d = d.max(e) + h * h * k * 0.25;
                    own = own.max(e);
                }
                Op::Keep => {
                    let e = it.distance(q) + soft * 0.35;
                    let h = if k > 0.0 { (k - (d - e).abs()).max(0.0) / k } else { 0.0 };
                    d = d.max(e) + h * h * k * 0.25;
                    own = own.max(e);
                }
                Op::Paint => {}
                Op::Press(by) => {
                    if d < 1e8 && by.abs() >= self.calm && !g.skip.contains(&i) {
                        let by = pressed.more(it.lay, by * self.felt(i, if it.lay == Lay::No { q } else { p }));
                        d -= by;
                        own -= by;
                    }
                }
            }
        }
        // Rounded: shrunk by the smooth joins, then grown back.
        d -= soft * 0.35;
        let c = &m.colours[m.items[item].colour];
        let fine = c.surface == Surface::Knit && c.size < g.least * 2.5;
        if c.is_relief() && !fine && self.detail > 0.0 {
            let size = self.lie[item].size(c).max(self.calm * 5.0);
            let depth = self.lie[item].depth(c) * self.detail * crate::grain::shown(size, g.least);
            if d.abs() < depth * 3.0 && depth >= self.calm {
                let it = &m.items[item];
                let world = q;
                let q = it.back.transform_point3(q);
                d -= if let (Surface::Corrugated, Some(thin)) = (c.surface, sheet_axis(it, size)) {
                    // Both sides of a sheet go the same way.
                    let by = relief(c.surface, across_sheet(it, q, thin) * it.stretch / size, c.run).0 * depth;
                    it.distance(world) - it.distance(world - thin * by)
                } else if c.surface.is_grain() {
                    self.lie[item].feel(it, c, item, q, g.least).0 * depth
                } else {
                    relief(c.surface, q * it.stretch / size, c.run).0 * depth
                };
            }
            d *= 0.8;
        }
        if c.surface == Surface::Leather && self.detail > 0.0 {
            let size = self.folds(c);
            let depth = size * 0.055 * self.detail.min(1.5);
            if d.abs() < depth * 3.0 && depth >= self.calm {
                let it = &m.items[item];
                let q = it.back.transform_point3(q) * it.stretch;
                d -= crate::deep::folds(q / size).0 * depth;
            }
            d *= 0.9;
        }
        Hit { d, item }
    }

    /// How far a place on a corrugated sheet moves with its waves, or
    /// nothing when the shape is no sheet of that kind.
    pub fn waved(&self, i: usize, p: Vec3, least: f32) -> Option<Vec3> {
        let it = &self.model.items[i];
        let c = &self.model.colours[it.colour];
        if c.surface != Surface::Corrugated || self.detail <= 0.0 {
            return None;
        }
        let size = self.lie[i].size(c).max(self.calm * 5.0);
        let thin = sheet_axis(it, size)?;
        let depth = self.lie[i].depth(c) * self.detail * crate::grain::shown(size, least);
        let q = across_sheet(it, it.back.transform_point3(p), thin) * it.stretch / size;
        Some(thin * (relief(c.surface, q, c.run).0 * depth))
    }

    /// The box around a shape as it lies on the skin.
    pub fn around_item(&self, i: usize) -> (Vec3, Vec3) {
        self.boxes[i]
    }

    pub fn slope(&self, g: &Group, p: Vec3, e: f32) -> Vec3 {
        STAR.iter()
            .map(|s| *s * self.at(g, p + *s * e).d)
            .sum::<Vec3>()
            .normalize_or(Vec3::Y)
    }

    /// All groups at once, felt no farther than `near`.
    pub fn whole(&self, p: Vec3, near: f32) -> f32 {
        self.whole_of(p, near, false)
    }

    /// [`Field::whole`] without the groups one sees through: they hide
    /// nothing and take no light away.
    pub fn solid(&self, p: Vec3, near: f32) -> f32 {
        self.whole_of(p, near, true)
    }

    fn whole_of(&self, p: Vec3, near: f32, solid: bool) -> f32 {
        let far = |b: &Branch| (b.lo - p).max(p - b.hi).max(Vec3::ZERO).length();
        let mut d = near;
        let Some(top) = self.tree.first() else { return d };
        let mut todo = vec![(far(top), 0usize)];
        while let Some((f, i)) = todo.pop() {
            if f >= d.max(1e-9) {
                continue;
            }
            match self.tree[i].next {
                Ok(g) if solid && self.groups[g].clear => {}
                Ok(g) => d = d.min(self.at_within(&self.groups[g], p, d).d),
                Err((a, b)) => {
                    let (fa, fb) = (far(&self.tree[a]), far(&self.tree[b]));
                    // The nearer one is looked at first.
                    let (x, y) = if fa <= fb { ((fb, b), (fa, a)) } else { ((fa, a), (fb, b)) };
                    todo.extend([x, y]);
                }
            }
        }
        d
    }

    /// The distance to all groups from a coarse grid, for places a little
    /// away from the surface.
    fn roughly(&self, p: Vec3) -> f32 {
        const N: i32 = 80;
        let room = self.size * 0.2;
        let cell = (self.size + room * 2.0) / (N - 1) as f32;
        let nodes = self
            .coarse
            .get_or_init(|| (0..N * N * N).map(|_| AtomicU32::new(f32::NAN.to_bits())).collect());
        let lo = self.lo - room;
        let q = ((p - lo) / cell).clamp(Vec3::ZERO, Vec3::splat(N as f32 - 1.001));
        let (c, t) = (q.floor().as_ivec3(), q.fract());
        let mut out = 0.0;
        for i in 0..8 {
            let o = IVec3::new(i & 1, i >> 1 & 1, i >> 2);
            let w = (o.as_vec3() * t + (IVec3::ONE - o).as_vec3() * (Vec3::ONE - t)).element_product();
            if w <= 0.0 {
                continue;
            }
            let at = c + o;
            let node = &nodes[((at.z * N + at.y) * N + at.x) as usize];
            let mut d = f32::from_bits(node.load(Ordering::Relaxed));
            if d.is_nan() {
                d = self.solid(lo + at.as_vec3() * cell, room);
                node.store(d.to_bits(), Ordering::Relaxed);
            }
            out += d * w;
        }
        out
    }

    /// Halves the groups again and again, so that few are felt at a time.
    fn halve(&mut self, all: &mut [usize]) -> usize {
        let (lo, hi) = all
            .iter()
            .map(|g| &self.groups[*g])
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), g| (a.min(g.lo), b.max(g.hi)));
        let at = self.tree.len();
        self.tree.push(Branch { lo, hi, next: Ok(all[0]) });
        if all.len() > 1 {
            let e = hi - lo;
            let k = (0..3).max_by(|a, b| e[*a].total_cmp(&e[*b])).unwrap_or(0);
            let mid = |g: &usize| self.groups[*g].lo[k] + self.groups[*g].hi[k];
            all.sort_by(|a, b| mid(a).total_cmp(&mid(b)));
            let (a, b) = all.split_at_mut(all.len() / 2);
            let next = (self.halve(a), self.halve(b));
            self.tree[at].next = Err(next);
        }
        at
    }

    pub(crate) fn item_paint(&self, i: usize, p: Vec3, least: f32) -> Paint {
        let it = &self.model.items[i];
        let c = &self.model.colours[it.colour];
        let mut rgb = c.rgb;
        // How rough and how much of a metal it is there.
        let mut sheen = (c.rough, c.metal);
        if let Shape::Skin(s) = &it.shape {
            let q = it.back.transform_point3(p);
            if let Some(look) = s.pictured(q, least / it.stretch.max(1e-9), c.rgb) {
                rgb = look.rgb;
                if s.picture.as_ref().is_some_and(|o| o.keep >= 1.0 || o.new != [None; 3]) {
                    sheen = (look.rough, look.metal);
                }
            } else {
                rgb = Vec3::from_array(s.colour(q));
            }
        }
        if let Some((to, along)) = c.to {
            let (lo, hi, reach) = self.parts[it.part];
            let part = &self.model.parts[it.part];
            let e = (hi - lo).max(Vec3::splat(1e-5));
            let u = (p - lo) / e;
            let t = match along {
                Along::Up => u.y,
                Along::Down => 1.0 - u.y,
                Along::Front => u.x,
                Along::Back => 1.0 - u.x,
                Along::Out => (u.z * 2.0 - 1.0).abs(),
                Along::Tip => (p - part.joint()).length() / reach * 1.15,
            };
            let t = t.clamp(0.0, 1.0);
            rgb = rgb.lerp(to, t * t * (3.0 - 2.0 * t));
        }
        let local = it.back.transform_point3(p) * it.stretch;
        if let Some((kind, to, every, amount)) = c.marks {
            let q = local / every;
            let on = match kind {
                Marks::Spots => {
                    let (a, _, id) = noise::cells(q, 77);
                    a < amount * (0.6 + id * 0.6)
                }
                Marks::Stripes => {
                    let v = q.y + noise::smooth(q * 0.8, 78) * 0.45;
                    v - v.floor() < amount
                }
                Marks::Patches => noise::rough(q * 0.8, 79) * 0.5 + 0.5 < amount,
            };
            if on {
                rgb = to;
            }
        }
        if let Some(camo) = self.model.camo(it) {
            // In the space of its part: it goes with it, and runs on from
            // shape to shape.
            let frame = &self.model.parts[it.part].frame;
            let q = frame.inverse().transform_point3(p) * frame.matrix3.x_axis.length();
            let new = camo.colour(rgb, q, self.size, least.max(self.grid));
            // A real thing keeps the light and dark of its picture.
            let shade = if matches!(it.shape, Shape::Skin(_)) {
                (0.55 + rgb.dot(Vec3::new(0.3, 0.59, 0.11))).clamp(0.5, 1.25)
            } else {
                1.0
            };
            rgb = (new * shade).min(Vec3::ONE);
        }
        if c.surface != Surface::Smooth && self.detail > 0.0 {
            let much = self.detail.min(1.5);
            if c.surface.is_grain() {
                let (_, tint, line) = self.lie[i].feel(it, c, i, it.back.transform_point3(p), least);
                rgb = rgb.lerp(
                    c.lines.unwrap_or_else(|| crate::grain::usual_lines(c.surface, rgb)),
                    (line * much).min(1.0),
                );
                rgb *= 1.0 + tint * much;
            } else if c.surface == Surface::Fur {
                // Pictures show single hairs, faces only locks.
                let size = self.lie[i].size(c);
                let size = if least > 0.0 { size.max(least * 1.3) } else { size * 0.5 };
                rgb *= 1.0
                    + (crate::coat::strands(p, self.coat.way(self.model, i, p), size) * 0.13 + noise::rough(p / size * 0.05, 1203) * 0.06)
                        * much;
            } else {
                let own = self.lie[i].size(c);
                // Finer than a voxel shows it: larger and fainter.
                let size = if self.calm > 0.0 { own.max(least * 2.5) } else { own };
                let seen = if self.calm > 0.0 {
                    (own / size).max(0.45)
                } else {
                    crate::grain::shown(size, least)
                };
                // Coarse stone is uneven, not speckled: its bumps make light enough.
                let seen = if c.surface == Surface::Rough && self.calm == 0.0 && size < self.size * 0.03 {
                    seen * 0.18
                } else {
                    seen
                };
                rgb *= 1.0 + relief(c.surface, local / size, c.run).1 * much * seen;
                if c.surface == Surface::Leather {
                    rgb *= 1.0 + crate::deep::folds(local / self.folds(c)).1 * much;
                }
            }
        }
        // A pane set into a solid body: there is nothing to see through it
        // but the dark inside, and what it mirrors.
        let set = it.lay.is_pane() && c.clear > 0.0;
        if set {
            rgb *= 1.0 - c.clear * 0.85;
        }
        Paint {
            rgb,
            rough: if set { c.rough.min(0.08) } else { sheen.0 },
            metal: sheen.1,
            glow: c.glow,
            clear: if set { 0.0 } else { c.clear },
            // Styles without fine detail stay plain.
            surface: if self.detail > 0.0 { c.surface } else { Surface::Smooth },
            coat: self.hairs(i),
            item: i as u32,
        }
    }

    /// Width, length and lie of the fur on an item, 0 without.
    fn hairs(&self, i: usize) -> Vec3 {
        let c = &self.model.colours[self.model.items[i].colour];
        if c.surface != Surface::Fur || self.detail <= 0.0 {
            return Vec3::ZERO;
        }
        let size = self.lie[i].size(c).max(self.size / 700.0);
        Vec3::new(size, c.length.unwrap_or(size * 4.5), c.lie)
    }

    /// How far apart the folds of leather lie: seen on the whole model.
    pub fn folds(&self, c: &crate::model::Colour) -> f32 {
        (c.size * 4.0).max(self.size * 0.025).max(self.least * 4.0)
    }

    /// How large the pattern of an item's colour is on it.
    pub fn pattern(&self, i: usize) -> f32 {
        self.lie[i].size(&self.model.colours[self.model.items[i].colour])
    }

    /// Which way fur lies at a place on an item.
    pub fn lies_along(&self, i: usize, p: Vec3) -> Vec3 {
        self.coat.way(self.model, i, p)
    }

    /// How near a group is to a place on a surface. Deep in glass it is not
    /// the glass that shows, but what stands in it.
    fn told(&self, g: usize, d: f32) -> f32 {
        if self.groups[g].clear { d.abs() + self.size * 1e-4 } else { d }
    }

    /// Groups that come within `r` of a place, the nearest first.
    pub fn near(&self, p: Vec3, r: f32) -> Vec<usize> {
        let mut v: Vec<(f32, usize)> = Vec::new();
        let mut todo: Vec<usize> = if self.tree.is_empty() { vec![] } else { vec![0] };
        while let Some(i) = todo.pop() {
            let b = &self.tree[i];
            if (b.lo - p).max(p - b.hi).max(Vec3::ZERO).length() >= r {
                continue;
            }
            match b.next {
                Ok(g) => {
                    let d = self.told(g, self.at(&self.groups[g], p).d);
                    if d < r {
                        v.push((d, g));
                    }
                }
                Err((x, y)) => todo.extend([x, y]),
            }
        }
        v.sort_by_key(|x| x.1);
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|x| x.1).collect()
    }

    /// The part a place on a group belongs to.
    pub fn part_at(&self, g: usize, p: Vec3) -> usize {
        self.model.items[self.at(&self.groups[g], p).item].part
    }

    /// Where a place is on a shape's fine surface.
    fn spot(&self, i: usize, p: Vec3) -> crate::deep::Spot {
        let it = &self.model.items[i];
        let at = self.model.parts[it.part].frame.inverse().transform_point3(p);
        let (along, around) = if self.model.colours[it.colour].surface == Surface::Horn {
            it.shape.along(it.back.transform_point3(p))
        } else {
            (at.y, 0.0)
        };
        crate::deep::Spot {
            at,
            along: along * it.stretch,
            around: around * it.stretch,
        }
    }

    /// The colour of a whole voxel: fine patterns are drawn as large as a
    /// voxel can show them. Also the item that gave it.
    pub fn block(&self, g: &Group, p: Vec3, cell: f32) -> (Paint, usize) {
        let (mut paint, i, by) = self.paint_by(g, p);
        let c = &self.model.colours[self.model.items[i].colour];
        if c.surface.is_deep() && self.detail > 0.0 {
            crate::deep::deep(c.surface, self.spot(i, p), c.size.max(cell * 0.7), Some(&mut paint));
            paint.rgb = paint.rgb.clamp(Vec3::ZERO, Vec3::ONE);
        }
        // A ridge too fine for voxels is told by its shade.
        for &k in &g.items {
            if let (Op::Press(by), Lay::Line) = (self.model.items[k].op, self.model.items[k].lay)
                && by > 0.0
                && by < cell * 0.75
                && !g.skip.contains(&k)
            {
                let t = (self.depth(k, p) * 4.0).clamp(0.0, 1.0);
                paint.rgb = (paint.rgb * (1.0 + t * 0.25)).min(Vec3::ONE);
            }
        }
        (paint, by)
    }

    /// One dot of a picture laid on the model: `p` lies near the surface,
    /// `n` points out there, `dot` is its size. Gives the paint, the way
    /// the finest surface faces, and how open the place is.
    pub fn dot(&self, near: &[usize], p: Vec3, n: Vec3, dot: f32, round: Around) -> (Paint, Vec3, f32) {
        let felt = |p: Vec3| {
            let mut best: Option<(Hit, usize)> = None;
            let mut least = f32::MAX;
            for &i in near {
                let g = &self.groups[i];
                let far = (g.lo - p).max(p - g.hi).max(Vec3::ZERO).length();
                if far > least.max(0.0) {
                    continue;
                }
                let hit = self.at(g, p);
                if self.told(i, hit.d) < least {
                    least = self.told(i, hit.d);
                    best = Some((hit, i));
                }
            }
            best
        };
        let Some((hit, g)) = felt(p) else {
            return (Paint::default(), n, 1.0);
        };
        let group = &self.groups[g];
        let slope = |p: Vec3, e: f32| STAR.iter().map(|s| *s * self.at(group, p + *s * e).d).sum::<Vec3>();
        let e = (dot * 0.6).max(self.size * 2e-5);
        let far = self.size * 0.02;
        let mut p = p - n * hit.d.clamp(-far, far);
        let d = self.at(group, p).d;
        p -= n * d.clamp(-far, far) * 0.8;
        let s = slope(p, e).normalize_or(n);
        // On a sheet's rim or in a fold the faces know better.
        let mut m = if s.dot(n) > 0.1 { s } else { n };
        let (mut paint, i) = self.paint(group, p);
        if matches!(self.model.items[i].shape, Shape::Loft { .. }) {
            // A loft is made of flat bands; the light shall not show them.
            let t = ((s.dot(n) - 0.95) / 0.035).clamp(0.0, 1.0);
            m = m.lerp(n, t).normalize_or(m);
        }
        let c = &self.model.colours[self.model.items[i].colour];
        let mut rise = 0.0;
        if c.surface.is_deep() && self.detail > 0.0 {
            let spot = |p: Vec3| self.spot(i, p);
            // A sleek, wet skin has few folds: a shark is no old demon.
            let sleek = ((0.65 - c.rough) / 0.25).clamp(0.0, 1.0);
            let much = if c.surface == Surface::Skin { 1.0 - 0.8 * sleek } else { 1.0 };
            let depth = c.depth * self.detail * much;
            let h = |p: Vec3| crate::deep::deep(c.surface, spot(p), c.size, None);
            let up = STAR.iter().map(|s| *s * h(p + *s * e)).sum::<Vec3>() * (depth / (4.0 * e));
            m = (m - (up - m * up.dot(m))).normalize_or(m);
            let before = paint;
            rise = crate::deep::deep(c.surface, spot(p), c.size, Some(&mut paint)) * much;
            paint.rgb = before.rgb.lerp(paint.rgb, much);
            paint.rough = before.rough + (paint.rough - before.rough) * much;
        }
        if c.surface == Surface::Fur && self.detail > 0.0 {
            let (way, size) = (self.coat.way(self.model, i, p), (self.lie[i].size(c) * 0.5).max(dot * 1.3));
            let e = e.max(size * 0.3);
            let h = |p: Vec3| crate::coat::strands(p, way, size);
            let up = STAR.iter().map(|s| *s * h(p + *s * e)).sum::<Vec3>() * (size * 0.3 * self.detail.min(1.5) / (4.0 * e));
            m = (m - (up - m * up.dot(m))).normalize_or(m);
        }
        let mut round = round;
        if !self.model.weather.is_empty() {
            let old = self.model.weather.iter().any(|w| w.way == crate::weather::Way::Antique) && paint.metal > 0.3;
            let near = round.out > 0.01;
            if old || near && self.model.weather.iter().any(|w| w.by_edge()) {
                self.edges(p, n, &mut round, near);
            }
            let e = e.max(dot);
            let h = |p: Vec3| self.eaten(paint.item, p, n, &round);
            let up = STAR.iter().map(|s| *s * h(p + *s * e)).sum::<Vec3>() / (4.0 * e);
            m = (m - (up - m * up.dot(m))).normalize_or(m);
        }
        let open = (1.0 - round.hid * 0.95 + (rise * 0.04).clamp(-0.12, 0.0)).clamp(0.05, 1.0);
        let item = paint.item;
        let mut out = self.finish_with(paint, p, n, round, Some((dot, m)));
        self.glaze(&mut out, item, group, p, m);
        out.rgb = out.rgb.clamp(Vec3::ZERO, Vec3::ONE);
        (out, m, open)
    }

    /// The colour at a place on (or near) a group's surface.
    pub fn paint(&self, g: &Group, p: Vec3) -> (Paint, usize) {
        let (paint, item, _) = self.paint_by(g, p);
        (paint, item)
    }

    /// [`Field::paint`], and the last item that gave the place its colour.
    pub fn paint_by(&self, g: &Group, p: Vec3) -> (Paint, usize, usize) {
        let m = self.model;
        let soft = self.soften(g);
        // As in `at`: the joined distance, and the nearest shape's own, by
        // which colours are told apart.
        let mut d = 1e9f32;
        let mut own = 1e9f32;
        let mut out = Paint::default();
        let mut item = g.items[0];
        let mut by = item;
        // The colour that lies on top, for paint that keeps to one.
        let mut top = m.items[item].colour;
        let mut pressed = Pressed::default();
        let mut outer: Vec<(f32, f32, Paint, usize, usize, usize)> = Vec::new();
        let mut walk = g.near(p);
        while let Some(step) = walk.step() {
            let i = match step {
                Step::Item(i) => *i,
                Step::In(lo, hi, k, end) => {
                    if (*lo - p).max(p - *hi).max(Vec3::ZERO).length() > d + k.max(soft * 1.5) {
                        walk.past(*end);
                    } else {
                        outer.push((std::mem::replace(&mut d, 1e9), std::mem::replace(&mut own, 1e9), out, item, top, by));
                    }
                    continue;
                }
                Step::Out(k) => {
                    if let Some((e, mine, was, wi, wt, wb)) = outer.pop() {
                        let kc = (k * 0.03).max(1e-6);
                        let t = if e > 1e8 {
                            0.0
                        } else if d > 1e8 {
                            1.0
                        } else {
                            ((own - mine) / kc * 0.5 + 0.5).clamp(0.0, 1.0)
                        };
                        out = out.mix(was, t);
                        if t > 0.5 {
                            by = wb;
                        }
                        if mine < own {
                            (own, item, top) = (mine, wi, wt);
                        }
                        d = d.min(e);
                    }
                    continue;
                }
            };
            let it = &m.items[i];
            let (lo, hi) = self.boxes[i];
            let far = (lo - p).max(p - hi).max(Vec3::ZERO).length();
            let k = it.blend.max(m.parts[it.part].melt).max(soft * 1.5);
            match it.op {
                Op::Add => {
                    if far > d + k {
                        continue;
                    }
                    let e = it.distance(p);
                    // Colours meet over a much shorter way than shapes do.
                    // A melted joint keeps a clean line, `blend=` mixes more.
                    let kc = (it.blend * 0.1).max(k * 0.015).max(1e-6);
                    let t = ((own - e) / kc * 0.5 + 0.5).clamp(0.0, 1.0);
                    let t = if d > 1e8 { 1.0 } else { t };
                    if t > 0.0 {
                        out = if t >= 1.0 {
                            self.item_paint(i, p, g.least)
                        } else {
                            out.mix(self.item_paint(i, p, g.least), t)
                        };
                    }
                    if t >= 0.5 {
                        by = i;
                    }
                    if e < own {
                        (own, item, top) = (e, i, it.colour);
                    }
                    let h = (k - (d - e).abs()).max(0.0) / k.max(1e-9);
                    d = d.min(e) - h * h * k * 0.25;
                }
                Op::Paint => {
                    let here = match &it.only {
                        None => true,
                        Some(Only::Colour(c)) => *c == top,
                        Some(Only::Parts(p)) => p.contains(&m.items[item].part),
                    };
                    if !here {
                        continue;
                    }
                    // Hairs of one colour lie over the next.
                    let mut hair = self.hairs(i);
                    hair.y = hair.y.min(self.slim[i] * it.stretch * 0.6);
                    let soft = it.blend.max(self.soft).max(hair.y * 0.3);
                    if far > soft * 0.5 + self.least + hair.y * 0.4 {
                        continue;
                    }
                    let mut e = if it.lay == Lay::Line && hair.x <= 0.0 {
                        self.lies(i).distance_within(p, soft * 0.5 + 1e-6)
                    } else {
                        self.edge(i, p)
                    };
                    if hair.x > 0.0 && e.abs() < soft * 0.5 + hair.y * 0.4 {
                        let way = self.coat.way(m, item, p);
                        e += crate::coat::strands(p, way, hair.x.max(g.least)) * hair.y * 0.4;
                    }
                    let t = if soft > 0.0 {
                        (0.5 - e / soft).clamp(0.0, 1.0)
                    } else {
                        (e < 0.0) as u8 as f32
                    };
                    if t > 0.0 {
                        out = out.mix(self.item_paint(i, p, g.least), t);
                    }
                    if t >= 0.5 {
                        by = i;
                        top = it.colour;
                    }
                }
                Op::Cut => {
                    if far > self.size * 0.01 {
                        continue;
                    }
                    let e = -it.distance(p);
                    if e > -self.size * 0.002 && it.colour != m.items[item].colour {
                        out = self.item_paint(i, p, g.least);
                        by = i;
                        top = it.colour;
                    }
                    let e = if it.depth > 0.0 { e.min(d + it.depth) } else { e };
                    d = d.max(e);
                    own = own.max(e);
                }
                Op::Keep => {
                    let e = it.distance(p);
                    d = d.max(e);
                    own = own.max(e);
                }
                Op::Press(by) => {
                    let felt = self.felt(i, p);
                    let more = pressed.more(it.lay, by * felt);
                    d -= more;
                    own -= more;
                    // Little light comes into a narrow groove.
                    if by < 0.0 && it.lay == Lay::Line {
                        out.rgb *= 1.0 - (-by / self.width(i)).min(0.6) * 1.1 * (felt * 4.0).min(1.0);
                    }
                }
            }
        }
        (out, item, by)
    }

    /// What raised, dented and painted strokes do to a place on a skin that
    /// is there already: how far it moves out, and its colour.
    /// `on`: the part the place is on; paint colours only its own part.
    pub fn worked(&self, p: Vec3, paint: Paint, on: usize) -> (f32, Paint) {
        let (mut up, mut out) = (0.0, paint);
        let mut pressed = Pressed::default();
        for (i, it) in self.model.items.iter().enumerate() {
            let (lo, hi) = self.boxes[i];
            match it.op {
                Op::Press(by) => up += pressed.more(it.lay, by * self.felt(i, p)),
                Op::Paint
                    if it.part == on
                        && !matches!(&it.only, Some(Only::Parts(p)) if !p.contains(&on))
                        && (lo - p).max(p - hi).max(Vec3::ZERO).length() <= it.blend * 0.5 =>
                {
                    let e = self.edge(i, p);
                    let t = if it.blend > 0.0 {
                        (0.5 - e / it.blend).clamp(0.0, 1.0)
                    } else {
                        (e < 0.0) as u8 as f32
                    };
                    if t > 0.0 {
                        out = out.mix(self.item_paint(i, p, 0.0), t);
                    }
                }
                _ => {}
            }
        }
        (up, out)
    }

    /// Colour with the style laid over it. `n` points out of the surface.
    pub fn finish(&self, paint: Paint, p: Vec3, n: Vec3) -> Paint {
        self.finish_with(paint, p, n, self.corners(p, n, false), None)
    }

    /// [`Field::finish`] as if nothing stood around the place.
    pub fn finish_open(&self, paint: Paint, p: Vec3, n: Vec3) -> Paint {
        self.finish_with(paint, p, n, Around::default(), None)
    }

    /// What stands around a place on the surface of the groups `near`. It
    /// changes slowly along the surface, so pictures feel it here and there.
    pub fn around(&self, near: &[usize], p: Vec3, n: Vec3) -> Around {
        let all = near.iter().map(|g| (self.at(&self.groups[*g], p).d, *g));
        let d = all.min_by(|a, b| self.told(a.1, a.0).total_cmp(&self.told(b.1, b.0)));
        let d = d.map_or(f32::MAX, |d| d.0);
        let far = self.size * 0.02;
        let p = if d == f32::MAX { p } else { p - n * d.clamp(-far, far) };
        // Light that comes in from all around, near and far.
        let (mut hid, mut w, mut all) = (0.0, 1.0, 0.0);
        let mut tight = 0.0f32;
        for k in [0.004f32, 0.012, 0.03, 0.07] {
            let h = self.size * k;
            let shut = 1.0 - (self.solid(p + n * h, h) / h).clamp(0.0, 1.0);
            if k < 0.02 {
                tight = tight.max(shut * if k < 0.01 { 1.0 } else { 0.5 });
            }
            hid += w * shut;
            all += w;
            w *= 0.8;
        }
        Around {
            hid: hid / all,
            tight,
            ..self.corners(p, n, self.model.style.get("patina") > 0.0)
        }
    }

    /// Corners to darken and ridges to brighten, as far as the style asks.
    /// `ridges`: feel for them whatever the style says.
    fn corners(&self, p: Vec3, n: Vec3, ridges: bool) -> Around {
        let s = &self.model.style;
        let k = self.size;
        let mut o = Around::default();
        if s.get("shade") > 0.0 {
            // How open the place is: what is met going straight out.
            let mut w = 0.5;
            for i in 1..=4 {
                let h = k * 0.011 * i as f32 * i as f32;
                let q = p + n * h;
                // Far off, a rough answer is as good.
                let d = if i > 1 { self.roughly(q) } else { self.solid(q, h) };
                o.corner += w * (1.0 - (d / h).clamp(0.0, 1.0));
                w *= 0.75;
            }
        }
        if ridges || s.get("edges") > 0.0 {
            let h = k * if ridges { 0.003 } else { 0.006 };
            let d = self.solid(p - n * h, h);
            // On a ridge the way in is short on all sides.
            let e = ((h + d) / h).clamp(0.0, 1.0);
            let side = n.any_orthonormal_vector();
            let up = n.cross(side);
            let ridge: f32 = [side, -side, up, -up]
                .iter()
                .map(|v| (self.solid(p + *v * h * 1.4 - n * h * 0.25, h * 2.0) / h).clamp(0.0, 1.0))
                .sum::<f32>()
                * 0.4;
            o.ridge = (ridge + e * 0.3).clamp(0.0, 1.0);
        }
        self.exposed(p, n, &mut o);
        o
    }

    /// Whether wear may lie on an item of the model.
    fn wears(&self, item: u32) -> bool {
        self.model.items.get(item as usize).is_some_and(|i| i.word != crate::body::WORD)
    }

    /// What wear asks of a place: is it low, on an edge, under a ledge?
    fn exposed(&self, p: Vec3, n: Vec3, o: &mut Around) {
        let all = &self.model.weather;
        if all.is_empty() {
            return;
        }
        let whole = self.size;
        let side = n.any_orthonormal_vector();
        let up = n.cross(side);
        // Close by: do the sides fall away, or stand up?
        let h = (whole * 0.007).max(self.grid * 0.8);
        let round = [side, -side, up, -up, (side + up) * 0.707, (side - up) * -0.707];
        let falls = |h: f32| {
            let far = |v: &Vec3| (self.solid(p + *v * h, h) / h).clamp(-1.0, 1.0);
            round.iter().map(far).sum::<f32>() / 6.0
        };
        let mean = falls(h);
        o.out = (mean * 3.0).clamp(0.0, 1.0);
        // Knocks reach a little way in from an edge.
        if all.iter().any(|w| w.by_edge()) {
            o.out = o.out.max((falls(h * 3.5) * 3.0).clamp(0.0, 0.75));
        }
        // Faces feel edges at their corners, pictures for each dot.
        if self.grid == 0.0 && self.soft == 0.0 {
            self.edges(p, n, o, true);
        }
        // Farther out: how much of the way out is blocked.
        let reach = all.iter().filter_map(|w| w.reach).fold(0.0, f32::max);
        let reach = if reach > 0.0 { reach } else { whole * 0.05 }.max(self.grid * 2.5);
        let mut low = (-mean * 2.0).clamp(0.0, 1.0);
        for k in [0.2f32, 0.5, 1.0] {
            let h = reach * k;
            let d = self.solid(p + n * h, h);
            low += 0.45 * (1.0 - (d / h).clamp(0.0, 1.0));
        }
        o.low = low.min(1.0);
        if all.iter().any(|w| w.way == crate::weather::Way::Drips) {
            let flat = Vec3::new(n.x, 0.0, n.z).normalize_or(n);
            let h = (whole * 0.009).max(self.grid * 0.9);
            let long = whole * 0.25;
            // Climbs beside the wall until something hangs over it.
            let mut t = 0.0;
            while t < long {
                let d = self.solid(p + flat * h + Vec3::Y * t, h * 4.0);
                if d < h * 0.6 {
                    o.drip = 1.0 - (t / long).sqrt();
                    break;
                }
                t += d.max(h * 0.5);
            }
        }
    }

    /// A colour with the wear of the text laid over it.
    fn worn(&self, c: &mut Paint, p: Vec3, n: Vec3, round: &Around) {
        if self.model.weather.is_empty() || !self.wears(c.item) {
            return;
        }
        let i = &self.model.items[c.item as usize];
        for w in self.model.weather.iter().filter(|w| w.takes(i.colour, i.part)) {
            w.over(c, p, n, round, self.size, self.grid);
        }
    }

    /// Feels a place for wear that follows single edges and grooves. `n`
    /// looks out of the surface; `near`: an edge may be close by.
    fn edges(&self, p: Vec3, n: Vec3, o: &mut Around, near: bool) {
        let all = self.model.weather.iter().filter(|w| w.by_edge());
        // As fine as dots, or faces, can show it.
        o.least = if self.soft > 0.0 { self.soft * 1.25 } else { self.size / 320.0 };
        let w = all.map(|w| w.width(self.size, o.least)).fold(0.0, f32::max);
        if w <= 0.0 {
            return;
        }
        let out = w * 2.0;
        o.pit = 1.0 - (self.solid(p + n * out, out) / out).clamp(0.0, 1.0);
        if !near {
            return;
        }
        let h = w * crate::weather::REACH;
        let side = n.any_orthonormal_vector();
        let up = n.cross(side);
        // Straight on from here: over an edge the surface is left behind.
        let (mut far, mut both, mut way) = (0.0f32, 0.0f32, Vec3::ZERO);
        for v in [
            side,
            up,
            (side + up) * std::f32::consts::FRAC_1_SQRT_2,
            (side - up) * std::f32::consts::FRAC_1_SQRT_2,
        ] {
            let d = [v, -v].map(|v| {
                let d = self.solid(p + v * h, h).clamp(0.0, h);
                way += v * d;
                d
            });
            far = far.max(d[0]).max(d[1]);
            both = both.max(d[0].min(d[1]));
        }
        if way.length() > h * 0.2 {
            far = far.max(self.solid(p + way.normalize() * h, h).clamp(0.0, h));
        }
        // On a rounded edge it falls away to both sides.
        let round = w * (1.5 - 2.2 * both / h);
        let rim = if both / h > 0.16 { (h - far).min(round) } else { h - far };
        o.rim = (rim < h * 0.97).then_some(rim.max(0.0));
    }

    /// How far wear moves a place on an item out or in.
    pub fn eaten(&self, item: u32, p: Vec3, n: Vec3, round: &Around) -> f32 {
        if self.model.weather.is_empty() || !self.wears(item) {
            return 0.0;
        }
        let i = &self.model.items[item as usize];
        let thick = i.shape.thinnest() * i.stretch * 0.2;
        let on = self.model.weather.iter().filter(|w| w.takes(i.colour, i.part));
        on.map(|w| w.height(p, n, round, self.size))
            .sum::<f32>()
            .clamp(-thick, thick.max(self.size * 0.002))
    }

    /// The colour of wear alone at a place, and how high it is there.
    pub fn wear_at(&self, item: u32, p: Vec3, n: Vec3) -> (Vec3, f32) {
        let mut round = Around::default();
        self.exposed(p, n, &mut round);
        let mut c = Paint {
            rgb: self
                .model
                .items
                .get(item as usize)
                .map_or(Vec3::splat(0.5), |i| self.model.colours[i.colour].rgb),
            item,
            ..Paint::default()
        };
        self.worn(&mut c, p, n, &round);
        (c.rgb, self.eaten(item, p, n, &round))
    }

    /// Light that runs over fur: without it a black coat is one dark patch.
    fn sheen(&self, o: &mut Paint, n: Vec3) {
        if o.coat.x <= 0.0 {
            return;
        }
        let Some(it) = self.model.items.get(o.item as usize) else { return };
        let light = o.rgb.dot(Vec3::new(0.3, 0.59, 0.11));
        let usual = 0.6 * (1.0 - light / 0.3).clamp(0.0, 1.0);
        let much = self.model.colours[it.colour].sheen.unwrap_or(usual);
        let up = n.y.max(0.0).powf(1.6) + 0.18 * (1.0 - n.y.abs());
        o.rgb = (o.rgb + (o.rgb * 0.5 + Vec3::new(0.27, 0.28, 0.31)) * much * up).min(Vec3::ONE);
        o.rough += (o.rough.min(0.42) - o.rough) * much;
    }

    /// What use leaves on a surface, too small for faces and voxels: grit
    /// and small stains on what is dull, dirt in narrow corners, bright
    /// scratches on metal, edges rubbed pale. `dot`: the size of the
    /// picture's dots; nothing finer is laid on.
    fn patina(&self, o: &mut Paint, p: Vec3, n: Vec3, m: Vec3, round: &Around, dot: f32) {
        let much = self.model.style.get("patina");
        let Some(it) = self.model.items.get(o.item as usize) else { return };
        // A real thing's picture has its own.
        if much <= 0.0 || o.glow > 0.25 || o.clear > 0.0 || matches!(it.shape, Shape::Skin(_)) {
            return;
        }
        let ramp = |a: f32, b: f32, v: f32| {
            let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // Leaves and blades of grass crowd each other, but gather no dirt.
        let leaf = matches!(it.shape, Shape::Plate { .. } | Shape::Tube { .. })
            && o.metal < 0.5
            && it.shape.thinnest() * it.stretch < self.size * 0.004
            && o.rgb.y > o.rgb.x.max(o.rgb.z) * 1.08;
        if leaf {
            return;
        }
        // Paint and polish stay clean.
        let dull = ramp(0.25, 0.6, o.rough) * much;
        // Dark marks on pale cloth and plaster look like mould.
        let light = o.rgb.dot(Vec3::new(0.3, 0.59, 0.11));
        let dull = dull * (1.0 - 0.65 * ramp(0.5, 0.8, light));
        // Surfaces with a pattern keep it clear to see.
        let plain = match o.surface {
            Surface::Smooth => 1.0,
            Surface::Wood | Surface::Planks | Surface::Marble | Surface::Knit | Surface::Wicker | Surface::Cloth => 0.35,
            s if s.is_deep() || matches!(s, Surface::Fur | Surface::Feathers | Surface::Scales) => 0.0,
            _ => 0.7,
        };
        let q = p / self.size;
        let grit = |every: f32, seed: u32| {
            let seen = ramp(1.2, 2.4, 1.0 / every * self.size / dot);
            if seen > 0.0 { noise::smooth(q * every, seed) * seen } else { 0.0 }
        };
        let fine = grit(420.0, 2101) * 0.45 + grit(190.0, 2102) * 0.4 + grit(70.0, 2103) * 0.35;
        let patch = noise::rough(q * 5.0, 2105) + noise::rough(q * 37.0, 2109) * 0.25;
        let stain = ramp(0.22, 0.4, patch);
        // Small pits and splashes with a clean rim, a few of them.
        let (a, _, id) = noise::cells(q * 60.0, 2113);
        let speck = (1.0 - ramp(0.1, 0.2, a * (1.4 - id * 0.6))) * ramp(0.45, 0.6, id);
        // Water runs down what stands upright.
        let run = ramp(0.2, 0.6, noise::smooth(q * Vec3::new(75.0, 4.0, 75.0), 2117)) * (1.0 - n.y.abs());
        let mut c = o.rgb;
        c *= 1.0 + dull * plain * (fine * 0.24 - stain * 0.08 - speck * 0.24 - run * 0.08);
        o.rough += dull * plain * (stain * 0.1 + fine * 0.08);
        if o.metal > 0.5 {
            // What a polished metal would mirror: a sky, a dark band where the
            // things around it stand, warm ground, and two lights that every
            // small dent catches. In a plain light it is one flat tone.
            let shine = self.model.colours[it.colour].mirror * (1.0 - ramp(0.25, 0.6, o.rough));
            if shine > 0.0 {
                let blur = 0.25 + o.rough;
                let up = m.y + noise::smooth(q * 5.0, 2151) * 0.1;
                let band = (-((up + 0.3) / (0.2 + blur * 0.3)).powi(2)).exp();
                let below = ramp(-0.1, -0.8, up);
                // Walls are no single tone: they mirror one side of the room.
                let side = (m.x * 2.6 + m.z * 1.7 + noise::smooth(q * 4.0, 2157) * 0.5).sin() * (1.0 - up * up).max(0.0);
                let tone = 1.0 + 0.14 * side + 0.16 * ramp(0.0, 0.8, up) - 0.62 * band - 0.22 * below;
                let light = |x: f32, y: f32, z: f32| ramp(0.9 - blur * 0.42, 1.0, m.dot(Vec3::new(x, y, z).normalize()));
                let lit = light(0.55, 0.62, 0.45)
                    .max(light(-0.6, 0.55, -0.5) * 0.85)
                    .max(light(0.3, 0.4, -0.85) * 0.45);
                c *= 1.0 + shine * 1.4 * (tone - 1.0);
                c = c.lerp(c.lerp(Vec3::ONE, 0.45) * 1.25, (lit * shine * 1.5).min(0.9));
            }
            // Where no cloth comes to rub it, metal goes dark.
            let deep = ramp(0.12, 0.6, round.hid) * much.min(1.5);
            c = c.lerp(c * Vec3::new(0.42, 0.37, 0.33), deep * 0.6);
            c *= 1.0 - much * plain * 0.1 * ramp(-0.1, 0.5, noise::rough(q * 11.0, 2153));
            let scratch = [(0.94, 0.05, 0.35), (0.08, 0.86, 0.5), (0.6, 0.5, 0.05)]
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let line = noise::smooth(q * Vec3::from(*d) * 130.0, 2121 + i as u32).abs();
                    (1.0 - ramp(0.0, 0.07, line)) * ramp(0.15, 0.5, noise::smooth(q * 9.0, 2131 + i as u32))
                })
                .fold(0.0, f32::max);
            // Polish has fewer, or they look like cracks.
            let scratch = scratch * ramp(0.12, 0.38, o.rough);
            c *= 1.0 + much * plain * (scratch * 0.22 - stain * 0.12);
        }
        let uneven = noise::rough(q * 42.0, 2141);
        let dirt = (round.tight * (1.0 + 0.6 * uneven)).clamp(0.0, 1.0) * much.min(1.0);
        c = c.lerp(c * Vec3::new(0.4, 0.35, 0.31), dirt * 0.6);
        // Only the edge itself, here and there: a pale rim all round is a toy's.
        let rub = ramp(0.45, 0.9, round.ridge) * ramp(-0.1, 0.45, uneven) * much * (0.35 + 0.65 * ramp(0.2, 0.5, o.rough));
        c = c.lerp((c * 1.3 + Vec3::splat(0.05)).min(Vec3::ONE), rub.min(1.0) * 0.8);
        o.rgb = c;
    }

    /// What makes glass more than an even film: it is darker and deeper where
    /// it is thick and along its edges, and mirrors the bright windows of a
    /// room. `m`: the way the place faces with all its bumps.
    fn glaze(&self, o: &mut Paint, item: u32, g: &Group, p: Vec3, m: Vec3) {
        let Some(it) = self.model.items.get(item as usize) else { return };
        let c = &self.model.colours[it.colour];
        if c.clear <= 0.0 || c.mirror <= 0.0 || c.glow > 0.25 || self.detail <= 0.0 {
            return;
        }
        let ramp = |a: f32, b: f32, v: f32| {
            let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // Wings, gauze and ice are dull: nothing is mirrored there.
        let shine = c.mirror * 2.0 * (1.0 - ramp(0.12, 0.35, c.rough));
        if shine <= 0.0 {
            return;
        }
        // Goes on from the surface until it leaves (`into`) or meets the
        // glass, and tells how far that was.
        let go = |g: &Group, way: Vec3, into: f32, most: f32| {
            let mut t = self.size * 0.002;
            for _ in 0..14 {
                let d = self.at(g, p + way * t).d * into;
                if d < self.size * 1e-4 {
                    return t;
                }
                t += d.max(self.size * 0.0015);
                if t > most {
                    break;
                }
            }
            most
        };
        if o.clear > 0.0 {
            let thick = go(g, -m, -1.0, self.size * 0.2) / self.size;
            // Water and window glass stay clear however deep.
            let dense = ramp(0.02, 0.12, thick) * (1.0 - 0.75 * ramp(0.45, 0.7, c.clear));
            let deep = 1.0 + dense;
            o.clear = c.clear.powf(deep);
            // Light that goes a longer way through takes on more colour.
            let grey = o.rgb.dot(Vec3::new(0.3, 0.59, 0.11));
            let pure = (Vec3::splat(grey) + (o.rgb - Vec3::splat(grey)) * 1.35).max(Vec3::ZERO);
            o.rgb = pure * (0.9 - 0.14 * dense);
        }
        // The far wall of a bottle, seen through the near one, and what is
        // in it mirror less.
        let most = self.size * 0.8;
        let close = self.size * 0.05;
        let holds = |h: &Group| h.clear && !std::ptr::eq(g, h) && (h.lo - p).max(p - h.hi).max_element() < close;
        let inside =
            o.clear > 0.0 && (go(g, m, 1.0, most) < most || self.groups.iter().filter(|h| holds(h)).any(|h| go(h, m, 1.0, close) < close));
        if inside {
            o.rough = o.rough.max(0.45);
        }
        // Tall windows all round, one wide and one narrow pane each, that
        // move along a flat side as the eye would.
        let flat = Vec3::new(m.x, 0.0, m.z);
        let side = flat.length();
        if side < 0.3 {
            return;
        }
        let q = (p - (self.lo + self.hi) * 0.5) / self.size;
        let along = q.dot(Vec3::new(m.z, 0.0, -m.x) / side) + q.y * 0.45;
        let turn = std::f32::consts::FRAC_PI_2;
        let a = m.x.atan2(m.z) + along * 0.9 + 0.35;
        let a = (a / turn - (a / turn).round()) * turn;
        let soft = 0.02 + c.rough * 0.4;
        let bar = |mid: f32, half: f32| 1.0 - ramp(half - soft, half + soft, (a - mid).abs());
        let up = m.y / side;
        let gate = ramp(-0.55, -0.35, up) * (1.0 - ramp(1.0, 1.3, up));
        // The bar of the window itself.
        let gate = gate * (1.0 - 0.8 * (1.0 - ramp(0.03, 0.03 + soft, (up - 0.42).abs())));
        let lit = (bar(-0.06, 0.11) * 0.65).max(bar(0.15, 0.03) * 0.45) * gate;
        // Dark lenses stay dark under it.
        let dark = 1.0 - 0.45 * ramp(0.35, 0.1, o.rgb.max_element());
        let lit = (lit * shine * dark * if inside { 0.25 } else { 1.0 }).min(0.92);
        o.rgb = o.rgb.lerp(Vec3::new(0.97, 0.985, 1.0), lit.powf(0.5));
        if o.clear > 0.0 {
            o.clear = (o.clear * (1.0 - lit)).max(0.05);
        }
    }

    /// `dot`: where the colour goes into a picture, the size of a dot there
    /// and the way it faces with all its fine bumps.
    fn finish_with(&self, paint: Paint, p: Vec3, n: Vec3, round: Around, dot: Option<(f32, Vec3)>) -> Paint {
        let s = &self.model.style;
        let mut o = paint;
        self.sheen(&mut o, n);
        self.worn(&mut o, p, n, &round);
        // Shine and pictures want clean colour: no clouds on a car's paint.
        let mut clouds = 1.0;
        if let Some((dot, fine)) = dot {
            clouds = 0.45 * ((o.rough - 0.25) / 0.35).clamp(0.0, 1.0);
            self.patina(&mut o, p, n, fine, &round, dot);
        }
        o.item = u32::MAX;
        let k = self.size;
        let mut c = o.rgb;
        let mono = s.get("mono") as i32;
        if mono > 0 {
            let l = c.dot(Vec3::new(0.3, 0.59, 0.11));
            let (dark, pale, rough, metal) = match mono {
                1 => (0x6f6b64, 0xb9b3a6, 0.9, 0.0),
                2 => (0x4a2f18, 0xa9713a, 0.45, 0.85),
                3 => (0x8e4b34, 0xc9805f, 0.85, 0.0),
                4 => (0x6d4526, 0xb98550, 0.7, 0.0),
                5 => (0x1c1a1a, 0xf1ead9, 1.0, 0.0),
                6 => (0x9c6a14, 0xf2c14e, 0.3, 0.95),
                _ => (0x5fa8cf, 0xdff4ff, 0.12, 0.0),
            };
            let col = |h: u32| Vec3::new((h >> 16) as f32, (h >> 8 & 255) as f32, (h & 255) as f32) / 255.0;
            c = col(dark).lerp(col(pale), (l * 0.9 + 0.12).clamp(0.0, 1.0));
            o.rough = rough;
            o.metal = metal;
            o.surface = Surface::Smooth;
        }
        let flat = c.dot(Vec3::new(0.3, 0.59, 0.11));
        c = Vec3::splat(flat) + (c - Vec3::splat(flat)) * s.get("sat");
        c = (c - Vec3::splat(0.45)) * s.get("contrast") + Vec3::splat(0.45);
        c *= s.get("bright");
        let warm = s.get("warm");
        c += Vec3::new(warm, warm * 0.2, -warm);
        let grain = s.get("grain");
        if grain > 0.0 {
            let v = noise::rough(p * (9.0 / k), 61) * 0.7 + noise::rough(p * (34.0 / k), 62) * 0.3;
            c *= 1.0 + v * grain * 2.0 * clouds;
        }
        let light = s.get("light");
        if light > 0.0 {
            let h = ((p.y - self.lo.y) / (self.hi.y - self.lo.y).max(1e-6)).clamp(0.0, 1.0);
            c *= 1.0 + light * (h - 0.6) * 0.9 + light * n.y * 0.45;
        }
        let shade = s.get("shade");
        let edges = s.get("edges");
        if shade > 0.0 {
            let hid = (round.corner * 0.95).min(1.0);
            // Shadows lean to a cooler, deeper colour, as painters do.
            c = c.lerp(c * Vec3::new(0.36, 0.28, 0.4), hid * shade.min(1.0));
        }
        if edges > 0.0 {
            let r = round.ridge * edges;
            c = c.lerp((c * 1.45 + Vec3::splat(0.07)).min(Vec3::ONE), r);
        }
        let steps = s.get("steps");
        if steps >= 2.0 {
            // Steps of light, not of each colour: no odd hues between.
            let l = c.max_element().max(1e-4);
            c *= ((l * steps).round().max(0.35) / steps) / l;
        }
        o.rough = (o.rough - s.get("gloss")).clamp(0.05, 1.0);
        o.rgb = c.clamp(Vec3::ZERO, Vec3::ONE);
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The grid only leaves out what does not matter: places far from every
    /// shape once found nothing at all there.
    #[test]
    fn the_grid_feels_what_the_whole_group_feels() {
        let mut divided = 0;
        for name in ["dragon", "ranger", "demon"] {
            let Some((_, text)) = crate::EXAMPLES.iter().find(|e| e.0 == name) else {
                panic!("no example {name}");
            };
            let text = text.replace("locks=800", "locks=80").replace("locks=500", "locks=50");
            let m = crate::parse(&text).unwrap().posed();
            let f = Field::new(&m);
            for g in f.groups.iter().filter(|g| g.grid.is_some()) {
                divided += 1;
                let plain = g.clone_steps();
                let size = g.hi - g.lo;
                for i in 0..4000u32 {
                    let at = |k: f32| (i as f32 * k + 0.5).fract();
                    let p = g.lo + size * Vec3::new(at(0.754_877_7), at(0.569_840_3), at(0.327_18));
                    let (a, b) = (f.at(g, p).d, f.at(&plain, p).d);
                    let off = (a - b).abs();
                    let fine = off < f.size * 0.002 || b > 0.0 && off < b * 0.25;
                    assert!(fine, "{name} at {p}: {a} with the grid, {b} without");
                }
            }
        }
        assert!(divided > 0);
    }
}
