//! Games as training environments: reset, step, observe, reward. A game
//! runs headless as fast as the machine allows (no frame clock), several
//! at once on separate threads, so other AIs (reinforcement learners,
//! search, evolutionary methods) can play Cubiq games millions of ticks
//! deep. `cubiq gym <project>` speaks this over JSON lines on stdin and
//! stdout; the MCP tools gym_info and gym_episode use the same code.
//!
//! The reward comes from a [`RewardSpec`]: points for reaching triggers
//! (once per trigger and bot), for a score prop going up, for the win, a
//! cost for each death (a bot put back after a fall or killed) and per
//! tick. An episode ends at the win (done) or after `max_ticks`
//! (truncated).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, ApiResult, Cancel};

use crate::gamecheck::WinCondition;
use crate::play::{BotState, PlaySession, StartInfo, StepSpec};

/// What earns reward.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RewardSpec {
    /// What winning looks like (default: none; episodes then end only at
    /// max_ticks). Same as game_check's `win`.
    #[serde(default)]
    pub win: Option<WinCondition>,
    /// Reward for the win (default 10).
    #[serde(default = "ten")]
    pub win_reward: f64,
    /// Reward the first time each bot enters each trigger (default 1).
    #[serde(default = "one")]
    pub trigger_reward: f64,
    /// A number prop on the bots' entities whose increase is rewarded
    /// (default "score", which kit/score keeps).
    #[serde(default = "score")]
    pub score_prop: Option<String>,
    /// Reward per unit the score prop goes up (default 1).
    #[serde(default = "one")]
    pub score_reward: f64,
    /// Reward for each death (default -1): a bot put back somewhere else
    /// (a fall caught by a kill zone, a respawn) or falling out.
    #[serde(default = "minus_one")]
    pub death_reward: f64,
    /// Reward every tick (default 0; a small negative value rewards speed).
    #[serde(default)]
    pub tick_reward: f64,
    /// Ticks before the episode is cut off (default 9000 = 5 minutes).
    #[serde(default = "max_ticks")]
    pub max_ticks: u64,
}

fn ten() -> f64 {
    10.0
}
fn one() -> f64 {
    1.0
}
fn minus_one() -> f64 {
    -1.0
}
fn score() -> Option<String> {
    Some("score".into())
}
fn max_ticks() -> u64 {
    9000
}

impl Default for RewardSpec {
    fn default() -> Self {
        Self {
            win: None,
            win_reward: 10.0,
            trigger_reward: 1.0,
            score_prop: score(),
            score_reward: 1.0,
            death_reward: -1.0,
            tick_reward: 0.0,
            max_ticks: 9000,
        }
    }
}

/// A bot, as an observation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ObsBot {
    pub name: String,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub on_ground: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub screen: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, u32>,
    /// The score prop, when the bot has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// Something near the first bot.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ObsThing {
    pub id: u32,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub pos: [f64; 3],
    /// Metres from the first bot.
    pub dist: f64,
}

/// What an agent sees after a step.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Observation {
    pub tick: u64,
    pub bots: Vec<ObsBot>,
    /// The nearest entities to the first bot (at most 24, within 60 m),
    /// nearest first; other bots and debris left out.
    pub near: Vec<ObsThing>,
}

/// The answer to a step.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Transition {
    pub obs: Observation,
    pub reward: f64,
    /// The win happened.
    pub done: bool,
    /// The episode hit max_ticks.
    pub truncated: bool,
    /// What earned reward in this step, in words.
    pub why: Vec<String>,
    pub episode_ticks: u64,
    pub episode_reward: f64,
}

/// One game as an environment.
pub struct Env {
    start: StartInfo,
    dir: PathBuf,
    spec: RewardSpec,
    session: Option<PlaySession>,
    entered: BTreeSet<(String, String)>,
    scores: BTreeMap<String, f64>,
    start_tick: u64,
    total: f64,
    won: bool,
}

const FAR: f64 = 60.0;
const NEAR_MAX: usize = 24;

fn score_of(s: &PlaySession, b: &BotState, prop: &Option<String>) -> Option<f64> {
    let p = prop.as_ref()?;
    s.sim().entities.get(&voxel_sim::EntityId(b.entity))?.props.get(p)?.as_f64()
}

/// Is the win condition met now?
pub(crate) fn win_now(s: &PlaySession, w: &WinCondition, since_tick: u64) -> bool {
    let bots = s.bot_states();
    if let Some(want) = &w.hud_contains {
        let want = want.to_lowercase();
        if bots.iter().any(|b| b.screen_text().to_lowercase().contains(&want)) {
            return true;
        }
    }
    if let Some(want) = &w.message_contains {
        let want = want.to_lowercase();
        if s.messages_since(since_tick).iter().any(|m| m.text.to_lowercase().contains(&want)) {
            return true;
        }
    }
    if let Some(p) = &w.prop {
        let ok = |v: &serde_json::Value| match (&w.at_least, &w.equals) {
            (Some(n), _) => v.as_f64().is_some_and(|x| x >= *n),
            (_, Some(e)) => v == e,
            _ => false,
        };
        let sim = s.sim();
        return match &w.entity {
            Some(n) => sim.entities.values().any(|e| &e.name == n && e.props.get(p).is_some_and(ok)),
            None => bots.iter().any(|b| {
                sim.entities
                    .get(&voxel_sim::EntityId(b.entity))
                    .and_then(|e| e.props.get(p))
                    .is_some_and(ok)
            }),
        };
    }
    false
}

