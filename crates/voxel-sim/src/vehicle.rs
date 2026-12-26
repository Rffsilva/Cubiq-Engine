//! Vehicles: a body on wheels that spring, grip and steer, or a boat.
//!
//! A wheel is not a body of its own. In every small step of the solver
//! ([`crate::solver`]) each wheel feels for the ground under its whole
//! round, so it rolls over kerbs and voxel steps; a spring and a damper
//! hold the vehicle up on it, and the tyre pushes along and across as far
//! as it grips. All the rest is the body: it bumps into trees, is shoved,
//! leans in bends and tips over.

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::body::Body;
use crate::collide::VoxelWorld;
use crate::exact;
use crate::solver::{Moving, two};

/// Most wheels on one vehicle.
pub const MAX_WHEELS: usize = 16;
/// Where a wheel feels for the ground, as sine and cosine of the angle
/// from straight down.
const FEEL: [(f64, f64); 5] = [(0.0, 1.0), (0.42, 0.9075), (-0.42, 0.9075), (0.8, 0.6), (-0.8, 0.6)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VehicleKind {
    /// Drives on its wheels.
    #[default]
    Car,
    /// Swims; with wheels it drives too.
    Boat,
}

/// One wheel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WheelSpec {
    /// The middle of the wheel, metres from the foot of the vehicle in its
    /// own frame: x forward, y up, z to the right. Left out: the joint of
    /// its `part`.
    #[serde(default)]
    pub at: [f64; 3],
    /// Metres. Left out: as its `part` or `model` is big.
    #[serde(default)]
    pub radius: f64,
    /// Metres. Left out: as its `part` or `model`, else 0.6 of the radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// How far it turns with the steering: 1 fully, 0 not, -0.3 a little
    /// the other way. Left out: 1 for wheels ahead of the middle, else 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer: Option<f64>,
    /// The engine turns it. Left out: every wheel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<bool>,
    /// The part of the vehicle's rig that is this wheel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The model drawn as this wheel, on a vehicle without a rig. Its
    /// round side faces z.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// How a vehicle drives. Every number has a usual value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct VehicleSpec {
    pub kind: VehicleKind,
    /// Left out: the parts of its rig with "wheel" in their name.
    pub wheels: Vec<WheelSpec>,
    /// Speeding up from standing, m/s².
    pub accel: f64,
    /// Fastest forwards and backwards, m/s.
    pub top_speed: f64,
    pub reverse_speed: f64,
    /// Slowing down with the brakes on, m/s².
    pub brake: f64,
    /// Slowing down by itself when nobody drives, m/s².
    pub coast: f64,
    /// How much the tyres hold: 1 usual, 0.3 ice, 2 a racing car.
    pub grip: f64,
    /// Degrees the front wheels turn. At speed they turn less, as far as
    /// the tyres can follow.
    pub steer: f64,
    /// How much it leans and tips over in bends: 0 never by steering, 1 as
    /// much as a real one that is this high and narrow.
    pub roll: f64,
    /// The springs: swings a second (low is soft), and how soon they calm
    /// down (0 to 1).
    pub springs: f64,
    pub damping: f64,
    /// Metres the wheels go up and down from where they rest.
    pub travel: f64,
    /// Holds itself upright, 0 to 1: bicycles. Left out: 1 when all wheels
    /// are in one line, else 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balance: Option<f64>,
    /// Boats: degrees a second it turns at full rudder.
    pub turn: f64,
}

impl Default for VehicleSpec {
    fn default() -> Self {
        Self {
            kind: VehicleKind::Car,
            wheels: Vec::new(),
            accel: 7.0,
            top_speed: 18.0,
            reverse_speed: 6.0,
            brake: 14.0,
            coast: 1.2,
            grip: 1.0,
            steer: 35.0,
            roll: 0.35,
            springs: 1.7,
            damping: 0.45,
            travel: 0.2,
            balance: None,
            turn: 60.0,
        }
    }
}

