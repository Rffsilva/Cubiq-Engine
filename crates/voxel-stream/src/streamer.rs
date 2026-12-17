//! The clipmap manager: decides which chunks each level wants, runs
//! generation on worker threads by priority, uploads finished chunks within
//! a per-frame budget and evicts what falls out of range.

use glam::{DVec3, IVec3, Vec3};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use voxel_core::coords::{CHUNK_VOXELS, chunk_size};
use voxel_core::format::*;
use voxel_core::{ChunkCoord, LevelIndex, WorldPos};
use voxel_gen::{ChunkSource, Region};

use crate::clipmap::{ClipLayout, LevelBox};
use crate::pools::{Allocation, PoolLayout, PoolUsage, Pools};
use crate::sink::{GpuSink, PoolId};

#[derive(Clone, Debug)]
pub struct StreamerConfig {
    pub layout: ClipLayout,
    pub pools: PoolLayout,
    /// 0 runs generation inline on the calling thread (tests, CPU tools).
    pub workers: usize,
    pub upload_budget_bytes: u64,
    pub backlog_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Waiting for (re)generation; may still show older data.
    Queued,
    /// Clip entry holds final data (empty, solid or a chunk record).
    Visible,
    /// A pool was full when it arrived.
    Starved,
}

struct Entry {
    slot: u32,
    stamp: u64,
    state: State,
    alloc: Option<Allocation>,
    /// One past the highest level-voxel row that may hold solid voxels
    /// (absolute y); i32::MIN when empty. Conservative (chunk top) until
    /// the chunk's data is visible.
    top: i32,
}

#[derive(Clone, Copy, Debug)]
struct Job {
    level: LevelIndex,
    chunk: IVec3,
    stamp: u64,
    score: f32,
}

struct Done {
    level: LevelIndex,
    chunk: IVec3,
    stamp: u64,
    data: ChunkData,
    bytes: u64,
    gen_ms: f32,
}

struct Shared {
    queue: Mutex<Vec<Job>>,
    cv: Condvar,
    stop: AtomicBool,
    backlog: AtomicU64,
    backlog_limit: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct StreamStats {
    pub queued: usize,
    pub waiting_upload: usize,
    pub chunks_mixed: usize,
    pub chunks_empty_or_solid: usize,
    pub chunks_starved: usize,
    pub uploaded_bytes_frame: u64,
    pub uploaded_chunks_frame: u32,
    pub uploaded_chunks_total: u64,
    pub uploaded_bytes_total: u64,
    pub generated_total: u64,
    pub discarded_total: u64,
    pub pool_full_events: u64,
    pub level0_shrink: i32,
    /// Share of level-0 chunks within 24 m of the camera that are loaded.
    pub level0_coverage_24m: f64,
    /// Mean worker time per generated chunk, ms.
    pub gen_ms_mean: f64,
    pub pools: PoolUsage,
    /// Chunks waiting per level.
    pub queued_per_level: Vec<usize>,
}

pub struct Streamer {
    cfg: StreamerConfig,
    source: Arc<dyn ChunkSource>,
    pools: Pools,
    entries: Vec<HashMap<IVec3, Entry>>,
    slot_owner: Vec<Vec<Option<IVec3>>>,
    boxes: Vec<Option<LevelBox>>,
    shared: Arc<Shared>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    workers: Vec<JoinHandle<()>>,
    ready: VecDeque<Done>,
    next_gen: u64,
    stats: StreamStats,
    gen_ms_sum: f64,
    shrink_calm_s: f64,
    last_cam: Option<WorldPos>,
    /// (level, chunk) of every change the GPU may see since `take_changed`.
    log: ChangeLog,
}

struct ChangeLog {
    list: Vec<(u32, IVec3)>,
    /// Too many changes to list (or unknown): `take_changed` gives None.
    all: bool,
}

impl ChangeLog {
    fn note(&mut self, level: usize, c: IVec3) {
        if self.all {
            return;
        }
        if self.list.len() >= CHANGED_CAP {
            self.all = true;
            self.list.clear();
        } else {
            self.list.push((level as u32, c));
        }
    }
}

/// More recorded changes than this and we stop listing them.
const CHANGED_CAP: usize = 1 << 15;

fn chunk_center(level: LevelIndex, c: IVec3) -> DVec3 {
    (c.as_dvec3() + DVec3::splat(0.5)) * chunk_size(level)
}

impl Streamer {
    pub fn new(cfg: StreamerConfig, source: Arc<dyn ChunkSource>) -> Self {
        let levels = cfg.layout.levels as usize;
        let slots = cfg.layout.slots_per_level() as usize;
        let shared = Arc::new(Shared {
            queue: Mutex::new(Vec::new()),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            backlog: AtomicU64::new(0),
            backlog_limit: cfg.backlog_bytes,
        });
        let (tx, rx) = channel();
        let mut workers = Vec::new();
        for i in 0..cfg.workers {
            let shared = shared.clone();
            let source = source.clone();
            let tx = tx.clone();
            workers.push(
                std::thread::Builder::new()
                    .name(format!("voxel-stamp-{i}"))
                    .spawn(move || worker(shared, source, tx))
                    .expect("spawn worker"),
            );
        }
        Self {
            pools: Pools::new(cfg.pools.clone()),
            entries: (0..levels).map(|_| HashMap::new()).collect(),
            slot_owner: vec![vec![None; slots]; levels],
            boxes: vec![None; levels],
            cfg,
            source,
            shared,
            tx,
            rx,
            workers,
            ready: VecDeque::new(),
            next_gen: 1,
            stats: StreamStats::default(),
            gen_ms_sum: 0.0,
            shrink_calm_s: 0.0,
            last_cam: None,
            log: ChangeLog {
                list: Vec::new(),
                all: true,
            },
        }
    }

