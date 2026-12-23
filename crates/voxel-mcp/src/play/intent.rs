//! Playing by intent, with a memory.
//!
//! An AI player that steers a bot tick by tick spends most of its calls on
//! walking. Here it says what it wants ("pick up B", "talk to the guard",
//! "attack C", "explore") and the bot does it for up to a time budget: it
//! finds paths, gets in reach, aims, presses the right key, and stops when
//! the job is done, cannot be done, or something needs the player (it is
//! hurt, someone talks to it, a cutscene starts). The answer says how it
//! went and what the bot perceives now.
//!
//! The bot's player also keeps a memory for the whole game ([`Mind`]):
//! every thing it has seen with where and when it last saw it (also once
//! it is out of the list, or gone), the ground it has walked (which
//! `explore` uses to head somewhere new), its own notes, and how its last
//! intents went. Observations show the remembered things and the notes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::{ApiError, ApiResult, Cancel};
use voxel_sim::{ActionKind, EntityId, TICK_HZ};

use super::observe::{
    Observation, ObserveOptions, REACH_M, Target, TurnSpec, bearing, clock, compass, fmt_p, middle_height, p1, r1, what, yaw_bearing,
};
use super::{BotInput, PlaySession, Until};

/// Side of a cell of walked ground, metres.
pub const CELL_M: f64 = 8.0;
/// Most notes a player keeps, and their sizes.
pub const MAX_NOTES: usize = 50;
const MAX_NOTE_KEY: usize = 64;
const MAX_NOTE_TEXT: usize = 500;
/// Intents kept in the history.
const HISTORY: usize = 20;
/// Most ticks one intent may run (5 minutes of game time).
pub const MAX_INTENT_TICKS: u64 = 9000;

// ------------------------------------------------------------------ memory

/// A thing the player saw.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Seen {
    pub id: u32,
    /// Kind and name, as observations write it.
    pub what: String,
    /// Where it was when last seen.
    pub pos: [f64; 3],
    /// Tick it was last seen (in view, not hidden by a wall).
    pub tick: u64,
    /// It no longer exists (picked up, beaten, removed).
    pub gone: bool,
}

/// What a bot's player remembers for the whole game.
#[derive(Clone, Debug, Default)]
pub struct Mind {
    pub(crate) seen: BTreeMap<u32, Seen>,
    pub(crate) visited: BTreeSet<(i32, i32)>,
    pub(crate) notes: BTreeMap<String, String>,
    pub(crate) history: VecDeque<String>,
}

fn cell_of(p: DVec3) -> (i32, i32) {
    ((p.x / CELL_M).floor() as i32, (p.z / CELL_M).floor() as i32)
}

impl PlaySession {
    fn mind(&mut self, bot: &str) -> &mut Mind {
        self.minds.entry(bot.to_string()).or_default()
    }

    /// Mark the ground under `bot` as walked.
    pub(crate) fn mark_visited(&mut self, bot: &str) {
        let Ok(b) = self.bot_index(bot, "bot") else { return };
        let p = DVec3::from_array(self.bot_states()[b].pos);
        self.mind(bot).visited.insert(cell_of(p));
    }

    /// Keep what an observation showed: things in view with where they
    /// are, and things that are gone.
    pub(crate) fn remember(&mut self, bot: &str, obs: &Observation) {
        let tick = obs.tick;
        let alive: BTreeSet<u32> = self.core.sim.entities.keys().map(|k| k.0).collect();
        let m = self.mind(bot);
        for t in obs.things.iter().filter(|t| t.seen) {
            // A thing that came back where a gone one was (a coin that
            // respawned) takes its place instead of being a second one.
            let w = what(&t.kind, &t.name);
            let p = DVec3::from_array(t.pos);
            m.seen
                .retain(|id, s| *id == t.id || !(s.gone && s.what == w && (DVec3::from_array(s.pos) - p).length() < 0.75));
            m.seen.insert(
                t.id,
                Seen {
                    id: t.id,
                    what: what(&t.kind, &t.name),
                    pos: t.pos,
                    tick,
                    gone: false,
                },
            );
        }
        for s in m.seen.values_mut() {
            if !alive.contains(&s.id) {
                s.gone = true;
            }
        }
        let p = DVec3::from_array(obs.me.pos);
        m.visited.insert(cell_of(p));
    }

