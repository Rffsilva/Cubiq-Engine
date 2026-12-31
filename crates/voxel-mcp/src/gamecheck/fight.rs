//! Fighting: after the goals, bots that hold a weapon fight the game's
//! enemies (anything with hit points that is not a player) until the win
//! shows or time runs out, so arena and wave games can be checked too.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use schemars::JsonSchema;
use serde::Serialize;
use voxel_api::{ApiResult, Cancel};
use voxel_sim::ActionKind;

use super::{CHUNK, CheckPlan, Watch, flat, r3, round2};
use crate::play::{BotInput, PlaySession};

/// Ticks between a bot's attacks (a little over the kit's cooldowns).
const ATTACK_EVERY: u64 = 12;
/// A fight ends this long after the last enemy was seen, when no new one
/// comes (the waves are over, or the game has no more).
const QUIET_TICKS: u64 = 20 * voxel_sim::TICK_HZ as u64;
/// Attacks at one enemy that do not hurt it before the bot walks closer.
const MISSES_BEFORE_CLOSING_IN: u32 = 3;

/// What the fight did.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct FightResult {
    /// Different enemies the bots saw.
    pub enemies_seen: usize,
    /// Enemies that were beaten (gone from the game).
    pub enemies_beaten: usize,
    /// Attacks the bots made.
    pub attacks: u64,
    /// Times a bot lost all its health.
    pub bot_deaths: u64,
    /// Game seconds of fighting.
    pub seconds: f64,
    /// In plain words.
    pub detail: String,
}

/// One enemy as the bots see it.
struct Foe {
    id: u32,
    pos: DVec3,
    hp: f64,
}

/// The weapon a player holds: (melee, range in metres).
fn weapon_of(s: &PlaySession, player: u32) -> Option<(bool, f64)> {
    let sim = s.sim();
    let name = sim
        .entities
        .get(&voxel_sim::entity::EntityId(player))?
        .props
        .get("weapon")?
        .as_str()?
        .to_string();
    let cfg = sim
        .entities
        .values()
        .find(|e| e.name == name && e.script.as_deref() == Some("kit/weapon"));
    let props = cfg.map(|e| &e.props);
    let mode = props.and_then(|p| p.get("mode")).and_then(|v| v.as_str()).unwrap_or("melee");
    let melee = mode != "ranged";
    let range = props
        .and_then(|p| p.get("range"))
        .and_then(|v| v.as_f64())
        .unwrap_or(if melee { 2.2 } else { 40.0 });
    Some((melee, range))
}

/// Everything with hit points that is not a player and not peaceful.
fn foes(s: &PlaySession, players: &BTreeSet<u32>) -> Vec<Foe> {
    s.sim()
        .entities
        .values()
        .filter(|e| !players.contains(&e.id.0) && e.kind != "player")
        .filter(|e| e.props.get("hostile").and_then(|v| v.as_bool()) != Some(false))
        .filter_map(|e| {
            let hp = e.props.get("hp")?.as_f64()?;
            (hp > 0.0).then(|| Foe {
                id: e.id.0,
                pos: DVec3::from_array(e.pos),
                hp,
            })
        })
        .collect()
}

/// Does the game have anything to fight, and does a bot hold a weapon?
pub(super) fn wanted(s: &PlaySession) -> bool {
    let players: BTreeSet<u32> = s.bot_states().iter().map(|b| b.entity).collect();
    let armed = players.iter().any(|p| weapon_of(s, *p).is_some());
    let enemies = !foes(s, &players).is_empty() || s.sim().entities.values().any(|e| e.script.as_deref() == Some("kit/spawner"));
    armed && enemies
}

