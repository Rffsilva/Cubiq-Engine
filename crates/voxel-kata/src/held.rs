//! Things held in a hand: a sword, a staff, a torch. How they sit in the
//! fist, and the turn of forearm, wrist and elbow that points them somewhere.

use glam::{DQuat, DVec3};

use crate::body::{Body, log, stem};
use crate::lang::arc;
use crate::motion::{Motion, Placed, place};
use crate::play::{LET_GO, bend, limb};

/// One thing, and the hand that carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub name: String,
    pub hand: usize,
    /// Where the fist closes on it and which way it points, in the hand's
    /// own turn.
    pub grasp: Grasp,
    /// Metres from the fist to the tip, and to the other end.
    pub length: f64,
    pub butt: f64,
    /// It cuts: the edge has to lead.
    pub blade: bool,
    /// Other hands that hold it too.
    pub also: Vec<Also>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grasp {
    /// The middle of the fist from the wrist.
    pub palm: DVec3,
    /// The way the thing points out of the fist, and its edge.
    pub along: DVec3,
    pub edge: DVec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Also {
    pub hand: usize,
    /// Metres from the first hand towards the tip (- towards the other end).
    pub at: f64,
    pub grasp: Grasp,
    /// Seconds; none: the whole movement.
    pub span: Option<(f64, f64)>,
}

/// Degrees between the straight fingers and a thing held as people hold
/// tools: it lies across the palm a little forward.
pub const ANGLE: f64 = 75.0;

/// The most a wrist turns: towards the thumb and the little finger, to the
/// palm and the back, and how far a forearm rolls each way.
pub const WRIST: [(f64, f64); 2] = [(-45.0, 32.0), (-78.0, 78.0)];
pub const ROLL: f64 = 95.0;

impl Grasp {
    /// A fist on a body `height` metres tall. At rest the palm faces the
    /// thigh, so the thing leaves it on the thumb's side, forward.
    pub fn new(height: f64, angle: f64, reverse: bool) -> Self {
        let (s, c) = angle.to_radians().sin_cos();
        let k = if reverse { -1.0 } else { 1.0 };
        Self {
            palm: DVec3::new(0.0, -0.045 * height, 0.0),
            along: DVec3::new(s, -c, 0.0) * k,
            edge: DVec3::new(-c, -s, 0.0),
        }
    }

    pub fn mirrored(self) -> Self {
        let flip = |v: DVec3| DVec3::new(v.x, v.y, -v.z);
        Self {
            palm: flip(self.palm),
            along: flip(self.along),
            edge: flip(self.edge),
        }
    }
}

impl Held {
    pub fn fist(&self, p: &Placed) -> DVec3 {
        p.at[self.hand] + p.rot[self.hand] * self.grasp.palm
    }
    pub fn way(&self, p: &Placed) -> DVec3 {
        p.rot[self.hand] * self.grasp.along
    }
    pub fn edge(&self, p: &Placed) -> DVec3 {
        p.rot[self.hand] * self.grasp.edge
    }
    pub fn tip(&self, p: &Placed) -> DVec3 {
        self.fist(p) + self.way(p) * self.length
    }
    pub fn end(&self, p: &Placed) -> DVec3 {
        self.fist(p) - self.way(p) * self.butt
    }
}

/// Does this bone roll the hand (a forearm)?
pub fn rolls(body: &Body, i: usize) -> bool {
    stem(&body.bones[i].name) == "elbow"
}

/// A forearm's turn without its roll, and the roll about its own length
/// (radians about +y).
pub fn unroll(q: DQuat) -> (DQuat, f64) {
    let l = q.y.hypot(q.w);
    if l < 1e-9 {
        return (q, 0.0);
    }
    let a = 2.0 * q.y.atan2(q.w);
    let a = (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    ((q * DQuat::from_rotation_y(-a)).normalize(), a)
}

/// What to point, and how.
pub struct Aim<'a> {
    pub hand: usize,
    pub grasp: &'a Grasp,
    /// World directions.
    pub way: DVec3,
    pub edge: Option<DVec3>,
    /// Bring the fist here; else the wrist stays where it is.
    pub fist: Option<DVec3>,
    /// The elbow may swing round the line from shoulder to wrist.
    pub swivel: bool,
}

/// How the last frame did it, so the next one goes on from there.
#[derive(Clone, Copy, Debug)]
pub struct Before {
    pub(crate) turn: DQuat,
    swivel: f64,
}

impl Before {
    pub fn new(turn: DQuat) -> Self {
        Self { turn, swivel: 0.0 }
    }
}

/// One way to do it: turns of the upper arm (world), the forearm without
/// its roll, the roll, the hand.
struct Try {
    up: DQuat,
    mid: DQuat,
    roll: f64,
    hand: DQuat,
    world: DQuat,
    cost: f64,
}

/// Turn hand and forearm (and swing the elbow) so the thing points along
/// `way`, in the way that is easiest on the joints. Returns the forearm's
/// roll in radians.
pub fn wield(body: &Body, root: DVec3, turns: &mut [DQuat], aim: &Aim, before: Option<Before>) -> (f64, Before) {
    let g = aim.grasp;
    let way = aim.way.normalize_or(DVec3::X);
    let end = aim.hand;
    let p = place(body, root, turns);
    let base = arc(g.along, way, g.along.any_orthonormal_vector());
    let about = |deg: f64| DQuat::from_axis_angle(way, deg.to_radians()) * base;
    let Some((up, mid)) = limb(body, end) else {
        // No elbow to help: the shortest turn of what it has.
        let parent = body.bones[end].parent.map_or(DQuat::IDENTITY, |i| p.rot[i]);
        let now = p.rot[end] * g.along;
        let r = arc(now, way, now.any_orthonormal_vector()) * p.rot[end];
        turns[end] = (parent.inverse() * r).normalize();
        return (0.0, Before { turn: r, swivel: 0.0 });
    };
    let (a, e) = (body.bones[mid].at, body.bones[end].at);
    let parent = body.bones[up].parent.map_or(DQuat::IDENTITY, |i| p.rot[i]);
    let shoulder = p.at[up];
    let plain = if rolls(body, mid) { unroll(turns[mid]).0 } else { turns[mid] };
    let long = a.length() + e.length();
    // An elbow stays out of the trunk.
    let tall = body.height();
    let trunk = body.index("neck").map(|n| (p.at[0], p.at[n] - p.at[0]));
    let inside = |elbow: DVec3| {
        trunk.map_or(0.0, |(foot, up)| {
            let u = ((elbow - foot).dot(up) / up.length_squared().max(1e-9)).clamp(0.0, 1.0);
            (0.1 - elbow.distance(foot + up * u) / tall).max(0.0)
        })
    };
    let attempt = |deg: f64, swivel: f64| -> Try {
        let world = about(deg);
        let (mut u, mut m, mut far) = (p.rot[up], plain, 0.0);
        let mut wrist = p.at[end];
        if let Some(f) = aim.fist {
            wrist = f - world * g.palm;
            far = ((wrist - shoulder).length() - long).max(0.0);
            (u, m) = bend(body, mid, a, e, shoulder, u, m, wrist);
        }
        if swivel != 0.0
            && let Some(axis) = (wrist - shoulder).try_normalize()
        {
            u = DQuat::from_axis_angle(axis, swivel.to_radians()) * u;
        }
        let rel = (u * m).inverse() * world;
        // The roll comes first, then what is left for the wrist.
        let roll = unroll(rel.inverse()).1;
        let roll = (-roll).clamp(-ROLL.to_radians(), ROLL.to_radians());
        let hand = DQuat::from_rotation_y(-roll) * rel;
        let w = log(hand) * 180.0 / std::f64::consts::PI;
        let sq = |x: f64| x * x;
        let mut cost = sq((w.z + 6.0) / 24.0)
            + sq(w.x / 50.0)
            + sq(w.y / 20.0)
            + sq(roll.to_degrees() / 65.0)
            + sq(swivel / 45.0)
            + sq(far / 0.005)
            + sq(inside(shoulder + u * a) / 0.02);
        if let Some(b) = before {
            cost += sq(world.angle_between(b.turn).to_degrees() / 25.0) + sq((swivel - b.swivel) / 15.0);
        }
        Try {
            up: u,
            mid: m,
            roll,
            hand,
            world,
            cost,
        }
    };
    let (mut deg, mut swivel) = (0.0, 0.0);
    let swivels: &[f64] = if aim.swivel {
        &[-60.0, -40.0, -20.0, 0.0, 20.0, 40.0, 60.0]
    } else {
        &[0.0]
    };
    let fixed = aim.edge.and_then(|edge| {
        let flat = |v: DVec3| (v - way * v.dot(way)).try_normalize();
        let (now, to) = (flat(base * g.edge)?, flat(edge)?);
        Some(now.cross(to).dot(way).atan2(now.dot(to)).to_degrees())
    });
    let degs: Vec<f64> = fixed.map_or_else(|| (0..24).map(|i| i as f64 * 15.0).collect(), |d| vec![d]);
    let mut best = f64::MAX;
    for &d in &degs {
        for &s in swivels {
            let c = attempt(d, s).cost;
            if c < best {
                (best, deg, swivel) = (c, d, s);
            }
        }
    }
    let mut step = 7.5;
    while step > 0.05 {
        let mut moved = false;
        for (d, s) in [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)] {
            if (d != 0.0 && fixed.is_some()) || (s != 0.0 && !aim.swivel) {
                continue;
            }
            let c = attempt(deg + d, swivel + s).cost;
            if c < best {
                (best, deg, swivel, moved) = (c, deg + d, swivel + s, true);
            }
        }
        if !moved {
            step /= 2.0;
        }
    }
    let t = attempt(deg, swivel);
    turns[up] = (parent.inverse() * t.up).normalize();
    turns[mid] = (t.mid * DQuat::from_rotation_y(t.roll)).normalize();
    turns[end] = t.hand.normalize();
    (t.roll, Before { turn: t.world, swivel })
}

