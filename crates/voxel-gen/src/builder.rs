//! Turns a [`Field`] into packed chunk payloads.

use glam::IVec3;
use voxel_core::bits::Mask512;
use voxel_core::coords::CHUNK_VOXELS;
use voxel_core::format::*;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::edits::EditList;
use crate::{Field, Region, VoxelBox};

pub fn chunk_box(chunk: ChunkCoord) -> VoxelBox {
    VoxelBox {
        min: chunk.as_ivec3() * CHUNK_VOXELS,
        size: CHUNK_VOXELS,
    }
}

fn classify<F: Field>(field: &F, edits: &EditList, ctx: Option<&F::Ctx>, level: LevelIndex, b: VoxelBox) -> Region {
    let r = field.classify(ctx, level, b);
    if r != Region::Mixed && edits.touches_region(level, b, r) {
        return Region::Mixed;
    }
    r
}

enum BrickOut {
    Empty,
    Solid(u16),
    Data {
        occ: [u32; 16],
        kind: MatKind,
        single: u16,
        block: Vec<u32>,
    },
}

fn build_brick<F: Field>(field: &F, edits: &EditList, ctx: &F::Ctx, level: LevelIndex, min: IVec3) -> BrickOut {
    let mut mats = [0u16; 512];
    field.fill(ctx, level, min, &mut mats);
    edits.apply(level, min, &mut mats);
    let mut occ = Mask512::default();
    let mut first = 0u16;
    let mut uniform = true;
    let mut count = 0;
    for (i, &m) in mats.iter().enumerate() {
        if m != 0 {
            occ.0[i >> 5] |= 1 << (i & 31);
            if count == 0 {
                first = m;
            } else if m != first {
                uniform = false;
            }
            count += 1;
        }
    }
    if count == 0 {
        return BrickOut::Empty;
    }
    if count == 512 && uniform {
        return BrickOut::Solid(first);
    }
    let (kind, single, block) = encode_materials(&mats, &occ.0);
    BrickOut::Data {
        occ: occ.0,
        kind,
        single,
        block,
    }
}

/// A chunk as it was before some edits, and the voxel boxes (inclusive
/// corners, level voxel coordinates) those edits reach.
pub struct Patch<'a> {
    pub old: &'a ChunkData,
    pub changed: &'a [(IVec3, IVec3)],
}

impl Patch<'_> {
    fn touches(&self, b: VoxelBox) -> bool {
        let hi = b.min + IVec3::splat(b.size - 1);
        self.changed.iter().any(|(lo, h)| lo.cmple(hi).all() && h.cmpge(b.min).all())
    }

    /// The old sector `si`: its payload and its reference.
    fn sector(&self, si: usize) -> (Option<&ChunkPayload>, u32) {
        match self.old {
            ChunkData::Empty => (None, REF_EMPTY),
            ChunkData::Solid(m) => (None, solid_ref(*m)),
            ChunkData::Mixed(p) => {
                let r = p.chunk[2 + si];
                (Some(p), if is_empty_ref(r) { REF_EMPTY } else { r })
            }
        }
    }
}

/// Append a brick of `old` to `p`; returns its new reference.
fn copy_brick(old: &ChunkPayload, r: u32, p: &mut ChunkPayload) -> u32 {
    let i = ref_index(r) as usize;
    let local = p.brick_count() as u32;
    p.bricks.extend_from_slice(&old.bricks[i * BRICK_WORDS..(i + 1) * BRICK_WORDS]);
    let m = old.brick_mats[i];
    let kind = MatKind::from_bits(m);
    p.brick_mats.push(if kind == MatKind::Single {
        m
    } else {
        let (k, n) = (kind.index(), kind.block_words());
        let at = (m & MAT_INDEX_MASK) as usize * n;
        let idx = p.block_count(kind) as u32;
        p.mat_blocks[k].extend_from_slice(&old.mat_blocks[k][at..at + n]);
        mat_ref(kind, idx)
    });
    with_ref_index(r, local)
}

