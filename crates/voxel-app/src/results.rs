//! The benchmark results file and its pass/fail checks.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use voxel_core::Settings;
use voxel_render::AdapterSummary;
use voxel_render::calibration::CalibResult;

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
    /// Test-image GPU total p95: (pessimistic, optimistic) ms.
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
    pub volume_voxels: i32,
    pub calibration: Vec<CalibResult>,
    pub frames: FrameStats,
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

    pub fn compute_checks(&mut self) {
        let mut checks = Vec::new();
        let f = &self.frames;
        if f.cpu_frame_ms.count > 0 && !self.display.headless {
            // vsync intervals jitter around 16.67 ms; allow 5%.
            let ok = f.cpu_frame_ms.p95 <= 17.5 && f.frames_over_25ms == 0;
            checks.push(Check {
                name: "Test image holds 60 fps (frame p95, no frame over 25 ms)".into(),
                target: "p95 <= 17.5 ms, 0 over 25 ms".into(),
                value: format!("p95 {:.2} ms, {} over 25 ms", f.cpu_frame_ms.p95, f.frames_over_25ms),
                status: if ok { "PASS" } else { "FAIL" },
                basis: "measured",
            });
        }
        if f.gpu_total_ms.count > 0 {
            checks.push(Check {
                name: "Test image GPU time p95".into(),
                target: "<= 16.6 ms".into(),
                value: format!("{:.2} ms", f.gpu_total_ms.p95),
                status: if f.gpu_total_ms.p95 <= 16.6 { "PASS" } else { "FAIL" },
                basis: "measured",
            });
        }
        if let Some(v) = calib(&self.calibration, "coherent") {
            checks.push(Check {
                name: "Calibration, coherent rays, this machine".into(),
                target: format!(">= {NEEDED_MSTEPS_PER_MS} M steps/ms (M1 need)"),
                value: format!("{v:.2} M steps/ms"),
                status: "INFO",
                basis: "measured",
            });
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
                    checks.push(Check {
                        name: format!("Calibration, coherent rays, {label}"),
                        target: format!(
                            ">= {NEEDED_MSTEPS_PER_MS} M steps/ms; below {} stops P1",
                            NEEDED_MSTEPS_PER_MS / 2.0
                        ),
                        value: format!("{lo:.2} to {hi:.2} M steps/ms"),
                        status,
                        basis: "estimated",
                    });
                }
                if let Some((lo, hi)) = t.gpu_total_p95_ms {
                    checks.push(Check {
                        name: format!("Test image GPU time p95, {label}"),
                        target: "<= 16.6 ms".into(),
                        value: format!("{hi:.2} to {lo:.2} ms"),
                        status: if lo <= 16.6 { "PASS" } else { "FAIL" },
                        basis: "estimated",
                    });
                }
            }
        }
        checks.push(Check {
            name: "Results file has machine details and per-pass timings".into(),
            target: "present".into(),
            value: format!("{} passes timed", f.passes_ms.len()),
            status: if !f.passes_ms.is_empty() || !self.adapter.timestamp_queries {
                "PASS"
            } else {
                "FAIL"
            },
            basis: "measured",
        });
        if let Some(peak) = self.memory_peak_mb {
            checks.push(Check {
                name: "Process memory footprint (P0 has no voxel pools yet)".into(),
                target: format!("<= {} MB cap", self.settings.memory_cap_mb),
                value: format!("{peak:.0} MB peak"),
                status: if peak <= self.settings.memory_cap_mb as f64 {
                    "PASS"
                } else {
                    "FAIL"
                },
                basis: "measured",
            });
        }
        for w in &self.machine.warnings {
            checks.push(Check {
                name: "Run conditions".into(),
                target: "valid run".into(),
                value: w.clone(),
                status: "WARN",
                basis: "measured",
            });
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
