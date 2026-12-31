//! "Is this game OK?": play a world's game headlessly to the end with bot
//! players and judge it.
//!
//! The check finds the goals (or takes them from the caller), asks the
//! path finder whether each can be reached from every spawn, then really
//! drives bots there through the game server (the same code players run),
//! re-planning when they get stuck. Along the way it watches for things
//! falling out of the world, script errors, runaway entity counts, server
//! tick times, client sync and bandwidth. Everything but the timings is
//! the same on every run of the same world.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec2, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, ApiResult, Cancel};
use voxel_sim::nav::{NavPath, Waypoint};
use voxel_sim::{SimEvent, TICK_HZ};

use crate::play::{BotInput, Expect, PlaySession, PlayTest, StepSpec};

mod fight;
mod quests;
mod ride;
pub use fight::FightResult;
pub use quests::QuestRun;

/// Ticks per driving step: bots re-aim this often.
const CHUNK: u64 = 5;
/// Ticks between progress checks of a driven bot.
const CHECK_EVERY: u64 = 30;
/// A bot that moved less than this between checks made no progress, m.
const MIN_PROGRESS: f64 = 0.3;
/// Checks without progress before a bot gives up on a goal.
const GIVE_UP: u32 = 5;
/// Squares a path search may look at, at least and at most. Each search
/// gets room for a path about three times the straight-line distance
/// (the price of a search grows with the area it explores, and a goal
/// that can't be reached is only known after exploring all of it).
const NAV_NODES_MIN: usize = 6_000;
const NAV_NODES_MAX: usize = 80_000;

/// Paths already found in this check, by start and goal (to the
/// centimetre): bots start where the spawn paths start.
#[derive(Default)]
struct PathCache(BTreeMap<([i64; 3], [i64; 3]), Result<NavPath, String>>);

impl PathCache {
    fn get(&mut self, s: &mut PlaySession, from: DVec3, to: DVec3) -> Result<NavPath, String> {
        let key = |p: DVec3| {
            [
                (p.x * 100.0).round() as i64,
                (p.y * 100.0).round() as i64,
                (p.z * 100.0).round() as i64,
            ]
        };
        self.0
            .entry((key(from), key(to)))
            .or_insert_with(|| s.nav_path(from, to, nav_nodes(from, to)))
            .clone()
    }
}

/// The search budget for a path from `a` to `b`.
fn nav_nodes(a: DVec3, b: DVec3) -> usize {
    // Squares are half a metre: three times the distance, squared.
    let d = (a - b).length() * 2.0 * 3.0;
    ((d * d) as usize).clamp(NAV_NODES_MIN, NAV_NODES_MAX)
}
/// Most goals driven in one check (nearest first).
pub const MAX_GOALS: usize = 100;
/// Most game time a whole check may run, ticks (20 minutes).
const MAX_TOTAL_TICKS: u64 = 20 * 60 * TICK_HZ as u64;
/// One 30 Hz server tick.
pub const TICK_BUDGET_MS: f64 = 1000.0 / TICK_HZ as f64;
/// Ticks slower than this at p95 get a warning: they leave little room
/// for bigger worlds and more players.
pub const TICK_WARN_MS: f64 = 8.0;
/// More entities than this at once is a runaway.
const MAX_ENTITIES: usize = 5000;
/// More loose debris than this is worth a look.
const MAX_DEBRIS: usize = 400;
/// Per player, kilobytes per second, before a warning.
const BANDWIDTH_WARN_KBS: f64 = 64.0;

const GOAL_WORDS: [&str; 13] = [
    "goal",
    "finish",
    "exit",
    "win",
    "flag",
    "coin",
    "star",
    "gem",
    "treasure",
    "chest",
    "trophy",
    "portal",
    "checkpoint",
];
const HAZARD_WORDS: [&str; 11] = [
    "lava", "kill", "death", "dead", "damage", "trap", "hurt", "spike", "void", "fall", "water",
];

// ------------------------------------------------------------------ inputs

/// What "won" means for a game whose scripts announce it. Any one of the
/// given parts is enough; it counts as met when any player sees it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WinCondition {
    /// A player's HUD text, or a text value on its game screen (a kit
    /// message such as "You survived!"), contains this (case is ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud_contains: Option<String>,
    /// A chat or script message containing this reached a player (case
    /// is ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_contains: Option<String>,
    /// A prop scripts set on a player (or on `entity`) ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prop: Option<String>,
    /// ... is a number at least this ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_least: Option<f64>,
    /// ... or equals this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<serde_json::Value>,
    /// Look for `prop` on this named entity instead of on the players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
}

impl WinCondition {
    pub fn validate(&self) -> ApiResult<()> {
        if self.hud_contains.is_none() && self.message_contains.is_none() && self.prop.is_none() {
            return Err(ApiError::invalid("win", "give hud_contains, message_contains or prop"));
        }
        if self.prop.is_some() && self.at_least.is_none() && self.equals.is_none() {
            return Err(ApiError::invalid("win.prop", "give at_least or equals with prop"));
        }
        if self.prop.is_none() && (self.at_least.is_some() || self.equals.is_some() || self.entity.is_some()) {
            return Err(ApiError::invalid("win", "at_least, equals and entity go with prop"));
        }
        Ok(())
    }

    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(h) = &self.hud_contains {
            parts.push(format!("HUD shows \"{h}\""));
        }
        if let Some(m) = &self.message_contains {
            parts.push(format!("a message says \"{m}\""));
        }
        if let Some(p) = &self.prop {
            let on = self.entity.clone().unwrap_or_else(|| "a player".into());
            match (&self.at_least, &self.equals) {
                (Some(n), _) => parts.push(format!("{p} on {on} is at least {n}")),
                (_, Some(v)) => parts.push(format!("{p} on {on} equals {v}")),
                _ => {}
            }
        }
        parts.join(" or ")
    }
}

/// How well the bots play. Expert bots (the default) take the best line
/// at an exact speed; casual ones walk; novices also stop to look around
/// now and then and judge gap jumps less exactly, so a jump that needs a
/// perfect run-up can make them fall. Playing one game at several skills
/// shows how hard it is and where it gets hard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Skill {
    #[default]
    Expert,
    Casual,
    Novice,
}

impl Skill {
    pub fn name(self) -> &'static str {
        match self {
            Skill::Expert => "expert",
            Skill::Casual => "casual",
            Skill::Novice => "novice",
        }
    }
}

/// Novices misjudge the speed of their n-th gap jump by this factor.
const NOVICE_LEAP_ERROR: [f64; 5] = [0.86, 1.0, 1.12, 0.93, 1.07];
/// Novices stop for this long out of every `NOVICE_LOOK_EVERY` ticks.
const NOVICE_LOOK_TICKS: u64 = 20;
const NOVICE_LOOK_EVERY: u64 = 150;

/// How to run one check.
#[derive(Clone, Debug)]
pub struct CheckPlan {
    pub bots: Vec<String>,
    /// Goal names given by the caller (empty: find them).
    pub goals: Vec<String>,
    pub win: Option<WinCondition>,
    /// Per goal, ticks.
    pub time_limit: u64,
    /// Real time the whole check may take. Then it stops where it is and
    /// judges what it saw.
    pub max_real: std::time::Duration,
    pub run: bool,
    pub skill: Skill,
}

// ----------------------------------------------------------------- outputs

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckLine {
    pub name: String,
    pub passed: bool,
    /// "error": the game is broken if this fails; "warning": worth a
    /// look but the game works; "info": a measurement.
    pub level: String,
    pub detail: String,
}

