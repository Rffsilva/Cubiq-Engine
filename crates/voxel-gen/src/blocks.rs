//! Worlds made of whole 1 m blocks.
//!
//! The land (heights, biomes, caves) comes from a [`LayeredSpec`], read one
//! block at a time: every block is one material, so a hillside is a flight
//! of 1 m steps, trees are stacks of blocks, and veins of ore are clusters
//! of them. Blocks sit on whole metres: the block at `(x, y, z)` fills
//! `x..x+1`, `y..y+1`, `z..z+1`.
//!
//! Besides looking the part, such a world is cheap: nearly every 8^3 brick
//! is one material, so chunks are small and quick to build. Only the top
//! block of the ground keeps voxel detail: its surface (grass) hangs a few
//! voxels over the soil on the sides.
//!
//! Bit-exact on every machine, as `layered` is.

use std::sync::Arc;

use glam::{DVec3, IVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::coords::CHUNK_VOXELS;
use voxel_core::format::cell512;
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::layered::{Layered, LayeredSpec};
use crate::noise::{cell_hash2, cell_hash3, rand01};
use crate::places::{Near, Places, Shaped};
use crate::{Field, Region, VoxelBox};

/// The level whose voxels are one block (1 m) wide.
const BLOCK_LEVEL: i32 = 4;
/// Level-0 voxels per block.
const BLOCK_VOXELS: i32 = 1 << BLOCK_LEVEL;
/// Bricks along a chunk.
const BRICKS: i32 = CHUNK_VOXELS / 8;
/// One tree at most per square of this many blocks.
const TREE_CELL: i32 = 5;
/// Blocks a tree reaches sideways from its trunk, and up from the ground.
const TREE_REACH: i32 = 3;
const TREE_TOP: i32 = 16;
/// One vein of each ore at most per cube of this many blocks.
const ORE_CELL: i32 = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TreeShape {
    /// A round crown on a short trunk.
    #[default]
    Round,
    /// A tall cone of branches.
    Cone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct BlockTree<M> {
    #[serde(default)]
    pub shape: TreeShape,
    pub trunk: M,
    pub leaves: M,
    /// How many per hectare (100 x 100 m), at most 400.
    pub per_hectare: f32,
    /// Only in these biomes of `land` (empty: everywhere).
    #[serde(default)]
    pub biomes: Vec<String>,
    /// Blocks of trunk: at least, and how many more at most.
    #[serde(default = "trunk")]
    pub trunk_blocks: [i32; 2],
}

fn trunk() -> [i32; 2] {
    [4, 2]
}

/// Veins of a block inside the rock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct Ore<M> {
    pub material: M,
    /// Share of 7 m cubes of rock that hold a vein, 0 to 1.
    pub chance: f32,
    /// Size of a vein: its radius in blocks, 0.5 (one block) to 3.
    #[serde(default = "vein")]
    pub radius: f32,
    /// Only below this height, metres.
    #[serde(default = "high")]
    pub below_m: i32,
}

fn vein() -> f32 {
    1.3
}
fn high() -> i32 {
    10_000
}
fn floor_m() -> i32 {
    -64
}

/// A world of 1 m blocks, as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct BlocksSpec<M> {
    /// Heights, biomes, caves and shores, as for the `layered` generator.
    /// `scatter` is not used here: see `trees`.
    pub land: LayeredSpec<M>,
    /// Open air below this height is filled with `water` (omit: no water).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sea_level_m: Option<i32>,
    pub water: M,
    /// The bottom of the world: everything below is `floor`.
    #[serde(default = "floor_m")]
    pub floor_m: i32,
    pub floor: M,
    /// Voxels (1/16 m) the surface hangs over the soil on the sides of the
    /// top block; 0 to 16 (16: the whole block is surface).
    #[serde(default = "lip")]
    pub surface_lip: i32,
    #[serde(default)]
    pub trees: Vec<BlockTree<M>>,
    /// Earlier ores win where veins meet.
    #[serde(default)]
    pub ores: Vec<Ore<M>>,
}

fn lip() -> i32 {
    3
}

