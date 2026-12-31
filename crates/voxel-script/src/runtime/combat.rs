//! Combat for scripts: action buttons, hits, damage and projectiles.
//!
//! `game.hit_scan` and `game.hit_sphere` find what an attack touches,
//! `game.damage` reports damage to every `"damage"` listener (kit/health
//! is one, so all damage goes through one place), and `game.shoot`
//! launches a projectile the simulation flies and the server replicates.

use std::cell::RefCell;

use glam::DVec3;
use mlua::{Function, Lua, Table, Value};
use voxel_net::core::CoreAccess;
use voxel_net::proto::{BlockCursor, Hand};
use voxel_sim::entity::BODY_PART;
use voxel_sim::projectile::{MAX_EXPLODE, MAX_LIFE, MAX_PROJECTILES, MAX_SPEED, Shot};
use voxel_sim::{ActionKind, Attachment, EntityId, VoxelWorld};

use super::{ScriptRules, number, pos_table, rt_err, vec3};

/// How close an entity must be for the interact key to reach it, metres.
pub const INTERACT_REACH: f64 = 3.0;
/// How deep `game.damage` may be called from inside "damage" handlers.
const MAX_DAMAGE_DEPTH: u32 = 8;
/// What `game.shoot` understands.
const SHOOT_FIELDS: &[&str] = &[
    "from", "dir", "speed", "gravity", "life", "owner", "damage", "radius", "explode", "effect", "sound", "model", "name",
];

/// How far the pointer's ray looks for the world, metres.
const POINTER_REACH: f64 = 1000.0;

/// What a pointer did, for scripts: where on the screen, the ray, what it
/// points at in the world, buttons, keys and the screen element under it.
pub(super) fn pointer_table(lua: &Lua, a: &CoreAccess<'_>, p: &voxel_sim::Pointer) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.raw_set("phase", p.phase.name())?;
    if let Some(b) = p.button {
        t.raw_set("button", b.name())?;
    }
    t.raw_set("x", p.screen[0])?;
    t.raw_set("y", p.screen[1])?;
    if let Some(s) = p.start {
        let st = lua.create_table()?;
        st.raw_set("x", s[0])?;
        st.raw_set("y", s[1])?;
        t.raw_set("start", st)?;
    }
    t.raw_set("from", pos_table(lua, p.from)?)?;
    t.raw_set("dir", pos_table(lua, p.dir)?)?;
    let buttons = lua.create_table()?;
    for b in &p.buttons {
        buttons.raw_set(b.name(), true)?;
    }
    t.raw_set("buttons", buttons)?;
    t.raw_set("shift", p.shift)?;
    t.raw_set("ctrl", p.ctrl)?;
    t.raw_set("alt", p.alt)?;
    let held = lua.create_table()?;
    for h in &p.held {
        held.raw_set(h.as_str(), true)?;
    }
    t.raw_set("held", held)?;
    if let Some(o) = &p.over {
        t.raw_set("over", o.as_str())?;
    }
    t.raw_set("on_screen", p.on_screen)?;
    let hit = a
        .session
        .raycast(p.from, p.dir, POINTER_REACH, &voxel_api::Cancel::new(None))
        .ok()
        .flatten();
    if let Some(h) = hit {
        t.raw_set("point", pos_table(lua, h.point)?)?;
        t.raw_set("normal", pos_table(lua, h.normal)?)?;
        t.raw_set("distance", h.distance)?;
        t.raw_set("material", h.material_name)?;
    }
    Ok(t)
}

/// Entity ids to leave out: nil, one id, or a list of ids.
fn ids(v: &Value, what: &str) -> mlua::Result<Vec<EntityId>> {
    let one = |v: &Value| match v {
        Value::Integer(n) if *n >= 0 => Some(EntityId(*n as u32)),
        Value::Number(n) if *n >= 0.0 && n.fract() == 0.0 => Some(EntityId(*n as u32)),
        _ => None,
    };
    match v {
        Value::Nil => Ok(Vec::new()),
        Value::Table(t) => t
            .clone()
            .sequence_values::<Value>()
            .map(|v| one(&v?).ok_or_else(|| rt_err(format!("{what} must be an entity id or a list of ids"))))
            .collect(),
        v => Ok(vec![
            one(v).ok_or_else(|| rt_err(format!("{what} must be an entity id or a list of ids")))?,
        ]),
    }
}

