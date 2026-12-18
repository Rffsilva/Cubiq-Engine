//! Moving platforms: solid boxes ("platform" entities) that carry the
//! characters standing on them. The server and a client predicting its
//! own player run the same code here, so a rider is predicted exactly.

use glam::DVec3;

use crate::collide::{Aabb, VoxelWorld};
use crate::controller::{CharacterParams, CharacterState};
use crate::entity::EntityId;
use crate::sim::Sim;

/// A platform that moves this far or more in one tick (metres) was
/// teleported: nothing is carried.
pub const TELEPORT: f64 = 4.0;
/// A character whose feet are this close above a platform's top (metres)
/// is riding it.
pub const RIDE_GAP: f64 = 0.15;

/// How far a platform box moved in a tick, if that carries characters:
/// it moved at all, and less than [`TELEPORT`].
pub fn carries(old: &Aabb, new: &Aabb) -> Option<DVec3> {
    let d = new.min - old.min;
    (d.length_squared() > 1e-12 && d.length() < TELEPORT).then_some(d)
}

/// Move a character with the platforms that moved this tick: `moved` is
/// each one's box before, its box now and the move between them (see
/// [`carries`]), in entity id order. A character standing on one rides
/// along; one a platform moved into is pushed. Returns whether it moved.
pub fn carry(c: &mut CharacterState, params: &CharacterParams, vs: f64, moved: &[(Aabb, Aabb, DVec3)]) -> bool {
    let body = Aabb::standing(c.pos(), params.half_width, params.height);
    for (old, new, d) in moved {
        let over = body.min.x < old.max.x && body.max.x > old.min.x && body.min.z < old.max.z && body.max.z > old.min.z;
        let riding = over && (body.min.y - old.max.y).abs() < RIDE_GAP;
        if riding || new.overlaps(&body) {
            let mut p = c.pos() + *d;
            if riding {
                // Collision is per voxel: stand on the top voxel the box
                // fills, not a little inside it.
                p.y = ((new.max.y / vs - 0.5).floor() + 1.0) * vs + 1e-4;
            }
            c.pos = p.to_array();
            return true;
        }
    }
    false
}

/// A world with platform boxes in it: a voxel whose centre is inside a
/// box is solid.
pub struct WithBoxes<'a, 'w> {
    pub w: &'w mut dyn VoxelWorld,
    pub boxes: &'a [Aabb],
}

impl VoxelWorld for WithBoxes<'_, '_> {
    fn voxel_size(&self) -> f64 {
        self.w.voxel_size()
    }

    fn solid(&mut self, v: glam::IVec3) -> bool {
        if self.w.solid(v) {
            return true;
        }
        if self.boxes.is_empty() {
            return false;
        }
        let c = (v.as_dvec3() + DVec3::splat(0.5)) * self.w.voxel_size();
        self.boxes.iter().any(|b| b.contains(c))
    }
}

impl Sim {
    /// How far a platform moved since the last step (what its riders are
    /// carried by in the next one), metres. Zero for one that stood
    /// still, is new, or was teleported.
    pub fn platform_step(&self, id: EntityId) -> DVec3 {
        let now = self.entities.get(&id).and_then(|e| e.zone());
        match (self.platform_prev.get(&id), now) {
            (Some(old), Some(new)) => carries(old, &new).unwrap_or(DVec3::ZERO),
            _ => DVec3::ZERO,
        }
    }
}
