//! Trying things with joints, wheels and limbs without a game around them
//! (`physics_test`), and saying in words what physics does with a thing.

use std::collections::BTreeMap;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::session::entities::EntityPlace;
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode, Session};
use voxel_net::core::{CoreAccess, GameRules, LogLine, ServerCore};
use voxel_script::{Script, ScriptRules};
use voxel_sim::limp::limb_of;
use voxel_sim::{Entity, EntityId, JointKind, LevelEntity, Sim, SimEvent, TICK_HZ, exact};

/// Longest test, seconds, and most things told of.
const MAX_SECONDS: f64 = 120.0;
const MAX_TOLD: usize = 12;
const MAX_LINES: usize = 60;

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0 + 0.0
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0 + 0.0
}

/// "van", or "prop 12" for one without a name.
fn called(sim: &Sim, id: u32) -> String {
    match sim.entities.get(&EntityId(id)) {
        Some(e) if !e.name.is_empty() => e.name.clone(),
        Some(e) => format!("{} {id}", e.kind),
        None => format!("entity {id} (gone)"),
    }
}

/// A joint now: "hinge 'lid' to frame at 45 degrees".
fn joint_words(sim: &Sim, id: u32, of: u32) -> Option<String> {
    let j = sim.joints.get(&id)?;
    let s = &j.spec;
    let other = if s.a == of {
        s.b.map(|b| called(sim, b))
    } else {
        Some(called(sim, s.a))
    };
    let name = if s.name.is_empty() {
        String::new()
    } else {
        format!(" '{}'", s.name)
    };
    let to = other.unwrap_or_else(|| "the world".into());
    let long = |v: f64| format!("{} m", r2(v));
    let at = match s.kind {
        JointKind::Hinge => format!(" at {} degrees", r1(j.now)),
        JointKind::Ball => format!(" bent {} degrees", r1(j.now)),
        JointKind::Slider => format!(" at {} m", r2(j.now)),
        JointKind::Rope if j.now < j.length - 0.02 => format!(", {}, slack", long(j.length)),
        JointKind::Rope => format!(", {}, taut", long(j.length)),
        JointKind::Spring => format!(", {} long", long(j.now)),
        JointKind::Fixed => String::new(),
    };
    Some(format!("{}{name}{at}, to {to}", s.kind.name()))
}

/// What physics does with an entity now, a few words each; nothing for one
/// it has nothing to do with.
pub fn notes(sim: &Sim, e: &Entity) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(s) = e.seat.as_deref() {
        let on = called(sim, s.on.0);
        out.push(if s.drives {
            format!("drives {on}")
        } else {
            format!("sits on {on}")
        });
    }
    if let Some(l) = e.limp.as_deref() {
        out.push(if l.resting() || l.velocity().length() < 0.2 {
            "lies limp".into()
        } else {
            format!("limp, moving {} m/s", r1(l.velocity().length()))
        });
    }
    let Some(b) = e.body.as_deref() else { return out };
    if b.fixed {
        out.push("held fast".into());
    } else {
        out.push(format!("{} kg", if b.mass() < 10.0 { r2(b.mass()) } else { b.mass().round() }));
        if b.vel.length() > 0.1 {
            out.push(format!("moving {} m/s", r1(b.vel.length())));
        }
        let lean = exact::heading(b.rot).1;
        if lean > 5.0 {
            out.push(format!("leans {} degrees", lean.round()));
        }
        if b.wet > 0.05 {
            out.push(format!("{}% under water", (b.wet * 100.0).round()));
        }
    }
    if let Some(v) = &b.vehicle {
        let (n, on) = (v.wheels.len(), v.wheels.iter().filter(|w| w.ground).count());
        let driver = sim
            .entities
            .values()
            .find(|r| r.seat.as_ref().is_some_and(|s| s.on == e.id && s.drives));
        let mut t = String::from("vehicle");
        if n > 0 {
            t.push_str(&format!(", {on} of {n} wheels on the ground"));
        }
        let slips = v.wheels.iter().filter(|w| w.slips).count();
        if slips > 0 {
            t.push_str(&format!(", {slips} sliding"));
        }
        match driver {
            Some(d) => t.push_str(&format!(", driven by {}", called(sim, d.id.0))),
            None if v.controls.is_none() => t.push_str(", parked"),
            None => t.push_str(", driven by the script"),
        }
        out.push(t);
    }
    let mine: Vec<u32> = sim
        .joints
        .iter()
        .filter(|(_, j)| j.spec.a == e.id.0 || j.spec.b == Some(e.id.0))
        .map(|j| *j.0)
        .collect();
    out.extend(mine.iter().take(4).filter_map(|j| joint_words(sim, *j, e.id.0)));
    if mine.len() > 4 {
        out.push(format!("and {} more joints", mine.len() - 4));
    }
    out
}

