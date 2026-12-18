//! The benchmark script: per scene, settle, fixed poses, spin, walk, ride,
//! fly, edits and a 5 km teleport, then an optional soak. Drives the camera
//! and records per-segment frame, GPU, streaming and memory numbers. The
//! windowed and headless benches share it.

use std::collections::BTreeMap;

use glam::{DVec3, Vec3};
use serde::Serialize;
use voxel_gen::Scene;
use voxel_render::PassTiming;

use crate::engine::{EditMode, Engine};
use crate::results::FrameStats;
use crate::stats::Percentiles;

#[derive(Clone, Debug, Serialize)]
pub struct BenchPlan {
    pub scenes: Vec<Scene>,
    /// Seconds per moving segment.
    pub segment_s: f64,
    pub poses: usize,
    pub pose_frames: u32,
    pub settle_max_s: f64,
    pub teleport_max_s: f64,
    pub soak_s: f64,
}

impl BenchPlan {
    pub fn full(scenes: Vec<Scene>, soak_minutes: f64) -> Self {
        Self {
            scenes,
            segment_s: 10.0,
            poses: 50,
            pose_frames: 20,
            settle_max_s: 30.0,
            teleport_max_s: 20.0,
            soak_s: soak_minutes * 60.0,
        }
    }

    /// CI smoke run.
    pub fn quick(scenes: Vec<Scene>) -> Self {
        Self {
            scenes,
            segment_s: 1.5,
            poses: 4,
            pose_frames: 4,
            settle_max_s: 60.0,
            teleport_max_s: 30.0,
            soak_s: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Settle,
    Poses,
    Spin,
    Walk,
    Ride,
    Fly,
    Edit,
    Teleport,
    Soak,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Settle => "settle",
            Kind::Poses => "poses",
            Kind::Spin => "spin",
            Kind::Walk => "walk 6 m/s",
            Kind::Ride => "ride 20 m/s",
            Kind::Fly => "fly 60 m/s",
            Kind::Edit => "edits",
            Kind::Teleport => "teleport 5 km",
            Kind::Soak => "soak",
        }
    }
    fn speed(self) -> f32 {
        match self {
            Kind::Walk => 6.0,
            Kind::Ride | Kind::Soak => 20.0,
            Kind::Fly => 60.0,
            _ => 0.0,
        }
    }
}

/// Dynamic resolution scale per frame (1.0 = the preset's internal size).
#[derive(Debug, Serialize)]
pub struct ScaleDist {
    pub mean: f64,
    pub min: f64,
    pub p05: f64,
    pub median: f64,
    pub p95: f64,
    pub max: f64,
    /// Share of frames per 0.05 wide bucket: (bucket start, share).
    pub histogram: Vec<(f64, f64)>,
    /// How many times the size changed.
    pub changes: usize,
}

impl ScaleDist {
    pub fn of(scales: &[f64]) -> Option<Self> {
        if scales.is_empty() {
            return None;
        }
        let mut v = scales.to_vec();
        v.sort_by(|a, b| a.total_cmp(b));
        let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
        let mut hist: BTreeMap<i64, usize> = BTreeMap::new();
        for &x in &v {
            *hist.entry((x / 0.05 + 1e-6).floor() as i64).or_default() += 1;
        }
        Some(Self {
            mean: v.iter().sum::<f64>() / v.len() as f64,
            min: v[0],
            p05: q(0.05),
            median: q(0.5),
            p95: q(0.95),
            max: v[v.len() - 1],
            histogram: hist
                .into_iter()
                .map(|(k, n)| (k as f64 * 0.05, n as f64 / v.len() as f64))
                .collect(),
            changes: scales.windows(2).filter(|w| w[0] != w[1]).count(),
        })
    }
}

#[derive(Debug, Default, Serialize)]
pub struct SegmentResult {
    /// Present when the run used `--dynres`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dynres_scale: Option<ScaleDist>,
    pub kind: Option<Kind>,
    pub name: String,
    pub seconds: f64,
    pub frames: FrameStats,
    /// Lowest share of level-0 chunks within 24 m that were loaded (after
    /// the first second).
    pub level0_coverage_min: Option<f64>,
    pub upload_mb_per_s: f64,
    pub pool_fill_peak: f64,
    pub pool_full_events: u64,
    pub queued_max: usize,
    pub memory_peak_mb: Option<f64>,
    /// Settle / teleport: seconds until full detail near the camera and
    /// until every level was loaded. Edits: seconds until all edits showed.
    pub time_to_full_detail_s: Option<f64>,
    pub time_to_idle_s: Option<f64>,
    /// Poses: median GPU ms per pose.
    pub pose_gpu_ms: Vec<f64>,
}

