//! What a figure does about the things round it, for scripts:
//! `game.reach`, `game.look_at`, `game.feet` (see [`voxel_sim::acting`]);
//! and how it is drawn: `game.set_model`, `game.bend`, `game.smear`,
//! `game.drawn` (see [`voxel_sim::drawn`]).

use std::cell::RefCell;

use glam::DVec3;
use mlua::{Function, Table, Value};
use voxel_api::session::act::{Actor, Cast, SimCast, act};
use voxel_net::core::CoreAccess;
use voxel_sim::acting::{Acting, Clock, Goal, Look, Reach};
use voxel_sim::drawn::{Drawn, MAX_BENDS, MAX_SMEARS, Shape, Smear};
use voxel_sim::{DT, EntityId};

use super::{ScriptRules, number, rt_err, vec3};

/// A missing millimetre is there.
const THERE: f64 = 0.002;

fn actor(a: &CoreAccess<'_>, id: u32, t: f64, what: &str) -> mlua::Result<Actor> {
    SimCast::new(a.session, a.sim, t)
        .actor(id)
        .ok_or_else(|| rt_err(format!("{what}: there is no entity {id}")))
}

/// The part of the rig of `me`, or what it has instead.
fn part(me: &Actor, id: u32, name: &str, what: &str) -> mlua::Result<usize> {
    let Some((rig, _)) = &me.figure else {
        return Err(rt_err(format!("{what}: entity {id} has no rig (game.rig sets one)")));
    };
    rig.part_index(name).ok_or_else(|| {
        let have: Vec<&str> = rig.parts.iter().map(|p| p.name.as_str()).collect();
        rt_err(format!("{what}: entity {id} has no part '{name}' (it has: {})", have.join(", ")))
    })
}

/// A place: {x, y, z}, an entity's id, or {entity =, part =, offset =}.
/// The last says whether the script named the very point.
fn goal(a: &CoreAccess<'_>, v: &Value, what: &str) -> mlua::Result<(Goal, bool)> {
    let id = |v: &Value| -> mlua::Result<u32> {
        let n = number(v);
        let id = if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n) {
            n as u32
        } else {
            u32::MAX
        };
        if a.sim.entities.contains_key(&EntityId(id)) {
            Ok(id)
        } else {
            Err(rt_err(format!("{what}: there is no entity {n}")))
        }
    };
    match v {
        Value::Integer(_) | Value::Number(_) => Ok((
            Goal {
                entity: Some(id(v)?),
                ..Default::default()
            },
            false,
        )),
        Value::Table(t) if t.contains_key("entity")? => {
            for p in t.pairs::<String, Value>() {
                let k = p?.0;
                if !["entity", "part", "offset"].contains(&k.as_str()) {
                    return Err(rt_err(format!("{what}: a target has entity, part and offset, not '{k}'")));
                }
            }
            let offset: Value = t.get("offset")?;
            let entity = id(&t.get("entity")?)?;
            let on: Option<String> = t.get("part")?;
            if let Some(p) = &on {
                part(&actor(a, entity, a.sim.tick as f64 * DT, what)?, entity, p, what)?;
            }
            let exact = !offset.is_nil();
            Ok((
                Goal {
                    entity: Some(entity),
                    part: on,
                    offset: if exact {
                        vec3(&offset, &format!("{what}: offset"))?.to_array()
                    } else {
                        [0.0; 3]
                    },
                },
                exact,
            ))
        }
        _ => Ok((
            Goal {
                offset: vec3(
                    v,
                    &format!("{what}: target (a position, an entity's id, or {{entity =, part =, offset =}})"),
                )?
                .to_array(),
                ..Default::default()
            },
            true,
        )),
    }
}

/// The numbers among the options, each with its range.
fn numbers<const N: usize>(t: &Option<Table>, what: &str, known: [(&str, f64, f64); N], other: &[&str]) -> mlua::Result<[Option<f64>; N]> {
    let mut out = [None; N];
    let Some(t) = t else { return Ok(out) };
    for p in t.pairs::<String, Value>() {
        let (k, v) = p?;
        match known.iter().position(|n| n.0 == k) {
            Some(i) => {
                let (name, lo, hi) = known[i];
                let n = number(&v);
                if !(lo..=hi).contains(&n) {
                    return Err(rt_err(format!("{what}: {name} is a number from {lo} to {hi}")));
                }
                out[i] = Some(n);
            }
            None if other.contains(&k.as_str()) => {}
            None => {
                let names: Vec<&str> = known.iter().map(|n| n.0).chain(other.iter().copied()).collect();
                return Err(rt_err(format!("{what}: there is no option '{k}' (it has: {})", names.join(", "))));
            }
        }
    }
    Ok(out)
}