impl VehicleSpec {
    pub fn check(&self) -> Result<(), String> {
        for (what, v, lo, hi) in [
            ("accel", self.accel, 0.0, 200.0),
            ("top_speed", self.top_speed, 0.1, 100.0),
            ("reverse_speed", self.reverse_speed, 0.0, 100.0),
            ("brake", self.brake, 0.0, 200.0),
            ("coast", self.coast, 0.0, 100.0),
            ("grip", self.grip, 0.0, 10.0),
            ("steer", self.steer, 0.0, 80.0),
            ("roll", self.roll, 0.0, 1.5),
            ("springs", self.springs, 0.5, 6.0),
            ("damping", self.damping, 0.0, 2.0),
            ("travel", self.travel, 0.01, 2.0),
            ("balance", self.balance.unwrap_or(0.0), 0.0, 1.0),
            ("turn", self.turn, 0.0, 720.0),
        ] {
            if !(lo..=hi).contains(&v) {
                return Err(format!("{what} must be a number from {lo} to {hi}"));
            }
        }
        if self.wheels.len() > MAX_WHEELS {
            return Err(format!("at most {MAX_WHEELS} wheels"));
        }
        for (i, w) in self.wheels.iter().enumerate() {
            let bad = |why: &str| Err(format!("wheels[{}]: {why}", i + 1));
            if w.at.iter().any(|c| !(c.is_finite() && c.abs() < 100.0)) {
                return bad("at must be three numbers of metres from the foot of the vehicle, {forward, up, right}");
            }
            if !(0.03..=10.0).contains(&w.radius) {
                return bad("radius must be a number of metres from 0.03 to 10");
            }
            if w.width.is_some_and(|w| !(0.01..=10.0).contains(&w)) {
                return bad("width must be a number of metres from 0.01 to 10");
            }
            if w.steer.is_some_and(|s| !(-1.0..=1.0).contains(&s)) {
                return bad("steer must be a number from -1 to 1");
            }
        }
        Ok(())
    }
}

/// What the driver does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Controls {
    /// 1 full speed ahead, -1 backwards (brakes first).
    pub throttle: f64,
    /// 1 right, -1 left.
    pub steer: f64,
    /// 0 to 1.
    pub brake: f64,
    /// Locks the wheels that do not steer: they slide.
    pub handbrake: bool,
}

impl Controls {
    pub fn check(&self) -> Result<(), String> {
        for (what, v, lo) in [
            ("throttle", self.throttle, -1.0),
            ("steer", self.steer, -1.0),
            ("brake", self.brake, 0.0),
        ] {
            if !(lo..=1.0).contains(&v) {
                return Err(format!("{what} must be a number from {lo} to 1"));
            }
        }
        Ok(())
    }
}

/// A wheel in a running game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    /// Its rest place from the middle of the body, in body axes.
    at: DVec3,
    /// Metres it is up from there now.
    pub up: f64,
    /// It stands on something.
    pub ground: bool,
    /// The tyre slides.
    pub slips: bool,
    /// Degrees it has rolled, and degrees a second.
    pub rolled: f64,
    pub spin: f64,
    /// The share of the weight it carries at rest.
    share: f64,
}

/// A vehicle in a running game.
#[derive(Clone, Debug, PartialEq)]
pub struct Vehicle {
    pub spec: VehicleSpec,
    /// None: nobody drives, and the brakes are on.
    pub controls: Option<Controls>,
    pub wheels: Vec<Wheel>,
    /// Degrees the front wheels are turned now, to the right.
    pub steered: f64,
    /// m/s forwards.
    pub speed: f64,
    balance: f64,
    /// Metres from the front to the back wheels.
    base: f64,
}

