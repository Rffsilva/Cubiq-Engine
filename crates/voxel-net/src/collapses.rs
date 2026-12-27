//! Buildings that come down in a running game (`game.collapse`).
//!
//! What a building is made of is worked out on other threads while it still
//! stands. Its entity is told to players a few ticks before it gives way,
//! so they have its pieces ready; then one change takes it out of the world
//! and lays the rubble. The pieces are not simulated here (see
//! `voxel_api::collapse`). Every step comes a fixed number of ticks after
//! the call, so a game played again goes the same way on any machine.

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use glam::DVec3;
use voxel_api::ApiResult;
use voxel_api::collapse::{CollapseJob, CollapseSpec, Plan, Told, down_after, over_after};
use voxel_sim::collide::overlaps_solid;
use voxel_sim::{Collapse, Entity, EntityId, SimEvent, TICK_HZ, VoxelWorld};

use crate::core::{CoreAccess, LogLine, ServerCore};
use crate::proto::SoundCue;

/// Kind of the entity a building is while it comes down.
pub const KIND: &str = "collapse";
/// Ticks another thread has to work out a building.
const WORK_TICKS: u64 = 6;
/// Ticks players have to get its pieces ready.
const TELL_TICKS: u64 = 6;
/// Ticks from one building to the next when many are asked for at once.
pub const APART_TICKS: u64 = 2;
/// Most buildings that wait or fall at once.
pub const MAX_AT_ONCE: usize = 256;
/// Longest wait a game may ask for, seconds.
pub const MAX_DELAY: f64 = 600.0;
const THREADS: usize = 2;

/// A building to take down, and how.
#[derive(Clone, Debug)]
pub struct Ask {
    pub spec: CollapseSpec,
    pub name: String,
    pub pieces: u16,
    pub toward: Option<[f64; 2]>,
    pub dust: f64,
    /// What the dust is made of.
    pub dust_material: String,
    /// Seconds before it gives way.
    pub delay: f64,
    /// Heard when it gives way and when it lands; "" is none.
    pub sound: String,
    pub land_sound: String,
    pub by: Option<EntityId>,
}

/// When what was asked for happens, in seconds from now.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    pub id: EntityId,
    /// It gives way.
    pub falls: f64,
    /// It lies on the ground.
    pub down: f64,
}

type Done = ApiResult<Plan>;

enum State {
    /// Another thread works it out; looked at in tick `ready`.
    Asked {
        ready: u64,
        plan: Receiver<Done>,
    },
    /// It stands until `start`.
    Told(Told),
    Falls,
    /// It lies there; the entity goes when the dust has settled.
    Down,
}

struct Building {
    ask: Ask,
    seed: u32,
    start: u64,
    /// Its entity, then those of its other parts.
    ids: Vec<EntityId>,
    material: String,
    height: f64,
    state: State,
}

/// The buildings that come down now.
#[derive(Default)]
pub struct Collapses {
    list: Vec<Building>,
    /// Tick the last one asked for is looked at in.
    last: u64,
    jobs: Option<Sender<(CollapseJob, Sender<Done>)>>,
}

impl Collapses {
    fn work(&mut self, job: CollapseJob) -> Receiver<Done> {
        let jobs = self.jobs.get_or_insert_with(|| {
            let (tx, rx) = unbounded::<(CollapseJob, Sender<Done>)>();
            for _ in 0..THREADS {
                let rx = rx.clone();
                // They end when the game closes.
                std::thread::spawn(move || {
                    for (job, done) in rx {
                        let _ = done.send(job.run());
                    }
                });
            }
            tx
        });
        let (tx, rx) = bounded(1);
        let _ = jobs.send((job, tx));
        rx
    }
}

/// Seconds as ticks, rounded up.
fn ticks(s: f64) -> u64 {
    (s * TICK_HZ as f64).ceil() as u64
}

