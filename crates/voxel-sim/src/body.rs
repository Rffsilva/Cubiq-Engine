//! Rigid bodies made of voxels: debris that breaks off, crates, rocks.
//!
//! A body is its voxel grid plus a few dozen contact points on its hull.
//! Each sub-step moves it, finds points inside solid voxels (of the world
//! or of other bodies), and resolves them with impulses and friction. That
//! is cheap, stable enough for debris, and deterministic: only + - * / and
//! sqrt on f64.

use glam::{DQuat, DVec3, IVec3};

use crate::collide::VoxelWorld;

/// Pull on bodies, m/s² (a little above real, so debris feels weighty at
/// voxel scale).
pub const BODY_GRAVITY: f64 = 14.0;
pub const SUBSTEPS: u32 = 4;
/// Bounciness of contacts.
pub const RESTITUTION: f64 = 0.15;
/// Coulomb friction coefficient.
pub const FRICTION: f64 = 0.7;
/// Density of voxel debris, kg/m³ (stone).
pub const DENSITY: f64 = 2400.0;
/// Density of water, kg/m³: bodies lighter than this float.
pub const WATER_DENSITY: f64 = 1000.0;
/// How strongly liquid slows a body in it, per second.
pub const WATER_DRAG: f64 = 3.0;
/// Below these speeds for [`SLEEP_TICKS`] ticks a body sleeps.
pub const SLEEP_SPEED: f64 = 0.08;
pub const SLEEP_TICKS: u32 = 20;
/// Most contact points kept per body.
pub const MAX_POINTS: usize = 64;
/// Fastest a body may move, m/s (keeps it from tunnelling through floors).
pub const MAX_SPEED: f64 = 40.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// Centre of the voxel box, metres (also where it is drawn).
    pub pos: DVec3,
    pub rot: DQuat,
    pub vel: DVec3,
    /// Angular velocity, radians per second (world axes).
    pub ang: DVec3,
    pub inv_mass: f64,
    pub inv_inertia: f64,
    /// Contact points relative to `pos`, in body axes.
    pub points: Vec<DVec3>,
    /// Bounding sphere radius around `pos`.
    pub radius: f64,
    pub voxel_size: f64,
    pub size: IVec3,
    solid: Vec<bool>,
    pub sleeping: bool,
    still: u32,
    /// What it weighs in liquid, kg/m³: below [`WATER_DENSITY`] it
    /// floats, above it sinks (stone, the default, sinks). Does not
    /// change its mass.
    pub density: f64,
    /// Share of the body in liquid after the last step, 0 to 1.
    pub wet: f64,
}

/// The 26 directions whose farthest points approximate the hull.
fn directions() -> Vec<DVec3> {
    let mut v = Vec::new();
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                if (x, y, z) != (0, 0, 0) {
                    v.push(DVec3::new(x as f64, y as f64, z as f64).normalize());
                }
            }
        }
    }
    v
}

