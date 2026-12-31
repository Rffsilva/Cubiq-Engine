//! World edits: shapes carved out, filled in, or painted.
//!
//! Edits live in a list that the chunk builder applies after the scene's
//! field, so a chunk regenerated at any level shows the same edit, at that
//! level's resolution with the same quarter-voxel rule. There is no CPU
//! copy of voxel data; changing the world means regenerating the chunks an
//! edit touches.
//!
//! The list is indexed by a uniform grid of 16 m cells, so building a brick
//! only looks at the edits near it. That keeps generation cost flat as a
//! world collects thousands of edits. Edits are always applied in list
//! order: a later edit wins over an earlier one where they overlap.

use std::borrow::Cow;
use std::cell::LazyCell;
use std::path::{Path, PathBuf};

use glam::{DVec2, DVec3, IVec3};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use voxel_core::LevelIndex;
use voxel_core::coords::voxel_size;
use voxel_core::format::cell512;
use voxel_core::hash::IntMap;

use crate::VoxelBox;
use crate::asleep::Resting;

/// A block of level-0 voxels: a prefab, a copied region, an imported
/// model. Materials in x-fastest, then z, then y order is not assumed by
/// users: use `get`.
pub struct VoxelModel {
    size: IVec3,
    voxels: Kept,
}

/// Where a model's voxels are.
enum Kept {
    Here(Store),
    /// In a file, and in memory while they are used (asleep.rs).
    File(Arc<Resting>),
}

/// A model's voxels, held in memory to read many of them.
pub struct OpenModel<'a> {
    size: IVec3,
    voxels: Held<'a>,
}

enum Held<'a> {
    Here(&'a Store),
    File(Arc<Store>),
    /// The file is gone: nothing to put into the world.
    Lost,
}

/// A model's materials: small models as one list; large ones (pieces of
/// land) in bricks, so a world made of thousands of them fits in memory.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Store {
    Dense(Vec<u16>),
    Bricks(Vec<Brick>),
}

/// Edge of a brick, voxels.
const BRICK: i32 = 16;
/// Voxels in a brick.
const BRICK_VOXELS: usize = (BRICK * BRICK * BRICK) as usize;
/// Models larger than this are kept in bricks.
const DENSE_VOXELS: usize = 1 << 17;

/// 16 x 16 x 16 voxels: one material, or numbers into a short list of
/// materials (two voxels a byte, or one), or the materials themselves.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Brick {
    One(u16),
    Four(Box<[u16]>, Box<[u8]>),
    Eight(Box<[u16]>, Box<[u8]>),
    Full(Box<[u16]>),
}

impl Brick {
    fn new(v: &[u16; BRICK_VOXELS]) -> Self {
        if *v == [v[0]; BRICK_VOXELS] {
            return Self::One(v[0]);
        }
        let mut list: Vec<u16> = Vec::new();
        let mut ix = [0u8; BRICK_VOXELS];
        let mut last = (v[0], 0u8);
        for (i, &m) in v.iter().enumerate() {
            if i == 0 || m != last.0 {
                let n = match list.iter().position(|&l| l == m) {
                    Some(n) => n,
                    None if list.len() == 256 => return Self::Full(v[..].into()),
                    None => {
                        list.push(m);
                        list.len() - 1
                    }
                };
                last = (m, n as u8);
            }
            ix[i] = last.1;
        }
        match list.len() {
            1 => Self::One(list[0]),
            2..=16 => Self::Four(list.into(), ix.as_chunks::<2>().0.iter().map(|p| p[0] | p[1] << 4).collect()),
            _ => Self::Eight(list.into(), ix[..].into()),
        }
    }

    fn get(&self, i: usize) -> u16 {
        match self {
            Self::One(m) => *m,
            Self::Four(list, ix) => list[(ix[i / 2] >> (4 * (i % 2)) & 15) as usize],
            Self::Eight(list, ix) => list[ix[i] as usize],
            Self::Full(v) => v[i],
        }
    }
}

impl Store {
    /// Memory it takes.
    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Dense(v) => v.capacity() * 2,
            Self::Bricks(b) => {
                let own = |b: &Brick| match b {
                    Brick::One(_) => 0,
                    Brick::Four(list, ix) | Brick::Eight(list, ix) => list.len() * 2 + ix.len(),
                    Brick::Full(v) => v.len() * 2,
                };
                b.len() * size_of::<Brick>() + b.iter().map(own).sum::<usize>()
            }
        }
    }

    fn at(&self, size: IVec3, v: IVec3) -> u16 {
        match self {
            Store::Dense(d) => d[(v.x + size.x * (v.y + size.y * v.z)) as usize],
            Store::Bricks(b) => {
                let (g, c) = (brick_grid(size), v / BRICK);
                let i = v - c * BRICK;
                b[(c.x + g.x * (c.y + g.y * c.z)) as usize].get((i.x + BRICK * (i.y + BRICK * i.z)) as usize)
            }
        }
    }

    /// Bricks unpacked: x fastest, then y, then z.
    fn unpack(size: IVec3, bricks: &[Brick]) -> Vec<u16> {
        let (s, g) = (size, brick_grid(size));
        let mut out = Vec::with_capacity((s.x * s.y * s.z) as usize);
        for z in 0..s.z {
            for y in 0..s.y {
                let from = (BRICK * (y % BRICK + BRICK * (z % BRICK))) as usize;
                let first = (g.x * (y / BRICK + g.y * (z / BRICK))) as usize;
                for (c, b) in bricks[first..first + g.x as usize].iter().enumerate() {
                    let n = (s.x - c as i32 * BRICK).min(BRICK) as usize;
                    match b {
                        Brick::One(m) => out.resize(out.len() + n, *m),
                        Brick::Full(v) => out.extend_from_slice(&v[from..from + n]),
                        Brick::Eight(list, ix) => out.extend(ix[from..from + n].iter().map(|i| list[*i as usize])),
                        Brick::Four(..) => out.extend((from..from + n).map(|i| b.get(i))),
                    }
                }
            }
        }
        out
    }
}

