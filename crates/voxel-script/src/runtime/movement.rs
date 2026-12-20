//! How characters move, for scripts: jump height and speeds
//! (`game.set_movement`, `game.movement`), and which action buttons a
//! player holds down (`game.held`), for mining by holding the button.
//!
//! The settings apply to every character (players and walking NPCs), or
//! to one; clients are sent the change and predict with it.

use std::cell::RefCell;

use mlua::{Function, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_sim::{EntityId, Input, Moves};

use super::{ScriptRules, rt_err, vec3};

/// Highest jump scripts may set, metres.
pub const MAX_JUMP_M: f64 = 20.0;
/// Fastest walking or running speed scripts may set, m/s.
pub const MAX_SPEED: f64 = 60.0;

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "set_movement",
        scope.create_function(move |_, (t, id): (Option<Table>, Option<u32>)| {
            let mut a = ac.borrow_mut();
            let Some(t) = t else {
                let id = id.ok_or_else(|| rt_err("game.set_movement: give a table of settings"))?;
                if let Some(e) = a.sim.entities.get_mut(&EntityId(id)) {
                    e.moves = None;
                }
                return Ok(());
            };
            let num = |k: &str, lo: f64, hi: f64| -> mlua::Result<Option<f64>> {
                match t.raw_get::<Value>(k)? {
                    Value::Nil => Ok(None),
                    Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(Some(n as f64)),
                    Value::Number(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(Some(n)),
                    _ => Err(rt_err(format!("game.set_movement: {k} must be a number from {lo} to {hi}"))),
                }
            };
            for pair in t.clone().pairs::<String, Value>() {
                let (k, _) = pair?;
                if !["jump", "walk", "run", "gravity", "step"].contains(&k.as_str()) {
                    return Err(rt_err(format!(
                        "game.set_movement: unknown setting '{k}'; settings are jump (metres), walk and run (m/s), gravity (m/s²) and step (metres)"
                    )));
                }
            }
            let m = Moves {
                jump: num("jump", 0.0, MAX_JUMP_M)?,
                walk: num("walk", 0.0, MAX_SPEED)?,
                run: num("run", 0.0, MAX_SPEED)?,
                gravity: num("gravity", 1.0, 100.0)?,
                step: num("step", 0.0, 2.0)?,
            };
            match id {
                None => a.sim.params = m.apply(&a.sim.params),
                Some(id) => {
                    let e = a
                        .sim
                        .entities
                        .get_mut(&EntityId(id))
                        .ok_or_else(|| rt_err(format!("game.set_movement: there is no entity {id}")))?;
                    e.moves = Some(m);
                }
            }
            Ok(())
        })?,
    )?;
    set(
        "launch",
        scope.create_function(move |_, (id, vel): (u32, Value)| {
            let v = vec3(&vel, "game.launch: velocity")?;
            if v.length() > MAX_SPEED {
                return Err(rt_err(format!("game.launch: at most {MAX_SPEED} m/s")));
            }
            Ok(ac.borrow_mut().sim.launch(EntityId(id), v))
        })?,
    )?;
    set(
        "movement",
        scope.create_function(move |lua, id: Option<u32>| {
            let a = ac.borrow();
            let p = id.map_or_else(|| a.sim.params.clone(), |id| a.sim.params_of(EntityId(id)));
            let t = lua.create_table()?;
            t.raw_set("jump", p.jump_speed * p.jump_speed / (2.0 * p.gravity))?;
            t.raw_set("walk", p.walk_speed)?;
            t.raw_set("run", p.run_speed)?;
            t.raw_set("gravity", p.gravity)?;
            t.raw_set("step", p.step_up)?;
            Ok(t)
        })?,
    )?;
    set(
        "held",
        scope.create_function(move |_, (player, which): (u32, String)| {
            let bit = match which.as_str() {
                "primary" => Input::PRIMARY,
                "secondary" => Input::SECONDARY,
                "jump" => Input::JUMP,
                "run" => Input::RUN,
                _ => {
                    return Err(rt_err(format!(
                        "game.held: '{which}' is not a button that can be held; use \"primary\" (left mouse), \"secondary\" (right mouse), \"jump\" or \"run\""
                    )));
                }
            };
            let a = ac.borrow();
            Ok(a.sim.buttons_of(EntityId(player)).is_some_and(|b| b & bit != 0))
        })?,
    )?;
    Ok(())
}