    /// Drain the chunks whose GPU-visible content (or level coverage)
    /// changed since the last call, as (level, chunk on that level's grid).
    /// None: everything may have changed (start, reset, too many).
    pub fn take_changed(&mut self) -> Option<Vec<(u32, IVec3)>> {
        let all = std::mem::take(&mut self.log.all);
        let list = std::mem::take(&mut self.log.list);
        if all { None } else { Some(list) }
    }

    pub fn layout(&self) -> &ClipLayout {
        &self.cfg.layout
    }

    pub fn pool_layout(&self) -> &PoolLayout {
        &self.cfg.pools
    }

    pub fn source(&self) -> &Arc<dyn ChunkSource> {
        &self.source
    }

    /// Current box of every level (level 0 may be shrunk).
    pub fn boxes(&self) -> Vec<LevelBox> {
        self.boxes
            .iter()
            .enumerate()
            .map(|(l, b)| {
                b.unwrap_or(LevelBox {
                    level: l as LevelIndex,
                    min: IVec3::ZERO,
                    size: 0,
                })
            })
            .collect()
    }

    pub fn stats(&self) -> &StreamStats {
        &self.stats
    }

    fn next_stamp(&mut self) -> u64 {
        self.next_gen += 1;
        self.next_gen
    }

    fn evict(&mut self, level: usize, c: IVec3, sink: &mut dyn GpuSink) {
        if let Some(e) = self.entries[level].remove(&c) {
            if let Some(a) = &e.alloc {
                self.pools.free(a);
            }
            if self.slot_owner[level][e.slot as usize] == Some(c) {
                self.slot_owner[level][e.slot as usize] = None;
                sink.write_clip(level as u32, e.slot, CLIP_NOT_LOADED);
                self.log.note(level, c);
            }
        }
    }

    fn want(&mut self, level: usize, c: IVec3, sink: &mut dyn GpuSink, jobs: &mut Vec<Job>) {
        let slot = self.cfg.layout.slot(ChunkCoord(c.to_array()));
        if let Some(prev) = self.slot_owner[level][slot as usize]
            && prev != c
        {
            self.evict(level, prev, sink);
        }
        self.slot_owner[level][slot as usize] = Some(c);
        let stamp = self.next_stamp();
        let mut e = Entry {
            slot,
            stamp,
            state: State::Queued,
            alloc: None,
            top: (c.y + 1) * CHUNK_VOXELS,
        };
        match self.source.classify(level as LevelIndex, ChunkCoord(c.to_array())) {
            Region::Empty => {
                e.state = State::Visible;
                e.top = i32::MIN;
                sink.write_clip(level as u32, slot, CLIP_EMPTY);
                self.log.note(level, c);
            }
            Region::Solid(m) => {
                e.state = State::Visible;
                sink.write_clip(level as u32, slot, solid_ref(m));
                self.log.note(level, c);
            }
            Region::Mixed => {
                sink.write_clip(level as u32, slot, CLIP_NOT_LOADED);
                self.log.note(level, c);
                jobs.push(Job {
                    level: level as LevelIndex,
                    chunk: c,
                    stamp,
                    score: 0.0,
                });
            }
        }
        self.entries[level].insert(c, e);
    }

