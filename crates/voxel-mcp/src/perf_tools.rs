//! Performance budgets and picking pixels in pictures.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::query::RayHit;
use voxel_api::render::{CameraPose, CameraSpec, Profile, ProfileRequest, RendererInfo, pixel_ray};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};

use crate::render_tools::{RENDER_TIMEOUT, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PerfArgs {
    /// Camera for the timed view. Omit when `baseline` names a saved one.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    #[serde(default = "w1280")]
    pub width: u32,
    #[serde(default = "h800")]
    pub height: u32,
    /// Frames timed after streaming settles (10 to 1000).
    #[serde(default = "f120")]
    pub frames: u32,
    /// Frame time budget in ms; the probe fails if the median is over it
    /// (default 16.7, 60 fps).
    #[serde(default = "ms60")]
    pub budget_ms: f64,
    /// Name of a saved baseline in tests/perf/: compare against it, or save
    /// this run as the baseline if none exists yet.
    #[serde(default)]
    pub baseline: Option<String>,
    /// Allowed slowdown against the baseline, as a fraction (default 0.15).
    #[serde(default = "tol")]
    pub tolerance: f64,
    /// Replace the saved baseline with this run.
    #[serde(default)]
    pub update: bool,
}

fn w1280() -> u32 {
    1280
}
fn h800() -> u32 {
    800
}
fn f120() -> u32 {
    120
}
fn ms60() -> f64 {
    1000.0 / 60.0
}
fn tol() -> f64 {
    0.15
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Baseline {
    camera: CameraPose,
    width: u32,
    height: u32,
    frames: u32,
    frame_ms_median: f64,
    gpu: String,
    created: String,
}

#[derive(Serialize, JsonSchema)]
pub struct PerfResult {
    pub passed: bool,
    pub budget_ms: f64,
    pub profile: Profile,
    pub camera: CameraPose,
    pub renderer: RendererInfo,
    /// "created", "updated", "faster", "same" or "slower" when a baseline
    /// was named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<String>,
    /// Median change against the baseline, as a fraction (+0.2 = 20% slower).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PickArgs {
    /// The camera the picture was taken with (copy it from the render
    /// result's `cameras`).
    pub camera: CameraSpec,
    /// Picture size in pixels.
    pub width: u32,
    pub height: u32,
    /// 1 to 64 [x, y] pixels (column, row), origin at the top left.
    pub pixels: Vec<[f64; 2]>,
}

#[derive(Serialize, JsonSchema)]
pub struct Picked {
    pub pixel: [f64; 2],
    /// What the pixel shows; null for sky.
    pub hit: Option<RayHit>,
}

#[derive(Serialize, JsonSchema)]
pub struct PickResult {
    pub picks: Vec<Picked>,
}

fn perf_dir(root: &std::path::Path) -> std::path::PathBuf {
    root.join("tests").join("perf")
}

impl VoxelServer {
    pub(crate) async fn perf_inner(&self, ct: CancellationToken, a: PerfArgs) -> ApiResult<PerfResult> {
        if !(10..=1000).contains(&a.frames) {
            return Err(ApiError::invalid("frames", "must be 10 to 1000"));
        }
        if !(a.budget_ms.is_finite() && a.budget_ms > 0.0) {
            return Err(ApiError::invalid("budget_ms", "must be a positive number"));
        }
        if !(a.tolerance.is_finite() && (0.0..=10.0).contains(&a.tolerance)) {
            return Err(ApiError::invalid("tolerance", "must be 0 to 10"));
        }
        let r = self.renderer()?;
        let (world, root) = self.session_call(|s| Ok((s.world_ref()?, s.project_root()?))).await?;
        let base_path = match &a.baseline {
            Some(n) => {
                voxel_project::validate_name("baseline", n).map_err(|e| ApiError::from(e).with_field("baseline"))?;
                Some(perf_dir(&root).join(format!("{n}.json")))
            }
            None => None,
        };
        let saved: Option<Baseline> = match &base_path {
            Some(p) if p.exists() => Some(
                serde_json::from_str(&voxel_project::fsutil::read_to_string(p)?)
                    .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))?,
            ),
            _ => None,
        };
        let (camera, width, height) = match (&a.camera, &saved) {
            (Some(c), _) => (c.resolve("camera")?, size("width", a.width)?, size("height", a.height)?),
            (None, Some(b)) => (b.camera, b.width, b.height),
            (None, None) => return Err(ApiError::invalid("camera", "give a camera, or a baseline that has one")),
        };
        let req = ProfileRequest {
            camera,
            width,
            height,
            frames: a.frames,
        };
        let cancel = Cancel::new(Some(RENDER_TIMEOUT));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let info = r.info();
        let res = tokio::task::spawn_blocking(move || r.profile(&world, &req, &cancel)).await;
        watcher.abort();
        let profile = res.map_err(|e| ApiError::internal(e.to_string()))??;

        let mut passed = profile.frame_ms_median <= a.budget_ms;
        let mut notes = vec![];
        if info.software {
            notes.push("software GPU: timings are not meaningful for the game; run on the Mac for real numbers".into());
        }
        if profile.timing_source == "wall clock" {
            notes.push("no GPU timestamps on this device: frame times include waiting and are approximate".into());
        }
        notes.push(format!(
            "measured on {}; slower machines (the M1 minimum spec) need their own run or an estimate",
            info.gpu
        ));
        if !passed {
            notes.push(format!(
                "median {:.2} ms is over the {:.2} ms budget",
                profile.frame_ms_median, a.budget_ms
            ));
        }
        let (mut outcome, mut change) = (None, None);
        if let Some(p) = &base_path {
            let write = || -> ApiResult<()> {
                voxel_project::fsutil::create_dir_all(&perf_dir(&root))?;
                let b = Baseline {
                    camera,
                    width,
                    height,
                    frames: a.frames,
                    frame_ms_median: profile.frame_ms_median,
                    gpu: info.gpu.clone(),
                    created: voxel_project::project::now_rfc3339(),
                };
                voxel_project::fsutil::atomic_write(p, serde_json::to_string_pretty(&b).unwrap().as_bytes())?;
                Ok(())
            };
            match (&saved, a.update) {
                (None, _) => {
                    write()?;
                    outcome = Some("created".to_string());
                }
                (Some(_), true) => {
                    write()?;
                    outcome = Some("updated".to_string());
                }
                (Some(b), false) => {
                    if b.gpu != info.gpu {
                        notes.push(format!(
                            "baseline was measured on {}, this run on {}: compare with care",
                            b.gpu, info.gpu
                        ));
                    }
                    let ch = profile.frame_ms_median / b.frame_ms_median.max(1e-6) - 1.0;
                    change = Some(ch);
                    let o = if ch > a.tolerance {
                        passed = false;
                        notes.push(format!(
                            "{:.0}% slower than baseline (allowed {:.0}%)",
                            ch * 100.0,
                            a.tolerance * 100.0
                        ));
                        "slower"
                    } else if ch < -a.tolerance {
                        "faster"
                    } else {
                        "same"
                    };
                    outcome = Some(o.to_string());
                }
            }
        }
        Ok(PerfResult {
            passed,
            budget_ms: a.budget_ms,
            profile,
            camera,
            renderer: info,
            baseline: outcome,
            change,
            notes,
        })
    }
}

