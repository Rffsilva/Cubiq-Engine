//! Riding moving platforms in game_check.
//!
//! Paths only cross the voxel world, so a goal behind a moving platform
//! ("platform" entities, usually `kit/platform`) has no path. When a bot's
//! path to its goal is incomplete, [`plan`] looks for a platform route
//! that gets it closer: a firm place to board from (reachable from the
//! bot) next to one stop, and a firm place to get off next to the
//! following stop (from which the goal is nearer). The bot walks to the
//! boarding place, waits for the platform to come, runs and jumps on,
//! stays in its middle while it travels, and jumps off at the other stop.

use glam::DVec3;
use voxel_sim::EntityId;
use voxel_sim::nav::Waypoint;

use super::{flat, nav_nodes};
use crate::play::PlaySession;

/// Furthest a boarding or getting-off place may be from the platform's
/// edge, metres (a running jump).
const GAP_MAX: f64 = 1.6;
/// Ticks a bot may wait for a platform before giving up (one minute).
const WAIT_TICKS: u64 = 60 * 30;
/// Ticks for a jump on or off before it counts as failed.
const JUMP_TICKS: u64 = 4 * 30;

/// Where a moving platform goes.
struct Route {
    id: u32,
    /// Where its bottom centre rests, in order.
    stops: Vec<DVec3>,
    /// Its size, metres.
    size: DVec3,
    /// After the last stop it goes straight to the first.
    looped: bool,
}

fn vec3(v: &serde_json::Value) -> Option<DVec3> {
    let a = v.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some(DVec3::new(a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?))
}

