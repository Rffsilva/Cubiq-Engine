//! Long runs as background jobs: the engine benchmark and the GPU self test.
//!
//! They run as child processes of the engine binary (`cubiq bench`,
//! `cubiq selftest`), so a run can take many minutes without holding a tool
//! call open. An agent starts one, then polls `job_status` (which can wait
//! up to a minute for it to finish) and reads the summary. Finished bench
//! results land in `<projects folder>/bench-results/` as JSON and can be
//! compared with `bench_compare`.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use voxel_api::{ApiError, ApiResult, ErrorCode};

use crate::tools::{ToolError, VoxelServer};

const KEEP_LINES: usize = 400;
const KEEP_JOBS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Bench,
    Selftest,
    Steady,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    /// Exit code 0.
    Passed,
    /// Ran and reported a failure (exit code 1).
    Failed,
    /// Could not run (no GPU: exit code 2, or the program failed to start).
    Error,
    Cancelled,
}

struct Job {
    id: u32,
    kind: JobKind,
    command: String,
    started: Instant,
    started_at: SystemTime,
    ended: Option<Instant>,
    state: JobState,
    exit_code: Option<i32>,
    lines: VecDeque<String>,
    result_file: Option<PathBuf>,
    kill: Option<tokio::sync::oneshot::Sender<()>>,
}

/// Background jobs of one server (shared by its clones).
pub struct Jobs {
    exe: Option<PathBuf>,
    results_dir: PathBuf,
    next: Mutex<u32>,
    jobs: Mutex<BTreeMap<u32, Job>>,
    changed: tokio::sync::Notify,
}

