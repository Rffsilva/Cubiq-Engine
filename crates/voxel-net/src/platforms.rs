//! Moving platforms on the wire. A client predicts its own player, so it
//! must know where the platforms are on the tick each of its inputs is
//! applied, which is later than the newest update it has. Platforms move
//! in straight lines most of the time, so the server sends each one's
//! exact position and its move per tick only when that changes (it
//! started, stopped or turned), and the client works the rest out.

use glam::DVec3;
use voxel_sim::Aabb;

/// A platform's motion: where it was on `tick` and how far it moves each
/// tick from the one before `tick` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub pos: DVec3,
    pub step: DVec3,
    pub tick: u64,
}

/// The server sends a platform again when it is further than this from
/// where its last track puts it, metres. Far below what a client counts
/// as a prediction error.
pub const TRACK_ERROR: f64 = 1e-9;

impl Track {
    /// As sent in a state of `tick`: [id, x, y, z, step x, step y, step z].
    pub fn from_wire(m: &[f64; 7], tick: u64) -> (u32, Self) {
        (
            m[0] as u32,
            Self {
                pos: DVec3::new(m[1], m[2], m[3]),
                step: DVec3::new(m[4], m[5], m[6]),
                tick,
            },
        )
    }

    pub fn to_wire(&self, id: u32) -> [f64; 7] {
        let (p, s) = (self.pos, self.step);
        [id as f64, p.x, p.y, p.z, s.x, s.y, s.z]
    }

    /// Where the platform is on `tick` (which may be a fraction, and one
    /// tick before the track's own).
    pub fn at(&self, tick: f64) -> DVec3 {
        self.pos + self.step * (tick - self.tick as f64).max(-1.0)
    }

    /// Its box of `size` on `tick` (as `Entity::zone`).
    pub fn zone(&self, size: [f64; 3], tick: f64) -> Aabb {
        let (p, s) = (self.at(tick), DVec3::from_array(size));
        Aabb::new(p - DVec3::new(s.x / 2.0, 0.0, s.z / 2.0), p + DVec3::new(s.x / 2.0, s.y, s.z / 2.0))
    }

    /// Does this track still say where the platform is: at `pos` on
    /// `tick`, moving `step` a tick?
    pub fn predicts(&self, pos: DVec3, step: DVec3, tick: u64) -> bool {
        (self.at(tick as f64) - pos).abs().max_element() <= TRACK_ERROR && (self.step - step).abs().max_element() <= TRACK_ERROR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_follows_a_straight_move_and_notices_a_stop() {
        let step = DVec3::new(0.05, 0.0, -0.02);
        let t = Track {
            pos: DVec3::new(1.0, 2.0, 3.0),
            step,
            tick: 10,
        };
        assert_eq!(t.at(9.0), DVec3::new(1.0, 2.0, 3.0) - step);
        assert!(t.predicts(DVec3::new(1.0, 2.0, 3.0) + step * 20.0, step, 30));
        // It stopped: neither the place nor the step fits.
        assert!(!t.predicts(t.at(29.0), DVec3::ZERO, 30));
        let (id, back) = Track::from_wire(&t.to_wire(7), 10);
        assert_eq!((id, back), (7, t));
        let z = t.zone([2.0, 0.5, 4.0], 10.0);
        assert_eq!((z.min, z.max), (DVec3::new(0.0, 2.0, 1.0), DVec3::new(2.0, 2.5, 5.0)));
    }
}
