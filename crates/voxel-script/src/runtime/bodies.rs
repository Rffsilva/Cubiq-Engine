//! Physics bodies and joints, for scripts: giving things a body
//! (`game.set_body`), joining them (`game.joint`), driving the joints
//! (`game.set_joint`) and pushing (`game.push`, `game.impulse`).

use std::cell::RefCell;

use glam::DVec3;
use mlua::{Function, Lua, LuaSerdeExt, Table, Value};
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use voxel_net::bodies::BodySpec;
use voxel_net::core::CoreAccess;
use voxel_sim::body::{Body, Push};
use voxel_sim::joint::MAX_JOINTS;
use voxel_sim::{EntityId, JointKind, JointSpec, Motor, TICK_HZ, exact};

use super::{ScriptRules, pos_table, rt_err, vec3};

/// Steady pushes on one body.
const MAX_PUSHES: usize = 16;

/// A Luau table as JSON: `{x = 1, y = 2, z = 3}` becomes a list, and whole
/// numbers stay whole.
pub(super) fn json(v: &Value, what: &str, depth: usize) -> mlua::Result<Json> {
    Ok(match v {
        Value::Nil => Json::Null,
        Value::Boolean(b) => Json::Bool(*b),
        Value::Integer(i) => (*i).into(),
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => (*n as i64).into(),
        Value::Number(n) => serde_json::Number::from_f64(*n)
            .map(Json::Number)
            .ok_or_else(|| rt_err(format!("{what}: numbers must be finite")))?,
        Value::String(s) => s.to_str()?.to_string().into(),
        Value::Vector(_) => list(vec3(v, what)?),
        Value::Table(t) if depth > 0 => {
            if t.contains_key("x")? && t.contains_key("z")? && !t.contains_key(1)? {
                return Ok(list(vec3(v, what)?));
            }
            let n = t.raw_len();
            if n > 0 {
                (1..=n).map(|i| json(&t.raw_get(i)?, what, depth - 1)).collect::<mlua::Result<_>>()?
            } else {
                let mut m = serde_json::Map::new();
                for pair in t.clone().pairs::<String, Value>() {
                    let (k, v) = pair?;
                    let v = json(&v, &format!("{what}: {k}"), depth - 1)?;
                    m.insert(k, v);
                }
                Json::Object(m)
            }
        }
        _ => return Err(rt_err(format!("{what} must be numbers, text or tables of them"))),
    })
}

fn list(p: DVec3) -> Json {
    p.to_array().to_vec().into()
}

/// A Luau table read as `T`, whose fields and errors are the same as in
/// tools.
pub(super) fn read<T: DeserializeOwned>(v: &Value, what: &str) -> mlua::Result<T> {
    serde_json::from_value(json(v, what, 6)?).map_err(|e| rt_err(format!("{what}: {e}")))
}

pub(super) fn body_of<'a>(a: &'a mut CoreAccess<'_>, id: u32, what: &str) -> mlua::Result<&'a mut Body> {
    a.sim
        .entities
        .get_mut(&EntityId(id))
        .ok_or_else(|| rt_err(format!("{what}: there is no entity {id}")))?
        .body
        .as_deref_mut()
        .ok_or_else(|| rt_err(format!("{what}: entity {id} has no physics body; give it one with game.set_body({id})")))
}