#[tool_router(router = perf_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Performance budget check: time frames of one view of the open world as the game draws them (preset resolution scaling), after streaming settles. Returns median/p95 frame ms, per-pass GPU times, streaming and memory, pass/fail against budget_ms (default 16.7 = 60 fps). Name a baseline to save it in tests/perf/ and later fail on slowdowns. Numbers are only meaningful on a real GPU.",
        annotations(read_only_hint = false)
    )]
    async fn perf_probe(&self, ct: CancellationToken, Parameters(a): Parameters<PerfArgs>) -> Result<Json<PerfResult>, ToolError> {
        self.perf_inner(ct, a).await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "What is at given pixels of a picture: casts the same rays the renderer did and returns the voxel hit at each (point, material, normal, distance) or null for sky. Use with a render's camera and size to turn 'the thing at the top left of the image' into world coordinates.",
        annotations(read_only_hint = true)
    )]
    async fn pixel_pick(&self, ct: CancellationToken, Parameters(a): Parameters<PickArgs>) -> Result<Json<PickResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, cancel, _| {
            let cam = a.camera.resolve("camera")?;
            if a.width == 0 || a.height == 0 || a.width > 8192 || a.height > 8192 {
                return Err(ApiError::invalid("width", "picture size must be 1 to 8192 pixels"));
            }
            if a.pixels.is_empty() || a.pixels.len() > 64 {
                return Err(ApiError::invalid("pixels", "give 1 to 64 pixels"));
            }
            let mut picks = Vec::with_capacity(a.pixels.len());
            for (i, &[x, y]) in a.pixels.iter().enumerate() {
                if !(x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 && x < a.width as f64 && y < a.height as f64) {
                    return Err(ApiError::invalid(format!("pixels[{i}]"), "outside the picture"));
                }
                let d = pixel_ray(&cam, a.width, a.height, x.floor() + 0.5, y.floor() + 0.5);
                let hit = s.raycast(cam.position, d.to_array(), voxel_api::limits::MAX_RAY_DISTANCE, cancel)?;
                picks.push(Picked { pixel: [x, y], hit });
            }
            Ok(PickResult { picks })
        })
        .await
    }
}