fn acting<'e>(a: &'e mut CoreAccess<'_>, id: u32, what: &str) -> mlua::Result<&'e mut Acting> {
    let e = a.sim.entities.get_mut(&EntityId(id));
    let e = e.ok_or_else(|| rt_err(format!("{what}: there is no entity {id}")))?;
    Ok(e.acting.get_or_insert_default())
}

fn reach(
    this: &ScriptRules,
    a: &mut CoreAccess<'_>,
    (id, name, target, opts): (u32, String, Value, Option<Table>),
) -> mlua::Result<(bool, Option<f64>)> {
    const W: &str = "game.reach";
    let tick = a.sim.tick;
    let now = tick as f64 * DT;
    let me = this.untimed(|| actor(a, id, now, W))?;
    let end = part(&me, id, &name, W)?;
    let known = [
        ("from", 0.0, 600.0),
        ("hit", 0.0, 600.0),
        ("to", 0.0, 600.0),
        ("back", 0.0, 10.0),
        ("weight", 0.0, 1.0),
    ];
    let [from, hit, to, back, weight] = numbers(&opts, W, known, &["point", "limb"])?;
    if target.is_nil() {
        return Ok((acting(a, id, W)?.let_go(Some(&name), back, tick), None));
    }
    let (mut to_goal, exact) = goal(a, &target, W)?;
    let (mut point, mut top) = (None, None);
    if let Some(t) = &opts {
        let p: Value = t.get("point")?;
        if !p.is_nil() {
            point = Some(vec3(&p, &format!("{W}: point"))?);
        }
        top = t.get::<Option<String>>("limb")?;
        if let Some(l) = &top {
            part(&me, id, l, W)?;
        }
    }
    let rig = me.figure.as_ref().map(|f| f.0.clone()).expect("it has the part");
    let point = match point {
        Some(p) => p,
        None => this
            .untimed(|| a.session.part_end(&rig, end))
            .map_err(|e| rt_err(format!("{W}: {}", e.message)))?,
    };
    // Its seconds are those of the clip a script plays, if there is one.
    let e = &a.sim.entities[&EntityId(id)];
    let anim = e.anim.as_ref().filter(|n| rig.clips.contains_key(&n.clip));
    let clock = Clock {
        since: tick,
        at: anim.map_or(0.0, |n| n.time(tick)),
        speed: anim.map_or(1.0, |n| n.speed()),
    };
    // A blow says itself when it lands.
    let blow = anim.filter(|_| hit.is_none()).and_then(|n| {
        let events = &rig.clips[&n.clip].events;
        events.iter().find(|e| e.name == "hit" && e.t >= clock.at).map(|e| e.t)
    });
    let hit = hit.or(blow).unwrap_or(from.unwrap_or(clock.at) + 0.15);
    let from = from.unwrap_or((hit - 0.2).max(clock.at.min(hit)));
    let until = to.or(blow.map(|b| b + 0.08));
    if from > hit || until.is_some_and(|u| u < hit) {
        return Err(rt_err(format!(
            "{W}: from ({from:.2}), hit ({hit:.2}) and to ({}) must follow each other",
            until.map_or("none".into(), |u| format!("{u:.2}"))
        )));
    }
    let mut r = Reach {
        part: name,
        top,
        point: point.to_array(),
        to: Goal::default(),
        weight: weight.unwrap_or(1.0),
        clip: anim.is_some(),
        clock,
        from,
        hit,
        until,
        back: back.unwrap_or(0.2),
    };
    // Look ahead to the moment it is there: what does it touch, and does
    // it get that far?
    let gap = this.untimed(|| -> mlua::Result<f64> {
        let t = r.hit_time(now);
        let cast = SimCast::new(a.session, a.sim, t);
        let mut me = cast.actor(id).ok_or_else(|| rt_err(format!("{W}: there is no entity {id}")))?;
        let top = r.top.as_deref().and_then(|t| rig.part_index(t));
        let limb = rig.limb(end, top);
        if let Some(other) = to_goal.entity.filter(|_| !exact) {
            let from = me.joint(limb[0]);
            let them = cast.actor(other);
            let model = a.sim.entities.get(&EntityId(other)).and_then(|e| e.model.clone());
            let found = them.and_then(|o| a.session.surface_of(&o, model.as_deref(), to_goal.part.as_deref(), from));
            // Something without a model: its own place.
            to_goal = found.unwrap_or_else(|| to_goal.clone());
        }
        r.to = to_goal.clone();
        let mut only = me.acting.take().map(|b| *b).unwrap_or_default();
        only.reach = vec![Reach { weight: 1.0, ..r.clone() }];
        me.acting = Some(Box::new(only));
        act(&cast, &mut me, t, |_| {});
        let tip = me.on_joint(end, point);
        let goal = match r.to.entity {
            Some(e) => cast
                .actor(e)
                .and_then(|o| o.spot(r.to.part.as_deref(), DVec3::from_array(r.to.offset))),
            None => Some(DVec3::from_array(r.to.offset)),
        };
        Ok(goal.map_or(f64::INFINITY, |g| g.distance(tip)))
    })?;
    acting(a, id, W)?.reach(r, tick);
    Ok((gap <= THERE, Some(if gap <= THERE { 0.0 } else { gap })))
}

