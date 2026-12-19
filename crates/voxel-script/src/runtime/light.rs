//! Lighting for scripts: the time of day, a day-night cycle and the
//! world's light settings while the game runs.
//!
//! `game.set_time_of_day(hour, day_minutes)` sets the hour and, with
//! `day_minutes`, lets it move on by itself (a whole day in that many real
//! minutes). `game.set_lighting{...}` changes any of the world's lighting
//! settings (fog, sky colours, exposure...) for everyone; `nil` goes back
//! to the world's own. The server sends the change once; clients move the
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

/// The lighting now: the script-set one moved on to this tick, or the
/// world's own.
fn current(a: &CoreAccess<'_>) -> mlua::Result<(Lighting, f64)> {
    let now = a.sim.tick as f64 * DT;
    match &a.light.cue {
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
        scope.create_function(move |_, (hour, day_minutes): (f64, Option<f64>)| {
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
            let (mut l, _) = current(a)?;
            l.time = Some(hour % 24.0);
            let tick = a.sim.tick;
            a.light.set(LightCue {
                lighting: l,
                tick,
                day_secs: minutes * 60.0,
            });
            Ok(())
        })?,
    )?;
    set(
        "time_of_day",
        scope.create_function(move |_, ()| {
            let a = ac.borrow();
            let now = a.sim.tick as f64 * DT;
            Ok(match &a.light.cue {
                Some(c) => c.hour_at(now),
                None => a.session.lighting().ok().and_then(|l| l.time),
            })
        })?,
    )?;
    set(
        "set_lighting",
        scope.create_function(move |lua, fields: Option<mlua::Table>| {
            let mut guard = ac.borrow_mut();
            let a = &mut **guard;
            let tick = a.sim.tick;
            let Some(fields) = fields else {
                // Back to the world's own lighting.
                let l = a
                    .session
                    .lighting()
                    .map_err(|e| rt_err(format!("game.set_lighting: the world's lighting: {}", e.message)))?;
                a.light.set(LightCue {
                    lighting: l,
                    tick,
                    day_secs: 0.0,
                });
                return Ok(());
            };
            let (l, day_secs) = current(a)?;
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
            a.light.set(LightCue {
                lighting: l,
                tick,
                day_secs,
            });
            Ok(())
        })?,
    )?;
    Ok(())
}
