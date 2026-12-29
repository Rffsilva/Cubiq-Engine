//! "Is the game OK?" over MCP: game_check plays a world's game to the end
//! with bot players and returns pass/fail with reasons; game_check_all
//! does it for every world and saved play test of the project.

use std::time::Duration;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::CameraSpec;
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};

use crate::gamecheck::{self, CheckPlan, GameReport, SavedCheckTest, WinCondition};
use crate::play::{play_test_names, play_test_path};
use crate::render_tools::rel;
use crate::tools::{ToolError, VoxelServer};

/// Real minutes one world's check may take when nobody says.
const MAX_MINUTES: f64 = 5.0;
/// Time past `max_minutes` for a check to end what it is doing (a path
/// search, the last ticks) before it is cut off without a result.
const CHECK_GRACE: Duration = Duration::from_secs(180);

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameCheckArgs {
    /// World to check (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    /// Bot players, 1 to 8 (default 2, or as many as the game lets in),
    /// named p1, p2, ...
    #[serde(default)]
    pub players: Option<usize>,
    /// Names of the triggers or entities players must reach. Default:
    /// found automatically (entities named or of a kind like goal, finish,
    /// exit, win, flag, coin, star, gem, treasure, chest, trophy, portal,
    /// checkpoint; else every trigger that isn't a hazard).
    #[serde(default)]
    pub goals: Option<Vec<String>>,
    /// What winning looks like when scripts announce it, such as
    /// {"hud_contains": "you win"} or {"prop": "score", "at_least": 10}.
    #[serde(default)]
    pub win: Option<WinCondition>,
    /// Game seconds allowed per goal (default 90, 5 to 600).
    #[serde(default)]
    pub time_limit_s: Option<f64>,
    /// Real minutes the check may take (default 5, 0.01 to 600). When they
    /// are up it stops where it is and reports what it saw; goals it had
    /// no time for are marked `out_of_time`. Large worlds with many goals
    /// need more, or `goals` that name the few that matter.
    #[serde(default)]
    pub max_minutes: Option<f64>,
    /// Bots run instead of walk.
    #[serde(default)]
    pub run: bool,
    /// Save the run as a play test, tests/play/<name>.json, that
    /// play_test_run repeats (checks: trigger goals entered, the win shows,
    /// no errors).
    #[serde(default)]
    pub save_as: Option<String>,
    /// Keep `goals`, `win`, `time_limit_s`, `max_minutes` and `run` as this world's
    /// check settings (tests/checks/<world>.json): later game_check calls
    /// without goals or win, game_check_all and `cubiq check` use them.
    #[serde(default)]
    pub remember: bool,
    /// Also time rendering the world from the first spawn (needs a GPU
    /// renderer; skipped with a note when headless).
    #[serde(default)]
    pub render_perf: bool,
    /// How well the bots play: "expert" (default: the best line, exact
    /// jumps), "casual" (walks) or "novice" (walks, stops to look around,
    /// misjudges some gap jumps). playtest_report plays all three.
    #[serde(default)]
    pub skill: Option<gamecheck::Skill>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameCheckAllArgs {
    /// Bot players per world (default 2).
    #[serde(default)]
    pub players: Option<usize>,
    /// Game seconds allowed per goal (default: each world's saved check
    /// settings, else 90).
    #[serde(default)]
    pub time_limit_s: Option<f64>,
    /// Real minutes allowed per world (default: each world's saved check
    /// settings, else 5).
    #[serde(default)]
    pub max_minutes: Option<f64>,
    /// Skip the saved play tests.
    #[serde(default)]
    pub skip_tests: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckRow {
    /// "world" or "play_test".
    pub kind: String,
    pub name: String,
    pub passed: bool,
    /// Goals reached / goals, for worlds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goals: Option<String>,
    /// Server tick p95 ms, measured on this machine (worlds).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick_p95_ms: Option<f64>,
    /// The first problem, in words.
    pub problem: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GameCheckAll {
    pub passed: bool,
    pub worlds_passed: usize,
    pub worlds_failed: usize,
    pub tests_passed: usize,
    pub tests_failed: usize,
    pub rows: Vec<CheckRow>,
    /// The rows as a text table.
    pub table: String,
    /// The world's full report for each failed world (summary and
    /// suggestions); run game_check on it for everything.
    pub failures: Vec<String>,
}

/// A world's remembered check settings: tests/checks/<world>.json. Game
/// templates write one, so their win is known without being told.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct SavedCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win: Option<WinCondition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_minutes: Option<f64>,
    #[serde(default)]
    pub run: bool,
}

pub(crate) fn saved_check_path(root: &std::path::Path, world: &str) -> std::path::PathBuf {
    root.join("tests").join("checks").join(format!("{world}.json"))
}

/// The settings remembered for `world`, if any (a broken file is an error
/// that names it).
pub(crate) fn saved_check(root: &std::path::Path, world: &str) -> ApiResult<Option<SavedCheck>> {
    let path = saved_check_path(root, world);
    match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| {
            ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display()))
                .with_hint("fix or delete the file, or save new settings with game_check {\"remember\": true}")
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ApiError::internal(format!("{}: {e}", path.display()))),
    }
}

