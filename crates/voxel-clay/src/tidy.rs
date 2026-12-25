//! Voxels looked over once more: shades within one colour run together,
//! lone specks, bumps and pits go, and there are no more colours than asked
//! for. Everything is judged from all sides at once, so that the two halves
//! of a mirrored model stay alike.

use std::collections::HashMap;

use glam::{IVec3, Vec3};

use crate::field::Paint;

/// What is known of a voxel besides its colour.
#[derive(Clone, Copy, Debug)]
pub struct Told {
    /// The item that gave the colour; [`Told::WORN`] for skin and clothes.
    pub by: u32,
    /// The group of shapes that fills it.
    pub group: u32,
    /// Placed on purpose: stays as it is.
    pub fixed: bool,
}

impl Told {
    pub const WORN: u32 = u32::MAX;
}

/// What the items that colour voxels are like.
pub struct Look<'a> {
    /// By item: the number of its colour.
    pub colour: &'a dyn Fn(u32) -> u32,
    /// By item: grainy, so that some of its variation stays.
    pub grain: &'a dyn Fn(u32) -> bool,
    /// By item: only ever a few voxels big.
    pub small: &'a dyn Fn(u32) -> bool,
}

type Cell = (IVec3, Paint, u32);

/// Which voxel is where, in blocks of voxels: only those with something in
/// them take room.
pub struct Grid {
    size: IVec3,
    /// How many blocks there are each way.
    blocks: IVec3,
    /// By block: where its voxels start in `all`.
    from: Vec<u32>,
    all: Vec<u32>,
}

/// A block is `1 << BLOCK` voxels wide.
const BLOCK: i32 = 4;
const NONE: u32 = u32::MAX;

impl Grid {
    pub fn new(size: IVec3, cells: &[Cell]) -> Grid {
        let blocks = (size + ((1 << BLOCK) - 1)) >> BLOCK;
        let mut out = Grid {
            size,
            blocks,
            from: vec![NONE; blocks.as_i64vec3().element_product().max(0) as usize],
            all: Vec::new(),
        };
        for (i, c) in cells.iter().enumerate() {
            out.set(c.0, i);
        }
        out
    }

    fn block(&self, p: IVec3) -> usize {
        let b = p >> BLOCK;
        ((b.y as usize) * self.blocks.z as usize + b.z as usize) * self.blocks.x as usize + b.x as usize
    }

    pub fn get(&self, p: IVec3) -> Option<usize> {
        if p.cmplt(IVec3::ZERO).any() || p.cmpge(self.size).any() {
            return None;
        }
        let from = self.from[self.block(p)];
        if from == NONE {
            return None;
        }
        Some(self.all[from as usize * BLOCK_FULL + in_block(p)])
            .filter(|i| *i != NONE)
            .map(|i| i as usize)
    }

    pub fn set(&mut self, p: IVec3, i: usize) {
        let b = self.block(p);
        if self.from[b] == NONE {
            self.from[b] = (self.all.len() / BLOCK_FULL) as u32;
            self.all.resize(self.all.len() + BLOCK_FULL, NONE);
        }
        self.all[self.from[b] as usize * BLOCK_FULL + in_block(p)] = i as u32;
    }
}

/// Voxels in a block.
const BLOCK_FULL: usize = 1 << (3 * BLOCK);

fn in_block(p: IVec3) -> usize {
    let q = p & ((1 << BLOCK) - 1);
    ((q.y << (2 * BLOCK)) | (q.z << BLOCK) | q.x) as usize
}

const SIDES: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

fn round_about() -> impl Iterator<Item = IVec3> {
    (0..27)
        .filter(|k| *k != 13)
        .map(|k| IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1))
}

