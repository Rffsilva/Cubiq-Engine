//! Reference ray traversal over the clipmap hierarchy. Mirrors
//! `crates/voxel-render/shaders/trace.wgsl` step for step; keep the two in
//! sync.

use glam::{IVec3, Vec3};
use voxel_core::coords::CHUNK_VOXELS;
use voxel_core::format::*;
pub use voxel_stream::gpu_layout::{CROSSFADE, LevelGpu, MAX_LEVELS, level_gpu};
use voxel_stream::{CpuSink, PoolLayout};

thread_local! {
    /// Empty-cell steps of this thread's walks, by level and by skip size
    /// (STEP_SIZES). Diagnostics only (`cubiq stepstats`).
    pub static STEP_STATS: std::cell::RefCell<[[u64; 9]; 8]> = const { std::cell::RefCell::new([[0; 9]; 8]) };
}

/// Value of a world.wgsl const overridden through VOXEL_WGSL_CONSTS
/// (voxel-render shaders.rs), so that this tracer follows the same switch.
fn wgsl_const(name: &str) -> Option<String> {
    let spec = std::env::var("VOXEL_WGSL_CONSTS").ok()?;
    spec.split(',')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| k.trim() == name)
        .map(|(_, v)| v.trim().to_string())
}

/// Largest aligned skip size (voxels) at which the walk reads the empty
/// cell's box hint (voxel_core::hints) and leaves through the box instead:
/// 0 = never, 32 = empty bricks only, 128 = empty sectors too. Mirrors
/// BOX_HINT_MAX in world.wgsl.
pub fn box_hint_max() -> i32 {
    static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *V.get_or_init(|| wgsl_const("BOX_HINT_MAX").and_then(|v| v.parse().ok()).unwrap_or(128))
}

/// Smallest skip size that reads the hint. Mirrors BOX_HINT_MIN in world.wgsl.
pub fn box_hint_min() -> i32 {
    static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *V.get_or_init(|| wgsl_const("BOX_HINT_MIN").and_then(|v| v.parse().ok()).unwrap_or(8))
}

/// When true, box steps never move the point where a ray changes level: hits are
/// those of the walk without hints. Mirrors BOX_HINT_EXACT in world.wgsl.
pub fn box_hint_exact() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| wgsl_const("BOX_HINT_EXACT").is_some_and(|v| v == "true"))
}

/// Skip sizes in STEP_STATS column order.
pub const STEP_SIZES: [i32; 9] = [256, 128, 64, 32, 16, 8, 4, 2, 1];

/// Everything the traversal reads.
pub struct World<'a> {
    pub sink: &'a CpuSink,
    pub pools: &'a PoolLayout,
    pub levels: &'a [LevelGpu],
    pub table: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RayParams {
    /// Cone width (metres) at t = 0 and its growth per metre.
    pub cone0: f32,
    pub cone_slope: f32,
    /// Per-pixel threshold in [0, 1) for the level cross-fade.
    pub noise: f32,
    pub max_steps: u32,
    pub crossfade: bool,
    pub cone_lod: bool,
    /// Beam mode: stop at the first non-empty cell no larger than the cone.
    pub beam: bool,
    /// Each level's walk starts at least this many of its voxels from the
    /// origin (shadow rays: keeps coarser levels off the surface they start on).
    pub bias: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub hit: bool,
    /// Distance along the ray in metres.
    pub t: f32,
    pub level: u32,
    /// 0..5 = +x,-x,+y,-y,+z,-z face normal; 7 = none.
    pub face: u32,
    pub material: u32,
    /// Hit voxel, level-local voxel coordinates.
    pub voxel: IVec3,
    pub steps: u32,
    /// Shown from a coarser level than the box would allow (data missing).
    pub fallback: bool,
}

#[derive(Clone, Copy, Debug)]
enum Walk {
    Hit(Hit),
    Exit(f32),
    NotLoaded(f32),
}

