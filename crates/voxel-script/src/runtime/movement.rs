//! How characters move, for scripts: jump height and speeds
//! (`game.set_movement`, `game.movement`), and which action buttons a
//! player holds down (`game.held`), for mining by holding the button.
//!
//! The settings apply to every character (players and walking NPCs), or
//! to one; clients are sent the change and predict with it.
//!
//! Movement effects (`game.movement_effect`) are the other way to change
//! how one character moves: each has a name and maybe a time, and they
//! add up (two slows of 0.5 make 0.25; a stun stops it whatever else it
//! has), where `game.set_movement` settings replace each other.

use std::cell::RefCell;

use mlua::{Function, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_sim::controller::{Motion, MotionMode, Tether};
use voxel_sim::{EntityId, Input, Moves};

use super::{ScriptRules, pos_table, rt_err, vec3};

/// Highest jump scripts may set, metres.
pub const MAX_JUMP_M: f64 = 20.0;
/// Fastest walking or running speed scripts may set, m/s.
pub const MAX_SPEED: f64 = 60.0;
/// Settings `game.set_movement` takes.
const MOVEMENT_KEYS: [&str; 18] = [
    "jump",
    "walk",
    "run",
    "gravity",
    "step",
    "height",
    "width",
    "eye_height",
    "air_accel",
    "drag",
    "max_fall",
    "swim",
    "swim_up",
    "dive",
    "dive_angle",
    "rise",
    "buoyancy",
    "scale",
];
/// Settings `game.movement_effect` takes.
const EFFECT_KEYS: [&str; 3] = ["speed", "jump", "stun"];
/// Most movement effects on one character.
pub const MAX_EFFECTS: usize = 16;

/// Keep characters' boxes (`entity.size`, what scripts and bots read) the
/// size their bodies are now.
fn sync_sizes(sim: &mut voxel_sim::Sim, only: Option<EntityId>) {
    let ids: Vec<EntityId> = match only {
        Some(id) => vec![id],
        None => sim.entities.values().filter(|e| e.character.is_some()).map(|e| e.id).collect(),
    };
    for id in ids {
        let size = sim.body_size_of(id);
        if let Some(e) = sim.entities.get_mut(&id)
            && e.character.is_some()
            && e.size.is_some()
        {
            e.size = Some(size);
        }
    }
}

/// Settings `game.set_motion` takes.
const MOTION_KEYS: [&str; 9] = ["mode", "velocity", "accel", "gravity", "drag", "seconds", "sink", "speed", "tether"];
/// Longest rope, metres.
pub const MAX_TETHER_M: f64 = 256.0;

fn number(t: &Table, k: &str, lo: f64, hi: f64, what: &str) -> mlua::Result<Option<f64>> {
    match t.raw_get::<Value>(k)? {
        Value::Nil => Ok(None),
        Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(Some(n as f64)),
        Value::Number(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(Some(n)),
        _ => Err(rt_err(format!("{what}: {k} must be a number from {lo} to {hi}"))),
    }
}

/// A `game.set_motion` table as a [`Motion`] (without its end tick).
fn motion_from(t: &Table) -> mlua::Result<(Motion, Option<f64>)> {
    const W: &str = "game.set_motion";
    for pair in t.clone().pairs::<String, Value>() {
        let (k, _) = pair?;
        if !MOTION_KEYS.contains(&k.as_str()) {
            return Err(rt_err(format!(
                "{W}: unknown setting '{k}'; settings are {}",
                MOTION_KEYS.join(", ")
            )));
        }
    }
    let vector = |k: &str, max: f64| -> mlua::Result<[f64; 3]> {
        match t.raw_get::<Value>(k)? {
            Value::Nil => Ok([0.0; 3]),
            v => {
                let v = vec3(&v, &format!("{W}: {k}"))?;
                if v.length() > max {
                    return Err(rt_err(format!("{W}: {k} must be at most {max} long")));
                }
                Ok(v.to_array())
            }
        }
    };
    let mode = match t.raw_get::<Option<String>>("mode")?.as_deref() {
        None | Some("walk") => MotionMode::Walk,
        Some("fly") => MotionMode::Fly,
        Some("glide") => MotionMode::Glide,
        Some(o) => return Err(rt_err(format!("{W}: mode '{o}' is not known; use \"walk\", \"fly\" or \"glide\""))),
    };
    let tether = match t.raw_get::<Value>("tether")? {
        Value::Nil => None,
        Value::Table(r) => {
            let point = vec3(&r.raw_get::<Value>("point")?, &format!("{W}: tether.point"))?;
            let length = number(&r, "length", 0.0, MAX_TETHER_M, &format!("{W}: tether"))?
                .ok_or_else(|| rt_err(format!("{W}: tether needs a length (metres)")))?;
            Some(Tether {
                point: point.to_array(),
                length,
            })
        }
        _ => return Err(rt_err(format!("{W}: tether must be {{point = {{x, y, z}}, length = metres}}"))),
    };
    let m = Motion {
        mode,
        velocity: vector("velocity", MAX_SPEED)?,
        accel: vector("accel", 200.0)?,
        gravity: number(t, "gravity", -10.0, 10.0, W)?,
        drag: number(t, "drag", 0.0, 60.0, W)?.unwrap_or(0.0),
        sink: number(t, "sink", 0.0, 100.0, W)?,
        speed: number(t, "speed", 0.0, MAX_SPEED, W)?,
        tether,
        until: None,
    };
    Ok((m, number(t, "seconds", 0.0, 86400.0, W)?))
}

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
            const W: &str = "game.set_movement";
            for pair in t.clone().pairs::<String, Value>() {
                let (k, _) = pair?;
                if !MOVEMENT_KEYS.contains(&k.as_str()) {
                    return Err(rt_err(format!(
                        "{W}: unknown setting '{k}'; settings are jump (metres), walk and run (m/s), gravity (m/s²), step, height, width and eye_height (metres), scale (times the usual size, one entity), air_accel (m/s²), drag (per second), max_fall (m/s), and in water swim, swim_up, dive and rise (m/s; dive = 0: no diving), dive_angle (degrees) and buoyancy (times gravity)"
                    )));
                }
            }
            let num = |k: &str, lo: f64, hi: f64| number(&t, k, lo, hi, W);
            let scale = num("scale", 0.05, 16.0)?;
            let base = a.sim.params.clone();
            let mut m = Moves {
                jump: num("jump", 0.0, MAX_JUMP_M)?,
                walk: num("walk", 0.0, MAX_SPEED)?,
                run: num("run", 0.0, MAX_SPEED)?,
                gravity: num("gravity", 1.0, 100.0)?,
                step: num("step", 0.0, 2.0)?,
                height: num("height", 0.1, 32.0)?,
                width: num("width", 0.05, 16.0)?,
                eye: num("eye_height", 0.0, 32.0)?,
                air_accel: num("air_accel", 0.0, 500.0)?,
                air_drag: num("drag", 0.0, 60.0)?,
                max_fall: num("max_fall", 0.1, 200.0)?,
                swim: num("swim", 0.0, MAX_SPEED)?,
                swim_up: num("swim_up", 0.0, MAX_SPEED)?,
                dive: num("dive", 0.0, MAX_SPEED)?,
                rise: num("rise", 0.0, MAX_SPEED)?,
                dive_angle: num("dive_angle", 0.0, 90.0)?,
                buoyancy: num("buoyancy", 0.0, 10.0)?,
                motion: None,
            };
            // A bigger or smaller body: its box and eyes grow with it
            // (unless given), and it is drawn that size.
            if let Some(sc) = scale {
                m.height = m.height.or(Some(base.height * sc));
                m.width = m.width.or(Some(base.half_width * 2.0 * sc));
                m.eye = m.eye.or(Some(base.eye_height * sc));
            }
            match id {
                None if scale.is_some() => return Err(rt_err(format!("{W}: scale is for one entity: give its id"))),
                None => {
                    a.sim.params = m.apply(&a.sim.params);
                    sync_sizes(a.sim, None);
                }
                Some(id) => {
                    let e = a
                        .sim
                        .entities
                        .get_mut(&EntityId(id))
                        .ok_or_else(|| rt_err(format!("game.set_movement: there is no entity {id}")))?;
                    // A motion the game set stays.
                    let motion = e.moves.and_then(|o| o.motion);
                    e.moves = Some(Moves { motion, ..m });
                    if let Some(sc) = scale {
                        e.scale = (sc != 1.0).then_some(sc);
                    }
                    sync_sizes(a.sim, Some(EntityId(id)));
                }
            }
            Ok(())
        })?,
    )?;
    set(
        "movement_effect",
        scope.create_function(move |_, (id, name, t, seconds): (u32, String, Table, Option<f64>)| {
            const W: &str = "game.movement_effect";
            for pair in t.clone().pairs::<String, Value>() {
                let (k, _) = pair?;
                if !EFFECT_KEYS.contains(&k.as_str()) {
                    return Err(rt_err(format!(
                        "{W}: unknown setting '{k}'; settings are speed and jump (times the usual: 0.5 halves them, 0 stops them) and stun = true (no walking, running or jumping)"
                    )));
                }
            }
            if name.is_empty() || name.len() > 64 {
                return Err(rt_err(format!("{W}: give the effect a name of 1 to 64 characters (\"slow\", \"stun\")")));
            }
            let stun = match t.raw_get::<Value>("stun")? {
                Value::Nil => false,
                Value::Boolean(b) => b,
                _ => return Err(rt_err(format!("{W}: stun must be true or false"))),
            };
            let speed = number(&t, "speed", 0.0, 10.0, W)?.unwrap_or(1.0);
            let jump = number(&t, "jump", 0.0, 10.0, W)?.unwrap_or(1.0);
            let until = match seconds {
                None => None,
                Some(s) if s.is_finite() && s > 0.0 && s <= 86400.0 => Some(s),
                Some(_) => return Err(rt_err(format!("{W}: seconds must be above 0 and at most 86400 (leave it out: until ended)"))),
            };
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("{W}: there is no entity {id}")))?;
            if e.character.is_none() {
                return Err(rt_err(format!("{W}: entity {id} does not walk (only players and walking characters)")));
            }
            let effect = voxel_sim::MoveEffect {
                name: name.clone(),
                speed: if stun { 0.0 } else { speed },
                jump: if stun { 0.0 } else { jump },
                until: until.map(|s| tick + (s * voxel_sim::TICK_HZ as f64).round().max(1.0) as u64),
            };
            let full = e.effects.len() >= MAX_EFFECTS;
            match e.effects.iter_mut().find(|m| m.name == name) {
                Some(m) => *m = effect,
                None if full => {
                    return Err(rt_err(format!("{W}: entity {id} already has {MAX_EFFECTS} movement effects")));
                }
                None => e.effects.push(effect),
            }
            Ok(())
        })?,
    )?;
    set(
        "end_movement_effect",
        scope.create_function(move |_, (id, name): (u32, Option<String>)| {
            let mut a = ac.borrow_mut();
            let Some(e) = a.sim.entities.get_mut(&EntityId(id)) else {
                return Ok(false);
            };
            let before = e.effects.len();
            match name {
                Some(n) => e.effects.retain(|m| m.name != n),
                None => e.effects.clear(),
            }
            Ok(e.effects.len() != before)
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
            t.raw_set("height", p.height)?;
            t.raw_set("width", p.half_width * 2.0)?;
            t.raw_set("eye_height", p.eye_height)?;
            t.raw_set("air_accel", p.air_accel)?;
            t.raw_set("drag", p.air_drag)?;
            t.raw_set("max_fall", p.max_fall_speed)?;
            t.raw_set("swim", p.swim_speed)?;
            t.raw_set("swim_up", p.swim_up_speed)?;
            t.raw_set("dive", p.dive_speed)?;
            t.raw_set("rise", p.rise_speed)?;
            t.raw_set("dive_angle", p.dive_angle)?;
            t.raw_set("buoyancy", p.buoyancy)?;
            if let Some(id) = id {
                let e = a.sim.entities.get(&EntityId(id));
                t.raw_set("scale", e.and_then(|e| e.scale).unwrap_or(1.0))?;
                let effects = lua.create_table()?;
                for m in e.map(|e| e.effects.as_slice()).unwrap_or_default() {
                    let f = lua.create_table()?;
                    f.raw_set("speed", m.speed)?;
                    f.raw_set("jump", m.jump)?;
                    if let Some(u) = m.until {
                        f.raw_set("seconds_left", u.saturating_sub(a.sim.tick) as f64 * voxel_sim::DT)?;
                    }
                    effects.raw_set(m.name.as_str(), f)?;
                }
                t.raw_set("effects", effects)?;
            }
            Ok(t)
        })?,
    )?;
    set(
        "set_motion",
        scope.create_function(move |_, (id, t): (u32, Option<Table>)| {
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let e = a
                .sim
                .entities
                .get_mut(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.set_motion: there is no entity {id}")))?;
            if e.character.is_none() {
                return Err(rt_err(format!(
                    "game.set_motion: entity {id} does not walk (only players and walking characters move this way)"
                )));
            }
            let motion = match t {
                None => None,
                Some(t) => {
                    let (mut m, seconds) = motion_from(&t)?;
                    m.until = seconds.map(|s| tick + (s * voxel_sim::TICK_HZ as f64).round().max(1.0) as u64);
                    (!m.is_none()).then_some(m)
                }
            };
            let mut moves = e.moves.unwrap_or_default();
            moves.motion = motion;
            e.moves = (!moves.is_empty()).then_some(moves);
            Ok(())
        })?,
    )?;
    set(
        "motion",
        scope.create_function(move |lua, id: u32| {
            let mut a = ac.borrow_mut();
            let Some(e) = a.sim.entities.get(&EntityId(id)) else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            let c = e.character.unwrap_or_else(|| voxel_sim::CharacterState::at(e.pos()));
            let v = glam::DVec3::from_array(c.vel);
            t.raw_set("velocity", pos_table(lua, c.vel)?)?;
            t.raw_set("speed", v.length())?;
            t.raw_set("ground_speed", glam::DVec3::new(v.x, 0.0, v.z).length())?;
            t.raw_set("on_ground", c.on_ground)?;
            t.raw_set("touching_wall", c.wall)?;
            let p = a.sim.params_of(EntityId(id));
            let feet = c.pos();
            let wet = voxel_sim::controller::submerged(&mut *a.world, &p, feet);
            t.raw_set("in_water", wet > 0.0)?;
            t.raw_set("under_water", voxel_sim::controller::head_under(&p, wet))?;
            if let Some(i) = a.sim.input_of(EntityId(id)) {
                let w = i.wish();
                t.raw_set("walking", pos_table(lua, [w.x, 0.0, w.z])?)?;
                t.raw_set("running", i.run())?;
                t.raw_set("jumping", i.jump())?;
                t.raw_set("diving", i.dive())?;
            }
            let m = p.motion;
            t.raw_set(
                "mode",
                match m.mode {
                    MotionMode::Walk => "walk",
                    MotionMode::Fly => "fly",
                    MotionMode::Glide => "glide",
                },
            )?;
            if let Some(r) = m.tether {
                t.raw_set("tether", pos_table(lua, r.point)?)?;
            }
            if let Some(u) = m.until {
                t.raw_set("seconds_left", u.saturating_sub(a.sim.tick) as f64 * voxel_sim::DT)?;
            }
            Ok(Value::Table(t))
        })?,
    )?;
    set(
        "held",
        scope.create_function(move |_, (player, which): (u32, String)| {
            // A game may have a "dive" control of its own.
            let own_dive = || {
                let a = ac.borrow();
                a.clients
                    .values()
                    .any(|c| c.entity == EntityId(player) && c.first_person.made_control("dive"))
            };
            let bit = match which.as_str() {
                "primary" => Input::PRIMARY,
                "secondary" => Input::SECONDARY,
                "jump" => Input::JUMP,
                "run" => Input::RUN,
                "dive" if !own_dive() => Input::DIVE,
                _ => {
                    let a = ac.borrow();
                    let Some(slot) = a.clients.values().find(|c| c.entity == EntityId(player)) else {
                        return Ok(false);
                    };
                    if !slot.first_person.made_control(&which) {
                        return Err(rt_err(format!(
                            "game.held: '{which}' is not a button that can be held; use \"primary\" (left mouse), \"secondary\" (right mouse), \"jump\", \"run\", \"dive\" or a control the game made with game.set_keys{{controls = ...}}"
                        )));
                    }
                    return Ok(slot.held.contains(&which));
                }
            };
            let a = ac.borrow();
            Ok(a.sim.buttons_of(EntityId(player)).is_some_and(|b| b & bit != 0))
        })?,
    )?;
    Ok(())
}