impl Env {
    /// An environment that plays `start` in `dir` (made and removed as
    /// needed). Call [`Env::reset`] before the first step.
    pub fn new(start: StartInfo, dir: PathBuf, spec: RewardSpec) -> ApiResult<Self> {
        if spec.max_ticks == 0 || spec.max_ticks > 30 * 3600 * 4 {
            return Err(ApiError::invalid("reward.max_ticks", "1 to 432000 (4 hours of game time)"));
        }
        if let Some(w) = &spec.win {
            w.validate().map_err(|e| e.with_field("reward.win"))?;
        }
        Ok(Self {
            start,
            dir,
            spec,
            session: None,
            entered: BTreeSet::new(),
            scores: BTreeMap::new(),
            start_tick: 0,
            total: 0.0,
            won: false,
        })
    }

    /// The world and bots of `path`'s project, read from disk.
    pub fn start_from_project(project: &Path, world: Option<&str>, bots: &[String]) -> ApiResult<StartInfo> {
        let project = project
            .canonicalize()
            .map_err(|e| ApiError::invalid("project", format!("{}: {e}", project.display())))?;
        let mut s = voxel_api::Session::new(voxel_api::SessionConfig { projects_root: None });
        s.project_open(&project.to_string_lossy())?;
        if let Some(w) = world {
            s.world_open(w).map_err(|e| e.with_field("world"))?;
        }
        let (name, files) = s.snapshot_files()?;
        Ok(StartInfo {
            world: name,
            files,
            bots: bots.to_vec(),
            project_root: Some(project),
            away: None,
            now: None,
        })
    }

    pub fn spec(&self) -> &RewardSpec {
        &self.spec
    }

    /// A new episode: the game from its start.
    pub fn reset(&mut self) -> ApiResult<Observation> {
        self.session = None; // removes the old game's folder
        let s = PlaySession::start(
            &self.dir,
            &self.start.world,
            self.start.files.clone(),
            &self.start.bots,
            self.start.project_root.as_deref(),
        )?;
        self.start_tick = s.tick();
        self.entered.clear();
        self.scores = s
            .bot_states()
            .iter()
            .map(|b| (b.name.clone(), score_of(&s, b, &self.spec.score_prop).unwrap_or(0.0)))
            .collect();
        self.total = 0.0;
        self.won = false;
        let obs = observe(&s, &self.spec.score_prop);
        self.session = Some(s);
        Ok(obs)
    }

    /// The running game, if reset was called.
    pub fn session(&self) -> Option<&PlaySession> {
        self.session.as_ref()
    }

    /// Run one step (the same as play_step's: ticks, the bots' inputs,
    /// an optional `until`) and score it.
    pub fn step(&mut self, spec: &StepSpec, cancel: &Cancel) -> ApiResult<Transition> {
        let Some(s) = self.session.as_mut() else {
            return Err(ApiError::new(
                voxel_api::ErrorCode::FailedPrecondition,
                "reset the environment first",
            ));
        };
        if self.won || s.tick() - self.start_tick >= self.spec.max_ticks {
            return Err(ApiError::new(voxel_api::ErrorCode::FailedPrecondition, "the episode is over").with_hint("reset for a new one"));
        }
        let mut step = spec.clone();
        step.ticks = step.ticks.min(self.spec.max_ticks - (s.tick() - self.start_tick)).max(1);
        let mut reward = 0.0;
        let mut why = Vec::new();
        let mut prev: BTreeMap<String, DVec3> = s.bot_states().iter().map(|b| (b.name.clone(), DVec3::from_array(b.pos))).collect();
        let mut deaths = 0u32;
        let mut won = false;
        let win = self.spec.win.clone();
        let start_tick = self.start_tick;
        let first_event = s.event_count();
        let r = s.step_observed(&step, cancel, &mut |p, _| {
            for b in p.bot_states() {
                let now = DVec3::from_array(b.pos);
                if let Some(old) = prev.get(&b.name)
                    && (now - *old).length() > 4.0
                {
                    deaths += 1;
                }
                prev.insert(b.name.clone(), now);
            }
            if !won && let Some(w) = &win {
                won = win_now(p, w, start_tick);
            }
            if won {
                // Stop the step at the win.
                return Err(ApiError::new(voxel_api::ErrorCode::Cancelled, WON));
            }
            Ok(())
        });
        match r {
            Ok(_) => {}
            Err(e) if e.message == WON => {}
            Err(e) => return Err(e),
        }
        let s = self.session.as_ref().expect("session");
        for e in s.events_from(first_event) {
            if let voxel_sim::SimEvent::TriggerEnter { trigger_name, .. } = &e.event
                && self.entered.insert((trigger_name.clone(), e.who.clone()))
                && self.spec.trigger_reward != 0.0
            {
                reward += self.spec.trigger_reward;
                why.push(format!("{} entered {trigger_name}", e.who));
            }
        }
        for b in s.bot_states() {
            if let Some(v) = score_of(s, &b, &self.spec.score_prop) {
                let old = self.scores.insert(b.name.clone(), v).unwrap_or(0.0);
                if v > old && self.spec.score_reward != 0.0 {
                    reward += (v - old) * self.spec.score_reward;
                    why.push(format!("{} scored {}", b.name, v - old));
                }
            }
        }
        if deaths > 0 && self.spec.death_reward != 0.0 {
            reward += deaths as f64 * self.spec.death_reward;
            why.push(format!("{deaths} death(s)"));
        }
        let ticks = s.tick() - self.start_tick;
        let ran = s.history().last().map_or(0, |h| h.ticks);
        reward += self.spec.tick_reward * ran as f64;
        if won {
            self.won = true;
            reward += self.spec.win_reward;
            why.push("won".into());
        }
        self.total += reward;
        Ok(Transition {
            obs: observe(s, &self.spec.score_prop),
            reward,
            done: won,
            truncated: !won && ticks >= self.spec.max_ticks,
            why,
            episode_ticks: ticks,
            episode_reward: self.total,
        })
    }
}

