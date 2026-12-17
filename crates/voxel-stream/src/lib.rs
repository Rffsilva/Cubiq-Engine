//! Streaming (P4). Writes to the GPU only through [`GpuSink`], so the whole
//! system can be driven by a fake sink in cloud tests.

/// Where finished chunk data goes. The renderer implements it with queued
/// buffer writes; tests implement it with plain vectors.
pub trait GpuSink {
    /// Write bytes into a pool at a byte offset.
    fn write_pool(&mut self, pool: PoolId, offset: u64, bytes: &[u8]);
    /// Set one clip table entry. Always the last write for a chunk.
    fn write_clip_entry(&mut self, level: u8, slot: u32, value: u32);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PoolId {
    BrickOccupancy,
    BrickMaterialRef,
    Material2,
    Material4,
    Material8,
    Sector,
    Chunk,
}
