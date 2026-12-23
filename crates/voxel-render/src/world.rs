//! GPU copies of the streaming pools and the clip table.
//!
//! The streamer writes through [`WorldSink`]. Pool writes go straight into
//! the queue; clip entries go to a CPU mirror whose changed ranges are uploaded once per
//! frame ([`WorldGpu::flush`]), after that frame's pool writes, so a chunk is
//! never visible before its data.

use voxel_core::Settings;
use voxel_core::format::MatKind;
use voxel_core::materials::MaterialSet;
use voxel_core::materials::{self, MaterialGpu};
use voxel_core::strands::StrandsGpu;
use voxel_stream::{GpuSink, PoolId, PoolLayout};

use crate::gpu::GpuContext;

pub struct WorldGpu {
    pub layout: PoolLayout,
    /// Pool scale actually used (1.0 unless the device's binding limit
    /// forced smaller pools, or the caller asked for smaller).
    pub scale: f64,
    pub levels: u32,
    pub table: u32,
    pub clip: wgpu::Buffer,
    pub chunks: wgpu::Buffer,
    pub sectors: wgpu::Buffer,
    pub bricks: wgpu::Buffer,
    pub brick_mats: wgpu::Buffer,
    /// Materials of the chunks uploaded since the last scene switch, and
    /// the see-through ones of the material table.
    pub(crate) seen: MaterialSet,
    pub(crate) clear: MaterialSet,
    pub materials: wgpu::Buffer,
    pub mat_table: wgpu::Buffer,
    /// Each material's grass, leaves or fur (`StrandsGpu`).
    pub strand_table: wgpu::Buffer,
    /// Which materials have strands, by id.
    pub strand_mats: Vec<bool>,
    /// How far strands of any material may reach, metres.
    pub strand_longest: f32,
    /// Goes up with every new material table.
    pub strand_version: u64,
    clip_mirror: Vec<u32>,
    /// Dirty word range of the mirror, per level (lo >= hi: clean).
    clip_dirty: Vec<(usize, usize)>,
    /// Bytes written this frame and in total.
    pub frame_bytes: u64,
    pub total_bytes: u64,
}

fn strand_flags(table: &[MaterialGpu]) -> Vec<bool> {
    table.iter().map(|m| m.strands.is_some()).collect()
}

