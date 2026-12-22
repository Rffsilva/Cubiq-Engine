//! The global material table: 16 bytes per material id on the GPU.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MaterialGpu {
    /// Linear albedo.
    pub albedo: [f32; 3],
    /// Bits 0-7 roughness, 8-15 emission, 16 metal, 17 liquid, 18-23
    /// transparency, 24-31 variation (per-voxel brightness speckle). See
    /// [`pack`] and [`clear_bits`].
    pub packed: u32,
}

/// Default per-voxel brightness variation, 0..255 (0.2).
pub const DEFAULT_VARIATION: u8 = 51;
pub const FLAG_METAL: u32 = 1 << 16;
/// Liquid surface: the renderer draws it as water (waves, reflections).
pub const FLAG_LIQUID: u32 = 1 << 17;

/// Transparency 0 (solid) to 1 (clear) as bits of the `packed` word. Of a
/// solid it is the share of light that gets through one pane, of a liquid
/// the share that gets through one metre.
pub fn clear_bits(transparency: f32) -> u32 {
    ((transparency.clamp(0.0, 1.0) * 63.0).round() as u32) << 18
}

/// The transparency in a `packed` word, 0 to 1.
pub fn transparency(packed: u32) -> f32 {
    (packed >> 18 & 63) as f32 / 63.0
}

/// Solids this transparent or more do not hide what is behind them from
/// characters' eyes ([`Liquids::clear`]).
pub const SEE_THROUGH: f32 = 0.25;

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
    /// Clear window glass: solid, but one sees through it.
    pub const GLASS: u16 = 20;
    pub const COUNT: usize = 21;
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
    MaterialGpu {
        albedo: srgb(rgb),
        packed: pack(roughness, emission, false, DEFAULT_VARIATION),
    }
}

pub fn table() -> Vec<MaterialGpu> {
    use id::*;
    let mut t = vec![
        MaterialGpu {
            albedo: [1.0, 0.0, 1.0],
            packed: 0
        };
        COUNT
    ];
    let mut set = |i: u16, rgb: u32, rough: u32, emit: u32| {
        t[i as usize] = MaterialGpu {
            albedo: srgb(rgb),
            packed: rough | emit << 8 | (DEFAULT_VARIATION as u32) << 24,
        };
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
    // a pond reads as one calm surface. Three quarters of the light gets
    // through a metre of it: a pond shows its bed, a lake does not.
    t[WATER as usize] = MaterialGpu {
        albedo: srgb(0x2b6f9e),
        packed: pack(26, 0, false, 10) | FLAG_LIQUID | clear_bits(0.75),
    };
    t[GLASS as usize] = MaterialGpu {
        albedo: srgb(0xe2f0f2),
        packed: pack(8, 0, false, 0) | clear_bits(0.9),
    };
    t
}

/// Which material ids are liquids: voxels that are drawn but that
/// characters, bodies, rays and ground queries pass through. One bit per
/// slot of the material table. Also knows the see-through solids (glass),
/// which stop everything but sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Liquids([u64; TABLE_SIZE / 64], [u64; TABLE_SIZE / 64]);

impl Default for Liquids {
    /// Just the built-in water (and glass, see-through).
    fn default() -> Self {
        let mut l = Self([0; TABLE_SIZE / 64], [0; TABLE_SIZE / 64]);
        l.set(id::WATER);
        l.set_clear(id::GLASS);
        l
    }
}

impl Liquids {
    pub fn set(&mut self, id: u16) {
        if (id as usize) < TABLE_SIZE {
            self.0[id as usize / 64] |= 1 << (id % 64);
        }
    }

    /// Mark a see-through solid.
    pub fn set_clear(&mut self, id: u16) {
        if (id as usize) < TABLE_SIZE {
            self.1[id as usize / 64] |= 1 << (id % 64);
        }
    }

    /// True for a solid one can see through (glass).
    #[inline]
    pub fn clear(&self, id: u16) -> bool {
        (id as usize) < TABLE_SIZE && self.1[id as usize / 64] & (1 << (id % 64)) != 0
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