impl Vehicle {
    /// `foot`: the foot of the vehicle from the middle of its body, in body
    /// axes. Gives the body points on the rims, so that the wheels bump
    /// into things.
    pub fn new(spec: VehicleSpec, b: &mut Body, foot: DVec3) -> Result<Self, String> {
        spec.check()?;
        if spec.wheels.is_empty() && spec.kind == VehicleKind::Car {
            return Err("it needs wheels: wheels = {{at = {1.1, 0.36, 0.78}, radius = 0.36}, ...}, or a rig with parts named wheel".into());
        }
        let mut wheels: Vec<Wheel> = spec
            .wheels
            .iter()
            .map(|w| Wheel {
                at: foot + DVec3::from_array(w.at),
                ..Default::default()
            })
            .collect();
        // Shares of the weight that hold it level: a plane over the wheels.
        let n = wheels.len() as f64;
        if n > 0.0 {
            let c = b.com;
            let (mut sx, mut sz, mut xx, mut xz, mut zz) = (0.0, 0.0, 1e-6, 0.0, 1e-6);
            for w in &wheels {
                let (x, z) = (w.at.x - c.x, w.at.z - c.z);
                (sx, sz) = (sx + x, sz + z);
                (xx, xz, zz) = (xx + x * x, xz + x * z, zz + z * z);
            }
            let m = glam::DMat3::from_cols(DVec3::new(n, sx, sz), DVec3::new(sx, xx, xz), DVec3::new(sz, xz, zz));
            let k = m.inverse() * DVec3::X;
            for w in &mut wheels {
                let (x, z) = (w.at.x - c.x, w.at.z - c.z);
                w.share = (k.x + k.y * x + k.z * z).clamp(0.2 / n, 3.0 / n);
            }
            let sum: f64 = wheels.iter().map(|w| w.share).sum();
            wheels.iter_mut().for_each(|w| w.share /= sum);
        }
        let over = |f: fn(DVec3) -> f64| {
            let v = wheels.iter().map(|w| f(w.at));
            v.clone().fold(f64::MIN, f64::max) - v.fold(f64::MAX, f64::min)
        };
        let (base, track) = if wheels.is_empty() {
            (1.0, 1.0)
        } else {
            (over(|p| p.x), over(|p| p.z))
        };
        for (w, s) in wheels.iter().zip(&spec.wheels) {
            let half = s.width.unwrap_or(s.radius * 0.6) * 0.5;
            for p in [
                DVec3::new(s.radius, 0.0, 0.0),
                DVec3::new(-s.radius, 0.0, 0.0),
                DVec3::new(0.0, 0.0, half),
                DVec3::new(0.0, 0.0, -half),
                DVec3::new(0.0, s.radius, 0.0),
            ] {
                b.points.push(w.at + p);
            }
            b.radius = b.radius.max(w.at.length() + s.radius + spec.travel);
        }
        Ok(Self {
            balance: spec.balance.unwrap_or(if track < 0.3 && !wheels.is_empty() { 1.0 } else { 0.0 }),
            base: base.max(0.3),
            wheels,
            controls: None,
            steered: 0.0,
            speed: 0.0,
            spec,
        })
    }

    /// Drive by other numbers from now on; the wheels stay as they are.
    pub fn change(&mut self, spec: VehicleSpec) -> Result<(), String> {
        spec.check()?;
        self.balance = spec.balance.unwrap_or(self.balance);
        self.spec = VehicleSpec {
            wheels: std::mem::take(&mut self.spec.wheels),
            ..spec
        };
        Ok(())
    }

    /// Somebody drives, so it does not fall asleep.
    pub(crate) fn driven(&self) -> bool {
        self.controls.is_some_and(|c| c.throttle != 0.0) || self.speed.abs() > 0.3
    }

    fn steers(&self, i: usize) -> f64 {
        self.spec.wheels[i]
            .steer
            .unwrap_or(if self.wheels[i].at.x > self.middle() { 1.0 } else { 0.0 })
    }

    fn middle(&self) -> f64 {
        let v = self.wheels.iter().map(|w| w.at.x);
        (v.clone().fold(f64::MIN, f64::max) + v.fold(f64::MAX, f64::min)) * 0.5
    }

    /// Where wheel `i` is drawn, from the middle of the body in body axes,
    /// and the degrees it is turned to the right.
    pub fn wheel(&self, i: usize) -> (DVec3, f64) {
        let w = &self.wheels[i];
        (w.at + DVec3::Y * w.up, self.steered * self.steers(i))
    }

