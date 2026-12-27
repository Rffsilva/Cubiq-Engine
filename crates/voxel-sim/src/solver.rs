//! Moves bodies that are joined to each other, or that asked for it
//! ([`Body::exact`]), and what they touch.
//!
//! A tick is cut into small steps. In each, gravity and pushes change the
//! speeds, then every joint and every contact in turn corrects the speeds
//! of the two things it is between (both ways: a heavy thing shoves a
//! light one aside), then things move, and the corrections are made once
//! more without the part that only pushed overlapping things apart. Small
//! steps with one round each hold long chains and heavy loads better than
//! big steps with many rounds. All in `+ - * /` and `sqrt` on f64, in a
//! fixed order: the same on every machine.

use glam::{DMat3, DQuat, DVec3, IVec3};

use crate::body::{Body, WATER_DENSITY, WATER_DRAG};
use crate::collide::VoxelWorld;
use crate::entity::EntityId;
use crate::exact;
use crate::joint::{Joint, JointKind, ROWS};
use crate::limp::limb_of;
use crate::vehicle::VehicleKind;

/// How bodies of a game move; a script can change it
/// (`game.set_physics`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// Pull on bodies, m/s².
    pub gravity: f64,
    /// Small steps in a tick.
    pub steps: u32,
    /// Fastest a body of the solver may move, m/s.
    pub max_speed: f64,
    /// What a character weighs on what it stands on, kg.
    pub person: f64,
    /// How hard a player pushes what they walk against, newtons.
    pub push: f64,
}

impl Default for Physics {
    fn default() -> Self {
        Self {
            gravity: crate::body::BODY_GRAVITY,
            steps: 8,
            max_speed: 100.0,
            person: 75.0,
            push: 500.0,
        }
    }
}

/// How deep things rest in each other, metres: without it a resting thing
/// would touch and leave the floor in turns.
const SLOP: f64 = 0.003;
/// Fastest that overlapping things are pushed apart, m/s.
const PUSH_OUT: f64 = 3.0;
/// Slower hits do not bounce, m/s.
const BOUNCE_FROM: f64 = 1.0;
/// Times all joints are gone through in each half of a small step.
const ROUNDS: usize = 4;
/// To a joint a thing weighs at least this share of the heaviest thing it is
/// joined with: a chain of light links would stretch under a heavy ball.
const LIGHTEST: f64 = 1.0 / 30.0;
/// Friction of the world.
const GROUND: f64 = 0.7;

/// A place where a point of a body touches something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Touch {
    /// Which of the body's points.
    point: u16,
    /// The other body; none: the world.
    other: Option<EntityId>,
    /// Its number in this tick's group.
    k: usize,
    /// The surface: its normal, away from the other, and a point on it. In
    /// the other's axes from its middle, or the world's.
    n: DVec3,
    q: DVec3,
    /// Where the point was when the surface was looked at, and the voxel
    /// of the world it was in.
    at: DVec3,
    voxel: IVec3,
    /// How hard it pushed, and the friction.
    jn: f64,
    jt: DVec3,
    /// Speed towards the surface when it hit.
    hit: f64,
}

/// A body while the solver works on it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moving {
    /// The centre of mass, in the world and from the body's middle.
    pub c: DVec3,
    pub com: DVec3,
    pub rot: DQuat,
    pub vel: DVec3,
    pub ang: DVec3,
    /// 1 / mass; 0: nothing moves it.
    pub im: f64,
    own: DMat3,
    /// The inverse inertia in the world's axes.
    pub ii: DMat3,
    /// Share of a joint's push it gives way to: below 1 for things far
    /// lighter than what they hold ([`LIGHTEST`]).
    heft: f64,
}

impl Moving {
    fn of(b: &Body) -> Self {
        let still = b.fixed || b.sleeping;
        let mut m = Self {
            c: b.pos + b.rot * b.com,
            com: b.com,
            rot: b.rot,
            vel: if still { DVec3::ZERO } else { b.vel },
            ang: if still { DVec3::ZERO } else { b.ang },
            im: if still { 0.0 } else { b.inv_mass },
            own: if still { DMat3::ZERO } else { b.inv_turn },
            ii: DMat3::ZERO,
            heft: 1.0,
        };
        m.turned();
        m
    }

    fn world() -> Self {
        Self {
            c: DVec3::ZERO,
            com: DVec3::ZERO,
            rot: DQuat::IDENTITY,
            vel: DVec3::ZERO,
            ang: DVec3::ZERO,
            im: 0.0,
            own: DMat3::ZERO,
            ii: DMat3::ZERO,
            heft: 1.0,
        }
    }

    fn turned(&mut self) {
        if self.im > 0.0 {
            let r = DMat3::from_quat(self.rot);
            self.ii = r * self.own * r.transpose();
        }
    }

    /// A point of the body (from its middle, in its axes) in the world.
    pub fn at(&self, own: DVec3) -> DVec3 {
        self.c + self.rot * (own - self.com)
    }

