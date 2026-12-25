//! Slow motion for scripts (`game.time_scale`): everything, a place or
//! chosen entities run slower, faster or stand still, maybe leaving some
//! out (focus mode slows the world and leaves the cat at full speed).
//! Falling and thrown things, walkers, players, clips, a script's `dt`,
//! sounds and effects all go with it.

use std::cell::RefCell;
use std::collections::BTreeSet;

use mlua::{Function, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_sim::time::{MAX_SCALE, Slow};
use voxel_sim::{EntityId, TICK_HZ};

use super::{ScriptRules, pos_table, rt_err, vec3};

/// Longest fade, seconds.
pub const MAX_FADE: f64 = 60.0;

const KEYS: [&str; 6] = ["except", "only", "at", "radius", "fade", "name"];

/// Entity ids from one id or a list of them.
fn ids(v: Value, what: &str) -> mlua::Result<BTreeSet<u32>> {
    match v {
        Value::Nil => Ok(BTreeSet::new()),
        Value::Integer(i) if i > 0 => Ok(BTreeSet::from([i as u32])),
        Value::Number(n) if n >= 1.0 && n.fract() == 0.0 => Ok(BTreeSet::from([n as u32])),
        Value::Table(t) => t
            .sequence_values::<u32>()
            .collect::<mlua::Result<_>>()
            .map_err(|_| rt_err(format!("{what} must be a list of entity ids"))),
        _ => Err(rt_err(format!("{what} must be an entity id or a list of them"))),
    }
}

/// What `game.time_scales` gives for one slow.
fn view(lua: &mlua::Lua, s: &Slow, tick: u64) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set("name", s.name.clone())?;
    t.raw_set("scale", s.scale)?;
    t.raw_set("now", s.scale_at(tick))?;
    if !s.except.is_empty() {
        t.raw_set("except", lua.create_sequence_from(s.except.iter().copied())?)?;
    }
    if let Some(o) = &s.only {
        t.raw_set("only", lua.create_sequence_from(o.iter().copied())?)?;
    }
    if let Some((c, r)) = s.place {
        t.raw_set("at", pos_table(lua, c)?)?;
        t.raw_set("radius", r)?;
    }
    let left = (s.since + s.fade).saturating_sub(tick);
    if left > 0 {
        t.raw_set("fading", left as f64 / TICK_HZ as f64)?;
    }
    Ok(t)
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "time_scale",
        scope.create_function(move |lua, (scale, opts): (Option<f64>, Option<Table>)| {
            const W: &str = "game.time_scale";
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let name: String = match &opts {
                Some(o) => o.get::<Option<String>>("name")?.unwrap_or_else(|| "main".into()),
                None => "main".into(),
            };
            // No scale: how fast "main" (or the named one) runs now.
            let Some(scale) = scale else {
                let now = a.sim.slows.list.iter().find(|s| s.name == name).map_or(1.0, |s| s.scale_at(tick));
                return Ok(Value::Number(now));
            };
            if !scale.is_finite() || !(0.0..=MAX_SCALE).contains(&scale) {
                return Err(rt_err(format!(
                    "{W}: scale {scale} is out of 0 to {MAX_SCALE} (0.25 is four times slower, 0 stands still)"
                )));
            }
            let mut slow = Slow {
                name,
                scale,
                from: 1.0,
                since: tick,
                fade: 0,
                except: BTreeSet::new(),
                only: None,
                place: None,
            };
            if let Some(o) = &opts {
                for pair in o.clone().pairs::<String, Value>() {
                    let (k, _) = pair?;
                    if !KEYS.contains(&k.as_str()) {
                        return Err(rt_err(format!("{W}: unknown setting '{k}' (it takes: {})", KEYS.join(", "))));
                    }
                }
                slow.except = ids(o.get("except")?, &format!("{W}: except"))?;
                let only: Value = o.get("only")?;
                if !only.is_nil() {
                    slow.only = Some(ids(only, &format!("{W}: only"))?);
                }
                for id in slow.except.iter().chain(slow.only.iter().flatten()) {
                    if !a.sim.entities.contains_key(&EntityId(*id)) {
                        return Err(rt_err(format!("{W}: there is no entity {id}")));
                    }
                }
                let at: Value = o.get("at")?;
                let radius: Option<f64> = o.get("radius")?;
                match (at.is_nil(), radius) {
                    (true, None) => {}
                    (false, Some(r)) => {
                        let c = match at {
                            Value::Integer(_) | Value::Number(_) => {
                                let id = mlua::FromLua::from_lua(at, lua)?;
                                a.sim
                                    .entities
                                    .get(&EntityId(id))
                                    .ok_or_else(|| rt_err(format!("{W}: there is no entity {id}")))?
                                    .pos()
                            }
                            v => vec3(&v, &format!("{W}: at"))?,
                        };
                        slow.place = Some((c.to_array(), r));
                    }
                    _ => return Err(rt_err(format!("{W}: a slow place needs both 'at' and 'radius'"))),
                }
                let fade: f64 = o.get::<Option<f64>>("fade")?.unwrap_or(0.0);
                if !(0.0..=MAX_FADE).contains(&fade) {
                    return Err(rt_err(format!("{W}: fade is seconds, 0 to {MAX_FADE}")));
                }
                slow.fade = (fade * TICK_HZ as f64).round() as u64;
            }
            a.sim.slows.set(slow, tick).map_err(|e| rt_err(format!("{W}: {e}")))?;
            Ok(Value::Nil)
        })?,
    )?;
    set(
        "time_scale_of",
        scope.create_function(move |_, id: u32| {
            let a = ac.borrow();
            let e = a
                .sim
                .entities
                .get(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.time_scale_of: there is no entity {id}")))?;
            Ok(a.sim.slows.scale_of(e, a.sim.tick))
        })?,
    )?;
    set(
        "time_scales",
        scope.create_function(move |lua, ()| {
            let a = ac.borrow();
            let list: Vec<Table> = a
                .sim
                .slows
                .list
                .iter()
                .map(|s| view(lua, s, a.sim.tick))
                .collect::<mlua::Result<_>>()?;
            lua.create_sequence_from(list)
        })?,
    )?;
    Ok(())
}