/// Real things are rough all over: their bumps of a voxel or two on a side go
/// and their notches fill, so that sides and edges read. `real`: which cells
/// are such a thing's.
pub fn even(cells: &mut Vec<Cell>, told: &mut Vec<Told>, size: IVec3, real: impl Fn(&Told) -> bool, dug: impl Fn(IVec3) -> bool) {
    for _ in 0..2 {
        let grid = Grid::new(size, cells);
        let full = |p: IVec3| grid.get(p).is_some();
        let mut gone = vec![false; cells.len()];
        let mut near: Vec<IVec3> = Vec::new();
        for (i, c) in cells.iter().enumerate().filter(|(i, _)| real(&told[*i])) {
            let mut open = SIDES.iter().filter(|s| !full(c.0 + **s)).copied();
            let Some(first) = open.next() else { continue };
            for up in std::iter::once(first).chain(open) {
                near.push(c.0 + up);
                // Next to nothing beside it, on ground that is whole.
                let level = |h: i32| round_about().filter(|q| q.dot(up) == h && full(c.0 + *q)).count();
                gone[i] |= full(c.0 - up) && level(1) == 0 && level(0) <= 2 && level(-1) == 9;
            }
        }
        near.sort_unstable_by_key(|p| p.to_array());
        near.dedup();
        let mut new = Vec::new();
        for p in near {
            let round = round_about().filter(|q| full(p + *q)).count();
            if round < 17 || dug(p) {
                continue;
            }
            if let Some(i) = SIDES.iter().filter_map(|s| grid.get(p + *s)).find(|i| real(&told[*i]) && !gone[*i]) {
                new.push(((p, cells[i].1, cells[i].2), told[i]));
            }
        }
        let mut k = gone.iter();
        cells.retain(|_| !k.next().unwrap_or(&false));
        let mut k = gone.iter();
        told.retain(|_| !k.next().unwrap_or(&false));
        for (c, t) in new {
            cells.push(c);
            told.push(t);
        }
    }
}

/// Takes voxels away that nothing asked for: loose crumbs and single bumps
/// on a side; fills single pits unless `dug` says that they are meant.
pub fn shape(cells: &mut Vec<Cell>, told: &mut Vec<Told>, size: IVec3, look: &Look, dug: impl Fn(IVec3) -> bool) {
    if cells.len() < 60 {
        return;
    }
    let grid = Grid::new(size, cells);
    let keep = |i: usize| told[i].fixed || told[i].by == Told::WORN || (look.small)(told[i].by);
    let mut gone = vec![false; cells.len()];
    let mut pits: Vec<IVec3> = Vec::new();
    for i in 0..cells.len() {
        let p = cells[i].0;
        let full: u32 = SIDES
            .iter()
            .enumerate()
            .map(|(k, s)| (grid.get(p + *s).is_some() as u32) << k)
            .sum();
        if full.count_ones() <= 1 && !keep(i) {
            // A bump has nothing beside it either; what goes on is a rod.
            let floor = SIDES.iter().enumerate().find(|(k, _)| full >> k & 1 == 1).map(|k| *k.1);
            let alone = round_about()
                .filter(|q| floor.is_none_or(|f| q.dot(f) <= 0))
                .all(|q| grid.get(p + q).is_none());
            let wall = floor.is_some_and(|f| round_about().filter(|q| q.dot(f) == 1).all(|q| grid.get(p + q).is_some()));
            gone[i] = alone && (floor.is_none() && round_about().all(|q| grid.get(p + q).is_none()) || wall);
        }
        for s in SIDES {
            let q = p + s;
            if s.y >= 0 && grid.get(q).is_none() && SIDES.iter().filter(|t| grid.get(q + **t).is_some()).count() == 5 {
                pits.push(q);
            }
        }
    }
    pits.sort_unstable_by_key(|p| p.to_array());
    pits.dedup();
    for p in pits {
        if dug(p) {
            continue;
        }
        // As the most of those around it.
        let near: Vec<usize> = SIDES.iter().filter_map(|s| grid.get(p + *s)).collect();
        if near
            .iter()
            .any(|i| gone[*i] || told[*i].fixed || told[*i].by != Told::WORN && (look.small)(told[*i].by) || cells[*i].1.clear > 0.0)
        {
            continue;
        }
        let like = |i: usize| {
            near.iter()
                .filter(|j| told[**j].by == told[i].by && cells[**j].2 == cells[i].2)
                .count()
        };
        if let Some(i) = near.iter().copied().max_by_key(|i| (like(*i), std::cmp::Reverse(told[*i].by))) {
            cells.push((p, cells[i].1, cells[i].2));
            told.push(told[i]);
            gone.push(false);
        }
    }
    let mut k = gone.iter();
    cells.retain(|_| !k.next().unwrap_or(&false));
    let mut k = gone.iter();
    told.retain(|_| !k.next().unwrap_or(&false));
}

