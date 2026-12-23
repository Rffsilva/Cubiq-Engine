//! The global material table: 32 bytes per material id on the GPU.

use std::sync::Arc;

use crate::strands::{Strands, StrandsGpu, builtin};

/// One material as the renderer needs it.
#[derive(Clone, Copy, Debug)]
pub struct MaterialGpu {
    /// Linear albedo.
    pub albedo: [f32; 3],
    /// Bits 0-7 roughness, 8-15 emission, 16 metal, 17 liquid, 24-31
    /// variation
    /// (per-voxel brightness speckle). See [`pack`].
    pub packed: u32,
    /// Texture and rounded light: see [`surface`].
    pub surface: [f32; 4],
    /// Grass blades, leaves or fur growing on it.
    pub strands: Option<Strands>,
}

impl MaterialGpu {
    /// The shading table's row: linear albedo, the packed word, surface.
    pub fn row(&self) -> [u32; 8] {
        let a = self.albedo.map(f32::to_bits);
        let s = self.surface.map(f32::to_bits);
        [a[0], a[1], a[2], self.packed, s[0], s[1], s[2], s[3]]
    }

    pub fn strands_row(&self) -> StrandsGpu {
        StrandsGpu::new(self.strands.as_ref(), self.albedo)
    }

    /// A plain material: no texture, cube faces lit flat, nothing growing.
    pub const fn plain(albedo: [f32; 3], packed: u32) -> Self {
        Self {
            albedo,
            packed,
            surface: [0.0; 4],
            strands: None,
        }
    }
}

/// [`MaterialGpu::surface`]: texture layer + 1 (0 none), tiles per metre,
/// how strong the relief is, how round the light falls (0 cube faces, 1
/// smoothed over the voxels around).
pub fn surface(layer: Option<usize>, tile_m: f32, relief: f32, round: f32) -> [f32; 4] {
    [layer.map_or(0.0, |l| l as f32 + 1.0), 1.0 / tile_m.max(0.01), relief, round]
}

/// The material table with the textures its layers point at (the built-in
/// ones first). Reads like the list of materials.
#[derive(Clone, Debug)]
pub struct Palette {
    pub list: Vec<MaterialGpu>,
    pub textures: Vec<Arc<voxel_grain::Recipe>>,
}

impl Palette {
    /// Materials that use no textures but the built-in ones.
    pub fn new(list: Vec<MaterialGpu>) -> Self {
        Self {
            list,
            textures: voxel_grain::builtin().to_vec(),
        }
    }
}

impl std::ops::Deref for Palette {
    type Target = Vec<MaterialGpu>;
    fn deref(&self) -> &Vec<MaterialGpu> {
        &self.list
    }
}

/// Texture (a built-in one's name) and rounded light a built-in material
/// starts with. A game can change both (`material_texture`).
pub fn default_look(i: u16) -> (Option<&'static str>, f32) {
    use id::*;
    match i {
        GRASS | UNDERGROWTH => (Some("turf"), 1.0),
        DIRT => (Some("soil"), 1.0),
        ROCK => (Some("rock"), 1.0),
        SNOW => (Some("snow"), 1.0),
        SAND => (Some("sand"), 1.0),
        BARK => (Some("bark"), 1.0),
        LEAVES | LEAVES_DARK => (Some("foliage"), 1.0),
        MOSS_ROCK => (Some("mossy_rock"), 1.0),
        CONCRETE => (Some("concrete"), 0.0),
        ASPHALT => (Some("asphalt"), 0.0),
        BRICK_RED => (Some("brick"), 0.0),
        ROOF => (Some("roof_tiles"), 0.0),
        _ => (None, 0.0),
    }
}

/// Place of a built-in texture in [`Palette::textures`].
pub fn builtin_layer(name: &str) -> Option<usize> {
    voxel_grain::BUILTIN.iter().position(|b| b.0 == name)
}

/// Speckle of a built-in material that has a texture: the texture brings
/// the detail, and strong speckle would show the voxel grid through it.
pub const TEXTURED_VARIATION: u8 = 15;

/// Default per-voxel brightness variation, 0..255 (0.2).
pub const DEFAULT_VARIATION: u8 = 51;
pub const FLAG_METAL: u32 = 1 << 16;
/// Liquid surface: the renderer draws it as water (waves, reflections).
pub const FLAG_LIQUID: u32 = 1 << 17;

/// The `packed` word: roughness and emission 0..255, metal, variation
/// 0..255.
pub fn pack(roughness: u8, emission: u8, metal: bool, variation: u8) -> u32 {
    roughness as u32 | (emission as u32) << 8 | if metal { FLAG_METAL } else { 0 } | (variation as u32) << 24
}

