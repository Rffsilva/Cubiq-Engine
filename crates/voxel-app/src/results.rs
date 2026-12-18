//! The benchmark results file and its pass/fail checks.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use voxel_core::Settings;
use voxel_render::AdapterSummary;
use voxel_render::calibration::CalibResult;

use crate::bench::{BenchPlan, Kind, SceneResult};
use crate::estimate::{self, Scaling};
use crate::machine::MachineInfo;
use crate::stats::Percentiles;

pub const COMMIT: &str = env!("VOXEL_GIT_COMMIT");

/// What the plan needs from P0 calibration: about 10 million hierarchy
/// steps per millisecond on M1 (200 M rays/s x 50 steps).
pub const NEEDED_MSTEPS_PER_MS: f64 = 10.0;

#[derive(Debug, Serialize)]
pub struct DisplayInfo {
    pub output: [u32; 2],
    pub internal: [u32; 2],
    pub scale_factor: f64,
    pub refresh_hz: Option<f64>,
    pub vsync: bool,
    pub fullscreen: bool,
    pub headless: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct FrameStats {
    pub path: String,
    pub duration_s: f64,
    pub cpu_frame_ms: Percentiles,
    pub gpu_total_ms: Percentiles,
    pub passes_ms: BTreeMap<String, Percentiles>,
    pub frames_over_16_6ms: usize,
    pub frames_over_25ms: usize,
}

#[derive(Debug, Serialize)]
pub struct TargetEstimate {
    pub scaling: Scaling,
    /// Calibration, coherent rays: (pessimistic, optimistic) M steps/ms.
    pub coherent_msteps_per_ms: Option<(f64, f64)>,
    pub incoherent_msteps_per_ms: Option<(f64, f64)>,
    /// World frame GPU total p95 (all scenes, normal use):
    /// (pessimistic, optimistic) ms at the same internal resolution.
    pub gpu_total_p95_ms: Option<(f64, f64)>,
}

#[derive(Debug, Serialize)]
pub struct Estimates {
    pub note: &'static str,
    pub m1: TargetEstimate,
    pub m4: TargetEstimate,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: String,
    pub target: String,
    pub value: String,
    /// PASS, FAIL, WARN or INFO.
    pub status: &'static str,
    /// "measured" on this machine, or "estimated" for M1 / M4.
    pub basis: &'static str,
}

#[derive(Debug, Serialize)]
pub struct BenchResults {
    pub schema: u32,
    pub phase: &'static str,
    pub created_utc: String,
    pub commit: &'static str,
    pub release_build: bool,
    pub machine: MachineInfo,
    pub adapter: AdapterSummary,
    pub settings: Settings,
    pub display: DisplayInfo,
    /// Calibration volume edge, voxels.
    pub volume_voxels: i32,
    pub calibration: Vec<CalibResult>,
    /// All measured segments with the camera in normal use (poses, spin,
    /// walk, ride, fly) together.
    pub frames: FrameStats,
    pub plan: Option<BenchPlan>,
    pub scenes: Vec<SceneResult>,
    /// GPU pool memory and the pool scale used.
    pub gpu_pools_mb: f64,
    pub pool_scale: f64,
    pub memory_mb_samples: Vec<f64>,
    pub memory_peak_mb: Option<f64>,
    pub estimates: Option<Estimates>,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
}

fn calib(results: &[CalibResult], mode: &str) -> Option<f64> {
    results.iter().find(|r| r.mode == mode).map(|r| r.million_steps_per_ms)
}

impl BenchResults {
    pub fn compute_estimates(&mut self) {
        let Some(measured_on) = estimate::lookup(&self.machine.chip, self.machine.gpu_cores) else {
            self.notes.push(format!(
                "No M1/M4 estimate: GPU '{}' with {:?} cores is not in the spec table (crates/voxel-app/src/estimate.rs).",
                self.machine.chip, self.machine.gpu_cores
            ));
            return;
        };
        let make = |target| {
            let s = Scaling::new(measured_on, target);
            TargetEstimate {
                coherent_msteps_per_ms: calib(&self.calibration, "coherent").map(|v| s.throughput(v)),
                incoherent_msteps_per_ms: calib(&self.calibration, "incoherent").map(|v| s.throughput(v)),
                gpu_total_p95_ms: (self.frames.gpu_total_ms.count > 0).then(|| s.gpu_ms(self.frames.gpu_total_ms.p95)),
                scaling: s,
            }
        };
        self.estimates = Some(Estimates {
            note: "Scaled from this machine by FP32 throughput and memory bandwidth ratios; the pessimistic end is used for checks. Estimates, not measurements.",
            m1: make(estimate::TARGET_M1),
            m4: make(estimate::TARGET_M4),
        });
    }