#[derive(Debug, Default, Serialize)]
pub struct SceneResult {
    pub scene: String,
    pub segments: Vec<SegmentResult>,
}

struct Rec {
    kind: Kind,
    t: f64,
    /// Wall clock since the segment started (streaming runs in real time
    /// even when a headless frame advances the camera by 1/60 s).
    started: std::time::Instant,
    frames: u32,
    cpu_ms: Vec<f64>,
    gpu_total: Vec<f64>,
    passes: BTreeMap<String, Vec<f64>>,
    cover_min: Option<f64>,
    upload_bytes: u64,
    pool_peak: f64,
    pool_full0: u64,
    queued_max: usize,
    mem: Vec<f64>,
    scales: Vec<f64>,
    full_at: Option<f64>,
    idle_at: Option<f64>,
    pose_samples: Vec<f64>,
    pose_gpu: Vec<f64>,
    start_pos: DVec3,
    edits_done: usize,
}

pub struct BenchRunner {
    pub plan: BenchPlan,
    pub results: Vec<SceneResult>,
    scene_i: usize,
    seg_i: usize,
    rec: Option<Rec>,
    pub finished: bool,
    last_mem_t: f64,
}

fn segments(plan: &BenchPlan, first_scene: bool) -> Vec<Kind> {
    let mut v = vec![
        Kind::Settle,
        Kind::Poses,
        Kind::Spin,
        Kind::Walk,
        Kind::Ride,
        Kind::Fly,
        Kind::Edit,
        Kind::Teleport,
    ];
    if first_scene && plan.soak_s > 0.0 {
        v.push(Kind::Soak);
    }
    v
}

impl BenchRunner {
    pub fn new(plan: BenchPlan) -> Self {
        Self {
            plan,
            results: Vec::new(),
            scene_i: 0,
            seg_i: 0,
            rec: None,
            finished: false,
            last_mem_t: 0.0,
        }
    }

    pub fn status(&self) -> String {
        if self.finished {
            return "BENCH done".into();
        }
        let scene = self.plan.scenes.get(self.scene_i).map(|s| s.name()).unwrap_or("-");
        match &self.rec {
            Some(r) => format!("BENCH {scene}: {} {:.1} s", r.kind.name(), r.t),
            None => format!("BENCH {scene}"),
        }
    }

    /// Set up the camera for this frame. Call before `Engine::update`.
    pub fn before_frame(&mut self, eng: &mut Engine, dt: f64) {
        if self.finished {
            return;
        }
        if self.rec.is_none() {
            self.start_segment(eng);
            if self.finished {
                return;
            }
        }
        let plan = self.plan.clone();
        let r = self.rec.as_mut().unwrap();
        r.t += dt;
        r.frames += 1;
        let cam = &mut eng.camera;
        match r.kind {
            Kind::Settle | Kind::Teleport => {}
            Kind::Poses => {
                let i = (r.frames / plan.pose_frames) as usize;
                let a = i as f64 * 2.39996; // golden angle: spread directions
                let off = DVec3::new(a.cos() * 12.0 * (i % 3) as f64, 0.0, a.sin() * 12.0 * (i % 3) as f64);
                let base = r.start_pos + off;
                let src = eng.streamer.source().clone();
                let y = (src.ground_height(base.x, base.z) + 1.8).max(r.start_pos.y - 40.0);
                cam.pos = voxel_core::WorldPos::from_metres(DVec3::new(base.x, y + (i % 4) as f64 * 6.0, base.z));
                cam.yaw = a as f32;
                cam.pitch = -0.45 + 0.12 * (i % 6) as f32;
            }
            Kind::Spin => {
                cam.yaw += std::f32::consts::PI * dt as f32;
                cam.pitch = -0.1;
            }
            Kind::Walk | Kind::Ride | Kind::Fly | Kind::Soak => {
                let speed = r.kind.speed() as f64;
                // Soak circles back on itself (radius 600 m); the others
                // turn gently.
                let mut turn = if r.kind == Kind::Soak { speed / 600.0 } else { 0.08 };
                // Finite scenes (lattice): circle tightly enough that the
                // path stays within the play radius of where it started.
                if let Some(radius) = eng.streamer.source().play_radius() {
                    turn = turn.max(speed / radius);
                }
                cam.yaw += (turn * dt) as f32;
                cam.pitch = if r.kind == Kind::Fly { -0.2 } else { -0.05 };
                let fwd = DVec3::new(cam.yaw.cos() as f64, 0.0, cam.yaw.sin() as f64);
                let p = cam.pos.to_metres() + fwd * speed * dt;
                let src = eng.streamer.source().clone();
                let ground = src.ground_height(p.x, p.z);
                let above = if r.kind == Kind::Fly { 40.0 } else { 1.8 };
                // Follow the ground smoothly (no snapping on cliffs).
                let target = ground + above;
                let y = p.y + (target - p.y) * (1.0 - (-6.0 * dt).exp());
                cam.pos = voxel_core::WorldPos::from_metres(DVec3::new(p.x, y, p.z));
            }
            Kind::Edit => {
                // One edit every 0.25 s on the ground ahead.
                let want = (r.t / 0.25) as usize;
                cam.yaw += 0.3 * dt as f32;
                if want > r.edits_done && r.edits_done < 20 {
                    r.edits_done += 1;
                    let fwd = DVec3::new(cam.yaw.cos() as f64, 0.0, cam.yaw.sin() as f64);
                    let p = cam.pos.to_metres() + fwd * 8.0;
                    let g = eng.streamer.source().ground_height(p.x, p.z);
                    let mode = if r.edits_done.is_multiple_of(2) {
                        EditMode::Carve
                    } else {
                        EditMode::Place
                    };
                    eng.apply_edit(mode, DVec3::new(p.x, g, p.z), Vec3::Y, None);
                }
            }
        }
    }

