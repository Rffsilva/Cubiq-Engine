//! Controllers (gamepads) for scripts: which button does what
//! (`game.set_pad`, `game.pad`), what a player plays with (`game.device`)
//! and what to call a control's key or button when telling them about it
//! (`game.prompt`).

use std::cell::RefCell;

use mlua::{Function, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_net::pad::{CONTROLS, Device, NUMBERS, PadMap, Stick, prompt};
use voxel_sim::EntityId;

use super::{ScriptRules, rt_err};

fn buttons(name: &str, v: Value) -> mlua::Result<Vec<String>> {
    match v {
        Value::String(s) => Ok(vec![s.to_str()?.to_string()]),
        Value::Boolean(false) => Ok(Vec::new()),
        Value::Table(l) => l.sequence_values::<String>().collect(),
        _ => Err(rt_err(format!(
            "game.set_pad: '{name}' takes a button name, a list of them or false"
        ))),
    }
}

fn read(t: Table) -> mlua::Result<PadMap> {
    let mut pad = PadMap::default();
    let fail = |e: String| rt_err(format!("game.set_pad: {e}"));
    for pair in t.pairs::<String, Value>() {
        let (name, v) = pair?;
        match name.as_str() {
            "controls" => {
                let Value::Table(own) = v else {
                    return Err(fail("controls must be a table like {reload = \"RS\", dash = \"B\"}".into()));
                };
                for pair in own.pairs::<String, Value>() {
                    let (name, v) = pair?;
                    pad.set_own(&name, &buttons(&name, v)?).map_err(fail)?;
                }
            }
            "walk" | "look" => match v {
                Value::String(s) => pad.set_stick(&name, &s.to_str()?).map_err(fail)?,
                Value::Boolean(false) => pad.set_stick(&name, "off").map_err(fail)?,
                _ => return Err(fail(format!("{name} takes \"left\", \"right\" or \"off\""))),
            },
            "invert_y" | "run_toggle" | "on" => {
                let Value::Boolean(b) = v else {
                    return Err(fail(format!("{name} is true or false")));
                };
                match name.as_str() {
                    "invert_y" => pad.invert_y = b,
                    "run_toggle" => pad.run_toggle = b,
                    _ => pad.on = b,
                }
            }
            n if NUMBERS.iter().any(|x| x.0 == n) => {
                let v = match v {
                    Value::Integer(i) => i as f64,
                    Value::Number(x) => x,
                    _ => return Err(fail(format!("{n} is a number"))),
                };
                pad.set_number(n, v).map_err(fail)?;
            }
            _ => {
                let list = if CONTROLS.iter().any(|c| c.0 == name) {
                    buttons(&name, v)?
                } else {
                    Vec::new()
                };
                pad.set(&name, &list).map_err(fail)?;
            }
        }
    }
    Ok(pad)
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "set_pad",
        scope.create_function(move |_, (settings, player): (Option<Table>, Option<u32>)| {
            let pad = settings.map(read).transpose()?.unwrap_or_default();
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.pad = pad.clone());
            Ok(())
        })?,
    )?;
    let of = move |player: Option<u32>| {
        let a = ac.borrow();
        let slot = player.and_then(|p| a.clients.values().find(|c| c.entity == EntityId(p)));
        slot.map(|c| (c.first_person.keys.clone(), c.first_person.pad.clone(), c.device))
            .unwrap_or_default()
    };
    set(
        "pad",
        scope.create_function(move |lua, player: Option<u32>| {
            let (keys, pad, _) = of(player);
            let (t, own) = (lua.create_table()?, lua.create_table()?);
            for (control, b) in pad.all(&keys) {
                let to = if CONTROLS.iter().any(|c| c.0 == control) { &t } else { &own };
                to.set(control, lua.create_sequence_from(b)?)?;
            }
            t.set("controls", own)?;
            for (name, s) in [("walk", pad.walk), ("look", pad.look)] {
                let s = match s {
                    Stick::Left => "left",
                    Stick::Right => "right",
                    Stick::Off => "off",
                };
                t.set(name, s)?;
            }
            t.set("look_speed", pad.look_speed)?;
            t.set("look_speed_y", pad.look_speed_y)?;
            t.set("look_curve", pad.look_curve)?;
            t.set("dead_zone", pad.dead_zone)?;
            t.set("press_at", pad.press_at)?;
            t.set("invert_y", pad.invert_y)?;
            t.set("run_toggle", pad.run_toggle)?;
            t.set("on", pad.on)?;
            Ok(t)
        })?,
    )?;
    set(
        "device",
        scope.create_function(move |_, player: u32| Ok(of(Some(player)).2.name()))?,
    )?;
    set(
        "prompt",
        scope.create_function(move |_, (player, control): (u32, String)| {
            let (keys, pad, device): (_, _, Device) = of(Some(player));
            let known = keys.own.contains_key(&control) || pad.own.contains_key(&control);
            if !known && !CONTROLS.iter().any(|c| c.0 == control) {
                return Err(rt_err(format!(
                    "game.prompt: there is no control '{control}' (such as \"interact\", \"jump\", or one the game made)"
                )));
            }
            Ok(prompt(&control, device, &keys, &pad))
        })?,
    )?;
    Ok(())
}