/// Bricks along each axis of a model.
fn brick_grid(size: IVec3) -> IVec3 {
    (size + BRICK - 1) / BRICK
}

/// Largest model edge, voxels (64 m).
pub const MAX_MODEL_EDGE: i32 = 1024;
/// Most voxels in one model.
pub const MAX_MODEL_VOXELS: usize = 1 << 24;
/// A model voxel that a stamp leaves as it is (not air, not a material),
/// so a baked change can store only the voxels it changed.
pub const MODEL_KEEP: u16 = u16::MAX;
/// Models that take no more bytes than this stay in memory.
const SMALL: usize = 1 << 10;

/// Reads a model from its file.
pub type ReadModel = fn(&Path) -> Result<VoxelModel, String>;

impl VoxelModel {
    /// `voxels` in x-fastest, then y, then z order. None if the size is
    /// out of range or the data does not match it.
    pub fn new(size: IVec3, voxels: Vec<u16>) -> Option<Self> {
        let ok = size.min_element() >= 1
            && size.max_element() <= MAX_MODEL_EDGE
            && (size.x as usize) * (size.y as usize) * (size.z as usize) == voxels.len()
            && voxels.len() <= MAX_MODEL_VOXELS;
        if !ok {
            return None;
        }
        if voxels.len() <= DENSE_VOXELS {
            return Some(Self {
                size,
                voxels: Kept::Here(Store::Dense(voxels)),
            });
        }
        let g = brick_grid(size);
        let mut bricks = Vec::with_capacity((g.x * g.y * g.z) as usize);
        for bz in 0..g.z {
            for by in 0..g.y {
                for bx in 0..g.x {
                    let lo = IVec3::new(bx, by, bz) * BRICK;
                    let n = (size - lo).min(IVec3::splat(BRICK));
                    // Past the model's edge a brick repeats its corner.
                    let mut b = [voxels[(lo.x + size.x * (lo.y + size.y * lo.z)) as usize]; BRICK_VOXELS];
                    for z in 0..n.z {
                        for y in 0..n.y {
                            let from = (lo.x + size.x * (lo.y + y + size.y * (lo.z + z))) as usize;
                            let to = (BRICK * (y + BRICK * z)) as usize;
                            b[to..to + n.x as usize].copy_from_slice(&voxels[from..from + n.x as usize]);
                        }
                    }
                    bricks.push(Brick::new(&b));
                }
            }
        }
        Some(Self {
            size,
            voxels: Kept::Here(Store::Bricks(bricks)),
        })
    }

    pub fn size(&self) -> IVec3 {
        self.size
    }

    /// A model of this size whose voxels stay in `file` until they are
    /// asked for. `read` makes the model from the file; its size must be
    /// this one.
    pub fn in_file(size: IVec3, file: PathBuf, read: ReadModel) -> Self {
        Self {
            size,
            voxels: Kept::File(Resting::new(file, size, read, None)),
        }
    }

    /// This model, now that `file` has it too: its voxels may leave memory.
    pub fn with_file(self, file: PathBuf, read: ReadModel) -> Self {
        match self.voxels {
            // Not worth a trip to the file.
            Kept::Here(ref s) if s.bytes() <= SMALL => self,
            Kept::Here(s) => Self {
                size: self.size,
                voxels: Kept::File(Resting::new(file, self.size, read, Some(s))),
            },
            Kept::File(ref r) => {
                r.add_file(&file);
                self
            }
        }
    }

    /// Another file with this model, for when the first one goes away.
    pub fn add_file(&self, file: &Path) {
        if let Kept::File(r) = &self.voxels {
            r.add_file(file);
        }
    }

    /// The voxels if they need no file (see [`Self::with_file`]).
    pub(crate) fn into_store(self) -> Option<Store> {
        match self.voxels {
            Kept::Here(s) => Some(s),
            Kept::File(_) => None,
        }
    }

    /// Hold the voxels in memory, to read many of them one by one.
    pub fn open(&self) -> OpenModel<'_> {
        OpenModel {
            size: self.size,
            voxels: match &self.voxels {
                Kept::Here(s) => Held::Here(s),
                Kept::File(r) => r.open().map_or(Held::Lost, Held::File),
            },
        }
    }

    /// Materials, x fastest, then y, then z. A large model is unpacked
    /// for this: call it once, not per voxel.
    pub fn voxels(&self) -> Cow<'_, [u16]> {
        match self.open().voxels {
            Held::Here(Store::Dense(v)) => Cow::Borrowed(v),
            Held::Here(Store::Bricks(b)) => Cow::Owned(Store::unpack(self.size, b)),
            Held::File(s) => Cow::Owned(match &*s {
                Store::Dense(v) => v.clone(),
                Store::Bricks(b) => Store::unpack(self.size, b),
            }),
            Held::Lost => Cow::Owned(vec![MODEL_KEEP; (self.size.x * self.size.y * self.size.z) as usize]),
        }
    }

    /// Material at a model voxel; None outside the model. For many voxels
    /// [`Self::open`] the model first.
    pub fn get(&self, v: IVec3) -> Option<u16> {
        self.open().get(v)
    }
}