    fn start_segment(&mut self, eng: &mut Engine) {
        loop {
            let Some(&scene) = self.plan.scenes.get(self.scene_i) else {
                self.finished = true;
                return;
            };
            let segs = segments(&self.plan, self.scene_i == 0);
            if self.seg_i >= segs.len() {
                self.scene_i += 1;
                self.seg_i = 0;
                continue;
            }
            let kind = segs[self.seg_i];
            if self.seg_i == 0 {
                self.results.push(SceneResult {
                    scene: scene.name().into(),
                    segments: Vec::new(),
                });
                eng.set_scene(scene);
            }
            let moves = matches!(kind, Kind::Walk | Kind::Ride | Kind::Fly | Kind::Soak | Kind::Edit | Kind::Teleport);
            if moves && eng.streamer.source().play_radius().is_some() {
                // Finite scene: every moving segment starts from the spawn so
                // the circling paths stay inside it.
                let spawn = eng.streamer.source().spawn_point();
                eng.camera.pos = voxel_core::WorldPos::from_metres(spawn);
            }
            if kind == Kind::Teleport {
                let p = eng.camera.pos.to_metres();
                eng.teleport((p.x + 5000.0, p.z + 300.0));
            }
            if kind == Kind::Spin || kind == Kind::Walk || kind == Kind::Fly {
                // Each moving segment starts from the spawn view direction.
                eng.camera.pitch = -0.1;
            }
            eng.camera.speed = kind.speed().max(6.0);
            let st = eng.streamer.stats();
            self.rec = Some(Rec {
                kind,
                t: 0.0,
                started: std::time::Instant::now(),
                frames: 0,
                cpu_ms: Vec::new(),
                gpu_total: Vec::new(),
                passes: BTreeMap::new(),
                cover_min: None,
                upload_bytes: 0,
                pool_peak: 0.0,
                pool_full0: st.pool_full_events,
                queued_max: 0,
                mem: Vec::new(),
                scales: Vec::new(),
                full_at: None,
                idle_at: None,
                pose_samples: Vec::new(),
                pose_gpu: Vec::new(),
                start_pos: eng.camera.pos.to_metres(),
                edits_done: 0,
            });
            return;
        }
    }

