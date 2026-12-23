//! Boxes against the voxel grid.
//!
//! Movement is split by axis (y first, then x, then z): along each axis
//! the box advances voxel layer by voxel layer and stops flush against the
//! first solid layer. That is exact on a grid and cheap: a 0.6 x 1.8 m
//! character crosses about 300 voxels per layer at 6.25 cm.

use glam::{DVec3, IVec3};

/// What the simulation needs from the world.
pub trait VoxelWorld {
    /// Edge of one voxel, metres.
    fn voxel_size(&self) -> f64;
    /// True for solid voxels (anything but air and liquids).
    fn solid(&mut self, v: IVec3) -> bool;
    /// True for liquid voxels (water): never solid, characters swim in
    /// them and bodies float or sink.
    fn liquid(&mut self, _v: IVec3) -> bool {
        false
    }

    /// True for a solid voxel one can see through (glass).
    fn see_through(&mut self, _v: IVec3) -> bool {
        false
    }

    /// True if any voxel of the box `lo..hi` (`hi` not included) is solid.
    /// The same answer as asking [`Self::solid`] for each voxel; worlds
    /// that can test many voxels at once (a brick of solid bits) do.
    fn any_solid(&mut self, lo: IVec3, hi: IVec3) -> bool {
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    if self.solid(IVec3::new(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Gap kept between a box and the surface it rests against, metres. Keeps
/// the box out of the touching voxel layer when its face is rounded.
pub const SKIN: f64 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: DVec3,
    pub max: DVec3,
}

impl Aabb {
    pub fn new(min: DVec3, max: DVec3) -> Self {
        Self { min, max }
    }

    /// A box standing on `feet` (centre of its bottom face).
    pub fn standing(feet: DVec3, half_width: f64, height: f64) -> Self {
        Self {
            min: feet - DVec3::new(half_width, 0.0, half_width),
            max: feet + DVec3::new(half_width, height, half_width),
        }
    }

    pub fn translate(&self, d: DVec3) -> Self {
        Self {
            min: self.min + d,
            max: self.max + d,
        }
    }

    pub fn overlaps(&self, o: &Aabb) -> bool {
        self.min.x < o.max.x
            && o.min.x < self.max.x
            && self.min.y < o.max.y
            && o.min.y < self.max.y
            && self.min.z < o.max.z
            && o.min.z < self.max.z
    }

    pub fn contains(&self, p: DVec3) -> bool {
        p.cmpge(self.min).all() && p.cmplt(self.max).all()
    }

    /// The voxels the box covers (open at the max side).
    fn voxels(&self, vs: f64) -> (IVec3, IVec3) {
        let lo = (self.min / vs).floor().as_ivec3();
        let hi = (self.max / vs).ceil().as_ivec3();
        (lo, hi)
    }
}

/// True if any voxel inside the box is solid.
pub fn overlaps_solid(w: &mut dyn VoxelWorld, b: &Aabb) -> bool {
    let (lo, hi) = b.voxels(w.voxel_size());
    w.any_solid(lo, hi)
}

/// True if the one-voxel-thick layer `layer` across `axis` holds a solid
/// voxel within the box's cross-section.
fn layer_solid(w: &mut dyn VoxelWorld, b: &Aabb, axis: usize, layer: i32) -> bool {
    let (mut lo, mut hi) = b.voxels(w.voxel_size());
    lo[axis] = layer;
    hi[axis] = layer + 1;
    w.any_solid(lo, hi)
}

/// Move the box by `d` along one axis, stopping at the first solid layer.
/// Returns the distance actually moved and whether it was stopped.
pub fn sweep_axis(w: &mut dyn VoxelWorld, b: &Aabb, axis: usize, d: f64) -> (f64, bool) {
    if d == 0.0 {
        return (0.0, false);
    }
    let vs = w.voxel_size();
    if d > 0.0 {
        let face = b.max[axis];
        // Layers whose low face lies in (face, face + d).
        let first = (face / vs).ceil() as i32;
        let last = ((face + d) / vs).ceil() as i32 - 1;
        for layer in first..=last {
            if layer_solid(w, b, axis, layer) {
                let stop = layer as f64 * vs - SKIN;
                return ((stop - face).max(0.0).min(d), true);
            }
        }
        (d, false)
    } else {
        let face = b.min[axis];
        // Layers whose high face lies in (face + d, face).
        let first = (face / vs).floor() as i32 - 1;
        let last = ((face + d) / vs).floor() as i32;
        let mut layer = first;
        while layer >= last {
            if layer_solid(w, b, axis, layer) {
                let stop = (layer + 1) as f64 * vs + SKIN;
                return ((stop - face).min(0.0).max(d), true);
            }
            layer -= 1;
        }
        (d, false)
    }
}

/// Move the box by `d`, axis by axis (y, x, z). Returns the new box and
/// which axes were stopped.
pub fn move_box(w: &mut dyn VoxelWorld, b: &Aabb, d: DVec3) -> (Aabb, [bool; 3]) {
    let mut b = *b;
    let mut hit = [false; 3];
    for axis in [1usize, 0, 2] {
        let (m, h) = sweep_axis(w, &b, axis, d[axis]);
        let mut t = DVec3::ZERO;
        t[axis] = m;
        b = b.translate(t);
        hit[axis] = h;
    }
    (b, hit)
}

/// A world made of a fixed set of solid voxels, for tests.
#[derive(Default)]
pub struct TestWorld {
    pub vs: f64,
    pub solid: std::collections::HashSet<IVec3>,
    /// Everything below this voxel row is solid ground.
    pub ground_below: Option<i32>,
    /// A box of water (voxels from the first corner up to, not
    /// including, the second) wherever it is not solid.
    pub water: Option<(IVec3, IVec3)>,
}

impl VoxelWorld for TestWorld {
    fn voxel_size(&self) -> f64 {
        self.vs
    }

    fn solid(&mut self, v: IVec3) -> bool {
        self.ground_below.is_some_and(|g| v.y < g) || self.solid.contains(&v)
    }

    fn liquid(&mut self, v: IVec3) -> bool {
        !self.solid(v) && self.water.is_some_and(|(lo, hi)| v.cmpge(lo).all() && v.cmplt(hi).all())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> TestWorld {
        TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn falls_onto_the_ground_and_stops_flush() {
        let mut w = flat();
        let b = Aabb::standing(DVec3::new(0.3, 1.0, 0.3), 0.3, 1.8);
        let (b2, hit) = move_box(&mut w, &b, DVec3::new(0.0, -5.0, 0.0));
        assert!(hit[1]);
        assert!((b2.min.y - SKIN).abs() < 1e-9, "{}", b2.min.y);
        // Resting: a further small fall does not move it.
        let (b3, hit) = move_box(&mut w, &b2, DVec3::new(0.0, -0.01, 0.0));
        assert!(hit[1]);
        assert!((b3.min.y - b2.min.y).abs() < 1e-9);
        assert!(!overlaps_solid(&mut w, &b3));
    }

    #[test]
    fn walls_stop_sideways_movement() {
        let mut w = flat();
        for y in 0..40 {
            for z in -20..20 {
                w.solid.insert(IVec3::new(16, y, z)); // wall at x = 1.0 m
            }
        }
        let b = Aabb::standing(DVec3::new(0.0, SKIN, 0.0), 0.3, 1.8);
        let (b2, hit) = move_box(&mut w, &b, DVec3::new(2.0, 0.0, 0.0));
        assert!(hit[0]);
        assert!((b2.max.x - (1.0 - SKIN)).abs() < 1e-9, "{}", b2.max.x);
        let (b3, hit) = move_box(&mut w, &b2, DVec3::new(-0.5, 0.0, 0.0));
        assert!(!hit[0]);
        assert!((b3.max.x - (0.5 - SKIN)).abs() < 1e-9);
    }
}