    /// One small step of the solver for the vehicle that is number `i`:
    /// what its wheels, its engine or its propeller do to the speeds.
    pub(crate) fn step(
        &mut self,
        w: &mut dyn VoxelWorld,
        m: &mut [Moving],
        bodies: &[&mut Body],
        near: &[usize],
        me: (usize, f64),
        h: f64,
    ) {
        let (i, pull) = me;
        let rot = m[i].rot;
        let (ahead, up) = (rot * DVec3::X, rot * DVec3::Y);
        let mass = 1.0 / m[i].im;
        self.speed = m[i].vel.dot(ahead);
        let c = self.controls.unwrap_or(Controls {
            brake: 1.0,
            ..Default::default()
        });
        // Steering: no further than the tyres can follow.
        let v2 = self.speed * self.speed;
        let most = if self.wheels.is_empty() {
            self.spec.steer
        } else {
            let follow = self.base * self.spec.grip * pull.abs().max(1.0) * 1.1 / v2.max(1e-6);
            exact::atan2(follow, 1.0).to_degrees().min(self.spec.steer)
        };
        let want = c.steer * most;
        let fast = 160.0 * h;
        self.steered += (want - self.steered).clamp(-fast, fast);
        // Against the way it goes, the throttle brakes.
        let against = c.throttle * self.speed < 0.0 && self.speed.abs() > 0.5;
        let brake = c.brake.max(if against { c.throttle.abs() } else { 0.0 });
        let throttle = if against || c.handbrake { 0.0 } else { c.throttle };
        let top = if throttle < 0.0 {
            self.spec.reverse_speed
        } else {
            self.spec.top_speed
        };
        let x = (self.speed.abs() / top.max(0.01)).min(1.0);
        // More pull from standing, none at top speed.
        let engine = throttle * self.spec.accel * (1.0 + 0.5 * (1.0 - x * 3.0).max(0.0)) * (1.0 - x * x * x * x);

        let drives: Vec<bool> = self.spec.wheels.iter().map(|w| w.drive.unwrap_or(true)).collect();
        let mut driving: f64 = 0.0;
        for (k, w) in self.wheels.iter().enumerate() {
            if drives[k] && w.ground {
                driving += w.share;
            }
        }
        let omega = std::f64::consts::TAU * self.spec.springs;
        let travel = self.spec.travel;
        let upright = up.y > 0.35;
        let mut standing = false;
        // All wheels go by the speeds as they were, so that it runs
        // straight whichever comes first.
        let was = m[i];
        for k in 0..self.wheels.len() {
            let turned = self.steered * self.steers(k);
            let locked = c.handbrake && self.steers(k) == 0.0;
            let r = self.spec.wheels[k].radius;
            let f = rot * (exact::turn(DVec3::Y, -turned.to_radians()) * DVec3::X);
            let side = f.cross(up);
            let wheel = self.wheels[k];
            let rest = m[i].at(wheel.at);
            let found = if upright {
                feel(w, m, bodies, near, (rest, f, up), r, travel)
            } else {
                None
            };
            let wheel = &mut self.wheels[k];
            let Some((at, on)) = found else {
                wheel.ground = false;
                wheel.slips = false;
                wheel.up += (-travel - wheel.up) * (12.0 * h).min(1.0);
                let want = throttle * self.spec.top_speed / r;
                wheel.spin += (want.to_degrees() - wheel.spin) * (3.0 * h).min(1.0);
                wheel.rolled += wheel.spin * h;
                continue;
            };
            standing = true;
            wheel.ground = true;
            // Steps of the ground reach the eye a little rounded.
            wheel.up += (at - wheel.up) * (40.0 * h).min(1.0);
            let p = rest + up * (at - r);
            let ground = |m: &[Moving]| on.map_or(DVec3::ZERO, |o| m[o].speed_at(p));
            // The spring.
            let load = mass * wheel.share;
            let closing = -(was.speed_at(rest) - ground(m)).dot(up);
            let hard = (at - travel * 0.7).max(0.0) * 6.0;
            let push = load * (pull + omega * omega * (at + hard) + 2.0 * self.spec.damping * omega * closing);
            let push = push.clamp(0.0, load * pull.abs().max(5.0) * 12.0);
            shove(m, i, on, up * (push * h), rest, p);
            // The tyre.
            let high = (m[i].c - p).dot(up).max(0.0);
            let arm = p + up * (high * (1.0 - self.spec.roll.min(1.5)));
            let v = was.speed_at(p) - ground(m);
            let (vf, vs) = (v.dot(f), v.dot(side));
            let own = |n: DVec3| wheel.share.max(0.05) / was.gives(arm, n).max(1e-12);
            let mut across = -vs * own(side);
            let stop = -vf * own(f);
            let held = if locked { self.spec.brake * 2.0 } else { self.spec.brake * brake };
            let idle = if throttle == 0.0 {
                // Standing it stays where it was left.
                if self.speed.abs() < 0.4 { self.spec.brake } else { self.spec.coast }
            } else {
                0.0
            };
            let slow = held.max(idle) * load * h;
            let mut along = stop.clamp(-slow, slow);
            if drives[k] && driving > 0.0 {
                along += engine * mass * wheel.share / driving * h;
            }
            let mut grip = self.spec.grip * push * h;
            if locked {
                across *= 0.35;
            }
            let j = (along * along + across * across).sqrt();
            wheel.slips = j > grip && j > 1e-9;
            if wheel.slips {
                grip *= 0.9;
                (along, across) = (along * grip / j, across * grip / j);
            }
            shove(m, i, on, f * along + side * across, arm, arm);
            let spin = if locked { 0.0 } else { vf / r };
            wheel.spin += (spin.to_degrees() - wheel.spin) * (30.0 * h).min(1.0);
            wheel.rolled += wheel.spin * h;
        }
        if self.balance > 0.0 && standing {
            // Upright, leaning into the bend.
            let side = ahead.cross(DVec3::Y).normalize_or(DVec3::Z);
            let bend = (self.speed * -m[i].ang.y / pull.abs().max(1.0)).clamp(-0.8, 0.8);
            let want = (DVec3::Y + side * bend).normalize();
            let off = up.cross(want).dot(ahead);
            let spin = m[i].ang.dot(ahead);
            m[i].ang += ahead * ((off * 8.0 - spin) * (12.0 * h * self.balance).min(1.0));
        }
        if self.spec.kind == VehicleKind::Boat {
            self.swim(&mut m[i], bodies[i].wet, engine, h);
        }
    }