    /// Record one frame. `gpu` holds the newest per-pass timings if new ones
    /// arrived this frame.
    pub fn after_frame(&mut self, eng: &Engine, cpu_ms: f64, gpu: Option<&[PassTiming]>, mem_mb: impl FnOnce() -> Option<f64>) {
        let plan = self.plan.clone();
        let Some(r) = self.rec.as_mut() else { return };
        let st = eng.streamer.stats();
        r.upload_bytes += st.uploaded_bytes_frame;
        r.pool_peak = r.pool_peak.max(eng.streamer.pools().fill());
        r.queued_max = r.queued_max.max(st.queued);
        if r.t > 1.0 {
            let c = st.level0_coverage_24m;
            r.cover_min = Some(r.cover_min.map_or(c, |m: f64| m.min(c)));
        }
        let wall = r.started.elapsed().as_secs_f64();
        if r.full_at.is_none() && st.level0_coverage_24m >= 1.0 {
            r.full_at = Some(wall);
        }
        if r.idle_at.is_none() && eng.streamer.idle() {
            r.idle_at = Some(wall);
        }
        if r.t - self.last_mem_t >= 1.0 || r.frames == 1 {
            self.last_mem_t = r.t;
            if let Some(m) = mem_mb() {
                r.mem.push(m);
            }
        }
        if r.frames == 1 {
            self.last_mem_t = 0.0;
        }
        // The first frames of a segment still show the last one's work.
        let measuring = r.frames > 3;
        if measuring {
            if let Some(sc) = eng.renderer.dynres_scale() {
                r.scales.push(sc as f64);
            }
            r.cpu_ms.push(cpu_ms);
            if let Some(l) = gpu {
                let total: f64 = l.iter().map(|p| p.ms).sum();
                r.gpu_total.push(total);
                for p in l {
                    r.passes.entry(p.name.to_string()).or_default().push(p.ms);
                }
                if r.kind == Kind::Poses && r.frames % plan.pose_frames >= plan.pose_frames / 2 {
                    r.pose_samples.push(total);
                }
            }
        }
        if r.kind == Kind::Poses && r.frames % plan.pose_frames == plan.pose_frames - 1 {
            if !r.pose_samples.is_empty() {
                r.pose_gpu.push(Percentiles::of(&r.pose_samples).median);
            }
            r.pose_samples.clear();
        }
        let done = match r.kind {
            Kind::Settle => r.idle_at.is_some() || wall >= plan.settle_max_s,
            Kind::Teleport => r.idle_at.is_some() && r.full_at.is_some() && r.frames > 30 || wall >= plan.teleport_max_s,
            Kind::Poses => r.frames >= plan.pose_frames * plan.poses as u32,
            Kind::Spin => r.t >= plan.segment_s * 0.5,
            Kind::Edit => r.edits_done >= 20 && (eng.streamer.idle() || r.t > plan.segment_s * 2.0),
            Kind::Soak => r.t >= plan.soak_s,
            _ => r.t >= plan.segment_s,
        };
        if done {
            let r = self.rec.take().unwrap();
            let frames = FrameStats {
                path: r.kind.name().into(),
                duration_s: r.t,
                cpu_frame_ms: Percentiles::of(&r.cpu_ms),
                gpu_total_ms: Percentiles::of(&r.gpu_total),
                passes_ms: r.passes.iter().map(|(k, v)| (k.clone(), Percentiles::of(v))).collect(),
                frames_over_16_6ms: r.cpu_ms.iter().filter(|&&x| x > 16.6).count(),
                frames_over_25ms: r.cpu_ms.iter().filter(|&&x| x > 25.0).count(),
            };
            let dynres_scale = ScaleDist::of(&r.scales);
            let seg = SegmentResult {
                dynres_scale,
                kind: Some(r.kind),
                name: r.kind.name().into(),
                seconds: r.t,
                frames,
                level0_coverage_min: r.cover_min,
                upload_mb_per_s: r.upload_bytes as f64 / 1e6 / r.t.max(1e-3),
                pool_fill_peak: r.pool_peak,
                pool_full_events: st.pool_full_events - r.pool_full0,
                queued_max: r.queued_max,
                memory_peak_mb: r.mem.iter().copied().reduce(f64::max),
                time_to_full_detail_s: r.full_at,
                time_to_idle_s: r.idle_at,
                pose_gpu_ms: r.pose_gpu,
            };
            println!(
                "  {:<14} {:>6.1} s  gpu p95 {:>6.2} ms  cpu p95 {:>6.2} ms  L0 cover min {}  idle {}",
                seg.name,
                seg.seconds,
                seg.frames.gpu_total_ms.p95,
                seg.frames.cpu_frame_ms.p95,
                seg.level0_coverage_min.map(|c| format!("{:.0}%", c * 100.0)).unwrap_or("-".into()),
                seg.time_to_idle_s.map(|t| format!("{t:.1} s")).unwrap_or("-".into()),
            );
            if let Some(d) = &seg.dynres_scale {
                println!(
                    "                 dynres scale mean {:.2}  p05 {:.2}  median {:.2}  min {:.2}  max {:.2}  changes {}",
                    d.mean, d.p05, d.median, d.min, d.max, d.changes
                );
            }
            if let Some(s) = self.results.last_mut() {
                s.segments.push(seg);
            }
            self.seg_i += 1;
        }
    }
}