    /// One frame of streaming. `velocity` in m/s, `forward` unit view
    /// direction; both only steer priorities.
    pub fn update(&mut self, cam: WorldPos, velocity: Vec3, forward: Vec3, dt: f64, sink: &mut dyn GpuSink) {
        let levels = self.cfg.layout.levels as usize;
        let margin = self.cfg.layout.margin();
        let mut jobs = Vec::new();
        self.adjust_shrink(dt);
        for level in 0..levels {
            let mut b = self.cfg.layout.level_box(level as LevelIndex, cam);
            if level == 0 && self.stats.level0_shrink > 0 {
                let s = self.stats.level0_shrink;
                b.min += IVec3::splat(s);
                b.size -= 2 * s;
            }
            if self.boxes[level] == Some(b) {
                continue;
            }
            // The region a level covers changes with its box: chunks that
            // enter or leave it switch between this level and a coarser one.
            match self.boxes[level] {
                Some(old) if old.size == b.size => {
                    for c in old.chunks().filter(|&c| !b.contains(c)).chain(b.chunks().filter(|&c| !old.contains(c))) {
                        self.log.note(level, c);
                    }
                }
                _ => self.log.all = true,
            }
            self.boxes[level] = Some(b);
            let stale: Vec<IVec3> = self.entries[level]
                .keys()
                .copied()
                .filter(|&c| !b.contains_with_margin(c, if level == 0 { 0 } else { margin }))
                .collect();
            for c in stale {
                self.evict(level, c, sink);
            }
            for c in b.chunks().collect::<Vec<_>>() {
                if !self.entries[level].contains_key(&c) {
                    self.want(level, c, sink, &mut jobs);
                }
            }
        }
        self.retry_starved(&mut jobs);
        self.schedule(cam, velocity, forward, jobs);
        if self.cfg.workers == 0 {
            self.run_inline(usize::MAX);
        }
        self.upload(sink);
        self.last_cam = Some(cam);
        self.refresh_stats(cam);
    }

    fn adjust_shrink(&mut self, dt: f64) {
        if self.stats.level0_shrink > 0 {
            if self.pools.fill() < 0.8 {
                self.shrink_calm_s += dt;
                if self.shrink_calm_s > 4.0 {
                    self.stats.level0_shrink -= 1;
                    self.shrink_calm_s = 0.0;
                }
            } else {
                self.shrink_calm_s = 0.0;
            }
        }
    }

    fn retry_starved(&mut self, jobs: &mut Vec<Job>) {
        if self.pools.fill() > 0.9 {
            return;
        }
        let mut n = 0;
        for level in 0..self.entries.len() {
            let starved: Vec<IVec3> = self.entries[level]
                .iter()
                .filter(|(_, e)| e.state == State::Starved)
                .map(|(c, _)| *c)
                .collect();
            for c in starved {
                if n >= 16 {
                    return;
                }
                let stamp = self.next_stamp();
                let e = self.entries[level].get_mut(&c).unwrap();
                e.stamp = stamp;
                e.state = State::Queued;
                jobs.push(Job {
                    level: level as LevelIndex,
                    chunk: c,
                    stamp,
                    score: 0.0,
                });
                n += 1;
            }
        }
    }

    fn score(&self, cam_m: DVec3, velocity: Vec3, forward: Vec3, level: LevelIndex, c: IVec3) -> f32 {
        let size = chunk_size(level);
        let predicted = cam_m + velocity.as_dvec3() * 0.5;
        let center = chunk_center(level, c);
        let mut d = ((center - predicted).length() / size) as f32;
        let dir = (center - cam_m).as_vec3();
        if d < 1.5 || dir.normalize_or_zero().dot(forward) > 0.5 {
            d *= 0.5;
        }
        // Full detail next to the camera first: the level-0 chunks around
        // it (what the near-detail checks measure), before any coarse level.
        if level == 0 {
            let lo = center - DVec3::splat(size * 0.5);
            let near = |p: DVec3| (p.clamp(lo, lo + DVec3::splat(size)) - p).length() <= NEAR_DETAIL_M;
            // Where the camera is, and where it will be (moving fast).
            if near(cam_m) || near(predicted) {
                d -= 100.0;
            }
        }
        d - level as f32 * 0.01
    }