/// A path from one spawn point to a goal, as the path finder sees it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SpawnPath {
    pub spawn: [f64; 3],
    pub reachable: bool,
    /// Metres along the path.
    pub length: f64,
    /// Ledges that need a jump.
    pub jumps: usize,
    /// Where the path ends when it can't reach the goal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GoalResult {
    pub name: String,
    /// "trigger", or the entity's kind.
    pub kind: String,
    /// Feet position bots head for.
    pub at: [f64; 3],
    /// Found by name or kind rather than given.
    pub auto: bool,
    pub reached: bool,
    /// The player that got there first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Game tick it was reached on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// Game seconds the drive took.
    pub seconds: f64,
    /// Path finder from each spawn.
    pub paths: Vec<SpawnPath>,
    /// When not reached: where the player that got closest stopped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck_at: Option<[f64; 3]>,
    /// When not reached: how far from the goal that was, metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closest_m: Option<f64>,
    /// Times a player was put back somewhere else on the way (a fall
    /// caught by a kill zone, a respawn at a checkpoint, a teleport).
    #[serde(skip_serializing_if = "is_zero")]
    pub respawns: u32,
    /// Not tried, or not tried to the end: the check's real time
    /// (`max_minutes`) was up. Says nothing about whether it can be
    /// reached.
    #[serde(skip_serializing_if = "is_false")]
    pub out_of_time: bool,
    pub detail: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WinResult {
    pub condition: WinCondition,
    pub met: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScriptErrorLine {
    /// script:line, such as "scripts/main.luau:3", when the message names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    pub message: String,
    /// Times it was logged (the game hides repeats after a few).
    pub count: usize,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct TickTimes {
    /// Ticks measured.
    pub ticks: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    /// 33.3 ms: one 30 Hz tick.
    pub budget_ms: f64,
    /// Share of the budget used at p95.
    pub budget_used: f64,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct GamePerf {
    /// Where and how the numbers below were measured.
    pub measured_on: String,
    /// The game server's tick (simulation, scripts and building every
    /// player's update), measured on this machine.
    pub server_tick: TickTimes,
    /// Game seconds simulated per real second (with the bots' clients
    /// running too), measured on this machine.
    pub speed_x_realtime: f64,
    pub entities_start: usize,
    pub entities_end: usize,
    pub entities_max: usize,
    /// Entity count by kind at the end.
    pub entity_kinds: BTreeMap<String, usize>,
    /// Server to one player, kilobytes per game second (as the wire would
    /// carry it; counted, not timed, so the same on every machine).
    pub down_kb_per_s_per_player: f64,
    /// One player to the server.
    pub up_kb_per_s_per_player: f64,
    /// Rendering, when asked for and a GPU renderer is attached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render: Option<serde_json::Value>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayerLine {
    pub name: String,
    pub pos: [f64; 3],
    /// Times the server corrected the player's own prediction.
    pub corrections: u64,
    /// Distance between where its client thinks it is and the server.
    pub predicted_off_m: f64,
    /// Lowest feet height seen.
    pub lowest_y: f64,
}

/// What a check found; the tool adds the verdict.
pub struct Run {
    pub goals: Vec<GoalResult>,
    pub win: Option<WinResult>,
    pub errors: Vec<ScriptErrorLine>,
    pub errors_total: usize,
    pub perf: GamePerf,
    pub players: Vec<PlayerLine>,
    pub fell_out: Vec<String>,
    pub fell_through: Vec<String>,
    pub debris: usize,
    pub ticks: u64,
    pub goals_note: Option<String>,
    pub fall_y: f64,
    /// The bots' inputs, for a saved play test.
    pub steps: Vec<StepSpec>,
    pub real_ms: f64,
    /// The check stopped early: its real time was up.
    pub out_of_time: bool,
    /// What the bots did when they fought the game's enemies.
    pub fight: Option<FightResult>,
    /// How a bot did with the project's quests.
    pub quests: Option<QuestRun>,
    /// What a player with a controller would trip over.
    pub pad_problems: Vec<String>,
}

// --------------------------------------------------------------- the check

#[derive(Clone, Debug)]
struct Goal {
    name: String,
    kind: String,
    /// Entity id (for entity goals, to see it collected or moved).
    id: Option<u32>,
    trigger: bool,
    at: DVec3,
    reach: f64,
    auto: bool,
    missing: bool,
    /// Part of a course that must be done in this order (kit/race start,
    /// gates, finish): not re-ordered nearest first.
    in_order: bool,
}

/// One driven bot.
struct Driver {
    path: Vec<Waypoint>,
    next: usize,
    last_check_tick: u64,
    last_check_pos: DVec3,
    stuck: u32,
    replans: u32,
    jump_next: bool,
    gave_up: Option<DVec3>,
    /// Riding a moving platform towards the goal.
    ride: Option<ride::Ride>,
    /// Rides taken for this goal.
    rides: u32,
    /// In the air on a jump across a gap.
    leaping: bool,
    /// The speed (share of running) of that jump, set when it started.
    leap_share: f64,
    /// Gap jumps started (for a novice's misjudged speeds).
    leaps: usize,
    /// Where it was at the last decision (a big jump since is a teleport:
    /// a respawn at a checkpoint).
    prev_pos: DVec3,
}

/// The share of running speed (0 to 1) for a jump across a gap from
/// `from` that comes down on `to`: too fast overshoots a small landing,
/// too slow falls short.
fn leap_speed(s: &PlaySession, from: DVec3, to: DVec3) -> f64 {
    let (nav, c) = (&s.sim().nav, &s.sim().params);
    let rise = to.y - from.y;
    let disc = nav.jump_speed * nav.jump_speed - 2.0 * nav.gravity * rise;
    if disc < 0.0 || nav.gravity <= 0.0 || c.run_speed <= 0.0 {
        return 1.0;
    }
    let t = (nav.jump_speed + disc.sqrt()) / nav.gravity;
    // A little long, to clear the near edge and land on the square
    // rather than its rim.
    ((flat(from, to) + 0.35) / t / c.run_speed).clamp(0.3, 1.0)
}

/// Most platform rides a bot takes on the way to one goal.
const MAX_RIDES: u32 = 12;

/// The way to `goal` from `pos`: a path, and when walking cannot get
/// there, a moving platform ride that gets nearer (the path then leads to
/// its boarding place).
fn route(
    s: &mut PlaySession,
    pos: DVec3,
    goal: DVec3,
    walk: Result<NavPath, String>,
    end: std::time::Instant,
) -> (Vec<Waypoint>, Option<ride::Ride>) {
    match walk {
        Ok(p) if !p.complete => {
            let left = p
                .points
                .last()
                .map_or(f64::INFINITY, |e| (DVec3::from_array(e.pos) - goal).length());
            match ride::plan(s, pos, goal, left, end) {
                Some((r, path)) => (path, Some(r)),
                None => (p.points, None),
            }
        }
        Ok(p) => (p.points, None),
        Err(_) => (Vec::new(), None),
    }
}

fn has_word(s: &str, words: &[&str]) -> bool {
    let s = s.to_ascii_lowercase();
    words.iter().any(|w| s.contains(w))
}

fn flat(a: DVec3, b: DVec3) -> f64 {
    DVec2::new(a.x - b.x, a.z - b.z).length()
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn r3(p: DVec3) -> [f64; 3] {
    [round2(p.x), round2(p.y), round2(p.z)]
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

/// "scripts/main.luau:3" out of a logged error, and the rest.
pub fn script_location(line: &str) -> (Option<String>, String) {
    let text = line.strip_prefix("ERROR ").unwrap_or(line).trim();
    let Some(i) = text.find("scripts/") else {
        return (None, text.to_string());
    };
    let rest = &text[i..];
    let token: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
    let token = token.trim_end_matches([':', ',', ')', ']']);
    // script:line, maybe :column too.
    let mut parts = token.split(':');
    let file = parts.next().unwrap_or_default();
    let line_no = parts.next().filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let at = line_no.map(|n| format!("{file}:{n}"));
    (at.or_else(|| Some(file.to_string())), text.to_string())
}

/// Every goal named or found in the game as it starts.
fn find_goals(s: &PlaySession, plan: &CheckPlan, bot_ids: &BTreeSet<u32>) -> (Vec<Goal>, Option<String>) {
    let sim = s.sim();
    let make = |e: &voxel_sim::Entity, auto: bool| {
        let trigger = e.kind == "trigger";
        let half = e.size.map(|s| s[0].max(s[2]) / 2.0).unwrap_or(0.0);
        Goal {
            name: if e.name.is_empty() {
                format!("{} {}", e.kind, e.id.0)
            } else {
                e.name.clone()
            },
            kind: e.kind.clone(),
            id: Some(e.id.0),
            trigger,
            at: DVec3::from_array(e.pos),
            reach: if trigger { 0.0 } else { half + 0.7 },
            auto,
            missing: false,
            in_order: false,
        }
    };
    if !plan.goals.is_empty() {
        let goals = plan
            .goals
            .iter()
            .map(
                |n| match sim.entities.values().find(|e| &e.name == n && !bot_ids.contains(&e.id.0)) {
                    Some(e) => make(e, false),
                    None => Goal {
                        name: n.clone(),
                        kind: "missing".into(),
                        id: None,
                        trigger: false,
                        at: DVec3::ZERO,
                        reach: 0.0,
                        auto: false,
                        missing: true,
                        in_order: true,
                    },
                },
            )
            .collect();
        return (goals, None);
    }
    let candidates: Vec<&voxel_sim::Entity> = sim
        .entities
        .values()
        .filter(|e| !bot_ids.contains(&e.id.0) && e.player.is_none() && e.kind != "spawn" && e.kind != "debris")
        .filter(|e| !has_word(&e.name, &HAZARD_WORDS) && !has_word(&e.kind, &HAZARD_WORDS))
        .collect();
    // A race course (kit/race): the start, the gates in their order, then
    // the finish, driven in that order (a gate skipped does not count).
    let mut course: Vec<(u8, f64, &voxel_sim::Entity)> = candidates
        .iter()
        .filter(|e| e.script.as_deref() == Some("kit/race"))
        .map(|e| {
            let role = e.props.get("role").and_then(|v| v.as_str()).unwrap_or("start");
            let rank = match role {
                "start" => 0,
                "gate" => 1,
                _ => 2,
            };
            (rank, e.props.get("order").and_then(|v| v.as_f64()).unwrap_or(1.0), *e)
        })
        .collect();
    if course.iter().any(|c| c.0 == 2) {
        course.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap_or(std::cmp::Ordering::Equal));
        let goals = course
            .iter()
            .map(|c| Goal {
                in_order: true,
                ..make(c.2, true)
            })
            .collect();
        return (
            goals,
            Some("a race course (kit/race): start, every gate in order, then the finish".into()),
        );
    }
    let named: Vec<Goal> = candidates
        .iter()
        .filter(|e| has_word(&e.name, &GOAL_WORDS) || has_word(&e.kind, &GOAL_WORDS))
        .map(|e| make(e, true))
        .collect();
    if !named.is_empty() {
        return (
            named,
            Some(
                "goals found by name or kind (goal, finish, exit, win, flag, coin, star, gem, treasure, chest, trophy, portal, checkpoint)"
                    .into(),
            ),
        );
    }
    let triggers: Vec<Goal> = candidates.iter().filter(|e| e.kind == "trigger").map(|e| make(e, true)).collect();
    if !triggers.is_empty() {
        return (
            triggers,
            Some("no entity is named like a goal, so every trigger (except hazards such as lava or kill zones) is treated as one".into()),
        );
    }
    (Vec::new(), None)
}

struct Watch {
    event_cursor: usize,
    entered: BTreeMap<String, (u64, String)>,
    fell_out: Vec<String>,
    tick_ms: Vec<f64>,
    lowest: BTreeMap<String, f64>,
    entities_max: usize,
    steps: Vec<StepSpec>,
    won: Option<(u64, String, String)>,
    messages: Vec<(u64, String, String)>,
    /// When the check's real time is up.
    end: std::time::Instant,
}

impl Watch {
    /// Is the check's real time up?
    fn out_of_time(&self) -> bool {
        std::time::Instant::now() >= self.end
    }

    /// Run `ticks` ticks with these inputs, recording what happened.
    fn advance(&mut self, s: &mut PlaySession, inputs: Vec<BotInput>, ticks: u64, cancel: &Cancel) -> ApiResult<()> {
        let spec = StepSpec {
            ticks,
            inputs,
            until: None,
            clock: None,
        };
        let samples = &mut self.tick_ms;
        let rep = s.step_observed(&spec, cancel, &mut |p, _| {
            samples.push(p.server_tick_ms());
            Ok(())
        })?;
        for m in rep.messages {
            self.messages.push((m.tick, m.to, m.text));
        }
        // Merge with the last step when the inputs are the same, so saved
        // tests stay short.
        let bots = s.sim().players.len().max(1) as u64;
        match self.steps.last_mut() {
            Some(last)
                if last.inputs == spec.inputs
                    && last.ticks + ticks <= crate::play::MAX_STEP_TICKS
                    && (last.ticks + ticks) * bots <= crate::play::MAX_BOT_TICKS =>
            {
                last.ticks += ticks
            }
            _ => self.steps.push(spec),
        }
        for e in s.events_from(self.event_cursor) {
            match &e.event {
                SimEvent::TriggerEnter { trigger_name, .. } => {
                    self.entered.entry(trigger_name.clone()).or_insert((e.tick, e.who.clone()));
                }
                SimEvent::FellOut { entity } => self.fell_out.push(format!("entity #{} at tick {}", entity.0, e.tick)),
                _ => {}
            }
        }
        self.event_cursor = s.event_count();
        for b in &rep.bots {
            let low = self.lowest.entry(b.name.clone()).or_insert(f64::INFINITY);
            *low = low.min(b.pos[1]);
        }
        self.entities_max = self.entities_max.max(s.sim().entities.len());
        Ok(())
    }

    fn check_win(&mut self, s: &PlaySession, w: &WinCondition) {
        if self.won.is_some() {
            return;
        }
        let tick = s.tick();
        for b in s.bot_states() {
            let Some(want) = &w.hud_contains else { break };
            let want = want.to_lowercase();
            if let Some(h) = b.screen_text().lines().find(|l| l.to_lowercase().contains(&want)) {
                self.won = Some((tick, b.name.clone(), format!("{}'s HUD shows \"{h}\"", b.name)));
                return;
            }
        }
        if let Some(want) = &w.message_contains {
            let want = want.to_lowercase();
            if let Some((t, to, text)) = self.messages.iter().find(|(_, _, t)| t.to_lowercase().contains(&want)) {
                self.won = Some((*t, to.clone(), format!("{to} got the message \"{text}\"")));
                return;
            }
        }
        if let Some(p) = &w.prop {
            let ok = |v: &serde_json::Value| match (&w.at_least, &w.equals) {
                (Some(n), _) => v.as_f64().is_some_and(|x| x >= *n),
                (_, Some(e)) => v == e,
                _ => false,
            };
            match &w.entity {
                Some(n) => {
                    if let Some(e) = s.sim().entities.values().find(|e| &e.name == n)
                        && let Some(v) = e.props.get(p)
                        && ok(v)
                    {
                        self.won = Some((tick, n.clone(), format!("{p} on {n} is {v}")));
                    }
                }
                None => {
                    for b in s.bot_states() {
                        if let Some(e) = s.sim().entities.get(&voxel_sim::EntityId(b.entity))
                            && let Some(v) = e.props.get(p)
                            && ok(v)
                        {
                            self.won = Some((tick, b.name.clone(), format!("{p} on {} is {v}", b.name)));
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn path_summary(p: &NavPath, spawn: DVec3, goal: &Goal) -> SpawnPath {
    let end = p.points.last().map(|w| DVec3::from_array(w.pos)).unwrap_or(spawn);
    let reachable = p.complete || (goal.reach > 0.0 && flat(end, goal.at) <= goal.reach && (end.y - goal.at.y).abs() < 2.0);
    SpawnPath {
        spawn: r3(spawn),
        reachable,
        length: round2(p.length),
        jumps: p.points.iter().filter(|w| w.jump).count(),
        ends_at: (!reachable).then(|| r3(end)),
    }
}

/// Is the goal met now? Returns who got it.
fn goal_met(s: &PlaySession, w: &Watch, g: &Goal) -> Option<(u64, String)> {
    if g.trigger {
        return w.entered.get(&g.name).cloned();
    }
    let id = g.id?;
    let states = s.bot_states();
    // Scripts may take an entity away and put a copy back with the same
    // name, or unnamed in the same place (a new round's coins): follow the
    // copy instead of counting the goal as collected.
    let here = s.sim().entities.get(&voxel_sim::EntityId(id)).or_else(|| {
        s.sim().entities.values().find(|e| {
            e.kind == g.kind
                && e.player.is_none()
                && if e.name.is_empty() {
                    (DVec3::from_array(e.pos) - g.at).length() < 0.5
                } else {
                    e.name == g.name
                }
        })
    });
    let at = here.map(|e| DVec3::from_array(e.pos)).unwrap_or(g.at);
    let near = states
        .iter()
        .filter(|b| {
            let p = DVec3::from_array(b.pos);
            flat(p, at) <= g.reach && (p.y - at.y).abs() < 2.0
        })
        .min_by(|a, b| {
            flat(DVec3::from_array(a.pos), at)
                .partial_cmp(&flat(DVec3::from_array(b.pos), at))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    if let Some(b) = near {
        return Some((s.tick(), b.name.clone()));
    }
    if here.is_none() {
        // Collected (a script removed it) by whoever was closest.
        let who = states
            .iter()
            .min_by(|a, b| {
                flat(DVec3::from_array(a.pos), at)
                    .partial_cmp(&flat(DVec3::from_array(b.pos), at))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|b| b.name.clone())
            .unwrap_or_default();
        return Some((s.tick(), who));
    }
    None
}

/// Drive every bot to one goal. Returns the result for it.
fn drive(
    s: &mut PlaySession,
    w: &mut Watch,
    paths: &mut PathCache,
    plan: &CheckPlan,
    g: &Goal,
    fall_y: f64,
    cancel: &Cancel,
) -> ApiResult<GoalResult> {
    let start_tick = s.tick();
    let mut out = GoalResult {
        name: g.name.clone(),
        kind: if g.trigger { "trigger".into() } else { g.kind.clone() },
        at: r3(g.at),
        auto: g.auto,
        reached: false,
        by: None,
        tick: None,
        seconds: 0.0,
        paths: Vec::new(),
        stuck_at: None,
        closest_m: None,
        respawns: 0,
        out_of_time: false,
        detail: String::new(),
    };
    if let Some((t, who)) = goal_met(s, w, g) {
        out.reached = true;
        out.by = Some(who.clone());
        out.tick = Some(t);
        out.detail = format!("{who} already got here on the way to another goal (tick {t})");
        return Ok(out);
    }
    let states = s.bot_states();
    let mut drivers: Vec<Driver> = states
        .iter()
        .map(|b| {
            let pos = DVec3::from_array(b.pos);
            let walk = paths.get(s, pos, g.at);
            let (path, ride) = route(s, pos, g.at, walk, w.end);
            Driver {
                next: 1.min(path.len()),
                path,
                ride,
                rides: 0,
                leaping: false,
                leap_share: 1.0,
                leaps: 0,
                prev_pos: pos,
                last_check_tick: start_tick,
                last_check_pos: pos,
                stuck: 0,
                replans: 0,
                jump_next: false,
                gave_up: None,
            }
        })
        .collect();
    let deadline = start_tick + plan.time_limit;
    loop {
        cancel.check()?;
        if let Some((t, who)) = goal_met(s, w, g) {
            out.reached = true;
            out.tick = Some(t);
            out.seconds = round2((t.saturating_sub(start_tick)) as f64 / TICK_HZ as f64);
            out.detail = format!("{who} reached it in {:.1} s", out.seconds);
            out.by = Some(who);
            break;
        }
        let now = s.tick();
        if w.out_of_time() {
            out.out_of_time = true;
            break;
        }
        if now >= deadline || drivers.iter().all(|d| d.gave_up.is_some()) {
            break;
        }
        let states = s.bot_states();
        let mut inputs = Vec::new();
        // Near a gap to jump, steer every tick: a chunk of ticks would
        // carry the bot over the edge before it jumps.
        let mut fine = false;
        for (d, b) in drivers.iter_mut().zip(&states) {
            let pos = DVec3::from_array(b.pos);
            if d.gave_up.is_some() {
                continue;
            }
            if pos.y < fall_y {
                d.gave_up = Some(pos);
                continue;
            }
            // Teleported (a respawn at a checkpoint, a script moving the
            // player): the old path starts somewhere else now.
            let teleported = (pos - d.prev_pos).length() > 4.0;
            d.prev_pos = pos;
            if teleported {
                out.respawns += 1;
            }
            if teleported && d.ride.as_ref().is_none_or(|r| r.stage == ride::Stage::ToBoard) {
                let walk = s.nav_path(pos, g.at, nav_nodes(pos, g.at));
                let (path, ride) = route(s, pos, g.at, walk, w.end);
                d.path = path;
                d.next = 1.min(d.path.len());
                d.ride = if d.rides < MAX_RIDES { ride } else { None };
                d.leaping = false;
                d.stuck = 0;
                d.last_check_tick = now;
                d.last_check_pos = pos;
            }
            // A novice stops now and then to look around (never mid-jump
            // or on a moving platform); the pause is not being stuck.
            if plan.skill == Skill::Novice
                && !d.leaping
                && d.ride.is_none()
                && b.on_ground
                && (now - start_tick) % NOVICE_LOOK_EVERY < NOVICE_LOOK_TICKS
            {
                d.last_check_tick = now;
                d.last_check_pos = pos;
                inputs.push(BotInput {
                    bot: b.name.clone(),
                    ..Default::default()
                });
                continue;
            }
            if let Some(r) = d.ride.as_mut() {
                match r.steer(s, pos, b.on_ground, now, d.next >= d.path.len()) {
                    ride::RideStep::Follow => {}
                    ride::RideStep::Drive { toward, jump } => {
                        // Waiting and riding are not being stuck.
                        d.last_check_tick = now;
                        d.last_check_pos = pos;
                        fine = true;
                        inputs.push(BotInput {
                            bot: b.name.clone(),
                            toward: Some(r3(toward)),
                            run: false,
                            jump,
                            ..Default::default()
                        });
                        continue;
                    }
                    ride::RideStep::Done => {
                        d.ride = None;
                        d.rides += 1;
                        let walk = s.nav_path(pos, g.at, nav_nodes(pos, g.at));
                        let (path, ride) = route(s, pos, g.at, walk, w.end);
                        d.path = path;
                        d.next = 1.min(d.path.len());
                        d.ride = if d.rides < MAX_RIDES { ride } else { None };
                        d.stuck = 0;
                        d.last_check_tick = now;
                        d.last_check_pos = pos;
                    }
                }
            }
            // Progress checks: jump, then find the way again, then give up.
            if now >= d.last_check_tick + CHECK_EVERY {
                let moved = (pos - d.last_check_pos).length();
                d.last_check_tick = now;
                d.last_check_pos = pos;
                if moved < MIN_PROGRESS {
                    d.stuck += 1;
                    match d.stuck {
                        1 => d.jump_next = true,
                        2 | 3 => {
                            let walk = s.nav_path(pos, g.at, nav_nodes(pos, g.at));
                            if walk.is_ok() {
                                let (path, ride) = route(s, pos, g.at, walk, w.end);
                                d.path = path;
                                d.next = 1.min(d.path.len());
                                d.ride = if d.rides < MAX_RIDES { ride } else { None };
                                d.replans += 1;
                            }
                            d.jump_next = d.stuck == 3;
                        }
                        n if n >= GIVE_UP => {
                            d.gave_up = Some(pos);
                            continue;
                        }
                        _ => d.jump_next = true,
                    }
                } else {
                    d.stuck = 0;
                }
            }
            // Down from a gap jump: on the far side (a landing past the
            // landing point counts), or short of it.
            if d.leaping && b.on_ground {
                d.leaping = false;
                if let Some(wp) = d.path.get(d.next)
                    && wp.leap
                {
                    let t = DVec3::from_array(wp.pos);
                    if flat(t, pos) < 1.5 && (t.y - pos.y).abs() < 0.4 {
                        d.next += 1;
                    }
                }
            }
            while d.next < d.path.len() {
                let t = DVec3::from_array(d.path[d.next].pos);
                // A gap's landing counts once down on it.
                if d.path[d.next].leap && (d.leaping || !b.on_ground) {
                    break;
                }
                if flat(t, pos) < 0.4 && (t.y - pos.y).abs() < 1.0 {
                    d.next += 1;
                } else {
                    break;
                }
            }
            let (target, wp_jump, wp_leap) = match d.path.get(d.next) {
                Some(wp) => (DVec3::from_array(wp.pos), wp.jump, wp.leap),
                None => (g.at, false, false),
            };
            let mut target = target;
            let near = flat(target, pos);
            let takeoff = (d.next > 0)
                .then(|| d.path.get(d.next - 1))
                .flatten()
                .map(|w| DVec3::from_array(w.pos));
            // Heading for the far side of a gap: jump at the edge; on the
            // ground away from the edge (back from a fall), walk to the
            // edge first.
            let mut leap_now = false;
            if wp_leap && b.on_ground {
                match takeoff {
                    Some(t) if flat(t, pos) >= 0.9 => {
                        d.next -= 1;
                        target = t;
                    }
                    _ => leap_now = true,
                }
            }
            if leap_now {
                d.leaping = true;
                d.leap_share = leap_speed(s, pos, target);
                if plan.skill == Skill::Novice {
                    d.leap_share = (d.leap_share * NOVICE_LEAP_ERROR[d.leaps % NOVICE_LEAP_ERROR.len()]).min(1.0);
                }
                d.leaps += 1;
            }
            let to_edge = d.path.get(d.next + 1).is_some_and(|w| w.leap);
            // Near a gap, steer with an exact speed: the one that carries
            // the jump from the edge to the landing.
            let leap_share = match (wp_leap, to_edge) {
                (true, _) if d.leaping => Some(d.leap_share),
                (true, _) => Some(takeoff.map_or(1.0, |t| leap_speed(s, t, DVec3::from_array(d.path[d.next].pos)))),
                (_, true) => {
                    let landing = DVec3::from_array(d.path[d.next + 1].pos);
                    // Up to the speed for a jump from 0.4 m before the edge.
                    Some(leap_speed(
                        s,
                        target,
                        landing + (landing - target).with_y(0.0).normalize_or_zero() * 0.4,
                    ))
                }
                _ => None,
            };
            let jump = d.jump_next || leap_now || (wp_jump && b.on_ground && near < 1.5 && target.y > pos.y + 0.3);
            d.jump_next = false;
            if (to_edge && near < 2.0) || wp_leap {
                fine = true;
            }
            let input = match leap_share {
                Some(share) => {
                    let d2 = DVec2::new(target.x - pos.x, target.z - pos.z);
                    let m = if d2.length() < 0.05 { DVec2::ZERO } else { d2.normalize() * share };
                    BotInput {
                        bot: b.name.clone(),
                        r#move: Some([m.x, m.y]),
                        run: true,
                        jump,
                        ..Default::default()
                    }
                }
                None => BotInput {
                    bot: b.name.clone(),
                    toward: Some(r3(target)),
                    run: plan.run,
                    jump,
                    ..Default::default()
                },
            };
            inputs.push(input);
        }
        let chunk = if fine { 1 } else { CHUNK };
        let ticks = chunk.min(deadline.saturating_sub(now)).max(1);
        w.advance(s, inputs, ticks, cancel)?;
        if let Some(win) = &plan.win {
            w.check_win(s, win);
        }
    }
    out.paths = Vec::new();
    if !out.reached {
        let states = s.bot_states();
        let best = states
            .iter()
            .zip(&drivers)
            .map(|(b, d)| d.gave_up.unwrap_or(DVec3::from_array(b.pos)))
            .min_by(|a, b| {
                (*a - g.at)
                    .length()
                    .partial_cmp(&(*b - g.at).length())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some(p) = best {
            out.stuck_at = Some(r3(p));
            out.closest_m = Some(round2((p - g.at).length()));
        }
        out.seconds = round2(s.tick().saturating_sub(start_tick) as f64 / TICK_HZ as f64);
        let why = if out.out_of_time {
            "the check's real time was up (max_minutes)"
        } else if drivers.iter().all(|d| d.gave_up.is_some()) {
            "every player got stuck"
        } else {
            "time ran out"
        };
        out.detail = format!(
            "not reached: {why} after {:.1} s; the closest got to {:.1} m away, at {:?}",
            out.seconds,
            out.closest_m.unwrap_or(0.0),
            out.stuck_at.unwrap_or_default()
        );
    }
    Ok(out)
}

/// Play the session's game: every goal in turn, then a short wait for
/// scripts to react. `spawns` are the level's spawn points.
pub fn run(s: &mut PlaySession, plan: &CheckPlan, cancel: &Cancel) -> ApiResult<Run> {
    let t0 = std::time::Instant::now();
    let start_state = s.bot_states();
    let bot_ids: BTreeSet<u32> = start_state.iter().map(|b| b.entity).collect();
    let mut spawns: Vec<DVec3> = s
        .sim()
        .entities
        .values()
        .filter(|e| e.kind == "spawn")
        .map(|e| DVec3::from_array(e.pos))
        .collect();
    if spawns.is_empty() {
        spawns = start_state.iter().map(|b| DVec3::from_array(b.pos)).collect();
    }
    let lowest_start = spawns
        .iter()
        .map(|p| p.y)
        .chain(start_state.iter().map(|b| b.pos[1]))
        .fold(f64::INFINITY, f64::min);
    let fall_y = lowest_start - 40.0;
    let (mut goals, goals_note) = find_goals(s, plan, &bot_ids);
    let mut goal_cut = None;
    // Nearest first from the first player, chained: the order a player
    // would collect them in (a course keeps its own order).
    if !goals.iter().any(|g| g.in_order) {
        let mut from = start_state.first().map(|b| DVec3::from_array(b.pos)).unwrap_or(DVec3::ZERO);
        let mut left = goals;
        let mut ordered = Vec::new();
        while !left.is_empty() {
            let i = (0..left.len())
                .min_by(|&a, &b| {
                    let (ga, gb) = (&left[a], &left[b]);
                    (ga.missing, (ga.at - from).length(), ga.name.as_str())
                        .partial_cmp(&(gb.missing, (gb.at - from).length(), gb.name.as_str()))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(0);
            let g = left.remove(i);
            if !g.missing {
                from = g.at;
            }
            ordered.push(g);
        }
        goals = ordered;
    }
    if goals.len() > MAX_GOALS {
        goal_cut = Some(format!(
            "{} goals found; only the first {MAX_GOALS} on the way were driven",
            goals.len()
        ));
        goals.truncate(MAX_GOALS);
    }
    s.count_bytes();
    let bytes_from_tick = s.tick();
    let entities_start = s.sim().entities.len();
    let mut w = Watch {
        event_cursor: s.event_count(),
        entered: BTreeMap::new(),
        fell_out: Vec::new(),
        tick_ms: Vec::new(),
        lowest: BTreeMap::new(),
        entities_max: entities_start,
        steps: Vec::new(),
        won: None,
        messages: Vec::new(),
        end: t0 + plan.max_real,
    };
    // Triggers entered while joining (a spawn inside a goal) count.
    for e in s.events_from(0) {
        if let SimEvent::TriggerEnter { trigger_name, .. } = &e.event {
            w.entered.entry(trigger_name.clone()).or_insert((e.tick, e.who.clone()));
        }
    }
    let mut results = Vec::new();
    let mut paths = PathCache::default();
    for g in &goals {
        let mut r = if g.missing {
            GoalResult {
                name: g.name.clone(),
                kind: "missing".into(),
                at: [0.0; 3],
                auto: false,
                reached: false,
                by: None,
                tick: None,
                seconds: 0.0,
                paths: Vec::new(),
                stuck_at: None,
                closest_m: None,
                respawns: 0,
                out_of_time: false,
                detail: format!("no trigger or entity named '{}' in this world", g.name),
            }
        } else if w.out_of_time() {
            GoalResult {
                name: g.name.clone(),
                kind: g.kind.clone(),
                at: r3(g.at),
                auto: g.auto,
                reached: false,
                by: None,
                tick: None,
                seconds: 0.0,
                paths: Vec::new(),
                stuck_at: None,
                closest_m: None,
                respawns: 0,
                out_of_time: true,
                detail: "not tried: the check's real time was up (max_minutes)".into(),
            }
        } else if s.tick() >= MAX_TOTAL_TICKS {
            GoalResult {
                name: g.name.clone(),
                kind: g.kind.clone(),
                at: r3(g.at),
                auto: g.auto,
                reached: false,
                by: None,
                tick: None,
                seconds: 0.0,
                paths: Vec::new(),
                stuck_at: None,
                closest_m: None,
                respawns: 0,
                out_of_time: false,
                detail: "not tried: the check used its 20 minutes of game time".into(),
            }
        } else {
            drive(s, &mut w, &mut paths, plan, g, fall_y, cancel)?
        };
        if !g.missing && !w.out_of_time() {
            r.paths = spawns
                .iter()
                .map(|sp| match paths.get(s, *sp, g.at) {
                    Ok(p) => path_summary(&p, *sp, g),
                    Err(_) => SpawnPath {
                        spawn: r3(*sp),
                        reachable: false,
                        length: 0.0,
                        jumps: 0,
                        ends_at: None,
                    },
                })
                .collect();
        }
        results.push(r);
    }
    // Enemies to beat (an arena, waves): bots with weapons fight them
    // until the win shows or the time is up.
    // Quests (a role-playing game): a bot talks to the characters and
    // does the steps.
    let mut quested = None;
    if w.won.is_none() && quests::wanted(s) && !w.out_of_time() && s.tick() < MAX_TOTAL_TICKS {
        let limit = (plan.time_limit * 4).max(240 * TICK_HZ as u64).min(MAX_TOTAL_TICKS - s.tick());
        quested = Some(quests::play(s, &mut w, plan, limit, cancel)?);
    }
    let mut fought = None;
    if (goals.is_empty() && quested.is_none() || plan.win.is_some() && w.won.is_none())
        && fight::wanted(s)
        && !w.out_of_time()
        && s.tick() < MAX_TOTAL_TICKS
    {
        let limit = plan.time_limit.max(60 * TICK_HZ as u64).min(MAX_TOTAL_TICKS - s.tick());
        fought = Some(fight::fight(s, &mut w, plan, limit, cancel)?);
    }
    // A win that comes with time (a round that ends, a timer): keep the
    // game running until it shows or the time limit is up.
    if let Some(win) = &plan.win {
        let until = (s.tick() + plan.time_limit).min(MAX_TOTAL_TICKS);
        while w.won.is_none() && s.tick() < until && !w.out_of_time() {
            cancel.check()?;
            let n = (CHUNK * 6).min(until - s.tick());
            w.advance(s, Vec::new(), n, cancel)?;
            w.check_win(s, win);
        }
    }
    let out_of_time = w.out_of_time()
        && (results.iter().any(|g| g.out_of_time)
            || w.won.is_none() && (plan.win.is_some() || quests::wanted(s) && quested.is_none() || goals.is_empty() && fight::wanted(s)));
    // Let scripts react (a win screen a second after the goal), and give a
    // game with nothing to drive some time to show its errors.
    let settle = if goals.is_empty() && fought.is_none() && quested.is_none() {
        10 * TICK_HZ as u64
    } else {
        TICK_HZ as u64
    };
    let mut left = settle;
    while left > 0 {
        let n = left.min(CHUNK * 6);
        w.advance(s, Vec::new(), n, cancel)?;
        if let Some(win) = &plan.win {
            w.check_win(s, win);
        }
        left -= n;
    }
    // Script errors, grouped.
    let (log, errors_total) = s.log_all();
    let mut errors: Vec<ScriptErrorLine> = Vec::new();
    for l in log.iter().filter(|l| l.starts_with("ERROR")) {
        let (at, msg) = script_location(l);
        let msg = msg.trim_end_matches(" (repeats; hiding it from now on)").to_string();
        match errors.iter_mut().find(|e| e.message == msg) {
            Some(e) => e.count += 1,
            None => errors.push(ScriptErrorLine {
                at,
                message: msg,
                count: 1,
            }),
        }
    }
    // Perf.
    let mut times = w.tick_ms.clone();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95 = percentile(&times, 0.95);
    let real_s = t0.elapsed().as_secs_f64();
    let ticks_run = s.tick().saturating_sub(bytes_from_tick);
    let game_s = ticks_run as f64 / TICK_HZ as f64;
    let (down, up) = s.bytes();
    let n_bots = start_state.len().max(1) as f64;
    let mut kinds = BTreeMap::new();
    for e in s.sim().entities.values() {
        *kinds.entry(e.kind.clone()).or_insert(0usize) += 1;
    }
    let mut notes = Vec::new();
    if cfg!(debug_assertions) {
        notes.push("debug build: timings are several times slower than the release engine".into());
    }
    notes.push("bandwidth is counted from the messages themselves, without compression; it is the same on every machine".into());
    let perf = GamePerf {
        measured_on: format!(
            "this machine ({} {}, {} threads), headless, {} bots",
            std::env::consts::OS,
            std::env::consts::ARCH,
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            start_state.len()
        ),
        server_tick: TickTimes {
            ticks: times.len(),
            p50_ms: round3(percentile(&times, 0.5)),
            p95_ms: round3(p95),
            max_ms: round3(times.last().copied().unwrap_or(0.0)),
            budget_ms: round3(TICK_BUDGET_MS),
            budget_used: round3(p95 / TICK_BUDGET_MS),
        },
        speed_x_realtime: if real_s > 0.0 { round2(game_s / real_s) } else { 0.0 },
        entities_start,
        entities_end: s.sim().entities.len(),
        entities_max: w.entities_max,
        entity_kinds: kinds.clone(),
        down_kb_per_s_per_player: if game_s > 0.0 {
            round2(down as f64 / 1024.0 / game_s / n_bots)
        } else {
            0.0
        },
        up_kb_per_s_per_player: if game_s > 0.0 {
            round2(up as f64 / 1024.0 / game_s / n_bots)
        } else {
            0.0
        },
        render: None,
        notes,
    };
    let players: Vec<PlayerLine> = s
        .bot_states()
        .iter()
        .map(|b| PlayerLine {
            name: b.name.clone(),
            pos: r3(DVec3::from_array(b.pos)),
            corrections: b.corrections,
            predicted_off_m: round2((DVec3::from_array(b.predicted) - DVec3::from_array(b.pos)).length()),
            lowest_y: round2(w.lowest.get(&b.name).copied().unwrap_or(b.pos[1])),
        })
        .collect();
    let fell_through: Vec<String> = players
        .iter()
        .filter(|p| p.lowest_y < fall_y)
        .map(|p| format!("{} went down to y {:.1}", p.name, p.lowest_y))
        .collect();
    let win = plan.win.as_ref().map(|c| match &w.won {
        Some((t, by, detail)) => WinResult {
            condition: c.clone(),
            met: true,
            tick: Some(*t),
            by: Some(by.clone()),
            detail: detail.clone(),
        },
        None => WinResult {
            condition: c.clone(),
            met: false,
            tick: None,
            by: None,
            detail: format!("never happened: {}", c.describe()),
        },
    });
    let mut goals_note = goals_note;
    if let Some(c) = goal_cut {
        goals_note = Some(match goals_note {
            Some(n) => format!("{n}; {c}"),
            None => c,
        });
    }
    Ok(Run {
        goals: results,
        win,
        errors,
        errors_total,
        players,
        fell_out: w.fell_out.clone(),
        fell_through,
        debris: kinds.get("debris").copied().unwrap_or(0),
        ticks: s.tick(),
        goals_note,
        fall_y,
        out_of_time,
        steps: w.steps,
        real_ms: real_s * 1000.0,
        perf,
        fight: fought,
        quests: quested,
        pad_problems: s.pad_view(None).map(|v| v.problems).unwrap_or_default(),
    })
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

// ----------------------------------------------------------------- verdict

/// A play test saved from a check's run.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SavedCheckTest {
    pub name: String,
    /// Relative to the project folder.
    pub path: String,
    pub steps: usize,
    /// The saved test was run again in a fresh game straight away.
    pub replay_passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GameReport {
    /// True when every check of level "error" passed.
    pub passed: bool,
    pub world: String,
    /// The verdict in plain words.
    pub summary: String,
    /// Failures first.
    pub checks: Vec<CheckLine>,
    pub goals: Vec<GoalResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub win: Option<WinResult>,
    pub perf: GamePerf,
    pub players: Vec<PlayerLine>,
    /// Script and server errors, grouped, with script:line.
    pub errors: Vec<ScriptErrorLine>,
    /// What to change, most important first.
    pub suggestions: Vec<String>,
    /// Game ticks played (30 per second).
    pub ticks: u64,
    pub game_time_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_test: Option<SavedCheckTest>,
    /// When the game has enemies and the bots hold weapons: how the fight
    /// went (the bots fight after reaching the goals, until the win shows).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fight: Option<FightResult>,
    /// When the project has quests: how a bot did playing them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quests: Option<QuestRun>,
    pub notes: Vec<String>,
    /// Real milliseconds the check took.
    pub real_ms: f64,
}

fn line(name: &str, passed: bool, level: &str, detail: String) -> CheckLine {
    CheckLine {
        name: name.into(),
        passed,
        level: level.into(),
        detail,
    }
}

fn fmt_p(p: [f64; 3]) -> String {
    format!("({:.1}, {:.1}, {:.1})", p[0], p[1], p[2])
}

/// A report for a game that would not even start.
pub fn not_started(world: &str, e: &ApiError) -> GameReport {
    GameReport {
        passed: false,
        world: world.into(),
        summary: format!("FAIL: the game on '{world}' did not start: {}.", e.message),
        checks: vec![line("starts", false, "error", e.message.clone())],
        goals: Vec::new(),
        win: None,
        perf: GamePerf::default(),
        players: Vec::new(),
        errors: Vec::new(),
        suggestions: vec![
            e.hint
                .clone()
                .unwrap_or_else(|| "fix the world so play_start works, then check again".into()),
        ],
        ticks: 0,
        game_time_s: 0.0,
        saved_test: None,
        fight: None,
        quests: None,
        notes: Vec::new(),
        real_ms: 0.0,
    }
}

/// Judge a run.
pub fn judge(world: &str, plan: &CheckPlan, run: Run) -> GameReport {
    let mut checks = Vec::new();
    let mut sug = Vec::new();
    let mut notes = Vec::new();
    let goals = &run.goals;
    if let Some(n) = &run.goals_note {
        notes.push(n.clone());
    }
    // Goals. Quests and fights are goals too.
    if goals.is_empty()
        && let Some(q) = &run.quests
    {
        checks.push(line(
            "goals",
            true,
            "info",
            format!("no place to walk to; the quests are the goal ({})", q.detail),
        ));
    } else if goals.is_empty() && run.fight.is_some() && run.win.is_none() {
        checks.push(line(
            "goals",
            true,
            "info",
            "no place to walk to; beating the enemies is the goal".into(),
        ));
    } else if goals.is_empty() && run.win.is_none() {
        checks.push(line(
            "goals",
            false,
            "warning",
            "no goal found: no trigger or entity named like a goal (goal, finish, exit, coin, ...), and no `goals` or `win` given; only crashes, falls, errors and speed were checked".into(),
        ));
        sug.push(
            "Give the level a goal: a trigger named \"goal\" (entity_place {kind: \"trigger\", name: \"goal\", ...}), or pass goals: [\"<trigger name>\"] or win: {hud_contains: \"you win\"} to game_check.".into(),
        );
    } else if goals.is_empty() {
        checks.push(line(
            "goals",
            true,
            "info",
            "no goal to walk to; only the win condition is checked".into(),
        ));
    } else {
        let names: Vec<&str> = goals.iter().map(|g| g.name.as_str()).collect();
        checks.push(line(
            "goals",
            true,
            "info",
            format!("{} goal(s): {}", goals.len(), names.join(", ")),
        ));
    }
    if !goals.is_empty() {
        let reached = goals.iter().filter(|g| g.reached).count();
        let missed: Vec<String> = goals
            .iter()
            .filter(|g| !g.reached)
            .map(|g| format!("'{}' {}", g.name, g.detail))
            .collect();
        // Goals the check found by itself and had no time for are not
        // known to be broken; goals the author named must be reached.
        let only_untried = goals.iter().all(|g| g.reached || g.auto && g.out_of_time);
        checks.push(line(
            "beatable",
            reached == goals.len(),
            if only_untried { "warning" } else { "error" },
            if missed.is_empty() {
                format!("a player reached every goal ({reached} of {})", goals.len())
            } else {
                format!("{reached} of {} goals reached; {}", goals.len(), missed.join("; "))
            },
        ));
        for g in goals.iter().filter(|g| !g.reached && !g.out_of_time) {
            if g.kind == "missing" {
                sug.push(format!(
                    "There is no trigger or entity named '{}': check the name with entity_list.",
                    g.name
                ));
                continue;
            }
            let blocked: Vec<&SpawnPath> = g.paths.iter().filter(|p| !p.reachable).collect();
            if let Some(p) = blocked.first() {
                sug.push(format!(
                    "'{}' at {} can't be reached from the spawn at {}: the best path ends at {}. Open a way in (doorways at least 1 m wide and 2 m tall, steps and ledges under 0.85 m); nav_map with from/to shows where it stops. If it sits inside the ground, world_describe's notes say so and give the height to move it to.",
                    g.name,
                    fmt_p(g.at),
                    fmt_p(p.spawn),
                    fmt_p(p.ends_at.unwrap_or(p.spawn))
                ));
            } else {
                sug.push(format!(
                    "There is a path to '{}', but the player got stuck at {}: look there with play_view or render_view for a gap narrower than a player, a jump that needs precision, or a script that moves players.",
                    g.name,
                    fmt_p(g.stuck_at.unwrap_or(g.at))
                ));
            }
        }
    }
    if run.out_of_time {
        let minutes = round2(plan.max_real.as_secs_f64() / 60.0);
        checks.push(line(
            "finished in time",
            false,
            "warning",
            format!("the check stopped after its {minutes} minute(s) of real time; what it had not tried by then is not judged"),
        ));
        sug.push(format!(
            "The check ran out of its {minutes} minute(s): give it more (max_minutes; `cubiq check --max-minutes`), or name the few `goals` and the `win` that matter in this world. `remember: true` keeps either for later checks."
        ));
    }
    if let Some(q) = &run.quests {
        let all = q.done == q.quests;
        let detail = match &q.stuck {
            Some(why) => format!("{}; stuck at {why}", q.detail),
            None => q.detail.clone(),
        };
        checks.push(line("quests", all, "warning", detail));
        if let Some(why) = q.stuck.as_ref().filter(|_| !all) {
            sug.push(format!(
                "The bot could not finish the quests: {why}. Check it with quest_check and dialogue_check, then play that part with play_start and play_step (a bot's `choose` answers, `act: \"interact\"` talks)."
            ));
        }
    }
    if let Some(f) = &run.fight {
        checks.push(line("fight", true, "info", f.detail.clone()));
    }
    if let Some(w) = &run.win {
        checks.push(line("win", w.met, "error", w.detail.clone()));
        if !w.met {
            sug.push(if let Some(f) = run.fight.as_ref().filter(|_| goals.iter().all(|g| g.reached)) {
                format!(
                    "The bots fought ({}) but the win never showed ({}): check that enemies can reach the players and be hit (play_view, play_aim), and the script that should announce the win (script_read).",
                    f.detail,
                    w.condition.describe()
                )
            } else if goals.is_empty() && run.quests.is_none() {
                format!(
                    "Nobody won ({}) and there was nothing to go to or fight: name the goals (`goals`), give players a weapon (kit/weapon) if they must fight, or check the win condition's spelling.",
                    w.condition.describe()
                )
            } else if !goals.is_empty() && goals.iter().all(|g| g.reached) {
                format!(
                    "Every goal was reached but the win never showed ({}): check the script that should announce it (script_read), or the condition's spelling.",
                    w.condition.describe()
                )
            } else {
                format!("Nobody won ({}); fix the goals above first.", w.condition.describe())
            });
        }
    }
    // Falling.
    let fell_ok = run.fell_out.is_empty() && run.fell_through.is_empty();
    let mut what = Vec::new();
    if !run.fell_out.is_empty() {
        what.push(format!("fell out of the world: {}", run.fell_out.join(", ")));
    }
    what.extend(run.fell_through.iter().cloned());
    checks.push(line(
        "stays in the world",
        fell_ok,
        "error",
        if fell_ok {
            format!(
                "nothing fell out of the world; players stayed above y {:.0} (40 m under the lowest spawn)",
                run.fall_y
            )
        } else {
            what.join("; ")
        },
    ));
    if !fell_ok {
        sug.push("Something fell out of the world: close holes in the floor, or catch falls with a trigger whose script moves players back to a spawn.".into());
    }
    checks.push(line(
        "debris",
        run.debris <= MAX_DEBRIS,
        "warning",
        format!(
            "{} loose piece(s) of debris at the end (over {MAX_DEBRIS} slows the server)",
            run.debris
        ),
    ));
    // Scripts.
    if run.errors.is_empty() && run.errors_total == 0 {
        checks.push(line("script errors", true, "error", "no script or server errors".into()));
    } else {
        let first = run.errors.first().map(|e| match &e.at {
            Some(at) if !e.message.starts_with(at.as_str()) => format!("{at}: {}", e.message),
            _ => e.message.clone(),
        });
        checks.push(line(
            "script errors",
            false,
            "error",
            format!(
                "{} error(s) logged, {} different; first: {}",
                run.errors_total,
                run.errors.len(),
                first.unwrap_or_default()
            ),
        ));
        for e in run.errors.iter().take(3) {
            sug.push(match &e.at {
                Some(at) => format!("Fix {at}: {} (script_read shows the script).", e.message),
                None => format!("Fix: {}.", e.message),
            });
        }
    }
    // Entities.
    let p = &run.perf;
    let growing = p.entities_end > p.entities_start * 3 + 200;
    let runaway = p.entities_max > MAX_ENTITIES;
    let top = p
        .entity_kinds
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(k, n)| format!("{n} '{k}'"))
        .unwrap_or_default();
    checks.push(line(
        "entity count",
        !runaway && !growing,
        if runaway { "error" } else { "warning" },
        format!(
            "{} at the start, {} at the end, {} at most (most: {top}); over {MAX_ENTITIES} is a runaway",
            p.entities_start, p.entities_end, p.entities_max
        ),
    ));
    if runaway || growing {
        sug.push(format!(
            "Entities keep piling up ({top}): make the script that spawns them remove old ones (game.remove) or spawn fewer."
        ));
    }
    // Speed.
    let t = &p.server_tick;
    let (tick_ok, tick_level) = if t.p95_ms > TICK_BUDGET_MS {
        (false, "error")
    } else if t.p95_ms > TICK_WARN_MS {
        (false, "warning")
    } else {
        (true, "warning")
    };
    checks.push(line(
        "server tick time",
        tick_ok,
        tick_level,
        format!(
            "p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms per tick against a {:.1} ms budget (warning over {TICK_WARN_MS} ms at p95); measured on {}",
            t.p50_ms, t.p95_ms, t.max_ms, t.budget_ms, p.measured_on
        ),
    ));
    if !tick_ok {
        sug.push("Server ticks are slow: look for scripts doing heavy work every tick (searches, spawns, world edits), lots of debris or physics bodies, and test on the release engine.".into());
    }
    // Multiplayer.
    let worst = run.players.iter().max_by_key(|b| b.corrections);
    let off = run.players.iter().map(|b| b.predicted_off_m).fold(0.0, f64::max);
    let minutes = (run.ticks as f64 / TICK_HZ as f64 / 60.0).max(0.25);
    let (sync_ok, sync_level, sync_detail) = match worst {
        Some(b) => {
            let per_min = b.corrections as f64 / minutes;
            let level = if per_min > 20.0 { "error" } else { "warning" };
            (
                b.corrections == 0 && off <= 0.5,
                level,
                format!(
                    "{} players; most corrections {} ({}), largest prediction gap at the end {:.2} m",
                    run.players.len(),
                    b.corrections,
                    b.name,
                    off
                ),
            )
        }
        None => (true, "warning", "no players".into()),
    };
    checks.push(line("multiplayer sync", sync_ok, sync_level, sync_detail));
    if !sync_ok {
        sug.push("Players' own prediction disagreed with the server: scripts that move or teleport players, moving platforms or pushing physics cause this; it shows as rubber-banding online.".into());
    }
    let kbs = p.down_kb_per_s_per_player;
    checks.push(line(
        "bandwidth",
        kbs <= BANDWIDTH_WARN_KBS,
        "warning",
        format!(
            "{kbs:.1} kB/s down and {:.1} kB/s up per player (warning over {BANDWIDTH_WARN_KBS} kB/s); counted, same on every machine",
            p.up_kb_per_s_per_player
        ),
    ));
    if kbs > BANDWIDTH_WARN_KBS {
        sug.push(
            "Each player gets a lot of data per second: fewer moving entities near players, or fewer script world edits each tick.".into(),
        );
    }
    // Failures first, errors before warnings.
    let rank = |c: &CheckLine| (c.passed, c.level != "error");
    checks.sort_by_key(rank);
    let passed = checks.iter().all(|c| c.passed || c.level != "error");
    let summary = summary(world, passed, &checks, &run, plan);
    notes.extend(run.pad_problems.iter().map(|p| format!("With a game controller: {p}.")));
    notes.push(
        "Everything but the timings is the same on every run of the same world; timings are measured on this machine and vary a little."
            .into(),
    );
    GameReport {
        passed,
        world: world.into(),
        summary,
        checks,
        goals: run.goals,
        win: run.win,
        perf: run.perf,
        players: run.players,
        errors: run.errors,
        suggestions: sug,
        ticks: run.ticks,
        game_time_s: round2(run.ticks as f64 / TICK_HZ as f64),
        saved_test: None,
        fight: run.fight,
        quests: run.quests,
        notes,
        real_ms: round2(run.real_ms),
    }
}

fn summary(world: &str, passed: bool, checks: &[CheckLine], run: &Run, plan: &CheckPlan) -> String {
    let mut s = String::new();
    let goals = &run.goals;
    let reached = goals.iter().filter(|g| g.reached).count();
    if passed {
        s.push_str(&format!("PASS: '{world}' works. "));
    } else {
        s.push_str(&format!("FAIL: '{world}' has problems. "));
    }
    if !goals.is_empty() {
        s.push_str(&format!(
            "{} bot player(s) played it; {reached} of {} goal(s) were reached",
            plan.bots.len(),
            goals.len()
        ));
        let slowest = goals.iter().filter(|g| g.reached).map(|g| g.seconds).fold(0.0, f64::max);
        if reached == goals.len() {
            s.push_str(&format!(" (the longest took {slowest:.1} s of game time). "));
        } else {
            let g = goals.iter().find(|g| !g.reached).expect("one missed");
            match g.stuck_at {
                Some(at) => s.push_str(&format!(
                    "; '{}' was not: the closest a player got was {:.1} m away, stuck at {}. ",
                    g.name,
                    g.closest_m.unwrap_or(0.0),
                    fmt_p(at)
                )),
                None => s.push_str(&format!("; '{}' was not: {}. ", g.name, g.detail)),
            }
        }
    } else if run.win.is_none() && run.fight.is_none() && run.quests.is_none() {
        s.push_str("It has no goal to play towards, so only errors, falls and speed were checked. ");
    }
    if let Some(q) = &run.quests {
        let mut d = q.detail.clone();
        if let Some(c) = d.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        s.push_str(&format!("{d}. "));
    }
    if let Some(f) = &run.fight {
        let mut d = f.detail.clone();
        if let Some(c) = d.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        s.push_str(&format!("{d}. "));
    }
    if let Some(w) = &run.win {
        if w.met {
            s.push_str(&format!("The win showed: {}. ", w.detail));
        } else {
            s.push_str(&format!("The win never showed ({}). ", w.condition.describe()));
        }
    }
    let bad: Vec<&CheckLine> = checks
        .iter()
        .filter(|c| !c.passed && c.name != "beatable" && c.name != "win" && c.name != "goals")
        .collect();
    if bad.is_empty() {
        s.push_str("No script errors, nothing fell out of the world, and the players stayed in sync. ");
    } else {
        for c in bad {
            s.push_str(&format!("{} ({}): {}. ", c.name, c.level, c.detail));
        }
    }
    let t = &run.perf.server_tick;
    s.push_str(&format!(
        "Server ticks took {:.2} ms at p95 of the {:.1} ms budget, measured on this machine.",
        t.p95_ms, t.budget_ms
    ));
    s
}

/// The run as a play test that repeats it: the same inputs, and checks
/// that every trigger goal is entered, the win shows and no errors happen.
pub fn as_play_test(world: &str, plan: &CheckPlan, run_steps: &[StepSpec], report: &GameReport) -> Result<PlayTest, String> {
    if run_steps.len() > crate::play::MAX_SCRIPT_STEPS {
        return Err(format!(
            "the run took {} steps; a play test holds at most {}",
            run_steps.len(),
            crate::play::MAX_SCRIPT_STEPS
        ));
    }
    let mut expect = Vec::new();
    for g in report.goals.iter().filter(|g| g.kind == "trigger") {
        expect.push(Expect::Event {
            event: "trigger_enter".into(),
            trigger: Some(g.name.clone()),
            bot: None,
            by_tick: None,
        });
    }
    if let Some(w) = &plan.win {
        let who = report
            .win
            .as_ref()
            .and_then(|r| r.by.clone())
            .unwrap_or_else(|| plan.bots[0].clone());
        if let Some(h) = &w.hud_contains {
            expect.push(Expect::Hud {
                bot: who.clone(),
                contains: h.clone(),
            });
        }
        if let Some(m) = &w.message_contains {
            expect.push(Expect::Message {
                contains: m.clone(),
                bot: None,
            });
        }
        if let (Some(p), Some(v)) = (&w.prop, &w.equals) {
            expect.push(match &w.entity {
                Some(e) => Expect::Prop {
                    entity: Some(e.clone()),
                    bot: None,
                    prop: p.clone(),
                    equals: v.clone(),
                },
                None => Expect::Prop {
                    entity: None,
                    bot: Some(who.clone()),
                    prop: p.clone(),
                    equals: v.clone(),
                },
            });
        }
    }
    expect.push(Expect::NoErrors);
    let t = PlayTest {
        description: format!("Made by game_check: plays '{world}' to its goals and checks they are reached with no errors."),
        world: world.into(),
        bots: plan.bots.clone(),
        steps: run_steps.to_vec(),
        expect,
        now: None,
    };
    t.validate().map_err(|e| e.message)?;
    Ok(t)
}
