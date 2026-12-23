//! Byte formats shared by the CPU (generation, upload, reference tracer)
//! and the GPU (`trace.wgsl`). Every record is a run of `u32` words.
//!
//! Hierarchy per clipmap level: level box -> chunk (4^3 sectors) -> sector
//! (8^3 bricks) -> brick (8^3 voxels).
//!
//! References (`u32`):
//! - `0`: empty child.
//! - top two bits `10`: uniformly solid child, material id in the low 16
//!   bits; a solid brick's bits 16..27 hint at the box of the same material
//!   around it (hints.rs).
//! - top two bits `11`: empty child with a box hint (hints.rs): a box of
//!   empty space around it that a ray may cross in one step.
//! - anything else: pool index plus one in the low 23 bits, and in bits
//!   23..30 an 8-bit summary of the child's 512-bit mask: bit
//!   `hx + 2hy + 4hz` is set when the 4x4x4 block `(hx, hy, hz)` has any
//!   set bit. The ray walk skips empty 4^3 blocks from the reference alone,
//!   without reading the child's mask.
//!
//! Clip table entries add a "not loaded" state, since a missing chunk must
//! fall through to the next coarser level:
//! - `CLIP_NOT_LOADED` (0), `CLIP_EMPTY` (1), uniform solid (top bit),
//!   otherwise chunk pool index plus two.

use crate::materials::MaterialSet;

pub const REF_EMPTY: u32 = 0;
pub const REF_SOLID_BIT: u32 = 0x8000_0000;
/// Both top bits: an empty child carrying a box hint (hints.rs).
pub const REF_HINT_BITS: u32 = 0xC000_0000;
/// Pool index plus one, in a non-solid reference.
pub const REF_INDEX_MASK: u32 = (1 << 23) - 1;
pub const REF_SUMMARY_SHIFT: u32 = 23;
/// Largest pool (bricks or sectors) a reference can address.
pub const MAX_REF_POOL: u32 = REF_INDEX_MASK - 1;

/// Reference to a stored child: `index_plus_one` with the child mask's
/// block summary.
pub fn child_ref(index_plus_one: u32, summary: u8) -> u32 {
    debug_assert!(index_plus_one != 0 && index_plus_one <= REF_INDEX_MASK);
    index_plus_one | (summary as u32) << REF_SUMMARY_SHIFT
}

/// Pool index of a stored (non-empty, non-solid) child.
pub fn ref_index(r: u32) -> u32 {
    (r & REF_INDEX_MASK) - 1
}

pub fn ref_summary(r: u32) -> u8 {
    ((r >> REF_SUMMARY_SHIFT) & 0xff) as u8
}

/// Replace the index of a stored child, keeping its summary.
pub fn with_ref_index(r: u32, index: u32) -> u32 {
    debug_assert!(index < REF_INDEX_MASK);
    (r & !REF_INDEX_MASK) | (index + 1)
}

/// 8-bit summary of a 512-bit mask (bit `x + 8y + 64z`): bit
/// `hx + 2hy + 4hz` set when the 4x4x4 block `(hx, hy, hz)` is not empty.
pub fn mask_summary(mask: &[u32]) -> u8 {
    let mut s = 0u8;
    for h in 0..8u32 {
        let (hx, hy, hz) = (h & 1, h >> 1 & 1, h >> 2);
        let m = 0x0F0F_0F0Fu32 << (4 * hx);
        let w = (hz * 8 + hy) as usize;
        if (mask[w] | mask[w + 2] | mask[w + 4] | mask[w + 6]) & m != 0 {
            s |= 1 << h;
        }
    }
    s
}

pub const CLIP_NOT_LOADED: u32 = 0;
pub const CLIP_EMPTY: u32 = 1;

/// Chunk record: 64-bit sector mask then 64 sector references.
pub const CHUNK_WORDS: usize = 2 + 64;
/// Sector record: 512-bit brick mask then 512 brick references.
pub const SECTOR_WORDS: usize = 16 + 512;
/// Brick occupancy: 512 bits.
pub const BRICK_WORDS: usize = 16;

