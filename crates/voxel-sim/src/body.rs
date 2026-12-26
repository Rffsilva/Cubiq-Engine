//! Rigid bodies made of voxels: debris that breaks off, crates, rocks.
//!
//! A body is its voxel grid plus a few dozen contact points on its hull.
//! Each sub-step moves it, finds points inside solid voxels (of the world
//! or of other bodies), and resolves them with impulses and friction. That
//! is cheap, stable enough for debris, and deterministic: only + - * / and
//! sqrt on f64.

use glam::{DMat3, DQuat, DVec3, IVec3};

use crate::collide::VoxelWorld;

/// Pull on bodies, m/s² (a little above real, so debris feels weighty at
/// voxel scale).
pub const BODY_GRAVITY: f64 = 14.0;
/// Ticks the pieces of a broken thing pass through each other, and through
/// what is left standing of it.
pub const YOUNG: u8 = 14;
/// Voxels a buried point looks for a way out.
const BURIED: i32 = 8;
const YOUNG_FIXED: u8 = 5;
const SUBSTEPS: u32 = 4;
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
    pub(crate) still: u32,
    /// What it weighs in liquid, kg/m³: below [`WATER_DENSITY`] it
    /// floats, above it sinks (stone, the default, sinks). Does not
    /// change its mass.
    pub density: f64,
    /// It stands still whatever happens to it (until this is taken back).
    pub fixed: bool,
    /// Pieces of one thing that broke have the same number (0: none). Just
    /// broken, they do not touch each other: they fit together so tightly
    /// that they would jam instead of falling.
    pub kin: u64,
    /// Ticks left of that.
    pub young: u8,
    /// Share of the body in liquid after the last step, 0 to 1.
    pub wet: f64,
    /// Moved by the solver for joined things ([`crate::solver`]), which
    /// knows its true balance and pushes both ways, instead of by
    /// [`Self::step`].
    pub exact: bool,
    /// Its centre of mass from `pos`, in body axes.
    pub com: DVec3,
    /// What turns it: the inverse of its inertia about the centre of mass,
    /// in body axes.
    pub inv_turn: DMat3,
    /// The entity's `pos` from the body's, in body axes: zero for a model,
    /// whose `pos` is the centre of its box.
    pub origin: DVec3,
    pub friction: f64,
    /// How much of a hard hit it springs back with, 0 to 1.
    pub bounce: f64,
    /// Times the usual pull (0 floats in the air).
    pub gravity: f64,
    /// Slowing by the air, per second.
    pub drag: f64,
    /// Steady pushes on it, by name.
    pub pushes: Vec<Push>,
    /// Its wheels and engine.
    pub vehicle: Option<Box<crate::vehicle::Vehicle>>,
    /// Where it touches things, kept from tick to tick so that what rests
    /// stays at rest.
    pub(crate) touches: Vec<crate::solver::Touch>,
}

/// A steady push on a body (`game.push`).
#[derive(Clone, Debug, PartialEq)]
pub struct Push {
    pub name: String,
    /// Newtons.
    pub force: DVec3,
    /// Newton metres.
    pub torque: DVec3,
    /// Where, metres from `pos` in body axes; none: the centre of mass.
    pub at: Option<DVec3>,
    /// `force` and `torque` turn with the body.
    pub own: bool,
    /// The tick it ends on.
    pub until: Option<u64>,
}

/// Contact points of a body of the solver, and how far apart they are at
/// the most, metres.
const EXACT_POINTS: usize = 500;
const EXACT_APART: f64 = 0.22;

