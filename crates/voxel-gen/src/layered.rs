//! The layered world generator: worlds described by data, not code.
//!
//! A [`LayeredSpec`] stacks height layers (smooth hills, ridged mountains,
//! terraces), mixes biomes chosen by a slow climate map (each biome scales
//! the height and picks its own surface, soil, rock and cliff materials),
//! carves spaghetti caves, and scatters trees and rocks. Everything comes
//! from the seed and the spec, so a client rebuilds exactly the server's
//! world without downloading it.
//!
//! Bit-exact on every machine: only integer hashing and f32 `+ - * /`,
//! `sqrt`, `floor` and `abs`, which IEEE 754 defines exactly. No `sin`,
//! `exp` or `powf` (their results differ between platform math libraries).
//! `chunk_hashes_are_stable` pins chunk hashes so CI on macOS and Linux
//! catches any drift.
//!
//! The spec is generic over how materials are named: the command layer
//! takes names ("rock"), resolves them, and hands this module ids.

use std::sync::Arc;

use glam::{DVec3, IVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::coords::{CHUNK_VOXELS, voxel_size};
use voxel_core::format::cell512;
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::edits::{Edit, EditMode, Placement, Shape};
use crate::noise::{GRAD_BOUND, cell_hash2, noise2, noise3, rand01};
use crate::places::{Models, Near, Places, PlacesSpec, Shaped, Shared};
use crate::{EditList, Field, Region, VoxelBox};

/// How one height layer shapes the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    /// Smooth rolling noise.
    #[default]
    Hills,
    /// Sharp crests and valleys: mountain ranges.
    Ridged,
    /// Flat steps (mesas, rice terraces). Uses `step_m`.
    Terraces,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeightLayer {
    #[serde(default)]
    pub kind: LayerKind,
    /// Size of the largest features, metres (e.g. 2000 for mountain ranges).
    pub wavelength_m: f32,
    /// Height of the largest features, metres.
    pub amplitude_m: f32,
    /// Extra finer copies of the layer, each half the size (1 to 8).
    #[serde(default = "one")]
    pub octaves: u32,
    /// Step height for `terraces`, metres.
    #[serde(default = "four")]
    pub step_m: f32,
}

fn one() -> u32 {
    1
}
fn four() -> f32 {
    4.0
}

/// A region type: how high, and what it is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct Biome<M> {
    pub name: String,
    /// Where it sits on the climate map: temperature and moisture, each
    /// -1 to 1. Each point of the world takes the nearest biomes.
    pub climate: [f32; 2],
    /// Multiplies the height layers (0 = flat plain, 1 = as specified).
    #[serde(default = "onef")]
    pub height_scale: f32,
    /// Added to the height, metres.
    #[serde(default)]
    pub height_offset_m: f32,
    /// Top layer (grass, sand, snow).
    pub surface: M,
    #[serde(default = "quarter")]
    pub surface_depth_m: f32,
    /// Below the surface (dirt).
    pub soil: M,
    #[serde(default = "two")]
    pub soil_depth_m: f32,
    /// Everything deeper, and exposed cliffs unless `cliff` is set.
    pub rock: M,
    /// Material of slopes steeper than `cliff_slope`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cliff: Option<M>,
    /// Rise over run above which ground counts as cliff (1 = 45 degrees).
    #[serde(default = "cliff_slope")]
    pub cliff_slope: f32,
    /// Above this height the surface becomes `peak` (snow caps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_above_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak: Option<M>,
}

fn onef() -> f32 {
    1.0
}
fn quarter() -> f32 {
    0.25
}
fn two() -> f32 {
    2.0
}
fn cliff_slope() -> f32 {
    1.1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Caves {
    /// Typical spacing of tunnels, metres.
    #[serde(default = "cave_wl")]
    pub wavelength_m: f32,
    /// Tunnel thickness, 0.02 (thin) to 0.25 (huge).
    #[serde(default = "cave_r")]
    pub thickness: f32,
    /// No caves closer to the surface than this, metres.
    #[serde(default = "cave_min")]
    pub min_depth_m: f32,
    /// No caves deeper than this below the surface, metres.
    #[serde(default = "cave_max")]
    pub max_depth_m: f32,
}

fn cave_wl() -> f32 {
    40.0
}
fn cave_r() -> f32 {
    0.08
}
fn cave_min() -> f32 {
    4.0
}
fn cave_max() -> f32 {
    60.0
}

/// Something placed many times over the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub enum ScatterShape<M> {
    Tree {
        #[serde(default = "tree_h")]
        trunk_height_m: f32,
        #[serde(default = "tree_r")]
        trunk_radius_m: f32,
        #[serde(default = "crown")]
        crown_radius_m: f32,
        trunk: M,
        leaves: M,
    },
    Rock {
        #[serde(default = "rock_r")]
        radius_m: f32,
        material: M,
    },
    /// Prefabs of the project, each time one of them, turned any of the
    /// four ways: trees, bushes, boulders, ruins (`layered` worlds only).
    Prefab {
        prefabs: Vec<String>,
        /// How deep it sits in the ground.
        #[serde(default)]
        sink_m: f32,
    },
}

fn tree_h() -> f32 {
    6.0
}
fn tree_r() -> f32 {
    0.3
}
fn crown() -> f32 {
    2.6
}
fn rock_r() -> f32 {
    1.2
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct Scatter<M> {
    pub shape: ScatterShape<M>,
    /// How many per hectare (100 x 100 m), at most 2500.
    pub per_hectare: f32,
    /// Only in these biomes (empty: everywhere).
    #[serde(default)]
    pub biomes: Vec<String>,
    /// Not on ground steeper than this (rise over run).
    #[serde(default = "max_slope")]
    pub max_slope: f32,
    /// Sizes vary by up to this share either way (0 to 0.9).
    #[serde(default = "variation")]
    pub size_variation: f32,
}

fn max_slope() -> f32 {
    0.6
}
fn variation() -> f32 {
    0.3
}

/// A whole world, as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct LayeredSpec<M> {
    /// Average ground height, metres.
    #[serde(default)]
    pub base_height_m: f32,
    /// Added together to make the height of the ground.
    pub layers: Vec<HeightLayer>,
    /// At least one.
    pub biomes: Vec<Biome<M>>,
    /// Size of biome regions, metres.
    #[serde(default = "biome_scale")]
    pub biome_size_m: f32,
    /// How far the climate map reaches towards its corners, 0.5 to 4.
    /// The climate is noise that stays near the middle of the map, so at
    /// 1 (the default, as worlds made before this setting) biomes placed
    /// near a corner (hot and dry deserts, cold tundra) may never appear;
    /// 2.5 reaches every part of the map often. Opening the world says
    /// which biomes are rare or missing.
    #[serde(default = "onef", skip_serializing_if = "is_one")]
    pub climate_spread: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caves: Option<Caves>,
    /// Ground below this height gets `shore` on top (beaches, lake beds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shore_below_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shore: Option<M>,
    #[serde(default)]
    pub scatter: Vec<Scatter<M>>,
    /// Villages, roads, rivers and dungeons, put into the land by rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<PlacesSpec<M>>,
    /// The prefabs the rules name.
    #[serde(skip)]
    pub models: Models,
    #[serde(skip)]
    pub shared: Shared,
}