pub mod id {
    pub const AIR: u16 = 0;
    pub const GRASS: u16 = 1;
    pub const DIRT: u16 = 2;
    pub const ROCK: u16 = 3;
    pub const SNOW: u16 = 4;
    pub const SAND: u16 = 5;
    pub const BARK: u16 = 6;
    pub const LEAVES: u16 = 7;
    pub const LEAVES_DARK: u16 = 8;
    pub const UNDERGROWTH: u16 = 9;
    pub const CONCRETE: u16 = 10;
    pub const ASPHALT: u16 = 11;
    pub const WINDOW: u16 = 12;
    pub const BRICK_RED: u16 = 13;
    pub const ROOF: u16 = 14;
    pub const LATTICE_A: u16 = 15;
    pub const LATTICE_B: u16 = 16;
    pub const MOSS_ROCK: u16 = 17;
    pub const PLACED: u16 = 18;
    /// The built-in liquid: drawn as voxels, but nothing collides with it.
    pub const WATER: u16 = 19;
    pub const COUNT: usize = 20;
}

fn srgb(c: u32) -> [f32; 3] {
    let f = |v: u32| {
        let x = v as f32 / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    [f(c >> 16 & 255), f(c >> 8 & 255), f(c & 255)]
}

/// Slots in the GPU material table: built-in ids sit below
/// `PROJECT_BASE`, a game's own materials from there up.
pub const TABLE_SIZE: usize = 4096;
/// First id for a project's own materials.
pub const PROJECT_BASE: u16 = 256;

/// sRGB `0xrrggbb` to the GPU's linear colour.
pub fn from_srgb(rgb: u32, roughness: u8, emission: u8) -> MaterialGpu {
    MaterialGpu::plain(srgb(rgb), pack(roughness, emission, false, DEFAULT_VARIATION))
}

pub fn table() -> Vec<MaterialGpu> {
    use id::*;
    let mut t = vec![MaterialGpu::plain([1.0, 0.0, 1.0], 0); COUNT];
    let mut set = |i: u16, rgb: u32, rough: u32, emit: u32| {
        let (texture, round) = default_look(i);
        let layer = texture.and_then(builtin_layer);
        let speckle = if layer.is_some() { TEXTURED_VARIATION } else { DEFAULT_VARIATION };
        let mut m = MaterialGpu::plain(srgb(rgb), pack(rough as u8, emit as u8, false, speckle));
        if let Some(l) = layer {
            m.surface = surface(layer, voxel_grain::builtin()[l].size, 1.0, round);
        }
        m.strands = builtin(i);
        t[i as usize] = m;
    };
    set(GRASS, 0x5a8a3a, 220, 0);
    set(DIRT, 0x7a5a3c, 240, 0);
    set(ROCK, 0x7d7870, 200, 0);
    set(SNOW, 0xeef2f6, 120, 0);
    set(SAND, 0xcdb68a, 230, 0);
    set(BARK, 0x5b4330, 240, 0);
    set(LEAVES, 0x3f7a2c, 220, 0);
    set(LEAVES_DARK, 0x2d5e22, 220, 0);
    set(UNDERGROWTH, 0x6c8f36, 230, 0);
    set(CONCRETE, 0xa9a59d, 200, 0);
    set(ASPHALT, 0x3b3b3e, 230, 0);
    set(WINDOW, 0x9fc4d8, 40, 40);
    set(BRICK_RED, 0x9a4a36, 220, 0);
    set(ROOF, 0x4a4f58, 180, 0);
    set(LATTICE_A, 0xd08a3a, 160, 0);
    set(LATTICE_B, 0x3a8ad0, 160, 0);
    set(MOSS_ROCK, 0x5f6e4c, 220, 0);
    set(PLACED, 0xd8c040, 150, 0);
    // Water: smooth (sharp sky highlights) and almost free of speckle, so
    // a pond reads as one calm surface. It is opaque: the renderer has no
    // transparency.
    t[WATER as usize] = MaterialGpu::plain(srgb(0x2b6f9e), pack(26, 0, false, 10) | FLAG_LIQUID);
    t
}

/// Which material ids are liquids: voxels that are drawn but that
/// characters, bodies, rays and ground queries pass through. One bit per
/// slot of the material table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Liquids([u64; TABLE_SIZE / 64]);

impl Default for Liquids {
    /// Just the built-in water.
    fn default() -> Self {
        let mut l = Self([0; TABLE_SIZE / 64]);
        l.set(id::WATER);
        l
    }
}

impl Liquids {
    pub fn set(&mut self, id: u16) {
        if (id as usize) < TABLE_SIZE {
            self.0[id as usize / 64] |= 1 << (id % 64);
        }
    }

    /// True for a liquid material (never for air).
    #[inline]
    pub fn is(&self, id: u16) -> bool {
        (id as usize) < TABLE_SIZE && self.0[id as usize / 64] & (1 << (id % 64)) != 0
    }

    /// True for anything that is neither air nor liquid.
    #[inline]
    pub fn solid(&self, id: u16) -> bool {
        id != 0 && !self.is(id)
    }
}
