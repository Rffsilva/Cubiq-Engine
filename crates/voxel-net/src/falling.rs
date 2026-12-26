//! Pieces of the world that break off and fall.
//!
//! After a change, the server looks for pieces that nothing holds up any
//! more. Small ones fall in the same tick. Looking for a big one (a tower
//! cut at its foot) and making its body takes longer than a tick, so that
//! is done on another thread while the game keeps running, and the piece
//! falls [`LATE_TICKS`] after the cut. That number is fixed, and whether a
//! piece is big depends only on the world, so a game played again with the
//! same inputs goes the same way on any machine.

use crossbeam_channel::{Receiver, bounded};
use glam::DVec3;
use voxel_api::limits::VOXEL;
use voxel_api::session::destruction::{Effort, FoundPieces, PieceSearch, ReadyPiece, VOXELS_PER_M3};
use voxel_api::{ApiResult, Session};
use voxel_sim::body::Body;
use voxel_sim::{Entity, Sim, SimEvent};

use crate::core::{LogLine, MAX_BODIES};

/// Ticks after a cut when a big piece starts to fall.
pub const LATE_TICKS: u64 = 6;
/// What is looked for within the tick; more is done on another thread.
const AT_ONCE: Effort = Effort {
    blocks: 1000,
    voxels: 600_000,
};
/// Cuts in one tick that may take that much; the rest wait.
const AT_ONCE_CUTS: u32 = 3;
/// A piece that keeps being changed while it is worked on is taken out in
/// one go, however long that takes, after this many tries.
const TRIES: u32 = 3;
/// Changed places this close (metres) are looked at together ...
const JOIN_M: f64 = 1.0;
/// ... unless their common box is larger than this (cubic metres).
const JOIN_M3: f64 = 1000.0;

/// A changed place that may have cut something loose.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cut {
    lo: DVec3,
    hi: DVec3,
    tries: u32,
}

impl Cut {
    fn search(&self, limit: usize) -> PieceSearch {
        PieceSearch {
            min: self.lo.to_array(),
            max: self.hi.to_array(),
            margin_m: None,
            max_piece_voxels: Some(limit),
        }
    }
}

/// Loose pieces with their bodies.
struct Ready {
    found: FoundPieces,
    bodies: Vec<Option<Body>>,
}

impl Ready {
    fn new(found: FoundPieces) -> Self {
        let bodies = found.pieces.iter().map(body).collect();
        Self { found, bodies }
    }
}

fn body(p: &ReadyPiece) -> Option<Body> {
    let (vs, model) = (VOXEL, p.model());
    let size = model.size();
    let solid = model.voxels().iter().map(|v| *v != 0).collect();
    let centre = glam::IVec3::from_array(p.origin).as_dvec3() * vs + size.as_dvec3() * vs * 0.5;
    Body::from_voxels(size, solid, vs, centre)
}

/// Cuts another thread is working on.
struct Work {
    cuts: Vec<Cut>,
    due: u64,
    done: Receiver<Vec<ApiResult<Ready>>>,
}

/// Looks for loose pieces and lets them fall.
#[derive(Default)]
pub(crate) struct Falling {
    /// Cuts since the last tick that took some work.
    costly: u32,
    /// Waiting for the other thread.
    waiting: Vec<Cut>,
    work: Option<Work>,
}

/// What came of a check.
#[derive(Default)]
pub(crate) struct Fell {
    pub events: Vec<SimEvent>,
    /// Boxes (metres) the pieces left empty.
    pub left: Vec<(DVec3, DVec3)>,
}

/// What pieces fall into and are taken from.
pub(crate) struct Place<'a> {
    pub session: &'a mut Session,
    pub sim: &'a mut Sim,
    pub log: &'a mut Vec<LogLine>,
    /// The biggest piece that falls, voxels (0: nothing falls).
    pub limit: usize,
}

