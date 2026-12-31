//! Moving voxel objects (roadmap F3): small voxel volumes, each with its
//! own position, rotation and voxel size, traced by the same rays as the
//! world.
//!
//! Models are uploaded once into a pool (`obj_vox`) as a grid of 8^3
//! bricks: a brick table, then per non-empty brick 16 occupancy words and
//! 256 words of 16-bit materials. Instances are rebuilt every frame into
//! `obj_meta`: a header, a bounding volume hierarchy over the instances
//! (camera-relative, so f32 is precise near the camera) and one record per
//! instance holding its world-to-voxel transform.
//!
//! Every model is kept at several sizes ("levels"): the full one, then
//! copies with voxels twice, four times... as big. Each frame an instance is
//! drawn from the coarsest level whose voxels still fit in a pixel, so a
//! character with 4 mm voxels shows them close up and costs no more than a
//! coarse one across the street. The levels share the grid's first corner.
//!
//! `obj_meta` layout, in u32 words: `[0]` node count, `[1]` instance
//! count, `[2]` node base, `[3]` instance base. A node is 8 words: min xyz
//! (f32), first, max xyz (f32), count; count 0 means an interior node whose
//! children are `first` and `first + 1`. An instance is 16 words: three rows
//! of the 3x4 world-to-voxel matrix (f32), model base, dims x | y << 16,
//! dims z, level (0 = full detail).

use std::collections::HashMap;
use voxel_core::materials::{self, MaterialSet};

use glam::{DMat3, DQuat, DVec3, IVec3, Vec3};

use crate::gpu::GpuContext;

pub const NODE_WORDS: usize = 8;
pub const INSTANCE_WORDS: usize = 16;
pub const BRICK_WORDS: usize = 16 + 256;
/// Most instances drawn in one frame; more are dropped (farthest first).
/// Twice as many nodes must fit OBJ_NODE_MASK in world.wgsl.
pub const MAX_INSTANCES: usize = 8192;
/// Longest model side, voxels.
pub const MAX_EDGE: i32 = 1024;
/// Coarser copies kept of a model at most.
pub const MAX_COARSER: u32 = 7;
/// A coarser copy is drawn once its voxels are at most this many pixels.
pub const LEVEL_PIXELS: f64 = 0.7;

/// Colours an instance is drawn in instead of its model's own, by the
/// names its model gives them (`game.set_model(id, m, {colors = ...})`):
/// name and linear colour. None: its own.
pub type Colours = Option<std::sync::Arc<[(String, [f32; 3])]>>;

/// A model's named colours: what a name was written as (linear) and the
/// materials that came from it.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedColour {
    pub name: String,
    pub base: [f32; 3],
    pub materials: Vec<u16>,
}

/// Most materials drawn in another colour in one frame (each pair of a
/// material and a colour takes one).
pub const RECOLOUR_SLOTS: usize = 1024;
/// Words of instances' recolour lists in one frame.
const RECOLOUR_WORDS: usize = 16384;

/// One object to draw.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ObjectInstance {
    pub model: u64,
    /// Where the centre of the model's box is, world metres.
    pub position: DVec3,
    pub rotation: DQuat,
    /// Edge of one of the model's voxels, metres (the world's is 0.0625).
    pub voxel_size: f64,
    /// Stretches the turned model about its centre (identity: not at all).
    pub warp: DMat3,
    /// Drawn in these colours instead of its own.
    pub colours: Colours,
}

/// One size of a model in the pool.
#[derive(Clone, Copy, Debug)]
struct LevelSlot {
    /// Voxels are `1 << level` of the full model's.
    level: u32,
    base: u32,
    words: u32,
    dims: IVec3,
}

/// An instance as last uploaded, in `obj_meta` order.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub model: u64,
    /// Which of the model's sizes is drawn (0 = full detail).
    pub level: u32,
    /// Its box, metres from the camera.
    pub lo: Vec3,
    pub hi: Vec3,
}

/// A brick's cell in its model (10 bits per axis) and its materials.
pub type BrickMaterials = (u32, Vec<u16>);

/// The materials in each brick of a model encoded with base 0. Of the inner bricks that
/// share one copy only the first is listed; nothing shows there.
fn brick_materials(dims: IVec3, data: &[u32]) -> Vec<BrickMaterials> {
    let bd = (dims + 7) / 8;
    let table = (bd.x * bd.y * bd.z) as usize;
    let mut out = Vec::with_capacity((data.len() - table) / BRICK_WORDS);
    let mut seen = std::collections::HashSet::new();
    for i in (0..table).filter(|&i| data[i] != 0) {
        if !seen.insert(data[i]) {
            continue;
        }
        let at = data[i] as usize + 16;
        let mut mats: Vec<u16> = Vec::new();
        for m in data[at..at + 256].iter().flat_map(|w| [*w as u16, (w >> 16) as u16]) {
            if m != 0 && mats.last() != Some(&m) && !mats.contains(&m) {
                mats.push(m);
            }
        }
        let i = i as i32;
        let cell = (i % bd.x) | ((i / bd.x % bd.y) << 10) | ((i / (bd.x * bd.y)) << 20);
        out.push((cell as u32, mats));
    }
    out
}

/// A model with its coarser copies, ready to upload (see
/// [`ObjectsGpu::put_ready`]). Making one takes milliseconds for a large
/// model and needs no GPU: do it on another thread.
pub struct ReadyModel {
    dims: IVec3,
    /// Finest first: size, words with base 0, and what is in its bricks.
    levels: Vec<(IVec3, Vec<u32>, Vec<BrickMaterials>)>,
    seen: MaterialSet,
}