/// Material references (one `u32` per brick, parallel to the brick pool).
/// Top two bits give the kind; the rest is either a material id or a block
/// index in that kind's region of the material buffer.
pub const MAT_KIND_SHIFT: u32 = 30;
pub const MAT_INDEX_MASK: u32 = (1 << MAT_KIND_SHIFT) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub enum MatKind {
    /// One material for the whole brick, id inline.
    Single = 0,
    /// 2-bit index per voxel + 4-entry palette: 34 words.
    Bits2 = 1,
    /// 4-bit index per voxel + 16-entry palette: 72 words.
    Bits4 = 2,
    /// 16-bit material id per voxel: 256 words. (The plan sketched an 8-bit
    /// index into a chunk palette; raw ids avoid a chunk-level indirection
    /// for the ~2% of bricks that need it.)
    Raw16 = 3,
}

impl MatKind {
    pub const ALL: [MatKind; 3] = [MatKind::Bits2, MatKind::Bits4, MatKind::Raw16];

    pub fn from_bits(v: u32) -> Self {
        match v >> MAT_KIND_SHIFT {
            0 => Self::Single,
            1 => Self::Bits2,
            2 => Self::Bits4,
            _ => Self::Raw16,
        }
    }

    /// Words per block for the paletted kinds.
    pub fn block_words(self) -> usize {
        match self {
            Self::Single => 0,
            Self::Bits2 => 2 + 32,
            Self::Bits4 => 8 + 64,
            Self::Raw16 => 256,
        }
    }

    pub fn palette_words(self) -> usize {
        match self {
            Self::Bits2 => 2,
            Self::Bits4 => 8,
            _ => 0,
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            Self::Bits2 => 2,
            Self::Bits4 => 4,
            Self::Raw16 => 16,
            Self::Single => 0,
        }
    }

    pub fn index(self) -> usize {
        self as usize - 1
    }
}

pub fn mat_ref(kind: MatKind, index: u32) -> u32 {
    debug_assert!(index <= MAT_INDEX_MASK);
    ((kind as u32) << MAT_KIND_SHIFT) | index
}

pub fn solid_ref(material: u16) -> u32 {
    REF_SOLID_BIT | material as u32
}

pub fn is_solid_ref(r: u32) -> bool {
    r >> 30 == 2
}

/// Empty child, with or without a box hint.
pub fn is_empty_ref(r: u32) -> bool {
    r == REF_EMPTY || r >> 30 == 3
}

/// Child with a pool record (neither empty nor uniformly solid).
pub fn is_stored_ref(r: u32) -> bool {
    r != REF_EMPTY && r & REF_SOLID_BIT == 0
}

pub fn solid_material(r: u32) -> u16 {
    (r & 0xffff) as u16
}

/// Voxel index inside a brick (also brick index inside a sector).
#[inline]
pub fn cell512(x: u32, y: u32, z: u32) -> u32 {
    x + 8 * y + 64 * z
}

/// Sector index inside a chunk.
#[inline]
pub fn cell64(x: u32, y: u32, z: u32) -> u32 {
    x + 4 * y + 16 * z
}