fn five() -> f64 {
    5.0
}

fn half() -> f64 {
    0.5
}

/// Things to try, and for how long.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhysicsTest {
    /// Things put into a copy of the open world, as entity_place takes
    /// them. Their `props` have `body`, `joints` and `vehicle`. What stands
    /// in the world already is there too.
    #[serde(default)]
    pub things: Vec<EntityPlace>,
    /// Luau that runs from the start, with all of `game`: joints, pushes,
    /// motors, a driver. The game's own scripts do not run.
    #[serde(default)]
    pub script: Option<String>,
    /// How long to watch, in game time (at most 120).
    #[serde(default = "five")]
    pub seconds: f64,
    /// Say where things are this often, seconds.
    #[serde(default = "half")]
    pub every: f64,
    /// Names of the things to tell of. Left out: all that physics moves.
    #[serde(default)]
    pub watch: Vec<String>,
}

/// How one thing fared.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Fared {
    pub name: String,
    pub id: u32,
    /// The middle of its underside, as entity_place has it.
    pub from: [f64; 3],
    pub to: [f64; 3],
    /// Fastest, m/s.
    pub top_speed: f64,
    /// Furthest it leaned, degrees, and how it leans at the end.
    pub most_lean: f64,
    pub lean: f64,
    /// When it last began to lie still, seconds; none: it moves still.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub still_since: Option<f64>,
    /// Hardest hit, m/s.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardest_hit: Option<f64>,
    /// It fell out of the world or was removed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// How one joint fared.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct JointFared {
    pub id: u32,
    pub what: String,
    /// Least and most: degrees of a hinge or a ball, metres of the others.
    pub least: f64,
    pub most: f64,
    pub now: f64,
    /// The hardest it was pulled, newtons: choose `strength` by it.
    pub hardest_pull: f64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub broke: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PhysicsReport {
    /// In words: how each thing ended.
    pub summary: Vec<String>,
    pub things: Vec<Fared>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<JointFared>,
    /// What happened, with the second it happened in.
    pub events: Vec<String>,
    /// Where things were, every so often.
    pub timeline: Vec<String>,
    /// What scripts logged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
    /// Errors: of scripts, and of bodies and joints asked for in `props`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    /// The slowest tick, milliseconds (a game has 33).
    pub slowest_tick_ms: f64,
}

/// Keeps what happens and passes it on.
struct Ear {
    heard: std::sync::Arc<std::sync::Mutex<Vec<SimEvent>>>,
    inner: Option<Box<dyn GameRules>>,
}

impl GameRules for Ear {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        self.heard.lock().expect("no panic while held").extend(events.iter().cloned());
        if let Some(r) = &mut self.inner {
            r.on_tick(core, events);
        }
    }
}

fn told(p: [f64; 3]) -> String {
    format!("{}, {}, {}", r2(p[0]), r2(p[1]), r2(p[2]))
}

fn moves(e: &Entity) -> bool {
    e.body.is_some() || e.limp.is_some()
}

fn motion(e: &Entity) -> (f64, f64) {
    match (&e.body, &e.limp) {
        (Some(b), _) => (b.vel.length(), exact::heading(b.rot).1),
        (_, Some(l)) => (l.velocity().length(), 0.0),
        _ => (0.0, 0.0),
    }
}