/// Fight until the win shows, `limit` ticks pass, or no enemy has been
/// seen for a while.
pub(super) fn fight(s: &mut PlaySession, w: &mut Watch, plan: &CheckPlan, limit: u64, cancel: &Cancel) -> ApiResult<FightResult> {
    let start = s.tick();
    let deadline = start + limit;
    let players: BTreeSet<u32> = s.bot_states().iter().map(|b| b.entity).collect();
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    let mut last_hp: BTreeMap<u32, f64> = BTreeMap::new();
    let mut misses: BTreeMap<(String, u32), u32> = BTreeMap::new();
    let mut next_attack: BTreeMap<String, u64> = BTreeMap::new();
    let mut last_seen = start;
    let mut out = FightResult::default();
    let mut dead: BTreeSet<String> = BTreeSet::new();
    loop {
        cancel.check()?;
        if let Some(win) = &plan.win {
            w.check_win(s, win);
        }
        let now = s.tick();
        if w.won.is_some() || w.out_of_time() || now >= deadline || now >= start + QUIET_TICKS && now >= last_seen + QUIET_TICKS {
            break;
        }
        let list = foes(s, &players);
        if !list.is_empty() {
            last_seen = now;
        }
        for f in &list {
            seen.insert(f.id);
            if let Some(before) = last_hp.insert(f.id, f.hp)
                && f.hp < before
            {
                misses.retain(|k, _| k.1 != f.id);
            }
        }
        let mut inputs = Vec::new();
        for b in s.bot_states() {
            let hp = s
                .sim()
                .entities
                .get(&voxel_sim::entity::EntityId(b.entity))
                .and_then(|e| e.props.get("hp"))
                .and_then(|v| v.as_f64());
            if hp.is_some_and(|h| h <= 0.0) {
                if dead.insert(b.name.clone()) {
                    out.bot_deaths += 1;
                }
                continue;
            }
            dead.remove(&b.name);
            let Some((melee, range)) = weapon_of(s, b.entity) else { continue };
            let pos = DVec3::from_array(b.pos);
            let Some(f) = list.iter().min_by(|a, c| {
                (a.pos - pos)
                    .length()
                    .partial_cmp(&(c.pos - pos).length())
                    .unwrap_or(std::cmp::Ordering::Equal)
            }) else {
                continue;
            };
            let d = flat(f.pos, pos);
            let missed = misses.get(&(b.name.clone(), f.id)).copied().unwrap_or(0);
            let reach = if melee { (range - 0.4).max(1.0) } else { range.min(30.0) };
            let close_in = d > reach || (missed >= MISSES_BEFORE_CLOSING_IN && d > 2.0);
            let mut input = BotInput {
                bot: b.name.clone(),
                toward: close_in.then(|| r3(f.pos)),
                run: plan.run,
                ..Default::default()
            };
            if d <= reach + 0.5 && now >= next_attack.get(&b.name).copied().unwrap_or(0) {
                input.act = Some(ActionKind::Primary);
                input.aim_at = Some(crate::play::Place::At(r3(f.pos + DVec3::new(0.0, 1.0, 0.0))));
                next_attack.insert(b.name.clone(), now + ATTACK_EVERY);
                *misses.entry((b.name.clone(), f.id)).or_insert(0) += 1;
                out.attacks += 1;
            }
            inputs.push(input);
        }
        let ticks = CHUNK.min(deadline.saturating_sub(now)).max(1);
        w.advance(s, inputs, ticks, cancel)?;
    }
    if let Some(win) = &plan.win {
        w.check_win(s, win);
    }
    let alive: BTreeSet<u32> = s.sim().entities.keys().map(|k| k.0).collect();
    out.enemies_seen = seen.len();
    out.enemies_beaten = seen.iter().filter(|id| !alive.contains(id)).count();
    out.seconds = round2(s.tick().saturating_sub(start) as f64 / voxel_sim::TICK_HZ as f64);
    out.detail = format!(
        "the bots fought for {:.1} s: {} attack(s), {} of {} enem{} beaten, {} bot death(s)",
        out.seconds,
        out.attacks,
        out.enemies_beaten,
        out.enemies_seen,
        if out.enemies_seen == 1 { "y" } else { "ies" },
        out.bot_deaths
    );
    Ok(out)
}