impl<M> BlocksSpec<M> {
    pub fn map_materials<N, E>(self, mut f: impl FnMut(&str, M) -> Result<N, E>) -> Result<BlocksSpec<N>, E> {
        let land = self.land.map_materials(|p, m| f(&format!("land.{p}"), m))?;
        let mut trees = Vec::new();
        for (i, t) in self.trees.into_iter().enumerate() {
            trees.push(BlockTree {
                shape: t.shape,
                trunk: f(&format!("trees[{i}].trunk"), t.trunk)?,
                leaves: f(&format!("trees[{i}].leaves"), t.leaves)?,
                per_hectare: t.per_hectare,
                biomes: t.biomes,
                trunk_blocks: t.trunk_blocks,
            });
        }
        let mut ores = Vec::new();
        for (i, o) in self.ores.into_iter().enumerate() {
            ores.push(Ore {
                material: f(&format!("ores[{i}].material"), o.material)?,
                chance: o.chance,
                radius: o.radius,
                below_m: o.below_m,
            });
        }
        Ok(BlocksSpec {
            land,
            sea_level_m: self.sea_level_m,
            water: f("water", self.water)?,
            floor_m: self.floor_m,
            floor: f("floor", self.floor)?,
            surface_lip: self.surface_lip,
            trees,
            ores,
        })
    }

    /// Problems that make the spec unusable, as (field, message).
    pub fn check(&self) -> Result<(), (String, String)> {
        self.land.check().map_err(|(f, m)| (format!("land.{f}"), m))?;
        let bad = |f: String, m: &str| Err((f, m.to_string()));
        if !(-4000..=4000).contains(&self.floor_m) {
            return bad("floor_m".into(), "must be within +-4000");
        }
        if self.sea_level_m.is_some_and(|s| !(-4000..=4000).contains(&s)) {
            return bad("sea_level_m".into(), "must be within +-4000");
        }
        if !(0..=BLOCK_VOXELS).contains(&self.surface_lip) {
            return bad("surface_lip".into(), "must be 0 to 16");
        }
        if self.trees.len() > 16 {
            return bad("trees".into(), "at most 16 kinds of tree");
        }
        for (i, t) in self.trees.iter().enumerate() {
            if !(0.0..=400.0).contains(&t.per_hectare) {
                return bad(format!("trees[{i}].per_hectare"), "must be 0 to 400");
            }
            let [least, more] = t.trunk_blocks;
            if least < 1 || more < 0 || least + more > 12 {
                return bad(
                    format!("trees[{i}].trunk_blocks"),
                    "at least 1 block, at most 12 with the extra ones",
                );
            }
            if let Some(b) = t.biomes.iter().find(|b| !self.land.biomes.iter().any(|l| &l.name == *b)) {
                return bad(format!("trees[{i}].biomes"), &format!("'{b}' is not a biome of land"));
            }
        }
        if self.ores.len() > 16 {
            return bad("ores".into(), "at most 16 ores");
        }
        for (i, o) in self.ores.iter().enumerate() {
            if !(0.0..=1.0).contains(&o.chance) {
                return bad(format!("ores[{i}].chance"), "must be 0 to 1");
            }
            if !(0.5..=3.0).contains(&o.radius) {
                return bad(format!("ores[{i}].radius"), "must be 0.5 to 3");
            }
        }
        Ok(())
    }
}

/// A ready-made block world: plains, woods, mountains, desert and snow
/// round a sea, with caves. A good starting point to edit.
pub fn example() -> BlocksSpec<u16> {
    let mut land = crate::layered::example();
    land.base_height_m = -3.0;
    land.biome_size_m = 420.0;
    land.scatter.clear();
    land.shore_below_m = Some(2.5);
    for (l, (wl, amp, oct)) in land.layers.iter_mut().zip([(260.0, 22.0, 3), (480.0, 34.0, 2), (46.0, 3.0, 2)]) {
        (l.wavelength_m, l.amplitude_m, l.octaves) = (wl, amp, oct);
    }
    for b in &mut land.biomes {
        (b.height_scale, b.height_offset_m, b.surface_depth_m, b.soil_depth_m) = match b.name.as_str() {
            "mountains" => (1.5, 18.0, 1.0, 2.0),
            "forest" => (0.6, 4.0, 1.0, 3.0),
            "desert" => (0.35, 2.0, 1.0, 4.0),
            _ => (0.4, 2.0, 1.0, 3.0),
        };
        b.rock = id::ROCK;
        b.cliff = None;
        b.peak_above_m = b.peak_above_m.map(|_| 62.0);
    }
    let tree = |shape, leaves, per_hectare, biomes: &[&str], trunk_blocks| BlockTree {
        shape,
        trunk: id::BARK,
        leaves,
        per_hectare,
        biomes: biomes.iter().map(|b| b.to_string()).collect(),
        trunk_blocks,
    };
    BlocksSpec {
        land,
        sea_level_m: Some(0),
        water: id::WATER,
        floor_m: -48,
        floor: id::CONCRETE,
        surface_lip: lip(),
        trees: vec![
            tree(TreeShape::Round, id::LEAVES, 150.0, &["forest"], [4, 2]),
            tree(TreeShape::Round, id::LEAVES, 14.0, &["plains"], [4, 2]),
            tree(TreeShape::Cone, id::LEAVES_DARK, 60.0, &["mountains", "tundra"], [6, 3]),
        ],
        ores: Vec::new(),
    }
}