impl ReadyModel {
    /// `voxels` are dense, x fastest; 0 and u16::MAX are empty.
    pub fn new(dims: IVec3, voxels: &[u16]) -> Result<Self, String> {
        if dims.min_element() < 1 || dims.max_element() > MAX_EDGE {
            return Err(format!("model size {dims} is out of range"));
        }
        if voxels.len() != (dims.x * dims.y * dims.z) as usize {
            return Err("model voxel count does not match its size".into());
        }
        let mut seen = MaterialSet::default();
        voxels.iter().for_each(|&m| seen.add(m));
        let mut levels = Vec::new();
        let mut now = (dims, std::borrow::Cow::Borrowed(voxels));
        loop {
            let data = encode_model(now.0, &now.1, 0);
            let bricks = brick_materials(now.0, &data);
            levels.push((now.0, data, bricks));
            // One brick is as cheap as it gets.
            if now.0.max_element() <= 8 || levels.len() > MAX_COARSER as usize {
                return Ok(Self { dims, levels, seen });
            }
            let (d, v) = halve_model(now.0, &now.1);
            now = (d, v.into());
        }
    }

    /// Bytes it takes in the pool.
    pub fn bytes(&self) -> u64 {
        self.levels.iter().map(|l| l.1.len() as u64 * 4).sum()
    }
}

/// A box of a model: its lowest corner in it, its size and voxels.
pub type Part = (IVec3, IVec3, Vec<u16>);

/// A model as up to `most` boxes that lie close round what is solid. Rays
/// have to walk through the empty part of a model's box, so an L of two
/// thin walls draws much faster as two flat boxes.
pub fn close_boxes(dims: IVec3, voxels: &[u16], most: usize) -> Vec<Part> {
    let at = |v: IVec3| (v.x + dims.x * (v.y + dims.y * v.z)) as usize;
    // What a box holds: how much in each slice along each axis.
    struct Cell {
        lo: IVec3,
        hi: IVec3,
        slices: [Vec<u32>; 3],
        empty: i64,
    }
    let look = |lo: IVec3, hi: IVec3| -> Option<Cell> {
        let mut s = [0, 1, 2].map(|a| vec![0u32; (hi[a] - lo[a]) as usize]);
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                let row = &voxels[at(IVec3::new(lo.x, y, z))..][..(hi.x - lo.x) as usize];
                let mut n = 0;
                for (x, m) in row.iter().enumerate() {
                    let full = u32::from(solid(*m));
                    s[0][x] += full;
                    n += full;
                }
                s[1][(y - lo.y) as usize] += n;
                s[2][(z - lo.z) as usize] += n;
            }
        }
        let (mut a, mut b) = (lo, hi);
        for axis in 0..3 {
            let first = s[axis].iter().position(|n| *n > 0)? as i32;
            let last = s[axis].iter().rposition(|n| *n > 0)? as i32;
            (a[axis], b[axis]) = (lo[axis] + first, lo[axis] + last + 1);
            s[axis] = s[axis][first as usize..=last as usize].to_vec();
        }
        let count: i64 = s[0].iter().map(|n| *n as i64).sum();
        let empty = (b - a).as_i64vec3().element_product() - count;
        Some(Cell {
            lo: a,
            hi: b,
            slices: s,
            empty,
        })
    };
    // Where the slices change most, as where a wall ends: the axis and the
    // first slice of the far side.
    let cut = |c: &Cell| -> Option<(usize, i32)> {
        let size = c.hi - c.lo;
        // Small boxes and full ones are as good as they get.
        if c.empty < 2048 || c.empty * 2 < size.as_i64vec3().element_product() {
            return None;
        }
        let best = (0..3).flat_map(|a| {
            let area = (size.as_i64vec3().element_product() / size[a] as i64) as f64;
            (1..c.slices[a].len()).map(move |k| (a, k, area))
        });
        let best = best.map(|(a, k, area)| (c.slices[a][k].abs_diff(c.slices[a][k - 1]) as f64 / area, a, k));
        let (jump, axis, k) = best.max_by(|x, y| x.0.total_cmp(&y.0))?;
        (jump > 0.15).then_some((axis, c.lo[axis] + k as i32))
    };
    let mut done: Vec<Cell> = Vec::new();
    let mut open: Vec<Cell> = look(IVec3::ZERO, dims).into_iter().collect();
    while let Some(i) = (0..open.len()).max_by_key(|i| open[*i].empty) {
        let c = open.swap_remove(i);
        let at = if done.len() + open.len() + 2 > most { None } else { cut(&c) };
        let Some((axis, k)) = at else {
            done.push(c);
            continue;
        };
        let (mut mid_hi, mut mid_lo) = (c.hi, c.lo);
        (mid_hi[axis], mid_lo[axis]) = (k, k);
        open.extend([look(c.lo, mid_hi), look(mid_lo, c.hi)].into_iter().flatten());
    }
    done.into_iter()
        .map(|c| {
            let size = c.hi - c.lo;
            let mut out = Vec::with_capacity(size.element_product() as usize);
            for z in c.lo.z..c.hi.z {
                for y in c.lo.y..c.hi.y {
                    out.extend_from_slice(&voxels[at(IVec3::new(c.lo.x, y, z))..][..size.x as usize]);
                }
            }
            (c.lo, size, out)
        })
        .collect()
}

/// Uploads gathered into few writes: each costs a buffer of its own.
#[derive(Default)]
struct Writes(Vec<(u32, Vec<u32>)>);

impl Writes {
    fn add(&mut self, at: u32, mut data: Vec<u32>) {
        match self.0.last_mut() {
            Some((from, all)) if *from + all.len() as u32 == at => all.append(&mut data),
            _ => self.0.push((at, data)),
        }
    }

    fn send(&self, queue: &wgpu::Queue, buffer: &wgpu::Buffer) {
        for (at, data) in &self.0 {
            queue.write_buffer(buffer, *at as u64 * 4, bytemuck::cast_slice(data));
        }
    }
}

#[derive(Clone, Debug)]
struct ModelSlot {
    /// The full model's size, voxels.
    dims: IVec3,
    /// Finest first; the finest are missing when the pool had no room.
    levels: Vec<LevelSlot>,
}

/// First-fit allocator over word ranges.
#[derive(Debug)]
struct Ranges {
    free: Vec<(u32, u32)>,
}

impl Ranges {
    fn new(words: u32) -> Self {
        // Word 0 stays unused so a brick reference of 0 can mean "empty".
        Self {
            free: vec![(1, words - 1)],
        }
    }

