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
//! `obj_meta` layout, in u32 words: `[0]` node count, `[1]` instance
//! count, `[2]` node base, `[3]` instance base. A node is 8 words: min xyz
//! (f32), first, max xyz (f32), count; count 0 means an interior node whose
//! children are `first` and `first + 1`. An instance is 16 words: three rows
//! of the 3x4 world-to-voxel matrix (f32), model base, dims x | y << 16,
//! dims z, flags.

use std::collections::HashMap;

use glam::{DMat3, DQuat, DVec3, IVec3, Vec3};

use crate::gpu::GpuContext;

pub const NODE_WORDS: usize = 8;
pub const INSTANCE_WORDS: usize = 16;
pub const BRICK_WORDS: usize = 16 + 256;
/// Most instances drawn in one frame; more are dropped (farthest first).
pub const MAX_INSTANCES: usize = 8192;
/// Longest model side, voxels.
pub const MAX_EDGE: i32 = 1024;

/// One object to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectInstance {
    pub model: u64,
    /// Where the centre of the model's box is, world metres.
    pub position: DVec3,
    pub rotation: DQuat,
    /// Edge of one of the model's voxels, metres (the world's is 0.0625).
    pub voxel_size: f64,
}

#[derive(Clone, Copy, Debug)]
struct ModelSlot {
    base: u32,
    words: u32,
    dims: IVec3,
}

/// An instance as last uploaded, in `obj_meta` order.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub model: u64,
    /// Its box, metres from the camera.
    pub lo: Vec3,
    pub hi: Vec3,
}