impl OpenModel<'_> {
    pub fn size(&self) -> IVec3 {
        self.size
    }

    /// Material at a model voxel; None outside the model.
    pub fn get(&self, v: IVec3) -> Option<u16> {
        (v.cmpge(IVec3::ZERO).all() && v.cmplt(self.size).all()).then(|| match &self.voxels {
            Held::Here(s) => s.at(self.size, v),
            Held::File(s) => s.at(self.size, v),
            Held::Lost => MODEL_KEEP,
        })
    }
}

impl PartialEq for VoxelModel {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other) || (self.size == other.size && self.voxels() == other.voxels())
    }
}

impl Eq for VoxelModel {}

impl std::fmt::Debug for VoxelModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoxelModel").field("size", &self.size).finish_non_exhaustive()
    }
}

/// How a model sits in the world: quarter turns about +y (each turns +x
/// towards +z), an optional mirror across x applied first, and the world
/// voxel of the placed model's minimum corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub origin: IVec3,
    pub turns: u8,
    pub mirror: bool,
}

impl Placement {
    /// Size of the model once turned.
    pub fn placed_size(&self, size: IVec3) -> IVec3 {
        if self.turns % 2 == 1 {
            IVec3::new(size.z, size.y, size.x)
        } else {
            size
        }
    }

    /// Model voxel shown at world voxel `w` (may be outside the model).
    pub fn to_model(&self, size: IVec3, w: IVec3) -> IVec3 {
        let o = w - self.origin;
        let (sx, sz) = (size.x, size.z);
        let mut m = match self.turns % 4 {
            0 => o,
            1 => IVec3::new(o.z, o.y, sz - 1 - o.x),
            2 => IVec3::new(sx - 1 - o.x, o.y, sz - 1 - o.z),
            _ => IVec3::new(sx - 1 - o.z, o.y, o.x),
        };
        if self.mirror {
            m.x = sx - 1 - m.x;
        }
        m
    }

    /// World voxel where model voxel `m` lands (the inverse of `to_model`).
    pub fn to_world(&self, size: IVec3, m: IVec3) -> IVec3 {
        let (sx, sz) = (size.x, size.z);
        let m = if self.mirror { IVec3::new(sx - 1 - m.x, m.y, m.z) } else { m };
        let o = match self.turns % 4 {
            0 => m,
            1 => IVec3::new(sz - 1 - m.z, m.y, m.x),
            2 => IVec3::new(sx - 1 - m.x, m.y, sz - 1 - m.z),
            _ => IVec3::new(m.z, m.y, sx - 1 - m.x),
        };
        o + self.origin
    }
}

/// A solid shape in world metres.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Sphere {
        center: DVec3,
        radius: f64,
    },
    /// Axis-aligned box between two corners (min <= max on every axis).
    Box {
        min: DVec3,
        max: DVec3,
    },
    /// Upright cylinder: centre of its base disc, height up +y, radius.
    Cylinder {
        base: DVec3,
        height: f64,
        radius: f64,
    },
    /// Segment from `a` to `b` swept by a sphere.
    Capsule {
        a: DVec3,
        b: DVec3,
        radius: f64,
    },
    /// A voxel model placed on the level-0 grid. Only `EditMode::Stamp`
    /// uses its materials; other modes treat its solid voxels as the shape.
    Model {
        model: Arc<VoxelModel>,
        at: Placement,
    },
}

impl Shape {
    /// Signed distance in metres: negative inside, positive outside.
    pub fn sdf(&self, p: DVec3) -> f64 {
        match *self {
            Shape::Sphere { center, radius } => (p - center).length() - radius,
            Shape::Box { min, max } => {
                let c = (min + max) * 0.5;
                let h = (max - min) * 0.5;
                let q = (p - c).abs() - h;
                q.max(DVec3::ZERO).length() + q.max_element().min(0.0)
            }
            Shape::Cylinder { base, height, radius } => {
                let half = height * 0.5;
                let rel = p - base - DVec3::new(0.0, half, 0.0);
                let d = DVec2::new(DVec2::new(rel.x, rel.z).length() - radius, rel.y.abs() - half);
                d.max_element().min(0.0) + d.max(DVec2::ZERO).length()
            }
            Shape::Capsule { a, b, radius } => {
                let ab = b - a;
                let len2 = ab.length_squared();
                let t = if len2 > 0.0 {
                    ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (p - (a + ab * t)).length() - radius
            }
            Shape::Model { ref model, at } => {
                let vs = voxel_size(0);
                let w = (p / vs).floor().as_ivec3();
                match model.get(at.to_model(model.size(), w)) {
                    Some(m) if m != 0 => -0.5 * vs,
                    _ => vs,
                }
            }
        }
    }

    /// Whether every point of a box (metres) lies within `limit` of the
    /// shape's surface or inside it, or none does. None: some may, or it
    /// is not known.
    fn covers(&self, lo: DVec3, hi: DVec3, limit: f64) -> Option<bool> {
        // The point of the box that is nearest to the shape. The parts of
        // these distances along each axis do not depend on each other.
        let near = match *self {
            Shape::Sphere { center, .. } => center.clamp(lo, hi),
            Shape::Box { min, max } => ((min + max) * 0.5).clamp(lo, hi),
            Shape::Cylinder { base, height, .. } => (base + DVec3::Y * (height * 0.5)).clamp(lo, hi),
            Shape::Capsule { .. } | Shape::Model { .. } => return None,
        };
        if self.sdf(near) > limit {
            return Some(false);
        }
        // The shapes are convex, so the distance is largest at a corner.
        let all = (0..8).all(|c| {
            let far = DVec3::select(glam::BVec3::new(c & 1 != 0, c & 2 != 0, c & 4 != 0), hi, lo);
            self.sdf(far) <= limit
        });
        all.then_some(true)
    }

    /// World box (metres) that contains the shape.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        match *self {
            Shape::Sphere { center, radius } => (center - DVec3::splat(radius), center + DVec3::splat(radius)),
            Shape::Box { min, max } => (min, max),
            Shape::Cylinder { base, height, radius } => (base - DVec3::new(radius, 0.0, radius), base + DVec3::new(radius, height, radius)),
            Shape::Capsule { a, b, radius } => (a.min(b) - DVec3::splat(radius), a.max(b) + DVec3::splat(radius)),
            Shape::Model { ref model, at } => {
                let vs = voxel_size(0);
                let lo = at.origin.as_dvec3() * vs;
                (lo, lo + at.placed_size(model.size()).as_dvec3() * vs)
            }
        }
    }
}