fn look_at(
    this: &ScriptRules,
    a: &mut CoreAccess<'_>,
    (id, name, target, opts): (u32, Option<String>, Value, Option<Table>),
) -> mlua::Result<bool> {
    const W: &str = "game.look_at";
    let tick = a.sim.tick;
    let me = this.untimed(|| actor(a, id, tick as f64 * DT, W))?;
    let name = name.unwrap_or_else(|| "head".into());
    part(&me, id, &name, W)?;
    let known = [("fade", 0.0, 10.0), ("weight", 0.0, 1.0), ("turn", 0.0, 180.0), ("tilt", 0.0, 90.0)];
    let [fade, weight, turn, tilt] = numbers(&opts, W, known, &[])?;
    if target.is_nil() {
        return Ok(acting(a, id, W)?.look_away(Some(&name), fade, tick));
    }
    let (mut to, exact) = goal(a, &target, W)?;
    if let Some(other) = to.entity.filter(|_| !exact && to.part.is_none()) {
        // Into its eyes, or at the middle of a thing.
        let e = &a.sim.entities[&EntityId(other)];
        let rig = e.rig.as_deref().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG));
        let rig = rig.and_then(|r| this.untimed(|| a.session.rig_shared(r)).ok());
        if rig.is_some_and(|r| r.part_index("head").is_some()) {
            to.part = Some("head".into());
        } else if e.rot.is_none()
            && let Some(m) = &e.model
            && let Ok((_, m, vs)) = this.untimed(|| a.session.prefab_object(m))
        {
            to.offset[1] = m.size().y as f64 * vs * 0.5;
        }
    }
    let l = Look {
        part: name,
        to,
        weight: weight.unwrap_or(1.0),
        turn: turn.unwrap_or(70.0),
        tilt: tilt.unwrap_or(45.0),
        since: tick,
        until: None,
        fade: fade.unwrap_or(0.3),
    };
    acting(a, id, W)?.look(l, tick);
    Ok(true)
}

fn drawn<'e>(a: &'e mut CoreAccess<'_>, id: u32, what: &str) -> mlua::Result<&'e mut Drawn> {
    let e = a.sim.entities.get_mut(&EntityId(id));
    let e = e.ok_or_else(|| rt_err(format!("{what}: there is no entity {id}")))?;
    Ok(e.drawn.get_or_insert_default())
}

/// Most colours one entity or attachment is drawn in.
const MAX_COLOURS: usize = 32;

/// `colors = {skin = "#8d5a3b", ...}` (or `colours`) from options, checked
/// against the colours `models` name. None: not given.
pub(super) fn colours_opt(
    a: &CoreAccess<'_>,
    opts: &Option<Table>,
    models: &[String],
    what: &str,
) -> mlua::Result<Option<voxel_sim::entity::Colours>> {
    let Some(t) = opts else { return Ok(None) };
    let v: Value = match t.get::<Value>("colors")? {
        Value::Nil => t.get("colours")?,
        v => v,
    };
    let t = match v {
        Value::Nil => return Ok(None),
        Value::Table(t) => t,
        _ => {
            return Err(rt_err(format!(
                "{what}: colors is a table of colour names and \"#rrggbb\": {{skin = \"#8d5a3b\"}}"
            )));
        }
    };
    colours_table(a, &t, models, what).map(Some)
}