/// Shades closer than this are one tone of a colour.
const TONE: f32 = 0.13;

/// Evens out colours. `much`: 0 not at all, 1 fully.
pub fn colours(cells: &mut [Cell], told: &[Told], size: IVec3, look: &Look, much: f32) {
    if much <= 0.0 {
        return;
    }
    let grid = Grid::new(size, cells);
    let open = |i: usize| {
        SIDES.iter().any(|s| {
            grid.get(cells[i].0 + *s)
                .is_none_or(|j| cells[j].1.clear > 0.0 && cells[i].1.clear <= 0.0)
        })
    };
    let seen: Vec<u32> = (0..cells.len() as u32).filter(|i| open(*i as usize)).collect();
    let mut nth = vec![u32::MAX; cells.len()];
    for (k, i) in seen.iter().enumerate() {
        nth[*i as usize] = k as u32;
    }
    let key = |i: usize| {
        if told[i].by == Told::WORN {
            u32::MAX
        } else {
            (look.colour)(told[i].by)
        }
    };
    let keys: Vec<u32> = seen.iter().map(|i| key(*i as usize)).collect();
    // Those beside each one, one list after the other.
    let (mut beside, mut ends) = (Vec::new(), vec![0u32]);
    for i in &seen {
        let p = cells[*i as usize].0;
        beside.extend(
            round_about()
                .filter_map(|q| grid.get(p + q))
                .map(|j| nth[j])
                .filter(|k| *k != u32::MAX),
        );
        ends.push(beside.len() as u32);
    }
    let near = |k: usize| &beside[ends[k] as usize..ends[k + 1] as usize];
    let mut rgb: Vec<Vec3> = seen.iter().map(|i| cells[*i as usize].1.rgb).collect();
    let far = |a: Vec3, b: Vec3| (a - b).abs().max_element();
    // Shades of one colour run together; grain keeps most of its own.
    for _ in 0..2 {
        let was = rgb.clone();
        for k in 0..seen.len() {
            // Skin and cloth keep lips and folds; an eye stays an eye.
            let t = &told[seen[k] as usize];
            let (mut sum, mut n) = (was[k], 1.0);
            let tone = if t.by == Told::WORN {
                if t.fixed {
                    continue;
                }
                TONE * 0.55
            } else {
                TONE
            };
            for j in near(k) {
                let j = *j as usize;
                if keys[j] == keys[k] && far(was[j], was[k]) < tone {
                    sum += was[j];
                    n += 1.0;
                }
            }
            let by = t.by;
            let t = if by != Told::WORN && (look.grain)(by) { 0.35 } else { 0.8 };
            rgb[k] = was[k].lerp(sum / n, t * much);
        }
    }
    // Specks take the colour around them.
    let most = (much * 2.0).round() as usize;
    let one = |a: usize, b: usize, rgb: &[Vec3]| {
        let d = far(rgb[a], rgb[b]);
        if keys[a] == keys[b] { d < TONE } else { d < 0.04 }
    };
    for round in 0..2 {
        let mut group = vec![u32::MAX; seen.len()];
        let mut lists: Vec<Vec<u32>> = Vec::new();
        for k in 0..seen.len() {
            if group[k] != u32::MAX {
                continue;
            }
            let id = lists.len() as u32;
            let mut list = vec![k as u32];
            group[k] = id;
            let mut at = 0;
            while at < list.len() {
                let a = list[at] as usize;
                at += 1;
                for b in near(a) {
                    if group[*b as usize] == u32::MAX && one(a, *b as usize, &rgb) {
                        group[*b as usize] = id;
                        list.push(*b);
                    }
                }
            }
            lists.push(list);
        }
        let mut new: Vec<(u32, u32)> = Vec::new();
        for list in lists.iter().filter(|l| l.len() <= if round == 0 { 1 } else { most }) {
            let meant = |k: &u32| {
                let t = &told[seen[*k as usize] as usize];
                t.fixed || t.by != Told::WORN && (look.small)(t.by)
            };
            if list.iter().any(meant) {
                continue;
            }
            let mut count: Vec<(u32, u32, u32)> = Vec::new();
            for k in list {
                for j in near(*k as usize).iter().filter(|j| group[**j as usize] != group[*k as usize]) {
                    let g = group[*j as usize];
                    match count.iter_mut().find(|c| c.1 == g) {
                        Some(c) => c.0 += 1,
                        None => count.push((1, g, *j)),
                    }
                }
            }
            let all: u32 = count.iter().map(|c| c.0).sum();
            let light = |k: u32| (rgb[k as usize].element_sum() * 1000.0) as i32;
            let Some(best) = count.iter().max_by_key(|c| (c.0, lists[c.1 as usize].len(), light(c.2))) else {
                continue;
            };
            // One clear mark on even ground is a feature: an eye, a button.
            let worn = told[seen[list[0] as usize] as usize].by == Told::WORN;
            if worn && best.0 * 10 >= all * 8 && far(rgb[list[0] as usize], rgb[best.2 as usize]) > 0.2 {
                continue;
            }
            new.extend(list.iter().map(|k| (*k, best.2)));
        }
        let was = rgb.clone();
        for (k, from) in new {
            rgb[k as usize] = was[from as usize];
        }
    }
    for (k, i) in seen.iter().enumerate() {
        cells[*i as usize].1.rgb = rgb[k];
    }
}