impl ScriptRules {
    /// Tell everything that listens that `target` takes `amount` damage
    /// from `source`: the target's own behaviour (`damaged` method), then
    /// the "damage" handlers. True when a handler says it died.
    pub(super) fn deal_damage(&self, ac: &RefCell<&mut CoreAccess<'_>>, target: u32, amount: f64, source: Option<u32>) -> bool {
        if !(amount.is_finite() && amount > 0.0) || !ac.borrow().sim.entities.contains_key(&EntityId(target)) {
            return false;
        }
        let before = {
            let mut rt = self.rt.borrow_mut();
            if rt.damage_depth >= MAX_DAMAGE_DEPTH {
                return false;
            }
            rt.damage_depth += 1;
            rt.current.clone()
        };
        if let Some((s, f, me)) = self.method(target, "damaged") {
            self.call(ac, &s, &f, (me, amount, source), &format!("damaged(self) of entity {}", target));
        }
        let mut died = false;
        for (s, f) in self.handlers("damage") {
            {
                let mut rt = self.rt.borrow_mut();
                if rt.stopped.contains_key(&s) {
                    continue;
                }
                rt.current = s.clone();
            }
            match f.call::<Value>((target, amount, source)) {
                Ok(v) => died |= v == Value::Boolean(true),
                Err(e) => self.failed(ac, &s, &e),
            }
        }
        let mut rt = self.rt.borrow_mut();
        rt.current = before;
        rt.damage_depth -= 1;
        died
    }

    /// A player pressed an action button: the "action" handlers hear it,
    /// and the interact key also reaches the nearest entity whose
    /// behaviour has an `interact` method.
    /// A player's free mouse pointer: the "pointer" handlers hear it.
    pub(super) fn on_pointer(&self, ac: &RefCell<&mut CoreAccess<'_>>, entity: EntityId, p: &voxel_sim::Pointer) {
        let handlers = self.handlers("pointer");
        if handlers.is_empty() {
            return;
        }
        let t = pointer_table(&self.lua, &ac.borrow(), p);
        match t {
            Ok(t) => {
                for (s, f) in handlers {
                    self.call(
                        ac,
                        &s,
                        &f,
                        (entity.0, t.clone()),
                        &format!("'pointer' {} of {}", p.phase.name(), entity.0),
                    );
                }
            }
            Err(e) => log::warn!("pointer event: {e}"),
        }
    }