    fn alloc(&mut self, n: u32) -> Option<u32> {
        let i = self.free.iter().position(|r| r.1 >= n)?;
        let (s, l) = self.free[i];
        if l == n {
            self.free.remove(i);
        } else {
            self.free[i] = (s + n, l - n);
        }
        Some(s)
    }

    fn release(&mut self, start: u32, n: u32) {
        let i = self.free.partition_point(|r| r.0 < start);
        self.free.insert(i, (start, n));
        // Merge with neighbours.
        if i + 1 < self.free.len() && self.free[i].0 + self.free[i].1 == self.free[i + 1].0 {
            self.free[i].1 += self.free[i + 1].1;
            self.free.remove(i + 1);
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == self.free[i].0 {
            self.free[i - 1].1 += self.free[i].1;
            self.free.remove(i);
        }
    }

    fn free_words(&self) -> u64 {
        self.free.iter().map(|r| r.1 as u64).sum()
    }
}

fn solid(m: u16) -> bool {
    m != 0 && m != u16::MAX
}

/// Encode a dense model (x fastest, then y, then z; 0 = empty) as a brick
/// table plus bricks, with brick references relative to `base`. Bricks no
/// ray can reach from outside (full, behind full neighbours) share one copy
/// per material, so a solid body costs little more than its skin.
pub fn encode_model(dims: IVec3, voxels: &[u16], base: u32) -> Vec<u32> {
    let bd = (dims + 7) / 8;
    let nb = (bd.x * bd.y * bd.z) as usize;
    let mut out = vec![0u32; nb];
    let row = |y: i32, z: i32| (dims.x * (y + dims.y * z)) as usize;
    let mut inside: HashMap<u16, u32> = HashMap::new();
    let mut brick = [0u32; BRICK_WORDS];
    let mut full = vec![false; nb];
    let at = |b: IVec3| (b.x + bd.x * (b.y + bd.y * b.z)) as usize;
    let bricks = || (0..bd.z).flat_map(move |z| (0..bd.y).flat_map(move |y| (0..bd.x).map(move |x| IVec3::new(x, y, z))));
    for b in bricks() {
        let (lo, hi) = (b * 8, b * 8 + 8);
        full[at(b)] = hi.cmple(dims).all()
            && (lo.z..hi.z).all(|z| (lo.y..hi.y).all(|y| voxels[row(y, z) + lo.x as usize..][..8].iter().all(|m| solid(*m))));
    }
    for b in bricks() {
        let lo = b * 8;
        let hi = (lo + 8).min(dims);
        let hidden = full[at(b)]
            && b.cmpgt(IVec3::ZERO).all()
            && (b + 1).cmplt(bd).all()
            && [IVec3::X, IVec3::Y, IVec3::Z].iter().all(|d| full[at(b - *d)] && full[at(b + *d)]);
        if hidden {
            let m = voxels[row(lo.y, lo.z) + lo.x as usize];
            let r = *inside.entry(m).or_insert_with(|| {
                let r = out.len() as u32;
                out.extend([u32::MAX; 16]);
                out.extend([m as u32 * 0x1_0001; 256]);
                r
            });
            out[at(b)] = base + r;
            continue;
        }
        let mut any = false;
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                let r = row(y, z);
                for (x, &m) in voxels[r + lo.x as usize..r + hi.x as usize].iter().enumerate() {
                    if !solid(m) {
                        continue;
                    }
                    if !any {
                        any = true;
                        brick.fill(0);
                    }
                    let vi = x + 8 * (y - lo.y) as usize + 64 * (z - lo.z) as usize;
                    brick[vi >> 5] |= 1 << (vi & 31);
                    brick[16 + (vi >> 1)] |= (m as u32) << ((vi & 1) * 16);
                }
            }
        }
        if any {
            out[at(b)] = base + out.len() as u32;
            out.extend(brick);
        }
    }
    out
}

/// The same model with voxels twice as big, from the same corner. A cell is
/// filled when half of its eight voxels are, so that a body keeps its size;
/// one with fewer (a spear one voxel thick, a lone spark) stays when no cell
/// beside it is filled, so that thin things do not vanish. It takes the most
/// common material (ties: the lower id).
pub fn halve_model(dims: IVec3, voxels: &[u16]) -> (IVec3, Vec<u16>) {
    let half = (dims + 1) / 2;
    let n = (half.x * half.y * half.z) as usize;
    let mut out = vec![0u16; n];
    let mut count = vec![0u8; n];
    let row = |y: i32, z: i32| (dims.x * (y + dims.y * z)) as usize;
    let at = |c: IVec3| (c.x + half.x * (c.y + half.y * c.z)) as usize;
    let mut few = Vec::new();
    for z in 0..half.z {
        for y in 0..half.y {
            let mut rows = [0usize; 4];
            let mut n = 0;
            for zz in z * 2..(z * 2 + 2).min(dims.z) {
                for yy in y * 2..(y * 2 + 2).min(dims.y) {
                    rows[n] = row(yy, zz);
                    n += 1;
                }
            }
            for x in 0..half.x {
                let mut found = [0u16; 8];
                let mut k = 0;
                for r in &rows[..n] {
                    for xx in x * 2..(x * 2 + 2).min(dims.x) {
                        let m = voxels[r + xx as usize];
                        if solid(m) {
                            found[k] = m;
                            k += 1;
                        }
                    }
                }
                if k == 0 {
                    continue;
                }
                let f = &found[..k];
                let often = |m: u16| f.iter().filter(|o| **o == m).count();
                let c = IVec3::new(x, y, z);
                count[at(c)] = k as u8;
                out[at(c)] = if f.iter().all(|m| *m == f[0]) {
                    f[0]
                } else {
                    f.iter().copied().max_by_key(|m| (often(*m), std::cmp::Reverse(*m))).unwrap_or(f[0])
                };
                if k < 4 {
                    few.push(c);
                }
            }
        }
    }
    for c in few {
        let beside = [IVec3::X, IVec3::Y, IVec3::Z]
            .into_iter()
            .flat_map(|d| [c - d, c + d])
            .any(|q| q.cmpge(IVec3::ZERO).all() && q.cmplt(half).all() && count[at(q)] >= 4);
        if beside {
            out[at(c)] = 0;
        }
    }
    (half, out)
}