impl World<'_> {
    fn clip(&self, level: usize, lc: IVec3) -> u32 {
        let l = &self.levels[level];
        let t = self.table;
        let s = (lc + IVec3::from_array(l.slot_offset)) & IVec3::splat(t - 1);
        let slots = (t * t * t) as usize;
        self.sink.clip[level * slots + (s.x + t * (s.y + t * s.z)) as usize]
    }

    pub fn material(&self, brick: u32, v: u32) -> u32 {
        let r = self.sink.brick_mat[brick as usize];
        let kind = MatKind::from_bits(r);
        let idx = (r & MAT_INDEX_MASK) as usize;
        if kind == MatKind::Single {
            return idx as u32 & 0xffff;
        }
        let base = self.pools.mat_region_base(kind) + idx * kind.block_words();
        decode_material(kind, &self.sink.materials[base..base + kind.block_words()], v) as u32
    }

    /// Solidity of one voxel (for ambient occlusion), without stepping.
    pub fn solid_at(&self, level: usize, ip: IVec3) -> bool {
        let l = &self.levels[level];
        let bv = l.box_chunks * CHUNK_VOXELS;
        if ip.cmplt(IVec3::ZERO).any() || ip.cmpge(IVec3::splat(bv)).any() {
            return false;
        }
        let e = self.clip(level, ip >> 8);
        if e == CLIP_NOT_LOADED || e == CLIP_EMPTY {
            return false;
        }
        if is_solid_ref(e) {
            return true;
        }
        let chunk = (e - 2) as usize;
        let s: IVec3 = (ip >> 6) & IVec3::splat(3);
        let si = cell64(s.x as u32, s.y as u32, s.z as u32) as usize;
        let sr = self.sink.chunk[chunk * CHUNK_WORDS + 2 + si];
        if is_empty_ref(sr) {
            return false;
        }
        if is_solid_ref(sr) {
            return true;
        }
        let b: IVec3 = (ip >> 3) & IVec3::splat(7);
        let bi = cell512(b.x as u32, b.y as u32, b.z as u32) as usize;
        let br = self.sink.sector[ref_index(sr) as usize * SECTOR_WORDS + 16 + bi];
        if is_empty_ref(br) {
            return false;
        }
        if is_solid_ref(br) {
            return true;
        }
        let v = ip & IVec3::splat(7);
        let vi = cell512(v.x as u32, v.y as u32, v.z as u32) as usize;
        self.sink.brick[ref_index(br) as usize * BRICK_WORDS + (vi >> 5)] >> (vi & 31) & 1 != 0
    }

    fn margin(&self, level: usize, p: &RayParams) -> f32 {
        if p.crossfade && level + 1 < self.levels.len() {
            p.noise * CROSSFADE * 0.5 * (self.levels[level].box_chunks * CHUNK_VOXELS) as f32
        } else {
            0.0
        }
    }

    fn lod_limit(&self, level: usize, p: &RayParams) -> f32 {
        if !p.cone_lod || p.cone_slope <= 0.0 || level + 1 >= self.levels.len() {
            return f32::MAX;
        }
        (2.0 * self.levels[level].voxel_size - p.cone0) / p.cone_slope
    }

    fn inside(&self, level: usize, o_rel: Vec3, t: f32, d: Vec3, m: f32) -> bool {
        let l = &self.levels[level];
        let p = Vec3::from(l.cam_local) + (o_rel + d * t) / l.voxel_size;
        let bv = (l.box_chunks * CHUNK_VOXELS) as f32;
        l.box_chunks > 0 && p.cmpge(Vec3::splat(m)).all() && p.cmplt(Vec3::splat(bv - m)).all()
    }

    /// Trace a ray. `o_rel` is the origin relative to the camera in metres,
    /// `d` a unit direction, `t0`/`t_max` in metres.
    pub fn trace(&self, o_rel: Vec3, d: Vec3, t0: f32, t_max: f32, start_level: usize, p: &RayParams) -> Hit {
        let n = self.levels.len();
        let mut t = t0;
        let mut steps = 0u32;
        let mut level = start_level;
        // Finest level that contains the start point and allows this cone.
        while level < n && (!self.inside(level, o_rel, t, d, self.margin(level, p)) || t > self.lod_limit(level, p)) {
            level += 1;
        }
        let mut fallback = false;
        while level < n {
            let limit = t_max.min(self.lod_limit(level, p));
            t = t.max(p.bias * self.levels[level].voxel_size);
            match self.walk(level, o_rel, d, t, limit, p, &mut steps) {
                Walk::Hit(mut h) => {
                    h.fallback = fallback;
                    return h;
                }
                Walk::Exit(te) => t = te,
                Walk::NotLoaded(te) => {
                    t = te;
                    fallback = true;
                }
            }
            if t >= t_max || steps >= p.max_steps {
                break;
            }
            level += 1;
        }
        Hit {
            hit: false,
            t,
            level: n as u32,
            face: 7,
            steps,
            fallback,
            ..Default::default()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(&self, level: usize, o_rel: Vec3, d: Vec3, t_enter: f32, t_limit: f32, p: &RayParams, steps: &mut u32) -> Walk {
        let l = &self.levels[level];
        let vs = l.voxel_size;
        let o = Vec3::from(l.cam_local) + o_rel / vs;
        let m = self.margin(level, p);
        let bv = (l.box_chunks * CHUNK_VOXELS) as f32;
        let tiny = Vec3::select(d.cmplt(Vec3::ZERO), Vec3::splat(-1e-8), Vec3::splat(1e-8));
        let dd = Vec3::select(d.abs().cmplt(Vec3::splat(1e-8)), tiny, d);
        let inv = Vec3::ONE / dd;
        let pos = dd.cmpgt(Vec3::ZERO);
        let mut t = t_enter / vs + 1e-4;
        let tl = t_limit / vs;
        let mut ip = (o + dd * t).floor().as_ivec3();
        // If the first cell is already solid, its face is the one the ray
        // crossed last to get into it (mirrors world.wgsl).
        let mut axis = {
            let lo = ip.as_vec3();
            let te = (Vec3::select(pos, lo, lo + 1.0) - o) * inv;
            if te.x >= te.y && te.x >= te.z {
                0
            } else if te.y >= te.z {
                1
            } else {
                2
            }
        };
        let hint_max = box_hint_max();
        let hint_min = box_hint_min();
        let hint_exact = box_hint_exact();
        loop {
            if *steps >= p.max_steps {
                return Walk::Exit(t * vs);
            }
            *steps += 1;
            let pf = o + dd * t;
            if t > tl || pf.cmplt(Vec3::splat(m)).any() || pf.cmpge(Vec3::splat(bv - m)).any() {
                return Walk::Exit(t * vs);
            }
            if dd.y > 0.0 && pf.y >= l.top as f32 {
                // Going up above everything in this level: straight to its exit.
                let tb = (Vec3::select(pos, Vec3::splat(bv - m), Vec3::splat(m)) - o) * inv;
                return Walk::Exit(tb.min_element().min(tl).max(t) * vs);
            }
            let cone = (p.cone0 + p.cone_slope * t * vs) / vs; // in voxels
            // Cell the ray is in, and how big a cell is empty around it.
            let lc = ip >> 8;
            let e = self.clip(level, lc);
            let mut size = 256;
            let mut solid: Option<u32> = None;
            let mut hit_brick: Option<(u32, u32)> = None;
            // The empty cell's own reference word (box hint), when it has one.
            let mut hint = REF_EMPTY;
            'desc: {
                if e == CLIP_NOT_LOADED {
                    return Walk::NotLoaded(t * vs);
                }
                if e == CLIP_EMPTY {
                    break 'desc;
                }
                if is_solid_ref(e) {
                    solid = Some(e & 0xffff);
                    break 'desc;
                }
                let chunk = (e - 2) as usize;
                let s: IVec3 = (ip >> 6) & IVec3::splat(3);
                let si = cell64(s.x as u32, s.y as u32, s.z as u32) as usize;
                if group2_empty(&self.sink.chunk[chunk * CHUNK_WORDS..], s >> 1) {
                    size = 128;
                    hint = self.sink.chunk[chunk * CHUNK_WORDS + 2 + si];
                    break 'desc;
                }
                if self.sink.chunk[chunk * CHUNK_WORDS + (si >> 5)] >> (si & 31) & 1 == 0 {
                    size = 64;
                    hint = self.sink.chunk[chunk * CHUNK_WORDS + 2 + si];
                    break 'desc;
                }
                if p.beam && 256.0 <= cone {
                    return Walk::Hit(self.beam_hit(t, vs, level, *steps));
                }
                let sr = self.sink.chunk[chunk * CHUNK_WORDS + 2 + si];
                if is_solid_ref(sr) {
                    solid = Some(sr & 0xffff);
                    break 'desc;
                }
                let sector = ref_index(sr) as usize;
                let b: IVec3 = (ip >> 3) & IVec3::splat(7);
                let bi = cell512(b.x as u32, b.y as u32, b.z as u32) as usize;
                hint = self.sink.sector[sector * SECTOR_WORDS + 16 + bi];
                if summary_empty(sr, b >> 2) {
                    size = 32;
                    break 'desc;
                }
                if pair_empty(&self.sink.sector[sector * SECTOR_WORDS..], b) {
                    size = 16;
                    break 'desc;
                }
                if self.sink.sector[sector * SECTOR_WORDS + (bi >> 5)] >> (bi & 31) & 1 == 0 {
                    size = 8;
                    break 'desc;
                }
                hint = REF_EMPTY;
                if p.beam && 64.0 <= cone {
                    return Walk::Hit(self.beam_hit(t, vs, level, *steps));
                }
                let br = self.sink.sector[sector * SECTOR_WORDS + 16 + bi];
                if is_solid_ref(br) {
                    solid = Some(br & 0xffff);
                    break 'desc;
                }
                if p.beam && 8.0 <= cone {
                    return Walk::Hit(self.beam_hit(t, vs, level, *steps));
                }
                let brick = ref_index(br);
                let v = ip & IVec3::splat(7);
                let vi = cell512(v.x as u32, v.y as u32, v.z as u32);
                if summary_empty(br, v >> 2) {
                    size = 4;
                    break 'desc;
                }
                if pair_empty(&self.sink.brick[brick as usize * BRICK_WORDS..], v) {
                    size = 2;
                    break 'desc;
                }
                if self.sink.brick[brick as usize * BRICK_WORDS + (vi >> 5) as usize] >> (vi & 31) & 1 == 0 {
                    size = 1;
                    break 'desc;
                }
                hit_brick = Some((brick, vi));
            }
            if solid.is_some() || hit_brick.is_some() {
                let material = match (solid, hit_brick) {
                    (Some(m), _) => m,
                    (None, Some((b, v))) => self.material(b, v),
                    _ => unreachable!(),
                };
                let face = axis as u32 * 2 + if pos.test(axis) { 1 } else { 0 };
                return Walk::Hit(Hit {
                    hit: true,
                    t: (t - 1e-4).max(0.0) * vs,
                    level: level as u32,
                    face,
                    material,
                    voxel: ip,
                    steps: *steps,
                    fallback: false,
                });
            }
            // Leave the empty cell.
            STEP_STATS.with(|st| {
                let class = match size {
                    256 => 0,
                    128 => 1,
                    64 => 2,
                    32 => 3,
                    16 => 4,
                    8 => 5,
                    4 => 6,
                    2 => 7,
                    _ => 8,
                };
                st.borrow_mut()[level.min(7)][class] += 1;
            });
            let exit = |lo: IVec3, hi: IVec3| {
                let bound = Vec3::select(pos, hi.as_vec3(), lo.as_vec3());
                let tx = (bound - o) * inv;
                if tx.x <= tx.y && tx.x <= tx.z {
                    (tx.x, 0)
                } else if tx.y <= tx.z {
                    (tx.y, 1)
                } else {
                    (tx.z, 2)
                }
            };
            let mut lo = ip & IVec3::splat(!(size - 1));
            let mut hi = lo + IVec3::splat(size);
            let (mut te, mut ax) = exit(lo, hi);
            if size <= hint_max
                && size >= hint_min
                && let Some((blo, bhi)) = voxel_core::hints::hint_box(hint)
            {
                // The box (chunk bricks) holds the aligned cell.
                let c0 = lc << 8;
                let blo = c0 + (IVec3::from_array(blo) << 3);
                let bhi = c0 + ((IVec3::from_array(bhi) + 1) << 3);
                let (tb, ab) = exit(blo, bhi);
                // A box step is the same as the cell steps it replaces only
                // if none of those would have left the level (loop head):
                // true when the box's exit point is within the level's reach.
                let inside = |q: Vec3| q.cmpge(Vec3::splat(m)).all() && q.cmplt(Vec3::splat(bv - m)).all();
                if !hint_exact || (tb <= tl && inside(o + dd * tb.max(t))) {
                    (lo, hi, te, ax) = (blo, bhi, tb, ab);
                } else {
                    // Otherwise go to just short of the level's reach,
                    // inside the box, and leave by cell steps from there.
                    let tm = (Vec3::select(pos, Vec3::splat(bv - m), Vec3::splat(m)) - o) * inv;
                    let tj = tl.min(tm.min_element()) - 0.05;
                    let pj = o + dd * tj;
                    if tj > te + size as f32 && inside(pj) && !(dd.y > 0.0 && pj.y >= l.top as f32) {
                        t = tj;
                        ip = pj.floor().as_ivec3().clamp(blo, bhi - 1);
                        continue;
                    }
                }
            }
            t = te.max(t);
            axis = ax;
            let pf = o + dd * t;
            // Cell coordinates only move forward along the ray: clamp the
            // rounded position so a corner can't send us back a cell.
            let prev = ip;
            ip = pf.floor().as_ivec3();
            ip = IVec3::select(pos, ip.max(prev), ip.min(prev));
            let next = if pos.test(ax) { hi[ax] } else { lo[ax] - 1 };
            ip[ax] = next;
        }
    }

    fn beam_hit(&self, t: f32, vs: f32, level: usize, steps: u32) -> Hit {
        Hit {
            hit: true,
            t: t * vs,
            level: level as u32,
            face: 7,
            material: 0,
            voxel: IVec3::ZERO,
            steps,
            fallback: false,
        }
    }
}

