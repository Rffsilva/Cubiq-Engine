//! Is the game any good? `playtest_report` plays a world with bots of three
//! skills (expert, casual, novice) and turns the runs into design numbers:
//! how long a win takes for each, where players wait with nothing to do,
//! where novices fall or die, how the difficulty rises from goal to goal,
//! and a list of problems with suggested fixes (optionally pinned in the
//! world, where they happen). game_check says whether a game works; this
//! says whether it plays well.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::{ApiError, ApiResult};

use crate::gamecheck::{GameReport, Skill};
use crate::gamecheck_tools::GameCheckArgs;
use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaytestArgs {
    /// World to play (default: the open world).
    #[serde(default)]
    pub world: Option<String>,
    /// Skills to play with (default all three: expert, casual, novice).
    #[serde(default)]
    pub skills: Option<Vec<Skill>>,
    /// Game seconds allowed per goal (default: the world's saved check
    /// settings, else 90).
    #[serde(default)]
    pub time_limit_s: Option<f64>,
    /// Put a pin in the world (tag "playtest") at every problem that has a
    /// place, so the person sees them in the editor.
    #[serde(default)]
    pub pin: bool,
}

/// One skill's run, in numbers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SkillRun {
    pub skill: Skill,
    /// game_check's verdict for this run.
    pub passed: bool,
    pub goals_reached: usize,
    pub goals: usize,
    /// Game seconds until the win showed (or the last goal, without a
    /// win condition); none when neither happened.
    pub seconds_to_win: Option<f64>,
    /// Game seconds from the start to the first goal reached.
    pub first_progress_s: Option<f64>,
    /// The longest stretch, game seconds, with no goal reached.
    pub longest_wait_s: f64,
    /// Times the bot died in fights, was put back after a fall (a kill
    /// zone, a checkpoint respawn) or fell out of the world.
    pub deaths: u64,
    /// Seconds per goal, in the order they were played.
    pub goal_seconds: Vec<f64>,
    /// Where it got stuck, if it did: the goal and the place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck: Option<String>,
    pub summary: String,
}

/// A problem with the design.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Problem {
    /// "high": players will quit over it; "medium": players will notice;
    /// "low": polish.
    pub severity: String,
    /// nothing_to_do, unwinnable, too_hard_for_novices, no_challenge,
    /// slow_start, dull_stretch, too_short, too_long, deaths, win_unclear,
    /// script_errors, quests_unfinished.
    pub kind: String,
    pub detail: String,
    /// What to change.
    pub fix: String,
    /// Where it happens, when known (metres).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// The pin made for it (pin: true).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin: Option<u32>,
}

