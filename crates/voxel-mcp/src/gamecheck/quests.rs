//! Quests: one bot plays through the project's quests the way a player
//! would. It talks to the characters that hand quests out (walks up,
//! presses interact, picks the answers that start a quest or finish a
//! step), then does each step: picks up the items, beats the enemies
//! (taking a weapon that lies in the level first), walks to the places,
//! and goes back to talk. So role-playing games can be checked too.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use schemars::JsonSchema;
use serde::Serialize;
use voxel_api::session::quests::{self as quest_keys, Goal as StepGoal, Quest};
use voxel_api::{ApiResult, Cancel};
use voxel_sim::ActionKind;
use voxel_sim::nav::Waypoint;

use super::{CHECK_EVERY, CHUNK, CheckPlan, MIN_PROGRESS, Watch, flat, nav_nodes, r3, round2};
use crate::play::{BotInput, BotState, PlaySession};

/// Ticks between attacks, presses of interact and answers.
const PRESS_EVERY: u64 = 12;
/// Attacks at one enemy that do not hurt it before walking closer.
const MISSES_BEFORE_CLOSING_IN: u32 = 3;
/// Progress checks without moving before a target is given up.
const GIVE_UP: u32 = 6;
/// How long to wait for the quest log to catch up before deciding there
/// is nothing left to do, ticks.
const SETTLE_TICKS: u64 = 2 * voxel_sim::TICK_HZ as u64;
/// Times one answer may be picked before it is avoided (a "Back" loop).
const MAX_SAME_ANSWER: u32 = 3;

/// How the bot did with the quests.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct QuestRun {
    /// The bot that played them.
    pub bot: String,
    /// The project's quests.
    pub quests: usize,
    /// Quests the bot started.
    pub started: usize,
    /// Quests the bot finished.
    pub done: usize,
    /// Conversations it had.
    pub talks: u32,
    /// Game seconds it played.
    pub seconds: f64,
    /// Where it got stuck: the quest, its step and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck: Option<String>,
    /// In plain words.
    pub detail: String,
}

/// Something with a dialogue to talk to.
struct Talker {
    id: u32,
    pos: DVec3,
    dialogue: String,
}

/// Where the bot is going and what it does there.
#[derive(Clone, Debug, PartialEq)]
enum Task {
    Talk { id: u32, why: String },
    Take { id: u32, why: String },
    Fight { id: u32, why: String },
    Go { at: DVec3, why: String },
}

impl Task {
    fn why(&self) -> &str {
        match self {
            Task::Talk { why, .. } | Task::Take { why, .. } | Task::Fight { why, .. } | Task::Go { why, .. } => why,
        }
    }
}

/// The walking part: a path to follow, re-planned when stuck.
#[derive(Default)]
struct Walk {
    to: Option<DVec3>,
    path: Vec<Waypoint>,
    next: usize,
    check_tick: u64,
    check_pos: DVec3,
    stuck: u32,
}

impl Walk {
    /// The point to steer to now and whether to jump; `None` once it is
    /// hopeless (stuck too long).
    fn steer(&mut self, s: &mut PlaySession, b: &BotState, to: DVec3, now: u64) -> Option<(DVec3, bool)> {
        let pos = DVec3::from_array(b.pos);
        if self.to.is_none_or(|t| (t - to).length() > 1.0) {
            *self = Walk {
                to: Some(to),
                path: s.nav_path(pos, to, nav_nodes(pos, to)).map(|p| p.points).unwrap_or_default(),
                next: 1,
                check_tick: now,
                check_pos: pos,
                stuck: 0,
            };
        }
        let mut jump = false;
        if now >= self.check_tick + CHECK_EVERY {
            if (pos - self.check_pos).length() < MIN_PROGRESS {
                self.stuck += 1;
                jump = true;
                if self.stuck >= GIVE_UP {
                    return None;
                }
                if self.stuck.is_multiple_of(2) {
                    self.path = s.nav_path(pos, to, nav_nodes(pos, to)).map(|p| p.points).unwrap_or_default();
                    self.next = 1;
                }
            } else {
                self.stuck = 0;
            }
            self.check_tick = now;
            self.check_pos = pos;
        }
        while self.next < self.path.len() {
            let t = DVec3::from_array(self.path[self.next].pos);
            if flat(t, pos) < 0.4 && (t.y - pos.y).abs() < 1.0 {
                self.next += 1;
            } else {
                break;
            }
        }
        let (target, wp_jump) = match self.path.get(self.next) {
            Some(w) => (DVec3::from_array(w.pos), w.jump),
            None => (to, false),
        };
        Some((
            target,
            jump || (wp_jump && b.on_ground && flat(target, pos) < 1.5 && target.y > pos.y + 0.3),
        ))
    }
}

