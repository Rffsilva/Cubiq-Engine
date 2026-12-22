//! Where finished chunk data goes.

use crate::pools::PoolLayout;
use voxel_core::materials::MaterialSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PoolId {
    /// Chunk records (66 words each).
    Chunk,
    /// Sector records (528 words each).
    Sector,
    /// Brick occupancy (16 words each).
    Brick,
    /// Brick material references (1 word each, parallel to `Brick`).
    BrickMat,
    /// Material blocks, all kinds, in per-kind regions.
    Materials,
}

pub trait GpuSink {
    /// Write words into a pool at a word offset.
    fn write(&mut self, pool: PoolId, offset_words: u64, data: &[u32]);
    /// Set one clip table entry. Always the last write for a chunk.
    fn write_clip(&mut self, level: u32, slot: u32, value: u32);
    /// The materials of a chunk about to be written.
    fn note_materials(&mut self, _seen: &MaterialSet) {}
}

/// Plain-memory pools for tests and the CPU reference tracer.
pub struct CpuSink {
    pub chunk: Vec<u32>,
    pub sector: Vec<u32>,
    pub brick: Vec<u32>,
    pub brick_mat: Vec<u32>,
    pub materials: Vec<u32>,
    pub clip: Vec<u32>,
    pub table: u32,
    pub writes: usize,
    pub bytes: usize,
}

impl CpuSink {
    pub fn new(layout: &PoolLayout, levels: u32, table: u32) -> Self {
        Self {
            chunk: vec![0; layout.chunk_words()],
            sector: vec![0; layout.sector_words()],
            brick: vec![0; layout.brick_words()],
            brick_mat: vec![0; layout.brick_mat_words()],
            materials: vec![0; layout.material_words()],
            clip: vec![0; (levels * table * table * table) as usize],
            table,
            writes: 0,
            bytes: 0,
        }
    }

    fn pool(&mut self, p: PoolId) -> &mut Vec<u32> {
        match p {
            PoolId::Chunk => &mut self.chunk,
            PoolId::Sector => &mut self.sector,
            PoolId::Brick => &mut self.brick,
            PoolId::BrickMat => &mut self.brick_mat,
            PoolId::Materials => &mut self.materials,
        }
    }
}

impl GpuSink for CpuSink {
    fn write(&mut self, pool: PoolId, offset_words: u64, data: &[u32]) {
        let o = offset_words as usize;
        self.pool(pool)[o..o + data.len()].copy_from_slice(data);
        self.writes += 1;
        self.bytes += data.len() * 4;
    }

    fn write_clip(&mut self, level: u32, slot: u32, value: u32) {
        let t3 = self.table * self.table * self.table;
        self.clip[(level * t3 + slot) as usize] = value;
        self.writes += 1;
        self.bytes += 4;
    }
}

/// Sends every write to two sinks (GPU pools plus a CPU mirror for the
/// self test's reference tracer).
pub struct TeeSink<'a> {
    pub a: &'a mut dyn GpuSink,
    pub b: &'a mut dyn GpuSink,
}

impl GpuSink for TeeSink<'_> {
    fn write(&mut self, pool: PoolId, offset_words: u64, data: &[u32]) {
        self.a.write(pool, offset_words, data);
        self.b.write(pool, offset_words, data);
    }

    fn write_clip(&mut self, level: u32, slot: u32, value: u32) {
        self.a.write_clip(level, slot, value);
        self.b.write_clip(level, slot, value);
    }
}