/// One placed tree: its lowest trunk block.
#[derive(Clone, Copy, Debug)]
struct Tree {
    rule: u16,
    at: IVec3,
    trunk: i32,
    hash: u32,
}

pub struct Blocks {
    spec: BlocksSpec<u16>,
    land: Layered,
    seed: u32,
    tree_biomes: Vec<Vec<u8>>,
    /// Highest and lowest the ground can be.
    ground: (i32, i32),
    places: Option<Arc<Places>>,
}

/// Ground under one column of blocks.
#[derive(Clone, Copy, Debug, Default)]
struct Column {
    /// The top block of the ground.
    top: i32,
    /// Its height before rounding, for caves.
    h: f32,
    biome: u8,
    /// Top material places want, 0 for the biome's.
    over: u16,
    /// Blocks of a river or lake: those below this one, of `liquid`.
    water: i32,
    liquid: u16,
    /// Bridges: first block, the one after the last, material.
    slabs: [(i32, i32, u16); 2],
    clear: bool,
}

impl Column {
    /// The highest block with something in it, trees aside.
    fn high(&self) -> i32 {
        let slabs = self.slabs.iter().filter(|s| s.0 < s.1);
        slabs.fold(self.top.max(self.water.saturating_sub(1)), |m, s| m.max(s.1 - 1))
    }
}

pub struct BlocksCtx {
    /// Blocks between columns (1 up to the block level).
    step: i32,
    /// First column, in columns, and columns along a side.
    origin: [i32; 2],
    side: i32,
    cols: Vec<Column>,
    /// Per brick column: lowest and highest top block, and trees in reach.
    spans: Vec<(i32, i32)>,
    trees: Vec<Vec<Tree>>,
    near: Option<Arc<Near>>,
}

/// Is a level's voxel at `v` inside which block? (Its centre's.)
fn block_of(level: LevelIndex, v: IVec3) -> IVec3 {
    let l = level as i32;
    if l <= BLOCK_LEVEL {
        v >> (BLOCK_LEVEL - l)
    } else {
        let k = 1 << (l - BLOCK_LEVEL);
        v * k + IVec3::splat(k / 2)
    }
}

impl Blocks {
    /// `spec` must have passed [`BlocksSpec::check`].
    pub fn new(spec: BlocksSpec<u16>, seed: u32) -> Self {
        let mut land = spec.land.clone();
        land.scatter.clear();
        land.places = None;
        let land = Layered::new(land, seed);
        let places = spec.land.make_places(seed, true, spec.sea_level_m.map(|s| s as f32));
        let (lo, hi) = land.height_limits();
        let tree_biomes = spec
            .trees
            .iter()
            .map(|t| {
                let of = |b: &String| spec.land.biomes.iter().position(|l| &l.name == b).map(|i| i as u8);
                t.biomes.iter().filter_map(of).collect()
            })
            .collect();
        Self {
            land,
            seed,
            tree_biomes,
            ground: (lo.floor() as i32 - 1, hi.ceil() as i32 + 1),
            places,
            spec,
        }
    }

    fn column(&self, x: i32, z: i32) -> Column {
        let c = self.natural(x, z);
        match &self.places {
            Some(p) => Self::with_places(c, &p.column([x as f32 + 0.5, z as f32 + 0.5], c.h)),
            None => c,
        }
    }

    fn column_in(&self, near: Option<&Near>, x: i32, z: i32) -> Column {
        let c = self.natural(x, z);
        match (&self.places, near) {
            (Some(p), Some(n)) => Self::with_places(c, &p.shape(n, [x as f32 + 0.5, z as f32 + 0.5], c.h)),
            _ => c,
        }
    }

    fn natural(&self, x: i32, z: i32) -> Column {
        let (h, biome) = self.land.ground(x as f32 + 0.5, z as f32 + 0.5, BLOCK_LEVEL as LevelIndex);
        Column {
            top: h.floor() as i32 - 1,
            h,
            biome,
            over: 0,
            water: i32::MIN,
            ..Default::default()
        }
    }