    pub fn own(&self, p: DVec3) -> DVec3 {
        self.rot.inverse() * (p - self.c) + self.com
    }

    pub fn speed_at(&self, p: DVec3) -> DVec3 {
        self.vel + self.ang.cross(p - self.c)
    }

    pub fn push(&mut self, j: DVec3, p: DVec3) {
        self.vel += j * self.im;
        self.ang += self.ii * (p - self.c).cross(j);
    }

    /// How easily a push along `n` at `p` moves that point, 1/kg.
    pub fn gives(&self, p: DVec3, n: DVec3) -> f64 {
        if self.im == 0.0 {
            return 0.0;
        }
        let r = (p - self.c).cross(n);
        self.im + r.dot(self.ii * r)
    }

    fn go(&mut self, h: f64) {
        if self.im == 0.0 {
            return;
        }
        self.c += self.vel * h;
        let a = self.ang * h * 0.5;
        let d = DQuat::from_xyzw(a.x, a.y, a.z, 0.0) * self.rot;
        self.rot = DQuat::from_xyzw(self.rot.x + d.x, self.rot.y + d.y, self.rot.z + d.z, self.rot.w + d.w).normalize();
        self.turned();
    }
}

/// How firmly an error is corrected: like a spring of `hz` swings a second
/// with damping `zeta`, which never overshoots whatever the masses.
#[derive(Clone, Copy, Debug)]
struct Soft {
    bias: f64,
    mass: f64,
    impulse: f64,
}

impl Soft {
    fn new(hz: f64, zeta: f64, h: f64) -> Self {
        let w = std::f64::consts::TAU * hz;
        let a = 2.0 * zeta + h * w;
        let b = h * w * a;
        let c = 1.0 / (1.0 + b);
        Self {
            bias: w / a,
            mass: b * c,
            impulse: c,
        }
    }

    const RIGID: Soft = Soft {
        bias: 0.0,
        mass: 1.0,
        impulse: 0.0,
    };
}

/// One way in which a joint holds.
#[derive(Clone, Copy, Debug)]
struct Row {
    /// Along the line it pushes; zero for one that only turns.
    n: DVec3,
    /// What it turns `a` and `b` by.
    ra: DVec3,
    rb: DVec3,
    /// How far out it is.
    error: f64,
    /// The speed it wants.
    speed: f64,
    lo: f64,
    hi: f64,
    soft: Soft,
    /// Only from one side: it may still close `error` this step.
    one_way: bool,
    /// It gives on purpose: a spring.
    springy: bool,
}

/// Two of the list at once.
pub(crate) fn two<T>(v: &mut [T], a: usize, b: usize) -> (&mut T, &mut T) {
    if a < b {
        let (x, y) = v.split_at_mut(b);
        (&mut x[a], &mut y[0])
    } else {
        let (x, y) = v.split_at_mut(a);
        (&mut y[0], &mut x[b])
    }
}