    fn segs(&self, kind: Kind) -> impl Iterator<Item = (&str, &crate::bench::SegmentResult)> {
        self.scenes.iter().flat_map(move |sc| {
            sc.segments
                .iter()
                .filter(move |s| s.kind == Some(kind))
                .map(move |s| (sc.scene.as_str(), s))
        })
    }

    /// Combine the normal-use segments into `frames`.
    pub fn aggregate(&mut self) {
        let mut agg = FrameStats {
            path: "all scenes: poses, spin, walk, ride, fly".into(),
            ..Default::default()
        };
        let mut cpu = Vec::new();
        let mut gpu = Vec::new();
        let mut passes: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for sc in &self.scenes {
            for s in &sc.segments {
                if !matches!(s.kind, Some(Kind::Poses | Kind::Spin | Kind::Walk | Kind::Ride | Kind::Fly)) {
                    continue;
                }
                agg.duration_s += s.seconds;
                agg.frames_over_16_6ms += s.frames.frames_over_16_6ms;
                agg.frames_over_25ms += s.frames.frames_over_25ms;
                // Percentiles do not merge exactly; weight each segment's
                // p95 by its frame count via repeated samples of its
                // median/p95/max (good enough for a summary; per-segment
                // numbers stay exact in `scenes`).
                let f = &s.frames;
                for (p, out) in [(&f.cpu_frame_ms, &mut cpu), (&f.gpu_total_ms, &mut gpu)] {
                    if p.count > 0 {
                        out.extend(std::iter::repeat_n(p.median, p.count * 90 / 100));
                        out.extend(std::iter::repeat_n(p.p95, p.count * 9 / 100));
                        out.extend(std::iter::repeat_n(p.max, (p.count / 100).max(1)));
                    }
                }
                for (k, p) in &f.passes_ms {
                    let e = passes.entry(k.clone()).or_default();
                    e.extend(std::iter::repeat_n(p.median, p.count * 95 / 100));
                    e.extend(std::iter::repeat_n(p.p95, (p.count * 5 / 100).max(1)));
                }
            }
        }
        agg.cpu_frame_ms = Percentiles::of(&cpu);
        agg.gpu_total_ms = Percentiles::of(&gpu);
        agg.passes_ms = passes.iter().map(|(k, v)| (k.clone(), Percentiles::of(v))).collect();
        self.frames = agg;
    }

