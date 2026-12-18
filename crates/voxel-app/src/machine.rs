//! Machine details and process memory, for results files and the HUD.

use serde::Serialize;
use std::process::Command;

#[derive(Clone, Debug, Default, Serialize)]
pub struct MachineInfo {
    pub os: String,
    pub os_version: String,
    pub model: String,
    pub chip: String,
    pub gpu_cores: Option<u32>,
    pub performance_cores: Option<u32>,
    pub efficiency_cores: Option<u32>,
    pub logical_cpus: usize,
    pub memory_gb: Option<f64>,
    pub power_source: Option<String>,
    pub low_power_mode: Option<bool>,
    pub thermal: Option<String>,
    /// Problems that make a run invalid per the plan's run conditions.
    pub warnings: Vec<String>,
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

impl MachineInfo {
    pub fn gather() -> Self {
        let mut m = MachineInfo {
            os: std::env::consts::OS.to_string(),
            logical_cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            ..Default::default()
        };
        if cfg!(target_os = "macos") {
            m.os_version = run("sw_vers", &["-productVersion"]).unwrap_or_default();
            m.model = run("sysctl", &["-n", "hw.model"]).unwrap_or_default();
            m.chip = run("sysctl", &["-n", "machdep.cpu.brand_string"]).unwrap_or_default();
            m.performance_cores = run("sysctl", &["-n", "hw.perflevel0.physicalcpu"]).and_then(|s| s.parse().ok());
            m.efficiency_cores = run("sysctl", &["-n", "hw.perflevel1.physicalcpu"]).and_then(|s| s.parse().ok());
            m.memory_gb = run("sysctl", &["-n", "hw.memsize"])
                .and_then(|s| s.parse::<f64>().ok())
                .map(|b| b / (1u64 << 30) as f64);
            m.gpu_cores = run("system_profiler", &["SPDisplaysDataType", "-json"]).and_then(|s| gpu_cores_from_profiler(&s));
            if let Some(b) = run("pmset", &["-g", "batt"]) {
                m.power_source = b.lines().next().and_then(|l| l.split('\'').nth(1)).map(str::to_string);
            }
            if let Some(g) = run("pmset", &["-g"]) {
                m.low_power_mode = g
                    .lines()
                    .find(|l| l.trim_start().starts_with("lowpowermode"))
                    .map(|l| l.split_whitespace().last() == Some("1"));
            }
            m.thermal = run("pmset", &["-g", "therm"]).map(|t| t.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("; "));
        } else {
            m.os_version = std::fs::read_to_string("/etc/os-release")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("PRETTY_NAME="))
                        .map(|l| l[12..].trim_matches('"').to_string())
                })
                .unwrap_or_default();
            m.chip = std::fs::read_to_string("/proc/cpuinfo")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("model name"))
                        .and_then(|l| l.split(':').nth(1))
                        .map(|s| s.trim().to_string())
                })
                .unwrap_or_default();
            m.memory_gb = std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .and_then(|k| k.parse::<f64>().ok())
                })
                .map(|kb| kb / (1u64 << 20) as f64);
        }
        if let Some(p) = &m.power_source
            && !p.contains("AC")
        {
            m.warnings.push(format!("running on {p}, plug in for a valid run"));
        }
        if m.low_power_mode == Some(true) {
            m.warnings.push("Low Power Mode is on".into());
        }
        if let Some(t) = &m.thermal
            && t.contains("Speed_Limit")
            && !t.contains("= 100")
        {
            m.warnings.push(format!("thermal limit active: {t}"));
        }
        m
    }

    /// Short machine name for file names, e.g. `apple-m5-10c`.
    pub fn slug(&self) -> String {
        let base = if self.chip.is_empty() { self.os.clone() } else { self.chip.clone() };
        let mut s: String = base
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        while s.contains("--") {
            s = s.replace("--", "-");
        }
        let s = s.trim_matches('-').chars().take(32).collect::<String>();
        match self.gpu_cores {
            Some(c) => format!("{s}-{c}c"),
            None => s,
        }
    }
}

fn gpu_cores_from_profiler(json: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("SPDisplaysDataType")?
        .as_array()?
        .iter()
        .find_map(|gpu| gpu.get("sppci_cores")?.as_str()?.parse().ok())
}

/// Physical memory footprint of this process in MB: the number Activity
/// Monitor shows as Memory on macOS (includes GPU allocations on unified
/// memory); the working set on Windows; resident set size elsewhere.
pub fn footprint_mb() -> Option<f64> {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        let r = unsafe {
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V2,
                &mut info as *mut libc::rusage_info_v2 as *mut libc::rusage_info_t,
            )
        };
        if r == 0 {
            return Some(info.ri_phys_footprint as f64 / (1u64 << 20) as f64);
        }
        None
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: `c` is a valid, sized PROCESS_MEMORY_COUNTERS.
        let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        if ok != 0 {
            return Some(c.WorkingSetSize as f64 / (1u64 << 20) as f64);
        }
        None
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let s = std::fs::read_to_string("/proc/self/status").ok()?;
        let kb: f64 = s
            .lines()
            .find(|l| l.starts_with("VmRSS:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        Some(kb / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_profiler_cores() {
        let j = r#"{"SPDisplaysDataType":[{"sppci_model":"Apple M5","sppci_cores":"10"}]}"#;
        assert_eq!(gpu_cores_from_profiler(j), Some(10));
    }

    #[test]
    fn slug_is_file_safe() {
        let m = MachineInfo {
            chip: "Apple M5".into(),
            gpu_cores: Some(10),
            ..Default::default()
        };
        assert_eq!(m.slug(), "apple-m5-10c");
    }

    #[test]
    fn footprint_is_positive() {
        assert!(footprint_mb().unwrap() > 0.0);
    }
}