    fn with_places(mut c: Column, s: &Shaped) -> Column {
        c.h = s.h;
        c.top = s.h.floor() as i32 - 1;
        c.over = s.top;
        c.clear = s.clear;
        if s.water > s.h {
            c.water = s.water.floor() as i32;
            c.liquid = s.liquid;
        }
        // Rails are finer than a block, so only decks and piers.
        for (to, slab) in c.slabs.iter_mut().zip(&s.slabs) {
            if slab.material != 0 {
                *to = (slab.lo.floor() as i32, slab.hi.floor() as i32, slab.material);
            }
        }
        c
    }

    fn sea(&self) -> i32 {
        // Blocks below this one hold water.
        self.spec.sea_level_m.unwrap_or(i32::MIN)
    }

    /// The tree of a cell, if it has one.
    fn tree_in(&self, cx: i32, cz: i32) -> Option<Tree> {
        let h = cell_hash2(cx, cz, self.seed ^ 0x73ee);
        // Cheap test first: most cells are empty whatever the biome.
        let luck = rand01(h) * 10_000.0 / (TREE_CELL * TREE_CELL) as f32;
        if self.spec.trees.iter().all(|t| luck >= t.per_hectare) {
            return None;
        }
        let spread = (TREE_CELL - 1) as u32;
        let x = cx * TREE_CELL + ((h >> 3) % spread) as i32;
        let z = cz * TREE_CELL + ((h >> 11) % spread) as i32;
        let c = self.column(x, z);
        if c.clear || c.top < self.sea() || self.spec.land.shore_below_m.is_some_and(|s| c.h < s) {
            return None;
        }
        let mut less = 0.0;
        for (i, t) in self.spec.trees.iter().enumerate() {
            if !self.tree_biomes[i].is_empty() && !self.tree_biomes[i].contains(&c.biome) {
                continue;
            }
            less += t.per_hectare;
            if luck < less {
                // Not over a cave mouth.
                if self.ground_block(x, c.top, z, c, 1) == 0 {
                    return None;
                }
                let [least, more] = t.trunk_blocks;
                return Some(Tree {
                    rule: i as u16,
                    at: IVec3::new(x, c.top + 1, z),
                    trunk: least + ((h >> 17) % (more as u32 + 1)) as i32,
                    hash: h,
                });
            }
        }
        None
    }

    /// The tree's material at a block, if it reaches there.
    fn tree_block(&self, t: &Tree, b: IVec3) -> Option<u16> {
        let rule = &self.spec.trees[t.rule as usize];
        let d = b - t.at;
        let (ax, az) = (d.x.abs(), d.z.abs());
        if d.y < 0 || ax > TREE_REACH || az > TREE_REACH {
            return None;
        }
        if ax + az == 0 && d.y < t.trunk {
            return Some(rule.trunk);
        }
        let corner = |r: i32| ax == r && az == r;
        let ragged = cell_hash3(b.x, b.y, b.z, t.hash) & 1 == 0;
        let leaf = match rule.shape {
            TreeShape::Round => match d.y - t.trunk {
                -2 | -1 => ax <= 2 && az <= 2 && !(corner(2) && ragged),
                0 => ax <= 1 && az <= 1 && !(corner(1) && ragged),
                1 => ax + az <= 1,
                _ => false,
            },
            TreeShape::Cone => {
                // Rings that widen downwards, every other one drawn in.
                let down = t.trunk + 1 - d.y;
                let r = match down {
                    0 | 1 => 0,
                    _ if d.y < 2 => -1,
                    _ => (1 + (down - 2) / 3 + (down & 1)).min(TREE_REACH),
                };
                r >= 0 && ax + az <= r + r / 2 && ax <= r && az <= r
            }
        };
        leaf.then_some(rule.leaves)
    }

    fn ore(&self, b: IVec3) -> Option<u16> {
        for (i, o) in self.spec.ores.iter().enumerate() {
            if b.y >= o.below_m {
                continue;
            }
            let seed = self.seed ^ 0x0e0e ^ (i as u32 + 1).wrapping_mul(0x9e37_79b9);
            let c = b.div_euclid(IVec3::splat(ORE_CELL));
            let h = cell_hash3(c.x, c.y, c.z, seed);
            if rand01(h) >= o.chance {
                continue;
            }
            // Veins keep inside their cell, so one lookup is enough.
            let r = o.radius.ceil() as i32;
            let room = (ORE_CELL - 2 * r + 1).max(1) as u32;
            let pick = |s: u32| r - 1 + ((h >> s) % room) as i32;
            let at = c * ORE_CELL + IVec3::new(pick(2), pick(9), pick(16));
            let d = (b - at).as_vec3().length();
            if d + rand01(cell_hash3(b.x, b.y, b.z, seed)) * 0.6 <= o.radius {
                return Some(o.material);
            }
        }
        None
    }