    /// The propeller, the rudder and the keel.
    fn swim(&self, m: &mut Moving, wet: f64, engine: f64, h: f64) {
        if wet <= 0.02 {
            return;
        }
        let deep = (wet * 4.0).min(1.0);
        let f = m.rot * DVec3::X;
        let flat = DVec3::new(f.x, 0.0, f.z).normalize_or(DVec3::X);
        let side = flat.cross(DVec3::Y);
        m.vel += flat * (engine * deep * h);
        let slow = |m: &mut Moving, n: DVec3, rate: f64| {
            let v = m.vel.dot(n);
            m.vel -= n * (v * (rate * deep * h).min(1.0));
        };
        let c = self.controls.unwrap_or_default();
        let brake = c.brake * 2.0;
        let idle = if c.throttle == 0.0 { 0.3 } else { 0.03 };
        slow(m, flat, idle + brake);
        slow(m, side, 2.0);
        slow(m, DVec3::Y, 2.5);
        // The rudder works by the water that streams past it.
        let streams = ((self.speed.abs() + c.throttle.abs() * 1.5) / 4.0).min(1.0);
        let back = if self.speed < -0.3 { -1.0 } else { 1.0 };
        let want = -c.steer * self.spec.turn.to_radians() * streams * back;
        m.ang.y += (want - m.ang.y) * (2.5 * deep * h).min(1.0);
        let level = 1.0 - (2.0 * deep * h).min(1.0);
        (m.ang.x, m.ang.z) = (m.ang.x * level, m.ang.z * level);
    }
}

/// Push body `i` at `at`, and what it stands on the other way at `p`.
fn shove(m: &mut [Moving], i: usize, on: Option<usize>, j: DVec3, at: DVec3, p: DVec3) {
    match on {
        Some(o) => {
            let (a, b) = two(m, i, o);
            a.push(j, at);
            b.push(-j, p);
        }
        None => m[i].push(j, at),
    }
}

/// How far up from its rest place (`at.0`) the ground holds a wheel, and
/// the body that is the ground. None: it hangs free.
fn feel(
    w: &mut dyn VoxelWorld,
    m: &[Moving],
    bodies: &[&mut Body],
    near: &[usize],
    at: (DVec3, DVec3, DVec3),
    r: f64,
    travel: f64,
) -> Option<(f64, Option<usize>)> {
    let vs = w.voxel_size();
    let (rest, f, up) = at;
    let mut hit = |p: DVec3| -> Option<Option<usize>> {
        let v: IVec3 = (p / vs).floor().as_ivec3();
        if w.solid(v) {
            return Some(None);
        }
        near.iter()
            .copied()
            .find(|o| {
                let b = &*bodies[*o];
                let l = m[*o].own(p) / b.voxel_size + b.size.as_dvec3() * 0.5;
                p.distance_squared(m[*o].c) < (b.radius * 2.0 + 0.1).powi(2) && b.local_solid(l.floor().as_ivec3())
            })
            .map(Some)
    };
    let step = vs * 0.5;
    let mut best: Option<(f64, Option<usize>)> = None;
    for (s, c) in FEEL {
        let bottom = rest + f * (r * s) - up * (r * c);
        let low = best.map_or(-travel, |b| b.0);
        let mut h = travel;
        let mut free = None;
        while h > low {
            if let Some(on) = hit(bottom + up * h) {
                let mut top = h;
                if let Some(free) = free {
                    // Between the last free place and this one.
                    let (mut a, mut b) = (h, free);
                    for _ in 0..4 {
                        let x = (a + b) * 0.5;
                        if hit(bottom + up * x).is_some() { a = x } else { b = x }
                    }
                    top = b;
                }
                best = Some((top, on));
                break;
            }
            free = Some(h);
            h -= step;
        }
    }
    best
}