/// What an edit does to the voxels inside its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    /// Make them air.
    Carve,
    /// Make them solid with the edit's material.
    Fill,
    /// Recolour solid voxels; air stays air.
    Paint,
    /// Recolour only voxels of this material.
    Replace { from: u16 },
    /// Copy a model's voxels with their own materials (shape must be a
    /// model). Its air voxels leave the world alone, or carve when
    /// `carve_air` is set.
    Stamp { carve_air: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub shape: Shape,
    pub mode: EditMode,
    /// Material for fill, paint and replace. Ignored by carve.
    pub material: u16,
}

impl Edit {
    /// The prototype's sphere edit: material 0 carves, anything else fills.
    pub fn sphere(center: DVec3, radius: f64, material: u16) -> Self {
        Self {
            shape: Shape::Sphere { center, radius },
            mode: if material == 0 { EditMode::Carve } else { EditMode::Fill },
            material,
        }
    }

    /// Can this edit add solid voxels where there were none? Carves, paints
    /// and replaces never turn air into solid, so an empty box stays empty.
    pub fn adds_solid(&self) -> bool {
        matches!(self.mode, EditMode::Fill | EditMode::Stamp { .. })
    }

    /// Can this edit change a box that the field reports as uniformly solid?
    pub fn changes_solid(&self, material: u16) -> bool {
        match self.mode {
            EditMode::Carve | EditMode::Stamp { .. } => true,
            EditMode::Fill | EditMode::Paint => material != self.material,
            EditMode::Replace { from } => from == material && from != self.material,
        }
    }

    fn apply_voxel(&self, m: &mut u16) {
        match self.mode {
            EditMode::Carve => *m = 0,
            EditMode::Fill => *m = self.material,
            EditMode::Paint => {
                if *m != 0 {
                    *m = self.material
                }
            }
            EditMode::Replace { from } => {
                if *m == from {
                    *m = self.material
                }
            }
            // Handled per voxel in `EditList::apply`; a stamp without a
            // model shape fills like `Fill`.
            EditMode::Stamp { .. } => *m = self.material,
        }
    }
}

/// Grid cell edge for the edit index, metres (one level-0 chunk).
const CELL: f64 = 16.0;
/// Edits that would occupy more cells than this go on an always-checked list.
const MAX_CELLS_PER_EDIT: i64 = 4096;
/// Queries spanning more cells than this scan the bounds list instead.
const MAX_QUERY_CELLS: i64 = 512;

#[derive(Default)]
struct Inner {
    edits: Vec<Edit>,
    bounds: Vec<(DVec3, DVec3)>,
    grid: IntMap<IVec3, Vec<u32>>,
    large: Vec<u32>,
    /// The highest top (metres) of the edits over each column of cells
    /// (x, z), large ones left out: they are in `large`.
    tops: IntMap<glam::IVec2, f64>,
    /// The number of each edit, counted from the list's start: it stays
    /// when edits before it are dropped ([`EditList::keep`]).
    serial: Vec<u64>,
    next_serial: u64,
    /// Goes up when the whole list is replaced (see [`EditMark`]).
    epoch: u64,
}

/// A moment in an edit list's life, to ask later what came after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditMark {
    epoch: u64,
    serial: u64,
}

fn cell_range(lo: DVec3, hi: DVec3) -> (IVec3, IVec3, i64) {
    let a = (lo / CELL).floor().as_ivec3();
    let b = (hi / CELL).floor().as_ivec3();
    let n = (b - a + IVec3::ONE).as_i64vec3();
    (a, b, n.x.max(0) * n.y.max(0) * n.z.max(0))
}

fn overlaps(a: (DVec3, DVec3), lo: DVec3, hi: DVec3, pad: f64) -> bool {
    a.0.x - pad <= hi.x && a.1.x + pad >= lo.x && a.0.y - pad <= hi.y && a.1.y + pad >= lo.y && a.0.z - pad <= hi.z && a.1.z + pad >= lo.z
}

impl Inner {
    fn insert(&mut self, e: Edit) {
        let i = self.edits.len() as u32;
        let b = e.shape.bounds();
        self.edits.push(e);
        self.bounds.push(b);
        self.serial.push(self.next_serial);
        self.next_serial += 1;
        // Pad by the coarsest voxel the quarter-voxel rule could reach at the
        // finest levels; coarse levels query with their own padding.
        let (a, c, n) = cell_range(b.0 - DVec3::splat(1.0), b.1 + DVec3::splat(1.0));
        if n > MAX_CELLS_PER_EDIT {
            self.large.push(i);
            return;
        }
        for z in a.z..=c.z {
            for x in a.x..=c.x {
                let t = self.tops.entry(glam::IVec2::new(x, z)).or_insert(f64::NEG_INFINITY);
                *t = t.max(b.1.y);
            }
        }
        for z in a.z..=c.z {
            for y in a.y..=c.y {
                for x in a.x..=c.x {
                    self.grid.entry(IVec3::new(x, y, z)).or_default().push(i);
                }
            }
        }
    }