impl CoreAccess<'_> {
    /// Take a building down.
    pub fn collapse(&mut self, ask: Ask) -> Result<Times, String> {
        if self.collapses.list.len() >= MAX_AT_ONCE {
            return Err(format!("{MAX_AT_ONCE} buildings are coming down already"));
        }
        let known = self
            .session
            .materials()
            .resolve("dust_material", &ask.dust_material.as_str().into());
        known.map_err(|e| e.message)?;
        let now = self.sim.tick;
        let (lo, hi) = (DVec3::from_array(ask.spec.min), DVec3::from_array(ask.spec.max));
        let seed = (now as u32).wrapping_mul(0x9e37_79b9) ^ (lo.x * 16.0) as i32 as u32 ^ ((lo.z * 16.0) as i32 as u32).rotate_left(16);
        let job = self
            .session
            .collapse_job(&ask.spec, &self.breaking.ready, seed)
            .map_err(|e| match e.hint {
                Some(h) => format!("{} ({h})", e.message),
                None => e.message,
            })?;
        // Many at once take turns: no tick has much to do.
        let ready = (now + WORK_TICKS).max(self.collapses.last + APART_TICKS);
        self.collapses.last = ready;
        let start = (ready + TELL_TICKS).max(now + ticks(ask.delay));
        let mut e = Entity::new(KIND, [(lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5]);
        e.name = ask.name.clone();
        e.size = Some((hi - lo).to_array());
        let id = self.sim.spawn(e);
        let height = hi.y - lo.y;
        let falls = (start - now) as f64 / TICK_HZ as f64;
        let plan = self.collapses.work(job);
        self.collapses.list.push(Building {
            seed,
            start,
            ids: vec![id],
            material: String::new(),
            height,
            state: State::Asked { ready, plan },
            ask,
        });
        Ok(Times {
            id,
            falls,
            down: falls + down_after(height),
        })
    }
}

impl ServerCore {
    /// Once a tick, before the world's changes are looked at. Adds places
    /// to `cuts` where something may have lost its hold.
    pub(crate) fn tend_collapses(&mut self, cuts: &mut Vec<(DVec3, DVec3)>) -> Vec<SimEvent> {
        let mut events = Vec::new();
        let now = self.sim.tick;
        let mut list = std::mem::take(&mut self.collapses.list);
        list.retain_mut(|b| self.tend(b, now, &mut events, cuts));
        // Scripts have not run yet, so none was added meanwhile.
        self.collapses.list = list;
        events
    }

    /// False when there is nothing left to do for it.
    fn tend(&mut self, b: &mut Building, now: u64, events: &mut Vec<SimEvent>, cuts: &mut Vec<(DVec3, DVec3)>) -> bool {
        match &mut b.state {
            State::Asked { ready, plan } => {
                if now < *ready {
                    return true;
                }
                // Usually there already; a slow machine waits here, so it
                // falls in the same tick everywhere.
                let plan = match plan.recv() {
                    Ok(Ok(p)) => p,
                    Ok(Err(e)) => return self.give_up(b, &e.message),
                    Err(_) => return self.give_up(b, "stopped before it was worked out"),
                };
                if plan.is_empty() {
                    let taken = self.session.collapse_taken(&plan);
                    let why = if taken.held.is_empty() {
                        "there is nothing solid in the box".to_string()
                    } else {
                        format!("everything in the box is too strong or kept: {:?}", taken.held)
                    };
                    return self.give_up(b, &why);
                }
                match self.tell(b, plan) {
                    Ok(told) => b.state = State::Told(told),
                    Err(e) => return self.give_up(b, &e),
                }
                true
            }
            State::Told(told) => {
                if now < b.start {
                    return true;
                }
                if let Err(e) = self.session.collapse_lower(told) {
                    return self.give_up(b, &e.message);
                }
                cuts.append(&mut told.touched);
                let high = told.rubble_m + 1.0;
                let (lo, hi) = (DVec3::from_array(b.ask.spec.min), DVec3::from_array(b.ask.spec.max));
                self.world.forget(lo - 0.1, hi + 0.1);
                self.lift_characters(lo, hi, high);
                self.collapse_heard(b, &b.ask.sound);
                events.push(b.event(false));
                b.state = State::Falls;
                true
            }
            State::Falls => {
                if now >= b.start + ticks(down_after(b.height)) {
                    self.collapse_heard(b, &b.ask.land_sound);
                    events.push(b.event(true));
                    b.state = State::Down;
                }
                true
            }
            State::Down => {
                let over = now >= b.start + ticks(over_after(b.height));
                if over {
                    self.forget_collapse(b);
                }
                !over
            }
        }
    }