/// The surface near a point `p` (in voxels) inside solid voxel `v`: the way
/// out and a point on the surface.
pub(crate) fn surface(mut solid: impl FnMut(IVec3) -> bool, v: IVec3, p: DVec3, motion: DVec3) -> (DVec3, DVec3) {
    let faces = [IVec3::Y, IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
    let open = faces.map(|d| !solid(v + d));
    let count = open.iter().filter(|o| **o).count();
    let f = p - v.as_dvec3();
    let onto = |d: IVec3| {
        let n = d.as_dvec3();
        let depth = n.dot(DVec3::splat(0.5) - f) + 0.5;
        (n, p + n * depth)
    };
    if count == 1 {
        return onto(faces[open.iter().position(|o| *o).unwrap_or(0)]);
    }
    // An edge, a step of a slope: out towards the most air.
    let mut sum = DVec3::ZERO;
    for z in -2..=2 {
        for y in -2..=2 {
            for x in -2..=2 {
                let d = IVec3::new(x, y, z);
                if d != IVec3::ZERO && !solid(v + d) {
                    sum += d.as_dvec3();
                }
            }
        }
    }
    if sum.length() > 4.0 {
        let n = sum / sum.length();
        for k in 1..=64 {
            let q = p + n * (k as f64 * 0.125);
            if !solid(q.floor().as_ivec3()) {
                return (n, q);
            }
        }
    }
    if count > 0 {
        // A thin wall: back out through the face it came in by.
        let mut best = (-f64::INFINITY, IVec3::Y);
        for (d, _) in faces.iter().zip(open).filter(|x| x.1) {
            let facing = -motion.dot(d.as_dvec3());
            if facing > best.0 + 1e-9 {
                best = (facing, *d);
            }
        }
        return onto(best.1);
    }
    // Buried: back the way it came, or up.
    let n = (-motion).try_normalize().unwrap_or(DVec3::Y);
    for n in [n, DVec3::Y] {
        for k in 1..=48 {
            let q = p + n * (k as f64 * 0.25);
            if !solid(q.floor().as_ivec3()) {
                return (n, q);
            }
        }
    }
    (DVec3::Y, p + DVec3::Y)
}

/// What the solver works on in a tick.
pub(crate) struct Group<'a> {
    pub bodies: Vec<&'a mut Body>,
    pub ids: Vec<EntityId>,
    /// Joints with the numbers of their bodies; `bodies.len()` is the world.
    pub joints: Vec<(usize, usize, &'a mut Joint)>,
    /// Pairs that pass through each other.
    pub apart: Vec<(usize, usize)>,
}

/// One tick for a group. Returns how hard each body hit something, m/s.
pub(crate) fn tick(g: &mut Group, w: &mut dyn VoxelWorld, set: &Physics, dt: f64, now: u64) -> Vec<f64> {
    let n = g.bodies.len();
    let vs = w.voxel_size();
    let mut m: Vec<Moving> = g.bodies.iter().map(|b| Moving::of(b)).collect();
    m.push(Moving::world());
    let start: Vec<(DVec3, DQuat)> = m.iter().map(|m| (m.c, m.rot)).collect();
    let before: Vec<DVec3> = m.iter().map(|m| m.vel).collect();
    // Fast things take more steps, so that they do not jump through walls.
    let fastest = m.iter().map(|m| m.vel.length()).fold(0.0, f64::max).min(set.max_speed);
    let steps = set.steps.max((fastest * dt / vs * 0.75).ceil() as u32).min(set.steps.max(32));
    let h = dt / steps as f64;

    let mut touches: Vec<Vec<Touch>> = g.bodies.iter_mut().map(|b| std::mem::take(&mut b.touches)).collect();
    // The other body of each touch by its number.
    let index = |id: Option<EntityId>| id.map_or(Some(n), |id| g.ids.iter().position(|x| *x == id));
    for t in &mut touches {
        t.retain_mut(|t| match index(t.other) {
            Some(k) => {
                t.k = k;
                k < n || w.solid(t.voxel)
            }
            None => false,
        });
    }
    let weight = |b: &Body| set.gravity * b.gravity;
    // What pushes each body all tick: gravity, water, a game's pushes.
    let mut near_world = vec![false; n];
    let mut lift: Vec<Vec<DVec3>> = vec![Vec::new(); n];
    for (i, b) in g.bodies.iter_mut().enumerate() {
        if m[i].im == 0.0 {
            continue;
        }
        let reach = DVec3::splat(b.radius + m[i].vel.length() * dt + 0.1);
        let (lo, hi) = (((b.pos - reach) / vs).floor().as_ivec3(), ((b.pos + reach) / vs).ceil().as_ivec3());
        near_world[i] = w.any_solid(lo, hi);
        lift[i] = b
            .points
            .iter()
            .copied()
            .filter(|p| w.liquid((m[i].at(*p) / vs).floor().as_ivec3()))
            .collect();
        b.wet = lift[i].len() as f64 / b.points.len().max(1) as f64;
        b.pushes.retain(|p| p.until.is_none_or(|u| now <= u));
    }
    // Who can meet whom.
    let mut pairs = Vec::new();
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (&g.bodies[i], &g.bodies[j]);
            if m[i].im + m[j].im == 0.0 || g.apart.contains(&(i, j)) {
                continue;
            }
            if a.kin != 0 && a.kin == b.kin && (a.young > 0 || b.young > 0) {
                continue;
            }
            let travel = (m[i].vel - m[j].vel).length() * dt + 0.05;
            if a.pos.distance(b.pos) < a.radius + b.radius + travel {
                pairs.push((i, j));
                pairs.push((j, i));
            }
        }
    }
    // Weight a motor may have to lift.
    let total: f64 = m.iter().filter(|m| m.im > 0.0).map(|m| 1.0 / m.im).sum();
    for (a, _, j) in &mut g.joints {
        wind(j, dt);
        j.pull = 0.0;
        let _ = a;
    }
    // The heaviest thing hanging together with each.
    let mut heaviest: Vec<f64> = m.iter().map(|m| if m.im > 0.0 { 1.0 / m.im } else { 0.0 }).collect();
    loop {
        let mut more = false;
        for (a, b, _) in g.joints.iter().filter(|j| j.1 < n) {
            let top = heaviest[*a].max(heaviest[*b]);
            for i in [*a, *b] {
                if m[i].im > 0.0 && heaviest[i] < top {
                    (heaviest[i], more) = (top, true);
                }
            }
        }
        if !more {
            break;
        }
    }
    for (m, top) in m.iter_mut().zip(heaviest) {
        if m.im > 0.0 {
            m.heft = (1.0 / (m.im * top * LIGHTEST)).min(1.0);
        }
    }
    let contact = Soft::new((0.25 / h).min(30.0), 10.0, h);
    let mut rows: Vec<[Option<Row>; ROWS]> = vec![[None; ROWS]; g.joints.len()];
    let mut taken: Vec<Vec<bool>> = g.bodies.iter().map(|b| vec![false; b.points.len()]).collect();

    let mut vehicles: Vec<_> = g.bodies.iter_mut().map(|b| b.vehicle.take()).collect();
    // What a wheel may stand on, besides the world.
    let floors: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            if vehicles[i].is_none() {
                return Vec::new();
            }
            pairs.iter().filter(|p| p.0 == i).map(|p| p.1).collect()
        })
        .collect();

    for _ in 0..steps {
        // Speeds.
        for (i, b) in g.bodies.iter().enumerate() {
            if m[i].im == 0.0 {
                continue;
            }
            let pull = weight(b);
            m[i].vel.y -= pull * h;
            if !lift[i].is_empty() {
                let each = pull / m[i].im * (WATER_DENSITY / b.density.max(1.0)) / b.points.len() as f64 * h;
                let k = m[i];
                for p in &lift[i] {
                    m[i].push(DVec3::Y * each, k.at(*p));
                }
                // A boat's hull is made for the water.
                if !vehicles[i].as_ref().is_some_and(|v| v.spec.kind == VehicleKind::Boat) {
                    let keep = 1.0 - (WATER_DRAG * b.wet * h).min(1.0);
                    m[i].vel *= keep;
                    m[i].ang *= keep;
                }
            }
            for p in &b.pushes {
                let (f, t) = if p.own {
                    (m[i].rot * p.force, m[i].rot * p.torque)
                } else {
                    (p.force, p.torque)
                };
                let at = p.at.map_or(m[i].c, |a| m[i].at(a));
                m[i].push(f * h, at);
                let spin = m[i].ii * t * h;
                m[i].ang += spin;
            }
            m[i].ang *= 1.0 - (0.25 + b.drag) * h;
            m[i].vel *= 1.0 - b.drag * h;
            let speed = m[i].vel.length();
            if speed > set.max_speed {
                m[i].vel *= set.max_speed / speed;
            }
            let spin = m[i].ang.length();
            if spin > 60.0 {
                m[i].ang *= 60.0 / spin;
            }
        }
        for (i, v) in vehicles.iter_mut().enumerate() {
            if let Some(v) = v
                && m[i].im > 0.0
            {
                v.step(w, &mut m, &g.bodies, &floors[i], (i, weight(g.bodies[i])), h);
            }
        }
        // Where things touch now.
        for i in 0..n {
            taken[i].fill(false);
            let b = &*g.bodies[i];
            let list = &mut touches[i];
            list.retain_mut(|t| {
                let k = t.k;
                let p = m[i].at(b.points[t.point as usize]);
                let (nw, q) = plane(t, k, n, &m);
                let s = (p - q).dot(nw);
                if s > 0.02 {
                    return false;
                }
                let moved = p - if k == n { t.at } else { m[k].at(t.at) };
                if moved.length_squared() > (vs * 0.75).powi(2) {
                    // Slid on to another place: look at the surface again.
                    let inside = p - nw * (s + SLOP * 2.0).max(0.0);
                    let motion = m[i].speed_at(p) - m[k].speed_at(p);
                    let Some(mut new) = touch(w, &g.bodies, &m, n, k, inside, motion, vs) else {
                        return false;
                    };
                    if new.n.dot(t.n) > 0.9 {
                        (new.jn, new.jt) = (t.jn, t.jt);
                    } else {
                        new.hit = (-motion.dot(plane(&new, k, n, &m).0)).max(0.0);
                    }
                    (new.point, new.other) = (t.point, t.other);
                    *t = new;
                }
                taken[i][t.point as usize] = true;
                true
            });
            if m[i].im > 0.0 && near_world[i] {
                for (x, own) in b.points.iter().enumerate() {
                    if taken[i][x] {
                        continue;
                    }
                    let p = m[i].at(*own);
                    if w.solid((p / vs).floor().as_ivec3()) {
                        let motion = m[i].speed_at(p);
                        if let Some(mut t) = touch(w, &g.bodies, &m, n, n, p, motion, vs) {
                            t.point = x as u16;
                            t.hit = (-motion.dot(t.n)).max(0.0);
                            taken[i][x] = true;
                            list.push(t);
                        }
                    }
                }
            }
        }
        for &(i, k) in &pairs {
            let (b, o) = (&*g.bodies[i], &*g.bodies[k]);
            let middle = m[k].at(DVec3::ZERO);
            let reach = (o.radius + o.voxel_size).powi(2);
            if m[i].at(DVec3::ZERO).distance_squared(middle) > (b.radius + o.radius + 0.1).powi(2) {
                continue;
            }
            for (x, own) in b.points.iter().enumerate() {
                if taken[i][x] {
                    continue;
                }
                let p = m[i].at(*own);
                if p.distance_squared(middle) > reach {
                    continue;
                }
                let motion = m[i].speed_at(p) - m[k].speed_at(p);
                if let Some(mut t) = touch(w, &g.bodies, &m, n, k, p, motion, vs) {
                    t.point = x as u16;
                    t.other = Some(g.ids[k]);
                    t.hit = (-motion.dot(plane(&t, k, n, &m).0)).max(0.0);
                    taken[i][x] = true;
                    touches[i].push(t);
                }
            }
        }
        // Start from what held last step.
        for ((a, b, j), rows) in g.joints.iter_mut().zip(&mut rows) {
            *rows = joint_rows(j, &m[*a], &m[*b], h, total * set.gravity);
            for (r, held) in rows.iter().zip(&mut j.held) {
                match r {
                    Some(r) => give(&mut m, *a, *b, r, *held),
                    None => *held = 0.0,
                }
            }
        }
        for i in 0..n {
            for t in &touches[i] {
                let k = t.k;
                let p = m[i].at(g.bodies[i].points[t.point as usize]);
                let j = plane(t, k, n, &m).0 * t.jn + t.jt;
                let (a, b) = two(&mut m, i, k);
                a.push(j, p);
                b.push(-j, p);
            }
        }
        for bias in [true, false] {
            // Up and down the list in turns: a pull goes through a whole
            // chain at once either way.
            for round in 0..ROUNDS {
                for x in 0..g.joints.len() {
                    let x = if round % 2 == 0 { x } else { g.joints.len() - 1 - x };
                    let (a, b, j) = &mut g.joints[x];
                    for (r, held) in rows[x].iter().zip(&mut j.held) {
                        if let Some(r) = r {
                            solve_row(&mut m, *a, *b, r, held, h, bias);
                        }
                    }
                }
            }
            for i in 0..n {
                for t in &mut touches[i] {
                    let k = t.k;
                    let (nw, q) = plane(t, k, n, &m);
                    let p = m[i].at(g.bodies[i].points[t.point as usize]);
                    let s = (p - q).dot(nw);
                    let friction = if k == n {
                        g.bodies[i].friction * GROUND / crate::body::FRICTION
                    } else {
                        (g.bodies[i].friction * g.bodies[k].friction).sqrt()
                    };
                    let (a, b) = two(&mut m, i, k);
                    let easy = a.gives(p, nw) + b.gives(p, nw);
                    if easy <= 0.0 {
                        continue;
                    }
                    let vn = (a.speed_at(p) - b.speed_at(p)).dot(nw);
                    let (want, soft) = if s > 0.0 {
                        (s / h, Soft::RIGID)
                    } else if bias {
                        ((contact.bias * (s + SLOP).min(0.0)).max(-PUSH_OUT), contact)
                    } else {
                        (0.0, Soft::RIGID)
                    };
                    let j = (t.jn - (vn + want) / easy * soft.mass - t.jn * soft.impulse).max(0.0);
                    let push = nw * (j - t.jn);
                    t.jn = j;
                    a.push(push, p);
                    b.push(-push, p);
                    // Friction, up to a share of that.
                    let v = a.speed_at(p) - b.speed_at(p);
                    let v = v - nw * v.dot(nw);
                    let along = v.length();
                    let mut jt = t.jt - nw * t.jt.dot(nw);
                    if along > 1e-9 {
                        let d = v / along;
                        jt -= d * (along / (a.gives(p, d) + b.gives(p, d)));
                    }
                    let l = jt.length();
                    if l > friction * t.jn {
                        jt *= friction * t.jn / l;
                    }
                    let push = jt - t.jt;
                    t.jt = jt;
                    a.push(push, p);
                    b.push(-push, p);
                }
            }
            if bias {
                for x in &mut m[..n] {
                    x.go(h);
                }
            }
        }
        for ((_, _, j), rows) in g.joints.iter_mut().zip(&rows) {
            let pull: DVec3 = rows.iter().zip(&j.held).filter_map(|(r, h)| Some(r.as_ref()?.n * *h)).sum();
            j.pull += pull.length() / dt;
        }
    }
    for (b, v) in g.bodies.iter_mut().zip(vehicles) {
        b.vehicle = v;
    }
    // Hard hits bounce.
    let mut hits = vec![0.0f64; n];
    for i in 0..n {
        for t in &mut touches[i] {
            if t.hit <= 0.0 {
                continue;
            }
            let k = t.k;
            if t.jn > 0.0 {
                // A van does not feel the cone it knocks over: a body much
                // heavier than what it hits takes a small part of the blow.
                let easy = |i: usize| g.bodies.get(i).filter(|b| !b.fixed).map_or(0.0, |b| b.inv_mass);
                let (a, b) = (easy(i), easy(k));
                let felt = |own: f64, other: f64| t.hit * (2.0 * own / (own + other).max(1e-12)).min(1.0);
                hits[i] = hits[i].max(felt(a, b));
                if k < n {
                    hits[k] = hits[k].max(felt(b, a));
                }
                let bounce = if k == n {
                    g.bodies[i].bounce
                } else {
                    g.bodies[i].bounce.max(g.bodies[k].bounce)
                };
                if t.hit > BOUNCE_FROM && bounce > 0.0 {
                    let nw = plane(t, k, n, &m).0;
                    let p = m[i].at(g.bodies[i].points[t.point as usize]);
                    let (a, b) = two(&mut m, i, k);
                    let vn = (a.speed_at(p) - b.speed_at(p)).dot(nw);
                    let easy = a.gives(p, nw) + b.gives(p, nw);
                    let j = ((bounce * t.hit - vn) / easy).max(0.0);
                    a.push(nw * j, p);
                    b.push(-nw * j, p);
                }
            }
            t.hit = 0.0;
        }
    }
    // What let go again within the tick shows in the speed.
    for i in 0..n {
        if !touches[i].is_empty() || hits[i] > 0.0 {
            hits[i] = hits[i].max(m[i].vel.distance(before[i]));
        }
    }
    // An arm that whips round is not a blow of its own: a limp figure is
    // hit no harder than it and what touches it were moving.
    for i in 0..n {
        let Some((figure, _)) = limb_of(g.ids[i]).filter(|_| hits[i] > 0.0) else {
            continue;
        };
        let (mut sum, mut mass) = (DVec3::ZERO, 0.0);
        for (k, id) in g.ids.iter().enumerate() {
            if m[k].im > 0.0 && limb_of(*id).is_some_and(|l| l.0 == figure) {
                sum += before[k] / m[k].im;
                mass += 1.0 / m[k].im;
            }
        }
        let own = sum.length() / mass.max(1e-9);
        let others = (0..n)
            .filter(|k| limb_of(g.ids[*k]).is_none_or(|l| l.0 != figure))
            .filter(|k| touches[i].iter().any(|t| t.k == *k) || touches[*k].iter().any(|t| t.k == i))
            .map(|k| before[k].length())
            .fold(0.0, f64::max);
        hits[i] = hits[i].min((own + others) * 1.5 + 1.0);
    }
    for (a, b, j) in &mut g.joints {
        read(j, &m[*a], &m[*b], dt);
        j.broke = j.spec.strength.is_some_and(|s| j.pull > s);
    }
    for (i, (b, t)) in g.bodies.iter_mut().zip(touches).enumerate() {
        b.touches = t;
        if m[i].im == 0.0 {
            continue;
        }
        (b.vel, b.ang, b.rot) = (m[i].vel, m[i].ang, m[i].rot);
        b.pos = m[i].at(DVec3::ZERO);
        b.young = b.young.saturating_sub(1);
        let moved = (m[i].c - start[i].0).length() / dt;
        // By the change of the turn itself: 2 sin(angle / 2).
        let q = start[i].1.inverse() * m[i].rot;
        let turned = 2.0 * DVec3::new(q.x, q.y, q.z).length() / dt * b.radius;
        let still = moved < crate::body::SLEEP_SPEED && turned < crate::body::SLEEP_SPEED;
        b.still = if still { b.still + 1 } else { 0 };
    }
    hits
}