/// Is the 4x4x4 block `h` (each axis 0 or 1) of a 512-bit mask empty?
/// Bit index x + 8y + 64z, 16 words.
pub fn block4_empty(words: &[u32], h: IVec3) -> bool {
    let m = 0x0F0F_0F0Fu32 << (4 * h.x as u32);
    let w = (h.z * 8 + h.y) as usize;
    (words[w] | words[w + 2] | words[w + 4] | words[w + 6]) & m == 0
}

/// Is the aligned 2x2x2 group holding cell `c` (0..8 per axis) of a 512-bit
/// mask (bit x + 8y + 64z) empty? Two words: z slices z0 and z0 + 1.
pub fn pair_empty(words: &[u32], c: IVec3) -> bool {
    let (x0, y0, z0) = ((c.x & !1) as u32, (c.y & !1) as u32, (c.z & !1) as u32);
    let m = 0x0303u32 << (x0 + 8 * (y0 & 3));
    let w = ((y0 >> 2) + 2 * z0) as usize;
    (words[w] | words[w + 2]) & m == 0
}

/// Is the 4x4x4 block `h` of a stored child empty, by its reference's
/// summary bits? (Same answer as `block4_empty` on the child's mask.)
pub fn summary_empty(r: u32, h: IVec3) -> bool {
    ref_summary(r) >> (h.x + 2 * h.y + 4 * h.z) & 1 == 0
}

