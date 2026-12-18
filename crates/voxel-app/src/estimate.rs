//! Estimating M1 and M4 performance from a run on another Apple GPU.
//!
//! Ricardo's test machine is an M5 MacBook Air; the targets are an M1 Air
//! (7-core GPU, the plan's worst case) and a base M4 (10-core GPU). Ray
//! traversal is bound by a mix of ALU work and memory traffic, so a
//! measured figure is scaled by both the FP32 throughput ratio and the
//! memory bandwidth ratio, and the more pessimistic of the two is what the
//! acceptance checks use. These are estimates, not measurements, and every
//! results file says so.
//!
//! Spec figures are approximate public numbers (FP32 TFLOPS from
//! flopper.io, bandwidth from Apple's spec pages), scaled by GPU core count
//! for variants that are not listed.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct GpuSpec {
    pub chip: &'static str,
    pub gpu_cores: u32,
    pub fp32_tflops: f64,
    pub bandwidth_gbs: f64,
}

pub const KNOWN: &[GpuSpec] = &[
    GpuSpec {
        chip: "Apple M1",
        gpu_cores: 7,
        fp32_tflops: 2.29,
        bandwidth_gbs: 68.25,
    },
    GpuSpec {
        chip: "Apple M1",
        gpu_cores: 8,
        fp32_tflops: 2.61,
        bandwidth_gbs: 68.25,
    },
    GpuSpec {
        chip: "Apple M4",
        gpu_cores: 8,
        fp32_tflops: 3.41,
        bandwidth_gbs: 120.0,
    },
    GpuSpec {
        chip: "Apple M4",
        gpu_cores: 10,
        fp32_tflops: 4.26,
        bandwidth_gbs: 120.0,
    },
    GpuSpec {
        chip: "Apple M5",
        gpu_cores: 8,
        fp32_tflops: 3.36,
        bandwidth_gbs: 153.0,
    },
    GpuSpec {
        chip: "Apple M5",
        gpu_cores: 10,
        fp32_tflops: 4.20,
        bandwidth_gbs: 153.0,
    },
];

/// The plan's minimum spec: M1 MacBook Air, 7-core GPU.
pub const TARGET_M1: GpuSpec = KNOWN[0];
/// The plan's high-settings machine: base M4, 10-core GPU.
pub const TARGET_M4: GpuSpec = KNOWN[3];

pub fn lookup(chip: &str, gpu_cores: Option<u32>) -> Option<GpuSpec> {
    let chip = chip.trim();
    let cores = gpu_cores?;
    KNOWN.iter().copied().find(|s| s.chip == chip && s.gpu_cores == cores)
}

#[derive(Clone, Debug, Serialize)]
pub struct Scaling {
    pub target: GpuSpec,
    pub measured_on: GpuSpec,
    pub compute_ratio: f64,
    pub bandwidth_ratio: f64,
    /// The smaller ratio: what acceptance checks use.
    pub conservative_ratio: f64,
    pub optimistic_ratio: f64,
}

impl Scaling {
    pub fn new(measured_on: GpuSpec, target: GpuSpec) -> Self {
        let c = target.fp32_tflops / measured_on.fp32_tflops;
        let b = target.bandwidth_gbs / measured_on.bandwidth_gbs;
        Self {
            target,
            measured_on,
            compute_ratio: c,
            bandwidth_ratio: b,
            conservative_ratio: c.min(b),
            optimistic_ratio: c.max(b),
        }
    }

    /// Throughput on the target (higher is better).
    pub fn throughput(&self, measured: f64) -> (f64, f64) {
        (measured * self.conservative_ratio, measured * self.optimistic_ratio)
    }

    /// GPU time on the target (lower is better): (pessimistic, optimistic).
    pub fn gpu_ms(&self, measured_ms: f64) -> (f64, f64) {
        (measured_ms / self.conservative_ratio, measured_ms / self.optimistic_ratio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m5_to_m1_is_bandwidth_bound() {
        let m5 = lookup("Apple M5", Some(10)).unwrap();
        let s = Scaling::new(m5, TARGET_M1);
        assert!((s.bandwidth_ratio - 68.25 / 153.0).abs() < 1e-9);
        assert_eq!(s.conservative_ratio, s.bandwidth_ratio);
        let (lo, hi) = s.throughput(20.0);
        assert!(lo < hi && lo > 8.0 && lo < 9.5);
    }

    #[test]
    fn unknown_chip_has_no_estimate() {
        assert!(lookup("llvmpipe", None).is_none());
        assert!(lookup("Apple M5", Some(12)).is_none());
    }

    #[test]
    fn same_machine_scales_by_one() {
        let s = Scaling::new(TARGET_M1, TARGET_M1);
        assert_eq!(s.gpu_ms(10.0), (10.0, 10.0));
    }
}