/// The level to draw a model at: the coarsest whose voxels still fit in
/// `LEVEL_PIXELS` pixels at `distance`. `pixel` is a pixel's angle.
pub fn level_for(voxel_size: f64, distance: f64, pixel: f64) -> u32 {
    let n = distance * pixel * LEVEL_PIXELS / voxel_size;
    if n >= 2.0 { (n.log2().floor() as u32).min(MAX_COARSER) } else { 0 }
}

/// Levels of the hierarchy at most: the stack of trace_objects (world.wgsl).
const BVH_DEPTH: u32 = 16;
/// Places tried for each split.
const BINS: usize = 12;

/// Where to split `items` along `axis`, by their middles: the place where
/// rays meet the fewest boxes (surface area times count on both sides).
/// None if halving is all that keeps the hierarchy within `depth` levels.
fn split_place(boxes: &[(Vec3, Vec3)], items: &[usize], axis: usize, from: f32, to: f32, depth: u32) -> Option<f32> {
    if to <= from || depth >= BVH_DEPTH {
        return None;
    }
    // A side of this many still ends in pairs in time.
    let most = 2usize << (BVH_DEPTH - depth - 1);
    const NONE: (usize, Vec3, Vec3) = (0, Vec3::MAX, Vec3::MIN);
    let join = |a: (usize, Vec3, Vec3), b: (usize, Vec3, Vec3)| (a.0 + b.0, a.1.min(b.1), a.2.max(b.2));
    let cost = |(n, lo, hi): (usize, Vec3, Vec3)| {
        let d = (hi - lo).max(Vec3::ZERO);
        n as f32 * (d.x * d.y + d.y * d.z + d.z * d.x)
    };
    let mut bins = [NONE; BINS];
    let scale = BINS as f32 / (to - from);
    for &i in items {
        let (lo, hi) = boxes[i];
        let k = (((lo[axis] + hi[axis]) * 0.5 - from) * scale) as usize;
        let bin = &mut bins[k.min(BINS - 1)];
        *bin = join(*bin, (1, lo, hi));
    }
    let mut right = [NONE; BINS + 1];
    for k in (0..BINS).rev() {
        right[k] = join(right[k + 1], bins[k]);
    }
    let mut left = NONE;
    let mut best = None;
    for k in 1..BINS {
        left = join(left, bins[k - 1]);
        if left.0 == 0 || right[k].0 == 0 || left.0.max(right[k].0) > most {
            continue;
        }
        let c = cost(left) + cost(right[k]);
        if best.is_none_or(|(b, _)| c < b) {
            best = Some((c, k));
        }
    }
    best.map(|(_, k)| from + k as f32 / scale)
}