    pub(super) fn on_action(
        &self,
        ac: &RefCell<&mut CoreAccess<'_>>,
        entity: EntityId,
        which: ActionKind,
        aim: [f64; 3],
        from: Option<[f64; 3]>,
    ) {
        let eye = {
            let a = ac.borrow();
            let Some(e) = a.sim.entities.get(&entity) else { return };
            e.pos() + DVec3::Y * a.sim.eye_height_of(entity)
        };
        if which == ActionKind::Interact {
            let nearest = {
                let a = ac.borrow();
                let rt = self.rt.borrow();
                rt.instances
                    .iter()
                    .filter(|(id, i)| **id != entity.0 && matches!(i.methods.get::<Option<Function>>("interact"), Ok(Some(_))))
                    .filter_map(|(id, _)| {
                        let e = a.sim.entities.get(&EntityId(*id))?;
                        let d = match voxel_sim::hit::hit_box(e, &a.sim.params) {
                            Some(b) => voxel_sim::hit::box_distance(&b, eye),
                            None => e.zone().map_or(e.pos().distance(eye), |b| voxel_sim::hit::box_distance(&b, eye)),
                        };
                        (d <= INTERACT_REACH).then_some((d, *id))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            };
            if let Some((_, id)) = nearest
                && let Some((s, f, me)) = self.method(id, "interact")
            {
                self.call(ac, &s, &f, (me, entity.0), &format!("interact(self) of entity {}", id));
            }
        }
        for (s, f) in self.handlers("action") {
            // A click through a free pointer aims from the camera.
            let start = from.unwrap_or(eye.to_array());
            let args = (|| Ok::<_, mlua::Error>((pos_table(&self.lua, aim)?, pos_table(&self.lua, start)?)))();
            match args {
                Ok((aim, eye)) => self.call(
                    ac,
                    &s,
                    &f,
                    (entity.0, which.name(), aim, eye),
                    &format!("'action' {} of {}", which.name(), entity.0),
                ),
                Err(e) => self.failed(ac, &s, &e),
            }
        }
    }

    /// A projectile hit: the "projectile_hit" handlers hear it, then what
    /// it hit takes its damage (everything in the blast for explosive ones).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_projectile_hit(
        &self,
        ac: &RefCell<&mut CoreAccess<'_>>,
        projectile: EntityId,
        owner: Option<EntityId>,
        target: Option<EntityId>,
        pos: [f64; 3],
        normal: [f64; 3],
        damage: f64,
        explode: f64,
    ) {
        let info = |lua: &Lua| -> mlua::Result<Table> {
            let t = lua.create_table()?;
            t.raw_set("id", projectile.0)?;
            t.raw_set("owner", owner.map(|o| o.0))?;
            t.raw_set("target", target.map(|o| o.0))?;
            t.raw_set("pos", pos_table(lua, pos)?)?;
            t.raw_set("normal", pos_table(lua, normal)?)?;
            t.raw_set("damage", damage)?;
            t.raw_set("explode", explode)?;
            Ok(t)
        };
        for (s, f) in self.handlers("projectile_hit") {
            match info(&self.lua) {
                Ok(t) => self.call(ac, &s, &f, t, "'projectile_hit'"),
                Err(e) => self.failed(ac, &s, &e),
            }
        }
        if damage <= 0.0 {
            return;
        }
        let mut hurt: Vec<EntityId> = target.into_iter().collect();
        if explode > 0.0 {
            let mut guard = ac.borrow_mut();
            let acc = &mut **guard;
            let w: &mut dyn VoxelWorld = &mut *acc.world;
            for (id, _) in acc.sim.hit_sphere(Some(w), DVec3::from_array(pos), explode, &[]) {
                if !hurt.contains(&id) {
                    hurt.push(id);
                }
            }
        }
        for id in hurt {
            self.deal_damage(ac, id.0, damage, owner.map(|o| o.0));
        }
    }
}

/// Bind the combat functions of `game` to this tick's server access.
pub(super) fn bind<'s, 'a: 's, 'b, 'c>(
    scope: &'s mlua::Scope<'s, '_>,
    this: &'a ScriptRules,
    ac: &'a RefCell<&'b mut CoreAccess<'c>>,
) -> mlua::Result<()> {
    let set = |name: &str, f: Function| this.core.raw_set(name, f);
    set(
        "hit_scan",
        scope.create_function(move |lua, (from, dir, range, ignore): (Value, Value, Option<f64>, Value)| {
            let o = vec3(&from, "game.hit_scan: from")?;
            let d = vec3(&dir, "game.hit_scan: dir")?;
            if d.length() < 1e-9 {
                return Err(rt_err("game.hit_scan: dir must not be zero (it is the direction of the ray)"));
            }
            let range = range.unwrap_or(50.0);
            if !(range.is_finite() && range > 0.0 && range <= voxel_sim::hit::MAX_RANGE) {
                return Err(rt_err(format!(
                    "game.hit_scan: range must be more than 0 and at most {} m",
                    voxel_sim::hit::MAX_RANGE
                )));
            }
            let ignore = ids(&ignore, "game.hit_scan: ignore")?;
            let mut guard = ac.borrow_mut();
            let acc = &mut **guard;
            let Some(h) = acc.sim.hit_scan(&mut *acc.world, o, d, range, &ignore) else {
                return Ok(Value::Nil);
            };
            let t = lua.create_table()?;
            t.raw_set("id", h.entity.map(|e| e.0))?;
            t.raw_set("point", pos_table(lua, h.point.to_array())?)?;
            t.raw_set("normal", pos_table(lua, h.normal.to_array())?)?;
            t.raw_set("distance", h.distance)?;
            if h.entity.is_none() {
                // The voxel just behind the surface.
                let inside = h.point - h.normal * (acc.world.voxel_size() * 0.5);
                let m = acc
                    .session
                    .voxel_get(&[inside.to_array()])
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .filter(|v| v.solid)
                    .map(|v| v.material_name);
                t.raw_set("material", m)?;
            }
            Ok(Value::Table(t))
        })?,
    )?;
    set(
        "hit_sphere",
        scope.create_function(
            move |_, (center, radius, ignore, through_walls): (Value, f64, Value, Option<bool>)| {
                let c = vec3(&center, "game.hit_sphere: center")?;
                if !(radius.is_finite() && radius > 0.0 && radius <= 64.0) {
                    return Err(rt_err("game.hit_sphere: radius must be more than 0 and at most 64 m"));
                }
                let ignore = ids(&ignore, "game.hit_sphere: ignore")?;
                let mut guard = ac.borrow_mut();
                let acc = &mut **guard;
                let w: Option<&mut dyn VoxelWorld> = if through_walls == Some(true) { None } else { Some(&mut *acc.world) };
                Ok(acc
                    .sim
                    .hit_sphere(w, c, radius, &ignore)
                    .into_iter()
                    .map(|h| h.0.0)
                    .collect::<Vec<u32>>())
            },
        )?,
    )?;
    set(
        "damage",
        scope.create_function(move |_, (target, amount, source): (u32, f64, Option<u32>)| {
            if amount.is_nan() {
                return Err(rt_err("game.damage: amount must be a number"));
            }
            Ok(this.deal_damage(ac, target, amount, source))
        })?,
    )?;
    set(
        "shoot",
        scope.create_function(move |_, def: Table| {
            for pair in def.clone().pairs::<Value, Value>() {
                let key = pair?.0;
                let known = key
                    .as_string()
                    .is_some_and(|k| k.to_str().is_ok_and(|k| SHOOT_FIELDS.contains(&&*k)));
                if !known {
                    return Err(rt_err(format!(
                        "game.shoot: unknown field '{}'; fields are {}",
                        key.to_string().unwrap_or_default(),
                        SHOOT_FIELDS.join(", ")
                    )));
                }
            }
            let from = vec3(&def.get::<Value>("from")?, "game.shoot: from")?;
            let dir = vec3(&def.get::<Value>("dir")?, "game.shoot: dir")?;
            let Some(dir) = dir.try_normalize() else {
                return Err(rt_err("game.shoot: dir must not be zero (it is the direction to shoot in)"));
            };
            let num = |key: &str, default: f64, lo: f64, hi: f64| -> mlua::Result<f64> {
                let v = def
                    .get::<Option<f64>>(key)
                    .map_err(|_| rt_err(format!("game.shoot: {key} must be a number")))?
                    .unwrap_or(default);
                if !(v.is_finite() && (lo..=hi).contains(&v)) {
                    return Err(rt_err(format!("game.shoot: {key} must be {lo} to {hi}")));
                }
                Ok(v)
            };
            let text = |key: &str| -> mlua::Result<String> {
                Ok(def
                    .get::<Option<String>>(key)
                    .map_err(|_| rt_err(format!("game.shoot: {key} must be text")))?
                    .unwrap_or_default())
            };
            let speed = num("speed", 30.0, 0.5, MAX_SPEED)?;
            let gravity = num("gravity", 0.0, -100.0, 100.0)?;
            let life = num("life", 3.0, 0.05, MAX_LIFE)?;
            let damage = num("damage", 0.0, 0.0, 1e9)?;
            let radius = num("radius", 0.1, 0.0, 2.0)?;
            let explode = num("explode", 0.0, 0.0, MAX_EXPLODE)?;
            let (effect, sound, model, name) = (text("effect")?, text("sound")?, text("model")?, text("name")?);
            let owner = def
                .get::<Option<u32>>("owner")
                .map_err(|_| rt_err("game.shoot: owner must be an entity id"))?;
            let mut a = ac.borrow_mut();
            if let Some(o) = owner
                && !a.sim.entities.contains_key(&EntityId(o))
            {
                return Err(rt_err(format!("game.shoot: owner: there is no entity {o}")));
            }
            if !effect.is_empty() && a.session.effect_get(&effect).is_err() {
                return Err(rt_err(format!(
                    "game.shoot: effect: there is no effect '{effect}' (built in: dust, debris, sparks, smoke, splash)"
                )));
            }
            if !sound.is_empty() && !a.session.sound_exists(&sound) {
                return Err(rt_err(format!(
                    "game.shoot: sound: there is no sound '{sound}' (built in: {})",
                    super::voxel_audio_names()
                )));
            }
            if !model.is_empty() && a.session.prefab_info(&model).is_err() {
                return Err(rt_err(format!("game.shoot: model: there is no prefab '{model}'")));
            }
            // Full: the shot is dropped rather than failing the script.
            if a.sim.projectile_count() >= MAX_PROJECTILES || a.sim.entities.len() >= super::MAX_ENTITIES {
                return Ok(None);
            }
            let id = a.sim.shoot(Shot {
                from,
                vel: dir * speed,
                gravity,
                life,
                owner: owner.map(EntityId),
                radius,
                damage,
                explode,
                effect,
                sound,
                model: (!model.is_empty()).then_some(model),
                name,
            });
            // Drawn pointing the way it flies.
            if let Some(e) = a.sim.entities.get_mut(&id) {
                e.yaw = dir.z.atan2(dir.x).to_degrees();
                e.pitch = dir.y.asin().to_degrees();
            }
            Ok(Some(id.0))
        })?,
    )?;
    set(
        "set_digging",
        scope.create_function(move |_, on: bool| {
            *ac.borrow_mut().digging = on;
            Ok(())
        })?,
    )?;
    set(
        "set_keys",
        scope.create_function(move |_, (settings, player): (Option<Table>, Option<u32>)| {
            let mut keys = voxel_net::keys::Keys::default();
            if let Some(t) = settings {
                for pair in t.pairs::<String, Value>() {
                    let (control, v) = pair?;
                    if control == "own_menu" {
                        keys.own_menu = matches!(v, Value::Boolean(true));
                        continue;
                    }
                    if control == "controls" {
                        let Value::Table(own) = v else {
                            return Err(rt_err(
                                "game.set_keys: controls must be a table like {reload = \"R\", dash = {\"Q\", \"MouseMiddle\"}}",
                            ));
                        };
                        for pair in own.pairs::<String, Value>() {
                            let (name, v) = pair?;
                            let list: Vec<String> = match v {
                                Value::String(s) => vec![s.to_str()?.to_string()],
                                Value::Boolean(false) => Vec::new(),
                                Value::Table(l) => l.sequence_values::<String>().collect::<mlua::Result<_>>()?,
                                _ => {
                                    return Err(rt_err(format!(
                                        "game.set_keys: control '{name}' takes a key name, a list of them or false"
                                    )));
                                }
                            };
                            keys.set_own(&name, &list).map_err(|e| rt_err(format!("game.set_keys: {e}")))?;
                        }
                        continue;
                    }
                    let list: Vec<String> = match v {
                        Value::String(s) => vec![s.to_str()?.to_string()],
                        Value::Boolean(false) | Value::Nil => Vec::new(),
                        Value::Table(l) => l.sequence_values::<String>().collect::<mlua::Result<_>>()?,
                        _ => {
                            return Err(rt_err(format!(
                                "game.set_keys: '{control}' takes a key name, a list of them or false"
                            )));
                        }
                    };
                    keys.set(&control, &list).map_err(|e| rt_err(format!("game.set_keys: {e}")))?;
                }
            }
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.keys = keys.clone());
            Ok(())
        })?,
    )?;
    set(
        "keys",
        scope.create_function(move |lua, player: Option<u32>| {
            let a = ac.borrow();
            let keys = player
                .and_then(|p| a.clients.values().find(|c| c.entity == EntityId(p)))
                .map(|c| c.first_person.keys.clone())
                .unwrap_or_default();
            let t = lua.create_table()?;
            for (control, k) in keys.all() {
                t.set(control, lua.create_sequence_from(k)?)?;
            }
            t.set("own_menu", keys.own_menu)?;
            let own = lua.create_table()?;
            for (name, k) in &keys.own {
                own.set(name.as_str(), lua.create_sequence_from(k.clone())?)?;
            }
            t.set("controls", own)?;
            Ok(t)
        })?,
    )?;
    set(
        "set_camera",
        scope.create_function(move |_, (settings, player): (Option<Table>, Option<u32>)| {
            const W: &str = "game.set_camera";
            let mut cam = voxel_net::proto::CameraView::default();
            if let Some(t) = settings {
                for pair in t.clone().pairs::<String, Value>() {
                    let (k, _) = pair?;
                    if !["view", "distance", "height", "side", "hide_within", "fov", "tilt", "pitch", "yaw", "at", "look_at", "ease", "walls"].contains(&k.as_str()) {
                        return Err(rt_err(format!(
                            "{W}: unknown setting '{k}'; settings are view (\"first\" or \"third\"), distance, height, side, hide_within (metres), fov, tilt, pitch, yaw (degrees), at and look_at (positions), ease (seconds), walls (\"pull\" or \"ignore\")"
                        )));
                    }
                }
                let num = |k: &str, lo: f64, hi: f64| -> mlua::Result<Option<f64>> {
                    match t.raw_get::<Value>(k)? {
                        Value::Nil => Ok(None),
                        Value::Integer(n) if (lo..=hi).contains(&(n as f64)) => Ok(Some(n as f64)),
                        Value::Number(n) if n.is_finite() && (lo..=hi).contains(&n) => Ok(Some(n)),
                        _ => Err(rt_err(format!("{W}: {k} must be a number from {lo} to {hi}"))),
                    }
                };
                cam.third_person = match t.raw_get::<Option<String>>("view")?.as_deref() {
                    None | Some("first") => false,
                    Some("third") => true,
                    Some(o) => return Err(rt_err(format!("{W}: view '{o}' is not known; use \"first\" or \"third\""))),
                };
                cam.distance = num("distance", 0.0, 64.0)?;
                cam.height = num("height", -16.0, 16.0)?;
                cam.side = num("side", -16.0, 16.0)?;
                cam.hide_within = num("hide_within", 0.0, 64.0)?;
                cam.fov = num("fov", 10.0, 170.0)?;
                cam.tilt = num("tilt", -180.0, 180.0)?.unwrap_or(0.0);
                cam.pitch = num("pitch", -90.0, 90.0)?;
                cam.yaw = num("yaw", -720.0, 720.0)?.map(|y| y.rem_euclid(360.0));
                let place = |k: &str| -> mlua::Result<Option<[f64; 3]>> {
                    match t.raw_get::<Value>(k)? {
                        Value::Nil => Ok(None),
                        v => Ok(Some(vec3(&v, &format!("{W}: {k}"))?.to_array())),
                    }
                };
                cam.at = place("at")?;
                cam.look_at = place("look_at")?;
                cam.ease = num("ease", 0.0, 10.0)?;
                cam.through_walls = match t.raw_get::<Option<String>>("walls")?.as_deref() {
                    None | Some("pull") => false,
                    Some("ignore") => true,
                    Some(o) => {
                        return Err(rt_err(format!(
                            "{W}: walls '{o}' is not known; use \"pull\" (walls pull the camera in, the default) or \"ignore\" (it stays, for views from above)"
                        )));
                    }
                };
            }
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.camera = cam.clone());
            Ok(())
        })?,
    )?;
    set(
        "camera",
        scope.create_function(move |lua, player: u32| {
            let a = ac.borrow();
            let cam = a
                .clients
                .values()
                .find(|c| c.entity == EntityId(player))
                .map(|c| c.first_person.camera.clone())
                .unwrap_or_default();
            let t = lua.create_table()?;
            t.set("view", if cam.third_person { "third" } else { "first" })?;
            t.set("distance", cam.distance.unwrap_or(4.0))?;
            t.set("height", cam.height.unwrap_or(0.4))?;
            t.set("side", cam.side.unwrap_or(0.0))?;
            t.set("hide_within", cam.hide_within)?;
            t.set("fov", cam.fov)?;
            t.set("tilt", cam.tilt)?;
            t.set("pitch", cam.pitch)?;
            t.set("yaw", cam.yaw)?;
            if let Some(p) = cam.at {
                t.set("at", pos_table(lua, p)?)?;
            }
            if let Some(p) = cam.look_at {
                t.set("look_at", pos_table(lua, p)?)?;
            }
            t.set("ease", cam.ease)?;
            t.set("walls", if cam.through_walls { "ignore" } else { "pull" })?;
            let shake = a
                .clients
                .values()
                .find(|c| c.entity == EntityId(player))
                .and_then(|c| c.first_person.shake)
                .map(|s| (s, s.seconds - (a.sim.tick - s.tick) as f64 * voxel_sim::DT))
                .filter(|(s, left)| s.strength > 0.0 && *left > 0.0);
            if let Some((s, left)) = shake {
                let k = lua.create_table()?;
                k.set("strength", s.strength)?;
                k.set("seconds", left)?;
                k.set("rate", s.rate)?;
                t.set("shake", k)?;
            }
            Ok(t)
        })?,
    )?;
    set(
        "shake",
        scope.create_function(
            move |_, (player, strength, seconds, opts): (Option<u32>, f64, f64, Option<Table>)| {
                const W: &str = "game.shake";
                let within = |what: &str, v: f64, lo: f64, hi: f64| {
                    if (lo..=hi).contains(&v) {
                        Ok(v)
                    } else {
                        Err(rt_err(format!("{W}: {what} is {lo} to {hi}")))
                    }
                };
                let mut new = voxel_net::proto::Shake {
                    tick: ac.borrow().sim.tick,
                    strength: within("strength", strength, 0.0, 20.0)?,
                    seconds: within("seconds", seconds, 0.0, 60.0)?,
                    rate: voxel_net::proto::Shake::RATE,
                };
                if let Some(t) = opts {
                    for pair in t.pairs::<String, Value>() {
                        match pair? {
                            (k, v) if k == "rate" => {
                                new.rate = within("rate (shakes a second)", number(&v), 0.1, 60.0)?;
                            }
                            (k, _) => return Err(rt_err(format!("{W}: there is no option '{k}' (rate)"))),
                        }
                    }
                }
                ac.borrow_mut().first_person(player.map(EntityId), |f| {
                    // Two hits in one tick: the harder one is felt.
                    let harder = f.shake.is_some_and(|s| s.tick == new.tick && s.strength > new.strength);
                    if new.strength == 0.0 || !harder {
                        f.shake = Some(new);
                    }
                });
                Ok(())
            },
        )?,
    )?;
    set(
        "set_pointer",
        scope.create_function(move |_, (settings, player): (Option<Table>, Option<u32>)| {
            const W: &str = "game.set_pointer";
            let mut ps = voxel_net::proto::PointerSettings::default();
            if let Some(t) = settings {
                for pair in t.pairs::<String, Value>() {
                    let (k, v) = pair?;
                    let Value::Boolean(b) = v else {
                        return Err(rt_err(format!("{W}: {k} must be true or false")));
                    };
                    match k.as_str() {
                        "free" => ps.free = b,
                        "events" => ps.events = b,
                        "world_clicks" => ps.world_clicks = b,
                        _ => {
                            return Err(rt_err(format!(
                                "{W}: unknown setting '{k}'; settings are free, events and world_clicks"
                            )));
                        }
                    }
                }
            }
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.pointer = ps.clone());
            Ok(())
        })?,
    )?;
    set(
        "pointer",
        scope.create_function(move |lua, player: u32| {
            let a = ac.borrow();
            match a
                .clients
                .values()
                .find(|c| c.entity == EntityId(player))
                .and_then(|c| c.pointer.as_ref())
            {
                Some(p) => Ok(Value::Table(pointer_table(lua, &a, p)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;
    set(
        "quit",
        scope.create_function(move |_, player: Option<u32>| {
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.quits += 1);
            Ok(())
        })?,
    )?;
    set(
        "set_inventory",
        scope.create_function(move |_, (player, on): (Option<u32>, bool)| {
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.own_inventory = !on);
            Ok(())
        })?,
    )?;
    set(
        "aim",
        scope.create_function(move |lua, (player, how): (u32, Option<Table>)| {
            // {screen = true}: the line through the middle of the screen,
            // from the camera, instead of from the eyes; {reach = m}: how
            // far the point under the crosshair is looked for (100).
            let (mut screen, mut reach) = (false, 100.0);
            if let Some(t) = how {
                for pair in t.pairs::<String, Value>() {
                    let (k, v) = pair?;
                    match (k.as_str(), v) {
                        ("screen", Value::Boolean(b)) => screen = b,
                        ("reach", Value::Integer(n)) => reach = n as f64,
                        ("reach", Value::Number(n)) => reach = n,
                        (k, _) => {
                            return Err(rt_err(format!(
                                "game.aim: unknown or wrong option '{k}'; options are screen (true/false) and reach (metres)"
                            )));
                        }
                    }
                }
            }
            if !(reach.is_finite() && reach > 0.0 && reach <= voxel_sim::hit::MAX_RANGE) {
                return Err(rt_err(format!(
                    "game.aim: reach must be more than 0 and at most {} m",
                    voxel_sim::hit::MAX_RANGE
                )));
            }
            let mut guard = ac.borrow_mut();
            let acc = &mut **guard;
            let id = EntityId(player);
            let Some(aim) = acc.screen_aim(id) else {
                return Ok((Value::Nil, Value::Nil, Value::Nil));
            };
            // What is under the crosshair: along the camera's line, not
            // counting the player's own body, the distance from the eyes.
            let under = acc
                .sim
                .hit_scan(
                    &mut *acc.world,
                    aim.camera,
                    aim.dir,
                    (reach + aim.camera.distance(aim.eye)).min(voxel_sim::hit::MAX_RANGE),
                    &[id],
                )
                .map(|h| h.point)
                .filter(|p| p.distance(aim.eye) <= reach);
            let (dir, from) = if screen { (aim.dir, aim.camera) } else { (aim.look, aim.eye) };
            let at = match under {
                Some(p) => Value::Table(pos_table(lua, p.to_array())?),
                None => Value::Nil,
            };
            Ok((
                Value::Table(pos_table(lua, dir.to_array())?),
                Value::Table(pos_table(lua, from.to_array())?),
                at,
            ))
        })?,
    )?;
    set(
        "hold",
        scope.create_function(
            move |_, (player, model, arm, how): (Option<u32>, Option<String>, Option<String>, Option<Table>)| {
                let mut a = ac.borrow_mut();
                for m in [&model, &arm].into_iter().flatten().filter(|m| !m.is_empty()) {
                    this.untimed(|| a.session.prefab_object(m))
                        .map_err(|e| rt_err(format!("game.hold: {}", e.message)))?;
                }
                // How it is held: {scale = 1.5, offset = {x, y, z} (right, up,
                // forward, metres), turn = {yaw, pitch, roll} (degrees)}.
                let (scale, offset, turn) = how_held("game.hold", how)?;
                let hand = model.map(|m| Hand {
                    model: (!m.is_empty()).then_some(m),
                    arm: arm.filter(|a| !a.is_empty()),
                    scale,
                    offset,
                    turn,
                });
                a.first_person(player.map(EntityId), |f| f.hand = hand.clone());
                Ok(())
            },
        )?,
    )?;
    set(
        "attach",
        scope.create_function(move |_, (id, part, model, how): (u32, String, Option<String>, Option<Table>)| {
            let mut a = ac.borrow_mut();
            let rig = a
                .sim
                .entities
                .get(&EntityId(id))
                .ok_or_else(|| rt_err(format!("game.attach: there is no entity {id}")))?
                .rig
                .clone();
            // The part must be one the figure is drawn with.
            match &rig {
                Some(r) => {
                    let rig = this
                        .untimed(|| a.session.rig_shared(r))
                        .map_err(|e| rt_err(format!("game.attach: rig '{r}': {}", e.message)))?;
                    if !rig.parts.iter().any(|p| p.name == part) {
                        let names: Vec<&str> = rig.parts.iter().map(|p| p.name.as_str()).collect();
                        return Err(rt_err(format!(
                            "game.attach: rig '{r}' has no part '{part}' (parts: {})",
                            names.join(", ")
                        )));
                    }
                }
                None if part != BODY_PART => {
                    return Err(rt_err(format!(
                        "game.attach: entity {id} has no rig, so its only part is \"{BODY_PART}\" (not '{part}')"
                    )));
                }
                None => {}
            }
            let Some(model) = model.filter(|m| !m.is_empty()) else {
                // No model: take off what that part carries.
                if let Some(e) = a.sim.entities.get_mut(&EntityId(id)) {
                    e.attached.retain(|t| t.part != part);
                }
                return Ok(());
            };
            this.untimed(|| a.session.prefab_object(&model))
                .map_err(|e| rt_err(format!("game.attach: {}", e.message)))?;
            let colours = super::acting::colours_opt(&a, &how, std::slice::from_ref(&model), "game.attach")?.unwrap_or_default();
            let (scale, offset, turn) = how_held("game.attach", how)?;
            let e = a.sim.entities.get_mut(&EntityId(id)).expect("checked above");
            let att = Attachment {
                part,
                model,
                offset,
                turn,
                scale,
                colours,
            };
            // One model per part: a new one replaces the old.
            match e.attached.iter_mut().find(|t| t.part == att.part) {
                Some(t) => *t = att,
                None => {
                    if e.attached.len() >= MAX_ATTACHED {
                        return Err(rt_err(format!(
                            "game.attach: entity {id} already carries {MAX_ATTACHED} models (game.detach one first)"
                        )));
                    }
                    e.attached.push(att);
                }
            }
            Ok(())
        })?,
    )?;
    set(
        "detach",
        scope.create_function(move |_, (id, part): (u32, Option<String>)| {
            let mut a = ac.borrow_mut();
            let Some(e) = a.sim.entities.get_mut(&EntityId(id)) else {
                return Ok(false);
            };
            let before = e.attached.len();
            match part {
                Some(p) => e.attached.retain(|t| t.part != p),
                None => e.attached.clear(),
            }
            Ok(e.attached.len() != before)
        })?,
    )?;
    set(
        "attached",
        scope.create_function(move |lua, id: u32| {
            let a = ac.borrow();
            let out = lua.create_table()?;
            if let Some(e) = a.sim.entities.get(&EntityId(id)) {
                for t in &e.attached {
                    out.set(t.part.as_str(), t.model.as_str())?;
                }
            }
            Ok(out)
        })?,
    )?;
    set(
        "swing",
        scope.create_function(move |_, player: Option<u32>| {
            ac.borrow_mut()
                .first_person(player.map(EntityId), |f| f.swings = f.swings.wrapping_add(1));
            Ok(())
        })?,
    )?;
    set(
        "block_cursor",
        scope.create_function(move |_, (player, size, reach): (Option<u32>, Option<f64>, Option<f64>)| {
            let cursor = match size {
                None => None,
                Some(size) => {
                    let reach = reach.unwrap_or(5.0);
                    if !(0.0625..=16.0).contains(&size) || !(0.5..=100.0).contains(&reach) {
                        return Err(rt_err("game.block_cursor: size 0.0625 to 16 m, reach 0.5 to 100 m"));
                    }
                    Some(BlockCursor { size, reach })
                }
            };
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.cursor = cursor);
            Ok(())
        })?,
    )?;
    set(
        "block_progress",
        scope.create_function(move |_, (player, done): (Option<u32>, Option<f64>)| {
            // Ten steps: what the cracks show, and no more messages than that.
            let done = (done.unwrap_or(0.0).clamp(0.0, 1.0) * 10.0).round() as f32 / 10.0;
            ac.borrow_mut().first_person(player.map(EntityId), |f| f.progress = done);
            Ok(())
        })?,
    )?;
    Ok(())
}

/// Models one entity may carry at once (`game.attach`).
const MAX_ATTACHED: usize = 16;

/// Reads how a model is held or attached: `{scale, offset, turn}`.
#[allow(clippy::type_complexity)]
fn how_held(call: &str, how: Option<Table>) -> mlua::Result<(Option<f64>, Option<[f64; 3]>, Option<[f64; 3]>)> {
    let (mut scale, mut offset, mut turn) = (None, None, None);
    if let Some(t) = how {
        for pair in t.pairs::<String, Value>() {
            let (k, v) = pair?;
            match k.as_str() {
                "scale" => {
                    let s: f64 = match v {
                        Value::Integer(n) => n as f64,
                        Value::Number(n) => n,
                        _ => f64::NAN,
                    };
                    if !(0.05..=10.0).contains(&s) {
                        return Err(rt_err(format!("{call}: scale must be a number from 0.05 to 10")));
                    }
                    scale = Some(s);
                }
                "offset" => {
                    let o = vec3(&v, &format!("{call}: offset"))?;
                    if o.abs().max_element() > 2.0 {
                        return Err(rt_err(format!("{call}: offset is at most 2 metres each way")));
                    }
                    offset = Some(o.to_array());
                }
                "turn" => turn = Some(vec3(&v, &format!("{call}: turn"))?.to_array()),
                // Read by game.attach.
                "colors" | "colours" if call == "game.attach" => {}
                _ => {
                    let more = if call == "game.attach" { ", colors" } else { "" };
                    return Err(rt_err(format!("{call}: unknown option '{k}' (options: scale, offset, turn{more})")));
                }
            }
        }
    }
    Ok((scale, offset, turn))
}