/// The centre of mass of a voxel grid (from the middle of its box), and the
/// inverse of its inertia about that.
fn balance(size: IVec3, solid: &[bool], vs: f64, mass: f64) -> (DVec3, DMat3) {
    let half = size.as_dvec3() * 0.5;
    let (mut n, mut sum, mut sq, mut mixed) = (0.0, DVec3::ZERO, DVec3::ZERO, DVec3::ZERO);
    let mut i = 0;
    for z in 0..size.z {
        for y in 0..size.y {
            for x in 0..size.x {
                if solid[i] {
                    let p = DVec3::new(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5) - half;
                    n += 1.0;
                    sum += p;
                    sq += p * p;
                    mixed += DVec3::new(p.x * p.y, p.x * p.z, p.y * p.z);
                }
                i += 1;
            }
        }
    }
    let c = sum / n;
    // A voxel's own share too, or a rod one voxel thick would spin freely.
    let s = sq / n - c * c + DVec3::splat(1.0 / 12.0);
    let (xy, xz, yz) = (mixed.x / n - c.x * c.y, mixed.y / n - c.x * c.z, mixed.z / n - c.y * c.z);
    let turn = DMat3::from_cols(
        DVec3::new(s.y + s.z, -xy, -xz),
        DVec3::new(-xy, s.x + s.z, -yz),
        DVec3::new(-xz, -yz, s.x + s.y),
    );
    (c * vs, (turn * (mass * vs * vs)).inverse())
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
        // Corners of exposed voxels.
        let mut corners: Vec<IVec3> = Vec::new();
        let (nx, ny) = (size.x as usize, (size.x * size.y) as usize);
        let (row, layer) = (size.x as usize + 1, (size.x as usize + 1) * (size.y as usize + 1));
        let mut seen = vec![false; layer * (size.z as usize + 1)];
        for z in 0..size.z {
            for y in 0..size.y {
                let start = nx * y as usize + ny * z as usize;
                let cells = &solid[start..start + nx];
                // A big hollow piece is mostly rows of air.
                if !cells.contains(&true) {
                    continue;
                }
                let edge = y == 0 || z == 0 || y == size.y - 1 || z == size.z - 1;
                for x in 0..nx {
                    if !cells[x] {
                        continue;
                    }
                    let i = start + x;
                    let inside = !edge
                        && x > 0
                        && x + 1 < nx
                        && cells[x - 1]
                        && cells[x + 1]
                        && solid[i - nx]
                        && solid[i + nx]
                        && solid[i - ny]
                        && solid[i + ny];
                    if inside {
                        continue;
                    }
                    let v = IVec3::new(x as i32, y, z);
                    for c in 0..8 {
                        let k = v + IVec3::new(c & 1, (c >> 1) & 1, (c >> 2) & 1);
                        let was = &mut seen[k.x as usize + row * k.y as usize + layer * k.z as usize];
                        if !std::mem::replace(was, true) {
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
        // The outermost in any direction is an end of its row along x.
        let mut ends = vec![(i32::MAX, i32::MIN); (size.y as usize + 1) * (size.z as usize + 1)];
        let row_of = |k: &IVec3| k.y as usize + (size.y as usize + 1) * k.z as usize;
        for k in &corners {
            let e = &mut ends[row_of(k)];
            *e = (e.0.min(k.x), e.1.max(k.x));
        }
        let outer: Vec<DVec3> = corners
            .iter()
            .filter(|k| k.x == ends[row_of(k)].0 || k.x == ends[row_of(k)].1)
            .map(|k| local(*k))
            .collect();
        let mut points: Vec<DVec3> = Vec::new();
        for d in directions() {
            let best = outer.iter().map(|p| (p.dot(d), *p)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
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
        let (com, inv_turn) = balance(size, &solid, voxel_size, mass);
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
            fixed: false,
            kin: 0,
            young: 0,
            wet: 0.0,
            exact: false,
            com,
            inv_turn,
            origin: DVec3::ZERO,
            friction: FRICTION,
            bounce: RESTITUTION,
            gravity: 1.0,
            drag: 0.0,
            pushes: Vec::new(),
            vehicle: None,
            touches: Vec::new(),
        })
    }

    /// Hand it to the solver for joined things, with contact points close
    /// enough together that no post slips between them.
    pub fn make_exact(&mut self) {
        if std::mem::replace(&mut self.exact, true) {
            return;
        }
        let mut apart = (self.radius * 0.25).min(EXACT_APART).max(self.voxel_size);
        loop {
            let points = self.spread(apart);
            if points.len() <= EXACT_POINTS {
                self.points = points;
                break;
            }
            apart *= 1.3;
        }
        self.radius = self.points.iter().map(|p| p.length()).fold(0.0, f64::max);
    }

    /// Corners of its surface about `apart` metres from each other, the
    /// outermost of each neighbourhood.
    fn spread(&self, apart: f64) -> Vec<DVec3> {
        let half = self.size.as_dvec3() * self.voxel_size * 0.5;
        let inset = self.voxel_size * 0.02;
        let mut best: std::collections::BTreeMap<[i32; 3], (f64, DVec3)> = Default::default();
        let around = [IVec3::X, IVec3::Y, IVec3::Z, IVec3::NEG_X, IVec3::NEG_Y, IVec3::NEG_Z];
        for z in 0..self.size.z {
            for y in 0..self.size.y {
                for x in 0..self.size.x {
                    let v = IVec3::new(x, y, z);
                    if !self.local_solid(v) || around.iter().all(|d| self.local_solid(v + *d)) {
                        continue;
                    }
                    for c in 0..8 {
                        let p = (v + IVec3::new(c & 1, (c >> 1) & 1, (c >> 2) & 1)).as_dvec3() * self.voxel_size - half;
                        let p = p - p.signum() * inset;
                        let cell = (p / apart).round().as_ivec3().to_array();
                        let far = p.length_squared();
                        let b = best.entry(cell).or_insert((far, p));
                        if far > b.0 + 1e-12 {
                            *b = (far, p);
                        }
                    }
                }
            }
        }
        best.into_values().map(|b| b.1).collect()
    }

    /// Make it weigh this much, kg; how it is spread stays.
    pub fn set_mass(&mut self, kg: f64) {
        let times = kg * self.inv_mass;
        self.inv_mass = 1.0 / kg;
        self.inv_inertia /= times;
        self.inv_turn *= 1.0 / times;
    }

    /// A part of `whole` that goes on in its place: as heavy for its size,
    /// moved in the same way.
    pub fn like(&mut self, whole: &Body) {
        let share = self.count() as f64 * self.voxel_size.powi(3) / (whole.count() as f64 * whole.voxel_size.powi(3)).max(1e-12);
        self.set_mass((whole.mass() * share).max(1e-6));
        (self.friction, self.bounce, self.gravity, self.drag) = (whole.friction, whole.bounce, whole.gravity, whole.drag);
        if whole.exact {
            self.make_exact();
        }
    }

    /// The entity's `pos` for where the body is.
    pub fn entity_pos(&self) -> DVec3 {
        self.pos + self.rot * self.origin
    }

    /// Put it where its entity is, turned `rot`.
    pub fn place(&mut self, entity: DVec3, rot: DQuat) {
        self.rot = rot;
        self.pos = entity - rot * self.origin;
        self.touches.clear();
        self.wake();
    }

    /// The speed of the point of it that is at `p` now.
    pub fn speed_at(&self, p: DVec3) -> DVec3 {
        self.vel + self.ang.cross(p - self.pos - self.rot * self.com)
    }

    /// Push it at a point of the world, kg·m/s: it turns too.
    pub fn impulse_at(&mut self, j: DVec3, p: DVec3) {
        if self.fixed {
            return;
        }
        self.wake();
        self.vel += j * self.inv_mass;
        let r = p - self.pos - self.rot * self.com;
        let own = self.rot.inverse() * r.cross(j);
        self.ang += self.rot * (self.inv_turn * own);
    }

    pub fn mass(&self) -> f64 {
        1.0 / self.inv_mass
    }

    /// Solid voxels in it.
    pub fn count(&self) -> usize {
        self.solid.iter().filter(|s| **s).count()
    }

    /// The place in its solid voxels nearest to a point (the middle of a
    /// voxel, or the point itself when it is inside one).
    pub fn nearest(&self, p: DVec3) -> Option<DVec3> {
        if self.contains(p) {
            return Some(p);
        }
        let half = self.size.as_dvec3() * 0.5;
        let l = self.rot.inverse() * (p - self.pos) / self.voxel_size + half;
        let mut best: Option<(f64, DVec3)> = None;
        let mut i = 0;
        for z in 0..self.size.z {
            for y in 0..self.size.y {
                for x in 0..self.size.x {
                    if self.solid[i] {
                        let c = DVec3::new(x as f64, y as f64, z as f64) + DVec3::splat(0.5);
                        let d = c.distance_squared(l);
                        if best.is_none_or(|b| d < b.0) {
                            best = Some((d, c));
                        }
                    }
                    i += 1;
                }
            }
        }
        best.map(|(_, c)| self.pos + self.rot * ((c - half) * self.voxel_size))
    }

    /// How far along a ray (length 1) it meets a solid voxel, up to `range`.
    pub fn ray(&self, from: DVec3, dir: DVec3, range: f64) -> Option<f64> {
        let to = self.pos - from;
        let along = to.dot(dir);
        let reach = self.radius + self.voxel_size;
        if (to - dir * along).length_squared() > reach * reach {
            return None;
        }
        let step = self.voxel_size * 0.4;
        let mut t = (along - reach).max(0.0);
        let end = (along + reach).min(range);
        while t <= end {
            if self.contains(from + dir * t) {
                return Some(t);
            }
            t += step;
        }
        None
    }

    pub fn wake(&mut self) {
        if self.fixed {
            return;
        }
        self.sleeping = false;
        self.still = 0;
    }

    /// Push it: change of momentum, kg·m/s, through its centre.
    pub fn impulse(&mut self, j: DVec3) {
        if self.fixed {
            return;
        }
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

    pub(crate) fn local_solid(&self, v: IVec3) -> bool {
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
        self.step_with(w, others, dt, BODY_GRAVITY);
    }

    /// [`Self::step`] with another pull, m/s².
    pub fn step_with(&mut self, w: &mut dyn VoxelWorld, others: &[&Body], dt: f64, gravity: f64) {
        if self.sleeping || self.fixed {
            return;
        }
        let h = dt / SUBSTEPS as f64;
        let vs = w.voxel_size();
        let (pos0, rot0) = (self.pos, self.rot);
        // Only those it can touch this tick.
        let far = self.radius + (self.vel.length() + 5.0) * dt + 0.25;
        let apart = |o: &Body| {
            let ticks = if o.fixed { YOUNG - YOUNG_FIXED } else { 0 };
            self.kin == 0 || o.kin != self.kin || self.young <= ticks
        };
        let others: Vec<&Body> = others
            .iter()
            .copied()
            .filter(|o| apart(o))
            .filter(|o| (o.pos - pos0).length_squared() < (far + o.radius + o.voxel_size).powi(2))
            .collect();
        self.young = self.young.saturating_sub(1);
        for _ in 0..SUBSTEPS {
            self.vel.y -= gravity * h;
            // Liquid: lift by the share of the body in it, and drag.
            let mut in_liquid = u32::from(w.liquid((self.pos / vs).floor().as_ivec3()));
            for i in 0..self.points.len() {
                let p = self.pos + self.rot * self.points[i];
                in_liquid += u32::from(w.liquid((p / vs).floor().as_ivec3()));
            }
            self.wet = in_liquid as f64 / (self.points.len() + 1) as f64;
            if in_liquid > 0 {
                self.vel.y += gravity * (WATER_DENSITY / self.density.max(1.0)) * self.wet * h;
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
                for o in &others {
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
/// voxel that has free space behind it. A buried voxel pushes the shortest
/// way out, or up when none is near.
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
        // Buried: out by the shortest way, so a chunk pushed into a wall
        // comes back out of it instead of climbing up inside.
        for k in 2..=BURIED {
            if let Some((d, depth)) = faces.iter().find(|(d, _)| !solid(v + *d * k)) {
                return (d.as_dvec3(), *depth);
            }
        }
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
