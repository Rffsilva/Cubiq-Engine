//! Lighting for scripts: the time of day, a day-night cycle and the
//! world's light settings while the game runs.
//!
//! `game.set_time_of_day(hour, day_minutes)` sets the hour and, with
//! `day_minutes`, lets it move on by itself (a whole day in that many real
//! minutes). `game.set_lighting{...}` changes any of the world's lighting
//! settings (fog, sky colours, exposure...) for everyone, or with a
//! player id for that player only; `nil` goes back to the world's own
//! (for one player: to the game's). The server sends the change once; clients move the
//! clock on themselves, so a cycle costs nothing per tick.

use std::cell::RefCell;

use mlua::{Function, LuaSerdeExt, Value};
use voxel_api::lighting::Lighting;
use voxel_net::core::CoreAccess;
use voxel_net::proto::LightCue;
use voxel_sim::DT;

use super::{ScriptRules, rt_err};

/// Longest day of a day-night cycle, real minutes (one day of 24 hours).
pub const MAX_DAY_MINUTES: f64 = 24.0 * 60.0;

/// The cue a player sees: their own, or the game's.
fn cue_of<'x>(a: &'x CoreAccess<'_>, player: Option<u32>) -> Option<&'x LightCue> {
    player
        .and_then(|p| a.clients.values().find(|c| c.entity.0 == p))
        .and_then(|c| c.own_light.as_ref())
        .or(a.light.cue.as_ref())
}

/// Check that `player` is a player.
fn check_player(a: &CoreAccess<'_>, player: Option<u32>, what: &str) -> mlua::Result<()> {
    match player {
        Some(p) if !a.clients.values().any(|c| c.entity.0 == p) => Err(rt_err(format!("{what}: {p} is not a player"))),
        _ => Ok(()),
    }
}

/// Set the lighting for everyone, or for one player only.
fn put(a: &mut CoreAccess<'_>, player: Option<u32>, cue: LightCue) {
    match player {
        Some(p) => a.set_player_light(voxel_sim::EntityId(p), Some(cue)),
        None => a.light.set(cue),
    }
}