/// Append a whole sector of `old` to `p`; returns its new reference.
fn copy_sector(old: &ChunkPayload, r: u32, p: &mut ChunkPayload) -> u32 {
    let at = ref_index(r) as usize * SECTOR_WORDS;
    let local = p.sector_count() as u32;
    let start = p.sectors.len();
    p.sectors.extend_from_slice(&old.sectors[at..at + SECTOR_WORDS]);
    for i in start + 16..start + SECTOR_WORDS {
        let b = p.sectors[i];
        p.sectors[i] = if is_empty_ref(b) {
            REF_EMPTY
        } else if is_stored_ref(b) {
            copy_brick(old, b, p)
        } else {
            b
        };
    }
    with_ref_index(r, local)
}

/// Generate one chunk at a level. Empty and uniformly solid children are
/// collapsed into references at every step of the hierarchy.
pub fn generate_chunk<F: Field>(field: &F, edits: &EditList, level: LevelIndex, chunk: ChunkCoord) -> ChunkData {
    field.prepare(level, chunk);
    match classify(field, edits, None, level, chunk_box(chunk)) {
        Region::Empty => return ChunkData::Empty,
        Region::Solid(m) => return ChunkData::Solid(m),
        Region::Mixed => {}
    }
    let ctx = field.context(level, chunk);
    build_chunk(field, edits, &ctx, level, chunk, None)
}

/// [`generate_chunk`] with a context at hand. With a `patch`, only bricks
/// the changed boxes reach are worked out; the rest is copied from the old
/// chunk. The result is the same, word for word.
pub fn build_chunk<F: Field>(
    field: &F,
    edits: &EditList,
    ctx: &F::Ctx,
    level: LevelIndex,
    chunk: ChunkCoord,
    patch: Option<&Patch>,
) -> ChunkData {
    let cb = chunk_box(chunk);
    match classify(field, edits, None, level, cb) {
        Region::Empty => return ChunkData::Empty,
        Region::Solid(m) => return ChunkData::Solid(m),
        Region::Mixed => {}
    }
    let mut p = ChunkPayload {
        chunk: vec![0; CHUNK_WORDS],
        ..Default::default()
    };
    let mut sector_refs = [0u32; 64];
    for sz in 0..4 {
        for sy in 0..4 {
            for sx in 0..4 {
                let smin = cb.min + IVec3::new(sx, sy, sz) * 64;
                let si = cell64(sx as u32, sy as u32, sz as u32) as usize;
                let sb = VoxelBox { min: smin, size: 64 };
                if let Some(patch) = patch
                    && !patch.touches(sb)
                {
                    sector_refs[si] = match patch.sector(si) {
                        (Some(old), r) if is_stored_ref(r) => copy_sector(old, r, &mut p),
                        (_, r) => r,
                    };
                    continue;
                }
                sector_refs[si] = match classify(field, edits, Some(ctx), level, sb) {
                    Region::Empty => REF_EMPTY,
                    Region::Solid(m) => solid_ref(m),
                    Region::Mixed => {
                        let old = patch.map(|q| (q, q.sector(si)));
                        build_sector(field, edits, ctx, level, smin, old, &mut p)
                    }
                };
            }
        }
    }
    // Collapse the chunk.
    if sector_refs.iter().all(|&r| r == REF_EMPTY) {
        return ChunkData::Empty;
    }
    if is_solid_ref(sector_refs[0]) && sector_refs.iter().all(|&r| r == sector_refs[0]) {
        return ChunkData::Solid(solid_material(sector_refs[0]));
    }
    for (i, &r) in sector_refs.iter().enumerate() {
        if r != REF_EMPTY {
            p.chunk[i >> 5] |= 1 << (i & 31);
        }
        p.chunk[2 + i] = r;
    }
    p.add_box_hints();
    ChunkData::Mixed(Box::new(p))
}

