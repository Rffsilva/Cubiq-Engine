//! Blows in a running game: they break the world, the objects that can be
//! broken, and push what lies loose.
//!
//! An entity with a model can be broken when it has a `breaks` property
//! (see [`Breaks`]). It is then solid: a body that stands still until it is
//! broken or loses the ground under it. A blow divides its voxels into
//! cells (see `voxel_api::fracture`); those within reach come loose, and
//! whatever is no longer joined to the foot falls too.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::breaking::{Blow, Breaking, Cue, Strength, Strengths};
use voxel_api::fracture::{Cut, MAX_CELLS, MAX_CUTS, Style, crop, labels, parse_name, piece_name};
use voxel_sim::body::{Body, YOUNG};
use voxel_sim::{Entity, EntityId, SimEvent, VoxelWorld};

use crate::core::{CoreAccess, LogLine};
use crate::proto::{EffectCue, SoundCue};

/// The property that makes an entity breakable.
pub const BREAKS: &str = "breaks";
/// How far it is on the way to breaking, 0 to 1 (for scripts and players).
pub const CRACKED: &str = "cracked";
/// Pieces smaller than a cube of this side are dust, metres.
const CRUMB: f64 = 0.04;
/// Pieces smaller than a cube of this side do not break again.
const LEAST_AGAIN: f64 = 0.16;
/// Speed pieces fly at when a blow does not say, m/s.
pub const USUAL_PUSH: f64 = 4.0;

fn usual_strength() -> Strength {
    Strength::Number(3.0)
}

/// How an entity breaks: its `breaks` property.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Breaks {
    /// Power it takes, all blows together (weak ones add up). "never":
    /// solid, but nothing breaks it.
    #[serde(default = "usual_strength")]
    pub strength: Strength,
    /// stone (lumps), wood (splinters) or glass (many shards). Default:
    /// from its material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// About how many pieces, 2 to 64. Default: by its size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pieces: Option<u8>,
    /// Loose, it breaks when it hits something this fast, m/s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<f64>,
    /// Stays up with nothing under it (a lamp on a wall).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hangs: bool,
    /// Starts loose: it can be pushed and falls.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loose: bool,
}

impl Default for Breaks {
    fn default() -> Self {
        serde_json::from_str("{}").expect("all fields have defaults")
    }
}

impl Breaks {
    /// Read from the property (`true` means all defaults).
    pub fn read(v: &serde_json::Value) -> Result<Breaks, String> {
        let b: Breaks = match v {
            serde_json::Value::Bool(true) => Breaks::default(),
            // An empty Lua table arrives as a list.
            serde_json::Value::Array(a) if a.is_empty() => Breaks::default(),
            v => serde_json::from_value(v.clone())
                .map_err(|e| format!("breaks: {e} (fields: strength, style = stone | wood | glass, pieces, drop, hangs, loose)"))?,
        };
        if b.strength.value().is_none() {
            return Err("breaks.strength is a number from 0 to 1000000, or \"never\"".into());
        }
        if b.pieces.is_some_and(|p| !(2..=MAX_CELLS as u8).contains(&p)) {
            return Err(format!("breaks.pieces must be 2 to {MAX_CELLS}"));
        }
        if b.drop.is_some_and(|d| !(d > 0.0 && d <= 100.0)) {
            return Err("breaks.drop is a speed, more than 0 and at most 100 m/s".into());
        }
        Ok(b)
    }
}

/// What can break in the running game.
#[derive(Clone, Debug, Default)]
pub struct Rules {
    pub now: Breaking,
    pub ready: Strengths,
    /// Entities whose `breaks`, `body` or `joints` was wrong: said once.
    pub(crate) wrong: std::collections::HashSet<EntityId>,
    /// Entities whose `joints` are made.
    pub(crate) joined: std::collections::HashSet<EntityId>,
}

impl Rules {
    pub fn new(now: Breaking, ready: Strengths) -> Self {
        Self {
            now,
            ready,
            wrong: Default::default(),
            joined: Default::default(),
        }
    }
}