/// A table of colour names and "#rrggbb", checked against `models`.
pub(super) fn colours_table(a: &CoreAccess<'_>, t: &Table, models: &[String], what: &str) -> mlua::Result<voxel_sim::entity::Colours> {
    let mut out = voxel_sim::entity::Colours::new();
    for p in t.pairs::<Value, Value>() {
        let (k, v) = p?;
        let (Value::String(k), Value::String(v)) = (&k, &v) else {
            return Err(rt_err(format!(
                "{what}: colors is a table of colour names and \"#rrggbb\": {{skin = \"#8d5a3b\"}}"
            )));
        };
        let (k, v) = (k.to_str()?.to_string(), v.to_str()?.to_lowercase());
        let hex = v
            .strip_prefix('#')
            .filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()));
        if hex.is_none() {
            return Err(rt_err(format!("{what}: colour '{k}' must be \"#rrggbb\", not \"{v}\"")));
        }
        out.insert(k, v);
    }
    if out.len() > MAX_COLOURS {
        return Err(rt_err(format!("{what}: at most {MAX_COLOURS} colours")));
    }
    if out.is_empty() {
        return Ok(out);
    }
    let mut names: Vec<String> = models.iter().flat_map(|m| a.session.prefab_colours(m)).map(|c| c.name).collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Err(rt_err(format!(
            "{what}: {} names no colours: models written in Clay name theirs (`color skin #c98b6b`); one saved with an older engine names them once it is written again (model_write)",
            models.first().map_or("its model".to_string(), |m| format!("model '{m}'"))
        )));
    }
    if let Some(k) = out.keys().find(|k| !names.contains(k)) {
        return Err(rt_err(format!(
            "{what}: the model names no colour '{k}' (it names: {})",
            names.join(", ")
        )));
    }
    Ok(out)
}

/// The models entity `id` is drawn with: its own, or its rig's parts.
pub(super) fn models_of(this: &ScriptRules, a: &CoreAccess<'_>, id: u32) -> Vec<String> {
    let Some(e) = a.sim.entities.get(&EntityId(id)) else {
        return Vec::new();
    };
    let rig = e.rig.clone().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG.to_string()));
    match rig {
        Some(r) => this
            .untimed(|| a.session.rig_drawn(&r, e.drawn.as_deref()))
            .map(|rig| rig.parts.iter().filter(|p| !p.model.is_empty()).map(|p| p.model.clone()).collect())
            .unwrap_or_default(),
        None => e.model.iter().cloned().collect(),
    }
}

fn set_model(this: &ScriptRules, a: &mut CoreAccess<'_>, (id, name, opts): (u32, Option<String>, Option<Table>)) -> mlua::Result<()> {
    const W: &str = "game.set_model";
    let say = |e: voxel_api::error::ApiError| rt_err(format!("{W}: {}", e.message));
    let e = a.sim.entities.get(&EntityId(id));
    let e = e.ok_or_else(|| rt_err(format!("{W}: there is no entity {id}")))?;
    let rig = e.rig.clone().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG.to_string()));
    let mut new = e.drawn.as_deref().cloned().unwrap_or_default();
    numbers(&opts, W, [], &["parts", "colors", "colours"])?;
    let parts: Option<Vec<String>> = match &opts {
        Some(t) => t.get("parts")?,
        None => None,
    };
    let Some(rig) = rig else {
        if parts.is_some() {
            return Err(rt_err(format!("{W}: entity {id} has no rig, so it has no parts")));
        }
        if let Some(n) = &name {
            this.untimed(|| a.session.prefab_object(n)).map_err(say)?;
        }
        let colours = colours_opt(a, &opts, &name.iter().cloned().collect::<Vec<_>>(), W)?;
        let e = a.sim.entities.get_mut(&EntityId(id)).expect("seen above");
        e.model = name;
        if let Some(c) = colours {
            e.colours = c;
        }
        return Ok(());
    };
    match (&name, parts) {
        (_, Some(parts)) => {
            for p in parts {
                match &name {
                    Some(n) => drop(new.parts.insert(p, n.clone())),
                    None => drop(new.parts.remove(&p)),
                }
            }
        }
        (Some(n), None) => new.model = (*n != rig).then(|| n.clone()),
        (None, None) => {
            new.model = None;
            new.parts.clear();
        }
    }
    let rig = this.untimed(|| a.session.rig_drawn(&rig, Some(&new))).map_err(|e| {
        let more = "; a body is a rig of its own: a model written with model_write that has the same part names";
        rt_err(format!("{W}: {}{more}", e.message))
    })?;
    if !rig.layers.is_empty() && !rig.smooth.as_ref().is_some_and(|s| s.starts_with("clay/")) {
        return Err(rt_err(format!(
            "{W}: single parts can only be changed on models written in Clay without `person`; change the whole body instead"
        )));
    }
    let models: Vec<String> = rig.parts.iter().filter(|p| !p.model.is_empty()).map(|p| p.model.clone()).collect();
    let colours = colours_opt(a, &opts, &models, W)?;
    *drawn(a, id, W)? = new;
    if let Some(c) = colours {
        a.sim.entities.get_mut(&EntityId(id)).expect("seen above").colours = c;
    }
    Ok(())
}