    pub fn compute_checks(&mut self) {
        if self.pool_scale < 0.999 && !self.scenes.is_empty() {
            self.notes.push(format!(
                "World pools ran at {:.2}x the preset size (device limit or --pool-scale): detail and pool checks are not representative.",
                self.pool_scale
            ));
        }
        let mut checks = Vec::new();
        let f = &self.frames;
        let budget = self.settings.gpu_budget_ms as f64;
        let mut push = |name: String, target: String, value: String, status: &'static str, basis: &'static str| {
            checks.push(Check {
                name,
                target,
                value,
                status,
                basis,
            })
        };
        if f.cpu_frame_ms.count > 0 && !self.display.headless {
            let ok = f.cpu_frame_ms.p95 <= 17.5;
            push(
                "Holds 60 fps in normal use (frame p95)".into(),
                "p95 <= 17.5 ms".into(),
                format!("p95 {:.2} ms, {} frames over 25 ms", f.cpu_frame_ms.p95, f.frames_over_25ms),
                if ok { "PASS" } else { "FAIL" },
                "measured",
            );
        }
        if f.gpu_total_ms.count > 0 {
            push(
                "World GPU time p95, this machine".into(),
                format!("<= {budget} ms"),
                format!(
                    "{:.2} ms at {}x{}",
                    f.gpu_total_ms.p95, self.display.internal[0], self.display.internal[1]
                ),
                if f.gpu_total_ms.p95 <= budget { "PASS" } else { "FAIL" },
                "measured",
            );
        }
        for sc in &self.scenes {
            let mut g = Vec::new();
            for s in &sc.segments {
                if matches!(s.kind, Some(Kind::Poses | Kind::Spin | Kind::Walk | Kind::Ride | Kind::Fly)) && s.frames.gpu_total_ms.count > 0
                {
                    g.push(s.frames.gpu_total_ms.p95);
                }
            }
            if let Some(worst) = g.into_iter().reduce(f64::max) {
                push(
                    format!("Worst segment GPU p95, {}", sc.scene),
                    format!("<= {budget} ms"),
                    format!("{worst:.2} ms"),
                    if worst <= budget { "PASS" } else { "FAIL" },
                    "measured",
                );
            }
        }
        for (kind, label) in [(Kind::Walk, "6 m/s"), (Kind::Ride, "20 m/s")] {
            let worst = self
                .segs(kind)
                .filter_map(|(sc, s)| s.level0_coverage_min.map(|c| (sc.to_string(), c)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((sc, c)) = worst {
                push(
                    format!("Full detail near the camera at {label} (level-0 chunks within 24 m loaded)"),
                    ">= 98% at all times".into(),
                    format!("lowest {:.1}% ({sc})", c * 100.0),
                    if c >= 0.98 { "PASS" } else { "FAIL" },
                    "measured",
                );
            }
        }
        let fly = self.segs(Kind::Fly).filter_map(|(_, s)| s.level0_coverage_min).reduce(f64::min);
        if let Some(c) = fly {
            push(
                "Detail at 60 m/s (lag allowed)".into(),
                "no holes; coarser detail ok".into(),
                format!("lowest level-0 cover {:.1}%", c * 100.0),
                "INFO",
                "measured",
            );
        }
        let tp = self
            .segs(Kind::Teleport)
            .filter_map(|(sc, s)| s.time_to_full_detail_s.map(|t| (sc.to_string(), t)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((sc, t)) = tp {
            push(
                "Teleport 5 km: full detail near the camera".into(),
                "<= 3 s".into(),
                format!("{t:.2} s worst ({sc})"),
                if t <= 3.0 { "PASS" } else { "WARN" },
                "measured",
            );
        }
        let full = self
            .segs(Kind::Walk)
            .chain(self.segs(Kind::Ride))
            .map(|(_, s)| s.pool_full_events)
            .sum::<u64>();
        if !self.scenes.is_empty() {
            push(
                "Pools never full while walking or riding".into(),
                "0 pool-full events".into(),
                format!("{full}"),
                if full == 0 { "PASS" } else { "WARN" },
                "measured",
            );
        }
        let edit = self
            .segs(Kind::Edit)
            .filter_map(|(_, s)| s.frames.cpu_frame_ms.count.gt(&0).then_some(s.frames.cpu_frame_ms.p95))
            .reduce(f64::max);
        if let Some(p) = edit
            && !self.display.headless
        {
            push(
                "Editing keeps 60 fps (frame p95 while editing)".into(),
                "p95 <= 17.5 ms".into(),
                format!("{p:.2} ms"),
                if p <= 17.5 { "PASS" } else { "FAIL" },
                "measured",
            );
        }
        if let Some(v) = calib(&self.calibration, "coherent") {
            push(
                "Calibration, coherent rays, this machine".into(),
                format!(">= {NEEDED_MSTEPS_PER_MS} M steps/ms (M1 need)"),
                format!("{v:.2} M steps/ms"),
                "INFO",
                "measured",
            );
        }
        if let Some(e) = &self.estimates {
            for (label, t) in [("M1 Air 7-core", &e.m1), ("M4 10-core", &e.m4)] {
                if let Some((lo, hi)) = t.coherent_msteps_per_ms {
                    let status = if lo >= NEEDED_MSTEPS_PER_MS {
                        "PASS"
                    } else if lo >= NEEDED_MSTEPS_PER_MS / 2.0 {
                        "WARN"
                    } else {
                        "FAIL"
                    };
                    push(
                        format!("Calibration, coherent rays, {label}"),
                        format!(">= {NEEDED_MSTEPS_PER_MS} M steps/ms"),
                        format!("{lo:.2} to {hi:.2} M steps/ms"),
                        status,
                        "estimated",
                    );
                }
                if let Some((lo, hi)) = t.gpu_total_p95_ms {
                    push(
                        format!("World GPU time p95, {label}, at this run's internal resolution"),
                        format!("<= {budget} ms"),
                        format!("{hi:.2} to {lo:.2} ms"),
                        if lo <= budget { "PASS" } else { "FAIL" },
                        "estimated",
                    );
                }
            }
        }
        push(
            "Results file has machine details and per-pass timings".into(),
            "present".into(),
            format!("{} passes timed", f.passes_ms.len()),
            if !f.passes_ms.is_empty() || !self.adapter.timestamp_queries {
                "PASS"
            } else {
                "FAIL"
            },
            "measured",
        );
        if let Some(peak) = self.memory_peak_mb {
            push(
                "Process memory footprint (unified memory: includes GPU pools)".into(),
                format!("<= {} MB cap", self.settings.memory_cap_mb),
                format!("{peak:.0} MB peak ({:.0} MB GPU pools)", self.gpu_pools_mb),
                if peak <= self.settings.memory_cap_mb as f64 {
                    "PASS"
                } else {
                    "FAIL"
                },
                "measured",
            );
        }
        if let Some(s) = self.segs(Kind::Soak).next().map(|(_, s)| s) {
            push(
                "Soak: memory stays flat".into(),
                "peak within 5% of the start".into(),
                format!("{:.0} MB peak over {:.0} s", s.memory_peak_mb.unwrap_or(0.0), s.seconds),
                "INFO",
                "measured",
            );
        }
        for w in &self.machine.warnings {
            push("Run conditions".into(), "valid run".into(), w.clone(), "WARN", "measured");
        }
        self.checks = checks;
    }

    pub fn write(&self, dir: &Path) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let date = self.created_utc.get(..10).unwrap_or("unknown");
        let path = dir.join(format!("{date}-{}-{}-{}.json", self.machine.slug(), self.settings.preset, COMMIT));
        std::fs::write(&path, serde_json::to_string_pretty(self).expect("serialisable"))?;
        Ok(path)
    }

    pub fn print_summary(&self) {
        println!();
        println!("== Voxel engine {} benchmark ==", self.phase);
        println!(
            "machine: {} ({} GPU cores), {} | adapter: {} ({})",
            if self.machine.chip.is_empty() {
                "unknown"
            } else {
                &self.machine.chip
            },
            self.machine.gpu_cores.map(|c| c.to_string()).unwrap_or("?".into()),
            self.machine.os_version,
            self.adapter.name,
            self.adapter.backend
        );
        println!(
            "preset: {} | commit: {} | timer: {}",
            self.settings.preset,
            self.commit,
            if self.adapter.timestamp_queries {
                "GPU timestamps"
            } else {
                "wall clock"
            }
        );
        for c in &self.calibration {
            println!(
                "calibration {:<10} {:>8.2} M steps/ms  (fixed {:.3} ms, {}x{}, {})",
                c.mode, c.million_steps_per_ms, c.fixed_ms, c.width, c.height, c.timer
            );
        }
        for sc in &self.scenes {
            println!("scene {}:", sc.scene);
            for g in &sc.segments {
                println!(
                    "  {:<14} {:>6.1} s  gpu p95 {:>6.2}  cpu p95 {:>6.2} ms  L0 cover min {}  upload {:.1} MB/s  pools {:.0}%",
                    g.name,
                    g.seconds,
                    g.frames.gpu_total_ms.p95,
                    g.frames.cpu_frame_ms.p95,
                    g.level0_coverage_min.map(|c| format!("{:.0}%", c * 100.0)).unwrap_or("-".into()),
                    g.upload_mb_per_s,
                    g.pool_fill_peak * 100.0
                );
            }
        }
        let f = &self.frames;
        if f.cpu_frame_ms.count > 0 {
            println!(
                "frames ({}): {} in {:.1} s | CPU frame median {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
                f.path,
                f.cpu_frame_ms.count,
                f.duration_s,
                f.cpu_frame_ms.median,
                f.cpu_frame_ms.p95,
                f.cpu_frame_ms.p99,
                f.cpu_frame_ms.max
            );
        }
        for (name, p) in &f.passes_ms {
            println!("  pass {:<14} median {:.3} p95 {:.3} max {:.3} ms", name, p.median, p.p95, p.max);
        }
        if let Some(e) = &self.estimates {
            println!(
                "estimates from {} {}-core: M1 x{:.2}..x{:.2}, M4 x{:.2}..x{:.2} (pessimistic..optimistic)",
                e.m1.scaling.measured_on.chip,
                e.m1.scaling.measured_on.gpu_cores,
                e.m1.scaling.conservative_ratio,
                e.m1.scaling.optimistic_ratio,
                e.m4.scaling.conservative_ratio,
                e.m4.scaling.optimistic_ratio
            );
        }
        println!();
        for c in &self.checks {
            println!("[{:<4}] {:<9} {} : {} (target {})", c.status, c.basis, c.name, c.value, c.target);
        }
        for n in &self.notes {
            println!("note: {n}");
        }
    }
}

/// UTC timestamp without a date-time dependency.
pub fn now_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc_format() {
        let s = super::now_utc();
        assert_eq!(s.len(), 20);
        assert!(s.starts_with("20"));
    }
}