    /// Indices of edits whose bounds (plus `pad`) overlap the box, in order.
    fn query(&self, lo: DVec3, hi: DVec3, pad: f64) -> Vec<u32> {
        if self.edits.is_empty() {
            return Vec::new();
        }
        let (a, c, n) = cell_range(lo - DVec3::splat(pad), hi + DVec3::splat(pad));
        // Edits sit in every cell their bounds reach, so the padded box finds
        // them whatever the pad: coarse levels need no walk over all edits.
        let mut out: Vec<u32> = if n > MAX_QUERY_CELLS {
            (0..self.edits.len() as u32).collect()
        } else {
            let mut v = self.large.clone();
            for z in a.z..=c.z {
                for y in a.y..=c.y {
                    for x in a.x..=c.x {
                        if let Some(list) = self.grid.get(&IVec3::new(x, y, z)) {
                            v.extend_from_slice(list);
                        }
                    }
                }
            }
            v.sort_unstable();
            v.dedup();
            v
        };
        out.retain(|&i| overlaps(self.bounds[i as usize], lo, hi, pad));
        out
    }
}

#[derive(Default)]
pub struct EditList {
    inner: RwLock<Inner>,
    version: AtomicU64,
}

fn box_metres(level: LevelIndex, b: VoxelBox) -> (DVec3, DVec3) {
    let vs = voxel_size(level);
    (b.min.as_dvec3() * vs, (b.min + IVec3::splat(b.size)).as_dvec3() * vs)
}