/// The materials in each stored brick of an encoded model: brick cell
/// (10 bits per axis) and the distinct materials.
fn brick_materials(dims: IVec3, data: &[u32]) -> Vec<(u32, Vec<u16>)> {
    let bd = (dims + 7) / 8;
    let table = (bd.x * bd.y * bd.z) as usize;
    let mut out = Vec::with_capacity((data.len() - table) / BRICK_WORDS);
    // Bricks are stored in table order.
    for (stored, i) in (0..table).filter(|&i| data[i] != 0).enumerate() {
        let at = table + stored * BRICK_WORDS + 16;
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

/// Encode a dense model (x fastest, then y, then z; 0 = empty) as a brick
/// table plus bricks, with brick references relative to `base`.
pub fn encode_model(dims: IVec3, voxels: &[u16], base: u32) -> Vec<u32> {
    let bd = (dims + 7) / 8;
    let nb = (bd.x * bd.y * bd.z) as usize;
    let mut out = vec![0u32; nb];
    for bz in 0..bd.z {
        for by in 0..bd.y {
            for bx in 0..bd.x {
                let mut brick = vec![0u32; BRICK_WORDS];
                let mut any = false;
                for z in 0..8 {
                    for y in 0..8 {
                        for x in 0..8 {
                            let v = IVec3::new(bx * 8 + x, by * 8 + y, bz * 8 + z);
                            if v.cmpge(dims).any() {
                                continue;
                            }
                            let m = voxels[(v.x + dims.x * (v.y + dims.y * v.z)) as usize];
                            if m == 0 || m == u16::MAX {
                                continue;
                            }
                            any = true;
                            let vi = (x + 8 * y + 64 * z) as usize;
                            brick[vi >> 5] |= 1 << (vi & 31);
                            brick[16 + (vi >> 1)] |= (m as u32) << ((vi & 1) * 16);
                        }
                    }
                }
                if any {
                    let bi = (bx + bd.x * (by + bd.y * bz)) as usize;
                    out[bi] = base + out.len() as u32;
                    out.extend(brick);
                }
            }
        }
    }
    out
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
    // (node, start, end) work list.
    let mut work = vec![(0usize, 0usize, boxes.len())];
    while let Some((n, s, e)) = work.pop() {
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
            order[s..e].sort_by(|&a, &b| {
                let ca = boxes[a].0[axis] + boxes[a].1[axis];
                let cb = boxes[b].0[axis] + boxes[b].1[axis];
                ca.total_cmp(&cb).then(a.cmp(&b))
            });
            let m = (s + e) / 2;
            let left = nodes.len();
            nodes.push([0; NODE_WORDS]);
            nodes.push([0; NODE_WORDS]);
            node[3] = left as u32;
            node[7] = 0;
            work.push((left, s, m));
            work.push((left + 1, m, e));
        }
        nodes[n] = node;
    }
    (nodes.into_iter().flatten().collect(), order)
}

/// The 3x4 matrix taking camera-relative metres to the instance's voxel
/// coordinates, and the instance's camera-relative world box.
pub fn instance_transform(inst: &ObjectInstance, dims: IVec3, camera: DVec3) -> ([f32; 12], (Vec3, Vec3)) {
    let r = DMat3::from_quat(inst.rotation.normalize());
    let a = r.transpose() * (1.0 / inst.voxel_size);
    let half = dims.as_dvec3() * 0.5;
    let b = a * (camera - inst.position) + half;
    let mut m = [0f32; 12];
    for row in 0..3 {
        let rr = a.row(row);
        m[row * 4] = rr.x as f32;
        m[row * 4 + 1] = rr.y as f32;
        m[row * 4 + 2] = rr.z as f32;
        m[row * 4 + 3] = b[row] as f32;
    }
    let he = half * inst.voxel_size;
    let ext = DVec3::new(r.row(0).abs().dot(he), r.row(1).abs().dot(he), r.row(2).abs().dot(he));
    let c = inst.position - camera;
    ((m), ((c - ext).as_vec3(), (c + ext).as_vec3()))
}

pub struct ObjectsGpu {
    pub meta: wgpu::Buffer,
    pub vox: wgpu::Buffer,
    vox_words: u32,
    ranges: Ranges,
    models: HashMap<u64, ModelSlot>,
    instances: Vec<ObjectInstance>,
    bricks: HashMap<u64, Vec<(u32, Vec<u16>)>>,
    placed: Vec<Placed>,
    dirty: bool,
    /// Instances drawn in the last frame.
    pub drawn: usize,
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
        let meta_words = 4 + MAX_INSTANCES * 2 * NODE_WORDS + MAX_INSTANCES * INSTANCE_WORDS;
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
            drawn: 0,
        }
    }

    /// Upload a model under `id` (replacing one with that id). `voxels`
    /// are dense, x fastest; 0 and u16::MAX are empty.
    pub fn set_model(&mut self, queue: &wgpu::Queue, id: u64, dims: IVec3, voxels: &[u16]) -> Result<(), String> {
        if dims.min_element() < 1 || dims.max_element() > MAX_EDGE {
            return Err(format!("model size {dims} is out of range"));
        }
        if voxels.len() != (dims.x * dims.y * dims.z) as usize {
            return Err("model voxel count does not match its size".into());
        }
        self.remove_model(id);
        let probe = encode_model(dims, voxels, 0);
        let words = probe.len() as u32;
        let base = self
            .ranges
            .alloc(words)
            .ok_or_else(|| format!("the object model pool is full ({} MB)", self.vox_words >> 18))?;
        let data = encode_model(dims, voxels, base);
        queue.write_buffer(&self.vox, base as u64 * 4, bytemuck::cast_slice(&data));
        self.models.insert(id, ModelSlot { base, words, dims });
        self.bricks.insert(id, brick_materials(dims, &data));
        self.dirty = true;
        Ok(())
    }

    pub fn has_model(&self, id: u64) -> bool {
        self.models.contains_key(&id)
    }

    pub fn remove_model(&mut self, id: u64) {
        if let Some(s) = self.models.remove(&id) {
            self.ranges.release(s.base, s.words);
            self.bricks.remove(&id);
            self.dirty = true;
        }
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

    /// Materials in each stored brick of a model.
    pub fn model_bricks(&self, id: u64) -> &[(u32, Vec<u16>)] {
        self.bricks.get(&id).map_or(&[], |v| v)
    }

    /// Model pool use: (used, total) bytes.
    pub fn pool_bytes(&self) -> (u64, u64) {
        let total = self.vox_words as u64 * 4;
        (total - self.ranges.free_words() * 4, total)
    }

    /// Build this frame's hierarchy relative to `camera` and upload it.
    /// Call once per frame before the passes run (the camera moves, so it
    /// is rebuilt whenever there are instances).
    pub fn prepare(&mut self, queue: &wgpu::Queue, camera: DVec3) {
        if self.instances.is_empty() && !self.dirty {
            return;
        }
        self.dirty = false;
        let mut list: Vec<(f64, &ObjectInstance, ModelSlot)> = self
            .instances
            .iter()
            .filter_map(|i| {
                let s = *self.models.get(&i.model)?;
                (i.voxel_size > 0.0 && i.voxel_size.is_finite()).then_some(((i.position - camera).length_squared(), i, s))
            })
            .collect();
        if list.len() > MAX_INSTANCES {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            list.truncate(MAX_INSTANCES);
        }
        let mut recs = Vec::with_capacity(list.len());
        let mut boxes = Vec::with_capacity(list.len());
        for (_, inst, slot) in &list {
            let (m, b) = instance_transform(inst, slot.dims, camera);
            recs.push((m, *slot));
            boxes.push(b);
        }
        let (nodes, order) = build_bvh(&boxes);
        let n_nodes = (nodes.len() / NODE_WORDS) as u32;
        let node_base = 4u32;
        let inst_base = node_base + nodes.len() as u32;
        let mut data = Vec::with_capacity(inst_base as usize + order.len() * INSTANCE_WORDS);
        data.extend([n_nodes, order.len() as u32, node_base, inst_base]);
        data.extend(&nodes);
        for &i in &order {
            let (m, s) = recs[i];
            data.extend(m.map(f32::to_bits));
            data.extend([s.base, s.dims.x as u32 | (s.dims.y as u32) << 16, s.dims.z as u32, 0]);
        }
        queue.write_buffer(&self.meta, 0, bytemuck::cast_slice(&data));
        self.placed = order
            .iter()
            .map(|&i| Placed {
                model: list[i].1.model,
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
        let e = encode_model(dims, &v, 1);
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
    fn transform_maps_the_box() {
        let inst = ObjectInstance {
            model: 1,
            position: DVec3::new(10.0, 5.0, 0.0),
            rotation: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            voxel_size: 0.5,
        };
        let dims = IVec3::new(4, 2, 2);
        let cam = DVec3::new(1.0, 1.0, 1.0);
        let (m, (lo, hi)) = instance_transform(&inst, dims, cam);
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
}
