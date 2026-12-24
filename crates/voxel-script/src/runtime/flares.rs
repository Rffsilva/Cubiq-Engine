//! Visual effects written in Flare, for scripts: `game.flare`,
//! `game.flare_stop` and `game.flare_set`.

use std::cell::RefCell;
use std::collections::BTreeMap;

use mlua::{Function, Table, Value};
use voxel_api::flare_run::{Body, Cue, SCALE, SetOn, Target, colour};
use voxel_net::core::CoreAccess;
use voxel_sim::{EntityId, TICK_HZ};

use super::{ScriptRules, rt_err, vec3};

const W: &str = "game.flare";

/// An entity's id, if that is what `v` is.
fn entity(a: &CoreAccess<'_>, v: &Value, what: &str) -> mlua::Result<Option<u32>> {
    let id = match v {
        Value::Integer(i) => *i,
        Value::Number(n) if n.fract() == 0.0 => *n as i64,
        _ => return Ok(None),
    };
    match u32::try_from(id) {
        Ok(id) if a.sim.entities.contains_key(&EntityId(id)) => Ok(Some(id)),
        _ => Err(rt_err(format!("{what}: there is no entity {id}"))),
    }
}

fn color(v: &Value, what: &str) -> mlua::Result<String> {
    let s = match v {
        Value::String(s) => s.to_str()?.to_string(),
        _ => String::new(),
    };
    if colour(&s).is_none() {
        return Err(rt_err(format!("{what} must be \"#rrggbb\"")));
    }
    Ok(if s.starts_with('#') { s } else { format!("#{s}") })
}

fn colors(v: &Value, what: &str) -> mlua::Result<BTreeMap<String, String>> {
    let Value::Table(t) = v else {
        return Err(rt_err(format!(
            "{what}: colors must be a table like {{main = \"#ff8020\"}} (the names the effect gives its colours)"
        )));
    };
    let mut out = BTreeMap::new();
    for p in t.pairs::<String, Value>() {
        let (k, v) = p?;
        let c = color(&v, &format!("{what}: colors.{k}"))?;
        out.insert(k, c);
    }
    if out.len() > 16 {
        return Err(rt_err(format!("{what}: at most 16 colors")));
    }
    Ok(out)
}

