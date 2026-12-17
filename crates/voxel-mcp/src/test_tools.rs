//! Testing tools for agents: world checks, saved tests and test runs.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::checks::{self, CheckReport, CheckSpec, TestSpec, TestSummary};
use voxel_api::render::DebugView;

use crate::render_tools::{GoldenArgs, GoldenResult};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldCheckArgs {
    /// 1 to 500 checks. Each has "check": voxel | region | ray | ground |
    /// standable, its own fields, and an optional "label".
    pub checks: Vec<CheckSpec>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TestSaveArgs {
    /// Test name (a-z, 0-9, '-', '_'); saved as tests/checks/<name>.json.
    pub name: String,
    #[serde(flatten)]
    pub spec: TestSpec,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TestNameArgs {
    pub name: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct TestRunArgs {
    /// Tests to run; omit to run every saved test.
    #[serde(default)]
    pub names: Option<Vec<String>>,
}

#[derive(Serialize, JsonSchema)]
pub struct TestSaved {
    pub path: String,
    pub test: TestSummary,
}

#[derive(Serialize, JsonSchema)]
pub struct TestList {
    pub tests: Vec<TestSummary>,
}

#[derive(Serialize, JsonSchema)]
pub struct Deleted {
    pub deleted: String,
}

#[derive(Serialize, JsonSchema)]
pub struct TestOutcome {
    pub name: String,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    /// Check results (failures first).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<CheckReport>,
    pub goldens: Vec<GoldenResult>,
    /// Why the test could not run at all (missing world, no GPU, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

#[derive(Serialize, JsonSchema)]
pub struct TestRunReport {
    pub passed: bool,
    pub total: usize,
    pub failed: usize,
    /// One line per failure, for a quick read.
    pub failures: Vec<String>,
    pub tests: Vec<TestOutcome>,
}

impl VoxelServer {
    async fn run_test(&self, ct: &CancellationToken, name: String) -> TestOutcome {
        let mut out = TestOutcome {
            name: name.clone(),
            passed: false,
            world: None,
            checks: None,
            goldens: vec![],
            error: None,
        };
        let n2 = name.clone();
        let spec = match self
            .session_call(move |s| checks::test_load(&s.project_root()?, &n2, s.materials()))
            .await
        {
            Ok(s) => s,
            Err(e) => {
                out.error = Some(e);
                return out;
            }
        };
        out.world = spec.world.clone();
        if let Some(w) = spec.world.clone() {
            let open = self
                .session_call(move |s| {
                    if s.world_name().ok().as_deref() != Some(w.as_str()) {
                        s.world_open(&w)?;
                    }
                    Ok(())
                })
                .await;
            if let Err(e) = open {
                out.error = Some(e);
                return out;
            }
        }
        let mut passed = true;
        if !spec.checks.is_empty() {
            let c = spec.checks.clone();
            match self
                .run(ct.clone(), DEFAULT_TIMEOUT, move |s, cancel, _| checks::run(s, &c, cancel))
                .await
            {
                Ok(Json(r)) => {
                    passed &= r.passed;
                    out.checks = Some(r);
                }
                Err(ToolError(e)) => {
                    out.error = Some(e);
                    return out;
                }
            }
        }
        for g in spec.goldens {
            let args = GoldenArgs {
                name: g,
                camera: None,
                width: 0,
                height: 0,
                view: DebugView::default(),
                update: false,
                max_changed_fraction: 0.001,
            };
            match self.golden_inner(ct.clone(), args).await {
                Ok((_, r)) => {
                    passed &= r.passed;
                    out.goldens.push(r);
                }
                Err(e) => {
                    out.error = Some(e);
                    return out;
                }
            }
        }
        out.passed = passed;
        out
    }
}

fn failure_lines(t: &TestOutcome) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(e) = &t.error {
        v.push(format!("{}: could not run: {}", t.name, e.message));
    }
    if let Some(c) = &t.checks {
        for r in c.results.iter().filter(|r| !r.passed) {
            let label = r.label.clone().unwrap_or_else(|| format!("check {} ({})", r.index, r.check));
            v.push(format!("{}: {label}: {}", t.name, r.detail));
        }
    }
    for g in t.goldens.iter().filter(|g| !g.passed) {
        let pct = g.stats.as_ref().map(|s| s.changed_fraction * 100.0).unwrap_or(0.0);
        v.push(format!(
            "{}: golden {} differs ({pct:.2}% of pixels), see {}",
            t.name,
            g.name,
            g.diff_path.clone().unwrap_or_default()
        ));
    }
    v
}

#[tool_router(router = test_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Verify facts about the open world and get pass/fail per check, without changing anything. Kinds: voxel {at, expect: solid|empty|material}; region {min, max, solid_fraction: {min,max}, contains: [materials], excludes: [materials]}; ray {from, to | direction, hit (default true), distance: {min,max}, material} (hit=false with `to` = clear line of sight); ground {at: [x,z], height: {min,max}, material}; standable {at: [x,z], ground: {min,max}, height 1.8, width 0.6, below: y} (a character fits there; `below` = first floor under that height, for indoors). Give each a label such as \"door is open\". Use after every build step to confirm it did what you meant.",
        annotations(read_only_hint = true)
    )]
    async fn world_check(&self, ct: CancellationToken, Parameters(a): Parameters<WorldCheckArgs>) -> Result<Json<CheckReport>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, cancel, _| checks::run(s, &a.checks, cancel))
            .await
    }

    #[tool(
        description = "Save a named test (checks, as for world_check, plus optional golden image names, and the world to run on) in the project's tests/checks/, replacing one of the same name. Saved tests are versioned with the game; rerun them all with test_run after changes."
    )]
    async fn test_save(&self, Parameters(a): Parameters<TestSaveArgs>) -> Result<Json<TestSaved>, ToolError> {
        let r = self
            .session_call(move |s| {
                if !s.project_info()?.writable {
                    return Err(ApiError::new(voxel_api::ErrorCode::ReadOnly, "the project is open read-only"));
                }
                let root = s.project_root()?;
                let p = checks::test_save(&root, &a.name, &a.spec, s.materials())?;
                Ok(TestSaved {
                    path: p.strip_prefix(&root).unwrap_or(&p).display().to_string(),
                    test: TestSummary {
                        name: a.name,
                        description: a.spec.description,
                        world: a.spec.world,
                        checks: a.spec.checks.len(),
                        goldens: a.spec.goldens,
                    },
                })
            })
            .await;
        r.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "List the project's saved tests with their worlds and how many checks and goldens each has. Broken test files are listed as BROKEN.",
        annotations(read_only_hint = true)
    )]
    async fn test_list(&self) -> Result<Json<TestList>, ToolError> {
        self.session_call(|s| {
            Ok(TestList {
                tests: checks::test_list(&s.project_root()?, s.materials())?,
            })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Delete a saved test from the project's tests/checks/ folder.",
        annotations(destructive_hint = true)
    )]
    async fn test_delete(&self, Parameters(a): Parameters<TestNameArgs>) -> Result<Json<Deleted>, ToolError> {
        self.session_call(move |s| {
            if !s.project_info()?.writable {
                return Err(ApiError::new(voxel_api::ErrorCode::ReadOnly, "the project is open read-only"));
            }
            checks::test_delete(&s.project_root()?, &a.name)?;
            Ok(Deleted { deleted: a.name })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Run saved tests (all, or the named ones): their checks and golden images, each on its own world. Returns pass/fail per test and one line per failure. The world open before the run is open again afterwards. Run this after any change to catch regressions.",
        annotations(read_only_hint = true)
    )]
    async fn test_run(&self, ct: CancellationToken, Parameters(a): Parameters<TestRunArgs>) -> Result<Json<TestRunReport>, ToolError> {
        let go = async {
            let (names, before): (Vec<String>, Option<String>) = {
                let want = a.names.clone();
                self.session_call(move |s| {
                    let all: Vec<String> = checks::test_list(&s.project_root()?, s.materials())?
                        .into_iter()
                        .map(|t| t.name)
                        .collect();
                    let names = match want {
                        Some(n) if n.is_empty() => return Err(ApiError::invalid("names", "give at least one name, or omit it")),
                        Some(n) => n,
                        None if all.is_empty() => {
                            return Err(ApiError::new(voxel_api::ErrorCode::NotFound, "this project has no saved tests")
                                .with_hint("save one with test_save"));
                        }
                        None => all,
                    };
                    Ok((names, s.world_name().ok()))
                })
                .await?
            };
            let mut tests = Vec::with_capacity(names.len());
            for n in names {
                if ct.is_cancelled() {
                    return Err(ApiError::new(voxel_api::ErrorCode::Cancelled, "the test run was cancelled"));
                }
                tests.push(self.run_test(&ct, n).await);
            }
            if let Some(w) = before {
                let _ = self
                    .session_call(move |s| {
                        if s.world_name().ok().as_deref() != Some(w.as_str()) {
                            s.world_open(&w)?;
                        }
                        Ok(())
                    })
                    .await;
            }
            let failures: Vec<String> = tests.iter().flat_map(failure_lines).collect();
            let failed = tests.iter().filter(|t| !t.passed).count();
            Ok::<_, ApiError>(TestRunReport {
                passed: failed == 0,
                total: tests.len(),
                failed,
                failures,
                tests,
            })
        };
        go.await.map(Json).map_err(ToolError)
    }
}