fn bend(this: &ScriptRules, a: &mut CoreAccess<'_>, (id, name, opts): (u32, String, Option<Table>)) -> mlua::Result<()> {
    const W: &str = "game.bend";
    let tick = a.sim.tick;
    let me = this.untimed(|| actor(a, id, tick as f64 * DT, W))?;
    part(&me, id, &name, W)?;
    let [fade] = numbers(&opts, W, [("fade", 0.0, 10.0)], &["turn", "shift", "size"])?;
    let mut to = Shape::default();
    if let Some(t) = &opts {
        for (k, slot, most) in [
            ("turn", &mut to.turn, 360.0),
            ("shift", &mut to.shift, 10.0),
            ("size", &mut to.size, 10.0),
        ] {
            let v: Value = t.get(k)?;
            *slot = match v {
                Value::Nil => continue,
                Value::Integer(_) | Value::Number(_) if k == "size" => [number(&v); 3],
                v => vec3(&v, &format!("{W}: {k}"))?.to_array(),
            };
            let least = if k == "size" { 0.0 } else { -most };
            if !slot.iter().all(|v| (least..=most).contains(v)) {
                return Err(rt_err(format!("{W}: {k} goes from {least} to {most}")));
            }
        }
    }
    let d = drawn(a, id, W)?;
    if d.bends.len() >= MAX_BENDS && !d.bends.iter().any(|b| b.part == name) {
        return Err(rt_err(format!("{W}: at most {MAX_BENDS} parts of a figure are bent at once")));
    }
    d.bend(&name, to, fade.unwrap_or(0.1), tick);
    Ok(())
}

