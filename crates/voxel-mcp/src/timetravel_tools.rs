//! Time travel in a running game. Every step a game takes is recorded
//! (bots' inputs and the ticks they ran), and the game logic is
//! deterministic, so a game can be played again tick for tick: go back to
//! any tick (play_rewind) and try something else from there, or search the
//! game's past for the first tick where something became true and see
//! what changed in that tick (play_find: "when did the coin vanish, and
//! which script was involved?").

use std::sync::atomic::{AtomicU64, Ordering};

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;

use crate::play::{EntityChange, EventLine, Expect, ExpectResult, MessageLine, PlaySession, PlayState, StepSpec};
use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct HistoryStep {
    /// The tick the step started on.
    pub from_tick: u64,
    pub ticks: u64,
    /// The bots' inputs, as given.
    pub inputs: Vec<crate::play::BotInput>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayHistory {
    pub world: String,
    pub bots: Vec<String>,
    /// The game's tick now.
    pub tick: u64,
    /// Steps recorded since the game started.
    pub steps: usize,
    /// The last steps (at most `last`), oldest first.
    pub recent: Vec<HistoryStep>,
    pub how: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayHistoryArgs {
    /// How many of the latest steps to list (default 20, at most 500).
    #[serde(default)]
    pub last: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayRewindArgs {
    /// The tick to go back to (0 to the tick now). The game is played
    /// again from its start up to this tick; what came after is dropped,
    /// and play_step goes on from there.
    pub tick: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayRewound {
    pub tick: u64,
    /// The game at that tick.
    pub state: PlayState,
    /// Ticks that were dropped.
    pub dropped_ticks: u64,
    pub note: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayFindArgs {
    /// What became true: the same expectations as play_expect (all must
    /// pass), such as [{"expect": "gone", "entity": "coin3"}], [{"expect":
    /// "hud", "bot": "ana", "contains": "you win"}] or [{"expect":
    /// "entity_count", "kind": "wolf", "count": 0}].
    pub expect: Vec<Expect>,
    /// Look from this tick on (default 0).
    #[serde(default)]
    pub from_tick: u64,
    /// Stay at the tick that was found: the running game becomes the
    /// replay stopped there (what came after is dropped), so play_state,
    /// play_view and play_step work from that moment. Default false: only
    /// report.
    #[serde(default)]
    pub stay: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayFound {
    pub found: bool,
    /// The first tick where every expectation passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_time_s: Option<f64>,
    /// The expectations at that tick (or at the last tick searched).
    pub results: Vec<ExpectResult>,
    /// Entities that appeared, went or changed props or script in that
    /// tick, with their scripts.
    pub changes: Vec<EntityChange>,
    /// Game events in that tick (triggers entered, hits, dialogue...).
    pub events: Vec<EventLine>,
    /// Script log lines (prints, errors with their traceback) in that tick.
    pub log: Vec<String>,
    /// Messages that reached a bot in that tick.
    pub messages: Vec<MessageLine>,
    /// Ticks searched.
    pub searched_ticks: u64,
    pub stayed: bool,
    pub note: String,
}

const MAX_EXPECT: usize = 20;

/// A folder for a replayed game next to the running one's.
fn replay_dir(p: &PlaySession) -> std::path::PathBuf {
    static N: AtomicU64 = AtomicU64::new(1);
    let name = p.dir().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base = name.split("-replay").next().unwrap_or(&name).to_string();
    p.dir()
        .with_file_name(format!("{base}-replay{}", N.fetch_add(1, Ordering::Relaxed)))
}

const SCRIPTS_NOTE: &str = "Replays use the scripts on disk now: if you changed them since the game started, the replay shows what the new scripts do (a way to test a fix on the same moment).";

#[tool_router(router = timetravel_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The running game's recorded history: every step it has taken (the tick it started, ticks run, bots' inputs). Every game records itself; play_rewind and play_find replay it.",
        annotations(read_only_hint = true)
    )]
    async fn play_history(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<PlayHistoryArgs>,
    ) -> Result<Json<PlayHistory>, ToolError> {
        let last = a.last.unwrap_or(20).clamp(1, 500);
        self.with_play(ct, move |p, _| {
            let h = p.history();
            let start_tick = p.tick() - h.iter().map(|s| s.ticks).sum::<u64>();
            let mut t = start_tick;
            let mut steps: Vec<HistoryStep> = h
                .iter()
                .map(|s| {
                    let step = HistoryStep {
                        from_tick: t,
                        ticks: s.ticks,
                        inputs: s.inputs.clone(),
                    };
                    t += s.ticks;
                    step
                })
                .collect();
            let n = steps.len();
            let recent = steps.split_off(n.saturating_sub(last));
            Ok(PlayHistory {
                world: p.start_info().world.clone(),
                bots: p.start_info().bots.clone(),
                tick: p.tick(),
                steps: n,
                recent,
                how: format!(
                    "play_rewind {{\"tick\": N}} goes back to tick N (from {start_tick}); play_find {{\"expect\": [...]}} finds when something became true. {SCRIPTS_NOTE}"
                ),
            })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Go back in time in the running game: plays it again from the start up to `tick` (every step is recorded and the game logic is deterministic), then the game continues from there, so you can try another move at the same moment. What came after is dropped. Returns the game's state at that tick. Example: {\"tick\": 300}."
    )]
    async fn play_rewind(&self, ct: CancellationToken, Parameters(a): Parameters<PlayRewindArgs>) -> Result<Json<PlayRewound>, ToolError> {
        self.with_play(ct, move |p, cancel| {
            let now = p.tick();
            if a.tick > now {
                return Err(ApiError::invalid(
                    "tick",
                    format!("the game is at tick {now}: rewind goes back, play_step goes forward"),
                ));
            }
            let history: Vec<StepSpec> = p.history().to_vec();
            let start = p.start_info().clone();
            let dir = replay_dir(p);
            let (s, _) = PlaySession::replay(&start, &dir, &history, Some(a.tick), cancel, &mut |_| false)?;
            let tick = s.tick();
            *p = s;
            Ok(PlayRewound {
                tick,
                state: p.state(),
                dropped_ticks: now - tick,
                note: if tick == a.tick {
                    SCRIPTS_NOTE.into()
                } else {
                    format!("the game starts at tick {tick} (bots joining), so that is as far back as it goes. {SCRIPTS_NOTE}")
                },
            })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Search the running game's past: replays it from the start and stops at the first tick where every expectation passes (the same expectations as play_expect, plus {\"expect\": \"gone\", \"entity\": \"coin3\"} for an entity that disappeared). Returns that tick and what happened in it: entities that appeared, went or changed props (with their scripts), events, script log lines (errors with tracebacks) and messages. `stay: true` leaves the game at that tick to look around (play_state, play_view). Example: {\"expect\": [{\"expect\": \"gone\", \"entity\": \"#12\"}]}.",
        annotations(read_only_hint = false)
    )]
    async fn play_find(&self, ct: CancellationToken, Parameters(a): Parameters<PlayFindArgs>) -> Result<Json<PlayFound>, ToolError> {
        if a.expect.is_empty() || a.expect.len() > MAX_EXPECT {
            return Err(ToolError(ApiError::invalid("expect", format!("1 to {MAX_EXPECT} expectations"))));
        }
        self.with_play(ct, move |p, cancel| {
            // Every expectation must be one the game understands.
            p.check(&a.expect).map_err(|e| e.with_field("expect"))?;
            let history: Vec<StepSpec> = p.history().to_vec();
            let start = p.start_info().clone();
            let end = p.tick();
            let dir = replay_dir(p);
            let mut prev = None;
            let mut prev_log = 0u64;
            let mut before = None;
            let mut before_log = 0u64;
            let mut stop = |s: &PlaySession| {
                let pass = s.tick() >= a.from_tick && s.check(&a.expect).is_ok_and(|r| r.iter().all(|x| x.passed));
                if pass {
                    before = prev.take();
                    before_log = prev_log;
                    return true;
                }
                prev = Some(s.snapshot());
                prev_log = s.log_total();
                false
            };
            let (s, found) = PlaySession::replay(&start, &dir, &history, None, cancel, &mut stop)?;
            let tick = s.tick();
            let results = s.check(&a.expect)?;
            let mut out = PlayFound {
                found,
                tick: found.then_some(tick),
                game_time_s: found.then_some(tick as f64 / voxel_sim::TICK_HZ as f64),
                results,
                changes: Vec::new(),
                events: Vec::new(),
                log: Vec::new(),
                messages: Vec::new(),
                searched_ticks: tick,
                stayed: false,
                note: String::new(),
            };
            if !found {
                out.note = format!(
                    "never true from tick {} to {end} (the game's whole recorded past); results show the last tick",
                    a.from_tick
                );
                return Ok(out);
            }
            if let Some(b) = &before {
                out.changes = crate::play::changes(b, &s.snapshot());
            }
            out.events = s.events_since(tick);
            out.messages = s.messages_since(tick);
            out.log = s.log_newest(s.log_total().saturating_sub(before_log) as usize);
            out.note = if before.is_none() {
                "already true when the game started".into()
            } else if out.changes.is_empty() && out.events.is_empty() && out.log.is_empty() {
                format!("it became true at tick {tick}; nothing else was logged in that tick (a bot moved or a timer ran)")
            } else {
                format!("it became true at tick {tick}: see changes, events and log for what did it")
            };
            if a.stay {
                *p = s;
                out.stayed = true;
            } else if tick > end {
                out.note.push_str(&format!(" (the replay ran past tick {end}, where the game was)"));
            }
            Ok(out)
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }
}