    /// Up to `n` lines on remembered things not in this observation's
    /// list, nearest first.
    pub(crate) fn recall_lines(&self, bot: &str, feet: DVec3, facing: f64, obs: &Observation, n: usize) -> Vec<String> {
        let Some(m) = self.minds.get(bot) else { return Vec::new() };
        let listed: BTreeSet<u32> = obs.things.iter().map(|t| t.id).collect();
        let mut v: Vec<(f64, String)> = m
            .seen
            .values()
            .filter(|s| !listed.contains(&s.id) && !s.gone)
            .map(|s| {
                let p = DVec3::from_array(s.pos);
                let d = p - feet;
                let dist = glam::DVec2::new(d.x, d.z).length();
                let ago = (obs.tick.saturating_sub(s.tick)) as f64 / TICK_HZ as f64;
                (
                    dist,
                    format!(
                        "{} #{} last seen {:.0} s ago at {}, {} m at {} o'clock ({})",
                        s.what,
                        s.id,
                        ago,
                        fmt_p(s.pos),
                        r1(dist),
                        clock(bearing(d), facing),
                        compass(bearing(d))
                    ),
                )
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().take(n).map(|x| x.1).collect()
    }

    /// Write, change or delete (`None`) a note.
    pub fn note(&mut self, bot: &str, key: &str, text: Option<&str>) -> ApiResult<()> {
        self.bot_index(bot, "bot")?;
        let key = key.trim();
        if key.is_empty() || key.chars().count() > MAX_NOTE_KEY {
            return Err(ApiError::invalid("note", format!("note names are 1 to {MAX_NOTE_KEY} characters")));
        }
        let m = self.mind(bot);
        match text {
            None => {
                m.notes.remove(key);
            }
            Some(t) => {
                if t.chars().count() > MAX_NOTE_TEXT {
                    return Err(ApiError::invalid("note", format!("a note is at most {MAX_NOTE_TEXT} characters")));
                }
                if !m.notes.contains_key(key) && m.notes.len() >= MAX_NOTES {
                    return Err(ApiError::invalid(
                        "note",
                        format!("at most {MAX_NOTES} notes; delete one with null"),
                    ));
                }
                m.notes.insert(key.to_string(), t.to_string());
            }
        }
        Ok(())
    }

    /// Everything `bot`'s player remembers.
    pub fn memory(&self, bot: &str) -> ApiResult<MemoryView> {
        let b = self.bot_index(bot, "bot")?;
        let st = &self.bot_states()[b];
        let feet = DVec3::from_array(st.pos);
        let (yaw, _) = self.bots[b].client.look();
        let facing = yaw_bearing(yaw);
        let empty = Mind::default();
        let m = self.minds.get(bot).unwrap_or(&empty);
        let tick = self.tick();
        let mut things: Vec<RememberedThing> = m
            .seen
            .values()
            .map(|s| {
                let d = DVec3::from_array(s.pos) - feet;
                RememberedThing {
                    id: s.id,
                    what: s.what.clone(),
                    pos: s.pos,
                    seconds_ago: r1(tick.saturating_sub(s.tick) as f64 / TICK_HZ as f64),
                    distance: r1(glam::DVec2::new(d.x, d.z).length()),
                    clock: clock(bearing(d), facing),
                    compass: compass(bearing(d)),
                    gone: s.gone,
                }
            })
            .collect();
        things.sort_by(|a, b| a.gone.cmp(&b.gone).then(a.distance.total_cmp(&b.distance)));
        let explored = Explored {
            cells: m.visited.len(),
            cell_m: CELL_M,
            area_m2: r1(m.visited.len() as f64 * CELL_M * CELL_M),
            unexplored_nearby: unexplored_dirs(&m.visited, feet),
        };
        let mut lines = Vec::new();
        lines.push(format!(
            "{bot} remembers {} things ({} gone), walked {} m2 in {} cells of {} m",
            things.len(),
            things.iter().filter(|t| t.gone).count(),
            explored.area_m2,
            explored.cells,
            CELL_M
        ));
        if !explored.unexplored_nearby.is_empty() {
            lines.push(format!("not walked yet nearby: {}", explored.unexplored_nearby.join(", ")));
        }
        for t in things.iter().take(30) {
            let mut l = format!(
                "#{} {} at {} {} m {} ({} o'clock), seen {} s ago",
                t.id,
                t.what,
                fmt_p(t.pos),
                t.distance,
                t.compass,
                t.clock,
                t.seconds_ago
            );
            if t.gone {
                l.push_str(", GONE");
            }
            lines.push(l);
        }
        for (k, v) in &m.notes {
            lines.push(format!("note {k}: {v}"));
        }
        for h in &m.history {
            lines.push(format!("did: {h}"));
        }
        Ok(MemoryView {
            bot: bot.to_string(),
            tick,
            lines,
            things,
            explored,
            notes: m.notes.clone(),
            history: m.history.iter().cloned().collect(),
        })
    }
}

/// Compass directions (of 8) whose neighbouring cell has not been walked.
fn unexplored_dirs(visited: &BTreeSet<(i32, i32)>, feet: DVec3) -> Vec<String> {
    let (cx, cz) = cell_of(feet);
    let dirs = [
        ("N", 0, -1),
        ("NE", 1, -1),
        ("E", 1, 0),
        ("SE", 1, 1),
        ("S", 0, 1),
        ("SW", -1, 1),
        ("W", -1, 0),
        ("NW", -1, -1),
    ];
    dirs.iter()
        .filter(|(_, dx, dz)| !visited.contains(&(cx + dx, cz + dz)))
        .map(|(n, ..)| n.to_string())
        .collect()
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RememberedThing {
    pub id: u32,
    pub what: String,
    pub pos: [f64; 3],
    pub seconds_ago: f64,
    /// Flat metres from the bot now to where it was seen.
    pub distance: f64,
    pub clock: u8,
    pub compass: String,
    pub gone: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Explored {
    /// Cells of ground walked.
    pub cells: usize,
    pub cell_m: f64,
    pub area_m2: f64,
    /// Directions from here where ground close by has not been walked.
    pub unexplored_nearby: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MemoryView {
    pub bot: String,
    pub tick: u64,
    /// All of it in a few lines.
    pub lines: Vec<String>,
    pub things: Vec<RememberedThing>,
    pub explored: Explored,
    pub notes: BTreeMap<String, String>,
    /// How the last intents went, oldest first.
    pub history: Vec<String>,
}

// ----------------------------------------------------------------- intents

/// What the player wants its bot to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Intent {
    /// Walk to a thing or a point by a path.
    GoTo { target: Target },
    /// Walk to a thing and take it (walk into it, press interact) until
    /// it is gone or the items change.
    PickUp { target: Target },
    /// Walk up to someone and press interact until a conversation opens.
    TalkTo { target: Target },
    /// Walk up to a thing and press interact once (a lever, a door, a chest).
    Use { target: Target },
    /// Get in reach (or stay put with `ranged`) and attack with `act`
    /// (default primary) until it is beaten or gone.
    Attack {
        target: Target,
        #[serde(default)]
        ranged: bool,
        #[serde(default)]
        act: Option<ActionKind>,
    },
    /// Run away from a thing until `distance` metres (default 12) away.
    Flee {
        from: Target,
        #[serde(default)]
        distance: Option<f64>,
    },
    /// Stay within `distance` metres (default 3) of a thing while the
    /// budget lasts.
    Follow {
        target: Target,
        #[serde(default)]
        distance: Option<f64>,
    },
    /// Walk to ground not walked yet (towards `toward`, a compass
    /// direction, if given), and look around there.
    Explore {
        #[serde(default)]
        toward: Option<String>,
    },
    /// Do nothing until `until` happens or the budget ends.
    Wait {
        #[serde(default)]
        until: Option<Until>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntentSpec {
    /// The bot this player controls.
    pub bot: String,
    /// What to do: {"do": "pick_up", "target": "B"}, {"do": "talk_to",
    /// "target": "guard"}, {"do": "attack", "target": "C"}, {"do":
    /// "explore"}, {"do": "go_to", "target": [10, 0, 4]}, {"do": "flee",
    /// "from": "C"}, {"do": "follow", "target": "ana"}, {"do": "use",
    /// "target": "lever"}, {"do": "wait", "until": {...}}.
    pub intent: Intent,
    /// Most game seconds to spend (default 20, at most 300).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Run instead of walk (default true).
    #[serde(default)]
    pub run: Option<bool>,
    /// Stop when the bot is hurt (default true; attack ignores it).
    #[serde(default)]
    pub stop_if_hurt: Option<bool>,
    #[serde(flatten)]
    pub look: ObserveOptions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It did what was asked.
    Done,
    /// It cannot be done (no way there, the thing is gone, nothing
    /// happened); `why` says what was tried.
    Failed,
    /// Something needs the player: it got hurt, a conversation or a
    /// cutscene started, the game ended a turn.
    Interrupted,
    /// The time budget ran out first; call again to go on.
    OutOfTime,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct IntentReport {
    pub outcome: Outcome,
    /// What happened, in words.
    pub why: String,
    /// Game seconds it took.
    pub seconds: f64,
    pub observation: Observation,
}

/// What the intent needs checked between legs.
struct Watch {
    health: Option<f64>,
    dialogue: bool,
    cutscene: bool,
    items: BTreeMap<String, u32>,
}

impl PlaySession {
    fn health_of(&self, b: usize) -> Option<f64> {
        self.bot_states()[b].screen_values.get("health").and_then(|v| v.as_f64())
    }

    fn watch(&self, b: usize) -> Watch {
        let st = &self.bot_states()[b];
        Watch {
            health: st.screen_values.get("health").and_then(|v| v.as_f64()),
            dialogue: st.dialogue.is_some(),
            cutscene: st.watching.is_some(),
            items: st.items.clone(),
        }
    }

    fn entity_alive(&self, id: u32) -> bool {
        self.core.sim.entities.contains_key(&EntityId(id))
    }

    fn entity_hp(&self, id: u32) -> Option<f64> {
        self.core.sim.entities.get(&EntityId(id))?.props.get("hp")?.as_f64()
    }

    /// Distance from the bot's eyes to the middle of entity `id`.
    fn reach_to(&self, b: usize, id: u32) -> Option<f64> {
        let e = self.core.sim.entities.get(&EntityId(id))?;
        Some((e.pos() + DVec3::Y * middle_height(e) - self.eye_of(b)).length())
    }

    /// One short leg of a turn, without looking.
    fn leg(
        &mut self,
        spec: &IntentSpec,
        ticks: u64,
        go_to: Option<Target>,
        act_on: Option<Target>,
        input: BotInput,
        cancel: &Cancel,
    ) -> ApiResult<(u64, Option<String>)> {
        let t = TurnSpec {
            bot: spec.bot.clone(),
            ticks,
            input: Some(input),
            go_to,
            act_on,
            others: Vec::new(),
            until: None,
            look: ObserveOptions::default(),
        };
        let r = self.act(&t, cancel)?;
        Ok((r.ticks_run, r.stopped_because))
    }

    /// Carry out an intent for up to its budget, then observe.
    pub fn intent(&mut self, spec: &IntentSpec, cancel: &Cancel) -> ApiResult<IntentReport> {
        spec.look.validate()?;
        let b = self.bot_index(&spec.bot, "bot")?;
        let secs = spec.seconds.unwrap_or(20.0);
        if !(secs.is_finite() && secs > 0.0 && secs <= MAX_INTENT_TICKS as f64 / TICK_HZ as f64) {
            return Err(ApiError::invalid("seconds", "more than 0, at most 300"));
        }
        let budget = ((secs * TICK_HZ as f64).round() as u64).max(1);
        let run = spec.run.unwrap_or(true);
        let stop_if_hurt = spec.stop_if_hurt.unwrap_or(true) && !matches!(spec.intent, Intent::Attack { .. });
        let start_tick = self.tick();
        let mut ran: u64 = 0;
        let base = BotInput {
            bot: spec.bot.clone(),
            run,
            ..Default::default()
        };

        // The thing the intent is about, if any, as an entity id.
        let target_of =
            |s: &Self, t: &Target, field: &str| -> ApiResult<(DVec3, Option<u32>)> { s.resolve_target(&spec.bot, t, false, field) };
        let w0 = self.watch(b);
        let (outcome, why) = 'run: {
            let interrupt = |s: &Self, w0: &Watch| -> Option<String> {
                let w = s.watch(b);
                if stop_if_hurt
                    && let (Some(a), Some(n)) = (w0.health, w.health)
                    && n < a
                {
                    return Some(format!("hurt: health {a} -> {n}"));
                }
                if w.cutscene && !w0.cutscene {
                    return Some("a cutscene started".into());
                }
                None
            };
            match &spec.intent {
                Intent::GoTo { target } => {
                    let (_, id) = target_of(self, target, "intent.target")?;
                    let mut best = f64::MAX;
                    let mut stuck = 0;
                    while ran < budget {
                        if let Some(id) = id
                            && !self.entity_alive(id)
                        {
                            break 'run (Outcome::Failed, "the target is gone".into());
                        }
                        let (goal, _) = target_of(self, target, "intent.target")?;
                        let (n, why) = self.leg(spec, (budget - ran).min(60), Some(target.clone()), None, base.clone(), cancel)?;
                        ran += n;
                        if why.as_deref() == Some("arrived") {
                            break 'run (Outcome::Done, format!("arrived at {}", fmt_p(p1(goal))));
                        }
                        if let Some(w) = interrupt(self, &w0) {
                            break 'run (Outcome::Interrupted, w);
                        }
                        if let Some(w) = why {
                            break 'run (Outcome::Interrupted, w);
                        }
                        let d = (DVec3::from_array(self.bot_states()[b].pos) - goal).length();
                        if d < best - 0.3 {
                            best = d;
                            stuck = 0;
                        } else {
                            stuck += 1;
                            if stuck >= 4 {
                                break 'run (Outcome::Failed, format!("stuck {} m from it: no way found", r1(d)));
                            }
                        }
                    }
                    (Outcome::OutOfTime, "still on the way".into())
                }
                Intent::PickUp { target } | Intent::TalkTo { target } | Intent::Use { target } => {
                    let kind = match &spec.intent {
                        Intent::PickUp { .. } => 0,
                        Intent::TalkTo { .. } => 1,
                        _ => 2,
                    };
                    let (_, id) = target_of(self, target, "intent.target")?;
                    let Some(id) = id else {
                        break 'run (Outcome::Failed, "give a thing (a letter, name or #id), not a point".into());
                    };
                    let by_id = Target::Thing(format!("#{id}"));
                    let mut tries = 0;
                    let mut stuck = 0;
                    let mut best = f64::MAX;
                    while ran < budget {
                        if !self.entity_alive(id) {
                            break 'run if kind == 0 {
                                (Outcome::Done, "picked it up (it is gone)".into())
                            } else {
                                (Outcome::Failed, "it is gone".into())
                            };
                        }
                        let w = self.watch(b);
                        if kind == 0 && w.items != w0.items {
                            break 'run (Outcome::Done, "items changed".into());
                        }
                        if kind == 1 && w.dialogue {
                            break 'run (Outcome::Done, "talking".into());
                        }
                        if kind != 1 && w.dialogue && !w0.dialogue {
                            break 'run (Outcome::Interrupted, "someone is talking to you".into());
                        }
                        if let Some(why) = interrupt(self, &w0) {
                            break 'run (Outcome::Interrupted, why);
                        }
                        let d = self.reach_to(b, id).unwrap_or(f64::MAX);
                        if d <= REACH_M {
                            if kind == 2 && tries >= 1 {
                                break 'run (Outcome::Done, "used it".into());
                            }
                            if tries >= 4 {
                                break 'run (
                                    Outcome::Failed,
                                    match kind {
                                        0 => "in reach, walked into it and pressed interact, but it was not taken",
                                        _ => "in reach and pressed interact, but no conversation opened",
                                    }
                                    .into(),
                                );
                            }
                            tries += 1;
                            // Step into it (pick-ups trigger on touch) and press interact.
                            let mut i = base.clone();
                            i.act = Some(ActionKind::Interact);
                            let go = (kind == 0).then(|| by_id.clone());
                            let (n, _) = self.leg(spec, (budget - ran).min(10), go, Some(by_id.clone()), i, cancel)?;
                            ran += n;
                            if n == 0 {
                                break;
                            }
                        } else {
                            let (n, why) = self.leg(spec, (budget - ran).min(45), Some(by_id.clone()), None, base.clone(), cancel)?;
                            ran += n;
                            if let Some(w) = why
                                && w != "arrived"
                            {
                                break 'run (Outcome::Interrupted, w);
                            }
                            if d < best - 0.3 {
                                best = d;
                                stuck = 0;
                            } else {
                                stuck += 1;
                                if stuck >= 4 {
                                    break 'run (Outcome::Failed, format!("cannot get in reach: stuck {} m away", r1(d)));
                                }
                            }
                        }
                    }
                    (Outcome::OutOfTime, "not done yet".into())
                }
                Intent::Attack { target, ranged, act } => {
                    let (_, id) = target_of(self, target, "intent.target")?;
                    let Some(id) = id else {
                        break 'run (Outcome::Failed, "give a thing (a letter, name or #id), not a point".into());
                    };
                    let by_id = Target::Thing(format!("#{id}"));
                    let act = act.unwrap_or(ActionKind::Primary);
                    let hp0 = self.entity_hp(id);
                    let me0 = self.health_of(b);
                    let mut swings = 0;
                    while ran < budget {
                        if !self.entity_alive(id) {
                            break 'run (Outcome::Done, format!("beaten after {swings} attacks (it is gone)"));
                        }
                        if self.entity_hp(id).is_some_and(|h| h <= 0.0) {
                            break 'run (Outcome::Done, format!("beaten after {swings} attacks"));
                        }
                        if let (Some(a), Some(n)) = (me0, self.health_of(b))
                            && n <= 0.0
                            && a > 0.0
                        {
                            break 'run (Outcome::Failed, "you were beaten".into());
                        }
                        let d = self.reach_to(b, id).unwrap_or(f64::MAX);
                        let mut i = base.clone();
                        if *ranged || d <= REACH_M {
                            i.act = Some(act);
                            let (n, _) = self.leg(spec, (budget - ran).min(8), None, Some(by_id.clone()), i, cancel)?;
                            ran += n;
                            swings += 1;
                            if n == 0 {
                                break;
                            }
                        } else {
                            let (n, why) = self.leg(spec, (budget - ran).min(20), Some(by_id.clone()), None, i, cancel)?;
                            ran += n;
                            if let Some(w) = why
                                && w != "arrived"
                            {
                                break 'run (Outcome::Interrupted, w);
                            }
                        }
                    }
                    let hp = match (hp0, self.entity_hp(id)) {
                        (Some(a), Some(n)) => format!("; its hp {a} -> {n}"),
                        _ => String::new(),
                    };
                    (Outcome::OutOfTime, format!("still fighting after {swings} attacks{hp}"))
                }
                Intent::Flee { from, distance } => {
                    let want = distance.unwrap_or(12.0).clamp(1.0, 200.0);
                    while ran < budget {
                        let (p, _) = target_of(self, from, "intent.from")?;
                        let me = DVec3::from_array(self.bot_states()[b].pos);
                        let d = me - p;
                        let flat = glam::DVec2::new(d.x, d.z);
                        if flat.length() >= want {
                            break 'run (Outcome::Done, format!("{} m away", r1(flat.length())));
                        }
                        let dir = flat.try_normalize().unwrap_or(glam::DVec2::X);
                        // Head for a point farther out, by a path so walls do not trap it.
                        let goal = me + DVec3::new(dir.x, 0.0, dir.y) * (want - flat.length() + 2.0);
                        let (n, _) = self.leg(
                            spec,
                            (budget - ran).min(30),
                            Some(Target::Point(goal.to_array())),
                            None,
                            base.clone(),
                            cancel,
                        )?;
                        ran += n;
                        if n == 0 {
                            break;
                        }
                    }
                    (Outcome::OutOfTime, "still too close".into())
                }
                Intent::Follow { target, distance } => {
                    let keep = distance.unwrap_or(3.0).clamp(1.0, 50.0);
                    let (_, id) = target_of(self, target, "intent.target")?;
                    while ran < budget {
                        if let Some(id) = id
                            && !self.entity_alive(id)
                        {
                            break 'run (Outcome::Failed, "the one you followed is gone".into());
                        }
                        if let Some(w) = interrupt(self, &w0) {
                            break 'run (Outcome::Interrupted, w);
                        }
                        let (p, _) = target_of(self, target, "intent.target")?;
                        let me = DVec3::from_array(self.bot_states()[b].pos);
                        let far = glam::DVec2::new(p.x - me.x, p.z - me.z).length() > keep;
                        let go = far.then(|| target.clone());
                        let (n, _) = self.leg(spec, (budget - ran).min(15), go, None, base.clone(), cancel)?;
                        ran += n;
                        if n == 0 {
                            break;
                        }
                    }
                    (Outcome::Done, format!("followed for {:.0} s", ran as f64 / TICK_HZ as f64))
                }
                Intent::Explore { toward } => {
                    let me = DVec3::from_array(self.bot_states()[b].pos);
                    let visited = self.minds.get(&spec.bot).map(|m| m.visited.clone()).unwrap_or_default();
                    let Some(goal) = self.explore_goal(me, &visited, toward.as_deref())? else {
                        break 'run (
                            Outcome::Failed,
                            "no ground nearby that has not been walked and has a path to it".into(),
                        );
                    };
                    let mut stuck = 0;
                    let mut best = f64::MAX;
                    while ran < budget {
                        let (n, why) = self.leg(
                            spec,
                            (budget - ran).min(60),
                            Some(Target::Point(goal.to_array())),
                            None,
                            base.clone(),
                            cancel,
                        )?;
                        ran += n;
                        if why.as_deref() == Some("arrived") || n == 0 {
                            break;
                        }
                        if let Some(w) = interrupt(self, &w0) {
                            break 'run (Outcome::Interrupted, w);
                        }
                        if let Some(w) = why {
                            break 'run (Outcome::Interrupted, w);
                        }
                        let d = (DVec3::from_array(self.bot_states()[b].pos) - goal).length();
                        if d < best - 0.3 {
                            best = d;
                            stuck = 0;
                        } else {
                            stuck += 1;
                            if stuck >= 4 {
                                break;
                            }
                        }
                    }
                    let here = DVec3::from_array(self.bot_states()[b].pos);
                    let dir = compass(bearing(here - me));
                    (
                        Outcome::Done,
                        format!("explored {} m {dir} to {}", r1((here - me).length()), fmt_p(p1(here))),
                    )
                }
                Intent::Wait { until } => {
                    let t = TurnSpec {
                        bot: spec.bot.clone(),
                        ticks: budget,
                        input: None,
                        go_to: None,
                        act_on: None,
                        others: Vec::new(),
                        until: until.clone(),
                        look: ObserveOptions::default(),
                    };
                    let r = self.act(&t, cancel)?;
                    ran += r.ticks_run;
                    match r.stopped_because {
                        Some(w) => (Outcome::Done, w),
                        None if until.is_some() => (Outcome::OutOfTime, "it did not happen".into()),
                        None => (Outcome::Done, format!("waited {:.0} s", ran as f64 / TICK_HZ as f64)),
                    }
                }
            }
        };
        let seen_before = self.minds.get(&spec.bot).map(|m| m.seen.len()).unwrap_or(0);
        let mut obs = self.observe(&spec.bot, &spec.look)?;
        let seen_after = self.minds.get(&spec.bot).map(|m| m.seen.len()).unwrap_or(0);
        let mut why = why;
        if matches!(spec.intent, Intent::Explore { .. }) {
            let _ = write!(why, "; {} new things seen", seen_after.saturating_sub(seen_before));
        }
        let seconds = r1(self.tick().saturating_sub(start_tick) as f64 / TICK_HZ as f64);
        obs.stopped_because = Some(format!("{}: {why}", outcome_word(outcome)));
        let line = format!("{} -> {} ({why}, {seconds} s)", describe(&spec.intent), outcome_word(outcome));
        let m = self.mind(&spec.bot);
        if m.history.len() >= HISTORY {
            m.history.pop_front();
        }
        m.history.push_back(line);
        Ok(IntentReport {
            outcome,
            why,
            seconds,
            observation: obs,
        })
    }

    /// A point on ground not walked yet, with a path to it: the nearest
    /// such cell centre 1 to 3 cells away (in direction `toward` first).
    fn explore_goal(&mut self, me: DVec3, visited: &BTreeSet<(i32, i32)>, toward: Option<&str>) -> ApiResult<Option<DVec3>> {
        let dirs = [
            ("N", 0, -1),
            ("NE", 1, -1),
            ("E", 1, 0),
            ("SE", 1, 1),
            ("S", 0, 1),
            ("SW", -1, 1),
            ("W", -1, 0),
            ("NW", -1, -1),
        ];
        if let Some(t) = toward
            && !dirs.iter().any(|d| d.0.eq_ignore_ascii_case(t))
        {
            return Err(ApiError::invalid(
                "intent.toward",
                "a compass direction: N, NE, E, SE, S, SW, W or NW",
            ));
        }
        let (cx, cz) = cell_of(me);
        let mut tried = 0;
        for ring in 1..=3 {
            let mut order: Vec<&(&str, i32, i32)> = dirs.iter().collect();
            if let Some(t) = toward {
                order.retain(|d| d.0.eq_ignore_ascii_case(t));
            }
            for (_, dx, dz) in order {
                let c = (cx + dx * ring, cz + dz * ring);
                if visited.contains(&c) {
                    continue;
                }
                let x = (c.0 as f64 + 0.5) * CELL_M;
                let z = (c.1 as f64 + 0.5) * CELL_M;
                let goal = DVec3::new(x, me.y, z);
                tried += 1;
                if tried > 12 {
                    return Ok(None);
                }
                if let Ok(p) = self.nav_path(me, goal, 20_000)
                    && let Some(end) = p.points.last()
                {
                    let e = DVec3::from_array(end.pos);
                    // Ends in that cell (or near enough to count).
                    if cell_of(e) == c || (glam::DVec2::new(e.x - x, e.z - z).length() < CELL_M * 0.75) {
                        return Ok(Some(e));
                    }
                }
            }
        }
        Ok(None)
    }
}

fn outcome_word(o: Outcome) -> &'static str {
    match o {
        Outcome::Done => "done",
        Outcome::Failed => "failed",
        Outcome::Interrupted => "interrupted",
        Outcome::OutOfTime => "out of time",
    }
}

fn target_text(t: &Target) -> String {
    match t {
        Target::Point(p) => fmt_p(*p),
        Target::Thing(s) => s.clone(),
    }
}

fn describe(i: &Intent) -> String {
    match i {
        Intent::GoTo { target } => format!("go to {}", target_text(target)),
        Intent::PickUp { target } => format!("pick up {}", target_text(target)),
        Intent::TalkTo { target } => format!("talk to {}", target_text(target)),
        Intent::Use { target } => format!("use {}", target_text(target)),
        Intent::Attack { target, .. } => format!("attack {}", target_text(target)),
        Intent::Flee { from, .. } => format!("flee from {}", target_text(from)),
        Intent::Follow { target, .. } => format!("follow {}", target_text(target)),
        Intent::Explore { toward } => match toward {
            Some(t) => format!("explore {t}"),
            None => "explore".into(),
        },
        Intent::Wait { .. } => "wait".into(),
    }
}