/// The surface of a touch in the world now.
fn plane(t: &Touch, k: usize, n: usize, m: &[Moving]) -> (DVec3, DVec3) {
    if k == n { (t.n, t.q) } else { (m[k].rot * t.n, m[k].at(t.q)) }
}

/// The touch of a point at `p` with body `k` or the world (`n`).
#[allow(clippy::too_many_arguments)]
fn touch(
    w: &mut dyn VoxelWorld,
    bodies: &[&mut Body],
    m: &[Moving],
    n: usize,
    k: usize,
    p: DVec3,
    motion: DVec3,
    vs: f64,
) -> Option<Touch> {
    let (nn, q, at, voxel) = if k == n {
        let v = (p / vs).floor().as_ivec3();
        if !w.solid(v) {
            return None;
        }
        let (nn, q) = surface(|x| w.solid(x), v, p / vs, motion);
        (nn, q * vs, p, v)
    } else {
        let o = &*bodies[k];
        let half = o.size.as_dvec3() * 0.5;
        let own = m[k].own(p);
        let l = own / o.voxel_size + half;
        let v = l.floor().as_ivec3();
        if !o.local_solid(v) {
            return None;
        }
        let (nn, q) = surface(|x| o.local_solid(x), v, l, m[k].rot.inverse() * motion);
        (nn, (q - half) * o.voxel_size, own, v)
    };
    Some(Touch {
        point: 0,
        other: None,
        k,
        n: nn,
        q,
        at,
        voxel,
        jn: 0.0,
        jt: DVec3::ZERO,
        hit: 0.0,
    })
}