/// Runs it in a copy of the open world.
pub fn try_out(s: &mut Session, q: &PhysicsTest, cancel: &Cancel) -> ApiResult<PhysicsReport> {
    if !(q.seconds > 0.0 && q.seconds <= MAX_SECONDS) {
        return Err(ApiError::invalid("seconds", format!("more than 0 and at most {MAX_SECONDS}")));
    }
    if !(q.every.is_finite() && q.every >= 0.03) {
        return Err(ApiError::invalid("every", "at least 0.03 seconds"));
    }
    for (i, t) in q.things.iter().enumerate() {
        let at = |f: &str| format!("things[{i}].{f}");
        if !t.pos.iter().all(|c| c.is_finite() && c.abs() < 1e6) {
            return Err(ApiError::invalid(at("pos"), "three finite numbers of metres"));
        }
        if let Some(m) = t.model.as_deref().filter(|m| !m.is_empty()) {
            s.prefab_object(m).map_err(|e| e.with_field(at("model")))?;
        }
        if let Some(r) = t.rig.as_deref().filter(|m| !m.is_empty()) {
            s.rig_shared(r).map_err(|e| e.with_field(at("rig")))?;
        }
    }
    let (world, files) = s.snapshot_files()?;
    let dir = tempfile::tempdir().map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
    let failed = |e: String| ApiError::new(ErrorCode::FailedPrecondition, format!("could not start the test: {e}"));
    let mut core = ServerCore::new(&dir.path().join("server"), &world, files, "physics").map_err(|e| failed(e.to_string()))?;
    let inner: Option<Box<dyn GameRules>> = match &q.script {
        Some(text) => {
            let script = Script {
                name: "test".into(),
                source: text.clone(),
            };
            Some(Box::new(
                ScriptRules::new(vec![script]).map_err(|e| ApiError::invalid("script", e.to_string()))?,
            ))
        }
        None => None,
    };
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    core.rules = Some(Box::new(Ear {
        heard: heard.clone(),
        inner,
    }));
    for t in &q.things {
        let e = LevelEntity {
            id: 0,
            kind: t.kind.clone(),
            name: t.name.clone(),
            pos: t.pos,
            yaw: t.yaw,
            model: t.model.clone().filter(|m| !m.is_empty()),
            size: t.size,
            script: None,
            rig: t.rig.clone().filter(|m| !m.is_empty()),
            props: t.props.clone(),
        };
        core.sim.spawn(Entity::from_level(&e));
    }

    let mut rep = PhysicsReport {
        summary: Vec::new(),
        things: Vec::new(),
        joints: Vec::new(),
        events: Vec::new(),
        timeline: Vec::new(),
        log: Vec::new(),
        errors: Vec::new(),
        slowest_tick_ms: 0.0,
    };
    let mut things: BTreeMap<u32, Fared> = BTreeMap::new();
    let mut joints: BTreeMap<u32, JointFared> = BTreeMap::new();
    let ticks = (q.seconds * TICK_HZ as f64).round().max(1.0) as u64;
    let step = ((q.every * TICK_HZ as f64).round() as u64).max(1);
    for tick in 0..=ticks {
        cancel.check()?;
        let began = std::time::Instant::now();
        core.tick();
        rep.slowest_tick_ms = rep.slowest_tick_ms.max(began.elapsed().as_secs_f64() * 1000.0);
        let t = r2(tick as f64 / TICK_HZ as f64);
        for l in core.log.drain(..) {
            let (list, text) = match l {
                LogLine::Info(s) => (&mut rep.log, s),
                LogLine::Error(s) => (&mut rep.errors, s),
            };
            if list.len() < MAX_LINES && !list.contains(&text) {
                list.push(text);
            }
        }
        let sim = &core.sim;
        for e in sim.entities.values() {
            let wanted = q.watch.contains(&e.name) || q.watch.is_empty() && moves(e);
            if !wanted && !things.contains_key(&e.id.0) || things.len() >= MAX_TOLD && !things.contains_key(&e.id.0) {
                continue;
            }
            let (speed, lean) = motion(e);
            let at = foot(e).to_array();
            let f = things.entry(e.id.0).or_insert_with(|| Fared {
                name: called(sim, e.id.0),
                id: e.id.0,
                from: at,
                to: at,
                top_speed: 0.0,
                most_lean: 0.0,
                lean: 0.0,
                still_since: None,
                hardest_hit: None,
                gone: false,
            });
            let step = DVec3::from_array(f.to).distance(foot(e));
            f.to = at;
            f.top_speed = f.top_speed.max(speed);
            (f.lean, f.most_lean) = (lean, f.most_lean.max(lean));
            if speed < 0.05 && step < 0.003 {
                f.still_since = f.still_since.or(Some(t));
            } else {
                f.still_since = None;
            }
        }
        for (id, j) in &sim.joints {
            if limb_of(EntityId(j.spec.a)).is_some() || joints.len() >= 32 && !joints.contains_key(id) {
                continue;
            }
            let f = joints.entry(*id).or_insert_with(|| JointFared {
                id: *id,
                what: format!("{}: {}", called(sim, j.spec.a), joint_words(sim, *id, j.spec.a).unwrap_or_default()),
                least: j.now,
                most: j.now,
                now: j.now,
                hardest_pull: 0.0,
                broke: false,
            });
            f.now = j.now;
            (f.least, f.most) = (f.least.min(j.now), f.most.max(j.now));
            f.hardest_pull = f.hardest_pull.max(j.pull);
        }
        for ev in heard.lock().expect("no panic while held").drain(..) {
            let name = |id: &EntityId| things.get(&id.0).map_or_else(|| called(sim, id.0), |f| f.name.clone());
            let text = match &ev {
                SimEvent::Impact { entity, speed } => {
                    let name = name(entity);
                    if let Some(f) = things.get_mut(&entity.0) {
                        f.hardest_hit = Some(f.hardest_hit.unwrap_or(0.0).max(*speed));
                    }
                    format!("{name} hit something at {} m/s", r1(*speed))
                }
                SimEvent::JointBroke { joint, name: j, a, .. } => {
                    if let Some(f) = joints.get_mut(joint) {
                        f.broke = true;
                    }
                    let j = if j.is_empty() {
                        format!("joint {joint}")
                    } else {
                        format!("joint '{j}'")
                    };
                    format!("{j} of {} was pulled apart", name(a))
                }
                SimEvent::RunInto { entity, by, speed } => format!("{} ran into {} at {} m/s", name(by), name(entity), r1(*speed)),
                SimEvent::GotUp { entity } => format!("{} got up", name(entity)),
                SimEvent::FellOut { entity } => format!("{} fell out of the world", name(entity)),
                SimEvent::Broken { entity, .. } => format!("{} broke", name(entity)),
                SimEvent::BrokeOff { voxels, .. } => format!("a piece of the world broke off ({voxels} voxels)"),
                _ => continue,
            };
            if rep.events.len() < MAX_LINES {
                rep.events.push(format!("{t} s: {text}"));
            }
        }
        for f in things.values_mut() {
            f.gone = !sim.entities.contains_key(&EntityId(f.id));
        }
        if tick % step == 0 && rep.timeline.len() < MAX_LINES * 2 {
            for id in things.keys() {
                let Some(e) = sim.entities.get(&EntityId(*id)) else { continue };
                let mut line = format!(
                    "{t} s: {} at {}, facing {}",
                    called(sim, *id),
                    told(foot(e).to_array()),
                    facing(e).round()
                );
                for n in notes(sim, e) {
                    line.push_str("; ");
                    line.push_str(&n);
                }
                rep.timeline.push(line);
            }
        }
    }
    if let Some(n) = q.watch.iter().find(|n| !things.values().any(|f| f.name == **n)) {
        return Err(ApiError::invalid("watch", format!("nothing is named '{n}'")));
    }
    for f in things.values_mut() {
        rep.summary.push(sentence(f));
        (f.from, f.to) = (f.from.map(r2), f.to.map(r2));
        (f.top_speed, f.most_lean, f.lean) = (r1(f.top_speed), r1(f.most_lean), r1(f.lean));
        f.hardest_hit = f.hardest_hit.map(r1);
    }
    for j in joints.values_mut() {
        if let Some(w) = core.sim.joints.get(&j.id).and_then(|s| joint_words(&core.sim, j.id, s.spec.a)) {
            j.what = format!("{}: {w}", called(&core.sim, core.sim.joints[&j.id].spec.a));
        }
        (j.least, j.most, j.now, j.hardest_pull) = (r2(j.least), r2(j.most), r2(j.now), j.hardest_pull.round());
    }
    if things.is_empty() {
        rep.summary
            .push("physics moves nothing here: give a thing a body, joints or vehicle in its props, or do it in script".into());
    }
    rep.slowest_tick_ms = r2(rep.slowest_tick_ms);
    rep.things = things.into_values().collect();
    rep.joints = joints.into_values().collect();
    Ok(rep)
}