    /// The ground's block at or below the top of a column. `step` is how
    /// many blocks wide a voxel is (1 up close): a far voxel shows the
    /// surface if any of its blocks is one.
    fn ground_block(&self, x: i32, y: i32, z: i32, c: Column, step: i32) -> u16 {
        let l = &self.spec.land;
        let near = step == 1;
        let depth = if c.top - y < step { 0 } else { c.top - y };
        if near
            && self.land.in_cave(
                Vec3::new(x as f32, y as f32, z as f32) + 0.5,
                c.h - y as f32 - 0.5,
                BLOCK_LEVEL as LevelIndex,
            )
        {
            // Water does not fall into caves under the sea: those stay rock.
            if c.top >= self.sea() || depth > 5 {
                return 0;
            }
        }
        let b = &l.biomes[c.biome as usize];
        if depth == 0 && c.over != 0 {
            return c.over;
        }
        if (depth as f32) < b.surface_depth_m.max(1.0) {
            if let (Some(above), Some(peak)) = (b.peak_above_m, b.peak)
                && c.h > above
            {
                return peak;
            }
            if let (Some(below), Some(shore)) = (l.shore_below_m, l.shore)
                && c.h < below
            {
                return shore;
            }
            return b.surface;
        }
        if (depth as f32) < b.surface_depth_m.max(1.0) + b.soil_depth_m {
            return b.soil;
        }
        if near && let Some(o) = self.ore(IVec3::new(x, y, z)) {
            return o;
        }
        b.rock
    }

    /// Any block's material; 0 is air.
    fn block(&self, b: IVec3, c: Column, trees: &[Tree], step: i32) -> u16 {
        if b.y < self.spec.floor_m {
            return self.spec.floor;
        }
        // A voxel several blocks high shows a deck or water in any of them.
        for (lo, hi, m) in c.slabs {
            if m != 0 && b.y < hi && b.y + step > lo {
                return m;
            }
        }
        if b.y <= c.top && !(step > 1 && c.water > c.top && b.y + step >= c.water) {
            return self.ground_block(b.x, b.y, b.z, c, step);
        }
        if b.y < c.water {
            return c.liquid;
        }
        if b.y < self.sea() {
            return self.spec.water;
        }
        let mut leaf = 0;
        for t in trees {
            match self.tree_block(t, b) {
                Some(m) if m == self.spec.trees[t.rule as usize].trunk => return m,
                Some(m) => leaf = m,
                None => {}
            }
        }
        leaf
    }

    /// The soil under a top block's surface, when the sides show it.
    fn lip(&self, b: IVec3, c: Column, m: u16) -> Option<u16> {
        let biome = &self.spec.land.biomes[c.biome as usize];
        let whole = self.spec.surface_lip >= BLOCK_VOXELS || b.y != c.top || m == 0 || c.over != 0;
        let shown = Some(m) != self.spec.land.shore && m != biome.soil && b.y >= self.spec.floor_m;
        (!whole && shown).then_some(biome.soil)
    }
}

impl BlocksCtx {
    fn col(&self, b: IVec3) -> Column {
        let x = b.x.div_euclid(self.step) - self.origin[0];
        let z = b.z.div_euclid(self.step) - self.origin[1];
        self.cols[(z * self.side + x) as usize]
    }

    fn brick(&self, v: IVec3) -> usize {
        let m = |a: i32| a.rem_euclid(CHUNK_VOXELS) / 8;
        (m(v.z) * BRICKS + m(v.x)) as usize
    }
}