fn joint_table(lua: &Lua, a: &CoreAccess<'_>, id: u32) -> mlua::Result<Option<Table>> {
    let Some(j) = a.sim.joints.get(&id) else { return Ok(None) };
    let t = lua.create_table()?;
    t.raw_set("id", id)?;
    t.raw_set("name", j.spec.name.as_str())?;
    t.raw_set("kind", j.spec.kind.name())?;
    t.raw_set("a", j.spec.a)?;
    t.raw_set("b", j.spec.b)?;
    match j.spec.kind {
        JointKind::Rope => {
            t.raw_set("length", j.length)?;
            t.raw_set("apart", j.now)?;
            t.raw_set("taut", j.now > j.length - 0.02)?;
        }
        JointKind::Spring => {
            t.raw_set("length", j.length)?;
            t.raw_set("apart", j.now)?;
        }
        JointKind::Slider => t.raw_set("place", j.now)?,
        JointKind::Fixed => {}
        JointKind::Hinge | JointKind::Ball => t.raw_set("angle", j.now)?,
    }
    t.raw_set("speed", j.speed)?;
    t.raw_set("pull", j.pull)?;
    if let Some([x, y]) = a.sim.joint_ends(id) {
        t.raw_set("at", pos_table(lua, x.to_array())?)?;
        t.raw_set("to", pos_table(lua, y.to_array())?)?;
    }
    Ok(Some(t))
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "set_body",
        scope.create_function(move |_, (id, spec): (u32, Value)| {
            const W: &str = "game.set_body";
            let mut a = ac.borrow_mut();
            if let Value::Boolean(false) = spec {
                let e = a
                    .sim
                    .entities
                    .get_mut(&EntityId(id))
                    .ok_or_else(|| rt_err(format!("{W}: there is no entity {id}")))?;
                if let Some(b) = e.body.take()
                    && e.rig.is_none()
                {
                    // It stands where it lay, upright.
                    let h = e.size.map_or(0.0, |s| s[1]);
                    e.pos[1] -= h * 0.5;
                    e.yaw = exact::heading(b.rot).0;
                    e.rot = None;
                }
                return Ok(None);
            }
            let spec = match spec {
                Value::Nil | Value::Boolean(true) => BodySpec::default(),
                v => match json(&v, W, 6)? {
                    Json::Object(m) if m.is_empty() => BodySpec::default(),
                    v => BodySpec::read(&v).map_err(|e| rt_err(format!("{W}: {e}")))?,
                },
            };
            this.untimed(|| a.set_body(EntityId(id), &spec))
                .map(Some)
                .map_err(|e| rt_err(format!("{W}: {e}")))
        })?,
    )?;
    set(
        "body",
        scope.create_function(move |lua, id: u32| {
            let a = ac.borrow();
            let Some(b) = a.sim.entities.get(&EntityId(id)).and_then(|e| e.body.as_deref()) else {
                return Ok(None);
            };
            let t = lua.create_table()?;
            let (yaw, lean) = exact::heading(b.rot);
            t.raw_set("mass", b.mass())?;
            t.raw_set("velocity", pos_table(lua, b.vel.to_array())?)?;
            t.raw_set("speed", b.vel.length())?;
            t.raw_set("spin", pos_table(lua, (b.ang * 180.0 / std::f64::consts::PI).to_array())?)?;
            t.raw_set("yaw", yaw)?;
            t.raw_set("lean", lean)?;
            t.raw_set("up", pos_table(lua, (b.rot * DVec3::Y).to_array())?)?;
            t.raw_set("centre", pos_table(lua, (b.pos + b.rot * b.com).to_array())?)?;
            t.raw_set("resting", b.sleeping)?;
            t.raw_set("fixed", b.fixed)?;
            t.raw_set("wet", b.wet)?;
            Ok(Some(t))
        })?,
    )?;
    set(
        "joint",
        scope.create_function(move |_, spec: Table| {
            let spec: JointSpec = read(&Value::Table(spec), "game.joint")?;
            let mut a = ac.borrow_mut();
            this.untimed(|| a.join(spec)).map_err(|e| rt_err(format!("game.joint: {e}")))
        })?,
    )?;
    set(
        "set_joint",
        scope.create_function(move |_, (id, change): (u32, Table)| {
            const W: &str = "game.set_joint";
            let mut to = Vec::new();
            for pair in change.pairs::<String, Value>() {
                let (k, v) = pair?;
                let none = matches!(v, Value::Boolean(false));
                let f = format!("{W}: {k}");
                let number = |v: &Value| if none { Ok(None) } else { read::<f64>(v, &f).map(Some) };
                let change: Box<dyn FnOnce(&mut JointSpec)> = match k.as_str() {
                    "motor" => {
                        let m: Option<Motor> = if none { None } else { Some(read(&v, &f)?) };
                        Box::new(move |s| s.motor = m)
                    }
                    "limits" => {
                        let l: Option<[f64; 2]> = if none { None } else { Some(read(&v, &f)?) };
                        Box::new(move |s| s.limits = l)
                    }
                    "length" => {
                        let l = number(&v)?;
                        Box::new(move |s| s.length = l)
                    }
                    "strength" => {
                        let l = number(&v)?;
                        Box::new(move |s| s.strength = l)
                    }
                    "friction" => {
                        let l = number(&v)?;
                        Box::new(move |s| s.friction = l.unwrap_or(0.0))
                    }
                    "stiffness" => {
                        let l = number(&v)?;
                        Box::new(move |s| s.stiffness = l)
                    }
                    "damping" => {
                        let l = number(&v)?;
                        Box::new(move |s| s.damping = l)
                    }
                    _ => {
                        return Err(rt_err(format!(
                            "{W}: unknown setting '{k}'; it takes motor, limits, length, strength, friction, stiffness and damping (false takes one away)"
                        )));
                    }
                };
                to.push(change);
            }
            let mut a = ac.borrow_mut();
            a.sim
                .set_joint(id, |s| to.into_iter().for_each(|c| c(s)))
                .map_err(|e| rt_err(format!("{W}: {e}")))
        })?,
    )?;
    set(
        "joint_info",
        scope.create_function(move |lua, id: u32| joint_table(lua, &ac.borrow(), id))?,
    )?;
    set(
        "joints",
        scope.create_function(move |lua, id: Option<u32>| {
            let a = ac.borrow();
            let of = |j: &&u32| {
                let s = &a.sim.joints[*j].spec;
                id.is_none_or(|id| s.a == id || s.b == Some(id))
            };
            lua.create_sequence_from(a.sim.joints.keys().filter(of).copied().take(MAX_JOINTS))
        })?,
    )?;
    set(
        "remove_joint",
        scope.create_function(move |_, id: u32| Ok(ac.borrow_mut().sim.remove_joint(id)))?,
    )?;
    set(
        "push",
        scope.create_function(move |_, (id, name, how): (u32, String, Option<Table>)| {
            const W: &str = "game.push";
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct How {
                #[serde(default)]
                force: [f64; 3],
                #[serde(default)]
                torque: [f64; 3],
                at: Option<[f64; 3]>,
                #[serde(default)]
                own: bool,
                seconds: Option<f64>,
            }
            let how: Option<How> = how
                .map(|t| read(&Value::Table(t), &format!("{W} (it takes force, torque, at, own and seconds)")))
                .transpose()?;
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            let foot = a.foot_of(EntityId(id));
            let b = body_of(&mut a, id, W)?;
            b.pushes.retain(|p| p.name != name);
            let Some(h) = how else { return Ok(()) };
            let [force, torque] = [h.force, h.torque].map(DVec3::from_array);
            if !force.is_finite() || !torque.is_finite() || force.length() > 1e9 || torque.length() > 1e9 {
                return Err(rt_err(format!("{W}: force and torque must be at most 1e9 newtons long")));
            }
            if b.pushes.len() >= MAX_PUSHES {
                return Err(rt_err(format!("{W}: at most {MAX_PUSHES} pushes with different names on one body")));
            }
            if h.seconds.is_some_and(|s| !(s > 0.0 && s <= 86400.0)) {
                return Err(rt_err(format!("{W}: seconds must be above 0 and at most 86400")));
            }
            b.make_exact();
            b.wake();
            b.pushes.push(Push {
                name,
                force,
                torque,
                at: h.at.map(|p| foot + DVec3::from_array(p)),
                own: h.own,
                until: h.seconds.map(|s| tick + (s * TICK_HZ as f64).round().max(1.0) as u64),
            });
            Ok(())
        })?,
    )?;
    set(
        "set_velocity",
        scope.create_function(move |_, (id, vel, spin): (u32, Value, Value)| {
            const W: &str = "game.set_velocity";
            let mut a = ac.borrow_mut();
            let b = body_of(&mut a, id, W)?;
            b.wake();
            if !vel.is_nil() {
                b.vel = vec3(&vel, &format!("{W}: velocity"))?;
            }
            if !spin.is_nil() {
                b.ang = vec3(&spin, &format!("{W}: spin"))? * std::f64::consts::PI / 180.0;
            }
            Ok(())
        })?,
    )?;
    set(
        "set_physics",
        scope.create_function(move |lua, how: Option<Table>| {
            const W: &str = "game.set_physics";
            let mut a = ac.borrow_mut();
            let mut p = a.sim.physics;
            if let Some(t) = how {
                for pair in t.pairs::<String, f64>() {
                    let (k, v) = pair?;
                    let within = |lo: f64, hi: f64| {
                        if (lo..=hi).contains(&v) {
                            Ok(v)
                        } else {
                            Err(rt_err(format!("{W}: {k} must be a number from {lo} to {hi}")))
                        }
                    };
                    match k.as_str() {
                        "gravity" => p.gravity = within(-100.0, 100.0)?,
                        "steps" => p.steps = within(2.0, 32.0)?.round() as u32,
                        "max_speed" => p.max_speed = within(1.0, 500.0)?,
                        "person" => p.person = within(0.0, 10_000.0)?,
                        "push" => p.push = within(0.0, 1e6)?,
                        _ => {
                            return Err(rt_err(format!("{W}: unknown setting '{k}'; it takes gravity, steps, max_speed, person and push")));
                        }
                    }
                }
                a.sim.physics = p;
                for e in a.sim.entities.values_mut() {
                    if let Some(b) = &mut e.body {
                        b.wake();
                    }
                }
            }
            lua.to_value(&serde_json::json!({"gravity": p.gravity, "steps": p.steps, "max_speed": p.max_speed, "person": p.person, "push": p.push}))
        })?,
    )?;
    Ok(())
}