/// At most `most` colours, the ones that tell the model best.
pub fn fewer(cells: &mut [Cell], most: usize) {
    let mut count: HashMap<[i32; 3], (Vec3, f32)> = HashMap::new();
    for c in cells.iter() {
        let e = count.entry((c.1.rgb * 32.0).round().as_ivec3().to_array()).or_default();
        e.0 += c.1.rgb;
        e.1 += 1.0;
    }
    let mut all: Vec<([i32; 3], Vec3, f32)> = count.into_iter().map(|(k, (s, n))| (k, s / n, n)).collect();
    all.sort_unstable_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    let Some(first) = all.first() else { return };
    // The commonest, then again and again what is told worst.
    let mut pick = vec![first.1];
    let mut off: Vec<f32> = all.iter().map(|a| a.1.distance_squared(pick[0])).collect();
    while pick.len() < most {
        let k = (0..all.len()).fold(0, |b, k| {
            if off[k] * all[k].2.sqrt() > off[b] * all[b].2.sqrt() {
                k
            } else {
                b
            }
        });
        if off[k] < 1e-4 {
            break;
        }
        pick.push(all[k].1);
        for (o, a) in off.iter_mut().zip(&all) {
            *o = o.min(a.1.distance_squared(all[k].1));
        }
    }
    let nearest = |pick: &[Vec3], c: Vec3| {
        (0..pick.len()).fold(0, |b, k| {
            if c.distance_squared(pick[k]) < c.distance_squared(pick[b]) {
                k
            } else {
                b
            }
        })
    };
    for _ in 0..4 {
        let mut sum = vec![(Vec3::ZERO, 0.0f32); pick.len()];
        for a in &all {
            let s = &mut sum[nearest(&pick, a.1)];
            s.0 += a.1 * a.2;
            s.1 += a.2;
        }
        for (p, s) in pick.iter_mut().zip(sum) {
            if s.1 > 0.0 {
                *p = s.0 / s.1;
            }
        }
    }
    let to: HashMap<[i32; 3], Vec3> = all.iter().map(|a| (a.0, pick[nearest(&pick, a.1)])).collect();
    for c in cells {
        if let Some(n) = to.get(&(c.1.rgb * 32.0).round().as_ivec3().to_array()) {
            c.1.rgb = *n;
        }
    }
}