/// How many players a game lets in, from the refusal of one too many.
fn full_at(message: &str) -> Option<usize> {
    let (_, rest) = message.split_once("the server is full (")?;
    rest.split(' ').next()?.parse().ok()
}

fn plan_from(a: &GameCheckArgs) -> ApiResult<CheckPlan> {
    let n = a.players.unwrap_or(2);
    if !(1..=8).contains(&n) {
        return Err(ApiError::invalid("players", "1 to 8"));
    }
    let limit = a.time_limit_s.unwrap_or(90.0);
    if !(limit.is_finite() && (5.0..=600.0).contains(&limit)) {
        return Err(ApiError::invalid("time_limit_s", "5 to 600 seconds"));
    }
    let minutes = a.max_minutes.unwrap_or(MAX_MINUTES);
    if !(minutes.is_finite() && (0.01..=600.0).contains(&minutes)) {
        return Err(ApiError::invalid("max_minutes", "0.01 to 600 minutes"));
    }
    if let Some(w) = &a.win {
        w.validate()?;
    }
    let goals = a.goals.clone().unwrap_or_default();
    if goals.len() > gamecheck::MAX_GOALS {
        return Err(ApiError::invalid("goals", format!("at most {}", gamecheck::MAX_GOALS)));
    }
    if goals.iter().any(|g| g.is_empty()) {
        return Err(ApiError::invalid("goals", "names can't be empty"));
    }
    Ok(CheckPlan {
        bots: (1..=n).map(|i| format!("p{i}")).collect(),
        goals,
        win: a.win.clone(),
        time_limit: (limit * voxel_sim::TICK_HZ as f64).round() as u64,
        max_real: Duration::from_secs_f64(minutes * 60.0),
        run: a.run && !matches!(a.skill, Some(gamecheck::Skill::Casual | gamecheck::Skill::Novice)),
        skill: a.skill.unwrap_or_default(),
    })
}

fn worst_problem(r: &GameReport) -> String {
    r.checks
        .iter()
        .find(|c| !c.passed)
        .map(|c| format!("{}: {}", c.name, c.detail))
        .unwrap_or_else(|| "ok".into())
}

fn table(rows: &[CheckRow]) -> String {
    let mut t = String::from("result | kind | name | goals | tick p95 ms | first problem\n");
    for r in rows {
        let mut problem = r.problem.clone();
        if problem.chars().count() > 120 {
            problem = problem.chars().take(117).collect::<String>() + "...";
        }
        t.push_str(&format!(
            "{} | {} | {} | {} | {} | {}\n",
            if r.passed { "PASS" } else { "FAIL" },
            r.kind,
            r.name,
            r.goals.clone().unwrap_or_else(|| "-".into()),
            r.tick_p95_ms.map_or("-".into(), |x| format!("{x:.2}")),
            problem
        ));
    }
    t
}

impl VoxelServer {
    /// Open `project` and run game_check_all on it.
    pub(crate) async fn check_all_direct(
        &self,
        project: String,
        players: Option<usize>,
        time_limit_s: Option<f64>,
        max_minutes: Option<f64>,
    ) -> ApiResult<GameCheckAll> {
        self.session_call(move |s| s.project_open(&project).map(|_| ())).await?;
        let args = GameCheckAllArgs {
            players,
            time_limit_s,
            max_minutes,
            skip_tests: false,
        };
        self.game_check_all(CancellationToken::new(), Parameters(args))
            .await
            .map(|j| j.0)
            .map_err(|e| e.0)
    }