/// Encode a brick's per-voxel materials into the smallest block kind.
/// `mats[i]` is the material of voxel `i` (0 = air, ignored). Returns the
/// kind and the block words (empty for `Single`, whose id is returned in
/// the second field).
pub fn encode_materials(mats: &[u16; 512], occupancy: &[u32; 16]) -> (MatKind, u16, Vec<u32>) {
    let mut palette: Vec<u16> = Vec::with_capacity(16);
    let mut overflow = false;
    for i in 0..512 {
        if occupancy[i >> 5] >> (i & 31) & 1 == 0 {
            continue;
        }
        let m = mats[i];
        if !palette.contains(&m) {
            if palette.len() == 16 {
                overflow = true;
                break;
            }
            palette.push(m);
        }
    }
    if palette.is_empty() {
        return (MatKind::Single, 0, Vec::new());
    }
    if palette.len() == 1 {
        return (MatKind::Single, palette[0], Vec::new());
    }
    if overflow {
        let mut w = vec![0u32; 256];
        for i in 0..512 {
            w[i >> 1] |= (mats[i] as u32) << ((i & 1) * 16);
        }
        return (MatKind::Raw16, 0, w);
    }
    let kind = if palette.len() <= 4 { MatKind::Bits2 } else { MatKind::Bits4 };
    let bits = kind.bits() as usize;
    let pw = kind.palette_words();
    let mut w = vec![0u32; kind.block_words()];
    for (i, &m) in palette.iter().enumerate() {
        w[i >> 1] |= (m as u32) << ((i & 1) * 16);
    }
    for i in 0..512 {
        if occupancy[i >> 5] >> (i & 31) & 1 == 0 {
            continue;
        }
        let idx = palette.iter().position(|&p| p == mats[i]).unwrap() as u32;
        let bit = i * bits;
        w[pw + (bit >> 5)] |= idx << (bit & 31);
    }
    (kind, 0, w)
}

/// Decode one voxel's material from a block (mirror of the shader).
pub fn decode_material(kind: MatKind, block: &[u32], voxel: u32) -> u16 {
    let i = voxel as usize;
    match kind {
        MatKind::Single => 0,
        MatKind::Raw16 => (block[i >> 1] >> ((i & 1) * 16)) as u16,
        _ => {
            let bits = kind.bits() as usize;
            let bit = i * bits;
            let idx = (block[kind.palette_words() + (bit >> 5)] >> (bit & 31)) & ((1 << bits) - 1);
            (block[(idx >> 1) as usize] >> ((idx & 1) * 16)) as u16
        }
    }
}

/// A generated chunk before upload, with references local to the payload.
/// The uploader maps local indices to pool slots and patches them.
#[derive(Clone, Debug, Default)]
pub struct ChunkPayload {
    /// Chunk record, sector refs local (index + 1) or uniform.
    pub chunk: Vec<u32>,
    /// Sector records, brick refs local (index + 1) or uniform.
    pub sectors: Vec<u32>,
    /// Brick occupancy, `BRICK_WORDS` per brick.
    pub bricks: Vec<u32>,
    /// One material ref per brick, block indices local to their kind.
    pub brick_mats: Vec<u32>,
    /// Material blocks per kind (Bits2, Bits4, Raw16), concatenated.
    pub mat_blocks: [Vec<u32>; 3],
}

impl ChunkPayload {
    /// One past the highest voxel row (0..=256, chunk-relative) that can
    /// hold a solid voxel, at brick granularity.
    pub fn top_voxel(&self) -> i32 {
        let mut top = 0;
        for si in 0..64usize {
            let r = self.chunk[2 + si];
            if is_empty_ref(r) {
                continue;
            }
            let sy = ((si >> 2) & 3) as i32;
            if is_solid_ref(r) {
                top = top.max((sy + 1) * 64);
                continue;
            }
            let base = ref_index(r) as usize * SECTOR_WORDS;
            for bi in (0..512usize).rev() {
                if self.sectors[base + (bi >> 5)] >> (bi & 31) & 1 != 0 {
                    top = top.max(sy * 64 + (((bi >> 3) & 7) as i32 + 1) * 8);
                }
            }
        }
        top
    }
}

/// What generating a chunk produced.
#[derive(Clone, Debug)]
pub enum ChunkData {
    Empty,
    Solid(u16),
    Mixed(Box<ChunkPayload>),
}

