//! Effects written in Flare in a game played over MCP: every tick notes
//! where the bodies they hang on are, so that a picture taken at any
//! moment shows trails and beams as the game window would, and says in
//! words what started and stopped, and who saw it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_anim::Rig;
use voxel_api::flare_run::{Alone, Body, Cue, Eyes, Flares, Target, moments, put};
use voxel_api::render::{CameraPose, WorldRef};
use voxel_api::session::figures::{Own, playing};
use voxel_net::core::EFFECT_RADIUS;
use voxel_sim::{DT, Entity, EntityId};

use super::{KEEP_LOG, PlaySession};

/// Places noted between two ticks: a sword is fast.
const BETWEEN: usize = 4;

/// What happened to an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FlareChange {
    Started,
    Stopped,
}

/// A drawn effect (`game.flare`, or a character's set of effects) that
/// started or stopped.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FlareLine {
    pub tick: u64,
    pub change: FlareChange,
    pub name: String,
    /// "aura on ana (hand_r) to goblin", "boom at [1.0, 0.0, 2.0]".
    pub what: String,
    /// Where it was then.
    pub pos: [f64; 3],
    /// Bots who saw it.
    pub seen_by: Vec<String>,
    /// The number `game.flare` returned; none for those a set started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
}

#[derive(Default)]
pub(super) struct Watch {
    pub run: Flares,
    pub lines: Vec<FlareLine>,
    /// Lines ever written (the list keeps the last ones).
    pub total: usize,
    sets_seen: u64,
    rigs: HashMap<String, Option<Arc<Rig>>>,
    sizes: HashMap<String, Option<DVec3>>,
    /// Where each followed entity was a tick ago: feet and facing.
    last: HashMap<u32, (DVec3, f64)>,
}

impl Watch {
    fn say(&mut self, l: FlareLine) {
        self.lines.push(l);
        self.total += 1;
        let n = self.lines.len();
        if n > KEEP_LOG {
            self.lines.drain(..n - KEEP_LOG);
        }
    }
}

impl PlaySession {
    fn named(&self, id: u32) -> String {
        match self.bots.iter().find(|b| b.client.entity == id) {
            Some(b) => b.name.clone(),
            None => match self.core.sim.entities.get(&EntityId(id)) {
                Some(e) if !e.name.is_empty() => e.name.clone(),
                Some(e) => format!("{} {id}", e.kind),
                None => format!("entity {id}"),
            },
        }
    }

    /// A cue in words, entities by name.
    fn flare_words(&self, c: &Cue) -> String {
        let mut s = match c.entity {
            Some(e) => format!("{} on {}", c.name, self.named(e)),
            None => format!("{} at [{:.1}, {:.1}, {:.1}]", c.name, c.pos[0], c.pos[1], c.pos[2]),
        };
        if let Some(p) = &c.part {
            s.push_str(&format!(" ({p})"));
        }
        match c.target {
            Some(Target::Entity(e)) => s.push_str(&format!(" to {}", self.named(e))),
            Some(Target::Pos(p)) => s.push_str(&format!(" to [{:.1}, {:.1}, {:.1}]", p[0], p[1], p[2])),
            None => {}
        }
        if let Some(p) = &c.target_part {
            s.push_str(&format!(" ({p})"));
        }
        s
    }

    fn flare_place(&self, c: &Cue) -> [f64; 3] {
        let e = c.entity.and_then(|e| self.core.sim.entities.get(&EntityId(e)));
        e.map_or(c.pos, |e| e.pos)
    }

    /// Drawn effects running for a player, in words.
    pub(crate) fn flares_now(&self, entity: u32) -> Vec<String> {
        let mine = |c: &&Cue| c.player.is_none_or(|p| p == entity);
        self.flares.run.running().filter(mine).map(|c| self.flare_words(c)).collect()
    }

    pub fn flares_since(&self, tick: u64) -> Vec<FlareLine> {
        self.flares.lines.iter().filter(|x| x.tick >= tick).cloned().collect()
    }

