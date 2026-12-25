//! The clipmap manager: decides which chunks each level wants, runs
//! generation on worker threads by priority, uploads finished chunks within
//! a per-frame budget and evicts what falls out of range.

use glam::{DVec3, IVec3, Vec3};
use serde::Serialize;
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BTreeMap, BinaryHeap, HashMap, VecDeque, btree_map};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use voxel_core::coords::{CHUNK_VOXELS, chunk_size};
use voxel_core::format::*;
use voxel_core::materials::MaterialSet;
use voxel_core::{ChunkCoord, LevelIndex, WorldPos};
use voxel_gen::ChunkSource;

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
    /// Stamp when the entry was created; results older than it are for an
    /// earlier life of the chunk.
    base: u64,
    /// Stamp of the result on screen (0: none yet).
    shown: u64,
}

#[derive(Clone, Copy, Debug)]
struct Job {
    level: LevelIndex,
    chunk: IVec3,
    stamp: u64,
    score: f32,
    /// Regeneration after an edit: jumps the queue.
    edit: bool,
    /// Not shown: the source only gets ready for edits here (stamp 0).
    warm: bool,
    /// Streamer frame of the last scoring.
    scored: u64,
}

/// Heap order: the lowest score is the greatest, so `pop` gives the most
/// urgent job.
impl Ord for Job {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        other.score.total_cmp(&self.score)
    }
}
impl PartialOrd for Job {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Job {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == CmpOrdering::Equal
    }
}
impl Eq for Job {}

struct Done {
    level: LevelIndex,
    chunk: IVec3,
    stamp: u64,
    data: ChunkData,
    materials: MaterialSet,
    bytes: u64,
    gen_ms: f32,
    /// Was among the most urgent jobs (near the camera, or an edit).
    urgent: bool,
}

struct Shared {
    /// Jobs by score: workers pop in O(log n) while holding the lock (a
    /// linear scan of thousands of jobs per pop held it far longer).
    queue: Mutex<BinaryHeap<Job>>,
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
    /// Main-thread time of the last `update` by stage, ms.
    pub ms_boxes: f32,
    pub ms_schedule: f32,
    pub ms_upload: f32,
    pub ms_stats: f32,
}