fn give(m: &mut [Moving], a: usize, b: usize, r: &Row, j: f64) {
    let (a, b) = two(m, a, b);
    let (ja, jb) = (j * a.heft, j * b.heft);
    a.vel -= r.n * (ja * a.im);
    a.ang -= a.ii * r.ra * ja;
    b.vel += r.n * (jb * b.im);
    b.ang += b.ii * r.rb * jb;
}

fn solve_row(m: &mut [Moving], a: usize, b: usize, r: &Row, held: &mut f64, h: f64, bias: bool) {
    let (x, y) = (&m[a], &m[b]);
    // What was only pushed apart is put right after the move, not a spring.
    if r.springy && !bias {
        return;
    }
    let line = r.n.length_squared();
    let easy = (line * x.im + r.ra.dot(x.ii * r.ra)) * x.heft + (line * y.im + r.rb.dot(y.ii * r.rb)) * y.heft;
    if easy <= 1e-30 {
        return;
    }
    let speed = r.n.dot(y.vel - x.vel) + r.rb.dot(y.ang) - r.ra.dot(x.ang) - r.speed;
    let (want, soft) = if r.one_way && r.error > 0.0 {
        (r.error / h, Soft::RIGID)
    } else if bias {
        (r.soft.bias * r.error, r.soft)
    } else {
        (0.0, Soft::RIGID)
    };
    let j = (*held - (speed + want) / easy * soft.mass - *held * soft.impulse).clamp(r.lo, r.hi);
    let d = j - *held;
    *held = j;
    give(m, a, b, r, d);
}