fn biome_scale() -> f32 {
    1500.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

impl<M> LayeredSpec<M> {
    /// Change how materials are named, e.g. names to ids. Stops at the
    /// first error.
    pub fn map_materials<N, E>(self, mut f: impl FnMut(&str, M) -> Result<N, E>) -> Result<LayeredSpec<N>, E> {
        let mut biomes = Vec::new();
        for (i, b) in self.biomes.into_iter().enumerate() {
            let p = format!("biomes[{i}]");
            biomes.push(Biome {
                name: b.name,
                climate: b.climate,
                height_scale: b.height_scale,
                height_offset_m: b.height_offset_m,
                surface: f(&format!("{p}.surface"), b.surface)?,
                surface_depth_m: b.surface_depth_m,
                soil: f(&format!("{p}.soil"), b.soil)?,
                soil_depth_m: b.soil_depth_m,
                rock: f(&format!("{p}.rock"), b.rock)?,
                cliff: b.cliff.map(|m| f(&format!("{p}.cliff"), m)).transpose()?,
                cliff_slope: b.cliff_slope,
                peak_above_m: b.peak_above_m,
                peak: b.peak.map(|m| f(&format!("{p}.peak"), m)).transpose()?,
            });
        }
        let mut scatter = Vec::new();
        for (i, s) in self.scatter.into_iter().enumerate() {
            let p = format!("scatter[{i}].shape");
            let shape = match s.shape {
                ScatterShape::Tree {
                    trunk_height_m,
                    trunk_radius_m,
                    crown_radius_m,
                    trunk,
                    leaves,
                } => ScatterShape::Tree {
                    trunk_height_m,
                    trunk_radius_m,
                    crown_radius_m,
                    trunk: f(&format!("{p}.trunk"), trunk)?,
                    leaves: f(&format!("{p}.leaves"), leaves)?,
                },
                ScatterShape::Rock { radius_m, material } => ScatterShape::Rock {
                    radius_m,
                    material: f(&format!("{p}.material"), material)?,
                },
                ScatterShape::Prefab { prefabs, sink_m } => ScatterShape::Prefab { prefabs, sink_m },
            };
            scatter.push(Scatter {
                shape,
                per_hectare: s.per_hectare,
                biomes: s.biomes,
                max_slope: s.max_slope,
                size_variation: s.size_variation,
            });
        }
        Ok(LayeredSpec {
            base_height_m: self.base_height_m,
            layers: self.layers,
            biomes,
            biome_size_m: self.biome_size_m,
            climate_spread: self.climate_spread,
            caves: self.caves,
            shore_below_m: self.shore_below_m,
            shore: self.shore.map(|m| f("shore", m)).transpose()?,
            scatter,
            places: self
                .places
                .map(|p| p.map_materials(|at, m| f(&format!("places.{at}"), m)))
                .transpose()?,
            models: self.models,
            shared: self.shared,
        })
    }

    /// Every prefab the settings name, with the field that names it.
    pub fn prefabs(&self) -> Vec<(String, &str)> {
        let mut out = Vec::new();
        for (i, s) in self.scatter.iter().enumerate() {
            if let ScatterShape::Prefab { prefabs, .. } = &s.shape {
                out.extend(
                    prefabs
                        .iter()
                        .enumerate()
                        .map(|(k, p)| (format!("scatter[{i}].shape.prefabs[{k}]"), p.as_str())),
                );
            }
        }
        for (at, p) in self.places.iter().flat_map(|p| p.prefabs()) {
            out.push((format!("places.{at}"), p));
        }
        out
    }

    /// Problems that make the spec unusable, as (field, message).
    pub fn check(&self) -> Result<(), (String, String)> {
        let bad = |f: String, m: &str| Err((f, m.to_string()));
        let finite = |v: f32| v.is_finite();
        if !finite(self.base_height_m) || self.base_height_m.abs() > 100_000.0 {
            return bad("base_height_m".into(), "must be a finite height within 100 km");
        }
        if self.layers.len() > 16 {
            return bad("layers".into(), "at most 16 layers");
        }
        for (i, l) in self.layers.iter().enumerate() {
            if !(finite(l.wavelength_m) && (0.5..=100_000.0).contains(&l.wavelength_m)) {
                return bad(format!("layers[{i}].wavelength_m"), "must be between 0.5 and 100000");
            }
            if !(finite(l.amplitude_m) && l.amplitude_m.abs() <= 10_000.0) {
                return bad(format!("layers[{i}].amplitude_m"), "must be within +-10000");
            }
            if !(1..=8).contains(&l.octaves) {
                return bad(format!("layers[{i}].octaves"), "must be 1 to 8");
            }
            if l.kind == LayerKind::Terraces && !(finite(l.step_m) && l.step_m >= 0.1) {
                return bad(format!("layers[{i}].step_m"), "must be at least 0.1");
            }
        }
        if self.biomes.is_empty() || self.biomes.len() > 32 {
            return bad("biomes".into(), "needs 1 to 32 biomes");
        }
        for (i, b) in self.biomes.iter().enumerate() {
            if b.climate.iter().any(|c| !(finite(*c) && (-1.0..=1.0).contains(c))) {
                return bad(format!("biomes[{i}].climate"), "each value must be between -1 and 1");
            }
            for (n, v) in [
                ("height_scale", b.height_scale),
                ("height_offset_m", b.height_offset_m),
                ("surface_depth_m", b.surface_depth_m),
                ("soil_depth_m", b.soil_depth_m),
                ("cliff_slope", b.cliff_slope),
            ] {
                if !finite(v) || v.abs() > 10_000.0 {
                    return bad(format!("biomes[{i}].{n}"), "must be a finite number");
                }
            }
        }
        if !(finite(self.climate_spread) && (0.5..=4.0).contains(&self.climate_spread)) {
            return bad("climate_spread".into(), "must be 0.5 to 4");
        }
        if !(finite(self.biome_size_m) && self.biome_size_m >= 10.0) {
            return bad("biome_size_m".into(), "must be at least 10");
        }
        if let Some(c) = &self.caves {
            if !(finite(c.wavelength_m) && c.wavelength_m >= 2.0) {
                return bad("caves.wavelength_m".into(), "must be at least 2");
            }
            if !(finite(c.thickness) && (0.0..=0.5).contains(&c.thickness)) {
                return bad("caves.thickness".into(), "must be 0 to 0.5");
            }
            if !(finite(c.min_depth_m)
                && finite(c.max_depth_m)
                && c.min_depth_m >= 0.0
                && c.max_depth_m > c.min_depth_m
                && c.max_depth_m <= 2000.0)
            {
                return bad("caves".into(), "needs 0 <= min_depth_m < max_depth_m <= 2000");
            }
        }
        if self.scatter.len() > 16 {
            return bad("scatter".into(), "at most 16 scatter rules");
        }
        for (i, s) in self.scatter.iter().enumerate() {
            if !(finite(s.per_hectare) && (0.0..=2500.0).contains(&s.per_hectare)) {
                return bad(format!("scatter[{i}].per_hectare"), "must be 0 to 2500");
            }
            if !(finite(s.size_variation) && (0.0..=0.9).contains(&s.size_variation)) {
                return bad(format!("scatter[{i}].size_variation"), "must be 0 to 0.9");
            }
            if let ScatterShape::Prefab { prefabs, sink_m } = &s.shape {
                if prefabs.is_empty() || prefabs.len() > 32 {
                    return bad(format!("scatter[{i}].shape.prefabs"), "needs 1 to 32 prefab names");
                }
                if !(finite(*sink_m) && (0.0..=30.0).contains(sink_m)) {
                    return bad(format!("scatter[{i}].shape.sink_m"), "must be 0 to 30");
                }
            }
            let sizes: &[f32] = match &s.shape {
                ScatterShape::Tree {
                    trunk_height_m,
                    trunk_radius_m,
                    crown_radius_m,
                    ..
                } => &[*trunk_height_m, *trunk_radius_m, *crown_radius_m],
                ScatterShape::Rock { radius_m, .. } => &[*radius_m],
                ScatterShape::Prefab { .. } => &[],
            };
            if sizes.iter().any(|v| !(finite(*v) && *v > 0.0 && *v <= 40.0)) {
                return bad(format!("scatter[{i}].shape"), "sizes must be above 0 and at most 40 m");
            }
            for b in &s.biomes {
                if !self.biomes.iter().any(|x| &x.name == b) {
                    return bad(format!("scatter[{i}].biomes"), "names a biome that does not exist");
                }
            }
        }
        if let Some(p) = &self.places {
            let names: Vec<String> = self.biomes.iter().map(|b| b.name.clone()).collect();
            p.check(&names).map_err(|(f, m)| (format!("places.{f}"), m))?;
        }
        Ok(())
    }
}

/// A ready-made spec: mountains, forest, plains, desert and tundra, with
/// caves, trees and boulders. A good starting point to edit.
pub fn example() -> LayeredSpec<u16> {
    let biome = |name: &str, climate, scale, offset, surface, soil, rock| Biome {
        name: name.into(),
        climate,
        height_scale: scale,
        height_offset_m: offset,
        surface,
        surface_depth_m: 0.25,
        soil,
        soil_depth_m: 2.0,
        rock,
        cliff: Some(id::ROCK),
        cliff_slope: 1.1,
        peak_above_m: None,
        peak: None,
    };
    let mut mountains = biome("mountains", [-0.2, 0.0], 1.6, 60.0, id::GRASS, id::DIRT, id::ROCK);
    mountains.peak_above_m = Some(260.0);
    mountains.peak = Some(id::SNOW);
    let mut tundra = biome("tundra", [-0.8, 0.2], 0.5, 10.0, id::SNOW, id::DIRT, id::ROCK);
    tundra.surface_depth_m = 0.6;
    LayeredSpec {
        base_height_m: 20.0,
        layers: vec![
            HeightLayer {
                kind: LayerKind::Hills,
                wavelength_m: 1800.0,
                amplitude_m: 70.0,
                octaves: 3,
                step_m: 4.0,
            },
            HeightLayer {
                kind: LayerKind::Ridged,
                wavelength_m: 1200.0,
                amplitude_m: 140.0,
                octaves: 2,
                step_m: 4.0,
            },
            HeightLayer {
                kind: LayerKind::Hills,
                wavelength_m: 40.0,
                amplitude_m: 2.5,
                octaves: 4,
                step_m: 4.0,
            },
        ],
        biomes: vec![
            biome("plains", [0.3, 0.0], 0.35, 0.0, id::GRASS, id::DIRT, id::ROCK),
            biome("forest", [0.2, 0.7], 0.6, 10.0, id::GRASS, id::DIRT, id::MOSS_ROCK),
            mountains,
            biome("desert", [0.9, -0.8], 0.3, -5.0, id::SAND, id::SAND, id::ROCK),
            tundra,
        ],
        biome_size_m: 1400.0,
        climate_spread: 2.5,
        caves: Some(Caves {
            wavelength_m: 40.0,
            thickness: 0.07,
            min_depth_m: 5.0,
            max_depth_m: 60.0,
        }),
        shore_below_m: Some(-30.0),
        shore: Some(id::SAND),
        scatter: vec![
            Scatter {
                shape: ScatterShape::Tree {
                    trunk_height_m: 7.0,
                    trunk_radius_m: 0.35,
                    crown_radius_m: 2.8,
                    trunk: id::BARK,
                    leaves: id::LEAVES,
                },
                per_hectare: 60.0,
                biomes: vec!["forest".into()],
                max_slope: 0.6,
                size_variation: 0.3,
            },
            Scatter {
                shape: ScatterShape::Tree {
                    trunk_height_m: 5.0,
                    trunk_radius_m: 0.3,
                    crown_radius_m: 2.2,
                    trunk: id::BARK,
                    leaves: id::LEAVES_DARK,
                },
                per_hectare: 4.0,
                biomes: vec!["plains".into(), "mountains".into()],
                max_slope: 0.5,
                size_variation: 0.3,
            },
            Scatter {
                shape: ScatterShape::Rock {
                    radius_m: 1.0,
                    material: id::ROCK,
                },
                per_hectare: 3.0,
                biomes: vec![],
                max_slope: 1.0,
                size_variation: 0.5,
            },
        ],
        places: None,
        models: Models::default(),
        shared: Shared::default(),
    }
}

impl LayeredSpec<u16> {
    /// The places of a world with this land, set up once for each seed.
    pub(crate) fn make_places(&self, seed: u32, whole: bool, sea: Option<f32>) -> Option<Arc<Places>> {
        let rules = self.places.as_ref()?;
        Some(self.shared.get(seed, || {
            let mut land = self.clone();
            land.places = None;
            land.scatter.clear();
            land.shared = Shared::default();
            let land = Layered::with_places(land, seed, None);
            Places::new(rules.clone(), self.models.clone(), land, seed, whole, sea)
        }))
    }
}

// ---------------------------------------------------------------------------
// Evaluation

/// One placed scatter object.
#[derive(Clone, Copy, Debug)]
struct Feature {
    rule: u16,
    pos: Vec3,
    scale: f32,
}

pub struct Layered {
    spec: LayeredSpec<u16>,
    seed: u32,
    /// Bound on |grad height| (metres per metre), for classification.
    lipschitz: f32,
    /// Bound on |height - base|.
    max_dev: f32,
    /// Largest scatter object reach (horizontal, vertical), metres.
    reach: (f32, f32),
    /// Scatter cell size per rule, metres.
    cells: Vec<f32>,
    /// Biome indices each scatter rule may use (empty: all).
    rule_biomes: Vec<Vec<usize>>,
    /// Height bounds asked for without a chunk context (world queries).
    bounds: crate::BoundsCache,
    places: Option<Arc<Places>>,
}

/// Ground under one column.
#[derive(Clone, Copy, Debug)]
struct Column {
    h: f32,
    biome: u8,
}

pub struct LayeredCtx {
    origin: IVec3,
    heights: Vec<f32>,
    slopes: Vec<f32>,
    biomes: Vec<u8>,
    hmin: f32,
    hmax: f32,
    features: Vec<Feature>,
    /// Only where places shape the land.
    shaped: Option<Box<ShapedCtx>>,
    /// Buildings, dungeons and scattered prefabs.
    edits: EditList,
}

/// Columns that places changed.
struct ShapedCtx {
    columns: Vec<Shaped>,
    /// Highest thing over each 8 x 8 columns.
    high: Vec<f32>,
}

/// Bricks along a chunk.
const BRICKS: usize = CHUNK_VOXELS as usize / 8;

impl LayeredCtx {
    fn idx(&self, x: i32, z: i32) -> usize {
        (z - self.origin.z) as usize * CHUNK_VOXELS as usize + (x - self.origin.x) as usize
    }

    fn range(&self, x0: i32, z0: i32, size: i32) -> (f32, f32) {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for z in z0..z0 + size {
            for x in x0..x0 + size {
                let h = self.heights[self.idx(x, z)];
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        if let Some(s) = &self.shaped {
            let at = |v: i32, o: i32| (v - o) as usize / 8;
            for z in at(z0, self.origin.z)..=at(z0 + size - 1, self.origin.z) {
                for x in at(x0, self.origin.x)..=at(x0 + size - 1, self.origin.x) {
                    hi = hi.max(s.high[z * BRICKS + x]);
                }
            }
        }
        (lo, hi)
    }
}

const CLIMATE_SEED: u32 = 0x00c1_1a7e;

fn layer_value(l: &HeightLayer, x: f32, z: f32, seed: u32, cut: f32) -> f32 {
    let mut total = 0.0;
    let mut wl = l.wavelength_m;
    let mut amp = l.amplitude_m;
    for o in 0..l.octaves {
        if wl < cut {
            break;
        }
        let n = noise2(x / wl, z / wl, seed.wrapping_add(o * 1013));
        total += match l.kind {
            LayerKind::Hills | LayerKind::Terraces => amp * n,
            LayerKind::Ridged => {
                let r = (1.0 - n.abs() * 1.4).max(0.0);
                amp * (r * r - 0.35)
            }
        };
        wl *= 0.5;
        amp *= 0.5;
    }
    if l.kind == LayerKind::Terraces {
        // Mostly flat steps with a short ramp at each edge.
        let s = total / l.step_m;
        let f = s.floor();
        let t = ((s - f - 0.8) / 0.2).clamp(0.0, 1.0);
        total = (f + t * t * (3.0 - 2.0 * t)) * l.step_m;
    }
    total
}

impl Layered {
    /// `spec` must have passed [`LayeredSpec::check`] and hold the models
    /// of every prefab it names.
    pub fn new(spec: LayeredSpec<u16>, seed: u32) -> Self {
        let places = spec.make_places(seed, false, None);
        Self::with_places(spec, seed, places)
    }

    fn with_places(spec: LayeredSpec<u16>, seed: u32, places: Option<Arc<Places>>) -> Self {
        let max_scale = spec.biomes.iter().map(|b| b.height_scale.abs()).fold(0.0, f32::max);
        let offsets = spec.biomes.iter().map(|b| b.height_offset_m);
        let (omin, omax) = offsets.fold((f32::MAX, f32::MIN), |(a, b), o| (a.min(o), b.max(o)));
        let scales = spec.biomes.iter().map(|b| b.height_scale);
        let (smin, smax) = scales.fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s), b.max(s)));
        let mut sum_amp = 0.0f32;
        let mut l_layers = 0.0f32;
        for l in &spec.layers {
            let mut wl = l.wavelength_m;
            let mut amp = l.amplitude_m.abs();
            for _ in 0..l.octaves {
                let k = if l.kind == LayerKind::Ridged { 2.8 } else { 1.0 };
                sum_amp += amp;
                l_layers += amp * GRAD_BOUND * k / wl;
                wl *= 0.5;
                amp *= 0.5;
            }
            if l.kind == LayerKind::Terraces {
                // Ramps are 5x steeper than the slope they replace.
                l_layers *= 5.0;
            }
        }
        // Biome weights change over about a quarter of a biome region.
        let weight_grad = GRAD_BOUND * 8.0 * spec.climate_spread / spec.biome_size_m;
        let lipschitz = max_scale * l_layers + ((omax - omin) + (smax - smin) * sum_amp) * weight_grad;
        let max_dev = max_scale * sum_amp + omin.abs().max(omax.abs());
        let mut reach = (0.0f32, 0.0f32);
        let mut cells = Vec::new();
        let mut rule_biomes = Vec::new();
        for s in &spec.scatter {
            let grow = 1.0 + s.size_variation;
            let (rh, rv) = match &s.shape {
                ScatterShape::Tree {
                    trunk_height_m,
                    crown_radius_m,
                    ..
                } => (*crown_radius_m * grow, (*trunk_height_m + *crown_radius_m) * grow),
                ScatterShape::Rock { radius_m, .. } => (*radius_m * grow, *radius_m * grow),
                ScatterShape::Prefab { prefabs, .. } => {
                    let size = |p: &String| spec.models.0[p].size().as_vec3() * voxel_size(0) as f32;
                    let sizes = prefabs.iter().map(size).fold(Vec3::ZERO, Vec3::max);
                    (sizes.x.max(sizes.z) * 0.71, sizes.y)
                }
            };
            reach = (reach.0.max(rh), reach.1.max(rv));
            cells.push(if s.per_hectare > 0.0 {
                (10_000.0 / s.per_hectare).sqrt()
            } else {
                0.0
            });
            rule_biomes.push(
                s.biomes
                    .iter()
                    .filter_map(|n| spec.biomes.iter().position(|b| &b.name == n))
                    .collect(),
            );
        }
        Self {
            spec,
            seed,
            lipschitz,
            max_dev,
            reach,
            cells,
            rule_biomes,
            bounds: Default::default(),
            places,
        }
    }

    /// The stamp of a scattered prefab.
    fn stamp(&self, f: &Feature) -> Option<Edit> {
        let ScatterShape::Prefab { prefabs, sink_m } = &self.spec.scatter[f.rule as usize].shape else {
            return None;
        };
        let h = cell_hash2((f.pos.x * 16.0) as i32, (f.pos.z * 16.0) as i32, self.seed ^ 0x57a9);
        let model = self.spec.models.0[&prefabs[(rand01(h) * prefabs.len() as f32) as usize % prefabs.len()]].clone();
        let mut at = Placement {
            origin: IVec3::ZERO,
            turns: (h & 3) as u8,
            mirror: false,
        };
        let size = at.placed_size(model.size());
        let base = f.pos - Vec3::Y * *sink_m;
        at.origin = (base / voxel_size(0) as f32).floor().as_ivec3() - IVec3::new(size.x / 2, 0, size.z / 2);
        Some(Edit {
            shape: Shape::Model { model, at },
            mode: EditMode::Stamp { carve_air: false },
            material: 0,
        })
    }

    pub fn spec(&self) -> &LayeredSpec<u16> {
        &self.spec
    }

    /// Biome weights at a point: the nearest biomes on the climate map.
    fn climate(&self, x: f32, z: f32) -> (f32, f32) {
        let s = self.spec.biome_size_m;
        let k = 1.6 * self.spec.climate_spread;
        let t = noise2(x / s, z / s, self.seed ^ CLIMATE_SEED) * k;
        let m = noise2(x / s + 31.7, z / s - 12.3, self.seed ^ CLIMATE_SEED ^ 0x5a5a) * k;
        (t.clamp(-1.0, 1.0), m.clamp(-1.0, 1.0))
    }

    /// The ground with its places.
    fn shaped(&self, x: f32, z: f32) -> (Column, Shaped) {
        let mut c = self.column(x, z, 0);
        let places = self.places.as_ref().expect("asked only with places");
        let s = places.column([x, z], c.h);
        c.h = s.h;
        (c, s)
    }

    /// The natural ground.
    fn column(&self, x: f32, z: f32, level: LevelIndex) -> Column {
        let cut = 2.0 * voxel_size(level) as f32;
        let mut sum = 0.0;
        for (i, l) in self.spec.layers.iter().enumerate() {
            sum += layer_value(l, x, z, self.seed.wrapping_add(i as u32 * 7919), cut);
        }
        let (t, m) = self.climate(x, z);
        // Inverse-distance weights over the climate map, sharpened so
        // regions are mostly one biome with soft borders.
        let mut wsum = 0.0;
        let mut scale = 0.0;
        let mut offset = 0.0;
        let mut best = (0usize, f32::MAX);
        for (i, b) in self.spec.biomes.iter().enumerate() {
            let dt = t - b.climate[0];
            let dm = m - b.climate[1];
            let d2 = dt * dt + dm * dm;
            let w = 1.0 / (d2 * d2 + 0.01);
            wsum += w;
            scale += w * b.height_scale;
            offset += w * b.height_offset_m;
            // Material borders dither a little so they are not ruler-straight.
            let jitter = noise2(x / 9.0, z / 9.0, self.seed ^ 0xb10e ^ i as u32) * 0.02;
            if d2 + jitter < best.1 {
                best = (i, d2 + jitter);
            }
        }
        Column {
            h: self.spec.base_height_m + (scale * sum + offset) / wsum,
            biome: best.0 as u8,
        }
    }

    /// The biome whose climate is nearest at a point (borders without
    /// their dither).
    fn nearest_biome(&self, x: f32, z: f32) -> usize {
        let (t, m) = self.climate(x, z);
        let mut best = (0usize, f32::MAX);
        for (i, b) in self.spec.biomes.iter().enumerate() {
            let d2 = (t - b.climate[0]).powi(2) + (m - b.climate[1]).powi(2);
            if d2 < best.1 {
                best = (i, d2);
            }
        }
        best.0
    }

    /// Share of the land each biome covers (in spec order) within
    /// `radius_m` of the centre, sampled on a 128 x 128 grid.
    pub fn biome_coverage(&self, radius_m: f32) -> Vec<f32> {
        const N: usize = 128;
        let mut count = vec![0usize; self.spec.biomes.len()];
        for iz in 0..N {
            for ix in 0..N {
                let x = ((ix as f32 + 0.5) / N as f32 * 2.0 - 1.0) * radius_m;
                let z = ((iz as f32 + 0.5) / N as f32 * 2.0 - 1.0) * radius_m;
                count[self.nearest_biome(x, z)] += 1;
            }
        }
        count.into_iter().map(|c| c as f32 / (N * N) as f32).collect()
    }

    /// Name of the biome at a point.
    pub fn biome_at(&self, x: f32, z: f32) -> &str {
        let (_, b) = self.ground(x, z, 0);
        &self.spec.biomes[b as usize].name
    }

    /// Height of the ground and its biome (index) at a point.
    pub(crate) fn ground(&self, x: f32, z: f32, level: LevelIndex) -> (f32, u8) {
        let c = self.column(x, z, level);
        (c.h, c.biome)
    }

    /// Heights the ground never leaves.
    pub(crate) fn height_limits(&self) -> (f32, f32) {
        (self.spec.base_height_m - self.max_dev, self.spec.base_height_m + self.max_dev)
    }

    /// Height of the ground, places included (a river's bed, not its
    /// surface).
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        match self.places {
            Some(_) => self.shaped(x, z).0.h,
            None => self.column(x, z, 0).h,
        }
    }

    fn height_bounds(&self, x0: f32, z0: f32, size: f32, level: LevelIndex) -> (f32, f32) {
        let n = 8;
        let s = size / n as f32;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for j in 0..=n {
            for i in 0..=n {
                let h = self.column(x0 + i as f32 * s, z0 + j as f32 * s, level).h;
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        let margin = (self.lipschitz * s * 0.71 + 0.25).min(self.max_dev * 2.0 + 1.0);
        (lo - margin, hi + margin)
    }

    /// Scatter objects whose reach overlaps the x-z box.
    fn features_in(&self, lo: (f32, f32), hi: (f32, f32)) -> Vec<Feature> {
        let mut out = Vec::new();
        let r = self.reach.0;
        for (ri, rule) in self.spec.scatter.iter().enumerate() {
            let cell = self.cells[ri];
            if cell <= 0.0 {
                continue;
            }
            let cx0 = ((lo.0 - r) / cell).floor() as i32;
            let cz0 = ((lo.1 - r) / cell).floor() as i32;
            let cx1 = ((hi.0 + r) / cell).floor() as i32;
            let cz1 = ((hi.1 + r) / cell).floor() as i32;
            if (cx1 - cx0 + 1) as i64 * (cz1 - cz0 + 1) as i64 > 4096 {
                continue; // far levels: too many to matter, and too small to see
            }
            let seed = self.seed ^ 0x5ca7 ^ (ri as u32).wrapping_mul(0x9e37_79b9);
            for cz in cz0..=cz1 {
                for cx in cx0..=cx1 {
                    let h = cell_hash2(cx, cz, seed);
                    let x = (cx as f32 + 0.15 + 0.7 * rand01(h)) * cell;
                    let z = (cz as f32 + 0.15 + 0.7 * rand01(h ^ 0x1234_5678)) * cell;
                    let mut c = self.column(x, z, 0);
                    let allowed = &self.rule_biomes[ri];
                    if !allowed.is_empty() && !allowed.contains(&(c.biome as usize)) {
                        continue;
                    }
                    if self.places.is_some() {
                        let s = self.shaped(x, z);
                        if s.1.clear {
                            continue;
                        }
                        c = s.0;
                    }
                    let e = 0.5;
                    let dx = self.height_at(x + e, z) - c.h;
                    let dz = self.height_at(x, z + e) - c.h;
                    if (dx * dx + dz * dz).sqrt() / e > rule.max_slope {
                        continue;
                    }
                    let v = rand01(h ^ 0x0bad_cafe) * 2.0 - 1.0;
                    out.push(Feature {
                        rule: ri as u16,
                        pos: Vec3::new(x, c.h, z),
                        scale: 1.0 + v * rule.size_variation,
                    });
                }
            }
        }
        out
    }

    /// Material of a scatter object at `p`, if inside one (quarter-voxel rule).
    fn feature_at(&self, features: &[Feature], p: Vec3, dil: f32) -> Option<u16> {
        let mut hit = None;
        for f in features {
            let d = p - f.pos;
            match &self.spec.scatter[f.rule as usize].shape {
                ScatterShape::Tree {
                    trunk_height_m,
                    trunk_radius_m,
                    crown_radius_m,
                    trunk,
                    leaves,
                } => {
                    let th = trunk_height_m * f.scale;
                    let cr = crown_radius_m * f.scale;
                    let crown = d - Vec3::new(0.0, th, 0.0);
                    // Slightly squashed crown with a noisy edge.
                    let q = Vec3::new(crown.x, crown.y * 1.25, crown.z);
                    let wobble = noise3(p.x / 1.3, p.y / 1.3, p.z / 1.3, self.seed ^ 0x1eaf) * 0.35 * cr;
                    if q.length() - cr - wobble <= dil {
                        hit = Some(*leaves);
                        continue;
                    }
                    let r = trunk_radius_m * f.scale;
                    let horiz = (d.x * d.x + d.z * d.z).sqrt();
                    if horiz - r <= dil && d.y >= -2.0 && d.y <= th {
                        return Some(*trunk);
                    }
                }
                ScatterShape::Rock { radius_m, material } => {
                    let r = radius_m * f.scale;
                    let q = Vec3::new(d.x, d.y * 1.6, d.z);
                    let bump = noise3(p.x / 0.9, p.y / 0.9, p.z / 0.9, self.seed ^ 0x70c4) * 0.25 * r;
                    if q.length() - r - bump <= dil {
                        return Some(*material);
                    }
                }
                // Stamped, see `context`.
                ScatterShape::Prefab { .. } => {}
            }
        }
        hit
    }

    fn ground_material(&self, b: &Biome<u16>, h: f32, depth: f32, slope: f32, vs: f32) -> u16 {
        let surface = b.surface_depth_m.max(vs * 0.6);
        if slope > b.cliff_slope
            && let Some(c) = b.cliff
        {
            return if depth < b.soil_depth_m { c } else { b.rock };
        }
        if depth < surface {
            if let (Some(above), Some(peak)) = (b.peak_above_m, b.peak)
                && h > above
            {
                return peak;
            }
            if let (Some(below), Some(shore)) = (self.spec.shore_below_m, self.spec.shore)
                && h < below
            {
                return shore;
            }
            return b.surface;
        }
        if depth < surface + b.soil_depth_m { b.soil } else { b.rock }
    }

    pub(crate) fn in_cave(&self, p: Vec3, depth: f32, level: LevelIndex) -> bool {
        let Some(c) = &self.spec.caves else { return false };
        if depth < c.min_depth_m || depth > c.max_depth_m || (voxel_size(level) as f32) * 4.0 > c.wavelength_m * c.thickness * 2.0 {
            return false;
        }
        let w = c.wavelength_m;
        let a = noise3(p.x / w, p.y / (w * 0.6), p.z / w, self.seed ^ 0xca7e);
        let b = noise3(p.x / w + 17.1, p.y / (w * 0.6) - 3.3, p.z / w + 9.7, self.seed ^ 0xca7f);
        // Fade tunnels out near the depth limits.
        let edge = ((depth - c.min_depth_m) / 3.0).min((c.max_depth_m - depth) / 3.0).clamp(0.0, 1.0);
        let t = c.thickness * edge;
        a.abs() < t && b.abs() < t
    }
}

impl Field for Layered {
    type Ctx = LayeredCtx;

    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> LayeredCtx {
        let vs = voxel_size(level) as f32;
        let n = CHUNK_VOXELS as usize;
        let origin = chunk.as_ivec3() * CHUNK_VOXELS;
        let m = n + 1;
        let mut cols = Vec::with_capacity(m * m);
        let near = self.places.as_ref().map(|p| (p, p.near(level, chunk)));
        let near = near.filter(|(_, n)| !n.empty);
        let mut shaped = near.as_ref().map(|_| ShapedCtx {
            columns: Vec::with_capacity(n * n),
            high: vec![f32::MIN; BRICKS * BRICKS],
        });
        for z in 0..m {
            for x in 0..m {
                let wx = (origin.x + x as i32) as f32 * vs + 0.5 * vs;
                let wz = (origin.z + z as i32) as f32 * vs + 0.5 * vs;
                let mut c = self.column(wx, wz, level);
                if let (Some((places, near)), Some(s)) = (&near, &mut shaped) {
                    let col = places.shape(near, [wx, wz], c.h);
                    c.h = col.h;
                    if x < n && z < n {
                        let high = &mut s.high[z / 8 * BRICKS + x / 8];
                        *high = high.max(col.high());
                        s.columns.push(col);
                    }
                }
                cols.push(c);
            }
        }
        let mut heights = vec![0f32; n * n];
        let mut slopes = vec![0f32; n * n];
        let mut biomes = vec![0u8; n * n];
        let (mut hmin, mut hmax) = (f32::MAX, f32::MIN);
        for z in 0..n {
            for x in 0..n {
                let c = cols[z * m + x];
                let dx = cols[z * m + x + 1].h - c.h;
                let dz = cols[(z + 1) * m + x].h - c.h;
                heights[z * n + x] = c.h;
                slopes[z * n + x] = (dx * dx + dz * dz).sqrt() / vs;
                biomes[z * n + x] = c.biome;
                hmin = hmin.min(c.h);
                hmax = hmax.max(c.h);
            }
        }
        let size = CHUNK_VOXELS as f32 * vs;
        let lo = (origin.x as f32 * vs, origin.z as f32 * vs);
        if let Some(s) = &shaped {
            hmax = s.high.iter().fold(hmax, |m, h| m.max(*h));
        }
        // Objects smaller than about two voxels are not drawn at this level.
        let mut features = if self.reach.0 * 2.0 >= vs * 2.0 {
            self.features_in(lo, (lo.0 + size, lo.1 + size))
        } else {
            Vec::new()
        };
        let edits = near.map_or_else(EditList::default, |(_, n)| n.edits.copy());
        let stamps: Vec<Edit> = features.iter().filter_map(|f| self.stamp(f)).collect();
        if !stamps.is_empty() {
            edits.extend(stamps);
            features.retain(|f| !matches!(self.spec.scatter[f.rule as usize].shape, ScatterShape::Prefab { .. }));
        }
        LayeredCtx {
            origin,
            heights,
            slopes,
            biomes,
            hmin,
            hmax,
            features,
            shaped: shaped.map(Box::new),
            edits,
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

    /// Heights, biomes and scatter are the same for every chunk of a
    /// column.
    fn context_key(&self, chunk: ChunkCoord) -> [i32; 3] {
        [chunk.0[0], 0, chunk.0[2]]
    }

    fn classify(&self, ctx: Option<&LayeredCtx>, level: LevelIndex, b: VoxelBox) -> Region {
        let near = match (ctx, &self.places) {
            (None, Some(p)) => match p.around(level, b) {
                Some(n) => Some(n),
                // Not worked out yet, and this must be quick: only what
                // lies far over all land or under all dungeons is certain.
                None => return self.classify_far(level, b),
            },
            _ => None,
        };
        let r = self.classify_land(ctx, near.as_deref(), level, b);
        let edits = ctx.map(|c| &c.edits).or(near.as_deref().map(|n| &n.edits));
        if r != Region::Mixed && edits.is_some_and(|e| e.touches_region(level, b, r)) {
            return Region::Mixed;
        }
        r
    }

    fn fill(&self, ctx: &LayeredCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        self.fill_land(ctx, level, min, out);
        ctx.edits.apply(level, min, out);
    }

    fn spawn_point(&self) -> DVec3 {
        if let Some([x, y, z]) = self.places.as_ref().and_then(|p| p.start()) {
            return DVec3::new(x as f64, y as f64 + 1.8, z as f64);
        }
        // The first dry, gentle spot along a spiral from the origin.
        let mut best = None;
        for i in 0..400 {
            let r = i as f32 * 6.0;
            let (x, z) = spiral(i, r);
            let h = self.height_at(x, z);
            let dx = self.height_at(x + 1.0, z) - h;
            let dz = self.height_at(x, z + 1.0) - h;
            let flat = (dx * dx + dz * dz).sqrt() < 0.35;
            let dry = self.spec.shore_below_m.is_none_or(|s| h > s + 2.0);
            let free = self.places.is_none() || !self.shaped(x, z).1.clear;
            if flat && dry && free {
                best = Some(DVec3::new(x as f64, h as f64 + 1.8, z as f64));
                break;
            }
        }
        best.unwrap_or_else(|| DVec3::new(0.0, self.height_at(0.0, 0.0) as f64 + 1.8, 0.0))
    }

    fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.height_at(x as f32, z as f32) as f64
    }

    fn biome(&self, x: f64, z: f64) -> Option<String> {
        Some(self.biome_at(x as f32, z as f32).to_string())
    }
}

impl Layered {
    fn classify_far(&self, level: LevelIndex, b: VoxelBox) -> Region {
        let vs = voxel_size(level) as f32;
        let (y0, y1) = (b.min.y as f32 * vs, (b.min.y + b.size) as f32 * vs);
        let (lo, hi) = self.height_limits();
        // Prefabs are at most 64 m high, bridges and dungeons less far
        // from the land than this.
        if y0 > hi + 160.0 + 2.0 * vs {
            return Region::Empty;
        }
        let rock = self.spec.biomes[0].rock;
        let deep = self
            .spec
            .biomes
            .iter()
            .map(|b| b.surface_depth_m + b.soil_depth_m)
            .fold(0.0, f32::max);
        let caves = self.spec.caves.as_ref().map_or(0.0, |c| c.max_depth_m);
        if y1 < lo - 400.0 - deep.max(caves) - 2.0 * vs && self.spec.biomes.iter().all(|b| b.rock == rock) {
            return Region::Solid(rock);
        }
        Region::Mixed
    }

    fn classify_land(&self, ctx: Option<&LayeredCtx>, near: Option<&Near>, level: LevelIndex, b: VoxelBox) -> Region {
        let vs = voxel_size(level) as f32;
        let y0 = b.min.y as f32 * vs;
        let y1 = (b.min.y + b.size) as f32 * vs;
        let (lo, hi) = match ctx {
            Some(c) if b.size < CHUNK_VOXELS => c.range(b.min.x, b.min.z, b.size),
            Some(c) => (c.hmin, c.hmax),
            None => self.bounds.get(level, b, || {
                self.height_bounds(b.min.x as f32 * vs, b.min.z as f32 * vs, b.size as f32 * vs, level)
            }),
        };
        // Places bring the ground no lower and no higher than they want it.
        let (lo, hi) = match near.filter(|n| !n.empty) {
            Some(n) => (lo.min(n.low), hi.max(n.high)),
            None => (lo, hi),
        };
        let above = if self.spec.scatter.is_empty() { 0.0 } else { self.reach.1 + 2.0 };
        if y0 > hi + above + 0.25 * vs + vs {
            return Region::Empty;
        }
        let cave_floor = self.spec.caves.as_ref().map_or(0.0, |c| c.max_depth_m);
        let deepest_layers = self
            .spec
            .biomes
            .iter()
            .map(|b| b.surface_depth_m + b.soil_depth_m)
            .fold(0.0, f32::max);
        if y1 < lo - cave_floor.max(deepest_layers) - 2.0 * vs - 1.0 {
            // Deep rock: one material only if every biome agrees.
            let r = self.spec.biomes[0].rock;
            if self.spec.biomes.iter().all(|b| b.rock == r) {
                return Region::Solid(r);
            }
        }
        Region::Mixed
    }

    fn fill_land(&self, ctx: &LayeredCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let vs = voxel_size(level) as f32;
        let dil = 0.25 * vs;
        let feats: Vec<Feature> = {
            let lo = Vec3::new(min.x as f32, min.y as f32, min.z as f32) * vs;
            let hi = lo + Vec3::splat(8.0 * vs);
            let (rh, rv) = self.reach;
            ctx.features
                .iter()
                .copied()
                .filter(|f| {
                    f.pos.x + rh >= lo.x
                        && f.pos.x - rh <= hi.x
                        && f.pos.z + rh >= lo.z
                        && f.pos.z - rh <= hi.z
                        && f.pos.y + rv >= lo.y
                        && f.pos.y - 3.0 <= hi.y
                })
                .collect()
        };
        for z in 0..8 {
            for x in 0..8 {
                let i = ctx.idx(min.x + x, min.z + z);
                let (h, slope, bi) = (ctx.heights[i], ctx.slopes[i], ctx.biomes[i]);
                let place = ctx.shaped.as_ref().map(|s| &s.columns[i]);
                let biome = &self.spec.biomes[bi as usize];
                let wx = (min.x + x) as f32 * vs + 0.5 * vs;
                let wz = (min.z + z) as f32 * vs + 0.5 * vs;
                for y in 0..8 {
                    let wy = (min.y + y) as f32 * vs + 0.5 * vs;
                    let p = Vec3::new(wx, wy, wz);
                    let depth = h - wy;
                    let mut m = if wy - h <= dil {
                        if self.in_cave(p, depth, level) {
                            0
                        } else {
                            self.ground_material(biome, h, depth, slope, vs)
                        }
                    } else {
                        0
                    };
                    if let Some(c) = place {
                        m = placed_voxel(c, m, wy, vs);
                    }
                    if !feats.is_empty()
                        && depth < 2.5
                        && let Some(f) = self.feature_at(&feats, p, dil)
                    {
                        m = f;
                    }
                    out[cell512(x as u32, y as u32, z as u32) as usize] = m;
                }
            }
        }
    }
}

/// What places make of a voxel whose middle is at height `y`: `m` is what
/// the ground alone puts there.
fn placed_voxel(c: &Shaped, mut m: u16, y: f32, vs: f32) -> u16 {
    if m != 0 && c.top != 0 && c.h - y < (vs * 0.6).max(0.3) {
        m = c.top;
    }
    if c.water > c.h {
        // Far away a voxel is thicker than the water is deep: it shows
        // the water.
        let far = vs >= 0.5 && y + 0.75 * vs > c.water;
        if y - c.water <= 0.25 * vs && (m == 0 || far) {
            m = c.liquid;
        }
    }
    for s in c.slabs.iter().filter(|s| s.material != 0) {
        // Thin layers stay whole when voxels are large.
        let more = (0.25 * vs).max((vs - (s.hi - s.lo)) * 0.5).min(0.5 * vs);
        if y > s.lo - more && y <= s.hi + more {
            m = s.material;
        }
    }
    m
}

/// Point `i` of a square spiral `r` metres out (no trig: deterministic).
fn spiral(i: i32, r: f32) -> (f32, f32) {
    match i % 4 {
        0 => (r, 0.0),
        1 => (0.0, r),
        2 => (-r, 0.0),
        _ => (0.0, -r),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditList, Source};
    use std::sync::Arc;

    #[test]
    fn every_example_biome_appears() {
        for seed in [1u32, 7, 42] {
            let spec = example();
            let l = Layered::new(spec.clone(), seed);
            for (b, c) in spec.biomes.iter().zip(l.biome_coverage(6.0 * spec.biome_size_m)) {
                assert!(c > 0.05, "seed {seed}: {} covers {:.1}%", b.name, c * 100.0);
            }
            // The old climate (spread 1) almost never makes desert.
            let mut old = spec.clone();
            old.climate_spread = 1.0;
            let c = Layered::new(old, seed).biome_coverage(6.0 * spec.biome_size_m);
            assert!(c[3] < 0.02, "{c:?}");
            // Biome names at points agree with the coverage.
            let names: std::collections::BTreeSet<&str> = (0..200)
                .map(|i| l.biome_at(i as f32 * 97.0 - 9000.0, i as f32 * 61.0 - 6000.0))
                .collect();
            assert!(names.len() >= 3, "{names:?}");
        }
    }

    fn fnv(data: &[u16]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for v in data {
            for b in v.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    fn brick_hash(src: &Source<Layered>, level: LevelIndex, min: IVec3) -> u64 {
        use crate::ChunkSource;
        let mut out = [0u16; 512];
        src.sample_brick(level, min, &mut out);
        fnv(&out)
    }

    #[test]
    fn example_spec_is_valid_and_roundtrips() {
        let s = example();
        s.check().unwrap();
        let json = serde_json::to_string(&s).unwrap();
        let back: LayeredSpec<u16> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn ground_is_where_height_says() {
        let g = Layered::new(example(), 7);
        let src = Source::new(g, Arc::new(EditList::default()), "layered");
        use crate::ChunkSource;
        for (x, z) in [(3.0f64, 5.0f64), (812.0, -95.0), (-2000.0, 1500.0)] {
            let h = src.ground_height(x, z);
            let vs = voxel_size(0);
            let below = (DVec3::new(x, h - 0.4, z) / vs).floor().as_ivec3();
            let above = (DVec3::new(x, h + 30.0, z) / vs).floor().as_ivec3();
            let mut b = [0u16; 512];
            let bmin = below.div_euclid(IVec3::splat(8)) * 8;
            src.sample_brick(0, bmin, &mut b);
            let l = below - bmin;
            assert_ne!(b[cell512(l.x as u32, l.y as u32, l.z as u32) as usize], 0, "solid under ({x},{z})");
            let amin = above.div_euclid(IVec3::splat(8)) * 8;
            src.sample_brick(0, amin, &mut b);
            let l = above - amin;
            // 30 m up can be a tree crown, but never rock.
            let m = b[cell512(l.x as u32, l.y as u32, l.z as u32) as usize];
            assert!(
                m == 0 || m == id::LEAVES || m == id::LEAVES_DARK || m == id::BARK,
                "air above ({x},{z}): {m}"
            );
        }
    }

    #[test]
    fn classify_never_lies() {
        // Every brick the classifier calls empty or solid really is.
        let g = Layered::new(example(), 3);
        for level in [0i8, 2, 5] {
            let vs = voxel_size(level);
            for (cx, cz) in [(0, 0), (37, -12), (-5, 60)] {
                let chunk = ChunkCoord([cx, 0, cz]);
                let ctx = g.context(level, chunk);
                let base = chunk.as_ivec3() * CHUNK_VOXELS;
                // Scan the column of bricks around the surface.
                let h = ctx.heights[0];
                let y_mid = (h as f64 / vs).floor() as i32 / 8 * 8;
                for by in -6..6 {
                    for bz in 0..CHUNK_VOXELS / 8 {
                        for bx in 0..CHUNK_VOXELS / 8 {
                            let min = IVec3::new(base.x + bx * 8, y_mid + by * 8, base.z + bz * 8);
                            let r = g.classify(None, level, VoxelBox { min, size: 8 });
                            if r == Region::Mixed {
                                continue;
                            }
                            let mut out = [0u16; 512];
                            g.fill(&ctx, level, min, &mut out);
                            match r {
                                Region::Empty => assert!(out.iter().all(|&m| m == 0), "level {level} {min} not empty"),
                                Region::Solid(s) => assert!(out.iter().all(|&m| m == s), "level {level} {min} not solid"),
                                Region::Mixed => {}
                            }
                        }
                    }
                }
            }
        }
    }

    /// Golden hashes: the same bricks on every machine. If this fails on
    /// one platform only, generation is not bit-exact there. If it fails
    /// everywhere after an intended change, update the numbers.
    #[test]
    fn chunk_hashes_are_stable() {
        // Worlds saved before `climate_spread` existed read it as 1, and
        // must stay exactly as they were.
        let mut spec = example();
        spec.climate_spread = 1.0;
        let g = Layered::new(spec, 11);
        let src = Source::new(g, Arc::new(EditList::default()), "layered");
        // Bricks straddling the ground at a few places and levels, so the
        // hash covers surface, soil, rock, biomes and trees.
        use crate::ChunkSource;
        let mut got = Vec::new();
        for (level, x, z) in [
            (0i8, 3.0f64, 5.0f64),
            (0, 812.0, -95.0),
            (0, -1500.0, 2200.0),
            (2, 300.0, 300.0),
            (5, -4000.0, 100.0),
        ] {
            let vs = voxel_size(level);
            let h = src.ground_height(x, z);
            let mut acc = 0u64;
            for dy in -2..3 {
                let v = (DVec3::new(x, h, z) / vs).floor().as_ivec3() + IVec3::new(0, dy * 8, 0);
                acc = acc.rotate_left(7) ^ brick_hash(&src, level, v.div_euclid(IVec3::splat(8)) * 8);
            }
            got.push(acc);
        }
        assert!(got.windows(2).all(|w| w[0] != w[1]), "probes should differ: {got:x?}");
        // Printed so a deliberate change can update the table below.
        println!("{got:#x?}");
        assert_eq!(got, GOLDEN);
    }

    const GOLDEN: [u64; 5] = [
        0x14e3304ffc3ea406,
        0xd963f3f468194c31,
        0xcf007ff888643cad,
        0xb5421d4f91faf758,
        0x46e258a95f5f09ba,
    ];

    #[test]
    fn spec_errors_name_the_field() {
        let mut s = example();
        s.layers[1].octaves = 12;
        assert_eq!(s.check().unwrap_err().0, "layers[1].octaves");
        let mut s = example();
        s.scatter[0].biomes = vec!["swamp".into()];
        assert_eq!(s.check().unwrap_err().0, "scatter[0].biomes");
    }
}