pub struct Streamer {
    cfg: StreamerConfig,
    source: Arc<dyn ChunkSource>,
    pools: Pools,
    entries: Vec<ChunkMap<Entry>>,
    /// Per level: how many entries have each `top`, so `level_tops` is a
    /// lookup instead of a walk over every entry each frame.
    tops: Vec<BTreeMap<i32, u32>>,
    slot_owner: Vec<Vec<Option<IVec3>>>,
    boxes: Vec<Option<LevelBox>>,
    shared: Arc<Shared>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    workers: Vec<JoinHandle<()>>,
    ready: VecDeque<Done>,
    /// Urgent results, uploaded first and with a larger budget.
    ready_urgent: VecDeque<Done>,
    frame: u64,
    stats_age: u32,
    /// Entry changes so far, and at the last full recount of the stats.
    changes: u64,
    counted_changes: u64,
    /// Scored jobs not yet handed to the workers (the queue lock was busy).
    pending: Vec<Job>,
    /// A full rescore is owed (a jump happened while the lock was busy).
    rescore_due: bool,
    /// Chunks that found a pool full, oldest first (may hold stale ones).
    starved: VecDeque<(usize, IVec3)>,
    /// Camera (metres), velocity and view direction at the last rescore
    /// pass, and whether a box changed or a chunk was restamped since (jobs
    /// may have gone stale).
    rescore_view: Option<(DVec3, Vec3, Vec3)>,
    jobs_stale: bool,
    /// Some level kept an old box last frame (see `WANT_BUDGET`).
    boxes_behind: bool,
    want_budget: i64,
    /// Reused for patched copies of each uploaded payload.
    scratch: Scratch,
    next_gen: u64,
    stats: StreamStats,
    gen_ms_sum: f64,
    shrink_calm_s: f64,
    last_cam: Option<WorldPos>,
    /// Chunks the source was asked to get ready for edits, and how many
    /// frames ago the set was last looked at.
    warmed: Vec<(usize, IVec3)>,
    warm_age: u32,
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

/// Chunk coordinates hash with a multiply-rotate (FxHash) instead of the
/// default SipHash: the streamer looks chunks up tens of thousands of times
/// per frame after a teleport, and the keys are not attacker-controlled.
#[derive(Default, Clone, Copy)]
struct ChunkHasher(u64);

impl std::hash::Hasher for ChunkHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_i32(&mut self, v: i32) {
        self.write_u64(v as u32 as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

type ChunkMap<V> = HashMap<IVec3, V, std::hash::BuildHasherDefault<ChunkHasher>>;

fn chunk_center(level: LevelIndex, c: IVec3) -> DVec3 {
    (c.as_dvec3() + DVec3::splat(0.5)) * chunk_size(level)
}

impl Streamer {
    pub fn new(cfg: StreamerConfig, source: Arc<dyn ChunkSource>) -> Self {
        let levels = cfg.layout.levels as usize;
        let slots = cfg.layout.slots_per_level() as usize;
        let shared = Arc::new(Shared {
            queue: Mutex::new(BinaryHeap::new()),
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
            entries: (0..levels)
                .map(|_| ChunkMap::with_capacity_and_hasher(slots, Default::default()))
                .collect(),
            tops: vec![BTreeMap::new(); levels],
            slot_owner: vec![vec![None; slots]; levels],
            boxes: vec![None; levels],
            cfg,
            source,
            shared,
            tx,
            rx,
            workers,
            ready: VecDeque::new(),
            ready_urgent: VecDeque::new(),
            frame: 0,
            stats_age: 0,
            changes: 0,
            counted_changes: u64::MAX,
            pending: Vec::new(),
            rescore_due: false,
            starved: VecDeque::new(),
            rescore_view: None,
            jobs_stale: false,
            boxes_behind: false,
            want_budget: std::env::var("VOXEL_STREAM_WANT_BUDGET")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(WANT_BUDGET),
            scratch: Scratch::default(),
            next_gen: 1,
            stats: StreamStats::default(),
            gen_ms_sum: 0.0,
            shrink_calm_s: 0.0,
            last_cam: None,
            warmed: Vec::new(),
            warm_age: 0,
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
            self.changes += 1;
            hist_del(&mut self.tops[level], e.top);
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
        // Classifying a chunk costs more than the rest of a frame's streaming
        // work (terrain: ~0.1 ms each, thousands after a teleport), so it
        // happens on the workers: empty and solid chunks come back as
        // results like any other and are uploaded for four bytes.
        let e = Entry {
            slot,
            stamp,
            state: State::Queued,
            alloc: None,
            top: (c.y + 1) * CHUNK_VOXELS,
            base: stamp,
            shown: 0,
        };
        sink.write_clip(level as u32, slot, CLIP_NOT_LOADED);
        self.log.note(level, c);
        jobs.push(Job {
            level: level as LevelIndex,
            chunk: c,
            stamp,
            score: 0.0,
            edit: false,
            warm: false,
            scored: 0,
        });
        hist_add(&mut self.tops[level], e.top);
        self.entries[level].insert(c, e);
        self.changes += 1;
    }

    /// One frame of streaming. `velocity` in m/s, `forward` unit view
    /// direction; both only steer priorities.
    pub fn update(&mut self, cam: WorldPos, velocity: Vec3, forward: Vec3, dt: f64, sink: &mut dyn GpuSink) {
        let levels = self.cfg.layout.levels as usize;
        let margin = self.cfg.layout.margin();
        let mut jobs = Vec::new();
        let t0 = Instant::now();
        let mut jumped = false;
        let mut want_budget = self.want_budget;
        self.boxes_behind = false;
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
            // A teleport or a scene start wants every chunk of every level
            // at once (tens of thousands at the larger presets). Levels are
            // taken finest first within a per-frame budget; the rest keep
            // their old box (and old, consistent data) a frame or two longer.
            let cost = entering(self.boxes[level], b);
            if want_budget <= 0 {
                self.boxes_behind = true;
                continue;
            }
            want_budget -= cost;
            self.jobs_stale = true;
            // The region a level covers changes with its box: chunks that
            // enter or leave it switch between this level and a coarser one.
            match self.boxes[level] {
                // A jump past the box (teleport): everything changed, and
                // listing every chunk would cost more than it saves.
                Some(old) if old.size == b.size && (old.min - b.min).abs().max_element() < b.size => {
                    for c in old
                        .chunks()
                        .filter(|&c| !b.contains(c))
                        .chain(b.chunks().filter(|&c| !old.contains(c)))
                    {
                        self.log.note(level, c);
                    }
                }
                _ => self.log.all = true,
            }
            if self.boxes[level].is_some_and(|old| (old.min - b.min).abs().max_element() > 1) {
                jumped = true;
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
        self.warm_near(cam);
        let t1 = Instant::now();
        self.frame += 1;
        self.schedule(cam, velocity, forward, jobs, jumped);
        if self.cfg.workers == 0 {
            self.run_inline(usize::MAX);
        }
        let t2 = Instant::now();
        self.upload(sink);
        let t3 = Instant::now();
        self.last_cam = Some(cam);
        self.refresh_stats(cam);
        let t4 = Instant::now();
        let s = &mut self.stats;
        s.ms_boxes = (t1 - t0).as_secs_f32() * 1e3;
        s.ms_schedule = (t2 - t1).as_secs_f32() * 1e3;
        s.ms_upload = (t3 - t2).as_secs_f32() * 1e3;
        s.ms_stats = (t4 - t3).as_secs_f32() * 1e3;
    }

    /// Have the source keep the chunks within reach of the player, so the
    /// first edit there is as quick as the next ones.
    fn warm_near(&mut self, cam: WorldPos) {
        self.warm_age += 1;
        if self.cfg.workers == 0 || self.warm_age < WARM_EVERY {
            return;
        }
        self.warm_age = 0;
        let p = cam.to_metres();
        let mut near = Vec::new();
        for level in 0..self.entries.len() {
            let size = chunk_size(level as LevelIndex);
            let c0 = ((p - DVec3::splat(WARM_M)) / size).floor().as_ivec3();
            let c1 = ((p + DVec3::splat(WARM_M)) / size).floor().as_ivec3();
            for z in c0.z..=c1.z {
                for y in c0.y..=c1.y {
                    for x in c0.x..=c1.x {
                        near.push((level, IVec3::new(x, y, z)));
                    }
                }
            }
        }
        if near == self.warmed {
            return;
        }
        let frame = self.frame;
        self.pending.extend(near.iter().map(|&(level, chunk)| Job {
            level: level as LevelIndex,
            chunk,
            stamp: 0,
            score: WARM_SCORE + level as f32,
            edit: false,
            warm: true,
            scored: frame,
        }));
        self.warmed = near;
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
        // From the list kept when chunks starve: walking every entry each
        // frame to find them cost more than the rest of a quiet frame.
        let mut n = 0;
        while n < 16
            && let Some((level, c)) = self.starved.pop_front()
        {
            if !self.entries[level].get(&c).is_some_and(|e| e.state == State::Starved) {
                continue;
            }
            let stamp = self.next_stamp();
            let e = self.entries[level].get_mut(&c).unwrap();
            e.stamp = stamp;
            e.state = State::Queued;
            self.changes += 1;
            jobs.push(Job {
                level: level as LevelIndex,
                chunk: c,
                stamp,
                score: 0.0,
                edit: false,
                warm: false,
                scored: 0,
            });
            n += 1;
        }
    }

    fn score(&self, cam_m: DVec3, velocity: Vec3, forward: Vec3, level: LevelIndex, c: IVec3, edit: bool) -> f32 {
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
        d - level as f32 * 0.01 - if edit { EDIT_BONUS } else { 0.0 }
    }

    /// Hand new jobs to the workers. Each queued job is rescored, or dropped
    /// if its chunk is no longer wanted, about every `RESCORE_EVERY` frames,
    /// a share of the queue per frame; all at once when a box jumped
    /// (teleport: old scores are meaningless). With thousands queued,
    /// rescoring every job every frame was the main thread's biggest steady
    /// cost. Between rescores a stale job may still be generated; its
    /// result is discarded by its stamp. The lock is only tried: if a
    /// worker holds it (and was preempted), the jobs wait a frame instead
    /// of the main thread.
    fn schedule(&mut self, cam: WorldPos, velocity: Vec3, forward: Vec3, mut new_jobs: Vec<Job>, jumped: bool) {
        let cam_m = cam.to_metres();
        let frame = self.frame;
        for j in &mut new_jobs {
            j.score = self.score(cam_m, velocity, forward, j.level, j.chunk, j.edit);
            j.scored = frame;
        }
        self.pending.append(&mut new_jobs);
        self.rescore_due |= jumped;
        let mut q = match self.shared.queue.try_lock() {
            Ok(q) => q,
            Err(std::sync::TryLockError::WouldBlock) => {
                self.stats.queued = self.pending.len();
                return;
            }
            Err(std::sync::TryLockError::Poisoned(e)) => panic!("job queue poisoned: {e}"),
        };
        let full = std::mem::take(&mut self.rescore_due);
        // A still camera with unchanged boxes changes no score and makes no
        // job stale: skip the pass (and the heap rebuild).
        let still = !self.jobs_stale
            && self
                .rescore_view
                .is_some_and(|(c, v, f)| (c - cam_m).length() < 0.25 && (v - velocity).length() < 0.5 && f.dot(forward) > 0.999);
        if !q.is_empty() && (full || !still) {
            self.rescore_view = Some((cam_m, velocity, forward));
            self.jobs_stale = false;
            let mut v = std::mem::take(&mut *q).into_vec();
            let budget = if full { usize::MAX } else { v.len() / RESCORE_EVERY as usize + 64 };
            let mut n = 0;
            v.retain_mut(|j| {
                if n >= budget || (!full && frame.saturating_sub(j.scored) < RESCORE_EVERY) {
                    return true;
                }
                n += 1;
                if j.warm {
                    return self.warmed.contains(&(j.level as usize, j.chunk));
                }
                if !self.entries[j.level as usize].get(&j.chunk).is_some_and(|e| e.stamp == j.stamp) {
                    return false;
                }
                j.score = self.score(cam_m, velocity, forward, j.level, j.chunk, j.edit);
                j.scored = frame;
                true
            });
            *q = BinaryHeap::from(v);
        }
        q.extend(self.pending.drain(..));
        self.stats.queued = q.len();
        drop(q);
        self.shared.cv.notify_all();
    }

    fn take_best(q: &mut BinaryHeap<Job>) -> Option<Job> {
        q.pop()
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
            let data = make(&*self.source, &job);
            let bytes = payload_bytes(&data);
            self.shared.backlog.fetch_add(bytes, Ordering::AcqRel);
            let _ = self.tx.send(Done {
                level: job.level,
                chunk: job.chunk,
                stamp: job.stamp,
                materials: materials_of(&data),
                data,
                bytes,
                gen_ms: t.elapsed().as_secs_f32() * 1e3,
                urgent: job.score < URGENT_SCORE,
            });
        }
    }

    fn upload(&mut self, sink: &mut dyn GpuSink) {
        while let Ok(d) = self.rx.try_recv() {
            self.stats.generated_total += 1;
            self.gen_ms_sum += d.gen_ms as f64;
            if d.urgent {
                self.ready_urgent.push_back(d);
            } else {
                self.ready.push_back(d);
            }
        }
        let mut bytes = 0u64;
        let mut chunks = 0u32;
        let mut applied = 0usize;
        let budget = self.cfg.upload_budget_bytes;
        loop {
            applied += 1;
            if applied > MAX_APPLIED_PER_FRAME {
                break;
            }
            // Urgent results (near the camera, edits) go first and may use
            // twice the budget, so full near detail returns quickly after a
            // teleport without a big copy in one frame.
            let d = if bytes < budget.saturating_mul(2)
                && let Some(d) = self.ready_urgent.pop_front()
            {
                d
            } else if bytes < budget
                && let Some(d) = self.ready.pop_front()
            {
                d
            } else {
                break;
            };
            self.shared.backlog.fetch_sub(d.bytes, Ordering::AcqRel);
            let level = d.level as usize;
            let Some(e) = self.entries[level].get(&d.chunk) else {
                self.stats.discarded_total += 1;
                continue;
            };
            // A result for a superseded job (the chunk was edited again
            // while it ran) is still newer than what is on screen: show it,
            // and keep waiting for the current one. Otherwise steady edits
            // faster than generation would never show anything.
            let current = e.stamp == d.stamp;
            if !current && (d.stamp < e.base || d.stamp <= e.shown) {
                self.stats.discarded_total += 1;
                continue;
            }
            let slot = e.slot;
            sink.note_materials(&d.materials);
            let value = match d.data {
                ChunkData::Empty => Some((CLIP_EMPTY, None, i32::MIN)),
                ChunkData::Solid(m) => Some((solid_ref(m), None, (d.chunk.y + 1) * CHUNK_VOXELS)),
                ChunkData::Mixed(p) => {
                    let blocks = [
                        p.block_count(MatKind::Bits2),
                        p.block_count(MatKind::Bits4),
                        p.block_count(MatKind::Raw16),
                    ];
                    let mut got = self.pools.alloc(1, p.sector_count(), p.brick_count(), blocks);
                    // No room beside the old version of an edited chunk: give
                    // its room up first. All of it lands in one frame, so the
                    // old picture is replaced, never torn.
                    if got.is_none()
                        && let Some(old) = self.entries[level].get_mut(&d.chunk).and_then(|e| e.alloc.take())
                    {
                        self.pools.free(&old);
                        got = self.pools.alloc(1, p.sector_count(), p.brick_count(), blocks);
                        if got.is_none() {
                            sink.write_clip(level as u32, slot, CLIP_NOT_LOADED);
                            self.log.note(level, d.chunk);
                            self.entries[level].get_mut(&d.chunk).unwrap().shown = 0;
                        }
                    }
                    match got {
                        Some(a) => {
                            bytes += write_payload(&self.pools, &a, &p, &mut self.scratch, sink);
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
            self.changes += 1;
            let e = self.entries[level].get_mut(&d.chunk).unwrap();
            match value {
                Some((v, alloc, top)) => {
                    hist_del(&mut self.tops[level], e.top);
                    hist_add(&mut self.tops[level], top);
                    e.top = top;
                    sink.write_clip(level as u32, slot, v);
                    self.log.note(level, d.chunk);
                    bytes += 4;
                    if let Some(old) = std::mem::replace(&mut e.alloc, alloc) {
                        self.pools.free(&old);
                    }
                    e.shown = d.stamp;
                    if current {
                        e.state = State::Visible;
                    }
                    chunks += 1;
                }
                // Superseded: the current job will try again.
                None if !current => {}
                None => {
                    e.state = State::Starved;
                    self.starved.push_back((level, d.chunk));
                }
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
        s.waiting_upload = self.ready.len() + self.ready_urgent.len();
        s.gen_ms_mean = if s.generated_total > 0 {
            self.gen_ms_sum / s.generated_total as f64
        } else {
            0.0
        };
        s.pools = self.pools.usage();
        // The per-entry counts walk every chunk entry (thousands): one pass
        // every few frames while things change, and once more when the
        // pipeline drains so idle stats are exact. Inline mode (tests)
        // keeps them exact.
        self.stats_age += 1;
        let drained = s.waiting_upload == 0 && s.queued == 0;
        if self.changes != self.counted_changes && (self.cfg.workers == 0 || drained || self.stats_age >= STATS_EVERY) {
            self.stats_age = 0;
            self.counted_changes = self.changes;
            let (mut mixed, mut flat, mut starved) = (0, 0, 0);
            s.queued_per_level.clear();
            for m in &self.entries {
                let mut queued = 0;
                for e in m.values() {
                    match e.state {
                        State::Queued => queued += 1,
                        State::Starved => starved += 1,
                        State::Visible => {}
                    }
                    if e.alloc.is_some() {
                        mixed += 1;
                    } else if e.state == State::Visible {
                        flat += 1;
                    }
                }
                s.queued_per_level.push(queued);
            }
            s.chunks_mixed = mixed;
            s.chunks_empty_or_solid = flat;
            s.chunks_starved = starved;
        }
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
                    // Shown data counts: an edited chunk keeps its old
                    // detail until the new arrives.
                    if self.entries[0].get(&cc).is_some_and(|e| e.state == State::Visible || e.shown != 0) {
                        loaded += 1;
                    }
                }
            }
        }
        s.level0_coverage_24m = if total > 0 { loaded as f64 / total as f64 } else { 1.0 };
    }

    /// Regenerate every loaded chunk (at every level) that overlaps a box in
    /// world metres. Old data stays visible until the new data arrives.
    pub fn invalidate(&mut self, lo: DVec3, hi: DVec3, _sink: &mut dyn GpuSink) {
        let mut jobs = Vec::new();
        for level in 0..self.entries.len() {
            let l = level as LevelIndex;
            let size = chunk_size(l);
            let pad = voxel_core::coords::voxel_size(l);
            let c0 = ((lo - DVec3::splat(pad)) / size).floor().as_ivec3();
            let c1 = ((hi + DVec3::splat(pad)) / size).floor().as_ivec3();
            let ceiling = ((hi.y / pad).ceil() as i32).saturating_add(1);
            for z in c0.z..=c1.z {
                for y in c0.y..=c1.y {
                    for x in c0.x..=c1.x {
                        let c = IVec3::new(x, y, z);
                        if !self.entries[level].contains_key(&c) {
                            continue;
                        }
                        let stamp = self.next_stamp();
                        let e = self.entries[level].get_mut(&c).unwrap();
                        e.stamp = stamp;
                        // Old data stays visible until the new arrives.
                        e.state = State::Queued;
                        hist_del(&mut self.tops[level], e.top);
                        // Only the box changes, so nothing gets higher than
                        // it. The whole chunk's top would open the sky above
                        // the world to rays, at far levels for kilometres,
                        // each time something changes near the ground.
                        e.top = e.top.max(ceiling.min((c.y + 1) * CHUNK_VOXELS));
                        hist_add(&mut self.tops[level], e.top);
                        jobs.push(Job {
                            level: l,
                            chunk: c,
                            stamp,
                            score: 0.0,
                            edit: true,
                            warm: false,
                            scored: 0,
                        });
                    }
                }
            }
        }
        self.jobs_stale = true;
        self.changes += 1;
        // Edits jump the queue (`edit` bonus applied by the next scoring);
        // handed over by the next `update`.
        for j in &mut jobs {
            j.score = -EDIT_BONUS;
            j.scored = self.frame;
        }
        self.pending.append(&mut jobs);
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
        self.pending.clear();
        self.starved.clear();
        self.stats.level0_shrink = 0;
        self.log.all = true;
        self.log.list.clear();
    }

    /// Is every wanted chunk loaded and every result uploaded?
    pub fn idle(&self) -> bool {
        !self.boxes_behind
            && self.ready.is_empty()
            && self.ready_urgent.is_empty()
            && self.entries.iter().all(|m| m.values().all(|e| e.state != State::Queued))
    }

    /// Is everything a level shows of a box (world metres) up to date: no
    /// edit in it still waiting to be rebuilt? Chunks that are not wanted
    /// do not count.
    pub fn box_current(&self, level: LevelIndex, lo: DVec3, hi: DVec3) -> bool {
        let size = chunk_size(level);
        let (c0, c1) = ((lo / size).floor().as_ivec3(), (hi / size).floor().as_ivec3());
        (c0.z..=c1.z).all(|z| {
            (c0.y..=c1.y).all(|y| {
                (c0.x..=c1.x).all(|x| {
                    self.entries[level as usize]
                        .get(&IVec3::new(x, y, z))
                        .is_none_or(|e| e.state == State::Visible)
                })
            })
        })
    }

    /// Per level: one past the highest level-voxel row (absolute) that may
    /// hold solid voxels; i32::MIN for none. See `LevelGpu::top`.
    pub fn level_tops(&self) -> Vec<i32> {
        self.tops.iter().map(|h| h.last_key_value().map_or(i32::MIN, |(&t, _)| t)).collect()
    }

    pub fn pools(&self) -> &Pools {
        &self.pools
    }
}

impl Drop for Streamer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.cv.notify_all();
        // Not joined: a worker finishes its current chunk (tens of ms) and
        // exits, and a scene switch must not wait for that on the main
        // thread. They hold their own references to everything they use.
        self.workers.clear();
    }
}

/// Chunks entering level boxes handled per frame (see `update`);
/// `VOXEL_STREAM_WANT_BUDGET` overrides it (a huge value restores
/// all-levels-at-once).
const WANT_BUDGET: i64 = 4096;

/// Chunks in `b` that are not in `old`.
fn entering(old: Option<LevelBox>, b: LevelBox) -> i64 {
    let all = (b.size as i64).pow(3);
    match old {
        Some(o) if o.size == b.size => {
            let d = (o.min - b.min).abs();
            let overlap: i64 = d.to_array().iter().map(|&k| (b.size - k).max(0) as i64).product();
            all - overlap
        }
        _ => all,
    }
}

/// Chunks within this distance of the camera are kept ready for edits, metres.
const WARM_M: f64 = 6.0;
/// Frames between looks at which chunks those are.
const WARM_EVERY: u32 = 10;
/// Score of getting ready: after the detail next to the camera, before the rest.
const WARM_SCORE: f32 = -20.0;

/// Frames between rescores of a queued job (a box jump rescores all at once).
const RESCORE_EVERY: u64 = 6;
/// Frames between full recounts of the per-chunk statistics.
const STATS_EVERY: u32 = 8;
/// Score bonus of a regeneration after an edit.
const EDIT_BONUS: f32 = 50.0;
/// Scores below this are urgent: next to the camera, or an edit.
const URGENT_SCORE: f32 = -30.0;
/// Most results taken from the worker channel and applied in one frame.
const MAX_APPLIED_PER_FRAME: usize = 4096;

/// Radius of "full detail near the camera" (level-0 chunks), metres.
pub const NEAR_DETAIL_M: f64 = 24.0;

fn payload_bytes(d: &ChunkData) -> u64 {
    match d {
        ChunkData::Mixed(p) => p.bytes() as u64,
        _ => 16,
    }
}

fn materials_of(d: &ChunkData) -> MaterialSet {
    match d {
        ChunkData::Empty => MaterialSet::default(),
        ChunkData::Solid(m) => {
            let mut s = MaterialSet::default();
            s.add(*m);
            s
        }
        ChunkData::Mixed(p) => p.materials(),
    }
}

/// Do a job: edited chunks and those near the player are kept by the source.
fn make(source: &dyn ChunkSource, job: &Job) -> ChunkData {
    let c = ChunkCoord(job.chunk.to_array());
    if job.edit || job.warm {
        source.regenerate(job.level, c)
    } else {
        source.generate(job.level, c)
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
        let data = make(&*source, &job);
        if job.warm {
            continue;
        }
        let bytes = payload_bytes(&data);
        shared.backlog.fetch_add(bytes, Ordering::AcqRel);
        if tx
            .send(Done {
                level: job.level,
                chunk: job.chunk,
                stamp: job.stamp,
                materials: materials_of(&data),
                data,
                bytes,
                gen_ms: t.elapsed().as_secs_f32() * 1e3,
                urgent: job.score < URGENT_SCORE,
            })
            .is_err()
        {
            return;
        }
    }
}

fn hist_add(h: &mut BTreeMap<i32, u32>, t: i32) {
    *h.entry(t).or_insert(0) += 1;
}

fn hist_del(h: &mut BTreeMap<i32, u32>, t: i32) {
    if let btree_map::Entry::Occupied(mut o) = h.entry(t) {
        *o.get_mut() -= 1;
        if *o.get() == 0 {
            o.remove();
        }
    } else {
        debug_assert!(false, "top {t} not in the histogram");
    }
}

/// Runs of consecutive page numbers, as (first index, one past last index)
/// into `pages`: one write per run instead of one per page. Only an
/// allocation's last page can be partly filled, so a run is contiguous in
/// both the payload and the pool.
fn page_runs(pages: &[u32]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        if i >= pages.len() {
            return None;
        }
        let start = i;
        i += 1;
        while i < pages.len() && pages[i] == pages[i - 1] + 1 {
            i += 1;
        }
        Some((start, i))
    })
}

/// Buffers for the patched copies of a payload, kept between uploads so
/// applying a chunk allocates nothing.
#[derive(Default)]
struct Scratch {
    mats: Vec<u32>,
    sectors: Vec<u32>,
    chunk: Vec<u32>,
}

/// Patch local references and write a payload into its allocation.
/// Returns bytes written.
fn write_payload(pools: &Pools, a: &Allocation, p: &ChunkPayload, scratch: &mut Scratch, sink: &mut dyn GpuSink) -> u64 {
    let layout = &pools.layout;
    let mut bytes = 0u64;
    // Bricks and their material refs, page by page.
    let bp = pools.brick.page_size() as usize;
    let n = p.brick_count();
    let mats = &mut scratch.mats;
    mats.clear();
    mats.extend_from_slice(&p.brick_mats);
    for m in mats.iter_mut() {
        let kind = MatKind::from_bits(*m);
        if kind != MatKind::Single {
            let local = (*m & MAT_INDEX_MASK) as usize;
            *m = mat_ref(kind, pools.mats.global(kind.index(), &a.mats[kind.index()], local));
        }
    }
    for (i0, i1) in page_runs(&a.brick) {
        let (lo, hi) = (i0 * bp, (i1 * bp).min(n));
        let g = a.brick[i0] as u64 * bp as u64;
        sink.write(PoolId::Brick, g * BRICK_WORDS as u64, &p.bricks[lo * BRICK_WORDS..hi * BRICK_WORDS]);
        sink.write(PoolId::BrickMat, g, &mats[lo..hi]);
        bytes += ((hi - lo) * (BRICK_WORDS + 1) * 4) as u64;
    }
    // Material blocks.
    for kind in MatKind::ALL {
        let k = kind.index();
        let words = kind.block_words();
        let pp = pools.mats.page_size(k) as usize;
        let blocks = &p.mat_blocks[k];
        let nb = blocks.len() / words;
        let base = layout.mat_region_base(kind) as u64;
        for (i0, i1) in page_runs(&a.mats[k]) {
            let (lo, hi) = (i0 * pp, (i1 * pp).min(nb));
            sink.write(
                PoolId::Materials,
                base + a.mats[k][i0] as u64 * pp as u64 * words as u64,
                &blocks[lo * words..hi * words],
            );
            bytes += ((hi - lo) * words * 4) as u64;
        }
    }
    // Sectors, with brick refs patched.
    let sp = pools.sector.page_size() as usize;
    let ns = p.sector_count();
    let sectors = &mut scratch.sectors;
    sectors.clear();
    sectors.extend_from_slice(&p.sectors);
    for s in 0..ns {
        for r in &mut sectors[s * SECTOR_WORDS + 16..(s + 1) * SECTOR_WORDS] {
            if is_stored_ref(*r) {
                *r = with_ref_index(*r, pools.brick.global(&a.brick, ref_index(*r) as usize));
            }
        }
    }
    for (i0, i1) in page_runs(&a.sector) {
        let (lo, hi) = (i0 * sp, (i1 * sp).min(ns));
        sink.write(
            PoolId::Sector,
            a.sector[i0] as u64 * sp as u64 * SECTOR_WORDS as u64,
            &sectors[lo * SECTOR_WORDS..hi * SECTOR_WORDS],
        );
        bytes += ((hi - lo) * SECTOR_WORDS * 4) as u64;
    }
    // Chunk record, with sector refs patched.
    let chunk = &mut scratch.chunk;
    chunk.clear();
    chunk.extend_from_slice(&p.chunk);
    for r in &mut chunk[2..] {
        if is_stored_ref(*r) {
            *r = with_ref_index(*r, pools.sector.global(&a.sector, ref_index(*r) as usize));
        }
    }
    sink.write(PoolId::Chunk, a.chunk[0] as u64 * CHUNK_WORDS as u64, chunk);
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
        // The top histogram matches a walk over the entries.
        let walked: Vec<i32> = st
            .entries
            .iter()
            .map(|m| m.values().map(|e| e.top).max().unwrap_or(i32::MIN))
            .collect();
        assert_eq!(st.level_tops(), walked);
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

    /// A chunk edited again while its regeneration runs still shows that
    /// (superseded) result, then the current one.
    #[test]
    fn superseded_edit_results_are_shown() {
        let (mut st, mut sink) = setup(0, 0.6);
        let p = WorldPos::from_metres(st.source().spawn_point());
        st.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        let c = p.to_metres();
        let (lo, hi) = (c - DVec3::splat(1.0), c + DVec3::splat(1.0));
        st.invalidate(lo, hi, &mut sink);
        st.schedule(p, Vec3::ZERO, Vec3::X, Vec::new(), false);
        st.run_inline(usize::MAX);
        let before = st.stats().uploaded_chunks_total;
        st.invalidate(lo, hi, &mut sink);
        st.upload(&mut sink);
        assert!(st.stats().uploaded_chunks_total > before, "superseded results discarded");
        assert!(!st.idle(), "current jobs still owed");
        st.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        assert!(st.idle());
        // Results of an earlier life of a chunk are still dropped: a late
        // result never overwrites newer data.
        assert!(
            st.entries
                .iter()
                .flat_map(|m| m.values())
                .all(|e| e.shown >= e.base || e.shown == 0)
        );
    }

    /// Rays above everything stop there, also while a change near the
    /// ground is worked out.
    #[test]
    fn a_change_does_not_raise_the_world() {
        let (mut st, mut sink) = setup(0, 0.6);
        let p = WorldPos::from_metres(st.source().spawn_point());
        st.update(p, Vec3::ZERO, Vec3::X, 0.016, &mut sink);
        let (before, c) = (st.level_tops(), p.to_metres());
        // Well under the top of every level.
        let top = |t: &[i32], l: usize| t[l] as f64 * voxel_core::coords::voxel_size(l as LevelIndex);
        let y = (0..before.len()).map(|l| top(&before, l)).fold(c.y, f64::min) - 4.0;
        let low = DVec3::new(c.x, y, c.z);
        st.invalidate(low - DVec3::splat(1.0), low + DVec3::splat(1.0), &mut sink);
        assert_eq!(st.level_tops(), before);
        // Something higher may come.
        let high = top(&before, 0) + 1.0;
        st.invalidate(low, DVec3::new(c.x, high, c.z), &mut sink);
        assert!(top(&st.level_tops(), 0) > top(&before, 0) && top(&st.level_tops(), 0) < high + 0.5);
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