    fn schedule(&mut self, cam: WorldPos, velocity: Vec3, forward: Vec3, new_jobs: Vec<Job>) {
        let cam_m = cam.to_metres();
        let mut q = self.shared.queue.lock().unwrap();
        q.extend(new_jobs);
        // Drop jobs that are no longer wanted, refresh the rest.
        q.retain(|j| self.entries[j.level as usize].get(&j.chunk).is_some_and(|e| e.stamp == j.stamp));
        for j in q.iter_mut() {
            j.score = self.score(cam_m, velocity, forward, j.level, j.chunk);
        }
        self.stats.queued = q.len();
        drop(q);
        self.shared.cv.notify_all();
    }

    fn take_best(q: &mut Vec<Job>) -> Option<Job> {
        let (i, _) = q.iter().enumerate().min_by(|a, b| a.1.score.total_cmp(&b.1.score))?;
        Some(q.swap_remove(i))
    }

    /// Run up to `max` jobs on this thread (inline mode, or to finish a
    /// load synchronously).
    pub fn run_inline(&mut self, max: usize) {
        for _ in 0..max {
            let job = {
                let mut q = self.shared.queue.lock().unwrap();
                Self::take_best(&mut q)
            };
            let Some(job) = job else { break };
            let t = Instant::now();
            let data = self.source.generate(job.level, ChunkCoord(job.chunk.to_array()));
            let bytes = payload_bytes(&data);
            self.shared.backlog.fetch_add(bytes, Ordering::AcqRel);
            let _ = self.tx.send(Done {
                level: job.level,
                chunk: job.chunk,
                stamp: job.stamp,
                data,
                bytes,
                gen_ms: t.elapsed().as_secs_f32() * 1e3,
            });
        }
    }

    fn upload(&mut self, sink: &mut dyn GpuSink) {
        while let Ok(d) = self.rx.try_recv() {
            self.stats.generated_total += 1;
            self.gen_ms_sum += d.gen_ms as f64;
            self.ready.push_back(d);
        }
        let mut bytes = 0u64;
        let mut chunks = 0u32;
        while bytes < self.cfg.upload_budget_bytes {
            let Some(d) = self.ready.pop_front() else { break };
            self.shared.backlog.fetch_sub(d.bytes, Ordering::AcqRel);
            let level = d.level as usize;
            let Some(e) = self.entries[level].get(&d.chunk) else {
                self.stats.discarded_total += 1;
                continue;
            };
            if e.stamp != d.stamp {
                self.stats.discarded_total += 1;
                continue;
            }
            let slot = e.slot;
            let value = match d.data {
                ChunkData::Empty => Some((CLIP_EMPTY, None, i32::MIN)),
                ChunkData::Solid(m) => Some((solid_ref(m), None, (d.chunk.y + 1) * CHUNK_VOXELS)),
                ChunkData::Mixed(p) => {
                    let blocks = [
                        p.block_count(MatKind::Bits2),
                        p.block_count(MatKind::Bits4),
                        p.block_count(MatKind::Raw16),
                    ];
                    match self.pools.alloc(1, p.sector_count(), p.brick_count(), blocks) {
                        Some(a) => {
                            bytes += write_payload(&self.pools, &a, &p, sink);
                            Some((a.chunk[0] + 2, Some(a), d.chunk.y * CHUNK_VOXELS + p.top_voxel()))
                        }
                        None => {
                            self.stats.pool_full_events += 1;
                            let s = &mut self.stats.level0_shrink;
                            *s = (*s + 1).min(self.cfg.layout.box_chunks / 2 - 1);
                            self.shrink_calm_s = 0.0;
                            None
                        }
                    }
                }
            };
            let e = self.entries[level].get_mut(&d.chunk).unwrap();
            match value {
                Some((v, alloc, top)) => {
                    e.top = top;
                    sink.write_clip(level as u32, slot, v);
                    self.log.note(level, d.chunk);
                    bytes += 4;
                    if let Some(old) = std::mem::replace(&mut e.alloc, alloc) {
                        self.pools.free(&old);
                    }
                    e.state = State::Visible;
                    chunks += 1;
                }
                None => e.state = State::Starved,
            }
        }
        self.stats.uploaded_bytes_frame = bytes;
        self.stats.uploaded_chunks_frame = chunks;
        self.stats.uploaded_bytes_total += bytes;
        self.stats.uploaded_chunks_total += chunks as u64;
        self.shared.cv.notify_all();
    }

