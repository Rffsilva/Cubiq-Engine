//! Marks over the world, for scripts: name labels (`game.label`), rising
//! text such as damage numbers (`game.float_text`), beams (`game.beam`),
//! rings (`game.ring`), lights (`game.light`), removing one (`game.unmark`), and particle effects
//! that follow an entity (`game.effect` with an entity and `seconds`).

use std::cell::RefCell;

use glam::DVec3;
use mlua::{Function, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_net::marks::{Anchor, Follow, Mark, MarkKind, parse_color};
use voxel_sim::{EntityId, TICK_HZ};

use super::{ScriptRules, rt_err, vec3};

/// Where: an entity id (with `offset` metres above its feet) or a place.
fn anchor(a: &CoreAccess<'_>, v: &Value, offset: DVec3, what: &str) -> mlua::Result<Anchor> {
    match v {
        Value::Integer(id) => {
            let id = u32::try_from(*id).map_err(|_| rt_err(format!("{what}: no entity {id}")))?;
            if !a.sim.entities.contains_key(&EntityId(id)) {
                return Err(rt_err(format!("{what}: there is no entity {id}")));
            }
            Ok(Anchor::on(id, offset))
        }
        Value::Number(n) if n.fract() == 0.0 => anchor(a, &Value::Integer(*n as i64), offset, what),
        v => Ok(Anchor::at(vec3(v, what)? + offset)),
    }
}

/// How tall an entity is, for a label over its head.
fn height(a: &CoreAccess<'_>, v: &Value) -> f64 {
    let id = match v {
        Value::Integer(i) => *i as u32,
        Value::Number(n) => *n as u32,
        _ => return 0.0,
    };
    a.sim
        .entities
        .get(&EntityId(id))
        .map(|e| {
            let base = e
                .size
                .map(|s| s[1])
                .unwrap_or(if e.character.is_some() || e.player.is_some() { 1.8 } else { 1.0 });
            base * e.scale.unwrap_or(1.0)
        })
        .unwrap_or(0.0)
}

struct Opts {
    color: String,
    size: f32,
    seconds: f64,
    rise: f64,
    height: Option<f64>,
    to_radius: Option<f64>,
    only: Option<u32>,
    every: f64,
    /// Lights: how bright, and how much they waver.
    strength: f64,
    flicker: f64,
    /// Lights on an entity: this far ahead of where it faces.
    ahead: Option<f64>,
    /// Beams: start at the hand of the entity they come from.
    from_hand: bool,
    /// Beams and lights: start this far to the right of where that entity faces.
    side: Option<f64>,
}

fn opts(t: Option<Table>, what: &str, size: f32, seconds: f64, color: &str) -> mlua::Result<Opts> {
    let mut o = Opts {
        color: color.into(),
        size,
        seconds,
        rise: 1.0,
        height: None,
        to_radius: None,
        only: None,
        every: 0.2,
        strength: 1.0,
        flicker: 0.0,
        ahead: None,
        from_hand: false,
        side: None,
    };
    let Some(t) = t else { return Ok(o) };
    for pair in t.pairs::<String, Value>() {
        let (k, v) = pair?;
        let num = |lo: f64, hi: f64| -> mlua::Result<f64> {
            match v {
                Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(n as f64),
                Value::Number(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(n),
                _ => Err(rt_err(format!("{what}: {k} must be a number from {lo} to {hi}"))),
            }
        };
        match k.as_str() {
            "color" | "colour" => {
                let s = match &v {
                    Value::String(s) => s.to_str()?.to_string(),
                    _ => String::new(),
                };
                if parse_color(&s).is_none() {
                    return Err(rt_err(format!("{what}: {k} must be \"#rrggbb\" or \"#rrggbbaa\"")));
                }
                o.color = if s.starts_with('#') { s } else { format!("#{s}") };
            }
            "size" | "width" => o.size = num(1.0, 200.0)? as f32,
            "seconds" => o.seconds = num(0.0, 3600.0)?,
            "rise" => o.rise = num(-20.0, 20.0)?,
            "height" => o.height = Some(num(-100.0, 100.0)?),
            "to_radius" => o.to_radius = Some(num(0.0, 500.0)?),
            "every" => o.every = num(1.0 / TICK_HZ as f64, 10.0)?,
            "strength" => o.strength = num(0.0, 50.0)?,
            "flicker" => o.flicker = num(0.0, 1.0)?,
            "ahead" => o.ahead = Some(num(-20.0, 20.0)?),
            "from_hand" => o.from_hand = matches!(v, Value::Boolean(true)),
            "side" => o.side = Some(num(-20.0, 20.0)?),
            "player" => {
                o.only = match v {
                    Value::Integer(n) => Some(n as u32),
                    Value::Number(n) => Some(n as u32),
                    Value::Nil => None,
                    _ => return Err(rt_err(format!("{what}: player must be a player's id"))),
                }
            }
            _ => {
                return Err(rt_err(format!(
                    "{what}: unknown option '{k}' (options: color, size, seconds, rise, height, to_radius, every, player, from_hand, side, ahead, strength, flicker)"
                )));
            }
        }
    }
    Ok(o)
}

fn mark(kind: MarkKind, at: Anchor, o: &Opts, tick: u64) -> Mark {
    Mark {
        id: 0,
        kind,
        at,
        to: None,
        text: String::new(),
        color: o.color.clone(),
        size: o.size,
        radius: 0.0,
        to_radius: o.to_radius,
        rise: 0.0,
        flicker: 0.0,
        start: tick,
        seconds: o.seconds,
        only: o.only,
    }
}

pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "label",
        scope.create_function(move |_, (id, text, t): (Value, Option<String>, Option<Table>)| {
            let mut a = ac.borrow_mut();
            let o = opts(t, "game.label", 16.0, 0.0, "#ffffff")?;
            let h = o.height.unwrap_or_else(|| height(&a, &id) + 0.35);
            let at = anchor(&a, &id, DVec3::Y * h, "game.label")?;
            let Some(e) = at.entity else {
                return Err(rt_err("game.label: give an entity's id (game.float_text shows text at a place)"));
            };
            match text.filter(|t| !t.is_empty()) {
                None => {
                    a.marks.unlabel(e, o.only);
                    Ok(None)
                }
                Some(text) => {
                    let mut m = mark(MarkKind::Label, at, &o, a.sim.tick);
                    m.text = text.chars().take(80).collect();
                    added(&mut a, "game.label", m)
                }
            }
        })?,
    )?;
    set(
        "float_text",
        scope.create_function(move |_, (at, text, t): (Value, String, Option<Table>)| {
            let mut a = ac.borrow_mut();
            let o = opts(t, "game.float_text", 22.0, 1.0, "#ffffff")?;
            let h = o.height.unwrap_or_else(|| height(&a, &at) + 0.2);
            let anchor = anchor(&a, &at, DVec3::Y * h, "game.float_text")?;
            let mut m = mark(MarkKind::Text, anchor, &o, a.sim.tick);
            m.text = text.chars().take(80).collect();
            m.rise = o.rise;
            if m.seconds <= 0.0 {
                m.seconds = 1.0;
            }
            added(&mut a, "game.float_text", m)
        })?,
    )?;
    set(
        "beam",
        scope.create_function(move |_, (from, to, t): (Value, Value, Option<Table>)| {
            let mut a = ac.borrow_mut();
            let o = opts(t, "game.beam", 4.0, 0.3, "#9fe8ff")?;
            // On entities, beams start and end at their middle.
            let mid = |v: &Value, a: &CoreAccess<'_>| o.height.unwrap_or_else(|| height(a, v) * 0.55);
            let (hf, ht) = (mid(&from, &a), mid(&to, &a));
            let mut start = anchor(&a, &from, DVec3::Y * hf, "game.beam: from")?;
            // From the hand (lower right of the view, ahead of the body)
            // or from one side, turning as the entity turns.
            if let Some(id) = start.entity
                && (o.from_hand || o.side.is_some())
            {
                if o.from_hand && o.height.is_none() {
                    let eye = a.sim.eye_height_of(EntityId(id));
                    start.pos = [0.0, (eye - 0.35).max(0.1), 0.0];
                }
                let side = o.side.unwrap_or(if o.from_hand { 0.35 } else { 0.0 });
                start.facing = Some([side, 0.0, if o.from_hand { 0.45 } else { 0.0 }]);
            }
            let mut m = mark(MarkKind::Beam, start, &o, a.sim.tick);
            m.to = Some(anchor(&a, &to, DVec3::Y * ht, "game.beam: to")?);
            added(&mut a, "game.beam", m)
        })?,
    )?;
    set(
        "ring",
        scope.create_function(move |_, (at, radius, t): (Value, f64, Option<Table>)| {
            if !(radius.is_finite() && (0.0..=500.0).contains(&radius)) {
                return Err(rt_err("game.ring: radius must be 0 to 500 metres"));
            }
            let mut a = ac.borrow_mut();
            let o = opts(t, "game.ring", 3.0, 1.0, "#ffd060")?;
            let h = o.height.unwrap_or(0.05);
            let mut m = mark(MarkKind::Ring, anchor(&a, &at, DVec3::Y * h, "game.ring")?, &o, a.sim.tick);
            m.radius = radius;
            added(&mut a, "game.ring", m)
        })?,
    )?;
    set(
        "light",
        scope.create_function(move |_, (at, radius, t): (Value, Option<f64>, Option<Table>)| {
            let radius = radius.unwrap_or(8.0);
            if !(radius.is_finite() && (0.0..=100.0).contains(&radius)) {
                return Err(rt_err("game.light: radius must be 0 to 100 metres"));
            }
            let mut a = ac.borrow_mut();
            let o = opts(t, "game.light", 1.0, 0.0, "#ffc080")?;
            let h = o.height.unwrap_or_else(|| height(&a, &at) * 0.6);
            let mut place = anchor(&a, &at, DVec3::Y * h, "game.light")?;
            if place.entity.is_some() && (o.side.is_some() || o.ahead.is_some()) {
                place.facing = Some([o.side.unwrap_or(0.0), 0.0, o.ahead.unwrap_or(0.0)]);
            }
            let mut m = mark(MarkKind::Light, place, &o, a.sim.tick);
            m.radius = radius;
            m.size = o.strength as f32;
            m.flicker = o.flicker;
            added(&mut a, "game.light", m)
        })?,
    )?;
    set(
        "unmark",
        scope.create_function(move |_, id: u32| Ok(ac.borrow_mut().marks.remove(id)))?,
    )?;
    set(
        "follow_effect",
        scope.create_function(move |_, (name, id, t): (String, u32, Option<Table>)| {
            let mut a = ac.borrow_mut();
            if a.session.effect_get(&name).is_err() {
                return Err(rt_err(format!(
                    "game.follow_effect: there is no effect '{name}' (built in: dust, debris, sparks, smoke, splash)"
                )));
            }
            if !a.sim.entities.contains_key(&EntityId(id)) {
                return Err(rt_err(format!("game.follow_effect: there is no entity {id}")));
            }
            let o = opts(t, "game.follow_effect", 1.0, 2.0, "#ffffff")?;
            let off = DVec3::Y * o.height.unwrap_or(0.5);
            let tick = a.sim.tick;
            let f = Follow {
                id: 0,
                cue: voxel_net::proto::EffectCue {
                    name,
                    pos: [0.0; 3],
                    dir: None,
                    material: None,
                },
                entity: id,
                offset: off,
                every: (o.every * TICK_HZ as f64).round().max(1.0) as u64,
                next: tick,
                until: if o.seconds <= 0.0 {
                    u64::MAX
                } else {
                    tick + (o.seconds * TICK_HZ as f64) as u64
                },
                only: o.only,
            };
            a.marks.follow(f).map_err(|e| rt_err(format!("game.follow_effect: {e}")))
        })?,
    )?;
    set(
        "marks",
        scope.create_function(move |lua, ()| {
            let a = ac.borrow();
            let t = lua.create_table()?;
            for m in &a.marks.list {
                t.raw_push(m.describe())?;
            }
            Ok(t)
        })?,
    )?;
    Ok(())
}

/// A mark added, or None (and a warning in the log, at most once a
/// second) when there is no room: a full list must not stop a fight.
fn added(a: &mut CoreAccess<'_>, call: &str, m: Mark) -> mlua::Result<Option<u32>> {
    match a.marks.add(m) {
        Ok(id) => Ok(Some(id)),
        Err(e) => {
            let tick = a.sim.tick;
            if a.marks.warned.is_none_or(|t| tick >= t + voxel_sim::TICK_HZ as u64) {
                a.marks.warned = Some(tick);
                a.log.push(voxel_net::core::LogLine::Error(format!("warning: {call}: {e}")));
            }
            Ok(None)
        }
    }
}