/// Scores out of 100, from the runs.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct DesignScores {
    /// Share of skills that can play it to the win.
    pub completable: u32,
    /// Few long waits and a quick first reward.
    pub pacing: u32,
    /// Novices take clearly longer than experts or die a little, but can
    /// still win.
    pub challenge: u32,
    /// The three averaged.
    pub overall: u32,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PlaytestReport {
    pub world: String,
    pub scores: DesignScores,
    /// The verdict in plain words.
    pub summary: String,
    /// Most important first.
    pub problems: Vec<Problem>,
    pub runs: Vec<SkillRun>,
    /// Per goal, how many times longer a novice took than an expert
    /// (rising: the game gets harder as it goes; that is usually good).
    pub difficulty_curve: Vec<f64>,
    /// "rising", "flat", "falling" or "spiky".
    pub curve_shape: String,
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn skill_run(skill: Skill, r: &GameReport) -> SkillRun {
    let hz = voxel_sim::TICK_HZ as f64;
    let mut ticks: Vec<u64> = r.goals.iter().filter_map(|g| g.tick.filter(|_| g.reached)).collect();
    ticks.sort_unstable();
    let win_tick = r.win.as_ref().filter(|w| w.met).and_then(|w| w.tick);
    let seconds_to_win = match (&r.win, win_tick) {
        (Some(_), Some(t)) => Some(round1(t as f64 / hz)),
        (Some(_), None) => None,
        (None, _) if !r.goals.is_empty() && r.goals.iter().all(|g| g.reached) => ticks.last().map(|t| round1(*t as f64 / hz)),
        (None, _) => None,
    };
    let mut marks = vec![0u64];
    marks.extend(&ticks);
    if let Some(t) = win_tick {
        marks.push(t);
    }
    let longest_wait_s = round1(marks.windows(2).map(|w| w[1].saturating_sub(w[0])).max().unwrap_or(0) as f64 / hz);
    let deaths = r.fight.as_ref().map_or(0, |f| f.bot_deaths)
        + r.goals.iter().map(|g| g.respawns as u64).sum::<u64>()
        + r.checks.iter().filter(|c| c.name == "stays in the world" && !c.passed).count() as u64;
    let stuck = r.goals.iter().find(|g| !g.reached).map(|g| {
        format!(
            "{} ({})",
            g.name,
            g.stuck_at
                .map(|p| format!("stuck at [{:.0}, {:.0}, {:.0}]", p[0], p[1], p[2]))
                .unwrap_or_else(|| g.detail.clone())
        )
    });
    SkillRun {
        skill,
        passed: r.passed,
        goals_reached: r.goals.iter().filter(|g| g.reached).count(),
        goals: r.goals.len(),
        seconds_to_win,
        first_progress_s: ticks.first().map(|t| round1(*t as f64 / hz)),
        longest_wait_s,
        deaths,
        goal_seconds: r.goals.iter().map(|g| g.seconds).collect(),
        stuck,
        summary: r.summary.clone(),
    }
}

fn problem(severity: &str, kind: &str, detail: String, fix: &str, at: Option<[f64; 3]>) -> Problem {
    Problem {
        severity: severity.into(),
        kind: kind.into(),
        detail,
        fix: fix.into(),
        at,
        pin: None,
    }
}

/// Turn the runs into scores and problems. `reports` are in the order
/// played; any subset of the skills works.
pub(crate) fn analyse(world: &str, reports: &[(Skill, GameReport)]) -> PlaytestReport {
    let runs: Vec<SkillRun> = reports.iter().map(|(k, r)| skill_run(*k, r)).collect();
    let get = |k: Skill| runs.iter().find(|r| r.skill == k);
    let report = |k: Skill| reports.iter().find(|(s, _)| *s == k).map(|(_, r)| r);
    let mut problems = Vec::new();

    let any = reports.first().map(|(_, r)| r);
    let no_goals = reports.iter().all(|(_, r)| r.goals.is_empty());
    let no_win = reports.iter().all(|(_, r)| r.win.is_none());
    let no_fight = reports.iter().all(|(_, r)| r.fight.as_ref().is_none_or(|f| f.enemies_seen == 0));
    let no_quests = reports.iter().all(|(_, r)| r.quests.as_ref().is_none_or(|q| q.started == 0));
    if no_goals && no_win && no_fight && no_quests {
        problems.push(problem(
            "high",
            "nothing_to_do",
            "the bots found nothing to do: no goals (pickups, triggers, a finish), no win condition, no enemies and no quests".into(),
            "give players something to reach or collect and say what winning looks like: game_check {\"goals\": [...], \"win\": {...}, \"remember\": true}, or start from a template (template_list)",
            None,
        ));
    } else if no_goals && no_win {
        problems.push(problem(
            "medium",
            "win_unclear",
            "the bots played, but nothing tells them (or players) when the game is won".into(),
            "announce the win on screen from a script and save it: game_check {\"win\": {\"hud_contains\": \"you win\"}, \"remember\": true}",
            None,
        ));
    }

    // Who can win.
    for run in &runs {
        if !run.passed {
            let r = report(run.skill).expect("run");
            let at = r.goals.iter().find(|g| !g.reached).and_then(|g| g.stuck_at.or(Some(g.at)));
            let expert_ok = get(Skill::Expert).is_some_and(|e| e.passed);
            let (sev, kind, fix) = if run.skill == Skill::Expert || !expert_ok {
                (
                    "high",
                    "unwinnable",
                    "fix what game_check reports first (game_check on this world shows every check and suggestion)",
                )
            } else if run.skill == Skill::Novice {
                (
                    "medium",
                    "too_hard_for_novices",
                    "make the spot easier: a wider landing, a shorter gap, a checkpoint just before it, or fewer or weaker enemies there",
                )
            } else {
                (
                    "high",
                    "too_hard_for_novices",
                    "players who walk can't make it: shorten the jump or add a way round for walkers",
                )
            };
            problems.push(problem(
                sev,
                kind,
                format!(
                    "{} bots could not win: {}",
                    run.skill.name(),
                    run.stuck.clone().unwrap_or_else(|| r.summary.clone())
                ),
                fix,
                at,
            ));
        }
    }

    // Pacing, from the casual run (the typical player), else any.
    let typical = get(Skill::Casual).or(get(Skill::Novice)).or(runs.first());
    let mut pacing: f64 = 100.0;
    if let Some(t) = typical {
        if let Some(first) = t.first_progress_s
            && first > 20.0
        {
            pacing -= 20.0;
            let r = report(t.skill).expect("run");
            problems.push(problem(
                "medium",
                "slow_start",
                format!("the first goal takes {first:.0} s to reach: players wonder what to do"),
                "put something to pick up or reach within 10 to 15 seconds of the spawn, and tell players the goal (game.tell or a HUD line)",
                r.goals.first().map(|g| g.at),
            ));
        }
        // A fight with no goals: beating enemies is the progress.
        let fighting = report(t.skill).is_some_and(|r| r.goals.is_empty() && r.fight.as_ref().is_some_and(|f| f.enemies_beaten > 0));
        if t.longest_wait_s > 30.0 && !fighting {
            pacing -= ((t.longest_wait_s - 30.0) / 2.0).min(40.0);
            let r = report(t.skill).expect("run");
            // The goal at the end of the long stretch.
            let mut reached: Vec<_> = r.goals.iter().filter(|g| g.reached && g.tick.is_some()).collect();
            reached.sort_by_key(|g| g.tick);
            let hz = voxel_sim::TICK_HZ as f64;
            let mut prev = 0u64;
            let mut at = None;
            for g in &reached {
                let t2 = g.tick.unwrap_or(0);
                if (t2.saturating_sub(prev)) as f64 / hz >= t.longest_wait_s - 0.5 {
                    at = Some(g.at);
                }
                prev = t2;
            }
            problems.push(problem(
                if t.longest_wait_s > 60.0 { "medium" } else { "low" },
                "dull_stretch",
                format!("{} players go {:.0} s without reaching anything", t.skill.name(), t.longest_wait_s),
                "add a pickup, a checkpoint or an event on the way, or move the goals closer together",
                at,
            ));
        }
        if let Some(total) = t.seconds_to_win {
            if total < 30.0 {
                pacing -= 15.0;
                problems.push(problem(
                    "low",
                    "too_short",
                    format!("a {} player wins in {total:.0} s", t.skill.name()),
                    "add more to do (more goals, a second area, a time or score target) unless a short round is the point",
                    None,
                ));
            } else if total > 900.0 {
                pacing -= 15.0;
                problems.push(problem(
                    "low",
                    "too_long",
                    format!("a {} player needs {:.0} min to win", t.skill.name(), total / 60.0),
                    "split it into levels or add checkpoints and saving",
                    None,
                ));
            }
        }
    }

    // Challenge: novices vs experts.
    let mut curve = Vec::new();
    let mut challenge: f64 = 50.0;
    if let (Some(e), Some(n)) = (get(Skill::Expert), get(Skill::Novice)) {
        for (a, b) in e.goal_seconds.iter().zip(&n.goal_seconds) {
            curve.push(if *a > 0.05 { round1(b / a) } else { 1.0 });
        }
        match (e.seconds_to_win, n.seconds_to_win) {
            (Some(a), Some(b)) if a > 0.0 => {
                let ratio = b / a;
                challenge = if ratio < 1.25 && n.deaths == 0 {
                    35.0
                } else if ratio <= 3.0 && n.deaths <= 3 {
                    90.0
                } else {
                    65.0
                };
                if ratio < 1.25 && n.deaths == 0 {
                    problems.push(problem(
                        "low",
                        "no_challenge",
                        format!("novices win as fast as experts ({b:.0} s against {a:.0} s) and never die: skill makes no difference"),
                        "add something that rewards skill: a tricky jump, an enemy, a timer, a hidden bonus off the main path",
                        None,
                    ));
                }
            }
            (Some(_), None) => challenge = 40.0,
            _ => {}
        }
        if n.deaths > 3 {
            let r = report(Skill::Novice).expect("run");
            problems.push(problem(
                "medium",
                "deaths",
                format!(
                    "novices died {} times{}{}",
                    n.deaths,
                    if e.deaths * 2 >= n.deaths {
                        " (experts nearly as often)"
                    } else {
                        ""
                    },
                    r.fight.as_ref().map(|f| format!(" ({})", f.detail)).unwrap_or_default()
                ),
                "lower enemy damage or numbers near the start, add hearts, or space the waves out",
                None,
            ));
        }
    }
    let curve_shape = shape(&curve);

    if let Some(r) = any {
        let errors: usize = reports.iter().map(|(_, r)| r.errors.len()).sum();
        if errors > 0 {
            let first = r
                .errors
                .first()
                .map(|e| format!("{} {}", e.at.clone().unwrap_or_default(), e.message));
            problems.push(problem(
                "high",
                "script_errors",
                format!("scripts raised errors while playing: {}", first.unwrap_or_default()),
                "script_read the file at that line and fix it; game_check lists every error",
                None,
            ));
        }
    }
    if let Some(q) = reports
        .iter()
        .filter_map(|(_, r)| r.quests.as_ref())
        .find(|q| q.quests > 0 && q.done < q.quests)
    {
        problems.push(problem(
            "medium",
            "quests_unfinished",
            format!(
                "a bot finished {} of {} quests: {}",
                q.done,
                q.quests,
                q.stuck.clone().unwrap_or_else(|| q.detail.clone())
            ),
            "quest_check the quest for missing targets, items or dialogue keys",
            None,
        ));
    }

    let completable = if runs.is_empty() {
        0.0
    } else {
        runs.iter().filter(|r| r.passed).count() as f64 * 100.0 / runs.len() as f64
    };
    let pacing = if typical.is_some_and(|t| t.seconds_to_win.is_none() && t.goals_reached == 0) {
        0.0
    } else {
        pacing.clamp(0.0, 100.0)
    };
    if problems.iter().any(|p| p.kind == "nothing_to_do") {
        challenge = 0.0;
    }
    let scores = DesignScores {
        completable: completable.round() as u32,
        pacing: pacing.round() as u32,
        challenge: challenge.round() as u32,
        overall: ((completable + pacing + challenge) / 3.0).round() as u32,
    };
    let rank = |s: &str| match s {
        "high" => 0,
        "medium" => 1,
        _ => 2,
    };
    problems.sort_by_key(|p| rank(&p.severity));
    let summary = summary(world, &scores, &runs, &problems, &curve_shape);
    PlaytestReport {
        world: world.into(),
        scores,
        summary,
        problems,
        runs,
        difficulty_curve: curve,
        curve_shape,
    }
}

fn shape(curve: &[f64]) -> String {
    if curve.len() < 2 {
        return "flat".into();
    }
    let ups = curve.windows(2).filter(|w| w[1] > w[0] + 0.15).count();
    let downs = curve.windows(2).filter(|w| w[1] < w[0] - 0.15).count();
    let spread = curve.iter().cloned().fold(f64::MIN, f64::max) - curve.iter().cloned().fold(f64::MAX, f64::min);
    if spread < 0.3 {
        "flat"
    } else if ups > 0 && downs > 0 && (ups.min(downs) * 2 >= ups.max(downs)) {
        "spiky"
    } else if ups >= downs {
        "rising"
    } else {
        "falling"
    }
    .into()
}

fn summary(world: &str, s: &DesignScores, runs: &[SkillRun], problems: &[Problem], curve: &str) -> String {
    let mut out = format!(
        "{world}: overall {}/100 (completable {}, pacing {}, challenge {}). ",
        s.overall, s.completable, s.pacing, s.challenge
    );
    let wins: Vec<String> = runs
        .iter()
        .map(|r| match r.seconds_to_win {
            Some(t) => format!("{} wins in {t:.0} s", r.skill.name()),
            None => format!("{} does not win", r.skill.name()),
        })
        .collect();
    out.push_str(&wins.join(", "));
    out.push_str(&format!("; difficulty from goal to goal is {curve}. "));
    match problems.first() {
        Some(p) => out.push_str(&format!("{} problem(s); fix first: {} ({}).", problems.len(), p.detail, p.fix)),
        None => out.push_str("No problems found."),
    }
    out
}

#[tool_router(router = playtest_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Is the game fun? Plays a world with bots of three skills (expert: best line, exact jumps; casual: walks; novice: walks, stops to look around, misjudges some jumps) and returns design numbers: seconds to win per skill, time to the first goal, the longest stretch with nothing reached, deaths, a difficulty curve (novice time over expert time per goal), scores out of 100 (completable, pacing, challenge, overall) and problems with fixes, most important first (nothing to do, unwinnable for novices, dull stretches, slow start, no challenge, too short or long, deaths, script errors, unfinished quests). pin: true pins each problem that has a place. Uses the world's saved check settings (goals, win). Run it after game_check passes. Example: {\"pin\": true}.",
        annotations(read_only_hint = false)
    )]
    async fn playtest_report(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<PlaytestArgs>,
    ) -> Result<Json<PlaytestReport>, ToolError> {
        self.playtest_inner(ct, a).await.map(Json).map_err(ToolError)
    }
}

