//! How characters move, for scripts: jump height and speeds
//! (`game.set_movement`, `game.movement`), and which action buttons a
//! player holds down (`game.held`), for mining by holding the button.
//!
//! The settings apply to every character (players and walking NPCs);
//! clients are sent the change and predict with it.

use std::cell::RefCell;

use mlua::{Function, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_sim::{EntityId, Input};

use super::{ScriptRules, rt_err};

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
        scope.create_function(move |_, t: Table| {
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
            let jump = num("jump", 0.0, MAX_JUMP_M)?;
            let walk = num("walk", 0.0, MAX_SPEED)?;
            let run = num("run", 0.0, MAX_SPEED)?;
            let gravity = num("gravity", 1.0, 100.0)?;
            let step = num("step", 0.0, 2.0)?;
            let mut a = ac.borrow_mut();
            let p = &mut a.sim.params;
            // The jump height stays the same when only gravity changes.
            let height = jump.unwrap_or(p.jump_speed * p.jump_speed / (2.0 * p.gravity));
            if let Some(g) = gravity {
                p.gravity = g;
            }
            p.jump_speed = (2.0 * p.gravity * height).sqrt();
            if let Some(w) = walk {
                p.walk_speed = w;
            }
            if let Some(r) = run {
                p.run_speed = r;
            }
            if let Some(s) = step {
                p.step_up = s;
            }
            Ok(())
        })?,
    )?;
    set(
        "movement",
        scope.create_function(move |lua, ()| {
            let a = ac.borrow();
            let p = &a.sim.params;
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