    /// The lines after the first `from` ever written.
    pub(super) fn flares_after(&self, from: usize) -> &[FlareLine] {
        let new = self.flares.total.saturating_sub(from).min(self.flares.lines.len());
        &self.flares.lines[self.flares.lines.len() - new..]
    }

    /// After a tick: what started and stopped, and where bodies are.
    pub(super) fn follow_flares(&mut self) {
        let tick = self.core.sim.tick;
        let now = tick as f64 * DT;
        let mut w = std::mem::take(&mut self.flares);
        // What bots' clients were told, once for all of them.
        let mut told: BTreeMap<u32, (Cue, Vec<String>)> = BTreeMap::new();
        for b in self.bots.iter_mut() {
            for c in b.client.flares.drain(..) {
                told.entry(c.id).or_insert_with(|| (c, Vec::new())).1.push(b.name.clone());
            }
            b.client.flare_stops.clear();
        }
        for (id, (c, seen_by)) in told {
            // Who joined later is told of what others know already.
            if w.lines.iter().any(|l| l.id == Some(id) && l.change == FlareChange::Started) {
                continue;
            }
            w.say(FlareLine {
                tick,
                change: FlareChange::Started,
                what: self.flare_words(&c),
                pos: self.flare_place(&c),
                name: c.name,
                seen_by,
                id: Some(id),
            });
        }
        // A loop ends when it is told to, after its seconds, or with the
        // entity it is on.
        let stopped: Vec<Cue> = self
            .core
            .flares
            .running()
            .filter(|c| c.stop.is_some_and(|s| s <= tick))
            .cloned()
            .collect();
        for c in stopped {
            let of = |x: FlareChange| w.lines.iter().rev().find(|l| l.id == Some(c.id) && l.change == x);
            let (Some(began), None) = (of(FlareChange::Started), of(FlareChange::Stopped)) else {
                continue;
            };
            let line = FlareLine {
                tick,
                change: FlareChange::Stopped,
                pos: self.flare_place(&c),
                ..began.clone()
            };
            w.say(line);
        }
        // Pictures show all of them, also those no bot is near to.
        for c in self.core.flares.running() {
            w.run.start(&self.core.session, c.clone());
            if let Some(tick) = c.stop {
                w.run.stop(voxel_api::flare_run::Stop { id: c.id, tick });
            }
        }
        if w.sets_seen != self.core.flares.set_changes {
            w.sets_seen = self.core.flares.set_changes;
            w.run.sets(&self.core.session, &self.core.flares.sets, now);
        }
        if w.run.idle() {
            w.last.clear();
            self.flares = w;
            return;
        }
        let mut last = HashMap::new();
        let mut started = Vec::new();
        for e in self.core.sim.entities.values() {
            if !w.run.wants(e.id.0) {
                continue;
            }
            let id = e.id.0;
            let here = (e.pos(), e.yaw);
            last.insert(id, here);
            let was = w.last.get(&id).copied().unwrap_or(here);
            // Teleports leave no streak between.
            let jumped = was.0.distance(here.0) > 6.0;
            let steps = if jumped || !w.last.contains_key(&id) { 1 } else { BETWEEN };
            let rig = e.rig.as_deref().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG));
            let rig = rig.and_then(|r| {
                let load = || self.core.session.rig_get(r).ok().map(Arc::new);
                w.rigs.entry(r.to_string()).or_insert_with(load).clone()
            });
            for k in 1..=steps {
                let f = k as f64 / steps as f64;
                let t = now - DT * (1.0 - f);
                let turn = (here.1 - was.1 + 180.0).rem_euclid(360.0) - 180.0;
                let (feet, yaw) = (was.0.lerp(here.0, f), was.1 + turn * f);
                let body = self.body_at(e, rig.as_deref(), None, feet, yaw, t, &mut w.sizes);
                w.run.track(id, t, body);
                if let (Some(own), Some(rig)) = (self.inside(id), &rig) {
                    let body = self.body_at(e, Some(rig), Some(own), feet, yaw, t, &mut w.sizes);
                    w.run.track_inside(id, t, body);
                }
            }
            if let Some(rig) = &rig
                && w.run.dressed(id)
            {
                for m in self.moments_of(e, rig, now) {
                    let cues = w.run.moment(&self.core.session, id, &m);
                    started.extend(cues.into_iter().map(|c| (c, here.0)));
                }
                let playing = e.anim.as_ref().map(playing);
                let mut on = rig.active(playing, now);
                if playing.is_none_or(|p| p.over.is_some() || p.end.is_some_and(|x| p.pace.at(now) >= x))
                    && let Some(c) = voxel_anim::pick_clip(rig, self.motion_of(e)).and_then(|c| rig.clips.get(c))
                {
                    on.extend(c.active(now));
                }
                w.run.lasting(id, now, on.into_iter());
            }
        }
        w.last = last;
        for (c, at) in started {
            let near = |b: &&super::Bot| b.client.feet().distance(at) <= EFFECT_RADIUS;
            w.say(FlareLine {
                tick,
                change: FlareChange::Started,
                what: self.flare_words(&c),
                pos: at.to_array(),
                seen_by: self.bots.iter().filter(near).map(|b| b.name.clone()).collect(),
                name: c.name,
                id: None,
            });
        }
        for p in w.run.take_problems() {
            self.core.log.push(voxel_net::core::LogLine::Error(format!("flare: {p}")));
        }
        // Slow motion: each effect at the pace of its entity or place.
        let sim = &self.core.sim;
        w.run.slow(now, |c| match c.entity.and_then(|e| sim.entities.get(&EntityId(e))) {
            Some(e) => e.slow.unwrap_or(1.0),
            None => sim.slows.scale_for(None, DVec3::from_array(c.pos), tick),
        });
        w.run.settle(now);
        w.run.tidy(now);
        self.flares = w;
    }

    /// Where its parts are; `own`: as it sees itself.
    #[allow(clippy::too_many_arguments)]
    fn body_at(
        &self,
        e: &Entity,
        rig: Option<&Rig>,
        own: Option<Own<'_>>,
        feet: DVec3,
        yaw: f64,
        t: f64,
        sizes: &mut HashMap<String, Option<DVec3>>,
    ) -> Body {
        let scale = e.scale.unwrap_or(1.0);
        let session = &self.core.session;
        let mut size = |m: &str| {
            let read = || session.prefab_object(m).ok().map(|(_, v, vs)| v.size().as_dvec3() * vs);
            *sizes.entry(m.to_string()).or_insert_with(read)
        };
        match rig {
            Some(rig) => {
                let first = own.map(|o| o.body.rig(rig));
                let rig = first.as_ref().unwrap_or(rig);
                let auto = voxel_anim::pick_clip(rig, self.motion_of(e));
                let mut local = rig.pose_with(auto, e.anim.as_ref().map(playing), e.drawn.as_ref().map_or(t, |d| d.moment(t)));
                if let Some(o) = own {
                    o.pose(rig, &mut local, scale);
                }
                if e.acting.is_some() || e.drawn.is_some() {
                    use voxel_api::session::act::{Cast, SimCast, act};
                    // Effects do not look for the ground under each foot.
                    let cast = SimCast {
                        session,
                        sim: &self.core.sim,
                        world: None,
                        t,
                    };
                    if let Some(mut a) = cast.actor(e.id.0) {
                        (a.pos, a.yaw) = (feet, yaw);
                        a.figure = Some((std::sync::Arc::new(rig.clone()), local.clone()));
                        act(&cast, &mut a, t, |_| {});
                        local = a.figure.map_or(local, |f| f.1);
                    }
                }
                Body::posed(rig, &local, feet, yaw, scale, &e.attached, size)
            }
            None => {
                let s = e.size.map(DVec3::from_array).or_else(|| size(e.model.as_deref()?));
                let s = s.unwrap_or(DVec3::ONE) * scale;
                Body::plain(feet, yaw, s.y, s.x.max(s.z))
            }
        }
    }

    /// The moments of its movements that passed in the last tick, played
    /// as pictures pose them.
    fn moments_of(&self, e: &Entity, rig: &Rig, now: f64) -> Vec<voxel_api::flare_run::Moment> {
        let mut out = Vec::new();
        let p = e.anim.as_ref().map(playing);
        let mut whole = false;
        if let Some(p) = p
            && let Some(c) = rig.clips.get(p.clip)
        {
            let to = p.end.map_or(p.pace.at(now), |x| p.pace.at(now).min(x));
            let from = p.pace.at(now - DT).min(to);
            let at = |s: f64| p.pace.since + (s - p.pace.at) / p.pace.speed.max(1e-6);
            // The tick it starts on has no moment before it.
            let first = from <= p.pace.at && now - DT <= p.pace.since && p.pace.at <= 0.0;
            out.extend(moments(c, if first { 0.0 } else { from }, to, at));
            whole = p.over.is_none() && p.end.is_none_or(|x| p.pace.at(now) < x);
        }
        if !whole && let Some(c) = voxel_anim::pick_clip(rig, self.motion_of(e)).and_then(|c| rig.clips.get(c)) {
            out.extend(moments(c, now - DT, now, |t| t));
        }
        out
    }

    /// Where the next picture is taken from: tell it before
    /// [`Self::world_ref`], so that a backdrop knows who is near.
    pub fn seen_from(&mut self, camera: &CameraPose, size: (u32, u32)) {
        self.flares
            .run
            .seen_from(&Flares::view(camera, size.0 as f32 / size.1.max(1) as f32));
    }

    /// Who is still in the picture `me` sees while a backdrop hides the
    /// world (none: everything is).
    pub(super) fn alone(&mut self, me: Option<u32>, back: f64) -> Option<Alone> {
        let now = (self.core.sim.tick as f64 - back) * DT;
        self.flares.run.alone(now, |c| c.player.is_none_or(|p| me.is_none_or(|m| m == p)))
    }

    /// Puts the drawn effects as `camera` sees them now into a picture's
    /// world; through the eyes of `me` when `eyes` is set, `back` of a tick
    /// earlier.
    pub fn put_flares(&mut self, world: &mut WorldRef, camera: &CameraPose, size: (u32, u32), me: Option<u32>, eyes: bool, back: f64) {
        if self.flares.run.idle() {
            return;
        }
        let now = (self.core.sim.tick as f64 - back) * DT;
        let view = Flares::view(camera, size.0 as f32 / size.1.max(1) as f32);
        let sees = |c: &Cue| c.player.is_none_or(|p| me.is_none_or(|m| m == p));
        let run = &mut self.flares.run;
        let f = match me.filter(|_| eyes) {
            Some(m) => {
                let session = &self.core.session;
                let bot = self.bots.iter().find(|b| b.client.entity == m);
                let first = bot.map(|b| &b.client.first_person);
                if first.is_some_and(|f| f.camera.own_body().is_some()) {
                    run.look_through(m, now, &view, Eyes::Body, sees)
                } else {
                    let basis = (view.forward.as_dvec3(), view.right.as_dvec3(), view.up.as_dvec3());
                    let hand = |t: f64| match bot.and_then(|b| Some((b, b.client.first_person.hand.as_ref()?))) {
                        Some((b, h)) => session.hand_spots(&h.held(), b.arm.motion(h, t), view.eye, basis, t),
                        None => Vec::new(),
                    };
                    run.look_through(m, now, &view, Eyes::Hand(&hand), sees)
                }
            }
            None => run.look_if(now, &view, sees),
        };
        put(world, f);
    }
}