    /// One check, start to end: play, judge, then optionally time
    /// rendering and save the run as a play test.
    pub(crate) async fn game_check_inner(&self, ct: CancellationToken, mut a: GameCheckArgs) -> ApiResult<GameReport> {
        let root = self.session_call(|s| s.project_root()).await?;
        let world_for_settings = match &a.world {
            Some(w) => w.clone(),
            None => self.session_call(|s| s.world_name()).await?,
        };
        let mut used_saved = false;
        if a.remember {
            plan_from(&a)?;
            let saved = SavedCheck {
                goals: a.goals.clone(),
                win: a.win.clone(),
                time_limit_s: a.time_limit_s,
                max_minutes: a.max_minutes,
                run: a.run,
            };
            let path = saved_check_path(&root, &world_for_settings);
            let bytes = serde_json::to_vec_pretty(&saved).map_err(|e| ApiError::internal(e.to_string()))?;
            std::fs::create_dir_all(path.parent().expect("tests/checks"))
                .and_then(|_| std::fs::write(&path, bytes))
                .map_err(|e| ApiError::internal(format!("{}: {e}", path.display())))?;
        } else if a.goals.is_none()
            && a.win.is_none()
            && let Some(saved) = saved_check(&root, &world_for_settings)?
        {
            a.goals = saved.goals;
            a.win = saved.win;
            a.time_limit_s = a.time_limit_s.or(saved.time_limit_s);
            a.max_minutes = a.max_minutes.or(saved.max_minutes);
            a.run |= saved.run;
            used_saved = true;
        }
        let mut plan = plan_from(&a)?;
        let test_path = match &a.save_as {
            Some(n) => {
                let root = self.session_call(|s| s.project_root()).await?;
                Some((n.clone(), play_test_path(&root, n).map_err(|e| e.with_field("save_as"))?, root))
            }
            None => None,
        };
        // The check uses the play folder: stop any running game first.
        let slot = self.play_slot().clone();
        tokio::task::spawn_blocking(move || slot.lock().unwrap().take())
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let world_name = match &a.world {
            Some(w) => w.clone(),
            None => self.session_call(|s| s.world_name()).await?,
        };
        let mut started = self.start_play(Some(world_name.clone()), plan.bots.clone(), None).await;
        // Nobody asked for two players: a game made for one gets one.
        if a.players.is_none()
            && let Err(e) = &started
            && let Some(room) = full_at(&e.message).filter(|n| (1..plan.bots.len()).contains(n))
        {
            plan.bots.truncate(room);
            started = self.start_play(Some(world_name.clone()), plan.bots.clone(), None).await;
        }
        let session = match started {
            Ok(s) => s,
            Err(e) if e.code == ErrorCode::InvalidArgument || e.code == ErrorCode::NotFound => return Err(e),
            Err(e) => return Ok(gamecheck::not_started(&world_name, &e)),
        };
        let cancel = Cancel::new(Some(plan.max_real + CHECK_GRACE));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let plan2 = plan.clone();
        let wn = world_name.clone();
        let r = tokio::task::spawn_blocking(move || {
            let mut session = session;
            let mut run = gamecheck::run(&mut session, &plan2, &cancel)?;
            let first_spawn = session
                .sim()
                .entities
                .values()
                .find(|e| e.kind == "spawn")
                .map(|e| e.pos)
                .or_else(|| session.bot_states().first().map(|b| b.pos));
            drop(session);
            let steps = std::mem::take(&mut run.steps);
            Ok::<_, ApiError>((gamecheck::judge(&wn, &plan2, run), steps, first_spawn))
        })
        .await;
        watcher.abort();
        let (mut report, steps, first_spawn) = r.map_err(|e| ApiError::internal(e.to_string()))??;
        if a.render_perf {
            let render = match (self.renderer_opt(), first_spawn) {
                (None, _) => {
                    serde_json::json!({"skipped": "no GPU renderer is attached to this server (headless); start it with `cubiq mcp` or from the editor to time rendering"})
                }
                (Some(_), None) => serde_json::json!({"skipped": "no spawn to look from"}),
                (Some(_), Some(p)) => {
                    let target = report.goals.first().map(|g| g.at).unwrap_or([p[0] + 10.0, p[1], p[2]]);
                    let args = crate::perf_tools::PerfArgs {
                        camera: Some(CameraSpec {
                            position: [p[0], p[1] + 1.62, p[2]],
                            look_at: Some([target[0], target[1] + 1.0, target[2]]),
                            ..Default::default()
                        }),
                        width: 1280,
                        height: 800,
                        frames: 60,
                        budget_ms: 16.7,
                        baseline: None,
                        tolerance: 0.15,
                        update: false,
                    };
                    match self.perf_inner(CancellationToken::new(), args).await {
                        Ok(r) => serde_json::json!({
                            "frame_ms_median": r.profile.frame_ms_median,
                            "frame_ms_p95": r.profile.frame_ms_p95,
                            "within_60fps": r.passed,
                            "output": r.profile.output,
                            "internal": r.profile.internal,
                            "timing_source": r.profile.timing_source,
                            "renderer": r.renderer,
                            "measured_on": "this machine's GPU, from the first spawn looking at the first goal",
                        }),
                        Err(e) => serde_json::json!({"skipped": e.message}),
                    }
                }
            };
            report.perf.render = Some(render);
        }
        if let Some((name, path, root)) = test_path {
            report.saved_test = Some(match gamecheck::as_play_test(&world_name, &plan, &steps, &report) {
                Err(why) => SavedCheckTest {
                    name,
                    path: String::new(),
                    steps: steps.len(),
                    replay_passed: false,
                    detail: format!("not saved: {why}"),
                },
                Ok(test) => {
                    std::fs::create_dir_all(path.parent().expect("tests/play")).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
                    let json = serde_json::to_vec_pretty(&test).map_err(|e| ApiError::internal(e.to_string()))?;
                    voxel_project::fsutil::atomic_write(&path, &json)?;
                    let out = self.run_play_test(name.clone(), test, CancellationToken::new()).await;
                    let detail = match (&out.error, out.passed) {
                        (Some(e), _) => format!("saved; the replay failed to run: {}", e.message),
                        (None, true) => "saved; replayed in a fresh game and passed".into(),
                        (None, false) => format!(
                            "saved; the replay fails: {}",
                            out.results
                                .iter()
                                .filter(|r| !r.passed)
                                .map(|r| r.detail.clone())
                                .collect::<Vec<_>>()
                                .join("; ")
                        ),
                    };
                    SavedCheckTest {
                        name,
                        path: rel(&root, &path),
                        steps: steps.len(),
                        replay_passed: out.passed,
                        detail,
                    }
                }
            });
        }
        if used_saved {
            report.notes.push(format!(
                "goals, win and time limit came from this world's saved check settings ({}); pass goals or win to override them",
                rel(&root, &saved_check_path(&root, &world_for_settings))
            ));
        } else if a.remember {
            report
                .notes
                .push("these goals, win and time limit are saved for this world: game_check_all and `cubiq check` use them".into());
        }
        Ok(report)
    }
}