impl Jobs {
    pub fn new(exe: Option<PathBuf>, results_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            exe,
            results_dir,
            next: Mutex::new(1),
            jobs: Mutex::default(),
            changed: tokio::sync::Notify::new(),
        })
    }

    /// The engine program this server was started from, if known.
    pub fn engine_exe(&self) -> Option<PathBuf> {
        self.exe.clone()
    }

    fn start(self: &Arc<Self>, kind: JobKind, args: Vec<String>) -> ApiResult<JobInfo> {
        let exe = self.exe.clone().ok_or_else(|| {
            ApiError::new(ErrorCode::FailedPrecondition, "this server can't start engine runs")
                .with_hint("run the server as `cubiq mcp` from the engine's release build")
        })?;
        {
            let jobs = self.jobs.lock().unwrap();
            if let Some(j) = jobs.values().find(|j| j.state == JobState::Running) {
                return Err(ApiError::new(
                    ErrorCode::FailedPrecondition,
                    format!("job {} ({:?}) is still running; runs share the GPU, so one at a time", j.id, j.kind),
                )
                .with_hint("wait with job_status, or stop it with job_cancel"));
            }
        }
        let mut cmd = tokio::process::Command::new(&exe);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(d) = self.results_dir.parent() {
            cmd.current_dir(d);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("could not start {}: {e}", exe.display())))?;
        let id = {
            let mut n = self.next.lock().unwrap();
            let id = *n;
            *n += 1;
            id
        };
        let (kill_tx, kill_rx) = tokio::sync::oneshot::channel();
        let command = format!("voxel {}", args.join(" "));
        {
            let mut jobs = self.jobs.lock().unwrap();
            jobs.insert(
                id,
                Job {
                    id,
                    kind,
                    command,
                    started: Instant::now(),
                    started_at: SystemTime::now(),
                    ended: None,
                    state: JobState::Running,
                    exit_code: None,
                    lines: VecDeque::new(),
                    result_file: None,
                    kill: Some(kill_tx),
                },
            );
            // Forget the oldest finished jobs.
            while jobs.len() > KEEP_JOBS {
                let Some(old) = jobs.values().find(|j| j.state != JobState::Running).map(|j| j.id) else {
                    break;
                };
                jobs.remove(&old);
            }
        }
        for stream in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let me = self.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stream).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    me.push_line(id, l);
                }
            });
        }
        let me = self.clone();
        tokio::spawn(async move {
            let status = tokio::select! {
                s = child.wait() => s.ok(),
                _ = kill_rx => {
                    let _ = child.kill().await;
                    None
                }
            };
            // Let the readers drain the last lines.
            tokio::time::sleep(Duration::from_millis(200)).await;
            me.finish(id, status.and_then(|s| s.code()), status.is_none());
        });
        Ok(self.info(id).expect("just added"))
    }

    fn push_line(&self, id: u32, line: String) {
        if let Some(j) = self.jobs.lock().unwrap().get_mut(&id) {
            if j.lines.len() == KEEP_LINES {
                j.lines.pop_front();
            }
            j.lines.push_back(line);
        }
    }

    fn finish(&self, id: u32, code: Option<i32>, cancelled: bool) {
        let newest = newest_result(&self.results_dir);
        if let Some(j) = self.jobs.lock().unwrap().get_mut(&id) {
            j.ended = Some(Instant::now());
            j.exit_code = code;
            j.kill = None;
            j.state = if cancelled {
                JobState::Cancelled
            } else {
                match code {
                    Some(0) => JobState::Passed,
                    Some(1) => JobState::Failed,
                    _ => JobState::Error,
                }
            };
            if j.kind == JobKind::Bench {
                j.result_file = newest.filter(|(_, t)| *t >= j.started_at).map(|(p, _)| p);
            }
        }
        self.changed.notify_waiters();
    }

    fn info(&self, id: u32) -> Option<JobInfo> {
        let jobs = self.jobs.lock().unwrap();
        jobs.get(&id).map(|j| JobInfo {
            id: j.id,
            kind: j.kind,
            state: j.state.clone(),
            command: j.command.clone(),
            elapsed_s: (j.ended.unwrap_or_else(Instant::now) - j.started).as_secs_f64(),
            exit_code: j.exit_code,
        })
    }

    fn cancel(&self, id: u32) -> ApiResult<()> {
        let mut jobs = self.jobs.lock().unwrap();
        let j = jobs.get_mut(&id).ok_or_else(|| no_job(id))?;
        match j.kill.take() {
            Some(k) => {
                let _ = k.send(());
                Ok(())
            }
            None => Err(ApiError::new(ErrorCode::FailedPrecondition, format!("job {id} has already ended"))),
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // Children are killed on drop of their handles; ask anyway.
        for j in self.jobs.get_mut().unwrap().values_mut() {
            if let Some(k) = j.kill.take() {
                let _ = k.send(());
            }
        }
    }
}

impl Jobs {
    /// How many benchmark results are saved, and the newest summarised.
    pub(crate) fn newest_summary(&self) -> (usize, Option<BenchSummary>) {
        let files = result_files(&self.results_dir);
        let newest = files.first().and_then(|(p, _)| read_summary(p).ok());
        (files.len(), newest)
    }
}

fn no_job(id: u32) -> ApiError {
    ApiError::new(ErrorCode::NotFound, format!("no job {id}"))
        .with_field("id")
        .with_hint("job_list shows this server's jobs")
}

fn newest_result(dir: &Path) -> Option<(PathBuf, SystemTime)> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
        .max_by_key(|(_, t)| *t)
}

fn result_files(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    v
}