impl Body {
    /// A body from a voxel grid (x fastest, then y, then z; true = solid)
    /// with its box centred on `pos`. None if it has no solid voxel.
    pub fn from_voxels(size: IVec3, solid: Vec<bool>, voxel_size: f64, pos: DVec3) -> Option<Self> {
        let count = solid.iter().filter(|s| **s).count();
        if count == 0 || solid.len() != (size.x * size.y * size.z) as usize {
            return None;
        }
        let half = size.as_dvec3() * voxel_size * 0.5;
        let at = |v: IVec3| -> bool {
            v.cmpge(IVec3::ZERO).all() && v.cmplt(size).all() && solid[(v.x + size.x * (v.y + size.y * v.z)) as usize]
        };
        // Corners of exposed voxels.
        let mut corners: Vec<IVec3> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let v = IVec3::new(x, y, z);
                    if !at(v) {
                        continue;
                    }
                    let exposed = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z]
                        .iter()
                        .any(|d| !at(v + *d));
                    if !exposed {
                        continue;
                    }
                    for c in 0..8 {
                        let k = v + IVec3::new(c & 1, (c >> 1) & 1, (c >> 2) & 1);
                        if seen.insert(k) {
                            corners.push(k);
                        }
                    }
                }
            }
        }
        // Corners pulled in a hair so they sit inside the body's own voxels,
        // not on a face (where rounding picks a side unevenly).
        let inset = voxel_size * 0.02;
        let local = |k: IVec3| {
            let p = k.as_dvec3() * voxel_size - half;
            p - p.signum() * inset
        };
        // Support points in 26 directions, then an even spread of the rest.
        let mut points: Vec<DVec3> = Vec::new();
        for d in directions() {
            let best = corners
                .iter()
                .map(|k| local(*k))
                .max_by(|a, b| a.dot(d).total_cmp(&b.dot(d)))
                .unwrap();
            if !points.contains(&best) {
                points.push(best);
            }
        }
        let room = MAX_POINTS.saturating_sub(points.len());
        if room > 0 && !corners.is_empty() {
            let step = (corners.len() / room).max(1);
            for k in corners.iter().step_by(step) {
                let p = local(*k);
                if points.len() < MAX_POINTS && !points.contains(&p) {
                    points.push(p);
                }
            }
        }
        let radius = points.iter().map(|p| p.length()).fold(0.0, f64::max);
        let mass = count as f64 * voxel_size.powi(3) * DENSITY;
        // A solid box of the same extent.
        let inertia = mass * (half.x * half.x + half.y * half.y + half.z * half.z) * 2.0 / 9.0;
        Some(Self {
            pos,
            rot: DQuat::IDENTITY,
            vel: DVec3::ZERO,
            ang: DVec3::ZERO,
            inv_mass: 1.0 / mass,
            inv_inertia: 1.0 / inertia.max(1e-9),
            points,
            radius,
            voxel_size,
            size,
            solid,
            sleeping: false,
            still: 0,
            density: DENSITY,
            wet: 0.0,
        })
    }

    pub fn mass(&self) -> f64 {
        1.0 / self.inv_mass
    }

    pub fn wake(&mut self) {
        self.sleeping = false;
        self.still = 0;
    }

    /// Push it: change of momentum, kg·m/s, through its centre.
    pub fn impulse(&mut self, j: DVec3) {
        self.wake();
        self.vel += j * self.inv_mass;
    }

    /// Is the world point inside one of its solid voxels?
    pub fn contains(&self, p: DVec3) -> bool {
        let d = p - self.pos;
        if d.length_squared() > (self.radius + self.voxel_size) * (self.radius + self.voxel_size) {
            return false;
        }
        let l = self.rot.inverse() * d + self.size.as_dvec3() * self.voxel_size * 0.5;
        let v = (l / self.voxel_size).floor().as_ivec3();
        self.local_solid(v)
    }

    fn local_solid(&self, v: IVec3) -> bool {
        v.cmpge(IVec3::ZERO).all() && v.cmplt(self.size).all() && self.solid[(v.x + self.size.x * (v.y + self.size.y * v.z)) as usize]
    }

    /// Outward normal and depth of a world point inside this body.
    fn local_contact(&self, p: DVec3, motion: DVec3) -> (DVec3, f64) {
        let half = self.size.as_dvec3() * self.voxel_size * 0.5;
        let l = self.rot.inverse() * (p - self.pos) + half;
        let v = (l / self.voxel_size).floor().as_ivec3();
        let (n, depth) = grid_contact(|q| self.local_solid(q), v, l / self.voxel_size, self.rot.inverse() * motion);
        (self.rot * n, depth * self.voxel_size)
    }

    /// One tick against the world and other bodies (`others` are not
    /// moved here; pairs push each other through their own steps).
    pub fn step(&mut self, w: &mut dyn VoxelWorld, others: &[&Body], dt: f64) {
        if self.sleeping {
            return;
        }
        let h = dt / SUBSTEPS as f64;
        let vs = w.voxel_size();
        let (pos0, rot0) = (self.pos, self.rot);
        for _ in 0..SUBSTEPS {
            self.vel.y -= BODY_GRAVITY * h;
            // Liquid: lift by the share of the body in it, and drag.
            let mut in_liquid = u32::from(w.liquid((self.pos / vs).floor().as_ivec3()));
            for i in 0..self.points.len() {
                let p = self.pos + self.rot * self.points[i];
                in_liquid += u32::from(w.liquid((p / vs).floor().as_ivec3()));
            }
            self.wet = in_liquid as f64 / (self.points.len() + 1) as f64;
            if in_liquid > 0 {
                self.vel.y += BODY_GRAVITY * (WATER_DENSITY / self.density.max(1.0)) * self.wet * h;
                let keep = 1.0 - (WATER_DRAG * self.wet * h).min(1.0);
                self.vel *= keep;
                self.ang *= keep;
            }
            let speed = self.vel.length();
            if speed > MAX_SPEED {
                self.vel *= MAX_SPEED / speed;
            }
            self.pos += self.vel * h;
            let a = self.ang * h * 0.5;
            let dq = DQuat::from_xyzw(a.x, a.y, a.z, 0.0) * self.rot;
            self.rot = DQuat::from_xyzw(self.rot.x + dq.x, self.rot.y + dq.y, self.rot.z + dq.z, self.rot.w + dq.w).normalize();
            for i in 0..self.points.len() {
                let p = self.pos + self.rot * self.points[i];
                let v = (p / vs).floor().as_ivec3();
                if w.solid(v) {
                    let motion = self.vel + self.ang.cross(p - self.pos);
                    let (n, depth) = grid_contact(|q| w.solid(q), v, p / vs, motion);
                    self.resolve(p, n, depth * vs);
                    continue;
                }
                for o in others {
                    if o.contains(p) {
                        let motion = self.vel + self.ang.cross(p - self.pos) - o.vel - o.ang.cross(p - o.pos);
                        let (n, depth) = o.local_contact(p, motion);
                        self.resolve(p, n, depth * 0.5);
                        break;
                    }
                }
            }
            self.ang *= 0.998;
        }
        // Judge rest by how far it actually went this tick: a resting body
        // still carries a sub-step of gravity in its velocity.
        let moved = (self.pos - pos0).length() / dt;
        let turned = rot0.angle_between(self.rot) / dt * self.radius;
        if moved < SLEEP_SPEED && turned < SLEEP_SPEED {
            self.still += 1;
            if self.still >= SLEEP_TICKS {
                self.sleeping = true;
                self.vel = DVec3::ZERO;
                self.ang = DVec3::ZERO;
            }
        } else {
            self.still = 0;
        }
    }

    /// Push the point at `p` out along `n` by `depth` and stop it moving
    /// into the surface.
    fn resolve(&mut self, p: DVec3, n: DVec3, depth: f64) {
        let r = p - self.pos;
        let vp = self.vel + self.ang.cross(r);
        let vn = vp.dot(n);
        // Positional correction (a share, so many points share the work).
        self.pos += n * (depth * 0.35);
        if vn >= 0.0 {
            return;
        }
        let rn = r.cross(n);
        let k = self.inv_mass + self.inv_inertia * rn.length_squared();
        let bounce = if vn < -1.0 { RESTITUTION } else { 0.0 };
        let j = -(1.0 + bounce) * vn / k;
        self.vel += n * (j * self.inv_mass);
        self.ang += rn * (j * self.inv_inertia);
        // Friction against the sliding direction.
        let vp = self.vel + self.ang.cross(r);
        let vt = vp - n * vp.dot(n);
        let st = vt.length();
        if st > 1e-9 {
            let t = vt / st;
            let rt = r.cross(t);
            let kt = self.inv_mass + self.inv_inertia * rt.length_squared();
            let jt = (st / kt).min(FRICTION * j);
            self.vel -= t * (jt * self.inv_mass);
            self.ang -= rt * (jt * self.inv_inertia);
        }
    }
}