impl EditList {
    pub fn push(&self, e: Edit) {
        self.inner.write().unwrap().insert(e);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Add edits after the ones there, in order.
    pub fn extend(&self, edits: impl IntoIterator<Item = Edit>) {
        let mut inner = self.inner.write().unwrap();
        for e in edits {
            inner.insert(e);
        }
        drop(inner);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Replace the whole list (undo, redo, loading a world).
    pub fn set_all(&self, edits: impl IntoIterator<Item = Edit>) {
        let mut inner = Inner::default();
        for e in edits {
            inner.insert(e);
        }
        let mut held = self.inner.write().unwrap();
        inner.epoch = held.epoch + 1;
        *held = inner;
        drop(held);
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Drop the edits marked false, which must be ones that nothing shows
    /// of ([`crate::covered::needed`]): the world counts as unchanged.
    pub fn keep(&self, keep: &[bool]) {
        let mut held = self.inner.write().unwrap();
        debug_assert_eq!(held.edits.len(), keep.len());
        let mut inner = Inner {
            epoch: held.epoch,
            ..Default::default()
        };
        let old = std::mem::take(&mut held.edits);
        for ((e, serial), k) in old.into_iter().zip(&held.serial).zip(keep) {
            if *k {
                inner.next_serial = *serial;
                inner.insert(e);
            }
        }
        inner.next_serial = held.next_serial;
        *held = inner;
    }

    pub fn clear(&self) {
        self.set_all([]);
    }

    /// Now, for a later [`EditList::since`].
    pub fn mark(&self) -> EditMark {
        let inner = self.inner.read().unwrap();
        EditMark {
            epoch: inner.epoch,
            serial: inner.next_serial,
        }
    }

    /// World boxes (metres) of the edits added after `mark`. None: the
    /// list was replaced since, so anything may have changed.
    pub fn since(&self, mark: EditMark) -> Option<Vec<(DVec3, DVec3)>> {
        let inner = self.inner.read().unwrap();
        let first = inner.serial.partition_point(|s| *s < mark.serial);
        (inner.epoch == mark.epoch).then(|| inner.bounds[first..].to_vec())
    }

    pub fn len(&self) -> usize {
        self.inner.read().unwrap().edits.len()
    }

    /// The highest top (metres) of the edits that reach over the point
    /// (x, z), or None when none does: where a look down for the ground
    /// starts. A cheap look at the column's cells, not at every edit.
    pub fn top_over(&self, x: f64, z: f64) -> Option<f64> {
        let inner = self.inner.read().unwrap();
        let cell = glam::IVec2::new((x / CELL).floor() as i32, (z / CELL).floor() as i32);
        let mut top = inner.tops.get(&cell).copied().unwrap_or(f64::NEG_INFINITY);
        for &i in &inner.large {
            let (lo, hi) = inner.bounds[i as usize];
            if lo.x - 1.0 <= x && hi.x + 1.0 >= x && lo.z - 1.0 <= z && hi.z + 1.0 >= z {
                top = top.max(hi.y);
            }
        }
        top.is_finite().then_some(top)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn snapshot(&self) -> Vec<Edit> {
        self.inner.read().unwrap().edits.clone()
    }

    /// A list of its own with the edits that reach into a box (metres), in
    /// order: inside the box, a world made with it is the same.
    pub fn near(&self, lo: DVec3, hi: DVec3) -> EditList {
        let mut near = Inner::default();
        let inner = self.inner.read().unwrap();
        for i in inner.query(lo, hi, 1.0) {
            near.insert(inner.edits[i as usize].clone());
        }
        EditList {
            inner: RwLock::new(near),
            version: AtomicU64::new(0),
        }
    }

    /// A list of its own with the same edits.
    pub(crate) fn copy(&self) -> EditList {
        let out = EditList::default();
        if !self.is_empty() {
            out.extend(self.snapshot());
        }
        out
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Could any edit change this box (with the quarter-voxel dilation)?
    /// `field` is the field's own cheap answer for the box, so edits that
    /// cannot change it (a carve in empty air, a paint of matching
    /// material) don't force the box to be built voxel by voxel.
    pub fn touches_region(&self, level: LevelIndex, b: VoxelBox, field: crate::Region) -> bool {
        let inner = self.inner.read().unwrap();
        if inner.edits.is_empty() {
            return false;
        }
        let (lo, hi) = box_metres(level, b);
        let pad = voxel_size(level);
        inner.query(lo, hi, pad).iter().any(|&i| {
            let e = &inner.edits[i as usize];
            match field {
                crate::Region::Empty => e.adds_solid(),
                crate::Region::Solid(m) => e.changes_solid(m),
                crate::Region::Mixed => true,
            }
        })
    }

    /// Does any edit reach into this box (with the quarter-voxel dilation)?
    pub fn touches(&self, level: LevelIndex, b: VoxelBox) -> bool {
        self.touches_region(level, b, crate::Region::Mixed)
    }

    /// Apply all edits, in order, to one brick's materials.
    pub fn apply(&self, level: LevelIndex, min: IVec3, mats: &mut [u16; 512]) {
        let vs = voxel_size(level);
        let (lo, hi) = box_metres(level, VoxelBox { min, size: 8 });
        // Not while holding the list: a stamp may read its model from the
        // disk, and whoever adds an edit (a game's window, for each one its
        // server sends) would wait for that (dev team issue #163).
        let near: Vec<Edit> = {
            let inner = self.inner.read().unwrap();
            let ids = inner.query(lo, hi, vs);
            ids.into_iter().map(|i| inner.edits[i as usize].clone()).collect()
        };
        for e in &near {
            // Solid when the shape's signed distance at the voxel centre is
            // within a quarter voxel (the same rule the fields use).
            let limit = 0.25 * vs;
            if let (Shape::Model { model, at }, EditMode::Stamp { carve_air }) = (&e.shape, e.mode) {
                stamp(model, *at, carve_air, min, vs, mats);
                continue;
            }
            // Most of a big shape's bricks are wholly inside it.
            match e.shape.covers(lo + 0.5 * vs, hi - 0.5 * vs, limit) {
                Some(true) => {
                    mats.iter_mut().for_each(|m| e.apply_voxel(m));
                    continue;
                }
                Some(false) => continue,
                None => {}
            }
            for z in 0..8 {
                for y in 0..8 {
                    for x in 0..8 {
                        let p = (min + IVec3::new(x, y, z)).as_dvec3() * vs + DVec3::splat(0.5 * vs);
                        if e.shape.sdf(p) <= limit {
                            e.apply_voxel(&mut mats[cell512(x as u32, y as u32, z as u32) as usize]);
                        }
                    }
                }
            }
        }
    }

    /// World-space box (metres) of every edit, in order.
    pub fn bounds(&self) -> Vec<(DVec3, DVec3)> {
        self.inner.read().unwrap().bounds.clone()
    }

    /// World-space box (metres) of the most recent `n` edits combined.
    pub fn bounds_of_last(&self, n: usize) -> Option<(DVec3, DVec3)> {
        let inner = self.inner.read().unwrap();
        let tail = &inner.bounds[inner.bounds.len().saturating_sub(n)..];
        union_bounds(tail.iter().copied())
    }
}

/// Copy model materials into one brick. Each brick voxel takes the model
/// voxel under its centre, so coarse levels show the model sampled.
fn stamp(model: &VoxelModel, at: Placement, carve_air: bool, min: IVec3, vs: f64, mats: &mut [u16; 512]) {
    let vs0 = voxel_size(0);
    let size = model.size();
    let model = LazyCell::new(|| model.open());
    let mut put = |x: i32, y: i32, z: i32, w: IVec3| match model.get(at.to_model(size, w)) {
        Some(MODEL_KEEP) => {}
        Some(0) if carve_air => mats[cell512(x as u32, y as u32, z as u32) as usize] = 0,
        Some(m) if m != 0 => mats[cell512(x as u32, y as u32, z as u32) as usize] = m,
        _ => {}
    };
    // A brick voxel shows the model voxel under its centre. Levels double
    // the voxel, so for brick voxel `v` that is model-grid voxel
    // `v * k + k / 2` (`k` level-0 voxels per voxel), and only the part of
    // the brick whose centres fall inside the placed model needs a look.
    let k = (vs / vs0) as i32;
    if k >= 1 && k as f64 * vs0 == vs && k.count_ones() == 1 && min.abs().max_element() < i32::MAX / (2 * k) {
        let half = k / 2;
        let first = |edge: IVec3| (edge - IVec3::splat(half) + IVec3::splat(k - 1)).div_euclid(IVec3::splat(k));
        let lo = (first(at.origin) - min).max(IVec3::ZERO);
        let hi = (first(at.origin + at.placed_size(size)) - min).min(IVec3::splat(8));
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    put(x, y, z, (min + IVec3::new(x, y, z)) * k + IVec3::splat(half));
                }
            }
        }
        return;
    }
    for z in 0..8 {
        for y in 0..8 {
            for x in 0..8 {
                let p = (min + IVec3::new(x, y, z)).as_dvec3() * vs + DVec3::splat(0.5 * vs);
                put(x, y, z, (p / vs0).floor().as_ivec3());
            }
        }
    }
}

/// Smallest box containing all the given boxes.
pub fn union_bounds(it: impl IntoIterator<Item = (DVec3, DVec3)>) -> Option<(DVec3, DVec3)> {
    it.into_iter().fold(None, |acc, (lo, hi)| {
        Some(match acc {
            None => (lo, hi),
            Some((a, b)) => (a.min(lo), b.max(hi)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_round_trips() {
        let size = IVec3::new(3, 2, 5);
        for turns in 0..4 {
            for mirror in [false, true] {
                let at = Placement {
                    origin: IVec3::new(10, -4, 7),
                    turns,
                    mirror,
                };
                let ps = at.placed_size(size);
                let mut seen = std::collections::HashSet::new();
                for z in 0..size.z {
                    for y in 0..size.y {
                        for x in 0..size.x {
                            let m = IVec3::new(x, y, z);
                            let w = at.to_world(size, m);
                            assert!(
                                w.cmpge(at.origin).all() && w.cmplt(at.origin + ps).all(),
                                "{turns} {mirror} {m} {w}"
                            );
                            assert_eq!(at.to_model(size, w), m);
                            assert!(seen.insert(w));
                        }
                    }
                }
            }
        }
        // One quarter turn sends the model's +x to the world's +z.
        let at = Placement {
            origin: IVec3::ZERO,
            turns: 1,
            mirror: false,
        };
        let a = at.to_world(size, IVec3::new(0, 0, 0));
        let b = at.to_world(size, IVec3::new(1, 0, 0));
        assert_eq!(b - a, IVec3::new(0, 0, 1));
    }

    /// The stamp loop as it was first written: every brick voxel, its
    /// centre worked out in metres.
    fn stamp_plain(model: &VoxelModel, at: Placement, carve_air: bool, min: IVec3, vs: f64, mats: &mut [u16; 512]) {
        let vs0 = voxel_size(0);
        for z in 0..8 {
            for y in 0..8 {
                for x in 0..8 {
                    let p = (min + IVec3::new(x, y, z)).as_dvec3() * vs + DVec3::splat(0.5 * vs);
                    let w = (p / vs0).floor().as_ivec3();
                    match model.get(at.to_model(model.size(), w)) {
                        Some(MODEL_KEEP) => {}
                        Some(0) if carve_air => mats[cell512(x as u32, y as u32, z as u32) as usize] = 0,
                        Some(m) if m != 0 => mats[cell512(x as u32, y as u32, z as u32) as usize] = m,
                        _ => {}
                    }
                }
            }
        }
    }

    #[test]
    fn stamp_matches_the_plain_loop_at_every_level() {
        // A model with air, materials and kept voxels, placed every way.
        let size = IVec3::new(13, 9, 21);
        let voxels: Vec<u16> = (0..size.x * size.y * size.z)
            .map(|i| match voxel_core::hash::hash_u32(i as u32) % 5 {
                0 => 0,
                1 => MODEL_KEEP,
                m => m as u16,
            })
            .collect();
        let model = VoxelModel::new(size, voxels).unwrap();
        for level in 0..5i8 {
            let vs = voxel_size(level);
            for (origin, turns, mirror) in [
                (IVec3::new(-7, 3, 5), 0u8, false),
                (IVec3::new(30, -20, -41), 1, true),
                (IVec3::new(1, 0, -1), 3, false),
            ] {
                let at = Placement { origin, turns, mirror };
                for carve_air in [false, true] {
                    for bz in -8..8 {
                        for by in -6..6 {
                            for bx in -8..8 {
                                let min = IVec3::new(bx, by, bz) * 8;
                                let (mut a, mut b) = ([7u16; 512], [7u16; 512]);
                                stamp(&model, at, carve_air, min, vs, &mut a);
                                stamp_plain(&model, at, carve_air, min, vs, &mut b);
                                assert_eq!(a, b, "level {level} brick {min} at {origin} turns {turns}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn stamp_keeps_marked_voxels() {
        let model = Arc::new(VoxelModel::new(IVec3::new(3, 1, 1), vec![5, MODEL_KEEP, 0]).unwrap());
        let list = EditList::default();
        let mut mats = [7u16; 512];
        list.push(Edit {
            shape: Shape::Model {
                model,
                at: Placement {
                    origin: IVec3::ZERO,
                    turns: 0,
                    mirror: false,
                },
            },
            mode: EditMode::Stamp { carve_air: true },
            material: 0,
        });
        list.apply(0, IVec3::ZERO, &mut mats);
        assert_eq!(
            &[
                mats[cell512(0, 0, 0) as usize],
                mats[cell512(1, 0, 0) as usize],
                mats[cell512(2, 0, 0) as usize]
            ],
            &[5, 7, 0]
        );
    }

    #[test]
    fn stamp_copies_materials() {
        // 2x1x1 model: material 5 then air; carve_air clears the air voxel.
        let model = Arc::new(VoxelModel::new(IVec3::new(2, 1, 1), vec![5, 0]).unwrap());
        let list = EditList::default();
        let mut mats = [7u16; 512];
        list.push(Edit {
            shape: Shape::Model {
                model: model.clone(),
                at: Placement {
                    origin: IVec3::new(1, 0, 0),
                    turns: 0,
                    mirror: false,
                },
            },
            mode: EditMode::Stamp { carve_air: false },
            material: 0,
        });
        list.apply(0, IVec3::ZERO, &mut mats);
        assert_eq!(mats[cell512(1, 0, 0) as usize], 5);
        assert_eq!(mats[cell512(2, 0, 0) as usize], 7);
        assert_eq!(mats[cell512(0, 0, 0) as usize], 7);
        list.push(Edit {
            shape: Shape::Model {
                model,
                at: Placement {
                    origin: IVec3::new(1, 0, 0),
                    turns: 0,
                    mirror: false,
                },
            },
            mode: EditMode::Stamp { carve_air: true },
            material: 0,
        });
        list.apply(0, IVec3::ZERO, &mut mats);
        assert_eq!(mats[cell512(2, 0, 0) as usize], 0);
    }

    #[test]
    fn carve_then_fill_order() {
        let l = EditList::default();
        l.push(Edit::sphere(DVec3::splat(0.25), 0.2, 0));
        l.push(Edit::sphere(DVec3::splat(0.25), 0.1, 18));
        let mut m = [5u16; 512];
        l.apply(0, IVec3::ZERO, &mut m);
        let c = cell512(3, 3, 3) as usize; // centre voxel at 0.21875 m
        assert_eq!(m[c], 18);
        assert_eq!(m[cell512(1, 3, 3) as usize], 0);
        assert_eq!(m[cell512(7, 7, 7) as usize], 5);
        assert!(l.touches(0, VoxelBox { min: IVec3::ZERO, size: 8 }));
        assert!(!l.touches(
            0,
            VoxelBox {
                min: IVec3::splat(64),
                size: 8
            }
        ));
    }

    #[test]
    fn shape_distances() {
        let b = Shape::Box {
            min: DVec3::ZERO,
            max: DVec3::ONE,
        };
        assert!(b.sdf(DVec3::splat(0.5)) < 0.0);
        assert!((b.sdf(DVec3::new(2.0, 0.5, 0.5)) - 1.0).abs() < 1e-9);
        let c = Shape::Cylinder {
            base: DVec3::ZERO,
            height: 2.0,
            radius: 1.0,
        };
        assert!(c.sdf(DVec3::new(0.0, 1.0, 0.0)) < 0.0);
        assert!(c.sdf(DVec3::new(0.0, -0.5, 0.0)) > 0.0);
        assert!((c.sdf(DVec3::new(3.0, 1.0, 0.0)) - 2.0).abs() < 1e-9);
        let k = Shape::Capsule {
            a: DVec3::ZERO,
            b: DVec3::new(0.0, 0.0, 4.0),
            radius: 0.5,
        };
        assert!(k.sdf(DVec3::new(0.0, 0.0, 2.0)) < 0.0);
        assert!((k.sdf(DVec3::new(0.0, 2.0, 2.0)) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn paint_and_replace_leave_air() {
        let l = EditList::default();
        let all = Shape::Box {
            min: DVec3::splat(-1.0),
            max: DVec3::splat(2.0),
        };
        l.push(Edit {
            shape: all.clone(),
            mode: EditMode::Paint,
            material: 7,
        });
        l.push(Edit {
            shape: all,
            mode: EditMode::Replace { from: 7 },
            material: 9,
        });
        let mut m = [0u16; 512];
        m[0] = 3;
        m[1] = 4;
        l.apply(0, IVec3::ZERO, &mut m);
        assert_eq!(m[0], 9);
        assert_eq!(m[1], 9);
        assert_eq!(m[2], 0);
        // A paint cannot make empty space solid.
        let b = VoxelBox { min: IVec3::ZERO, size: 8 };
        assert!(!l.touches_region(0, b, crate::Region::Empty));
        assert!(l.touches_region(0, b, crate::Region::Solid(3)));
    }

    /// Bricks answered as a whole are what the voxel by voxel rule gives.
    #[test]
    fn whole_bricks_match_the_plain_rule() {
        let c = DVec3::new(0.31, 0.77, -0.4);
        let shapes = [
            Shape::Sphere { center: c, radius: 1.3 },
            Shape::Box {
                min: DVec3::new(-1.0, -1.5, -0.98),
                max: DVec3::new(1.0, 0.5, 1.27),
            },
            Shape::Cylinder {
                base: c,
                height: 1.1,
                radius: 1.24,
            },
        ];
        for level in [0, 1, 3] {
            let vs = voxel_size(level);
            for shape in &shapes {
                let e = Edit {
                    shape: shape.clone(),
                    mode: EditMode::Fill,
                    material: 5,
                };
                let list = EditList::default();
                list.push(e.clone());
                let r = 5;
                for (x, y, z) in (0..11 * 11 * 11).map(|i| (i % 11 - r, i / 11 % 11 - r, i / 121 - r)) {
                    let min = IVec3::new(x, y, z) * 8;
                    let mut got = [0u16; 512];
                    list.apply(level, min, &mut got);
                    for i in 0..512 {
                        let l = IVec3::new(i % 8, i / 8 % 8, i / 64);
                        let p = (min + l).as_dvec3() * vs + DVec3::splat(0.5 * vs);
                        let want = shape.sdf(p) <= 0.25 * vs;
                        assert_eq!(
                            got[cell512(l.x as u32, l.y as u32, l.z as u32) as usize] != 0,
                            want,
                            "{shape:?} at {p}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn index_matches_linear_scan() {
        // Many small edits spread over 1 km plus a few huge ones: the grid
        // must give exactly the edits a full scan would, in order.
        let l = EditList::default();
        let mut s = 12345u64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % 100_000) as f64 / 100.0 - 500.0
        };
        for i in 0..2000 {
            let c = DVec3::new(rnd(), rnd() * 0.1, rnd());
            let r = if i % 500 == 0 { 300.0 } else { 0.5 + (i % 7) as f64 };
            l.push(Edit::sphere(c, r, (i % 3) as u16));
        }
        let inner = l.inner.read().unwrap();
        for q in 0..200 {
            let lo = DVec3::new(rnd(), rnd() * 0.1, rnd());
            let hi = lo + DVec3::splat(0.5 + (q % 40) as f64);
            let got = inner.query(lo, hi, 0.0625);
            let want: Vec<u32> = (0..inner.edits.len() as u32)
                .filter(|&i| overlaps(inner.bounds[i as usize], lo, hi, 0.0625))
                .collect();
            assert_eq!(got, want);
        }
    }
}