fn talkers(s: &PlaySession) -> Vec<Talker> {
    s.sim()
        .entities
        .values()
        .filter(|e| e.script.as_deref() == Some("kit/talker"))
        .filter_map(|e| {
            Some(Talker {
                id: e.id.0,
                pos: DVec3::from_array(e.pos),
                dialogue: e.props.get("dialogue")?.as_str()?.to_string(),
            })
        })
        .collect()
}

/// The saved values a dialogue's answers set, per dialogue.
fn dialogue_sets(s: &PlaySession, names: &BTreeSet<String>) -> BTreeMap<String, BTreeSet<String>> {
    names
        .iter()
        .filter_map(|n| {
            let d = s.session().dialogue_get(n).ok()?;
            let keys = d
                .nodes
                .iter()
                .flat_map(|nd| nd.choices.iter().flat_map(|c| c.set.keys().cloned()))
                .collect();
            Some((n.clone(), keys))
        })
        .collect()
}

/// Is the player holding a weapon?
fn armed(s: &PlaySession, player: u32) -> bool {
    s.sim()
        .entities
        .get(&voxel_sim::EntityId(player))
        .and_then(|e| e.props.get("weapon"))
        .is_some_and(|w| w.as_str().is_some_and(|n| !n.is_empty()))
}

/// The nearest entity matching `f`.
fn nearest(s: &PlaySession, from: DVec3, f: impl Fn(&voxel_sim::Entity) -> bool) -> Option<(u32, DVec3)> {
    s.sim()
        .entities
        .values()
        .filter(|e| f(e))
        .map(|e| (e.id.0, DVec3::from_array(e.pos)))
        .min_by(|a, b| {
            (a.1 - from)
                .length()
                .partial_cmp(&(b.1 - from).length())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// What to do next, from the bot's quest log; `Err` says why there is
/// nothing to do.
fn next_task(
    s: &PlaySession,
    b: &BotState,
    quests: &BTreeMap<String, Quest>,
    sets: &BTreeMap<String, BTreeSet<String>>,
    given_up: &BTreeSet<String>,
) -> Result<Task, String> {
    let pos = DVec3::from_array(b.pos);
    let talkers = talkers(s);
    let talk_to = |key: &str, why: String| -> Option<Task> {
        talkers
            .iter()
            .filter(|t| sets.get(&t.dialogue).is_some_and(|k| k.contains(key)))
            .min_by(|a, c| {
                (a.pos - pos)
                    .length()
                    .partial_cmp(&(c.pos - pos).length())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|t| Task::Talk { id: t.id, why })
    };
    // Steps of quests in progress first, in the log's order.
    for q in b.quests.iter().filter(|q| !q.done) {
        let Some(def) = quests.get(&q.name) else { continue };
        let Some(step) = def.steps.get(q.step.saturating_sub(1) as usize) else {
            continue;
        };
        let why = format!("quest '{}' step {} ({})", q.name, q.step, q.text);
        if given_up.contains(&why) {
            continue;
        }
        let task = match step.goal {
            StepGoal::Collect => nearest(s, pos, |e| {
                e.script.as_deref() == Some("kit/pickup") && e.props.get("item").and_then(|v| v.as_str()) == Some(step.target.as_str())
            })
            .map(|(id, _)| Task::Take { id, why: why.clone() }),
            StepGoal::Defeat => {
                if !armed(s, b.entity)
                    && let Some((id, _)) = nearest(s, pos, |e| e.script.as_deref() == Some("kit/weapon") && e.kind != "rules")
                {
                    Some(Task::Take {
                        id,
                        why: format!("{why}: take a weapon first"),
                    })
                } else {
                    nearest(s, pos, |e| {
                        (e.kind == step.target || e.name == step.target)
                            && e.kind != "player"
                            && e.props.get("hp").and_then(|v| v.as_f64()).is_some_and(|h| h > 0.0)
                    })
                    .map(|(id, _)| Task::Fight { id, why: why.clone() })
                }
            }
            StepGoal::Reach => match step.at {
                Some(at) => Some(Task::Go {
                    at: DVec3::from_array(at),
                    why: why.clone(),
                }),
                None => s.sim().entities.values().find(|e| e.name == step.target).map(|e| Task::Go {
                    at: DVec3::from_array(e.pos),
                    why: why.clone(),
                }),
            },
            StepGoal::TalkTo => talkers
                .iter()
                .filter(|t| t.dialogue == step.target)
                .min_by(|a, c| {
                    (a.pos - pos)
                        .length()
                        .partial_cmp(&(c.pos - pos).length())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|t| Task::Talk {
                    id: t.id,
                    why: why.clone(),
                }),
            StepGoal::Flag => talk_to(&step.target, why.clone()),
        };
        match task {
            Some(t) => return Ok(t),
            None => {
                return Err(format!(
                    "{why}: nothing in the world fits it (no {} '{}')",
                    match step.goal {
                        StepGoal::Collect => "pickup (kit/pickup) with item",
                        StepGoal::Defeat => "enemy with hp of kind or name",
                        StepGoal::Reach => "entity named",
                        StepGoal::TalkTo => "talker (kit/talker) with dialogue",
                        StepGoal::Flag => "dialogue answer that sets",
                    },
                    step.target
                ));
            }
        }
    }
    // Then quests not started yet: whoever offers them.
    let started: BTreeSet<&str> = b.quests.iter().map(|q| q.name.as_str()).collect();
    for name in quests.keys().filter(|n| !started.contains(n.as_str())) {
        let why = format!("start quest '{name}'");
        if given_up.contains(&why) {
            continue;
        }
        if let Some(t) = talk_to(&quest_keys::key(name), why) {
            return Ok(t);
        }
    }
    Err(String::new())
}

/// Pick an answer in the conversation the bot is in: one that starts a
/// quest or sets what a step waits for, else one that goes on, else the
/// first; never the same one over and over.
fn answer(s: &PlaySession, b: &BotState, picked: &mut BTreeMap<(String, String, String), u32>) -> Option<u32> {
    let view = b.dialogue.as_ref().filter(|d| !d.name.is_empty())?;
    if view.choices.is_empty() {
        return Some(1);
    }
    let def = s.session().dialogue_get(&view.name).ok();
    let node = def.as_ref().and_then(|d| d.nodes.iter().find(|n| n.id == view.node));
    let wanted: BTreeSet<String> = b
        .quests
        .iter()
        .filter(|q| !q.done)
        .filter_map(|q| {
            let def = s.session().quest_get(&q.name).ok()?;
            let st = def.steps.get(q.step.saturating_sub(1) as usize)?;
            (st.goal == StepGoal::Flag).then(|| st.target.clone())
        })
        .collect();
    let started: BTreeSet<String> = b.quests.iter().map(|q| quest_keys::key(&q.name)).collect();
    let score = |text: &str| -> i32 {
        let Some(c) = node.and_then(|n| n.choices.iter().find(|c| c.text == text)) else {
            return 1;
        };
        let mut v = 0;
        for k in c.set.keys() {
            if wanted.contains(k) {
                v = v.max(5);
            } else if k.starts_with("quest_") && !started.contains(k) {
                v = v.max(4);
            } else {
                v = v.max(2);
            }
        }
        if c.goto != "end" && !c.goto.is_empty() {
            v = v.max(3);
        }
        v
    };
    let mut best: Option<(i32, u32)> = None;
    for (i, text) in view.choices.iter().enumerate() {
        let key = (view.name.clone(), view.node.clone(), text.clone());
        let used = picked.get(&key).copied().unwrap_or(0);
        let v = score(text) - if used >= MAX_SAME_ANSWER { 10 } else { 0 };
        if best.is_none_or(|(bv, _)| v > bv) {
            best = Some((v, i as u32 + 1));
        }
    }
    let (_, n) = best?;
    let text = view.choices[(n - 1) as usize].clone();
    *picked.entry((view.name.clone(), view.node.clone(), text)).or_insert(0) += 1;
    Some(n)
}

/// Does the project have quests?
pub(super) fn wanted(s: &PlaySession) -> bool {
    s.session().quest_list().is_ok_and(|l| !l.is_empty())
}

/// Play the quests with the first bot until all are done, the win shows,
/// or `limit` ticks pass.
pub(super) fn play(s: &mut PlaySession, w: &mut Watch, plan: &CheckPlan, limit: u64, cancel: &Cancel) -> ApiResult<QuestRun> {
    let start = s.tick();
    let deadline = start + limit;
    let quests: BTreeMap<String, Quest> = s
        .session()
        .quest_list()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|q| Some((q.name.clone(), s.session().quest_get(&q.name).ok()?)))
        .collect();
    let names: BTreeSet<String> = talkers(s).into_iter().map(|t| t.dialogue).collect();
    let sets = dialogue_sets(s, &names);
    let Some(me) = s.bot_states().first().map(|b| b.name.clone()) else {
        return Ok(QuestRun::default());
    };
    let mut out = QuestRun {
        bot: me.clone(),
        quests: quests.len(),
        ..Default::default()
    };
    let mut walk = Walk::default();
    let mut task: Option<Task> = None;
    let mut given_up: BTreeSet<String> = BTreeSet::new();
    let mut next_press = 0u64;
    let mut picked = BTreeMap::new();
    let mut in_talk = false;
    let mut misses: BTreeMap<u32, (u32, f64)> = BTreeMap::new();
    let mut stuck = None;
    let mut idle_since: Option<u64> = None;
    loop {
        cancel.check()?;
        if let Some(win) = &plan.win {
            w.check_win(s, win);
        }
        let now = s.tick();
        let Some(b) = s.bot_states().into_iter().find(|b| b.name == me) else {
            break;
        };
        out.started = b.quests.len();
        out.done = b.quests.iter().filter(|q| q.done).count();
        if w.won.is_some() || w.out_of_time() || now >= deadline || out.done == quests.len() {
            break;
        }
        let pos = DVec3::from_array(b.pos);
        let mut input = BotInput {
            bot: me.clone(),
            run: plan.run,
            ..Default::default()
        };
        if b.dialogue.as_ref().is_some_and(|d| !d.name.is_empty()) {
            // In a conversation: answer it.
            if !in_talk {
                in_talk = true;
                out.talks += 1;
            }
            if now >= next_press {
                input.choose = answer(s, &b, &mut picked);
                next_press = now + PRESS_EVERY;
            }
        } else {
            if in_talk {
                // A conversation just ended: look again at what to do.
                in_talk = false;
                task = None;
            }
            if task.as_ref().is_none_or(|t| match t {
                Task::Talk { id, .. } | Task::Take { id, .. } | Task::Fight { id, .. } => {
                    !s.sim().entities.contains_key(&voxel_sim::EntityId(*id))
                }
                Task::Go { at, .. } => flat(*at, pos) < 1.5,
            }) {
                task = match next_task(s, &b, &quests, &sets, &given_up) {
                    Ok(t) => {
                        idle_since = None;
                        Some(t)
                    }
                    Err(why) => {
                        // The quest log can trail what just happened by a
                        // tick or two (the last item picked up): wait a
                        // moment before deciding there is nothing to do.
                        let since = *idle_since.get_or_insert(now);
                        if now < since + SETTLE_TICKS {
                            w.advance(s, Vec::new(), CHUNK, cancel)?;
                            continue;
                        }
                        if !why.is_empty() {
                            stuck = Some(why);
                        }
                        break;
                    }
                };
            }
            let Some(t) = task.clone() else { break };
            let (at, close) = match &t {
                Task::Talk { id, .. } | Task::Take { id, .. } | Task::Fight { id, .. } => {
                    let Some(e) = s.sim().entities.get(&voxel_sim::EntityId(*id)) else {
                        continue;
                    };
                    let close = match &t {
                        Task::Talk { .. } => 2.0,
                        Task::Take { .. } => 0.6,
                        _ => 1.6,
                    };
                    (DVec3::from_array(e.pos), close)
                }
                Task::Go { at, .. } => (*at, 1.0),
            };
            let d = flat(at, pos);
            if let Task::Fight { id, .. } = &t {
                let hp = s
                    .sim()
                    .entities
                    .get(&voxel_sim::EntityId(*id))
                    .and_then(|e| e.props.get("hp"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                let m = misses.entry(*id).or_insert((0, hp));
                if hp < m.1 {
                    *m = (0, hp);
                }
                let far = d > 2.2 || m.0 >= MISSES_BEFORE_CLOSING_IN && d > 1.2;
                if far {
                    match walk.steer(s, &b, at, now) {
                        Some((to, jump)) => {
                            input.toward = Some(r3(to));
                            input.jump = jump;
                        }
                        None => {
                            given_up.insert(t.why().to_string());
                            stuck = Some(format!("{}: the bot could not get near it", t.why()));
                            task = None;
                        }
                    }
                }
                if d <= 3.0 && now >= next_press {
                    input.act = Some(ActionKind::Primary);
                    input.aim_at = Some(crate::play::Place::At(r3(at + DVec3::new(0.0, 1.0, 0.0))));
                    next_press = now + PRESS_EVERY;
                    m.0 += 1;
                }
            } else if d > close {
                match walk.steer(s, &b, at, now) {
                    Some((to, jump)) => {
                        input.toward = Some(r3(to));
                        input.jump = jump;
                    }
                    None => {
                        given_up.insert(t.why().to_string());
                        stuck = Some(format!("{}: the bot could not get there (stopped at {:?})", t.why(), r3(pos)));
                        task = None;
                    }
                }
            } else if let Task::Talk { .. } = &t
                && now >= next_press
            {
                input.act = Some(ActionKind::Interact);
                input.aim_at = Some(crate::play::Place::At(r3(at + DVec3::new(0.0, 1.4, 0.0))));
                next_press = now + PRESS_EVERY * 3;
            } else if let Task::Take { .. } = &t {
                // On top of it and it is still there: step across it.
                input.toward = Some(r3(at));
            }
        }
        let ticks = CHUNK.min(deadline.saturating_sub(now)).max(1);
        w.advance(s, vec![input], ticks, cancel)?;
    }
    if let Some(b) = s.bot_states().into_iter().find(|b| b.name == me) {
        out.started = b.quests.len();
        out.done = b.quests.iter().filter(|q| q.done).count();
        if out.done < quests.len() && stuck.is_none() {
            stuck = b
                .quests
                .iter()
                .find(|q| !q.done)
                .map(|q| format!("quest '{}' step {} ({}): time ran out", q.name, q.step, q.text));
        }
    }
    out.seconds = round2(s.tick().saturating_sub(start) as f64 / voxel_sim::TICK_HZ as f64);
    out.detail = format!(
        "{} played the quests for {:.1} s: {} of {} started, {} finished, {} conversation(s)",
        out.bot, out.seconds, out.started, out.quests, out.done, out.talks
    );
    if out.done < out.quests {
        out.stuck =
            Some(stuck.unwrap_or_else(|| "no one offers the remaining quests: no dialogue answer sets quest_<name> to \"active\"".into()));
    }
    Ok(out)
}