/// Returns the sector's reference: empty, solid, or local index + 1.
fn build_sector<F: Field>(
    field: &F,
    edits: &EditList,
    ctx: &F::Ctx,
    level: LevelIndex,
    smin: IVec3,
    old: Option<(&Patch, (Option<&ChunkPayload>, u32))>,
    p: &mut ChunkPayload,
) -> u32 {
    let mut refs = [0u32; 512];
    let brick_start = p.brick_count();
    let block_start = [
        p.block_count(MatKind::Bits2),
        p.block_count(MatKind::Bits4),
        p.block_count(MatKind::Raw16),
    ];
    for bz in 0..8 {
        for by in 0..8 {
            for bx in 0..8 {
                let bmin = smin + IVec3::new(bx, by, bz) * 8;
                let bi = cell512(bx as u32, by as u32, bz as u32) as usize;
                let bb = VoxelBox { min: bmin, size: 8 };
                if let Some((patch, (payload, sector))) = old
                    && !patch.touches(bb)
                {
                    refs[bi] = match payload {
                        Some(o) if is_stored_ref(sector) => {
                            let r = o.sectors[ref_index(sector) as usize * SECTOR_WORDS + 16 + bi];
                            if is_empty_ref(r) {
                                REF_EMPTY
                            } else if is_stored_ref(r) {
                                copy_brick(o, r, p)
                            } else {
                                // Without its box hint, made anew below.
                                solid_ref(solid_material(r))
                            }
                        }
                        _ => sector,
                    };
                    continue;
                }
                refs[bi] = match classify(field, edits, Some(ctx), level, bb) {
                    Region::Empty => REF_EMPTY,
                    Region::Solid(m) => solid_ref(m),
                    Region::Mixed => match build_brick(field, edits, ctx, level, bmin) {
                        BrickOut::Empty => REF_EMPTY,
                        BrickOut::Solid(m) => solid_ref(m),
                        BrickOut::Data { occ, kind, single, block } => {
                            let local = p.brick_count() as u32;
                            p.bricks.extend_from_slice(&occ);
                            let mref = if kind == MatKind::Single {
                                mat_ref(MatKind::Single, single as u32)
                            } else {
                                let idx = p.block_count(kind) as u32;
                                p.mat_blocks[kind.index()].extend_from_slice(&block);
                                mat_ref(kind, idx)
                            };
                            p.brick_mats.push(mref);
                            child_ref(local + 1, mask_summary(&occ))
                        }
                    },
                };
            }
        }
    }
    if refs.iter().all(|&r| r == REF_EMPTY) {
        return REF_EMPTY;
    }
    if is_solid_ref(refs[0]) && refs.iter().all(|&r| r == refs[0]) {
        // All uniform: drop anything this sector appended (nothing, since
        // uniform bricks store no data) and collapse.
        debug_assert_eq!(p.brick_count(), brick_start);
        let _ = block_start;
        return refs[0];
    }
    let local = p.sector_count() as u32;
    let mut mask = [0u32; 16];
    for (i, &r) in refs.iter().enumerate() {
        if r != REF_EMPTY {
            mask[i >> 5] |= 1 << (i & 31);
        }
    }
    p.sectors.extend_from_slice(&mask);
    p.sectors.extend_from_slice(&refs);
    child_ref(local + 1, mask_summary(&mask))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    /// A chunk patched after each edit equals the chunk built from scratch.
    #[test]
    fn patched_chunks_match_full_ones() {
        use crate::{Edit, EditMode, Scene, Shape, make_source};
        use std::sync::Arc;
        let edits = Arc::new(EditList::default());
        let src = make_source(Scene::Forest, 3, edits.clone());
        let at = src.spawn_point();
        let same = |level: LevelIndex| {
            let c = (at / voxel_core::coords::chunk_size(level)).floor().as_ivec3();
            for dy in -1..=1 {
                let c = ChunkCoord((c + IVec3::Y * dy).to_array());
                match (src.regenerate(level, c), src.generate(level, c)) {
                    (ChunkData::Empty, ChunkData::Empty) => {}
                    (ChunkData::Solid(a), ChunkData::Solid(b)) => assert_eq!(a, b),
                    (ChunkData::Mixed(a), ChunkData::Mixed(b)) => {
                        assert_eq!(a.chunk, b.chunk, "level {level} chunk {c:?}");
                        assert_eq!(a.sectors, b.sectors, "level {level} chunk {c:?}");
                        assert_eq!(a.bricks, b.bricks);
                        assert_eq!(a.brick_mats, b.brick_mats);
                        assert_eq!(a.mat_blocks, b.mat_blocks);
                    }
                    _ => panic!("level {level} chunk {c:?}: different kinds"),
                }
            }
        };
        for level in [0, 2, 5] {
            same(level);
        }
        for i in 0..12 {
            let lo = at + DVec3::new((i % 4) as f64 * 1.3 - 2.0, (i % 5) as f64 * 1.1 - 4.0, (i % 3) as f64 * 2.1 - 2.0);
            edits.push(Edit {
                shape: Shape::Box {
                    min: lo,
                    max: lo + DVec3::splat(if i == 7 { 9.0 } else { 0.75 }),
                },
                mode: if i % 2 == 0 { EditMode::Carve } else { EditMode::Fill },
                material: 3 + (i % 3) as u16,
            });
            if i == 9 {
                // Undo: the list is replaced.
                let mut list = edits.snapshot();
                list.truncate(5);
                edits.set_all(list);
            }
            for level in [0, 2, 5] {
                same(level);
            }
        }
    }

    /// Solid below y = 0 voxels, with a 3-voxel bump at the origin.
    struct Plane;
    impl Field for Plane {
        type Ctx = ();
        fn context(&self, _: LevelIndex, _: ChunkCoord) {}
        fn classify(&self, _: Option<&()>, _: LevelIndex, b: VoxelBox) -> Region {
            if b.min.y >= 8 {
                Region::Empty
            } else if b.min.y + b.size <= -8 {
                Region::Solid(3)
            } else {
                Region::Mixed
            }
        }
        fn fill(&self, _: &(), _: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
            for z in 0..8 {
                for y in 0..8 {
                    for x in 0..8 {
                        let p = min + IVec3::new(x, y, z);
                        let bump = p.x.abs() < 2 && p.z.abs() < 2 && p.y < 3;
                        out[cell512(x as u32, y as u32, z as u32) as usize] = if p.y < 0 || bump { 1 + (p.y < -1) as u16 } else { 0 };
                    }
                }
            }
        }
        fn spawn_point(&self) -> DVec3 {
            DVec3::ZERO
        }
    }

    #[test]
    fn plane_chunks_collapse() {
        let e = EditList::default();
        assert!(matches!(generate_chunk(&Plane, &e, 0, ChunkCoord([0, 1, 0])), ChunkData::Empty));
        assert!(matches!(generate_chunk(&Plane, &e, 0, ChunkCoord([0, -2, 0])), ChunkData::Solid(3)));
        let ChunkData::Mixed(p) = generate_chunk(&Plane, &e, 0, ChunkCoord([0, 0, 0])) else {
            panic!("expected mixed")
        };
        // Only the bump above y = 0 stores data: one sector, one brick.
        assert_eq!(p.sector_count(), 1);
        assert_eq!(p.brick_count(), 1);
        let ChunkData::Mixed(q) = generate_chunk(&Plane, &e, 0, ChunkCoord([0, -1, 0])) else {
            panic!("expected mixed")
        };
        // y in [-256, 0): top bricks hold grass (1) over dirt (2).
        assert!(q.brick_count() > 0);
        assert!(!q.mat_blocks[MatKind::Bits2.index()].is_empty());
    }

    #[test]
    fn edits_carve_solid_chunks() {
        let e = EditList::default();
        e.push(crate::Edit::sphere(DVec3::new(-8.0, -8.0, -8.0), 2.0, 0));
        let ChunkData::Mixed(p) = generate_chunk(&Plane, &e, 0, ChunkCoord([-1, -1, -1])) else {
            panic!("carved chunk must be mixed")
        };
        assert!(p.brick_count() > 0);
    }
}