fn storage(device: &wgpu::Device, label: &str, words: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (words.max(4) * 4) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Largest single buffer the layout needs, in bytes.
pub fn largest_buffer(l: &PoolLayout) -> u64 {
    [
        l.chunk_words(),
        l.sector_words(),
        l.brick_words(),
        l.brick_mat_words(),
        l.material_words(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0) as u64
        * 4
}

/// Pool layout for `settings` at `scale`, shrunk further if a buffer would
/// exceed the device's storage binding or buffer size limit.
pub fn fit_layout(settings: &Settings, scale: f64, limits: &wgpu::Limits) -> (PoolLayout, f64) {
    let cap = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
    let mut s = scale;
    let mut l = PoolLayout::from_settings(settings, s);
    for _ in 0..8 {
        let big = largest_buffer(&l);
        if big <= cap {
            break;
        }
        s *= cap as f64 / big as f64 * 0.97;
        l = PoolLayout::from_settings(settings, s);
    }
    (l, s)
}

impl WorldGpu {
    /// Replace the material table (built-ins plus a project's materials).
    /// Longer tables are cut to `TABLE_SIZE`.
    pub(crate) fn set_materials(&mut self, queue: &wgpu::Queue, table: &[MaterialGpu]) {
        let n = table.len().min(materials::TABLE_SIZE);
        self.clear = materials::see_through(&table[..n]);
        self.strand_mats = strand_flags(&table[..n]);
        self.strand_longest = table[..n].iter().filter_map(|m| m.strands).fold(0.0, |a, s| a.max(s.reach()));
        self.strand_version += 1;
        let rows: Vec<[u32; 8]> = table[..n].iter().map(MaterialGpu::row).collect();
        queue.write_buffer(&self.mat_table, 0, bytemuck::cast_slice(&rows));
        self.write_strands(queue, &table[..n]);
    }

    fn write_strands(&self, queue: &wgpu::Queue, table: &[MaterialGpu]) {
        let mut rows: Vec<StrandsGpu> = table.iter().map(MaterialGpu::strands_row).collect();
        // Rows past the end may hold an older, longer table's strands.
        rows.resize(materials::TABLE_SIZE, StrandsGpu::default());
        queue.write_buffer(&self.strand_table, 0, bytemuck::cast_slice(&rows));
    }

    pub fn new(ctx: &GpuContext, settings: &Settings, scale: f64) -> Self {
        let (layout, scale) = fit_layout(settings, scale, &ctx.device.limits());
        let device = &ctx.device;
        let levels = settings.levels;
        let table = settings.clip_table_chunks;
        let clip_words = (levels * table * table * table) as usize;
        let table_data = materials::table();
        // Room for a project's own materials; set_materials fills it.
        let mat_table = storage(device, "material table", materials::TABLE_SIZE * 8);
        let strand_table = storage(device, "strand materials", materials::TABLE_SIZE * 8);
        let clip = storage(device, "clip table", clip_words);
        let mut world = Self {
            seen: MaterialSet::default(),
            clear: materials::see_through(&table_data),
            chunks: storage(device, "chunk pool", layout.chunk_words()),
            sectors: storage(device, "sector pool", layout.sector_words()),
            bricks: storage(device, "brick pool", layout.brick_words()),
            brick_mats: storage(device, "brick material refs", layout.brick_mat_words()),
            materials: storage(device, "material blocks", layout.material_words()),
            mat_table,
            strand_table,
            strand_mats: Vec::new(),
            strand_longest: 0.0,
            strand_version: 0,
            clip,
            layout,
            scale,
            levels,
            table,
            clip_mirror: vec![0; clip_words],
            clip_dirty: vec![(0, table as usize * table as usize * table as usize); levels as usize],
            frame_bytes: 0,
            total_bytes: 0,
        };
        world.set_materials(&ctx.queue, &table_data);
        world
    }

    /// GPU memory held by the pools, in bytes.
    pub fn bytes(&self) -> u64 {
        (self.layout.chunk_words()
            + self.layout.sector_words()
            + self.layout.brick_words()
            + self.layout.brick_mat_words()
            + self.layout.material_words()
            + self.clip_mirror.len()) as u64
            * 4
    }

    /// Word offsets of the Bits2, Bits4, Raw16 regions.
    pub fn mat_bases(&self) -> [u32; 3] {
        MatKind::ALL.map(|k| self.layout.mat_region_base(k) as u32)
    }

    pub fn sink<'a>(&'a mut self, queue: &'a wgpu::Queue) -> WorldSink<'a> {
        WorldSink { world: self, queue }
    }

    /// Upload the changed range of each level's clip table. Call once per frame after the
    /// streamer's writes and before submitting the frame.
    pub fn flush(&mut self, queue: &wgpu::Queue) {
        let t3 = (self.table as usize).pow(3);
        for (level, d) in self.clip_dirty.iter_mut().enumerate() {
            if d.0 < d.1 {
                let (lo, hi) = (level * t3 + d.0, level * t3 + d.1);
                queue.write_buffer(&self.clip, lo as u64 * 4, bytemuck::cast_slice(&self.clip_mirror[lo..hi]));
                self.frame_bytes += (hi - lo) as u64 * 4;
                *d = (usize::MAX, 0);
            }
        }
        self.total_bytes += self.frame_bytes;
    }

    pub fn begin_frame(&mut self) {
        self.frame_bytes = 0;
    }

    /// Mark every chunk not loaded (scene switch).
    pub fn clear_clip(&mut self) {
        self.seen = MaterialSet::default();
        self.clip_mirror.fill(0);
        let t3 = (self.table as usize).pow(3);
        self.clip_dirty.fill((0, t3));
    }

    pub fn clip_mirror(&self) -> &[u32] {
        &self.clip_mirror
    }
}

pub struct WorldSink<'a> {
    world: &'a mut WorldGpu,
    queue: &'a wgpu::Queue,
}

impl GpuSink for WorldSink<'_> {
    fn write(&mut self, pool: PoolId, offset_words: u64, data: &[u32]) {
        let w = &*self.world;
        let buf = match pool {
            PoolId::Chunk => &w.chunks,
            PoolId::Sector => &w.sectors,
            PoolId::Brick => &w.bricks,
            PoolId::BrickMat => &w.brick_mats,
            PoolId::Materials => &w.materials,
        };
        self.queue.write_buffer(buf, offset_words * 4, bytemuck::cast_slice(data));
        self.world.frame_bytes += data.len() as u64 * 4;
    }

    fn note_materials(&mut self, seen: &MaterialSet) {
        self.world.seen.add_all(seen);
    }

    fn write_clip(&mut self, level: u32, slot: u32, value: u32) {
        let t3 = self.world.table.pow(3);
        let i = (level * t3 + slot) as usize;
        if self.world.clip_mirror[i] != value {
            self.world.clip_mirror[i] = value;
            let d = &mut self.world.clip_dirty[level as usize];
            d.0 = d.0.min(slot as usize);
            d.1 = d.1.max(slot as usize + 1);
        }
    }
}