/// The other hands go where they hold the thing.
pub fn other_hands(m: &mut Motion) {
    let n = m.body.bones.len();
    for h in m.body.held.clone() {
        for o in &h.also {
            let (a, b) = o.span.unwrap_or((f64::MIN, f64::MAX));
            let mut before = None;
            for f in 0..m.frames() {
                let t = f as f64 / m.fps;
                // Taking hold and letting go both take a moment.
                let near = if t < a { (a - t) / LET_GO } else { (t - b) / LET_GO };
                if near >= 1.0 {
                    before = None;
                    continue;
                }
                let w = 1.0 - near.max(0.0);
                let w = w * w * (3.0 - 2.0 * w);
                let p = m.placed(f);
                let root = m.root[f];
                let turns = &mut m.turns[f * n..(f + 1) * n];
                let free = turns.to_vec();
                let aim = Aim {
                    hand: o.hand,
                    grasp: &o.grasp,
                    way: h.way(&p),
                    edge: None,
                    fist: Some(h.fist(&p) + h.way(&p) * o.at),
                    swivel: true,
                };
                before = Some(wield(&m.body, root, turns, &aim, before).1);
                if w < 1.0 {
                    for (now, was) in turns.iter_mut().zip(free) {
                        *now = was.slerp(*now, w);
                    }
                }
            }
        }
    }
}