/// Is the 2x2x2 sector group `h` of a chunk's 64-bit mask empty?
/// Bit index x + 4y + 16z, 2 words.
pub fn group2_empty(words: &[u32], h: IVec3) -> bool {
    let row = 0x3u32 << (2 * h.x as u32);
    let m = ((row | (row << 4)) << (8 * h.y as u32)).wrapping_mul(0x10001);
    words[h.z as usize] & m == 0
}

/// Face index to normal.
pub fn face_normal(face: u32) -> Vec3 {
    // Face = axis * 2 + (ray went positive). The surface faces against the ray.
    let axis = (face / 2) as usize;
    let mut n = Vec3::ZERO;
    if axis < 3 {
        n[axis] = if face & 1 == 1 { -1.0 } else { 1.0 };
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DVec3, Vec3};
    use std::sync::Arc;
    use voxel_core::{Preset, Settings, WorldPos};
    use voxel_gen::{EditList, Scene, make_source};
    use voxel_stream::{ClipLayout, Streamer, StreamerConfig};

    fn world(scene: Scene, levels: u32) -> (Streamer, CpuSink, WorldPos) {
        let s = Settings::preset(Preset::M1);
        let layout = ClipLayout::new(levels, s.level_box_chunks, s.clip_table_chunks);
        let pools = PoolLayout::from_settings(&s, 0.6);
        let mut sink = CpuSink::new(&pools, layout.levels, layout.table as u32);
        let src = make_source(scene, 1, Arc::new(EditList::default()));
        let cam = WorldPos::from_metres(src.spawn_point());
        let cfg = StreamerConfig {
            layout,
            pools,
            workers: 0,
            upload_budget_bytes: u64::MAX,
            backlog_bytes: 1 << 30,
        };
        let mut st = Streamer::new(cfg, src);
        st.update(cam, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        (st, sink, cam)
    }

    fn levels(st: &Streamer, cam: WorldPos) -> Vec<LevelGpu> {
        st.boxes()
            .iter()
            .zip(st.level_tops())
            .map(|(b, top)| LevelGpu {
                top: voxel_stream::gpu_layout::box_relative_top(b, top),
                ..level_gpu(b, cam.to_metres(), st.layout().table)
            })
            .collect()
    }

    /// Brute force: march in tiny steps and test `solid_at` on level 0.
    fn brute(w: &World, o: Vec3, d: Vec3, t_max: f32) -> Option<f32> {
        let l = &w.levels[0];
        let mut t = 0.0;
        while t < t_max {
            let p = Vec3::from(l.cam_local) + (o + d * t) / l.voxel_size;
            if w.solid_at(0, p.floor().as_ivec3()) {
                return Some(t);
            }
            t += 0.004;
        }
        None
    }

    #[test]
    fn matches_brute_force_on_level0() {
        let (st, sink, cam) = world(Scene::Forest, 2);
        let lv = levels(&st, cam);
        let w = World {
            sink: &sink,
            pools: st.pool_layout(),
            levels: &lv,
            table: st.layout().table,
        };
        let p = RayParams {
            max_steps: 100_000,
            ..Default::default()
        };
        let mut checked = 0;
        for i in 0..200 {
            let a = i as f32 * 0.61;
            let d = Vec3::new(a.cos(), -0.15 - 0.6 * ((i * 7 % 13) as f32 / 13.0), a.sin()).normalize();
            let h = w.trace(Vec3::ZERO, d, 0.0, 30.0, 0, &p);
            let b = brute(&w, Vec3::ZERO, d, 30.0);
            match (h.hit && h.level == 0, b) {
                (true, Some(tb)) => {
                    assert!((h.t - tb).abs() < 0.02, "ray {i}: trace {} brute {tb}", h.t);
                    checked += 1;
                }
                (false, None) => {}
                (hit, b) => panic!("ray {i}: trace hit={hit} level {} t {}, brute {b:?}", h.level, h.t),
            }
        }
        assert!(checked > 100, "only {checked} rays hit");
    }

    #[test]
    fn no_holes_between_levels() {
        for scene in [Scene::Terrain, Scene::City] {
            let (st, sink, cam) = world(scene, 5);
            let lv = levels(&st, cam);
            let w = World {
                sink: &sink,
                pools: st.pool_layout(),
                levels: &lv,
                table: st.layout().table,
            };
            let mut holes = 0;
            let mut rays = 0;
            for i in 0..2000 {
                let a = i as f32 * 0.0937;
                let d = Vec3::new(a.cos(), -0.02 - 0.3 * ((i % 17) as f32 / 17.0), a.sin()).normalize();
                let fancy = RayParams {
                    max_steps: 4096,
                    crossfade: true,
                    cone_lod: true,
                    cone0: 0.0,
                    cone_slope: 0.0012,
                    noise: (i % 16) as f32 / 16.0,
                    beam: false,
                    bias: 0.0,
                };
                let plain = RayParams {
                    crossfade: false,
                    cone_lod: false,
                    ..fancy
                };
                let a = w.trace(Vec3::ZERO, d, 0.0, 1e5, 0, &fancy);
                let b = w.trace(Vec3::ZERO, d, 0.0, 1e5, 0, &plain);
                rays += 1;
                if !a.hit && b.hit {
                    eprintln!("{scene} ray {i}: fancy {a:?} plain {b:?}");
                    holes += 1;
                }
            }
            assert_eq!(holes, 0, "{scene}: {holes} of {rays} rays show sky where a level has a surface");
        }
    }

    #[test]
    fn block_masks_match_bit_tests() {
        for seed in 0..64u32 {
            let words: Vec<u32> = (0..16)
                .map(|i| voxel_core::hash::hash_u32(seed * 31 + i) & voxel_core::hash::hash_u32(seed + 99 * i) & 0x0101_0000)
                .collect();
            for z in 0..8 {
                for y in 0..8 {
                    for x in 0..8 {
                        let c = IVec3::new(x, y, z);
                        let g = c & IVec3::splat(!1);
                        let mut any = false;
                        for dz in 0..2 {
                            for dy in 0..2 {
                                for dx in 0..2 {
                                    let q = g + IVec3::new(dx, dy, dz);
                                    let i = cell512(q.x as u32, q.y as u32, q.z as u32) as usize;
                                    any |= words[i >> 5] >> (i & 31) & 1 != 0;
                                }
                            }
                        }
                        assert_eq!(pair_empty(&words, c), !any);
                    }
                }
            }
            for hz in 0..2 {
                for hy in 0..2 {
                    for hx in 0..2 {
                        let h = IVec3::new(hx, hy, hz);
                        let mut any = false;
                        for z in 0..4 {
                            for y in 0..4 {
                                for x in 0..4 {
                                    let c = h * 4 + IVec3::new(x, y, z);
                                    let i = cell512(c.x as u32, c.y as u32, c.z as u32) as usize;
                                    any |= words[i >> 5] >> (i & 31) & 1 != 0;
                                }
                            }
                        }
                        assert_eq!(block4_empty(&words, h), !any);
                        assert_eq!(summary_empty(child_ref(1, mask_summary(&words)), h), !any);
                        let mut any2 = false;
                        for z in 0..2 {
                            for y in 0..2 {
                                for x in 0..2 {
                                    let c = h * 2 + IVec3::new(x, y, z);
                                    let i = cell64(c.x as u32, c.y as u32, c.z as u32) as usize;
                                    any2 |= words[i >> 5] >> (i & 31) & 1 != 0;
                                }
                            }
                        }
                        assert_eq!(group2_empty(&words, h), !any2);
                    }
                }
            }
        }
    }

    #[test]
    fn faces_point_back_at_the_ray() {
        let (st, sink, cam) = world(Scene::Terrain, 2);
        let lv = levels(&st, cam);
        let w = World {
            sink: &sink,
            pools: st.pool_layout(),
            levels: &lv,
            table: st.layout().table,
        };
        let h = w.trace(
            Vec3::ZERO,
            Vec3::new(0.0, -1.0, 0.0),
            0.0,
            100.0,
            0,
            &RayParams {
                max_steps: 1000,
                ..Default::default()
            },
        );
        assert!(h.hit);
        assert_eq!(face_normal(h.face), Vec3::Y);
        let _ = DVec3::ZERO;
    }
}