/// Normal (towards free space) and depth, in voxels, of a point `p` (in
/// voxel units) inside solid voxel `v` of a grid: the nearest face of the
/// voxel that has free space behind it. A buried voxel pushes up.
///
/// A point moving fast (`motion`, in the grid's axes) came in through the
/// face it was moving against, so that face wins over a nearer side face.
fn grid_contact(mut solid: impl FnMut(IVec3) -> bool, v: IVec3, p: DVec3, motion: DVec3) -> (DVec3, f64) {
    let f = p - v.as_dvec3();
    if motion.length_squared() > 0.25 {
        let mut entry: Option<(DVec3, f64, f64)> = None;
        for d in [IVec3::Y, IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let facing = -motion.dot(d.as_dvec3());
            if facing > 0.0 && !solid(v + d) && entry.is_none_or(|e| facing > e.2 + 1e-9) {
                let depth = match d {
                    IVec3::Y => 1.0 - f.y,
                    IVec3::NEG_Y => f.y,
                    IVec3::X => 1.0 - f.x,
                    IVec3::NEG_X => f.x,
                    IVec3::Z => 1.0 - f.z,
                    _ => f.z,
                };
                entry = Some((d.as_dvec3(), depth, facing));
            }
        }
        if let Some((n, depth, _)) = entry {
            return (n, depth.clamp(0.0, 1.0));
        }
    }
    let mut best = (DVec3::Y, f64::MAX);
    // Up first so ties settle on the floor.
    let faces = [
        (IVec3::Y, 1.0 - f.y),
        (IVec3::NEG_Y, f.y),
        (IVec3::X, 1.0 - f.x),
        (IVec3::NEG_X, f.x),
        (IVec3::Z, 1.0 - f.z),
        (IVec3::NEG_Z, f.z),
    ];
    for (d, depth) in faces {
        if depth < best.1 - 1e-9 && !solid(v + d) {
            best = (d.as_dvec3(), depth);
        }
    }
    if best.1 == f64::MAX {
        return (DVec3::Y, 1.0 - f.y);
    }
    (best.0, best.1.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::TestWorld;

    fn cube(n: i32, pos: DVec3) -> Body {
        Body::from_voxels(IVec3::splat(n), vec![true; (n * n * n) as usize], 0.0625, pos).unwrap()
    }

    #[test]
    fn a_dropped_block_lands_and_sleeps() {
        let mut w = TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        };
        let mut b = cube(8, DVec3::new(0.0, 3.0, 0.0));
        let mut t = 0;
        while !b.sleeping && t < 300 {
            b.step(&mut w, &[], 1.0 / 30.0);
            t += 1;
        }
        assert!(b.sleeping, "asleep after {t} ticks: {:?} {:?}", b.pos, b.vel);
        // Half a metre cube resting on y = 0: centre near 0.25.
        assert!((b.pos.y - 0.25).abs() < 0.08, "rests at {}", b.pos.y);
        assert!(b.pos.x.abs() < 0.2 && b.pos.z.abs() < 0.2);
    }

    #[test]
    fn same_start_same_result() {
        let run = || {
            let mut w = TestWorld {
                vs: 0.0625,
                ground_below: Some(0),
                ..Default::default()
            };
            let mut b = cube(6, DVec3::new(0.0, 2.0, 0.0));
            b.ang = DVec3::new(1.0, 0.3, -2.0);
            b.vel = DVec3::new(1.5, 0.0, 0.5);
            for _ in 0..90 {
                b.step(&mut w, &[], 1.0 / 30.0);
            }
            (b.pos, b.rot)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn a_block_lands_on_another() {
        let mut w = TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        };
        let mut low = cube(8, DVec3::new(0.0, 0.25, 0.0));
        low.sleeping = true;
        let mut high = cube(8, DVec3::new(0.0, 2.0, 0.0));
        for _ in 0..150 {
            high.step(&mut w, &[&low], 1.0 / 30.0);
        }
        assert!((high.pos.y - 0.75).abs() < 0.06, "rests on the lower block: {}", high.pos);
        assert!(high.pos.x.abs() < 0.1 && high.pos.z.abs() < 0.1, "stays on top: {}", high.pos);
    }
}