impl Falling {
    /// The world changed in this box: small pieces fall now, big ones are
    /// looked for by another thread.
    pub fn cut(&mut self, at: &mut Place, lo: DVec3, hi: DVec3, out: &mut Fell) {
        // A fall limit of 0: nothing falls.
        if at.limit == 0 {
            return;
        }
        let cut = Cut { lo, hi, tries: 0 };
        if self.costly >= AT_ONCE_CUTS {
            self.wait(cut);
            return;
        }
        let r = at.session.piece_job(&cut.search(at.limit)).and_then(|j| j.try_run(AT_ONCE));
        match r {
            Ok(Some(found)) => {
                self.costly += u32::from(!found.pieces.is_empty());
                at.drop_pieces(Ready::new(found), &[], out);
            }
            Ok(None) => {
                self.costly += 1;
                self.wait(cut);
            }
            Err(e) => at.error(&e),
        }
    }

    fn wait(&mut self, mut cut: Cut) {
        // Cuts close to each other are one: a gun taking a wall apart asks
        // for a single check.
        while let Some(i) = self.waiting.iter().position(|w| {
            let s = w.hi.max(cut.hi) - w.lo.min(cut.lo);
            (w.lo - JOIN_M).cmple(cut.hi).all() && (w.hi + JOIN_M).cmpge(cut.lo).all() && s.x * s.y * s.z <= JOIN_M3
        }) {
            let w = self.waiting.swap_remove(i);
            cut = Cut {
                lo: w.lo.min(cut.lo),
                hi: w.hi.max(cut.hi),
                tries: w.tries.max(cut.tries),
            };
        }
        self.waiting.push(cut);
    }

    /// Once a tick: big pieces found by now fall, and the next cuts go to
    /// the other thread.
    pub fn tick(&mut self, at: &mut Place, out: &mut Fell) {
        self.costly = 0;
        if at.limit == 0 {
            self.waiting.clear();
            self.work = None;
            return;
        }
        let now = at.sim.tick;
        if let Some(work) = self.work.take_if(|w| w.due <= now) {
            // Usually there already; a slow machine waits here, so the
            // piece falls in the same tick everywhere.
            match work.done.recv() {
                Ok(done) => {
                    for (cut, r) in work.cuts.into_iter().zip(done) {
                        match r {
                            Ok(ready) => self.land(at, cut, ready, out),
                            Err(e) => at.error(&e),
                        }
                    }
                }
                Err(_) => at.log.push(LogLine::Error("destruction check: stopped before it was done".into())),
            }
        }
        if self.work.is_none() && !self.waiting.is_empty() {
            self.start(at, now);
        }
    }

    fn land(&mut self, at: &mut Place, cut: Cut, ready: Ready, out: &mut Fell) {
        let stale = match at.session.changed_since(&ready.found) {
            Some(changes) => at.drop_pieces(ready, &changes, out),
            None => true,
        };
        if !stale {
            return;
        }
        // Something changed there meanwhile: look again.
        if cut.tries + 1 < TRIES {
            self.wait(Cut {
                tries: cut.tries + 1,
                ..cut
            });
            return;
        }
        match at.session.piece_job(&cut.search(at.limit)).and_then(|j| j.run()) {
            Ok(found) => {
                at.drop_pieces(Ready::new(found), &[], out);
            }
            Err(e) => at.error(&e),
        }
    }

    fn start(&mut self, at: &mut Place, now: u64) {
        let mut cuts = Vec::new();
        let mut jobs = Vec::new();
        for cut in std::mem::take(&mut self.waiting) {
            match at.session.piece_job_apart(&cut.search(at.limit)) {
                Ok(j) => {
                    cuts.push(cut);
                    jobs.push(j);
                }
                Err(e) => at.error(&e),
            }
        }
        if jobs.is_empty() {
            return;
        }
        let (tx, done) = bounded(1);
        std::thread::spawn(move || {
            let all = jobs
                .iter()
                .map(|j| {
                    let found = j.run()?;
                    j.store(&found);
                    Ok(Ready::new(found))
                })
                .collect();
            // Nobody waits any more when the game has closed.
            let _ = tx.send(all);
        });
        self.work = Some(Work {
            cuts,
            due: now + LATE_TICKS,
            done,
        });
    }
}