    fn forget_collapse(&mut self, b: &Building) {
        for id in &b.ids {
            // A script may have removed it.
            self.sim.remove(*id);
        }
    }

    fn give_up(&mut self, b: &Building, why: &str) -> bool {
        let at = b.ask.spec.min;
        let name = if b.ask.name.is_empty() { "a building" } else { &b.ask.name };
        self.log.push(LogLine::Error(format!(
            "game.collapse: {name} at ({:.1}, {:.1}, {:.1}) stays up: {why}",
            at[0], at[1], at[2]
        )));
        self.forget_collapse(b);
        false
    }

    /// Players hear of it: an entity for each part, with the model its
    /// pieces are cut from.
    fn tell(&mut self, b: &mut Building, plan: Plan) -> Result<Told, String> {
        let taken = self.session.collapse_taken(&plan);
        b.material = taken.falls.iter().max_by_key(|f| f.1).map(|f| f.0.clone()).unwrap_or_default();
        let told = self.session.collapse_tell(plan).map_err(|e| e.message)?;
        b.height = told.whole.y;
        for (i, part) in told.parts.iter().enumerate() {
            let c = Collapse {
                start: b.start,
                seed: b.seed ^ i as u32,
                pieces: b.ask.pieces,
                up: part.foot.y - b.ask.spec.min[1],
                whole: told.whole.to_array(),
                rubble: told.rubble_m,
                toward: b.ask.toward,
                dust: b.ask.dust,
                dust_material: b.ask.dust_material.clone(),
            };
            let id = if i == 0 && self.sim.entities.contains_key(&b.ids[0]) {
                b.ids[0]
            } else {
                // Another part, or a script removed the first: it falls all
                // the same.
                b.ids.push(self.sim.spawn(Entity::new(KIND, part.foot.to_array())));
                b.ids[b.ids.len() - 1]
            };
            if let Some(e) = self.sim.entities.get_mut(&id) {
                e.pos = part.foot.to_array();
                e.name = b.ask.name.clone();
                e.size = Some(part.size.to_array());
                e.model = Some(format!("#{}", part.model));
                e.collapse = Some(c);
            }
        }
        Ok(told)
    }

    fn collapse_heard(&mut self, b: &Building, name: &str) {
        if name.is_empty() {
            return;
        }
        let s = b.ask.spec.clone();
        let cue = SoundCue {
            group: None,
            name: name.into(),
            pos: Some([(s.min[0] + s.max[0]) * 0.5, s.min[1] + 1.0, (s.min[2] + s.max[2]) * 0.5]),
            volume: 1.0,
            material: Some(b.material.clone()),
            by: None,
        };
        self.access(|a| a.sound(cue, None));
    }

    /// Nobody gets stuck in the rubble: who stands where it lies is put on
    /// top of it.
    fn lift_characters(&mut self, lo: DVec3, hi: DVec3, high: f64) {
        let step = self.world.voxel_size();
        for e in self.sim.entities.values_mut() {
            let Some(c) = &mut e.character else { continue };
            let p = c.pos();
            let inside = p.x > lo.x - 0.5 && p.x < hi.x + 0.5 && p.z > lo.z - 0.5 && p.z < hi.z + 0.5;
            if !inside || p.y < lo.y - 0.5 || p.y > lo.y + high {
                continue;
            }
            let params = self.sim.params.clone();
            let mut up = 0.0;
            while up < high + 0.5 && overlaps_solid(&mut self.world, &c.aabb(&params).translate(DVec3::Y * up)) {
                up += step;
            }
            c.pos[1] += up;
            e.pos = c.pos;
        }
    }
}

impl Building {
    fn event(&self, down: bool) -> SimEvent {
        SimEvent::Collapse {
            entity: self.ids[0],
            name: self.ask.name.clone(),
            min: self.ask.spec.min,
            max: self.ask.spec.max,
            by: self.ask.by,
            down,
        }
    }
}