impl Field for Blocks {
    type Ctx = BlocksCtx;

    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> BlocksCtx {
        let l = level as i32;
        let step = 1 << (l - BLOCK_LEVEL).max(0);
        let side = if l <= BLOCK_LEVEL { BLOCK_VOXELS << l } else { CHUNK_VOXELS };
        let origin = [chunk.0[0] * side, chunk.0[2] * side];
        let mut cols = Vec::with_capacity((side * side) as usize);
        let near = self.places.as_ref().map(|p| p.near(level, chunk)).filter(|n| !n.empty);
        for z in 0..side {
            for x in 0..side {
                let at = |o: i32, i: i32| (o + i) * step + step / 2;
                cols.push(self.column_in(near.as_deref(), at(origin[0], x), at(origin[1], z)));
            }
        }
        // Blocks a brick is wide (at least one).
        let wide = (side / BRICKS).max(1);
        let mut spans = Vec::with_capacity((BRICKS * BRICKS) as usize);
        for bz in 0..BRICKS {
            for bx in 0..BRICKS {
                let (x0, z0) = (bx * side / BRICKS, bz * side / BRICKS);
                let mut s = (i32::MAX, i32::MIN);
                for z in z0..z0 + wide {
                    for x in x0..x0 + wide {
                        let c = &cols[(z * side + x) as usize];
                        s = (s.0.min(c.top), s.1.max(c.high()));
                    }
                }
                spans.push(s);
            }
        }
        // Trees, in every brick column they reach.
        let mut trees = vec![Vec::new(); (BRICKS * BRICKS) as usize];
        let (lo, size) = (IVec3::new(origin[0], 0, origin[1]) * step, side * step);
        let first = |a: i32| (a - TREE_REACH).div_euclid(TREE_CELL);
        let last = |a: i32| (a + size + TREE_REACH).div_euclid(TREE_CELL);
        if !self.spec.trees.is_empty() {
            for cz in first(lo.z)..=last(lo.z) {
                for cx in first(lo.x)..=last(lo.x) {
                    let Some(t) = self.tree_in(cx, cz) else { continue };
                    let brick = |a: i32| (a * BRICKS).div_euclid(size);
                    let (x0, x1) = (brick(t.at.x - TREE_REACH - lo.x), brick(t.at.x + TREE_REACH - lo.x));
                    let (z0, z1) = (brick(t.at.z - TREE_REACH - lo.z), brick(t.at.z + TREE_REACH - lo.z));
                    for bz in z0.max(0)..=z1.min(BRICKS - 1) {
                        for bx in x0.max(0)..=x1.min(BRICKS - 1) {
                            trees[(bz * BRICKS + bx) as usize].push(t);
                        }
                    }
                }
            }
        }
        BlocksCtx {
            step,
            origin,
            side,
            cols,
            spans,
            trees,
            near,
        }
    }

    fn prepare(&self, level: LevelIndex, chunk: ChunkCoord) {
        if let Some(p) = &self.places {
            p.near(level, chunk);
        }
    }

    fn places(&self) -> Option<&Arc<Places>> {
        self.places.as_ref()
    }

    /// Nothing in a context depends on height.
    fn context_key(&self, chunk: ChunkCoord) -> [i32; 3] {
        [chunk.0[0], 0, chunk.0[2]]
    }

    fn classify(&self, ctx: Option<&BlocksCtx>, level: LevelIndex, b: VoxelBox) -> Region {
        let near = match (ctx, &self.places) {
            (Some(c), _) => c.near.clone(),
            (None, Some(p)) => match p.around(level, b) {
                Some(n) => Some(n),
                // Not worked out yet, and this must be quick.
                None => {
                    let (lo, hi) = (block_of(level, b.min), block_of(level, b.min + IVec3::splat(b.size - 1)));
                    let high = self.ground.1.max(self.sea()).saturating_add(TREE_TOP + 160);
                    return if hi.y < self.spec.floor_m.min(self.ground.0 - 400) {
                        Region::Solid(self.spec.floor)
                    } else if lo.y > high {
                        Region::Empty
                    } else {
                        Region::Mixed
                    };
                }
            },
            _ => None,
        };
        let r = self.classify_land(ctx, near.as_deref(), level, b);
        if r != Region::Mixed && near.is_some_and(|n| n.edits.touches_region(level, b, r)) {
            return Region::Mixed;
        }
        r
    }

    fn fill(&self, ctx: &BlocksCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        self.fill_land(ctx, level, min, out);
        if let Some(n) = &ctx.near {
            n.edits.apply(level, min, out);
        }
    }