    fn refresh_stats(&mut self, cam: WorldPos) {
        let s = &mut self.stats;
        s.waiting_upload = self.ready.len();
        s.chunks_mixed = self.entries.iter().flat_map(|m| m.values()).filter(|e| e.alloc.is_some()).count();
        s.chunks_empty_or_solid = self
            .entries
            .iter()
            .flat_map(|m| m.values())
            .filter(|e| e.state == State::Visible && e.alloc.is_none())
            .count();
        s.chunks_starved = self
            .entries
            .iter()
            .flat_map(|m| m.values())
            .filter(|e| e.state == State::Starved)
            .count();
        s.gen_ms_mean = if s.generated_total > 0 {
            self.gen_ms_sum / s.generated_total as f64
        } else {
            0.0
        };
        s.pools = self.pools.usage();
        s.queued_per_level = self
            .entries
            .iter()
            .map(|m| m.values().filter(|e| e.state == State::Queued).count())
            .collect();
        // Level-0 coverage within NEAR_DETAIL_M.
        let p = cam.to_metres();
        let size = chunk_size(0);
        let (mut total, mut loaded) = (0, 0);
        let c = cam.chunk_at_level(0).as_ivec3();
        for dz in -2..=2 {
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let cc = c + IVec3::new(dx, dy, dz);
                    let lo = cc.as_dvec3() * size;
                    let q = p.clamp(lo, lo + DVec3::splat(size));
                    if (q - p).length() > NEAR_DETAIL_M {
                        continue;
                    }
                    total += 1;
                    if self.entries[0].get(&cc).is_some_and(|e| e.state == State::Visible) {
                        loaded += 1;
                    }
                }
            }
        }
        s.level0_coverage_24m = if total > 0 { loaded as f64 / total as f64 } else { 1.0 };
    }

    /// Regenerate every loaded chunk (at every level) that overlaps a box in
    /// world metres. Old data stays visible until the new data arrives.
    pub fn invalidate(&mut self, lo: DVec3, hi: DVec3, sink: &mut dyn GpuSink) {
        let mut jobs = Vec::new();
        for level in 0..self.entries.len() {
            let l = level as LevelIndex;
            let size = chunk_size(l);
            let pad = voxel_core::coords::voxel_size(l);
            let c0 = ((lo - DVec3::splat(pad)) / size).floor().as_ivec3();
            let c1 = ((hi + DVec3::splat(pad)) / size).floor().as_ivec3();
            for z in c0.z..=c1.z {
                for y in c0.y..=c1.y {
                    for x in c0.x..=c1.x {
                        let c = IVec3::new(x, y, z);
                        if !self.entries[level].contains_key(&c) {
                            continue;
                        }
                        let stamp = self.next_stamp();
                        let region = self.source.classify(l, ChunkCoord(c.to_array()));
                        let e = self.entries[level].get_mut(&c).unwrap();
                        e.stamp = stamp;
                        e.top = match region {
                            Region::Empty => i32::MIN,
                            _ => (c.y + 1) * CHUNK_VOXELS,
                        };
                        match region {
                            Region::Mixed => {
                                e.state = State::Queued;
                                jobs.push(Job {
                                    level: l,
                                    chunk: c,
                                    stamp,
                                    score: 0.0,
                                });
                            }
                            other => {
                                let v = if let Region::Solid(m) = other { solid_ref(m) } else { CLIP_EMPTY };
                                sink.write_clip(level as u32, e.slot, v);
                                self.log.note(level, c);
                                e.state = State::Visible;
                                if let Some(a) = e.alloc.take() {
                                    self.pools.free(&a);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Edits jump the queue: score them as if at the camera.
        for j in &mut jobs {
            j.score = -10.0;
        }
        let mut q = self.shared.queue.lock().unwrap();
        q.extend(jobs);
        drop(q);
        self.shared.cv.notify_all();
    }

    /// Forget everything (teleport, scene switch). Clip tables are cleared.
    pub fn reset(&mut self, sink: &mut dyn GpuSink) {
        for level in 0..self.entries.len() {
            for c in self.entries[level].keys().copied().collect::<Vec<_>>() {
                self.evict(level, c, sink);
            }
            self.boxes[level] = None;
        }
        self.shared.queue.lock().unwrap().clear();
        self.stats.level0_shrink = 0;
        self.log.all = true;
        self.log.list.clear();
    }

    /// Is every wanted chunk loaded and every result uploaded?
    pub fn idle(&self) -> bool {
        self.ready.is_empty() && self.entries.iter().all(|m| m.values().all(|e| e.state != State::Queued))
    }

    /// Per level: one past the highest level-voxel row (absolute) that may
    /// hold solid voxels; i32::MIN for none. See `LevelGpu::top`.
    pub fn level_tops(&self) -> Vec<i32> {
        self.entries
            .iter()
            .map(|m| m.values().map(|e| e.top).max().unwrap_or(i32::MIN))
            .collect()
    }

    pub fn pools(&self) -> &Pools {
        &self.pools
    }
}

impl Drop for Streamer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.cv.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// Radius of "full detail near the camera" (level-0 chunks), metres.
pub const NEAR_DETAIL_M: f64 = 24.0;

fn payload_bytes(d: &ChunkData) -> u64 {
    match d {
        ChunkData::Mixed(p) => p.bytes() as u64,
        _ => 16,
    }
}

fn worker(shared: Arc<Shared>, source: Arc<dyn ChunkSource>, tx: Sender<Done>) {
    loop {
        let job = {
            let mut q = shared.queue.lock().unwrap();
            loop {
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                if shared.backlog.load(Ordering::Acquire) < shared.backlog_limit
                    && let Some(j) = Streamer::take_best(&mut q)
                {
                    break j;
                }
                q = shared.cv.wait_timeout(q, Duration::from_millis(50)).unwrap().0;
            }
        };
        let t = Instant::now();
        let data = source.generate(job.level, ChunkCoord(job.chunk.to_array()));
        let bytes = payload_bytes(&data);
        shared.backlog.fetch_add(bytes, Ordering::AcqRel);
        if tx
            .send(Done {
                level: job.level,
                chunk: job.chunk,
                stamp: job.stamp,
                data,
                bytes,
                gen_ms: t.elapsed().as_secs_f32() * 1e3,
            })
            .is_err()
        {
            return;
        }
    }
}

/// Patch local references and write a payload into its allocation.
/// Returns bytes written.
fn write_payload(pools: &Pools, a: &Allocation, p: &ChunkPayload, sink: &mut dyn GpuSink) -> u64 {
    let layout = &pools.layout;
    let mut bytes = 0u64;
    // Bricks and their material refs, page by page.
    let bp = pools.brick.page_size() as usize;
    let n = p.brick_count();
    let mut mats = p.brick_mats.clone();
    for m in mats.iter_mut() {
        let kind = MatKind::from_bits(*m);
        if kind != MatKind::Single {
            let local = (*m & MAT_INDEX_MASK) as usize;
            *m = mat_ref(kind, pools.mats[kind.index()].global(&a.mats[kind.index()], local));
        }
    }
    for (i, &page) in a.brick.iter().enumerate() {
        let lo = i * bp;
        let hi = ((i + 1) * bp).min(n);
        let g = page as u64 * bp as u64;
        sink.write(PoolId::Brick, g * BRICK_WORDS as u64, &p.bricks[lo * BRICK_WORDS..hi * BRICK_WORDS]);
        sink.write(PoolId::BrickMat, g, &mats[lo..hi]);
        bytes += ((hi - lo) * (BRICK_WORDS + 1) * 4) as u64;
    }
    // Material blocks.
    for kind in MatKind::ALL {
        let k = kind.index();
        let words = kind.block_words();
        let pp = pools.mats[k].page_size() as usize;
        let blocks = &p.mat_blocks[k];
        let nb = blocks.len() / words;
        let base = layout.mat_region_base(kind) as u64;
        for (i, &page) in a.mats[k].iter().enumerate() {
            let lo = i * pp;
            let hi = ((i + 1) * pp).min(nb);
            sink.write(
                PoolId::Materials,
                base + page as u64 * pp as u64 * words as u64,
                &blocks[lo * words..hi * words],
            );
            bytes += ((hi - lo) * words * 4) as u64;
        }
    }
    // Sectors, with brick refs patched.
    let sp = pools.sector.page_size() as usize;
    let ns = p.sector_count();
    let mut sectors = p.sectors.clone();
    for s in 0..ns {
        for r in &mut sectors[s * SECTOR_WORDS + 16..(s + 1) * SECTOR_WORDS] {
            if *r != REF_EMPTY && !is_solid_ref(*r) {
                *r = with_ref_index(*r, pools.brick.global(&a.brick, ref_index(*r) as usize));
            }
        }
    }
    for (i, &page) in a.sector.iter().enumerate() {
        let lo = i * sp;
        let hi = ((i + 1) * sp).min(ns);
        sink.write(
            PoolId::Sector,
            page as u64 * sp as u64 * SECTOR_WORDS as u64,
            &sectors[lo * SECTOR_WORDS..hi * SECTOR_WORDS],
        );
        bytes += ((hi - lo) * SECTOR_WORDS * 4) as u64;
    }
    // Chunk record, with sector refs patched.
    let mut chunk = p.chunk.clone();
    for r in &mut chunk[2..] {
        if *r != REF_EMPTY && !is_solid_ref(*r) {
            *r = with_ref_index(*r, pools.sector.global(&a.sector, ref_index(*r) as usize));
        }
    }
    sink.write(PoolId::Chunk, a.chunk[0] as u64 * CHUNK_WORDS as u64, &chunk);
    bytes += (CHUNK_WORDS * 4) as u64;
    let _ = CHUNK_VOXELS;
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sink::CpuSink;
    use voxel_core::{Preset, Settings};
    use voxel_gen::{EditList, Scene, make_source};

    fn setup(workers: usize, scale: f64) -> (Streamer, CpuSink) {
        let s = Settings::preset(Preset::M1);
        let layout = ClipLayout::new(4, s.level_box_chunks, s.clip_table_chunks);
        let pools = PoolLayout::from_settings(&s, scale);
        let sink = CpuSink::new(&pools, layout.levels, layout.table as u32);
        let src = make_source(Scene::Terrain, 1, Arc::new(EditList::default()));
        let cfg = StreamerConfig {
            layout,
            pools,
            workers,
            upload_budget_bytes: u64::MAX,
            backlog_bytes: 1 << 30,
        };
        (Streamer::new(cfg, src), sink)
    }

    #[test]
    fn loads_and_moves_without_leaks() {
        let (mut st, mut sink) = setup(0, 0.6);
        let start = WorldPos::from_metres(st.source().spawn_point());
        st.update(start, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        assert!(st.idle());
        assert_eq!(st.stats().pool_full_events, 0, "{:#?}", st.stats());
        assert_eq!(st.stats().level0_coverage_24m, 1.0, "{:#?}", st.stats());
        let loaded = st.stats().chunks_mixed;
        assert!(loaded > 0);
        // Fly 200 m along x in 2 m steps.
        for i in 1..=100 {
            let p = start.translate(Vec3::new(2.0 * i as f32, 0.0, 0.0));
            st.update(p, Vec3::X * 60.0, Vec3::X, 0.016, &mut sink);
        }
        assert!(st.idle());
        // Every allocated brick page belongs to exactly one live chunk.
        let live_pages: usize = st
            .entries
            .iter()
            .flat_map(|m| m.values())
            .filter_map(|e| e.alloc.as_ref())
            .map(|a| a.brick.len())
            .sum();
        assert_eq!(live_pages as u32, st.pools.brick.used_pages());
        // Every clip entry with data points at a chunk owned by its slot.
        for (level, owners) in st.slot_owner.iter().enumerate() {
            for (slot, o) in owners.iter().enumerate() {
                let v = sink.clip[level * st.cfg.layout.slots_per_level() as usize + slot];
                if o.is_none() {
                    assert_eq!(v, CLIP_NOT_LOADED, "unowned slot {slot} at level {level} holds {v}");
                }
            }
        }
    }

    /// Counts clip writes next to a real sink.
    struct RecSink {
        inner: CpuSink,
        clips: Vec<(u32, u32)>,
    }
    impl GpuSink for RecSink {
        fn write(&mut self, pool: PoolId, offset_words: u64, data: &[u32]) {
            self.inner.write(pool, offset_words, data);
        }
        fn write_clip(&mut self, level: u32, slot: u32, value: u32) {
            self.clips.push((level, slot));
            self.inner.write_clip(level, slot, value);
        }
    }

    #[test]
    fn every_clip_write_is_reported() {
        let (mut st, sink) = setup(0, 0.6);
        let mut sink = RecSink {
            inner: sink,
            clips: Vec::new(),
        };
        let layout = *st.layout();
        let check = |st: &mut Streamer, sink: &mut RecSink, what: &str| {
            let writes = std::mem::take(&mut sink.clips);
            let ch = st.take_changed().unwrap_or_else(|| panic!("{what}: unexpected None"));
            let slots: std::collections::HashSet<(u32, u32)> =
                ch.iter().map(|&(l, c)| (l, layout.slot(ChunkCoord(c.to_array())))).collect();
            for w in writes {
                assert!(slots.contains(&w), "{what}: clip write {w:?} not reported");
            }
        };
        let start = WorldPos::from_metres(st.source().spawn_point());
        st.update(start, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        assert!(st.take_changed().is_none(), "first load is 'everything'");
        sink.clips.clear();
        assert_eq!(st.take_changed(), Some(vec![]));
        let mut prev = st.boxes();
        for i in 1..=24 {
            let p = start.translate(Vec3::new(8.0 * i as f32, 0.0, 2.0 * i as f32));
            st.update(p, Vec3::X * 60.0, Vec3::X, 0.016, &mut sink);
            let now = st.boxes();
            let mut ch_all = st.take_changed();
            // Box moves: every chunk that left or entered a level box is listed.
            if let Some(ch) = &ch_all {
                let set: std::collections::HashSet<(u32, IVec3)> = ch.iter().copied().collect();
                for (a, b) in prev.iter().zip(&now) {
                    for c in a.chunks().filter(|&c| !b.contains(c)).chain(b.chunks().filter(|&c| !a.contains(c))) {
                        assert!(set.contains(&(a.level as u32, c)), "box move chunk {c:?} missing");
                    }
                }
            }
            prev = now;
            // Re-feed for the clip-write check.
            let writes = std::mem::take(&mut sink.clips);
            let ch = ch_all.take().expect("moving camera must not overflow");
            let slots: std::collections::HashSet<(u32, u32)> =
                ch.iter().map(|&(l, c)| (l, layout.slot(ChunkCoord(c.to_array())))).collect();
            for w in writes {
                assert!(slots.contains(&w), "step {i}: clip write {w:?} not reported");
            }
        }
        // Edits: invalidate, then regenerate.
        let c = start.translate(Vec3::new(180.0, 0.0, 60.0)).to_metres();
        st.invalidate(c - DVec3::splat(3.0), c + DVec3::splat(3.0), &mut sink);
        check(&mut st, &mut sink, "invalidate");
        st.update(start.translate(Vec3::new(180.0, 0.0, 60.0)), Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        check(&mut st, &mut sink, "regenerate");
        st.reset(&mut sink);
        assert!(st.take_changed().is_none(), "reset is 'everything'");
    }

    #[test]
    fn threaded_matches_inline() {
        let (mut a, mut sa) = setup(0, 0.6);
        let (mut b, mut sb) = setup(3, 0.6);
        let p = WorldPos::from_metres(a.source().spawn_point());
        a.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sa);
        let t = Instant::now();
        while !b.idle() || b.stats().generated_total == 0 {
            b.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sb);
            std::thread::sleep(Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 120, "threaded load timed out");
        }
        assert_eq!(a.stats().chunks_mixed, b.stats().chunks_mixed);
        assert_eq!(a.pools.brick.used_pages(), b.pools.brick.used_pages());
    }

    #[test]
    fn full_pool_shrinks_level0_instead_of_failing() {
        let (mut st, mut sink) = setup(0, 0.004);
        let p = WorldPos::from_metres(st.source().spawn_point());
        for _ in 0..3 {
            st.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        }
        assert!(st.stats().pool_full_events > 0);
        assert!(st.stats().level0_shrink > 0);
    }

    #[test]
    fn invalidate_regenerates() {
        let (mut st, mut sink) = setup(0, 0.6);
        let p = WorldPos::from_metres(st.source().spawn_point());
        st.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        let before = st.stats().uploaded_chunks_total;
        let c = p.to_metres();
        st.invalidate(c - DVec3::splat(1.0), c + DVec3::splat(1.0), &mut sink);
        st.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        assert!(st.idle());
        assert!(st.stats().uploaded_chunks_total > before);
    }
}