// ------------------------------------------------------------ summaries

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckLine {
    pub name: String,
    /// PASS, FAIL, WARN or INFO.
    pub status: String,
    pub value: String,
    pub target: String,
    /// "measured" on this machine, or "estimated" for another one.
    pub basis: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SegmentLine {
    pub scene: String,
    pub segment: String,
    pub gpu_p95_ms: Option<f64>,
    pub cpu_p95_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BenchSummary {
    pub file: String,
    pub created_utc: String,
    pub commit: String,
    pub preset: String,
    pub machine: String,
    pub adapter: String,
    pub cpu_frame_p95_ms: Option<f64>,
    pub fails: usize,
    pub warns: usize,
    pub checks: Vec<CheckLine>,
    pub segments: Vec<SegmentLine>,
}

fn s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

fn read_summary(path: &Path) -> ApiResult<BenchSummary> {
    let text = std::fs::read_to_string(path).map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{}: {e}", path.display())))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))?;
    let checks: Vec<CheckLine> = v["checks"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| CheckLine {
                    name: s(&c["name"]),
                    status: s(&c["status"]),
                    value: s(&c["value"]),
                    target: s(&c["target"]),
                    basis: s(&c["basis"]),
                })
                .collect()
        })
        .unwrap_or_default();
    let mut segments = Vec::new();
    for sc in v["scenes"].as_array().into_iter().flatten() {
        for g in sc["segments"].as_array().into_iter().flatten() {
            segments.push(SegmentLine {
                scene: s(&sc["scene"]),
                segment: s(&g["name"]),
                gpu_p95_ms: g["frames"]["gpu_total_ms"]["p95"].as_f64(),
                cpu_p95_ms: g["frames"]["cpu_frame_ms"]["p95"].as_f64(),
            });
        }
    }
    let chip = s(&v["machine"]["chip"]);
    Ok(BenchSummary {
        file: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        created_utc: s(&v["created_utc"]),
        commit: s(&v["commit"]),
        preset: s(&v["settings"]["preset"]),
        machine: if chip.is_empty() { "unknown".into() } else { chip },
        adapter: format!("{} ({})", s(&v["adapter"]["name"]), s(&v["adapter"]["backend"])),
        cpu_frame_p95_ms: v["frames"]["cpu_frame_ms"]["p95"].as_f64(),
        fails: checks.iter().filter(|c| c.status == "FAIL").count(),
        warns: checks.iter().filter(|c| c.status == "WARN").count(),
        checks,
        segments,
    })
}