    fn spawn_point(&self) -> DVec3 {
        if let Some([x, y, z]) = self.places.as_ref().and_then(|p| p.start()) {
            return DVec3::new(x as f64, y as f64 + 1.8, z as f64);
        }
        let dry = self.sea() + 2;
        for i in 0..2000 {
            let r = i / 4 * 3;
            let (x, z) = match i % 4 {
                0 => (r, r / 2),
                1 => (-r / 2, r),
                2 => (-r, -r / 2),
                _ => (r / 2, -r),
            };
            let c = self.column(x, z);
            let level = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .all(|&(dx, dz)| (self.column(x + dx * 2, z + dz * 2).top - c.top).abs() <= 1);
            let (cx, cz) = (x.div_euclid(TREE_CELL), z.div_euclid(TREE_CELL));
            let clear = (-1..=1).all(|dz| (-1..=1).all(|dx| self.tree_in(cx + dx, cz + dz).is_none()));
            if c.top >= dry && level && clear && self.ground_block(x, c.top, z, c, 1) != 0 {
                return DVec3::new(x as f64 + 0.5, c.top as f64 + 1.0 + 1.8, z as f64 + 0.5);
            }
        }
        let c = self.column(0, 0);
        DVec3::new(0.5, c.top.max(self.sea().max(-4000)) as f64 + 2.8, 0.5)
    }

    fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.column(x.floor() as i32, z.floor() as i32).top as f64 + 1.0
    }

    fn biome(&self, x: f64, z: f64) -> Option<String> {
        let c = self.column(x.floor() as i32, z.floor() as i32);
        Some(self.spec.land.biomes[c.biome as usize].name.clone())
    }
}

impl Blocks {
    fn classify_land(&self, ctx: Option<&BlocksCtx>, near: Option<&Near>, level: LevelIndex, b: VoxelBox) -> Region {
        let lo = block_of(level, b.min);
        let hi = block_of(level, b.min + IVec3::splat(b.size - 1));
        if hi.y < self.spec.floor_m {
            return Region::Solid(self.spec.floor);
        }
        let (mut high, mut treed) = (self.ground.1, !self.spec.trees.is_empty());
        let mut low = self.ground.0;
        if let Some(n) = near.filter(|n| !n.empty) {
            low = low.min(n.low.floor() as i32 - 1);
            high = high.max(n.high.ceil() as i32);
        }
        if let Some(c) = ctx
            && b.size < CHUNK_VOXELS
        {
            (low, high, treed) = (i32::MAX, i32::MIN, false);
            let first = c.brick(b.min) as i32;
            for z in 0..b.size / 8 {
                for x in 0..b.size / 8 {
                    let i = (first + z * BRICKS + x) as usize;
                    low = low.min(c.spans[i].0);
                    high = high.max(c.spans[i].1);
                    treed |= !c.trees[i].is_empty();
                }
            }
        }
        if lo.y > high.max(self.sea() - 1).saturating_add(if treed { TREE_TOP } else { 0 }) {
            return Region::Empty;
        }
        if lo.y > high && hi.y < self.sea() {
            return Region::Solid(self.spec.water);
        }
        let Some(c) = ctx else { return Region::Mixed };
        // Up to two levels above the voxel, a brick lies inside one block.
        if b.size == 8 && lo == hi {
            let col = c.col(lo);
            let m = self.block(lo, col, &c.trees[c.brick(b.min)], c.step);
            return match m {
                0 => Region::Empty,
                _ if self.lip(lo, col, m).is_some() => Region::Mixed,
                _ => Region::Solid(m),
            };
        }
        let l = &self.spec.land;
        let soil = l
            .biomes
            .iter()
            .map(|b| b.surface_depth_m.max(1.0) + b.soil_depth_m)
            .fold(0.0, f32::max);
        if level as i32 > BLOCK_LEVEL && lo.y >= self.spec.floor_m && hi.y < low - soil.ceil() as i32 {
            let r = l.biomes[0].rock;
            if l.biomes.iter().all(|b| b.rock == r) {
                return Region::Solid(r);
            }
        }
        Region::Mixed
    }