#[tool_router(router = gamecheck_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Is this game OK? Plays the open world's game (or `world`) headlessly to the end with bot players (default 2) and returns pass/fail with a plain-English summary. It finds the goals (triggers or entities named goal, finish, exit, coin, ...; or pass `goals`), checks the path finder can reach each from every spawn, then really drives the bots there through the game server, re-planning when stuck, and reports per goal: reached, time, path length, jumps, and where a player got stuck if not. It also checks the `win` condition (e.g. {\"hud_contains\": \"you win\"}), that nothing falls out of the world, script errors (with script:line), runaway entity counts, server tick time p50/p95/max against the 33 ms budget (measured on this machine), multiplayer sync and bandwidth per player. Gives suggestions for every failure. `max_minutes` (default 5) is the real time it may take: then it stops and reports what it saw. `save_as` saves the run as a play test for play_test_run. Stops any running game. Example: {\"win\": {\"hud_contains\": \"you win\"}, \"save_as\": \"beat-level-1\"}.",
        annotations(read_only_hint = false)
    )]
    async fn game_check(&self, ct: CancellationToken, Parameters(a): Parameters<GameCheckArgs>) -> Result<Json<GameReport>, ToolError> {
        let before = self.session_call(|s| Ok(s.world_name().ok())).await.map_err(ToolError)?;
        let r = self.game_check_inner(ct, a).await;
        self.reopen(before).await;
        r.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "game_check on every world of the project (goals found automatically) and every saved play test, as one compact pass/fail table with the first problem of each. Run it after changing anything shared (scripts, materials, prefabs) to see what broke. Stops any running game; the open world stays open.",
        annotations(read_only_hint = true)
    )]
    async fn game_check_all(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<GameCheckAllArgs>,
    ) -> Result<Json<GameCheckAll>, ToolError> {
        let go = async {
            let before = self.session_call(|s| Ok(s.world_name().ok())).await?;
            let (worlds, root) = self.session_call(|s| Ok((s.world_list()?, s.project_root()?))).await?;
            let mut rows = Vec::new();
            let mut failures = Vec::new();
            for w in worlds.iter().filter(|w| !w.workshop) {
                if ct.is_cancelled() {
                    break;
                }
                let args = GameCheckArgs {
                    world: Some(w.name.clone()),
                    players: a.players,
                    time_limit_s: a.time_limit_s,
                    max_minutes: a.max_minutes,
                    ..Default::default()
                };
                match self.game_check_inner(ct.clone(), args).await {
                    Ok(r) => {
                        if !r.passed {
                            failures.push(format!("{}: {} {}", w.name, r.summary, r.suggestions.join(" ")));
                        }
                        rows.push(CheckRow {
                            kind: "world".into(),
                            name: w.name.clone(),
                            passed: r.passed,
                            goals: Some(format!("{}/{}", r.goals.iter().filter(|g| g.reached).count(), r.goals.len())),
                            tick_p95_ms: Some(r.perf.server_tick.p95_ms),
                            problem: worst_problem(&r),
                        });
                    }
                    Err(e) => {
                        failures.push(format!("{}: {}", w.name, e.message));
                        rows.push(CheckRow {
                            kind: "world".into(),
                            name: w.name.clone(),
                            passed: false,
                            goals: None,
                            tick_p95_ms: None,
                            problem: e.message,
                        });
                    }
                }
            }
            if !a.skip_tests {
                for n in play_test_names(&root) {
                    if ct.is_cancelled() {
                        break;
                    }
                    let path = play_test_path(&root, &n)?;
                    let t: ApiResult<crate::play::PlayTest> = std::fs::read(&path)
                        .map_err(|e| ApiError::new(ErrorCode::NotFound, e.to_string()))
                        .and_then(|b| {
                            serde_json::from_slice(&b).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))
                        });
                    let (passed, problem) = match t {
                        Ok(t) => {
                            let o = self.run_play_test(n.clone(), t, ct.clone()).await;
                            let problem = match &o.error {
                                Some(e) => e.message.clone(),
                                None => o
                                    .results
                                    .iter()
                                    .find(|r| !r.passed)
                                    .map(|r| format!("{} ({})", serde_json::to_string(&r.expect).unwrap_or_default(), r.detail))
                                    .unwrap_or_else(|| "ok".into()),
                            };
                            (o.passed, problem)
                        }
                        Err(e) => (false, e.message),
                    };
                    if !passed {
                        failures.push(format!("play test {n}: {problem}"));
                    }
                    rows.push(CheckRow {
                        kind: "play_test".into(),
                        name: n,
                        passed,
                        goals: None,
                        tick_p95_ms: None,
                        problem,
                    });
                }
            }
            self.reopen(before).await;
            let count = |kind: &str, ok: bool| rows.iter().filter(|r| r.kind == kind && r.passed == ok).count();
            Ok(GameCheckAll {
                passed: rows.iter().all(|r| r.passed),
                worlds_passed: count("world", true),
                worlds_failed: count("world", false),
                tests_passed: count("play_test", true),
                tests_failed: count("play_test", false),
                table: table(&rows),
                rows,
                failures,
            })
        };
        go.await.map(Json).map_err(ToolError)
    }
}

impl VoxelServer {
    /// Open `world` again if a check switched away from it.
    pub(crate) async fn reopen(&self, world: Option<String>) {
        if let Some(w) = world {
            let _ = self
                .session_call(move |s| {
                    if s.world_name().ok().as_deref() != Some(w.as_str()) {
                        s.world_open(&w)?;
                    }
                    Ok(())
                })
                .await;
        }
    }
}