/// A blow in a running game.
#[derive(Clone, Copy, Debug)]
pub struct Strike {
    pub at: DVec3,
    pub reach: f64,
    pub power: f64,
    /// Where it pushes; none: away from its middle.
    pub dir: Option<DVec3>,
    /// Speed of the pieces, m/s.
    pub push: f64,
    /// Most chunks out of the world.
    pub chunks: usize,
    /// Break the world, objects.
    pub world: bool,
    pub objects: bool,
    pub by: Option<EntityId>,
}

/// What it did.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Struck {
    /// Voxels of the world broken out, by material.
    pub broken: BTreeMap<String, usize>,
    /// What held within reach: materials, kept places.
    pub held: BTreeMap<String, usize>,
    /// Objects that broke.
    pub objects: Vec<u32>,
    /// Objects that were hit and held, and how far they are cracked.
    pub cracked: BTreeMap<u32, f64>,
    /// The new loose pieces.
    pub pieces: Vec<u32>,
}

/// A rolled direction, length up to 1.
fn dice(seed: &mut u64) -> DVec3 {
    let mut one = || {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (*seed >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0
    };
    DVec3::new(one(), one(), one())
}

impl CoreAccess<'_> {
    /// A body made of a piece, flying.
    fn throw(
        &mut self,
        name: String,
        (middle, rot): (DVec3, DQuat),
        material: &str,
        s: &Strike,
        base: (DVec3, DVec3),
        seed: &mut u64,
    ) -> Option<Entity> {
        let (_, model, voxel) = self.session.prefab_object(&name).ok()?;
        let solid: Vec<bool> = model.voxels().iter().map(|v| *v != 0).collect();
        let mut body = Body::from_voxels(model.size(), solid, voxel, middle)?;
        body.rot = rot;
        if Style::of(material) == Style::Wood || material.contains("leaves") || material == "undergrowth" {
            body.density = 600.0;
        }
        let out = (middle - s.at).normalize_or_zero();
        let way = s.dir.map_or(out, |d| d * 0.75 + out * 0.45);
        // Far pieces and heavy ones get less of it.
        let near = 1.0 / (1.0 + (middle.distance(s.at) / s.reach).powi(2));
        let light = (0.15 / (0.15 + body.mass() / 2400.0)).sqrt();
        let speed = s.push * near * light;
        body.vel = base.0 + (way + DVec3::Y * 0.35 + dice(seed) * 0.3) * speed;
        body.ang = base.1 + dice(seed) * (speed * 1.2).min(9.0);
        let mut e = Entity::new("debris", middle.to_array());
        e.size = Some((model.size().as_dvec3() * voxel).to_array());
        e.model = Some(name);
        e.rot = Some(rot.to_array());
        e.props.insert("material".into(), material.into());
        e.body = Some(Box::new(body));
        Some(e)
    }

    /// Strike the game's world and objects.
    pub fn strike(&mut self, s: &Strike) -> Result<Struck, String> {
        if !s.at.is_finite() {
            return Err("pos must be three finite numbers".into());
        }
        let mut out = Struck::default();
        let mut seed = self.sim.tick.wrapping_mul(0x9e37_79b9)
            ^ s.at.x.to_bits()
            ^ s.at.z.to_bits().rotate_left(17)
            ^ s.at.y.to_bits().rotate_left(31);
        // Objects first: the chunks of the world are not hit by the blow
        // that made them.
        let hit: Vec<EntityId> = if s.objects {
            self.sim
                .entities
                .values()
                .filter(|e| s.by != Some(e.id))
                .filter_map(|e| Some((e.id, e.body.as_ref()?)))
                .filter(|(_, b)| (b.pos - s.at).length() < b.radius + s.reach)
                .filter(|(_, b)| b.nearest(s.at).is_some_and(|p| p.distance(s.at) <= s.reach))
                .map(|x| x.0)
                .collect()
        } else {
            Vec::new()
        };
        for id in hit {
            self.strike_object(id, s, &mut seed, &mut out);
        }
        if s.world {
            let blow = Blow {
                at: s.at,
                reach: s.reach,
                power: s.power,
                chunks: s.chunks,
                seed: seed as u32,
            };
            let d = self.session.strike_world(&blow, &self.breaking.ready).map_err(|e| e.message)?;
            if let Some([lo, hi]) = d.hole {
                self.world.forget(DVec3::from_array(lo) - 0.1, DVec3::from_array(hi) + 0.1);
            }
            let material = d.broken.iter().max_by_key(|m| *m.1).map(|m| m.0.clone());
            let kin = seed | 1;
            for c in d.chunks {
                let material = self.session.materials().label(c.material);
                if let Some(mut e) = self.throw(c.model, (c.middle, DQuat::IDENTITY), &material, s, Default::default(), &mut seed) {
                    if let Some(b) = &mut e.body {
                        (b.kin, b.young) = (kin, YOUNG);
                    }
                    out.pieces.push(self.sim.spawn(e).0);
                }
            }
            if material.is_some() {
                self.crash(s.at, material, s.dir, (s.reach * 0.8).clamp(0.3, 1.0) as f32);
            }
            out.broken = d.broken;
            for (what, n) in d.held {
                *out.held.entry(what).or_default() += n;
            }
        }
        // Nothing gave way: a blow that will do it, or one that never does.
        if out.broken.is_empty() && out.objects.is_empty() {
            let cues = &self.breaking.now.cues;
            let cue = if out.cracked.values().any(|c| *c > 0.0) {
                Some(cues.cracked.clone())
            } else if out.held.is_empty() {
                None
            } else {
                Some(cues.held.clone())
            };
            if let Some(cue) = cue {
                let known = |m: &&String| self.session.materials().resolve("material", &m.as_str().into()).is_ok();
                let material = out.held.iter().max_by_key(|h| *h.1).map(|h| h.0).filter(known).cloned();
                let back = s.dir.map(|d| -d);
                self.show(&cue, s.at, material, back, 0.6);
            }
        }
        Ok(out)
    }

    /// The sound and dust of something breaking.
    fn crash(&mut self, at: DVec3, material: Option<String>, dir: Option<DVec3>, volume: f32) {
        let cue = self.breaking.now.cues.broken.clone();
        self.show(&cue, at, material, dir, volume);
    }

    fn show(&mut self, cue: &Cue, at: DVec3, material: Option<String>, dir: Option<DVec3>, volume: f32) {
        if !cue.effect.is_empty() {
            let fx = EffectCue {
                name: cue.effect.clone(),
                pos: at.to_array(),
                dir: dir.map(|d| d.to_array()),
                material: material.clone(),
            };
            self.effect(fx, None);
        }
        if !cue.sound.is_empty() {
            let sound = SoundCue {
                group: None,
                name: cue.sound.clone(),
                pos: Some(at.to_array()),
                volume,
                material,
                by: None,
            };
            self.sound(sound, None);
        }
    }

    /// How an entity breaks, if it does: its own property, or for the
    /// world's debris the strength of its material.
    fn how(&self, e: &Entity) -> Option<Breaks> {
        if let Some(v) = e.props.get(BREAKS) {
            return Breaks::read(v).ok();
        }
        if e.kind != "debris" {
            return None;
        }
        let m = e.props.get("material")?.as_str()?;
        let id = self.session.materials().resolve("material", &m.into()).ok()?;
        Some(Breaks {
            strength: Strength::of(self.breaking.ready.of(id)),
            ..Default::default()
        })
    }

    fn strike_object(&mut self, id: EntityId, s: &Strike, seed: &mut u64, out: &mut Struck) {
        let Some(e) = self.sim.entities.get(&id) else { return };
        let how = self.how(e);
        let (Some(body), Some(name)) = (e.body.as_ref(), e.model.clone()) else {
            return;
        };
        let kept = self.breaking.ready.kept(body.pos).map(|k| k.name.clone());
        let strength = how.as_ref().and_then(|h| h.strength.value()).filter(|_| kept.is_none());
        let deep = parse_name(&name).map_or(MAX_CUTS, |n| n.1.len());
        let small = deep > 0 && body.count() as f64 * body.voxel_size.powi(3) < LEAST_AGAIN.powi(3);
        let mut whole = strength.is_none_or(|v| v.is_infinite()) || deep >= MAX_CUTS || small;
        if let Some(k) = kept {
            *out.held.entry(k).or_default() += body.count();
        }
        if let (false, Some(v)) = (whole, strength) {
            // Blows add up; one at the edge of its reach does less.
            let d = body.nearest(s.at).map_or(0.0, |p| p.distance(s.at)) / s.reach;
            let was = e.props.get(CRACKED).and_then(|c| c.as_f64()).unwrap_or(0.0);
            let now = was + s.power * (1.0 - 0.5 * d) / v.max(1e-9);
            if now < 0.999 {
                let now = (now * 1000.0).round() / 1000.0;
                out.cracked.insert(id.0, now);
                if let Some(e) = self.sim.entities.get_mut(&id) {
                    e.props.insert(CRACKED.into(), now.into());
                }
                whole = true;
            }
        } else if strength.is_some_and(|v| v.is_infinite()) {
            out.cracked.insert(id.0, 0.0);
            let made_of = self
                .session
                .prefab_object(&name)
                .ok()
                .and_then(|(_, m, _)| m.voxels().iter().find(|v| **v != 0).map(|v| self.session.materials().label(*v)));
            *out.held.entry(made_of.unwrap_or(name)).or_default() += body.count();
        }
        if whole || !self.shatter(id, how.unwrap_or_default(), s, seed, out) {
            // It holds: a loose one is pushed.
            if let Some(b) = self.sim.entities.get_mut(&id).and_then(|e| e.body.as_mut())
                && !b.fixed
            {
                let way = s.dir.unwrap_or_else(|| (b.pos - s.at).normalize_or(DVec3::Y));
                let light = (0.15 / (0.15 + b.mass() / 2400.0)).sqrt();
                b.wake();
                b.vel += (way + DVec3::Y * 0.3) * s.push * light;
                b.ang += dice(seed) * (s.push * light).min(6.0);
            }
        }
    }

    /// Break one object. False when it cannot be divided.
    fn shatter(&mut self, id: EntityId, how: Breaks, s: &Strike, seed: &mut u64, out: &mut Struck) -> bool {
        let Some(e) = self.sim.entities.get(&id).cloned() else {
            return false;
        };
        let (Some(body), Some(name)) = (e.body.as_deref(), e.model.clone()) else {
            return false;
        };
        let Ok((hash, model, own)) = self.session.prefab_object(&name) else {
            return false;
        };
        let voxel = body.voxel_size;
        let half = model.size().as_dvec3() * 0.5;
        let near = body.nearest(s.at).unwrap_or(body.pos);
        let hit = (body.rot.inverse() * (near - body.pos) / voxel + half).floor().as_ivec3();
        let hit = hit.clamp(IVec3::ZERO, model.size() - IVec3::ONE);
        let voxels = model.voxels();
        let count = body.count();
        let material = e
            .props
            .get("material")
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .or_else(|| voxels.iter().find(|v| **v != 0).map(|m| self.session.materials().label(*m)))
            .unwrap_or_default();
        let style = how.style.unwrap_or_else(|| Style::of(&material));
        let crumb = ((CRUMB / voxel).powi(3) as usize).max(4);
        let volume = count as f64 * voxel.powi(3);
        let usual = match style {
            Style::Glass => 14.0 + 30.0 * volume.cbrt(),
            _ => 7.0 + 14.0 * volume.cbrt(),
        };
        let mut cut = Cut {
            hit,
            reach: ((s.reach / voxel).round() as i32).clamp(1, 4096),
            cells: how
                .pieces
                .unwrap_or(usual.min(32.0) as u8)
                .min((count / crumb).clamp(2, MAX_CELLS) as u8),
            seed: *seed as u32,
            style,
            keep: 0,
        };
        dice(seed);
        let known = labels(&hash, &model, &cut);
        let (cells, labels) = &*known;
        let n = cells.len();
        if n < 2 {
            return false;
        }
        // Which cells touch, which stand on the foot.
        let size = model.size();
        let mut touch = vec![0u64; n];
        let mut foot = 0u64;
        let mut much = vec![0usize; n];
        let mut near_hit = vec![f64::MAX; n];
        let mut i = 0;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let c = labels[i] as usize;
                    if c < n {
                        much[c] += 1;
                        if y == 0 {
                            foot |= 1 << c;
                        }
                        let d = (IVec3::new(x, y, z) - hit).as_dvec3().length();
                        near_hit[c] = near_hit[c].min(d);
                        for (at, step) in [(x + 1 < size.x, 1), (y + 1 < size.y, size.x), (z + 1 < size.z, size.x * size.y)] {
                            if at {
                                let o = labels[i + step as usize] as usize;
                                if o < n && o != c {
                                    touch[c] |= 1 << o;
                                    touch[o] |= 1 << c;
                                }
                            }
                        }
                    }
                    i += 1;
                }
            }
        }
        // Those within reach come off alone; glass goes everywhere.
        let first = (0..n).min_by(|a, b| near_hit[*a].total_cmp(&near_hit[*b])).unwrap_or(0);
        let off = |c: usize| {
            let d = (cells.seeds[c].as_dvec3() - hit.as_dvec3()).length() * voxel;
            c == first || style == Style::Glass || d <= s.reach
        };
        let mut groups: Vec<u64> = Vec::new();
        let mut seen = 0u64;
        for c in (0..n).filter(|c| much[*c] > 0) {
            if seen >> c & 1 == 1 {
                continue;
            }
            let mut g = 1u64 << c;
            if !off(c) {
                let mut todo = vec![c];
                while let Some(a) = todo.pop() {
                    for b in (0..n).filter(|b| touch[a] >> b & 1 == 1) {
                        if g >> b & 1 == 0 && !off(b) {
                            g |= 1 << b;
                            todo.push(b);
                        }
                    }
                }
            }
            seen |= g;
            groups.push(g);
        }
        // What stays: the part on the foot, or of a loose thing the
        // biggest.
        let weight = |g: u64| (0..n).filter(|c| g >> c & 1 == 1).map(|c| much[c]).sum::<usize>();
        let stays = groups
            .iter()
            .copied()
            .filter(|g| g.count_ones() > 1 || !off(g.trailing_zeros() as usize))
            .filter(|g| !body.fixed || how.hangs || g & foot != 0)
            .max_by_key(|g| weight(*g));
        let motion = (body.vel, body.ang);
        let rot = body.rot;
        let middle = |lo: IVec3, size: IVec3| body.pos + rot * ((lo.as_dvec3() + size.as_dvec3() * 0.5 - half) * voxel);
        let mut pieces = Vec::new();
        let kin = (id.0 as u64) << 32 | cut.seed as u64 | 1;
        for g in &groups {
            if weight(*g) < crumb || Some(*g) == stays {
                continue;
            }
            let Some((lo, m)) = crop(&model, |i| g >> labels[i].min(63) & 1 == 1 && labels[i] != u8::MAX) else {
                continue;
            };
            cut.keep = *g;
            let made = self.throw(piece_name(&name, &cut), (middle(lo, m.size()), rot), &material, s, motion, seed);
            let Some(mut p) = made else { continue };
            // Bigger or smaller than its model.
            if voxel != own
                && let Some(b) = p.body.take()
            {
                let solid = m.voxels().iter().map(|v| *v != 0).collect();
                let Some(mut new) = Body::from_voxels(m.size(), solid, voxel, b.pos) else {
                    continue;
                };
                (new.rot, new.vel, new.ang, new.density) = (b.rot, b.vel, b.ang, b.density);
                p.size = Some((m.size().as_dvec3() * voxel).to_array());
                p.scale = Some(voxel / own);
                p.body = Some(Box::new(new));
            }
            if let Some(b) = &mut p.body {
                (b.kin, b.young) = (kin, YOUNG);
            }
            p.name = e.name.clone();
            let again = Breaks {
                loose: true,
                hangs: false,
                pieces: None,
                style: Some(style),
                ..how.clone()
            };
            p.props.insert(BREAKS.into(), serde_json::to_value(&again).unwrap_or_default());
            pieces.push(p);
        }
        let mut gone = true;
        if let Some(g) = stays {
            cut.keep = g;
            if let Some((lo, m)) = crop(&model, |i| labels[i] != u8::MAX && g >> labels[i].min(63) & 1 == 1) {
                let solid = m.voxels().iter().map(|v| *v != 0).collect();
                let at = middle(lo, m.size());
                if let (Some(mut b), Some(left)) = (Body::from_voxels(m.size(), solid, voxel, at), self.sim.entities.get_mut(&id)) {
                    (b.rot, b.vel, b.ang, b.density, b.fixed) = (rot, motion.0, motion.1, body.density, body.fixed);
                    b.like(body);
                    let size = m.size().as_dvec3() * voxel;
                    left.size = Some(size.to_array());
                    left.model = Some(piece_name(&name, &cut));
                    left.pos = if left.rot.is_some() { at } else { at - DVec3::Y * size.y * 0.5 }.to_array();
                    left.props.remove(CRACKED);
                    left.props.insert("broken".into(), true.into());
                    (b.kin, b.young) = (kin, YOUNG);
                    left.body = Some(Box::new(b));
                    gone = false;
                    self.sim.joints_moved(id, body.pos - at);
                }
            }
        }
        if gone {
            self.sim.remove(id);
        }
        out.objects.push(id.0);
        let made: Vec<u32> = pieces.into_iter().map(|p| self.sim.spawn(p).0).collect();
        self.crash(near, Some(material), s.dir, (volume.cbrt() * 1.5).clamp(0.3, 1.0) as f32);
        if self.events.len() < 256 {
            self.events.push(SimEvent::Broken {
                entity: id,
                name: e.name.clone(),
                pos: e.pos,
                by: s.by,
                pieces: made.len(),
                gone,
            });
        }
        out.pieces.extend(made);
        true
    }

    /// Entities that can break become solid; ones that stand on nothing
    /// come loose; loose ones that hit hard break. Once a tick.
    pub(crate) fn tend_breakables(&mut self, events: &[SimEvent]) {
        let tick = self.sim.tick;
        let mut new = Vec::new();
        for e in self.sim.entities.values_mut() {
            let Some(v) = e.props.get(BREAKS) else { continue };
            match &mut e.body {
                None => {
                    if e.model.is_some()
                        && !e.props.contains_key(crate::bodies::BODY)
                        && e.character.is_none()
                        && !self.breaking.wrong.contains(&e.id)
                    {
                        new.push((e.id, Breaks::read(v)));
                    }
                }
                // A script moved it.
                Some(b) if b.fixed && e.rot.is_none() => {
                    let turn = DQuat::from_rotation_y(-e.yaw.to_radians());
                    let h = b.size.y as f64 * b.voxel_size * 0.5;
                    b.pos = DVec3::from_array(e.pos) + DVec3::Y * h;
                    b.rot = turn;
                }
                Some(_) => {}
            }
        }
        for (id, how) in new {
            if let Err(why) = how.and_then(|h| self.make_solid(id, &h)) {
                self.breaking.wrong.insert(id);
                let name = self.sim.entities.get(&id).map(|e| e.name.clone()).unwrap_or_default();
                self.log.push(LogLine::Error(format!("entity {} '{name}': {why}", id.0)));
            }
        }
        // Does the ground still hold them? A few each tick.
        let mut fall = Vec::new();
        let (sim, world) = (&*self.sim, &mut *self.world);
        for e in sim.entities.values() {
            if !(e.id.0 as u64 + tick).is_multiple_of(4) {
                continue;
            }
            let Some(b) = e.body.as_ref().filter(|b| b.fixed && e.props.contains_key(BREAKS)) else {
                continue;
            };
            let hangs = e.props.contains_key(crate::bodies::BODY);
            let hangs = hangs || e.props.get(BREAKS).and_then(|v| Breaks::read(v).ok()).is_some_and(|h| h.hangs);
            if !hangs && !stands(sim, world, e.id, b) {
                fall.push(e.id);
            }
        }
        for id in fall {
            if let Some(e) = self.sim.entities.get_mut(&id)
                && let Some(b) = &mut e.body
            {
                b.fixed = false;
                b.wake();
                e.pos = b.pos.to_array();
                e.rot = Some(b.rot.to_array());
            }
        }
        for ev in events {
            let SimEvent::Impact { entity, speed } = ev else { continue };
            let Some(e) = self.sim.entities.get(entity) else { continue };
            let (Some(how), Some(b)) = (e.props.get(BREAKS).and_then(|v| Breaks::read(v).ok()), &e.body) else {
                continue;
            };
            if how.drop.is_none_or(|d| *speed < d) {
                continue;
            }
            // From where it landed.
            let low = b.points.iter().map(|p| b.pos + b.rot * *p).min_by(|a, c| a.y.total_cmp(&c.y));
            let s = Strike {
                at: low.unwrap_or(b.pos),
                reach: b.radius.max(0.1),
                power: how.strength.value().unwrap_or(1.0) * 2.0,
                dir: None,
                push: speed * 0.25,
                chunks: 0,
                world: false,
                objects: false,
                by: None,
            };
            let mut seed = tick ^ (entity.0 as u64) << 20;
            self.strike_object(*entity, &s, &mut seed, &mut Struck::default());
        }
    }

    fn make_solid(&mut self, id: EntityId, how: &Breaks) -> Result<(), String> {
        let Some(e) = self.sim.entities.get(&id) else { return Ok(()) };
        if e.rig.is_some() {
            return Err("figures with a rig do not break; give `breaks` to things that have a model".into());
        }
        let name = e.model.clone().unwrap_or_default();
        let (_, model, voxel) = self.session.prefab_object(&name).map_err(|e| e.message)?;
        let voxel = voxel * e.scale.unwrap_or(1.0);
        let size = model.size().as_dvec3() * voxel;
        let voxels = model.voxels();
        let solid = voxels.iter().map(|v| *v != 0).collect();
        let material = voxels.iter().find(|v| **v != 0).map(|m| self.session.materials().label(*m));
        let middle = e.pos() + DVec3::Y * size.y * 0.5;
        let mut b = Body::from_voxels(model.size(), solid, voxel, middle).ok_or("its model is empty")?;
        b.rot = DQuat::from_rotation_y(-e.yaw.to_radians());
        b.fixed = !how.loose;
        let e = self.sim.entities.get_mut(&id).ok_or("it is gone")?;
        e.size = Some(size.to_array());
        if how.loose {
            e.pos = middle.to_array();
            e.rot = Some(b.rot.to_array());
        }
        if let Some(m) = material {
            let wood = how.style.unwrap_or_else(|| Style::of(&m)) == Style::Wood;
            b.density = if wood { 600.0 } else { b.density };
            e.props.entry("material".into()).or_insert(m.into());
        }
        e.body = Some(Box::new(b));
        Ok(())
    }
}

/// Something solid is right under it.
fn stands(sim: &voxel_sim::Sim, world: &mut dyn VoxelWorld, id: EntityId, b: &Body) -> bool {
    let vs = world.voxel_size();
    let low = b.points.iter().map(|p| p.y).fold(f64::MAX, f64::min);
    let near = |o: &&Entity| o.id != id && o.body.as_ref().is_some_and(|o| o.pos.distance(b.pos) < o.radius + b.radius + 0.1);
    let others: Vec<&Body> = sim.entities.values().filter(near).filter_map(|o| o.body.as_deref()).collect();
    b.points.iter().filter(|p| p.y < low + b.voxel_size * 0.5).any(|p| {
        let p = b.pos + b.rot * *p;
        [0.02, 0.08].into_iter().any(|down| {
            let q = p - DVec3::Y * down;
            world.solid((q / vs).floor().as_ivec3()) || others.iter().any(|o| o.contains(q))
        })
    })
}