impl ChunkPayload {
    pub fn sector_count(&self) -> usize {
        self.sectors.len() / SECTOR_WORDS
    }
    /// Every material in the chunk.
    pub fn materials(&self) -> MaterialSet {
        let mut set = MaterialSet::default();
        let sectors = self.sectors.as_chunks::<SECTOR_WORDS>().0.iter().flat_map(|s| &s[16..]);
        for &r in self.chunk[2..].iter().chain(sectors).filter(|&&r| is_solid_ref(r)) {
            set.add(solid_material(r));
        }
        for &r in &self.brick_mats {
            if MatKind::from_bits(r) == MatKind::Single {
                set.add((r & 0xffff) as u16);
            }
        }
        for kind in MatKind::ALL {
            // Palettes, or for raw bricks the voxels themselves. Unused
            // entries are 0, which is air.
            let n = if kind == MatKind::Raw16 {
                kind.block_words()
            } else {
                kind.palette_words()
            };
            for block in self.mat_blocks[kind.index()].chunks_exact(kind.block_words()) {
                for &two in &block[..n] {
                    set.add((two & 0xffff) as u16);
                    set.add((two >> 16) as u16);
                }
            }
        }
        set
    }

    pub fn brick_count(&self) -> usize {
        self.bricks.len() / BRICK_WORDS
    }
    pub fn block_count(&self, kind: MatKind) -> usize {
        self.mat_blocks[kind.index()].len() / kind.block_words()
    }
    pub fn bytes(&self) -> usize {
        4 * (self.chunk.len()
            + self.sectors.len()
            + self.bricks.len()
            + self.brick_mats.len()
            + self.mat_blocks.iter().map(Vec::len).sum::<usize>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn occ_all() -> [u32; 16] {
        [u32::MAX; 16]
    }

    #[test]
    fn single_material() {
        let mats = [7u16; 512];
        let (k, m, w) = encode_materials(&mats, &occ_all());
        assert_eq!((k, m, w.len()), (MatKind::Single, 7, 0));
    }

    #[test]
    fn a_chunk_knows_its_materials() {
        for n in [1u16, 3, 12, 300] {
            let mut voxels = [0u16; 512];
            for (i, m) in voxels.iter_mut().enumerate() {
                *m = 20 + i as u16 % n;
            }
            let (kind, single, block) = encode_materials(&voxels, &occ_all());
            let mut p = ChunkPayload {
                chunk: vec![0; CHUNK_WORDS],
                ..Default::default()
            };
            p.chunk[2] = solid_ref(7);
            if kind == MatKind::Single {
                p.brick_mats.push(mat_ref(kind, single as u32));
            } else {
                p.brick_mats.push(mat_ref(kind, 0));
                p.mat_blocks[kind.index()] = block;
            }
            let has = |id: u16| {
                let mut one = MaterialSet::default();
                one.add(id);
                p.materials().meets(&one)
            };
            assert!(has(7) && (20..20 + n).all(has));
            assert!(!has(8) && !has(20 + n));
        }
    }

    #[test]
    fn roundtrip_kinds() {
        for n in [2usize, 4, 5, 16, 17, 300] {
            let mut mats = [0u16; 512];
            for (i, m) in mats.iter_mut().enumerate() {
                *m = 1 + (i % n) as u16 * 3;
            }
            let (k, _, w) = encode_materials(&mats, &occ_all());
            let expect = match n {
                0..=4 => MatKind::Bits2,
                5..=16 => MatKind::Bits4,
                _ => MatKind::Raw16,
            };
            assert_eq!(k, expect, "n = {n}");
            assert_eq!(w.len(), k.block_words());
            for (i, &m) in mats.iter().enumerate() {
                assert_eq!(decode_material(k, &w, i as u32), m);
            }
        }
    }

    #[test]
    fn air_voxels_do_not_count() {
        let mut mats = [0u16; 512];
        let mut occ = [0u32; 16];
        mats[3] = 9;
        occ[0] = 1 << 3;
        let (k, m, _) = encode_materials(&mats, &occ);
        assert_eq!((k, m), (MatKind::Single, 9));
    }

    #[test]
    fn refs() {
        assert!(is_solid_ref(solid_ref(5)));
        assert_eq!(solid_material(solid_ref(5)), 5);
        let r = mat_ref(MatKind::Bits4, 1234);
        assert_eq!(MatKind::from_bits(r), MatKind::Bits4);
        assert_eq!(r & MAT_INDEX_MASK, 1234);
    }
}