/// The rig of an entity has `part`, or it carries something of that name.
fn check_part(a: &CoreAccess<'_>, id: u32, part: &str) -> mlua::Result<()> {
    let Some(e) = a.sim.entities.get(&EntityId(id)) else {
        return Ok(());
    };
    let rig = e.rig.as_deref().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG));
    let Some(rig) = rig.and_then(|r| a.session.rig_get(r).ok()) else {
        return Err(rt_err(format!(
            "{W}: entity {id} has no rig, so it has no part '{part}'; leave part out"
        )));
    };
    let body = Body::posed(&rig, &rig.rest(), e.pos(), 0.0, 1.0, &e.attached, |_| None);
    if body.has(part) {
        return Ok(());
    }
    Err(rt_err(format!(
        "{W}: entity {id} has no part '{part}' (parts and things it carries: {})",
        body.names().join(", ")
    )))
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "flare",
        scope.create_function(move |_, (name, at, t): (String, Value, Option<Table>)| {
            let mut a = ac.borrow_mut();
            let flare = a.session.flare(&name).map_err(|e| {
                rt_err(format!(
                    "{W}: {}{}",
                    e.message,
                    e.hint.map(|h| format!(" ({h})")).unwrap_or_default()
                ))
            })?;
            let on = entity(&a, &at, W)?;
            let pos = match on {
                Some(id) => a.sim.entities[&EntityId(id)].pos(),
                None => vec3(&at, "game.flare: where")?,
            };
            let start = a.sim.tick;
            let mut cue = Cue {
                id: 0,
                name,
                start,
                pos: pos.to_array(),
                entity: on,
                ..Default::default()
            };
            for pair in t.iter().flat_map(|t| t.pairs::<String, Value>()) {
                let (k, v) = pair?;
                let num = |lo: f64, hi: f64| match v {
                    Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(n as f64),
                    Value::Number(n) if (lo..=hi).contains(&n) => Ok(n),
                    _ => Err(rt_err(format!("{W}: {k} must be a number from {lo} to {hi}"))),
                };
                match k.as_str() {
                    "target" => {
                        cue.target = Some(match entity(&a, &v, "game.flare: target")? {
                            Some(e) => Target::Entity(e),
                            None => Target::Pos(vec3(&v, "game.flare: target")?.to_array()),
                        })
                    }
                    "part" => {
                        let Value::String(s) = &v else {
                            return Err(rt_err(format!("{W}: part must be a name such as \"hand_r\"")));
                        };
                        cue.part = Some(s.to_str()?.to_string());
                    }
                    "target_part" => {
                        let Value::String(s) = &v else {
                            return Err(rt_err(format!("{W}: target_part must be a name such as \"head\"")));
                        };
                        cue.target_part = Some(s.to_str()?.to_string());
                    }
                    "offset" => cue.offset = Some(vec3(&v, "game.flare: offset")?.to_array()),
                    "with" => {
                        let Value::Table(t) = &v else {
                            return Err(rt_err(format!("{W}: with must be a list of entity ids, {{a, b}}")));
                        };
                        for e in t.sequence_values::<Value>() {
                            let e = entity(&a, &e?, "game.flare: with")?;
                            cue.with
                                .push(e.ok_or_else(|| rt_err(format!("{W}: with must be a list of entity ids, {{a, b}}")))?);
                        }
                        if cue.with.len() > 64 {
                            return Err(rt_err(format!("{W}: at most 64 entities in with")));
                        }
                    }
                    "dir" if matches!(&v, Value::String(s) if s.as_bytes() == b"part") => cue.aims = true,
                    "dir" => {
                        let d = vec3(&v, "game.flare: dir")?;
                        if d.length() < 1e-6 {
                            return Err(rt_err(format!("{W}: dir must not be zero")));
                        }
                        cue.dir = Some(d.normalize().to_array());
                    }
                    "scale" => cue.scale = Some(num(SCALE[0], SCALE[1])?),
                    "color" | "colour" => {
                        cue.colors.insert("main".into(), color(&v, &format!("{W}: {k}"))?);
                    }
                    "colors" | "colours" => cue.colors.extend(colors(&v, W)?),
                    "seconds" => cue.stop = Some(start + (num(0.0, 3600.0)? * TICK_HZ as f64).round() as u64),
                    "player" => {
                        let p = entity(&a, &v, "game.flare: player")?;
                        cue.player = Some(p.ok_or_else(|| rt_err(format!("{W}: player must be a player's id")))?);
                    }
                    _ => {
                        return Err(rt_err(format!(
                            "{W}: unknown option '{k}' (options: part, offset, target, target_part, dir, with, scale, color, colors, seconds, player)"
                        )));
                    }
                }
            }
            match (&cue.part, on) {
                (Some(p), Some(id)) => check_part(&a, id, p)?,
                (Some(_), None) => return Err(rt_err(format!("{W}: part needs an entity's id as where, not a place"))),
                _ => {}
            }
            if cue.aims && cue.part.is_none() {
                return Err(rt_err(format!("{W}: dir = \"part\" needs a part: part = \"head\"")));
            }
            let foe = match cue.target {
                Some(Target::Entity(e)) => Some(e),
                _ => None,
            };
            match (&cue.target_part, foe) {
                (Some(p), Some(e)) => check_part(&a, e, p)?,
                (Some(_), None) => return Err(rt_err(format!("{W}: target_part needs an entity's id as target"))),
                _ => {}
            }
            // Parts of the target the effect itself names.
            if let Some(e) = foe {
                for l in &flare.lines {
                    for n in [&l.on, &l.to] {
                        if let Some(p) = n.strip_prefix("target.") {
                            check_part(&a, e, p)?;
                        }
                    }
                }
            }
            a.flares
                .start(cue, flare.seconds, flare.loops)
                .map_err(|e| rt_err(format!("{W}: {e}")))
        })?,
    )?;
    set(
        "flare_stop",
        scope.create_function(move |_, id: u32| {
            let mut a = ac.borrow_mut();
            let tick = a.sim.tick;
            Ok(a.flares.stop(id, tick))
        })?,
    )?;
    set(
        "flare_set",
        scope.create_function(move |_, (id, name, t): (Value, Option<String>, Option<Table>)| {
            const W: &str = "game.flare_set";
            let mut a = ac.borrow_mut();
            let Some(id) = entity(&a, &id, W)? else {
                return Err(rt_err(format!("{W}: the first argument is an entity's id")));
            };
            let on = match name {
                None => None,
                Some(set) => {
                    a.session.flare_set(&set).map_err(|e| {
                        rt_err(format!(
                            "{W}: {}{}",
                            e.message,
                            e.hint.map(|h| format!(" ({h})")).unwrap_or_default()
                        ))
                    })?;
                    let mut on = SetOn {
                        entity: id,
                        set,
                        colors: BTreeMap::new(),
                    };
                    for pair in t.iter().flat_map(|t| t.pairs::<String, Value>()) {
                        let (k, v) = pair?;
                        match k.as_str() {
                            "colors" | "colours" => on.colors.extend(colors(&v, W)?),
                            "color" | "colour" => {
                                on.colors.insert("main".into(), color(&v, &format!("{W}: {k}"))?);
                            }
                            _ => return Err(rt_err(format!("{W}: unknown option '{k}' (options: color, colors)"))),
                        }
                    }
                    Some(on)
                }
            };
            a.flares.set(id, on).map_err(|e| rt_err(format!("{W}: {e}")))
        })?,
    )?;
    Ok(())
}