const WON: &str = "\u{0}gym: won";

/// The observation of a running game.
pub fn observe(s: &PlaySession, score_prop: &Option<String>) -> Observation {
    let states = s.bot_states();
    let bots: Vec<ObsBot> = states
        .iter()
        .map(|b| ObsBot {
            name: b.name.clone(),
            pos: b.pos.map(round2),
            vel: b.vel.map(round2),
            on_ground: b.on_ground,
            hud: b.hud.clone(),
            screen: b.screen_values.clone(),
            items: b.items.clone(),
            score: score_of(s, b, score_prop),
        })
        .collect();
    let me = states.first().map(|b| DVec3::from_array(b.pos)).unwrap_or_default();
    let bot_ids: BTreeSet<u32> = states.iter().map(|b| b.entity).collect();
    let mut near: Vec<ObsThing> = s
        .sim()
        .entities
        .values()
        .filter(|e| !bot_ids.contains(&e.id.0) && e.kind != "debris" && e.kind != "rules")
        .filter_map(|e| {
            let d = (DVec3::from_array(e.pos) - me).length();
            (d <= FAR).then(|| ObsThing {
                id: e.id.0,
                kind: e.kind.clone(),
                name: e.name.clone(),
                pos: e.pos.map(round2),
                dist: round2(d),
            })
        })
        .collect();
    near.sort_by(|a, b| a.dist.total_cmp(&b.dist).then(a.id.cmp(&b.id)));
    near.truncate(NEAR_MAX);
    Observation {
        tick: s.tick(),
        bots,
        near,
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The JSON-lines protocol, for `gym_info` and `cubiq gym --help`.
pub const PROTOCOL: &str = r#"cubiq gym <project>: one JSON object per line in, one per line out.
  {"cmd": "make", "env": "a", "world": "main", "bots": ["p1"], "reward": {...}}  -> {"ok": true, "obs": {...}}
  {"cmd": "reset", "env": "a"}                                                    -> {"ok": true, "obs": {...}}
  {"cmd": "step", "env": "a", "ticks": 10, "inputs": [{"bot": "p1", "move": [1, 0], "jump": true}]}
      -> {"ok": true, "obs", "reward", "done", "truncated", "why", "episode_ticks", "episode_reward"}
  {"cmd": "step_all", "steps": {"a": {"ticks": 10, "inputs": [...]}, "b": {...}}}  -> {"ok": true, "results": {"a": {...}, "b": {...}}}
      (every environment named steps at the same time, one thread each)
  {"cmd": "close", "env": "a"}, {"cmd": "list"}, {"cmd": "info"}, {"cmd": "quit"}
Errors: {"ok": false, "error": "...", "hint": "..."}. Inputs are play_step's (move [x, z], toward [x, y, z], yaw, pitch, jump, run,
action, act, aim, chat, choose). Observation: tick; bots (pos, vel, on_ground, hud, screen values, items, score); near: the
24 nearest entities to the first bot within 60 m (id, kind, name, pos, dist). Reward (all optional): win (game_check's win
condition) and win_reward 10, trigger_reward 1 (first entry per trigger and bot), score_prop "score" and score_reward 1
per unit, death_reward -1, tick_reward 0, max_ticks 9000. Games run as fast as the machine allows."#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reward_defaults_from_empty_json() {
        let r: RewardSpec = serde_json::from_str("{}").unwrap();
        assert_eq!(r.win_reward, 10.0);
        assert_eq!(r.score_prop.as_deref(), Some("score"));
        assert_eq!(r.max_ticks, 9000);
        assert!(serde_json::from_str::<RewardSpec>(r#"{"nope": 1}"#).is_err());
    }
}