    fn fill_land(&self, ctx: &BlocksCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let trees = &ctx.trees[ctx.brick(min)];
        // Voxels along a block at this level.
        let per = 1 << (BLOCK_LEVEL - level as i32).max(0);
        let run = per.min(8);
        for z in (0..8).step_by(run as usize) {
            for y in (0..8).step_by(run as usize) {
                for x in (0..8).step_by(run as usize) {
                    let at = min + IVec3::new(x, y, z);
                    let b = block_of(level, at);
                    let col = ctx.col(b);
                    let m = self.block(b, col, trees, ctx.step);
                    let soil = self.lip(b, col, m).filter(|_| per >= 8);
                    for vz in z..z + run {
                        for vx in x..x + run {
                            // The edge of the surface is uneven, as grass is.
                            let from = soil.map(|s| {
                                let deep = self.spec.surface_lip + (cell_hash2(min.x + vx, min.z + vz, self.seed) % 3) as i32 - 1;
                                (s, per - deep.max(0) * per / BLOCK_VOXELS)
                            });
                            for vy in y..y + run {
                                let v = match from {
                                    Some((s, top)) if (min.y + vy).rem_euclid(per) < top => s,
                                    _ => m,
                                };
                                out[cell512(vx as u32, vy as u32, vz as u32) as usize] = v;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkSource, EditList, Source};
    use std::sync::Arc;

    fn world() -> Source<Blocks> {
        let mut s = example();
        s.ores = vec![Ore {
            material: id::BRICK_RED,
            chance: 0.5,
            radius: 1.3,
            below_m: 10,
        }];
        s.check().unwrap();
        Source::new(Blocks::new(s, 7), Arc::new(EditList::default()), "blocks")
    }

    #[test]
    fn spec_round_trips_and_errors_name_the_field() {
        let s = example();
        s.check().unwrap();
        let back: BlocksSpec<u16> = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let mut bad = example();
        bad.trees[0].biomes = vec!["moon".into()];
        assert_eq!(bad.check().unwrap_err().0, "trees[0].biomes");
        let mut bad = example();
        bad.land.layers[0].octaves = 99;
        assert_eq!(bad.check().unwrap_err().0, "land.layers[0].octaves");
    }

    /// Every block is one material, but for the surface's overhang.
    #[test]
    fn blocks_are_whole() {
        let src = world();
        let p = src.spawn_point().floor().as_ivec3();
        let mut brick = [0u16; 512];
        let (mut lips, mut solid) = (0, 0);
        for dy in -12..6 {
            for dz in 0..4 {
                for dx in 0..4 {
                    let b = p + IVec3::new(dx, dy, dz);
                    let mut seen = std::collections::BTreeSet::new();
                    for k in 0..8 {
                        let half = IVec3::new(k & 1, k >> 1 & 1, k >> 2) * 8;
                        src.sample_brick(0, b * BLOCK_VOXELS + half, &mut brick);
                        seen.extend(brick);
                    }
                    assert!(seen.len() <= 2, "{b}: {seen:?}");
                    lips += (seen.len() == 2) as u32;
                    solid += (!seen.contains(&0)) as u32;
                }
            }
        }
        assert_eq!(lips, 16, "one top block per column");
        assert!(solid > 100);
    }

    /// What `classify` promises is what `fill` gives, at every level.
    #[test]
    fn classify_never_lies() {
        let src = world();
        let p = src.spawn_point();
        for level in 0..7i8 {
            let vs = voxel_core::coords::voxel_size(level);
            for i in 0..120 {
                let h = cell_hash2(i, level as i32, 5);
                let r = 40.0 * vs.max(0.25);
                let off = DVec3::new(rand01(h) as f64 - 0.5, rand01(h ^ 77) as f64 - 0.6, rand01(h ^ 999) as f64 - 0.5) * r;
                let min = ((p + off) / (vs * 8.0)).floor().as_ivec3() * 8;
                let chunk = ChunkCoord(min.div_euclid(IVec3::splat(CHUNK_VOXELS)).to_array());
                let ctx = src.field.context(level, chunk);
                let b = VoxelBox { min, size: 8 };
                let mut out = [0u16; 512];
                src.field.fill(&ctx, level, min, &mut out);
                for r in [src.field.classify(None, level, b), src.field.classify(Some(&ctx), level, b)] {
                    match r {
                        Region::Empty => assert!(out.iter().all(|&m| m == 0), "level {level} {min}"),
                        Region::Solid(s) => assert!(out.iter().all(|&m| m == s), "level {level} {min}"),
                        Region::Mixed => {}
                    }
                }
            }
        }
    }

    #[test]
    fn there_are_trees_water_and_ore() {
        let src = world();
        let mut seen = std::collections::BTreeSet::new();
        let mut brick = [0u16; 512];
        for cz in -3..3 {
            for cx in -3..3 {
                for cy in -1..1 {
                    for k in 0..4096 {
                        let o = IVec3::new(k & 15, k >> 4 & 15, k >> 8) * 16 + IVec3::new(cx, cy, cz) * CHUNK_VOXELS;
                        src.sample_brick(4, o, &mut brick);
                        seen.extend(brick);
                    }
                }
            }
        }
        for m in [id::WATER, id::BARK, id::LEAVES, id::GRASS, id::DIRT, id::ROCK, id::BRICK_RED] {
            assert!(seen.contains(&m), "no {m} in {seen:?}");
        }
    }
}