fn smear(this: &ScriptRules, a: &mut CoreAccess<'_>, (id, opts): (u32, Option<Table>)) -> mlua::Result<()> {
    const W: &str = "game.smear";
    let now = a.sim.tick as f64 * DT;
    let me = this.untimed(|| actor(a, id, now, W))?;
    if me.figure.is_none() {
        return Err(rt_err(format!("{W}: entity {id} has no rig (game.rig sets one)")));
    }
    let [by, seconds] = numbers(&opts, W, [("by", 0.2, 5.0), ("seconds", 0.0, 1.0)], &["part", "along"])?;
    let name: Option<String> = opts.as_ref().map(|t| t.get("part")).transpose()?.flatten();
    let which = name.as_ref().map(|n| part(&me, id, n, W)).transpose()?;
    let along: Value = opts.as_ref().map_or(Ok(Value::Nil), |t| t.get("along"))?;
    let turned = glam::DQuat::from_rotation_y(me.yaw.to_radians());
    let way = if along.is_nil() {
        // The way it goes, and a limb the way it swings.
        let vel = a.sim.entities[&EntityId(id)]
            .character
            .map_or(DVec3::ZERO, |c| DVec3::from_array(c.vel));
        let swing = which.map_or(DVec3::ZERO, |i| {
            this.untimed(|| {
                let end = |t: f64| {
                    let (rig, local) = SimCast::new(a.session, a.sim, t).actor(id)?.figure?;
                    Some(rig.pose(&local)[i].centre)
                };
                end(now + DT).zip(end(now - DT)).map_or(DVec3::ZERO, |(b, a)| (b - a) / (2.0 * DT))
            })
        });
        turned * vel + swing
    } else {
        turned * vec3(&along, &format!("{W}: along"))?
    };
    let Some(way) = way.try_normalize().filter(|w| w.is_finite()) else {
        return Err(rt_err(format!(
            "{W}: it does not move now, so say which way: along = {{x = 0, y = 1, z = 0}}"
        )));
    };
    let d = drawn(a, id, W)?;
    if d.smears.len() >= MAX_SMEARS {
        d.smears.remove(0);
    }
    d.smears.push(Smear {
        part: name,
        along: way.to_array(),
        by: by.unwrap_or(1.5),
        since: (now / DT).round() as u64,
        seconds: seconds.unwrap_or(2.0 * DT),
    });
    Ok(())
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set("reach", scope.create_function(move |_, x| reach(this, &mut ac.borrow_mut(), x))?)?;
    set(
        "look_at",
        scope.create_function(move |_, x| look_at(this, &mut ac.borrow_mut(), x))?,
    )?;
    set(
        "set_model",
        scope.create_function(move |_, x| set_model(this, &mut ac.borrow_mut(), x))?,
    )?;
    set(
        "set_colors",
        scope.create_function(move |_, (id, colours): (u32, Option<Table>)| {
            const W: &str = "game.set_colors";
            let mut a = ac.borrow_mut();
            if !a.sim.entities.contains_key(&EntityId(id)) {
                return Err(rt_err(format!("{W}: there is no entity {id}")));
            }
            let models = models_of(this, &a, id);
            let c = match colours {
                Some(t) => colours_table(&a, &t, &models, W)?,
                None => Default::default(),
            };
            a.sim.entities.get_mut(&EntityId(id)).expect("checked above").colours = c;
            Ok(())
        })?,
    )?;
    set(
        "colors",
        scope.create_function(move |lua, id: u32| {
            let a = ac.borrow();
            let Some(e) = a.sim.entities.get(&EntityId(id)) else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            for (k, v) in &e.colours {
                t.set(k.as_str(), v.as_str())?;
            }
            Ok(Value::Table(t))
        })?,
    )?;
    set(
        "color_names",
        scope.create_function(move |lua, model: String| {
            let a = ac.borrow();
            let t = lua.create_table()?;
            for c in a.session.prefab_colours(&model) {
                t.set(c.name, c.color)?;
            }
            Ok(t)
        })?,
    )?;
    set("bend", scope.create_function(move |_, x| bend(this, &mut ac.borrow_mut(), x))?)?;
    set("smear", scope.create_function(move |_, x| smear(this, &mut ac.borrow_mut(), x))?)?;
    set(
        "drawn",
        scope.create_function(move |_, (id, rate): (u32, Option<f64>)| {
            const W: &str = "game.drawn";
            if rate.is_some_and(|r| !(1.0..=60.0).contains(&r)) {
                return Err(rt_err(format!("{W}: drawings a second go from 1 to 60 (nil: every picture)")));
            }
            drawn(&mut ac.borrow_mut(), id, W)?.rate = rate;
            Ok(())
        })?,
    )?;
    set(
        "feet",
        scope.create_function(move |_, (id, on, opts): (u32, Option<bool>, Option<Table>)| {
            const W: &str = "game.feet";
            let mut a = ac.borrow_mut();
            let [step] = numbers(&opts, W, [("step", 0.02, 2.0)], &[])?;
            let on = on.unwrap_or(true);
            if on {
                let me = this.untimed(|| actor(&a, id, a.sim.tick as f64 * DT, W))?;
                if me.figure.as_ref().is_none_or(|(r, _)| r.feet().is_empty()) {
                    return Err(rt_err(format!(
                        "{W}: entity {id} has no feet: no parts named foot, paw or hoof (foot_l, paw_fr), and no limbs that touch the ground"
                    )));
                }
            }
            acting(&mut a, id, W)?.feet = on.then(|| step.unwrap_or(0.35));
            Ok(())
        })?,
    )?;
    Ok(())
}