/// The lighting now (for `player`, or the game's): the script-set one
/// moved on to this tick, or the world's own.
fn current(a: &CoreAccess<'_>, player: Option<u32>) -> mlua::Result<(Lighting, f64)> {
    let now = a.sim.tick as f64 * DT;
    match cue_of(a, player) {
        Some(c) => Ok((c.at(now), c.day_secs)),
        None => a
            .session
            .lighting()
            .map(|l| (l, 0.0))
            .map_err(|e| rt_err(format!("the world's lighting: {}", e.message))),
    }
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "set_time_of_day",
        scope.create_function(move |_, (hour, day_minutes, player): (f64, Option<f64>, Option<u32>)| {
            if !(hour.is_finite() && (0.0..=24.0).contains(&hour)) {
                return Err(rt_err(format!(
                    "game.set_time_of_day: hour must be 0 to 24 (6 sunrise, 12 noon, 18 sunset, 0 midnight), not {hour}"
                )));
            }
            let minutes = day_minutes.unwrap_or(0.0);
            if !(minutes.is_finite() && (0.0..=MAX_DAY_MINUTES).contains(&minutes)) {
                return Err(rt_err(format!(
                    "game.set_time_of_day: day_minutes must be 0 to {MAX_DAY_MINUTES} (real minutes for a whole day; 0 or nil stops the clock), not {minutes}"
                )));
            }
            let mut guard = ac.borrow_mut();
            let a = &mut **guard;
            check_player(a, player, "game.set_time_of_day")?;
            let (mut l, _) = current(a, player)?;
            l.time = Some(hour % 24.0);
            let tick = a.sim.tick;
            put(
                a,
                player,
                LightCue {
                    lighting: l,
                    tick,
                    day_secs: minutes * 60.0,
                    fade: 0.0,
                    from: None,
                    look: None,
                },
            );
            Ok(())
        })?,
    )?;
    set(
        "time_of_day",
        scope.create_function(move |_, player: Option<u32>| {
            let a = ac.borrow();
            let now = a.sim.tick as f64 * DT;
            Ok(match cue_of(&a, player) {
                Some(c) => c.hour_at(now),
                None => a.session.lighting().ok().and_then(|l| l.time),
            })
        })?,
    )?;
    set(
        "set_lighting",
        scope.create_function(move |lua, (fields, player): (Option<mlua::Table>, Option<u32>)| {
            let mut guard = ac.borrow_mut();
            let a = &mut **guard;
            let tick = a.sim.tick;
            check_player(a, player, "game.set_lighting")?;
            let Some(fields) = fields else {
                // One player: back to the game's lighting. Everyone: back
                // to the world's own.
                if let Some(p) = player
                    && a.light.cue.is_some()
                {
                    a.set_player_light(voxel_sim::EntityId(p), None);
                    return Ok(());
                }
                let l = a
                    .session
                    .lighting()
                    .map_err(|e| rt_err(format!("game.set_lighting: the world's lighting: {}", e.message)))?;
                let cue = LightCue {
                    lighting: l,
                    tick,
                    day_secs: 0.0,
                    fade: 0.0,
                    from: None,
                    look: None,
                };
                match player {
                    Some(p) => {
                        a.light.set(cue);
                        a.set_player_light(voxel_sim::EntityId(p), None);
                    }
                    None => a.light.set(cue),
                }
                return Ok(());
            };
            let (l, day_secs) = current(a, player)?;
            let changes: serde_json::Value = lua
                .from_value(Value::Table(fields))
                .map_err(|e| rt_err(format!("game.set_lighting: {e}")))?;
            let serde_json::Value::Object(changes) = changes else {
                return Err(rt_err(
                    "game.set_lighting: give a table of settings, like {fog_m = 80, sky_colour = \"#203050\"}",
                ));
            };
            let mut all = serde_json::to_value(&l).map_err(|e| rt_err(format!("game.set_lighting: {e}")))?;
            if let serde_json::Value::Object(m) = &mut all {
                m.extend(changes);
            }
            let l: Lighting = serde_json::from_value(all).map_err(|e| {
                rt_err(format!(
                    "game.set_lighting: {e} (settings: the fields of lighting_set, such as time, sun_strength, sky_colour, horizon_colour, ambient, fog_m, exposure, glow, bloom, saturation, warmth)"
                ))
            })?;
            if let Err(e) = l.params() {
                let field = e.field.as_deref().map(|f| format!("{f}: ")).unwrap_or_default();
                return Err(rt_err(format!("game.set_lighting: {field}{}", e.message)));
            }
            put(
                a,
                player,
                LightCue {
                    lighting: l,
                    tick,
                    day_secs,
                    fade: 0.0,
                    from: None,
                    look: None,
                },
            );
            Ok(())
        })?,
    )?;
    set(
        "set_look",
        scope.create_function(move |_, (name, opts): (Option<String>, Option<mlua::Table>)| {
            let (player, fade) = match &opts {
                Some(t) => (t.get::<Option<u32>>("player")?, t.get::<Option<f64>>("fade")?.unwrap_or(0.0)),
                None => (None, 0.0),
            };
            if !(fade.is_finite() && (0.0..=60.0).contains(&fade)) {
                return Err(rt_err(format!("game.set_look: fade is 0 to 60 seconds, not {fade}")));
            }
            let mut guard = ac.borrow_mut();
            let a = &mut **guard;
            check_player(a, player, "game.set_look")?;
            let tick = a.sim.tick;
            let (now, day_secs) = current(a, player)?;
            // A look goes over the world's own lighting, so switching looks
            // leaves nothing of the last one; the time of day goes on.
            let mut base = a
                .session
                .lighting()
                .map_err(|e| rt_err(format!("game.set_look: the world's lighting: {}", e.message)))?;
            base.time = now.time;
            let (l, look) = match &name {
                Some(n) => {
                    let fields = a
                        .session
                        .look_get(n)
                        .map_err(|e| rt_err(format!("game.set_look: {} (look_list shows the saved looks)", e.message)))?;
                    let l = voxel_api::lighting::with_look(&base, &fields).map_err(|e| {
                        let field = e.field.as_deref().map(|f| format!("{f}: ")).unwrap_or_default();
                        rt_err(format!("game.set_look: look '{n}': {field}{}", e.message))
                    })?;
                    (l, Some(n.clone()))
                }
                None => (base, None),
            };
            put(
                a,
                player,
                LightCue {
                    lighting: l,
                    tick,
                    day_secs,
                    fade,
                    from: (fade > 0.0).then(|| Box::new(now)),
                    look,
                },
            );
            Ok(())
        })?,
    )?;
    set(
        "look",
        scope.create_function(move |_, player: Option<u32>| {
            let a = ac.borrow();
            Ok(cue_of(&a, player).and_then(|c| c.look.clone()))
        })?,
    )?;
    Ok(())
}