impl VoxelServer {
    pub(crate) async fn playtest_inner(&self, ct: CancellationToken, a: PlaytestArgs) -> ApiResult<PlaytestReport> {
        let skills = a
            .skills
            .clone()
            .unwrap_or_else(|| vec![Skill::Expert, Skill::Casual, Skill::Novice]);
        if skills.is_empty() || skills.len() > 3 {
            return Err(ApiError::invalid("skills", "one to three of expert, casual, novice"));
        }
        let world = match &a.world {
            Some(w) => w.clone(),
            None => self.session_call(|s| s.world_name()).await?,
        };
        // The skills play side by side, each its own game on its own thread.
        let mut set = tokio::task::JoinSet::new();
        for (i, k) in skills.into_iter().enumerate() {
            let me = self.clone();
            let ct = ct.clone();
            let args = GameCheckArgs {
                world: Some(world.clone()),
                players: Some(1),
                time_limit_s: a.time_limit_s,
                skill: Some(k),
                run: k == Skill::Expert,
                ..Default::default()
            };
            set.spawn(async move { (i, k, me.game_check_inner(ct, args).await) });
        }
        let mut done = Vec::new();
        while let Some(r) = set.join_next().await {
            let (i, k, r) = r.map_err(|e| ApiError::internal(e.to_string()))?;
            done.push((i, k, r?));
        }
        if ct.is_cancelled() {
            return Err(ApiError::new(voxel_api::ErrorCode::Cancelled, "cancelled"));
        }
        done.sort_by_key(|(i, _, _)| *i);
        let reports: Vec<(Skill, GameReport)> = done.into_iter().map(|(_, k, r)| (k, r)).collect();
        let mut report = analyse(&world, &reports);
        if a.pin {
            for p in report.problems.iter_mut() {
                let Some(at) = p.at else { continue };
                let args = crate::pin_tools::PinAddArgs::note(
                    at,
                    format!("Playtest ({}): {} Fix: {}", p.kind, p.detail, p.fix),
                    vec!["playtest".into(), p.severity.clone()],
                );
                if let Ok((_, added)) = self.pin_add_inner(ct.clone(), args).await {
                    p.pin = Some(added.pin.id);
                }
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_shapes() {
        assert_eq!(shape(&[1.0, 1.1, 1.05]), "flat");
        assert_eq!(shape(&[1.0, 1.5, 2.2]), "rising");
        assert_eq!(shape(&[2.2, 1.5, 1.0]), "falling");
        assert_eq!(shape(&[1.0, 2.0, 1.0, 2.0]), "spiky");
    }
}