/// The place and the turn of a joint on a body.
fn frame(m: &Moving, on: &(DVec3, DQuat)) -> (DVec3, DQuat) {
    (m.at(on.0), m.rot * on.1)
}

/// How far `b` has twisted about the joint's axis against `a`, radians.
fn twist(qa: DQuat, qb: DQuat) -> f64 {
    let q = qa.inverse() * qb;
    let a = 2.0 * exact::atan2(q.x, q.w);
    if a > std::f64::consts::PI {
        a - std::f64::consts::TAU
    } else if a < -std::f64::consts::PI {
        a + std::f64::consts::TAU
    } else {
        a
    }
}

/// The angle or place of a joint after a move, and its speed.
fn read(j: &mut Joint, a: &Moving, b: &Moving, dt: f64) {
    let ((pa, qa), (pb, qb)) = (frame(a, &j.on_a), frame(b, &j.on_b));
    let was = j.now;
    j.now = match j.spec.kind {
        // `a` is the thing that turns: a door against the wall.
        JointKind::Hinge => {
            let angle = -twist(qa, qb).to_degrees();
            // Whole turns count on.
            angle + ((was - angle) / 360.0).round() * 360.0
        }
        JointKind::Slider => (pa - pb).dot(qb * DVec3::X),
        JointKind::Rope | JointKind::Spring => (pb - pa).length(),
        JointKind::Ball => {
            let c = (qa * DVec3::X).dot(qb * DVec3::X);
            let s = (qa * DVec3::X).cross(qb * DVec3::X).length();
            exact::atan2(s, c).to_degrees()
        }
        JointKind::Fixed => 0.0,
    };
    j.speed = if dt > 0.0 { (j.now - was) / dt } else { 0.0 };
}