/// The middle of its underside, as things are placed by.
fn foot(e: &Entity) -> DVec3 {
    match &e.body {
        Some(b) => b.pos + b.rot * voxel_sim::riding::foot(e, b),
        None => e.pos(),
    }
}

fn facing(e: &Entity) -> f64 {
    e.body.as_ref().map_or(e.yaw, |b| exact::heading(b.rot).0)
}

fn sentence(f: &Fared) -> String {
    if f.gone {
        return format!("{} is gone (it fell out of the world, broke or was removed)", f.name);
    }
    let far = DVec3::from_array(f.to).distance(DVec3::from_array(f.from));
    let mut t = if far < 0.05 {
        format!("{} stayed at {}", f.name, told(f.to))
    } else {
        format!("{} went {} m, from {} to {}", f.name, r1(far), told(f.from), told(f.to))
    };
    match f.still_since {
        Some(s) if far >= 0.05 => t.push_str(&format!(", and lies still since {s} s")),
        None => t.push_str(", and still moves"),
        _ => {}
    }
    if f.lean > 60.0 {
        t.push_str(&format!("; it tipped over (leans {} degrees)", f.lean.round()));
    } else if f.most_lean > 15.0 {
        t.push_str(&format!("; it leaned {} degrees at the most", f.most_lean.round()));
    }
    if let Some(h) = f.hardest_hit {
        t.push_str(&format!("; its hardest hit was {} m/s", r1(h)));
    }
    t
}