/// Bounding volume hierarchy over boxes: nodes in the layout above, and
/// the order the leaves reference items in.
pub fn build_bvh(boxes: &[(Vec3, Vec3)]) -> (Vec<u32>, Vec<usize>) {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    let mut nodes: Vec<[u32; NODE_WORDS]> = Vec::with_capacity(boxes.len() * 2);
    if boxes.is_empty() {
        return (Vec::new(), order);
    }
    nodes.push([0; NODE_WORDS]);
    // (node, start, end, level) work list.
    let mut work = vec![(0usize, 0usize, boxes.len(), 0u32)];
    while let Some((n, s, e, depth)) = work.pop() {
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let (mut clo, mut chi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &i in &order[s..e] {
            lo = lo.min(boxes[i].0);
            hi = hi.max(boxes[i].1);
            let c = (boxes[i].0 + boxes[i].1) * 0.5;
            clo = clo.min(c);
            chi = chi.max(c);
        }
        let mut node = [0u32; NODE_WORDS];
        node[0] = lo.x.to_bits();
        node[1] = lo.y.to_bits();
        node[2] = lo.z.to_bits();
        node[4] = hi.x.to_bits();
        node[5] = hi.y.to_bits();
        node[6] = hi.z.to_bits();
        if e - s <= 2 {
            node[3] = s as u32;
            node[7] = (e - s) as u32;
        } else {
            let ext = chi - clo;
            let axis = if ext.x >= ext.y && ext.x >= ext.z {
                0
            } else if ext.y >= ext.z {
                1
            } else {
                2
            };
            let middle = |i: usize| (boxes[i].0[axis] + boxes[i].1[axis]) * 0.5;
            let mut m = s;
            if let Some(place) = split_place(boxes, &order[s..e], axis, clo[axis], chi[axis], depth) {
                for k in s..e {
                    if middle(order[k]) < place {
                        order.swap(k, m);
                        m += 1;
                    }
                }
            }
            if m == s || m == e || (m - s).max(e - m) > 2usize << BVH_DEPTH.saturating_sub(depth + 1) {
                m = (s + e) / 2;
                order[s..e].select_nth_unstable_by(m - s, |&a, &b| middle(a).total_cmp(&middle(b)).then(a.cmp(&b)));
            }
            let left = nodes.len();
            nodes.push([0; NODE_WORDS]);
            nodes.push([0; NODE_WORDS]);
            node[3] = left as u32;
            node[7] = 0;
            work.push((left, s, m, depth + 1));
            work.push((left + 1, m, e, depth + 1));
        }
        nodes[n] = node;
    }
    (nodes.into_iter().flatten().collect(), order)
}

/// The 3x4 matrix taking camera-relative metres to voxel coordinates of the
/// instance's `level`, and the instance's camera-relative world box. `dims`
/// is the full model's size.
pub fn instance_transform(inst: &ObjectInstance, dims: IVec3, level: u32, camera: DVec3) -> ([f32; 12], (Vec3, Vec3)) {
    let r = DMat3::from_quat(inst.rotation.normalize());
    let step = (1i64 << level) as f64;
    let l = inst.warp * r;
    let a = l.inverse() * (1.0 / (inst.voxel_size * step));
    let half = dims.as_dvec3() * 0.5;
    let b = a * (camera - inst.position) + half / step;
    let mut m = [0f32; 12];
    for row in 0..3 {
        let rr = a.row(row);
        m[row * 4] = rr.x as f32;
        m[row * 4 + 1] = rr.y as f32;
        m[row * 4 + 2] = rr.z as f32;
        m[row * 4 + 3] = b[row] as f32;
    }
    // A coarser copy may stick out past the last corner by part of a voxel.
    let whole = (dims.as_dvec3() / step).ceil() * step;
    let he = whole * 0.5 * inst.voxel_size;
    let ext = DVec3::new(l.row(0).abs().dot(he), l.row(1).abs().dot(he), l.row(2).abs().dot(he));
    let c = inst.position - camera + l * ((whole * 0.5 - half) * inst.voxel_size);
    (m, ((c - ext).as_vec3(), (c + ext).as_vec3()))
}

pub struct ObjectsGpu {
    pub meta: wgpu::Buffer,
    pub vox: wgpu::Buffer,
    vox_words: u32,
    ranges: Ranges,
    models: HashMap<u64, ModelSlot>,
    instances: Vec<ObjectInstance>,
    /// By model and level.
    bricks: HashMap<(u64, u32), Vec<BrickMaterials>>,
    placed: Vec<Placed>,
    dirty: bool,
    /// Materials of every model uploaded so far.
    pub(crate) seen: MaterialSet,
    /// Draw coarser copies at a distance (off only to measure what they save).
    pub coarser: bool,
    /// Instances drawn in the last frame.
    pub drawn: usize,
    /// Models' named colours, by model id.
    named: HashMap<u64, std::sync::Arc<[NamedColour]>>,
    /// This frame's materials in other colours: slot `TABLE_SIZE + i` is
    /// material `.0` drawn as colour `.1` where it was written as `.2`.
    recolours: Vec<(u16, [f32; 3], [f32; 3])>,
}

fn storage(device: &wgpu::Device, label: &str, words: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (words.max(4) * 4) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl ObjectsGpu {
    /// `pool_mb` of model voxels (bricks of 1 KB each).
    pub fn new(ctx: &GpuContext, pool_mb: u32) -> Self {
        let cap = (ctx.device.limits().max_storage_buffer_binding_size / 4).min(u32::MAX as u64) as u32;
        let vox_words = (pool_mb.max(1) << 18).min(cap);
        let meta_words = 4 + MAX_INSTANCES * 2 * NODE_WORDS + MAX_INSTANCES * INSTANCE_WORDS + RECOLOUR_WORDS;
        let meta = storage(&ctx.device, "object instances", meta_words);
        ctx.queue.write_buffer(&meta, 0, bytemuck::cast_slice(&[0u32; 4]));
        Self {
            meta,
            vox: storage(&ctx.device, "object models", vox_words as usize),
            vox_words,
            ranges: Ranges::new(vox_words),
            models: HashMap::new(),
            instances: Vec::new(),
            bricks: HashMap::new(),
            placed: Vec::new(),
            dirty: true,
            seen: MaterialSet::default(),
            coarser: true,
            drawn: 0,
            named: HashMap::new(),
            recolours: Vec::new(),
        }
    }

    /// Upload a model under `id` (replacing one with that id), with its
    /// coarser copies. `voxels` are dense, x fastest; 0 and u16::MAX are
    /// empty. Fails when the pool has no room for all of it.
    pub fn set_model(&mut self, queue: &wgpu::Queue, id: u64, dims: IVec3, voxels: &[u16]) -> Result<(), String> {
        self.put_model(queue, id, dims, voxels, false).map(|_| ())
    }

    /// Like [`Self::set_model`], but leaves out the finest sizes a full pool
    /// has no room for. Answers how many were left out.
    pub fn set_model_that_fits(&mut self, queue: &wgpu::Queue, id: u64, dims: IVec3, voxels: &[u16]) -> Result<u32, String> {
        self.put_model(queue, id, dims, voxels, true)
    }

    fn put_model(&mut self, queue: &wgpu::Queue, id: u64, dims: IVec3, voxels: &[u16], partly: bool) -> Result<u32, String> {
        self.put_ready(queue, id, ReadyModel::new(dims, voxels)?, partly)
    }

    /// Upload a model made ready before, replacing one with that id.
    /// `partly`: as [`Self::set_model_that_fits`].
    pub fn put_ready(&mut self, queue: &wgpu::Queue, id: u64, model: ReadyModel, partly: bool) -> Result<u32, String> {
        let mut writes = Writes::default();
        let done = self.place(&mut writes, id, model, partly);
        writes.send(queue, &self.vox);
        done
    }

    /// Several at once, which costs less than one by one. Each is as with
    /// [`Self::set_model_that_fits`]; answers the last thing that went wrong.
    pub fn put_all_ready(&mut self, queue: &wgpu::Queue, models: impl IntoIterator<Item = (u64, ReadyModel)>) -> Result<(), String> {
        let mut writes = Writes::default();
        let mut done = Ok(());
        for (id, m) in models {
            if let Err(e) = self.place(&mut writes, id, m, true) {
                done = Err(e);
            }
        }
        writes.send(queue, &self.vox);
        done
    }

    fn place(&mut self, writes: &mut Writes, id: u64, model: ReadyModel, partly: bool) -> Result<u32, String> {
        self.remove_model(id);
        self.seen.add_all(&model.seen);
        let mut levels: Vec<LevelSlot> = Vec::new();
        let mut left_out = 0;
        for (level, (dims, mut data, bricks)) in (0..).zip(model.levels) {
            let words = data.len() as u32;
            match self.ranges.alloc(words) {
                Some(base) => {
                    let table = ((dims + 7) / 8).element_product() as usize;
                    self.bricks.insert((id, level), bricks);
                    data[..table].iter_mut().filter(|r| **r != 0).for_each(|r| *r += base);
                    writes.add(base, data);
                    levels.push(LevelSlot { level, base, words, dims });
                }
                None if partly => left_out += 1,
                None => {
                    for l in levels {
                        self.bricks.remove(&(id, l.level));
                        self.ranges.release(l.base, l.words);
                    }
                    return Err(self.full());
                }
            }
        }
        if levels.is_empty() {
            return Err(self.full());
        }
        self.models.insert(id, ModelSlot { dims: model.dims, levels });
        self.dirty = true;
        Ok(left_out)
    }

    fn full(&self) -> String {
        format!("the object model pool is full ({} MB)", self.vox_words >> 18)
    }

    pub fn has_model(&self, id: u64) -> bool {
        self.models.contains_key(&id)
    }

    pub fn remove_model(&mut self, id: u64) {
        if let Some(s) = self.models.remove(&id) {
            for l in s.levels {
                self.bricks.remove(&(id, l.level));
                self.ranges.release(l.base, l.words);
            }
            self.dirty = true;
        }
    }

    /// The colours model `id` names, which instances can draw in others
    /// ([`ObjectInstance::colours`]).
    pub fn set_colour_names(&mut self, id: u64, names: Vec<NamedColour>) {
        if names.is_empty() {
            self.named.remove(&id);
        } else {
            self.named.insert(id, names.into());
        }
        self.dirty = true;
    }

    /// This frame's materials drawn in other colours: slot
    /// `TABLE_SIZE + i` is material `.0` in colour `.1`, written as `.2`.
    pub fn recolours(&self) -> &[(u16, [f32; 3], [f32; 3])] {
        &self.recolours
    }

    /// What to draw from now on. Instances of unknown models are skipped.
    pub fn set_instances(&mut self, instances: Vec<ObjectInstance>) {
        if instances != self.instances {
            self.instances = instances;
            self.dirty = true;
        }
    }

    pub fn instances(&self) -> &[ObjectInstance] {
        &self.instances
    }

    /// The instances as last uploaded; an index here is their index on the
    /// GPU.
    pub fn placed(&self) -> &[Placed] {
        &self.placed
    }

    /// Materials in each brick of one of a model's sizes.
    pub fn model_bricks(&self, id: u64, level: u32) -> &[BrickMaterials] {
        self.bricks.get(&(id, level)).map_or(&[], |v| v)
    }

    /// Model pool use: (used, total) bytes.
    pub fn pool_bytes(&self) -> (u64, u64) {
        let total = self.vox_words as u64 * 4;
        (total - self.ranges.free_words() * 4, total)
    }

    /// Build this frame's hierarchy relative to `camera` and upload it.
    /// Call once per frame before the passes run (the camera moves, so it
    /// is rebuilt whenever there are instances). `pixel` is the angle a
    /// pixel covers, radians: it picks how coarse a copy is enough.
    pub fn prepare(&mut self, queue: &wgpu::Queue, camera: DVec3, pixel: f64) {
        if self.instances.is_empty() && !self.dirty {
            return;
        }
        self.dirty = false;
        let mut list: Vec<(f64, &ObjectInstance, &ModelSlot)> = self
            .instances
            .iter()
            .filter_map(|i| {
                let s = self.models.get(&i.model)?;
                (i.voxel_size > 0.0 && i.voxel_size.is_finite() && i.warp.determinant().abs() > 1e-9).then_some((
                    (i.position - camera).length_squared(),
                    i,
                    s,
                ))
            })
            .collect();
        if list.len() > MAX_INSTANCES {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            list.truncate(MAX_INSTANCES);
        }
        let mut recs = Vec::with_capacity(list.len());
        let mut boxes = Vec::with_capacity(list.len());
        for (_, inst, slot) in &list {
            let want = if self.coarser {
                // To the nearest point of the ball around it.
                let r = slot.dims.as_dvec3().length() * 0.5 * inst.voxel_size;
                level_for(inst.voxel_size, (inst.position - camera).length() - r, pixel)
            } else {
                0
            };
            let l = slot.levels.iter().rfind(|l| l.level <= want).unwrap_or(&slot.levels[0]);
            let (m, b) = instance_transform(inst, slot.dims, l.level, camera);
            recs.push((m, *l));
            boxes.push(b);
        }
        let (nodes, order) = build_bvh(&boxes);
        let n_nodes = (nodes.len() / NODE_WORDS) as u32;
        let node_base = 4u32;
        let inst_base = node_base + nodes.len() as u32;
        let mut data = Vec::with_capacity(inst_base as usize + order.len() * INSTANCE_WORDS);
        data.extend([n_nodes, order.len() as u32, node_base, inst_base]);
        data.extend(&nodes);
        // Each recoloured instance's list: how many, then pairs of its
        // model's material and the slot drawn instead, after the instances.
        self.recolours.clear();
        let mut slots: HashMap<(u16, [u32; 3]), u16> = HashMap::new();
        let mut lists: Vec<u32> = Vec::new();
        let list_base = inst_base + (order.len() * INSTANCE_WORDS) as u32;
        let mut at = Vec::with_capacity(order.len());
        for &i in &order {
            let inst = list[i].1;
            let mut off = 0;
            if let (Some(want), Some(named)) = (&inst.colours, self.named.get(&inst.model)) {
                let start = lists.len();
                lists.push(0);
                for (name, colour) in want.iter() {
                    let Some(n) = named.iter().find(|n| n.name == *name) else {
                        continue;
                    };
                    for &m in &n.materials {
                        if lists.len() + 1 >= RECOLOUR_WORDS || lists.len() - start > 128 {
                            break;
                        }
                        let key = (m, colour.map(f32::to_bits));
                        let slot = match slots.get(&key) {
                            Some(s) => *s,
                            None if self.recolours.len() < RECOLOUR_SLOTS => {
                                self.recolours.push((m, *colour, n.base));
                                let s = (materials::TABLE_SIZE + self.recolours.len() - 1) as u16;
                                slots.insert(key, s);
                                s
                            }
                            None => continue,
                        };
                        lists.push(m as u32 | (slot as u32) << 16);
                    }
                }
                let n = (lists.len() - start - 1) as u32;
                if n == 0 {
                    lists.truncate(start);
                } else {
                    lists[start] = n;
                    off = list_base + start as u32;
                }
            }
            at.push(off);
        }
        for (k, &i) in order.iter().enumerate() {
            let (m, s) = recs[i];
            data.extend(m.map(f32::to_bits));
            data.extend([s.base, s.dims.x as u32 | (s.dims.y as u32) << 16, s.dims.z as u32, at[k]]);
        }
        data.extend(&lists);
        queue.write_buffer(&self.meta, 0, bytemuck::cast_slice(&data));
        self.placed = order
            .iter()
            .map(|&i| Placed {
                model: list[i].1.model,
                level: recs[i].1.level,
                lo: boxes[i].0,
                hi: boxes[i].1,
            })
            .collect();
        self.drawn = order.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_merge() {
        let mut r = Ranges::new(100);
        let a = r.alloc(10).unwrap();
        let b = r.alloc(20).unwrap();
        let c = r.alloc(30).unwrap();
        assert_eq!((a, b, c), (1, 11, 31));
        r.release(b, 20);
        r.release(a, 10);
        assert_eq!(r.alloc(30), Some(1));
        r.release(1, 30);
        r.release(c, 30);
        assert_eq!(r.free, vec![(1, 99)]);
        assert!(r.alloc(100).is_none());
    }

    #[test]
    fn model_bricks() {
        // 9 x 1 x 1: two bricks along x, voxel 8 in the second.
        let mut v = vec![0u16; 9];
        v[0] = 3;
        v[8] = 7;
        let e = encode_model(IVec3::new(9, 1, 1), &v, 100);
        assert_eq!(e.len(), 2 + 2 * BRICK_WORDS);
        assert_eq!(e[0], 102);
        assert_eq!(e[1], 102 + BRICK_WORDS as u32);
        assert_eq!(e[2] & 1, 1);
        assert_eq!(e[2 + 16] & 0xffff, 3);
        let b1 = 2 + BRICK_WORDS;
        assert_eq!(e[b1] & 1, 1);
        assert_eq!(e[b1 + 16] & 0xffff, 7);
        // Empty bricks get no storage.
        assert_eq!(encode_model(IVec3::new(16, 8, 8), &vec![0; 16 * 64], 5), vec![0, 0]);
    }

    #[test]
    fn brick_materials_name_the_cell_and_every_material() {
        let dims = IVec3::new(9, 9, 1);
        let mut v = vec![0u16; 81];
        v[0] = 3;
        v[1] = 5;
        v[2] = 3;
        v[8 + 9 * 8] = 7;
        let e = encode_model(dims, &v, 0);
        assert_eq!(brick_materials(dims, &e), vec![(0, vec![3, 5]), (1 | 1 << 10, vec![7])]);
    }

    #[test]
    fn bvh_covers_every_item_once() {
        let boxes: Vec<(Vec3, Vec3)> = (0..37)
            .map(|i| {
                let p = Vec3::new((i * 7 % 13) as f32, (i % 5) as f32, (i * 3 % 11) as f32);
                (p, p + Vec3::ONE)
            })
            .collect();
        let (nodes, order) = build_bvh(&boxes);
        let mut seen = vec![0; boxes.len()];
        let mut stack = vec![0usize];
        while let Some(n) = stack.pop() {
            let w = &nodes[n * NODE_WORDS..(n + 1) * NODE_WORDS];
            let lo = Vec3::new(f32::from_bits(w[0]), f32::from_bits(w[1]), f32::from_bits(w[2]));
            let hi = Vec3::new(f32::from_bits(w[4]), f32::from_bits(w[5]), f32::from_bits(w[6]));
            if w[7] == 0 {
                stack.push(w[3] as usize);
                stack.push(w[3] as usize + 1);
            } else {
                for k in 0..w[7] as usize {
                    let i = order[w[3] as usize + k];
                    seen[i] += 1;
                    assert!(boxes[i].0.cmpge(lo).all() && boxes[i].1.cmple(hi).all());
                }
            }
        }
        assert!(seen.iter().all(|&s| s == 1));
    }

    #[test]
    fn a_full_scene_fits_the_shader() {
        // OBJ_NODE_MASK and the stack of trace_objects (world.wgsl).
        let even = |i: usize| Vec3::new((i * 7919 % 8191) as f32, 0.0, (i % 90) as f32);
        // Most of them ever closer together, which invites a lopsided tree.
        let uneven = |i: usize| Vec3::new(1e6 * 0.99f32.powi(i as i32), 0.0, 0.0);
        let all = |at: &dyn Fn(usize) -> Vec3| -> Vec<(Vec3, Vec3)> { (0..MAX_INSTANCES).map(|i| (at(i), at(i) + Vec3::ONE)).collect() };
        for boxes in [all(&even), all(&uneven)] {
            let (nodes, _) = build_bvh(&boxes);
            assert!(nodes.len() / NODE_WORDS <= 0x4000);
            let mut work = vec![(0usize, 0)];
            while let Some((n, depth)) = work.pop() {
                assert!(depth <= BVH_DEPTH);
                if nodes[n * NODE_WORDS + 7] == 0 {
                    let first = nodes[n * NODE_WORDS + 3] as usize;
                    work.extend([(first, depth + 1), (first + 1, depth + 1)]);
                }
            }
        }
    }

    #[test]
    fn transform_maps_the_box() {
        let inst = ObjectInstance {
            model: 1,
            position: DVec3::new(10.0, 5.0, 0.0),
            rotation: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            voxel_size: 0.5,
            warp: glam::DMat3::IDENTITY,
            colours: None,
        };
        let dims = IVec3::new(4, 2, 2);
        let cam = DVec3::new(1.0, 1.0, 1.0);
        let (m, (lo, hi)) = instance_transform(&inst, dims, 0, cam);
        let apply = |p: DVec3| {
            let p = (p - cam).as_vec3();
            Vec3::new(
                m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3],
                m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7],
                m[8] * p.x + m[9] * p.y + m[10] * p.z + m[11],
            )
        };
        // The centre maps to the middle of the grid.
        assert!((apply(inst.position) - Vec3::new(2.0, 1.0, 1.0)).length() < 1e-4);
        // Turned 90 degrees about y: the 2 m long x side lies along z.
        assert!(((hi - lo) - Vec3::new(1.0, 1.0, 2.0)).length() < 1e-4);
    }

    #[test]
    fn coarser_levels_keep_the_corner() {
        let inst = ObjectInstance {
            model: 1,
            position: DVec3::new(3.0, 0.0, -2.0),
            rotation: DQuat::from_rotation_z(0.7) * DQuat::from_rotation_y(0.3),
            voxel_size: 0.1,
            warp: glam::DMat3::IDENTITY,
            colours: None,
        };
        let dims = IVec3::new(9, 6, 13);
        let cam = DVec3::new(0.5, 0.2, 0.1);
        let to = |m: &[f32; 12], p: Vec3| {
            Vec3::new(
                m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3],
                m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7],
                m[8] * p.x + m[9] * p.y + m[10] * p.z + m[11],
            )
        };
        // Where a voxel corner of the full model is, seen from the camera.
        let at = |v: DVec3| (inst.position + inst.rotation * ((v - dims.as_dvec3() * 0.5) * 0.1) - cam).as_vec3();
        for level in 0..4 {
            let (m, (lo, hi)) = instance_transform(&inst, dims, level, cam);
            for v in [DVec3::ZERO, DVec3::new(9.0, 0.0, 13.0), DVec3::new(4.0, 6.0, 2.0)] {
                let want = (v / (1 << level) as f64).as_vec3();
                assert!((to(&m, at(v)) - want).length() < 1e-4, "level {level}");
            }
            // The box holds the whole coarse grid.
            let coarse = (dims + (1 << level) - 1) / (1 << level);
            for c in 0..8 {
                let k = IVec3::new(c & 1, c >> 1 & 1, c >> 2);
                let p = at((coarse * k * (1 << level)).as_dvec3());
                assert!(p.cmpge(lo - 1e-4).all() && p.cmple(hi + 1e-4).all());
            }
        }
    }

    #[test]
    fn levels_follow_the_distance() {
        let pixel = 0.001;
        // An 8 mm voxel is LEVEL_PIXELS of a pixel at 5.6 m.
        let level_for = |v: f64, d: f64, p: f64| super::level_for(v, d / LEVEL_PIXELS, p);
        assert_eq!(level_for(0.004, 0.0, pixel), 0);
        assert_eq!(level_for(0.004, -1.0, pixel), 0);
        assert_eq!(level_for(0.004, 7.9, pixel), 0);
        assert_eq!(level_for(0.004, 8.1, pixel), 1);
        assert_eq!(level_for(0.004, 16.5, pixel), 2);
        assert_eq!(level_for(0.004, 1e9, pixel), MAX_COARSER);
    }

    #[test]
    fn halving_keeps_thin_things_and_sizes() {
        // A rod one voxel thick along x stays.
        let d = IVec3::new(9, 4, 4);
        let mut v = vec![0u16; 9 * 16];
        v[..9].fill(5);
        let (h, o) = halve_model(d, &v);
        assert_eq!(h, IVec3::new(5, 2, 2));
        assert_eq!(&o[..5], &[5; 5]);
        assert!(o[5..].iter().all(|m| *m == 0));
        // A ball keeps its volume, twice over.
        let ball = |p: IVec3| (p.as_vec3() + 0.5 - 20.0).length() < 17.0;
        let d = IVec3::splat(40);
        let mut v: Vec<u16> = (0..64_000)
            .map(|i| ball(IVec3::new(i % 40, i / 40 % 40, i / 1600)) as u16)
            .collect();
        let full = v.iter().filter(|m| **m != 0).count() as f64;
        let mut d = d;
        for k in 1..=2 {
            (d, v) = halve_model(d, &v);
            let now = v.iter().filter(|m| **m != 0).count() as f64 * 8f64.powi(k);
            assert!((now / full - 1.0).abs() < 0.08, "{k}: {}", now / full);
        }
    }

    #[test]
    fn close_boxes_hold_every_voxel_and_little_air() {
        // Three walls that meet in a corner.
        let n = IVec3::new(60, 50, 40);
        let mut v = vec![0u16; (n.x * n.y * n.z) as usize];
        for (i, m) in v.iter_mut().enumerate() {
            let i = i as i32;
            let p = IVec3::new(i % n.x, i / n.x % n.y, i / n.x / n.y);
            if p.min_element() < 4 {
                *m = 1 + (i % 7) as u16;
            }
        }
        let parts = close_boxes(n, &v, 6);
        assert!((3..=6).contains(&parts.len()), "{}", parts.len());
        let mut back = vec![0u16; v.len()];
        let mut volume = 0;
        for (lo, size, voxels) in &parts {
            volume += size.element_product();
            for (i, m) in voxels.iter().enumerate() {
                let i = i as i32;
                let p = *lo + IVec3::new(i % size.x, i / size.x % size.y, i / size.x / size.y);
                let k = (p.x + n.x * (p.y + n.y * p.z)) as usize;
                assert!(back[k] == 0 || *m == 0, "twice");
                back[k] = back[k].max(*m);
            }
        }
        assert!(back == v, "voxels lost");
        assert!(volume * 4 < n.element_product(), "{volume} of {}", n.element_product());
        assert_eq!(close_boxes(n, &v, 1).len(), 1);
        assert!(close_boxes(n, &vec![0; v.len()], 6).is_empty());
    }

    #[test]
    fn insides_are_stored_once() {
        // 5 x 5 x 5 full bricks: 27 are inside, and share one.
        let d = IVec3::splat(40);
        let e = encode_model(d, &vec![3; 64_000], 0);
        assert_eq!(e.len(), 125 + (125 - 27 + 1) * BRICK_WORDS);
        assert!(e[..125].iter().all(|r| *r != 0));
        let mid = e[62] as usize;
        assert_eq!(mid as u32, e[31]);
        assert!(e[mid..mid + 16].iter().all(|w| *w == u32::MAX));
        assert_eq!(e[mid + 16], 0x0003_0003);
    }
}