/// A winch winds its rope in or out.
fn wind(j: &mut Joint, dt: f64) {
    let (JointKind::Rope, Some(motor)) = (j.spec.kind, j.spec.motor) else {
        return;
    };
    let step = match motor.to {
        Some(to) => {
            let most = if motor.speed == 0.0 { 1.0 } else { motor.speed.abs() } * dt;
            (to - j.length).clamp(-most, most)
        }
        None => motor.speed * dt,
    };
    // Too heavy for it.
    if step < 0.0 && motor.force.is_some_and(|f| j.pull > f) {
        return;
    }
    // A slack rope is wound in from where its ends are.
    if step < 0.0 {
        j.length = j.length.min(j.now + 0.05);
    }
    j.length = (j.length + step).max(0.0);
}

/// The rows of a joint as its bodies stand now. `load`: the weight of all
/// that moves, newtons.
fn joint_rows(j: &mut Joint, a: &Moving, b: &Moving, h: f64, load: f64) -> [Option<Row>; ROWS] {
    use JointKind::*;
    let mut out = [None; ROWS];
    let ((pa, qa), (pb, qb)) = (frame(a, &j.on_a), frame(b, &j.on_b));
    let firm = Soft::new((0.25 / h).min(60.0), 5.0, h);
    let row = |n: DVec3, ra: DVec3, rb: DVec3, error: f64| Row {
        n,
        ra,
        rb,
        error,
        speed: 0.0,
        lo: f64::NEG_INFINITY,
        hi: f64::INFINITY,
        soft: firm,
        one_way: false,
        springy: false,
    };
    let turn = |n: DVec3, error: f64| row(DVec3::ZERO, n, n, error);
    // Pushes at a point: `b` one way, `a` the other.
    let push = |n: DVec3, at_a: DVec3, at_b: DVec3, error: f64| row(n, (at_a - a.c).cross(n), (at_b - b.c).cross(n), error);
    let (xa, xb) = (qa * DVec3::X, qb * DVec3::X);
    let kind = j.spec.kind;
    // The world's (or b's) axis leads; `a` turns about it.
    let limit = |r: Row, room: f64| Row {
        error: room,
        lo: 0.0,
        one_way: true,
        ..r
    };
    let flip = |r: Row| Row {
        n: -r.n,
        ra: -r.ra,
        rb: -r.rb,
        ..r
    };
    let drive = |r: Row, now: f64, unit: f64, usual: f64| -> Option<Row> {
        // `r` measures b against a; the joint counts a against b.
        let r = flip(r);
        match &j.spec.motor {
            Some(motor) => {
                let most = motor.force.unwrap_or(usual) * h;
                let speed = match motor.to {
                    Some(to) => {
                        let top = if motor.speed == 0.0 {
                            90.0 / 57.3 / unit
                        } else {
                            motor.speed.abs()
                        };
                        ((to - now) * 12.0).clamp(-top, top)
                    }
                    None => motor.speed,
                };
                Some(Row {
                    speed: speed * unit,
                    lo: -most,
                    hi: most,
                    soft: Soft::RIGID,
                    ..r
                })
            }
            None if j.spec.friction > 0.0 => Some(Row {
                lo: -j.spec.friction * h,
                hi: j.spec.friction * h,
                soft: Soft::RIGID,
                ..r
            }),
            None => None,
        }
    };
    match kind {
        Rope | Spring => {
            let d = pb - pa;
            let l = d.length();
            let n = if l > 1e-9 { d / l } else { DVec3::Y };
            let r = push(n, pa, pb, l - j.length);
            out[0] = Some(if kind == Rope {
                // Holds only when it is taut.
                limit(flip(r), j.length - l)
            } else {
                Row {
                    soft: Soft::new(j.spec.stiffness.unwrap_or(2.0), j.spec.damping.unwrap_or(0.2), h),
                    springy: true,
                    ..r
                }
            });
            return out;
        }
        Hinge => {
            let angle = {
                let t = -twist(qa, qb).to_degrees();
                t + ((j.now - t) / 360.0).round() * 360.0
            };
            let rad = std::f64::consts::PI / 180.0;
            let far = (pa - a.c).length().max((pb - b.c).length()) + 0.5;
            let r = turn(xb, 0.0);
            out[0] = drive(r, angle, rad, load * far * 4.0);
            if let Some([lo, hi]) = j.spec.limits {
                out[1] = Some(limit(flip(r), (angle - lo) * rad));
                out[2] = Some(limit(r, (hi - angle) * rad));
            }
            let (u, v) = exact::across(xb);
            let off = xa.cross(xb);
            out[3] = Some(turn(u, u.dot(off)));
            out[4] = Some(turn(v, v.dot(off)));
        }
        Slider => {
            let at = (pa - pb).dot(xb);
            let r = push(xb, pa, pa, 0.0);
            out[0] = drive(r, at, 1.0, load * 4.0);
            if let Some([lo, hi]) = j.spec.limits {
                out[1] = Some(limit(flip(r), at - lo));
                out[2] = Some(limit(r, hi - at));
            }
        }
        Ball => {
            if j.spec.friction > 0.0 {
                let most = j.spec.friction * h;
                for (k, n) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
                    out[k] = Some(Row {
                        lo: -most,
                        hi: most,
                        soft: Soft::RIGID,
                        ..turn(n, 0.0)
                    });
                }
            }
            if let Some(most) = j.spec.swing {
                let off = xa.cross(xb);
                let s = off.length();
                let angle = exact::atan2(s, xa.dot(xb));
                if s > 1e-9 {
                    // Turning b on about `off` swings it out further.
                    out[3] = Some(limit(flip(turn(off / s, 0.0)), most.to_radians() - angle));
                }
            }
            if let Some(most) = j.spec.twist {
                let t = twist(qa, qb);
                let most = most.to_radians();
                let r = turn(xb, 0.0);
                out[4] = Some(limit(r, t + most));
                out[5] = Some(limit(flip(r), most - t));
            }
        }
        Fixed => {}
    }
    if matches!(kind, Slider | Fixed) {
        let q = qb * qa.inverse();
        let s = if q.w < 0.0 { -2.0 } else { 2.0 };
        for (k, n) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
            out[3 + k] = Some(turn(n, s * n.dot(DVec3::new(q.x, q.y, q.z))));
        }
    }
    let d = pb - pa;
    if kind == Slider {
        let (u, v) = exact::across(xb);
        out[6] = Some(push(u, pa, pa, u.dot(d)));
        out[7] = Some(push(v, pa, pa, v.dot(d)));
    } else {
        for (k, n) in [DVec3::X, DVec3::Y, DVec3::Z].into_iter().enumerate() {
            out[6 + k] = Some(push(n, pa, pb, n.dot(d)));
        }
    }
    out
}