// ---------------------------------------------------------------- tools

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct JobInfo {
    pub id: u32,
    pub kind: JobKind,
    pub state: JobState,
    pub command: String,
    pub elapsed_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct JobStatus {
    #[serde(flatten)]
    pub job: JobInfo,
    /// The program's last output lines (progress while running).
    pub output: Vec<String>,
    /// A finished benchmark's results.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<BenchSummary>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct JobList {
    pub jobs: Vec<JobInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BenchArgs {
    /// "m1" (minimum-spec settings, default) or "m4" (high settings).
    #[serde(default = "m1")]
    pub preset: String,
    /// Scenes to run: any of "terrain", "forest", "city", "lattice".
    /// Default: all four (about 4 to 5 minutes).
    #[serde(default)]
    pub scenes: Option<Vec<String>>,
    /// Short smoke run (about a minute): fewer poses, shorter segments.
    #[serde(default)]
    pub quick: bool,
    /// No window: offscreen frames. Use on machines without a display;
    /// frame pacing is not measured then.
    #[serde(default)]
    pub headless: bool,
    /// Minutes of 20 m/s riding at the end (memory soak), default 0.
    #[serde(default)]
    pub soak_minutes: f64,
    /// Headless output size [width, height] (default 2560 x 1600).
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// GPU pool size factor (default from the preset). Lower it on small
    /// or software GPUs.
    #[serde(default)]
    pub pool_scale: Option<f64>,
    /// Skip the ray-speed calibration (saves about a minute).
    #[serde(default)]
    pub no_calibration: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SteadyArgs {
    /// "m1" (minimum-spec settings, default) or "m4" (high settings).
    #[serde(default = "m1")]
    pub preset: String,
    /// Any of "terrain", "forest", "city", "lattice". Default: the first
    /// three.
    #[serde(default)]
    pub scenes: Option<Vec<String>>,
    /// Any of "walk", "look", "ride", "dig", "people", "effects". Default:
    /// all.
    #[serde(default)]
    pub parts: Option<Vec<String>>,
    /// Seconds each part lasts, 1 to 60 (default 8).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Picture size [width, height] (default 2560 x 1600).
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    /// Refreshes of the screen a second, 20 to 240 (default 60).
    #[serde(default)]
    pub hz: Option<f64>,
    /// Always trace at full sharpness instead of lowering it to keep up.
    #[serde(default)]
    pub full_sharpness: bool,
    /// GPU pool size factor (default from the preset). Lower it on small
    /// or software GPUs.
    #[serde(default)]
    pub pool_scale: Option<f64>,
}

impl SteadyArgs {
    /// The command line that does it.
    fn command(&self) -> ApiResult<Vec<String>> {
        if self.preset != "m1" && self.preset != "m4" {
            return Err(ApiError::invalid("preset", "must be \"m1\" or \"m4\""));
        }
        let mut args = vec!["--preset".to_string(), self.preset.clone()];
        let number = |name: &str, v: Option<f64>, lo: f64, hi: f64| match v {
            Some(v) if !(lo..=hi).contains(&v) => Err(ApiError::invalid(name, format!("{lo} to {hi}"))),
            Some(v) => Ok(vec![format!("--{}", name.replace('_', "-")), v.to_string()]),
            None => Ok(Vec::new()),
        };
        args.extend(number("pool_scale", self.pool_scale, 0.05, 4.0)?);
        let own = [number("seconds", self.seconds, 1.0, 60.0)?, number("hz", self.hz, 20.0, 240.0)?];
        if self.full_sharpness {
            args.push("--no-dynres".into());
        }
        args.extend(["steady".into(), "--late".into()]);
        args.extend(own.into_iter().flatten());
        if let Some([w, h]) = self.size {
            if !(64..=8192).contains(&w) || !(64..=8192).contains(&h) {
                return Err(ApiError::invalid("size", "64 to 8192 pixels per side"));
            }
            args.extend(["--width".into(), w.to_string(), "--height".into(), h.to_string()]);
        }
        for (name, given, known) in [("scenes", &self.scenes, &SCENES[..]), ("parts", &self.parts, &PARTS[..])] {
            let Some(given) = given else { continue };
            if given.is_empty() {
                return Err(ApiError::invalid(name, "give at least one, or omit it"));
            }
            if let Some(bad) = given.iter().find(|x| !known.contains(&x.as_str())) {
                return Err(ApiError::invalid(name, format!("unknown '{bad}'")).with_hint(known.join(", ")));
            }
            args.extend([format!("--{name}"), given.join(",")]);
        }
        Ok(args)
    }
}

fn m1() -> String {
    "m1".into()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct JobIdArgs {
    pub id: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct JobStatusArgs {
    pub id: u32,
    /// Wait up to this many seconds (0 to 60) for the job to end before
    /// answering. Default 0: answer now.
    #[serde(default)]
    pub wait_s: f64,
    /// Output lines to return (default 20, at most 400).
    #[serde(default = "twenty")]
    pub lines: usize,
}

fn twenty() -> usize {
    20
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CompareArgs {
    /// Results file name in bench-results/ (from bench_results). Default:
    /// the second newest.
    #[serde(default)]
    pub before: Option<String>,
    /// Default: the newest.
    #[serde(default)]
    pub after: Option<String>,
    /// Slowdown counted as a regression, as a fraction (default 0.10).
    #[serde(default = "ten_percent")]
    pub tolerance: f64,
}

fn ten_percent() -> f64 {
    0.10
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BenchResultList {
    /// Folder the files are in.
    pub folder: String,
    /// Newest first.
    pub results: Vec<BenchSummary>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SegmentDelta {
    pub scene: String,
    pub segment: String,
    pub before_gpu_p95_ms: f64,
    pub after_gpu_p95_ms: f64,
    /// after / before - 1: positive is slower.
    pub change: f64,
    pub regression: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckChange {
    pub name: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BenchComparison {
    pub before: String,
    pub after: String,
    /// Same machine and preset: numbers are comparable.
    pub comparable: bool,
    pub regressions: usize,
    pub segments: Vec<SegmentDelta>,
    /// Checks whose status changed (PASS to FAIL and so on).
    pub check_changes: Vec<CheckChange>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

const SCENES: [&str; 4] = ["terrain", "forest", "city", "lattice"];
const PARTS: [&str; 6] = ["walk", "look", "ride", "dig", "people", "effects"];

#[tool_router(router = job_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Start the engine benchmark as a background job (a window opens unless headless). Full run about 4 to 5 minutes per preset; quick about 1 minute. Returns a job id: poll job_status (with wait_s up to 60) until it ends, then read its result. Close other GPU work first; one job at a time."
    )]
    async fn bench_run(&self, Parameters(a): Parameters<BenchArgs>) -> Result<Json<JobInfo>, ToolError> {
        let go = || -> ApiResult<JobInfo> {
            if a.preset != "m1" && a.preset != "m4" {
                return Err(ApiError::invalid("preset", "must be \"m1\" or \"m4\""));
            }
            if !(a.soak_minutes.is_finite() && (0.0..=60.0).contains(&a.soak_minutes)) {
                return Err(ApiError::invalid("soak_minutes", "0 to 60"));
            }
            let jobs = self.jobs();
            let mut args = vec!["--preset".to_string(), a.preset.clone()];
            if let Some(p) = a.pool_scale {
                if !(p.is_finite() && (0.05..=4.0).contains(&p)) {
                    return Err(ApiError::invalid("pool_scale", "0.05 to 4"));
                }
                args.push("--pool-scale".into());
                args.push(p.to_string());
            }
            args.push("bench".into());
            if let Some([w, h]) = a.size {
                if !(64..=8192).contains(&w) || !(64..=8192).contains(&h) {
                    return Err(ApiError::invalid("size", "64 to 8192 pixels per side"));
                }
                args.extend(["--width".into(), w.to_string(), "--height".into(), h.to_string()]);
            }
            if a.no_calibration {
                args.push("--no-calibration".into());
            }
            args.push("--out".into());
            args.push(jobs.results_dir.display().to_string());
            if let Some(sc) = &a.scenes {
                if sc.is_empty() {
                    return Err(ApiError::invalid("scenes", "give at least one scene, or omit it"));
                }
                if let Some(bad) = sc.iter().find(|x| !SCENES.contains(&x.as_str())) {
                    return Err(ApiError::invalid("scenes", format!("unknown scene '{bad}'")).with_hint("terrain, forest, city or lattice"));
                }
                args.push("--scenes".into());
                args.push(sc.join(","));
            }
            if a.quick {
                args.push("--quick".into());
            }
            if a.headless {
                args.push("--headless".into());
            }
            if a.soak_minutes > 0.0 {
                args.push("--soak-minutes".into());
                args.push(a.soak_minutes.to_string());
            }
            jobs.start(JobKind::Bench, args)
        };
        go().map(Json).map_err(ToolError)
    }

    #[tool(
        description = "Start the GPU self test as a background job: renders test scenes and compares them with the CPU reference (about 10 to 30 seconds). Poll job_status; passed means the GPU path is correct on this machine."
    )]
    async fn selftest_run(&self) -> Result<Json<JobInfo>, ToolError> {
        self.jobs()
            .start(JobKind::Selftest, vec!["selftest".into()])
            .map(Json)
            .map_err(ToolError)
    }

    #[tool(
        description = "Measure whether this computer holds a steady 60 frames a second, as a background job (no window, about 4 minutes; less with fewer scenes or parts). Walks, looks round, rides, digs, meets people and plays effects in the engine's scenes and counts the pictures that came on time; says for each late one what it waited for. Poll job_status, at the end with lines 400: the table is in them."
    )]
    async fn steady_run(&self, Parameters(a): Parameters<SteadyArgs>) -> Result<Json<JobInfo>, ToolError> {
        a.command()
            .and_then(|args| self.jobs().start(JobKind::Steady, args))
            .map(Json)
            .map_err(ToolError)
    }

    #[tool(
        description = "A job's state, elapsed time and latest output; with wait_s it waits (up to 60 s) for the job to end first. A finished benchmark includes its results: checks (PASS/FAIL/WARN) and per-segment GPU frame times.",
        annotations(read_only_hint = true)
    )]
    async fn job_status(&self, Parameters(a): Parameters<JobStatusArgs>) -> Result<Json<JobStatus>, ToolError> {
        let jobs = self.jobs();
        if !(a.wait_s.is_finite() && (0.0..=60.0).contains(&a.wait_s)) {
            return Err(ToolError(ApiError::invalid("wait_s", "0 to 60")));
        }
        if a.lines > KEEP_LINES {
            return Err(ToolError(ApiError::invalid("lines", format!("at most {KEEP_LINES}"))));
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs_f64(a.wait_s);
        loop {
            let notified = jobs.changed.notified();
            let info = jobs.info(a.id).ok_or_else(|| ToolError(no_job(a.id)))?;
            if info.state != JobState::Running || tokio::time::Instant::now() >= deadline {
                break;
            }
            let _ = tokio::time::timeout_at(deadline, notified).await;
        }
        let (info, output, file) = {
            let info = jobs.info(a.id).ok_or_else(|| ToolError(no_job(a.id)))?;
            let all = jobs.jobs.lock().unwrap();
            let j = &all[&a.id];
            let n = j.lines.len();
            (
                info,
                j.lines.iter().skip(n.saturating_sub(a.lines)).cloned().collect(),
                j.result_file.clone(),
            )
        };
        let result = match file {
            Some(f) => Some(read_summary(&f).map_err(ToolError)?),
            None => None,
        };
        Ok(Json(JobStatus { job: info, output, result }))
    }

    #[tool(
        description = "This server's recent background jobs (bench, selftest) with their state, newest last.",
        annotations(read_only_hint = true)
    )]
    async fn job_list(&self) -> Result<Json<JobList>, ToolError> {
        let jobs = self.jobs();
        let ids: Vec<u32> = jobs.jobs.lock().unwrap().keys().copied().collect();
        Ok(Json(JobList {
            jobs: ids.into_iter().filter_map(|id| jobs.info(id)).collect(),
        }))
    }

    #[tool(
        description = "Stop a running job (benchmark or self test); its partial output stays readable.",
        annotations(destructive_hint = true)
    )]
    async fn job_cancel(&self, Parameters(a): Parameters<JobIdArgs>) -> Result<Json<JobInfo>, ToolError> {
        let jobs = self.jobs();
        jobs.cancel(a.id).map_err(ToolError)?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while jobs.info(a.id).is_some_and(|i| i.state == JobState::Running) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        jobs.info(a.id).map(Json).ok_or_else(|| ToolError(no_job(a.id)))
    }

    #[tool(
        description = "Saved benchmark results (newest first) with their checks and frame times.",
        annotations(read_only_hint = true)
    )]
    async fn bench_results(&self) -> Result<Json<BenchResultList>, ToolError> {
        let jobs = self.jobs();
        let mut results = Vec::new();
        for (p, _) in result_files(&jobs.results_dir).into_iter().take(20) {
            if let Ok(s) = read_summary(&p) {
                results.push(s);
            }
        }
        Ok(Json(BenchResultList {
            folder: jobs.results_dir.display().to_string(),
            results,
        }))
    }

    #[tool(
        description = "Compare two benchmark results (default: the two newest): GPU frame time change per scene segment, regressions over the tolerance, and checks whose status changed. Use after an engine change to see whether it got slower.",
        annotations(read_only_hint = true)
    )]
    async fn bench_compare(&self, Parameters(a): Parameters<CompareArgs>) -> Result<Json<BenchComparison>, ToolError> {
        let jobs = self.jobs();
        let go = || -> ApiResult<BenchComparison> {
            if !(a.tolerance.is_finite() && (0.0..=10.0).contains(&a.tolerance)) {
                return Err(ApiError::invalid("tolerance", "0 to 10"));
            }
            let files = result_files(&jobs.results_dir);
            let pick = |name: &Option<String>, field: &str, nth: usize| -> ApiResult<PathBuf> {
                match name {
                    Some(n) => {
                        if n.contains('/') || n.contains('\\') || n.contains("..") {
                            return Err(ApiError::invalid(field, "a file name from bench_results"));
                        }
                        Ok(jobs.results_dir.join(n))
                    }
                    None => files.get(nth).map(|f| f.0.clone()).ok_or_else(|| {
                        ApiError::new(ErrorCode::NotFound, "need two benchmark results to compare").with_hint("run bench_run twice")
                    }),
                }
            };
            let after = read_summary(&pick(&a.after, "after", 0)?)?;
            let before = read_summary(&pick(&a.before, "before", 1)?)?;
            let comparable = before.machine == after.machine && before.preset == after.preset && before.adapter == after.adapter;
            let mut notes = Vec::new();
            if !comparable {
                notes.push(format!(
                    "different machine, adapter or preset ({} {} vs {} {}): frame times are not comparable",
                    before.machine, before.preset, after.machine, after.preset
                ));
            }
            let mut segments = Vec::new();
            for g in &after.segments {
                let Some(b) = before.segments.iter().find(|b| b.scene == g.scene && b.segment == g.segment) else {
                    continue;
                };
                if let (Some(x), Some(y)) = (b.gpu_p95_ms, g.gpu_p95_ms)
                    && x > 0.0
                {
                    let change = y / x - 1.0;
                    segments.push(SegmentDelta {
                        scene: g.scene.clone(),
                        segment: g.segment.clone(),
                        before_gpu_p95_ms: x,
                        after_gpu_p95_ms: y,
                        change,
                        regression: comparable && change > a.tolerance,
                    });
                }
            }
            let check_changes = after
                .checks
                .iter()
                .filter_map(|c| {
                    let b = before.checks.iter().find(|b| b.name == c.name)?;
                    (b.status != c.status).then(|| CheckChange {
                        name: c.name.clone(),
                        before: format!("{} ({})", b.status, b.value),
                        after: format!("{} ({})", c.status, c.value),
                    })
                })
                .collect();
            Ok(BenchComparison {
                regressions: segments.iter().filter(|s| s.regression).count(),
                before: before.file,
                after: after.file,
                comparable,
                segments,
                check_changes,
                notes,
            })
        };
        go().map(Json).map_err(ToolError)
    }
}

#[cfg(test)]
mod steady_tests {
    use super::*;

    fn command(a: serde_json::Value) -> ApiResult<String> {
        Ok(serde_json::from_value::<SteadyArgs>(a).unwrap().command()?.join(" "))
    }

    #[test]
    fn steady_runs_become_a_command_line() {
        assert_eq!(command(serde_json::json!({})).unwrap(), "--preset m1 steady --late");
        let all = serde_json::json!({
            "preset": "m4", "scenes": ["city", "forest"], "parts": ["dig"], "seconds": 3.5,
            "size": [640, 400], "hz": 120, "full_sharpness": true, "pool_scale": 0.5
        });
        assert_eq!(
            command(all).unwrap(),
            "--preset m4 --pool-scale 0.5 --no-dynres steady --late --seconds 3.5 --hz 120 \
             --width 640 --height 400 --scenes city,forest --parts dig"
        );
        for bad in [
            serde_json::json!({"parts": ["swim"]}),
            serde_json::json!({"scenes": []}),
            serde_json::json!({"seconds": 0}),
            serde_json::json!({"size": [1, 1]}),
        ] {
            assert!(command(bad.clone()).is_err(), "{bad}");
        }
    }
}