fn routes(s: &PlaySession) -> Vec<Route> {
    let Ok(list) = s.session().entity_list() else {
        return Vec::new();
    };
    list.into_iter()
        .filter(|e| e.kind == voxel_sim::entity::kinds::PLATFORM)
        .filter_map(|e| {
            let start = DVec3::from_array(e.pos);
            let mut stops = vec![start];
            if let Some(points) = e.props.get("points").and_then(|v| v.as_array()) {
                stops.extend(points.iter().filter_map(vec3));
            }
            if let Some(m) = e.props.get("move").and_then(vec3) {
                stops.push(start + m);
            }
            if stops.len() < 2 {
                return None;
            }
            Some(Route {
                id: e.id,
                stops,
                size: DVec3::from_array(e.size.unwrap_or([2.0, 0.5, 2.0])),
                looped: e.props.get("loop").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        })
        .collect()
}

/// Flat distance from `p` to the footprint of a platform of `size` whose
/// bottom centre is at `c` (0 inside), and how far inside its edge `p`
/// is (0 outside).
fn footprint(p: DVec3, c: DVec3, size: DVec3) -> (f64, f64) {
    let (hx, hz) = (size.x / 2.0, size.z / 2.0);
    let (dx, dz) = ((p.x - c.x).abs(), (p.z - c.z).abs());
    let out = DVec3::new((dx - hx).max(0.0), 0.0, (dz - hz).max(0.0)).length();
    let inside = if dx < hx && dz < hz { (hx - dx).min(hz - dz) } else { 0.0 };
    (out, inside)
}

/// Firm places next to a platform resting at `c`, within a jump of its
/// edge and level with its top.
fn beside(s: &PlaySession, c: DVec3, size: DVec3) -> Vec<DVec3> {
    let top = c + DVec3::new(0.0, size.y, 0.0);
    let radius = size.x.max(size.z) / 2.0 + GAP_MAX;
    s.stand_spots(top, radius, 0.6)
        .into_iter()
        .filter(|p| {
            let (out, _) = footprint(*p, c, size);
            (0.3..=GAP_MAX).contains(&out)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// Walking the path to the boarding place.
    ToBoard,
    /// At the boarding place, waiting for the platform.
    Wait,
    /// Running and jumping on.
    Board,
    /// Standing in the middle while it travels.
    Riding,
    /// Running and jumping off.
    Alight,
}

/// A planned ride.
#[derive(Clone, Debug)]
pub(super) struct Ride {
    platform: u32,
    size: DVec3,
    /// Bottom centre at the boarding stop and the getting-off stop.
    at_a: DVec3,
    at_b: DVec3,
    /// Where to stand while waiting: a run-up behind `board`.
    wait: DVec3,
    board: DVec3,
    alight: DVec3,
    pub(super) stage: Stage,
    since: u64,
    /// The platform was seen away from the boarding stop while waiting,
    /// so its next arrival there is fresh.
    seen_away: bool,
}

/// What a ride wants the bot to do this tick.
pub(super) enum RideStep {
    /// Follow the path (to the boarding place).
    Follow,
    /// Steer by hand (walking: a running jump flies over a platform).
    Drive { toward: DVec3, jump: bool },
    /// The ride ended (got off where planned, or failed): find the way
    /// again from here.
    Done,
}

/// The best ride from `from` towards `goal`, if any gets nearer than
/// `left` metres (how close walking gets): the ride and the path to its
/// boarding place. Stops looking at `end`, with the best so far.
pub(super) fn plan(s: &mut PlaySession, from: DVec3, goal: DVec3, left: f64, end: std::time::Instant) -> Option<(Ride, Vec<Waypoint>)> {
    let mut best: Option<(f64, Ride, Vec<Waypoint>)> = None;
    for r in routes(s) {
        let n = r.stops.len();
        let mut legs: Vec<(usize, usize)> = (0..n - 1).flat_map(|i| [(i, i + 1), (i + 1, i)]).collect();
        if r.looped && n > 2 {
            legs.push((n - 1, 0));
        }
        for (i, j) in legs {
            if std::time::Instant::now() >= end {
                break;
            }
            let (a, b) = (r.stops[i], r.stops[j]);
            // Board: the first firm place next to stop a that the bot can
            // walk to.
            let mut to_board = None;
            for spot in beside(s, a, r.size).into_iter().take(6) {
                if let Ok(p) = s.nav_path(from, spot, nav_nodes(from, spot))
                    && p.complete
                {
                    to_board = Some((spot, p));
                    break;
                }
            }
            let Some((board, path)) = to_board else {
                continue;
            };
            // Get off: the place next to stop b from which the goal is
            // nearest.
            let mut off: Option<(f64, DVec3)> = None;
            for spot in beside(s, b, r.size).into_iter().take(6) {
                let Ok(p) = s.nav_path(spot, goal, nav_nodes(spot, goal)) else {
                    continue;
                };
                let rest = if p.complete {
                    0.0
                } else {
                    p.points
                        .last()
                        .map_or(f64::INFINITY, |e| (DVec3::from_array(e.pos) - goal).length())
                };
                if off.is_none_or(|o| rest < o.0) {
                    off = Some((rest, spot));
                }
            }
            let Some((rest, alight)) = off else {
                continue;
            };
            if rest > left - 1.0 {
                continue;
            }
            let score = rest * 100.0 + path.length;
            if best.as_ref().is_some_and(|x| x.0 <= score) {
                continue;
            }
            // Wait a metre back from the boarding place for a run-up, if
            // there is firm ground there.
            let away = DVec3::new(board.x - a.x, 0.0, board.z - a.z).normalize_or_zero();
            let wait = s
                .stand_spots(board + away, 0.3, 0.3)
                .into_iter()
                .next()
                .filter(|w| s.nav_path(board, *w, 2000).is_ok_and(|p| p.complete))
                .unwrap_or(board);
            let mut points = path.points;
            if wait != board {
                points.push(Waypoint {
                    pos: wait.to_array(),
                    jump: false,
                    leap: false,
                });
            }
            let ride = Ride {
                platform: r.id,
                size: r.size,
                at_a: a,
                at_b: b,
                wait,
                board,
                alight,
                stage: Stage::ToBoard,
                since: 0,
                seen_away: false,
            };
            best = Some((score, ride, points));
        }
    }
    best.map(|(_, r, p)| (r, p))
}

impl Ride {
    fn to(&mut self, stage: Stage, now: u64) {
        self.stage = stage;
        self.since = now;
    }

    /// One tick of the ride for a bot at `pos`; `path_done` says the bot
    /// has walked its path to the boarding place.
    pub(super) fn steer(&mut self, s: &PlaySession, pos: DVec3, on_ground: bool, now: u64, path_done: bool) -> RideStep {
        let Some(e) = s.sim().entities.get(&EntityId(self.platform)) else {
            return RideStep::Done;
        };
        let plat = DVec3::from_array(e.pos);
        let top = plat.y + self.size.y;
        let centre = DVec3::new(plat.x, top, plat.z);
        let (out, inside) = footprint(pos, plat, self.size);
        match self.stage {
            Stage::ToBoard => {
                if path_done || (flat(pos, self.wait) < 0.45 && (pos.y - self.wait.y).abs() < 0.5) {
                    self.to(Stage::Wait, now);
                    return RideStep::Drive {
                        toward: self.wait,
                        jump: false,
                    };
                }
                RideStep::Follow
            }
            Stage::Wait => {
                if now > self.since + WAIT_TICKS {
                    return RideStep::Done;
                }
                let gap = flat(plat, self.at_a);
                if gap > 1.0 {
                    self.seen_away = true;
                }
                if self.seen_away && gap < 0.6 && (plat.y - self.at_a.y).abs() < 0.4 {
                    self.to(Stage::Board, now);
                } else {
                    return RideStep::Drive {
                        toward: self.wait,
                        jump: false,
                    };
                }
                self.steer(s, pos, on_ground, now, path_done)
            }
            Stage::Board => {
                if now > self.since + JUMP_TICKS || pos.y < self.board.y - 1.5 {
                    return RideStep::Done;
                }
                if inside > 0.2 && on_ground && (pos.y - top).abs() < 0.25 {
                    self.to(Stage::Riding, now);
                    return self.steer(s, pos, on_ground, now, path_done);
                }
                // Jump at the boarding place, or sooner if close enough;
                // once over the platform, stop pushing so the bot comes
                // down on it instead of flying past.
                let passed = flat(pos, self.wait) + 0.1 >= flat(self.board, self.wait);
                let jump = on_ground && inside == 0.0 && (out <= 1.3 || passed);
                let toward = if !on_ground && inside > 0.0 { pos } else { centre };
                RideStep::Drive { toward, jump }
            }
            Stage::Riding => {
                if pos.y < top - 1.0 || out > 0.5 {
                    return RideStep::Done;
                }
                if flat(plat, self.at_b) < 0.3 && (plat.y - self.at_b.y).abs() < 0.4 {
                    self.to(Stage::Alight, now);
                    return self.steer(s, pos, on_ground, now, path_done);
                }
                RideStep::Drive {
                    toward: centre,
                    jump: false,
                }
            }
            Stage::Alight => {
                if on_ground && flat(pos, self.alight) < 0.6 && (pos.y - self.alight.y).abs() < 0.4 {
                    return RideStep::Done;
                }
                if now > self.since + JUMP_TICKS || pos.y < self.alight.y.min(top) - 1.5 {
                    return RideStep::Done;
                }
                // Run to the edge facing the getting-off place, then jump.
                let jump = on_ground && inside > 0.0 && inside < 0.4;
                RideStep::Drive { toward: self.alight, jump }
            }
        }
    }
}
