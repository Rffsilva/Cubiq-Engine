//! Visual effects written in Flare that scripts start (`game.flare`) and
//! the sets their characters' movements start them from
//! (`game.flare_set`). The server only keeps what runs: each viewer is
//! told once when an effect starts and once when it stops, and draws it by
//! itself (see [`voxel_api::flare_run`]). Who joins later is told of
//! everything that still runs.

use voxel_api::flare_run::{Cue, SetOn, Stop};
use voxel_sim::{EntityId, Sim, TICK_HZ};

/// Most effects running at once in a game.
pub const MAX_FLARES: usize = 512;
/// Most entities with a set of effects.
pub const MAX_SETS: usize = 1024;
/// Most short effects one player is told of in one update; loops always go.
pub const MAX_PER_STATE: usize = 48;

/// An effect and the tick after which nothing of it shows.
#[derive(Clone, Debug)]
struct Kept {
    cue: Cue,
    /// Seconds of its text: a loop fades out over them.
    seconds: f64,
    loops: bool,
}

impl Kept {
    fn ended(&self, tick: u64) -> bool {
        let long = (self.seconds * TICK_HZ as f64).ceil() as u64 + 1;
        match (self.loops, self.cue.stop) {
            (false, _) => tick > self.cue.start + long,
            (true, Some(s)) => tick > s + long,
            (true, None) => false,
        }
    }
}

/// What to tell players since the last update.
#[derive(Clone, Debug, Default)]
pub struct News {
    pub starts: Vec<(Cue, bool)>,
    pub stops: Vec<Stop>,
}

/// The running effects of a game.
#[derive(Clone, Debug, Default)]
pub struct Flares {
    list: Vec<Kept>,
    pub sets: Vec<SetOn>,
    /// Counts changes of `sets` (clients are sent them when they changed).
    pub set_changes: u64,
    next_id: u32,
    news: News,
}

impl Flares {
    /// Starts an effect (its id is set here); `seconds` and `loops` as its
    /// text says.
    pub fn start(&mut self, mut cue: Cue, seconds: f64, loops: bool) -> Result<u32, String> {
        if self.list.len() >= MAX_FLARES {
            return Err(format!(
                "at most {MAX_FLARES} effects at once (stop loops with game.flare_stop, or give seconds)"
            ));
        }
        // Below the ids viewers give to what sets start.
        self.next_id = (self.next_id + 1) & 0x7fff_ffff;
        cue.id = self.next_id.max(1);
        if !loops {
            cue.stop = None;
        }
        self.news.starts.push((cue.clone(), loops));
        self.list.push(Kept { cue, seconds, loops });
        Ok(self.next_id)
    }

    /// Stops an effect at `tick`. False: it is not running (any more).
    pub fn stop(&mut self, id: u32, tick: u64) -> bool {
        let Some(k) = self.list.iter_mut().find(|k| k.cue.id == id) else {
            return false;
        };
        if k.cue.stop.is_some_and(|s| s <= tick) {
            return false;
        }
        // A short one plays to its end; that is soon.
        if k.loops {
            k.cue.stop = Some(tick);
            self.news.stops.push(Stop { id, tick });
        }
        true
    }

    /// Gives an entity a set of effects, or takes it off (None).
    pub fn set(&mut self, entity: u32, on: Option<SetOn>) -> Result<(), String> {
        let at = self.sets.iter().position(|s| s.entity == entity);
        match (at, on) {
            (Some(i), Some(on)) if self.sets[i] == on => return Ok(()),
            (Some(i), Some(on)) => self.sets[i] = on,
            (Some(i), None) => {
                self.sets.remove(i);
            }
            (None, None) => return Ok(()),
            (None, Some(_)) if self.sets.len() >= MAX_SETS => {
                return Err(format!("at most {MAX_SETS} entities have a set of effects"));
            }
            (None, Some(on)) => self.sets.push(on),
        }
        self.set_changes += 1;
        Ok(())
    }

    /// Everything running, oldest first.
    pub fn running(&self) -> impl Iterator<Item = &Cue> {
        self.list.iter().map(|k| &k.cue)
    }

    /// The effects a player who just came has to hear of.
    pub fn for_new(&self, player: EntityId) -> Vec<Cue> {
        self.running().filter(|c| c.player.is_none_or(|p| p == player.0)).cloned().collect()
    }

    /// One tick: loops on entities that are gone stop, sets of theirs are
    /// forgotten; returns what players are to be told.
    pub fn step(&mut self, sim: &Sim) -> News {
        let tick = sim.tick;
        let there = |id: u32| sim.entities.contains_key(&EntityId(id));
        let gone: Vec<u32> = self
            .list
            .iter()
            .filter(|k| k.loops && k.cue.stop.is_none() && k.cue.entity.is_some_and(|e| !there(e)))
            .map(|k| k.cue.id)
            .collect();
        for id in gone {
            self.stop(id, tick);
        }
        self.list.retain(|k| !k.ended(tick) && k.cue.player.is_none_or(there));
        let n = self.sets.len();
        self.sets.retain(|s| there(s.entity));
        if self.sets.len() != n {
            self.set_changes += 1;
        }
        std::mem::take(&mut self.news)
    }
}