impl Place<'_> {
    fn error(&mut self, e: &voxel_api::ApiError) {
        self.log.push(LogLine::Error(format!("destruction check: {}", e.message)));
    }

    /// Lift pieces out of the world and let them fall, except those that
    /// one of `changes` reaches. True if there were such.
    fn drop_pieces(&mut self, ready: Ready, changes: &[(DVec3, DVec3)], out: &mut Fell) -> bool {
        let mut stale = false;
        for t in &ready.found.too_big {
            let c = (DVec3::from_array(t.min) + DVec3::from_array(t.max)) * 0.5;
            self.log.push(LogLine::Info(format!(
                "warning: a piece near ({:.1}, {:.1}, {:.1}) may be hanging in the air, but it is bigger than {:.0} cubic metres, so it does not fall; scripts can raise the limit with game.set_fall_limit(cubic_metres)",
                c.x,
                c.y,
                c.z,
                t.limit_voxels as f64 / VOXELS_PER_M3
            )));
        }
        for (p, body) in ready.found.pieces.into_iter().zip(ready.bodies) {
            let (lo, hi) = (DVec3::from_array(p.piece.min), DVec3::from_array(p.piece.max));
            // Touching counts: something new may hold it up.
            let near = VOXEL;
            if changes
                .iter()
                .any(|(a, b)| (*a - near).cmple(hi).all() && (*b + near).cmpge(lo).all())
            {
                stale = true;
                continue;
            }
            let Some(mut body) = body else { continue };
            let p = match self.session.lift_piece(p) {
                Ok(p) => p,
                Err(e) => {
                    self.error(&e);
                    continue;
                }
            };
            let material = self.session.materials().label(p.piece.material);
            // Wood and leaves float in water; everything else sinks.
            if ["bark", "leaves", "leaves_dark", "undergrowth"].contains(&material.as_str()) || material.contains("wood") {
                body.density = 600.0;
            }
            let mut e = Entity::new("debris", body.pos.to_array());
            e.model = Some(format!("#{}", p.model));
            e.rot = Some([0.0, 0.0, 0.0, 1.0]);
            e.size = Some((hi - lo).to_array());
            e.body = Some(Box::new(body));
            e.props.insert("material".into(), serde_json::Value::String(material));
            let id = self.sim.spawn(e);
            out.left.push((lo, hi));
            out.events.push(SimEvent::BrokeOff {
                entity: id,
                voxels: p.piece.voxels,
            });
        }
        stale
    }

    /// Keep the number of loose pieces bounded: oldest sleeping ones go
    /// first. Things a game gave a body stay.
    pub fn bound_bodies(&mut self) {
        let mut bodies: Vec<_> = self
            .sim
            .entities
            .values()
            .filter_map(|e| Some((e.body.as_ref().filter(|b| !b.fixed && !b.exact)?, e.id)))
            .map(|(b, id)| (!b.sleeping, id))
            .collect();
        if bodies.len() > MAX_BODIES {
            bodies.sort();
            for (_, id) in bodies.iter().take(bodies.len() - MAX_BODIES) {
                self.sim.remove(*id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_close_together_wait_as_one() {
        let mut f = Falling::default();
        let cut = |x: f64| Cut {
            lo: DVec3::splat(x),
            hi: DVec3::splat(x + 1.0),
            tries: 0,
        };
        f.wait(cut(0.0));
        f.wait(cut(3.5));
        f.wait(cut(50.0));
        assert_eq!(f.waiting.len(), 3);
        // Joins the first two.
        f.wait(cut(1.8));
        assert_eq!(f.waiting.len(), 2);
        assert!(
            f.waiting.iter().any(|c| c.lo == DVec3::ZERO && c.hi == DVec3::splat(4.5)),
            "{:?}",
            f.waiting
        );
    }
}
