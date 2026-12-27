//! Character controller: walk, run, jump, fall, climb voxel steps, swim, dive.
//!
//! One call to [`step`] is one tick for one character with one input. The
//! server runs it for every player; a client runs it for its own player to
//! predict, then corrects itself from the server's answer.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DT;
use crate::collide::{Aabb, VoxelWorld, move_box, sweep_axis};

/// One tick of a player's controls, already quantized so the server and the
/// client simulate exactly the same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Input {
    /// Counts up by one per tick on the client.
    pub seq: u32,
    /// Wanted walking direction in world x and z, -1000..=1000 each (the
    /// vector is shortened to length 1000 if longer).
    pub move_x: i16,
    pub move_z: i16,
    /// Where the player looks, centidegrees (yaw 0..36000, pitch
    /// -9000..9000); for others to see, and where flying and swimming go.
    pub yaw: u16,
    pub pitch: i16,
    /// [`Input::JUMP`], [`Input::RUN`], and the action buttons held down
    /// ([`Input::PRIMARY`], [`Input::SECONDARY`]) for scripts that ask,
    /// [`Input::DIVE`] and [`Input::LOOK_SWIMS`].
    pub buttons: u8,
}

impl Input {
    pub const JUMP: u8 = 1;
    pub const RUN: u8 = 2;
    /// The primary action button (left mouse) is held down.
    pub const PRIMARY: u8 = 4;
    /// The secondary action button (right mouse) is held down.
    pub const SECONDARY: u8 = 8;
    /// The dive button is held down: a swimmer goes down.
    pub const DIVE: u8 = 16;
    /// A swimmer goes where it looks, up and down too. Not set while the
    /// game holds the camera at an angle of its own (a view from above):
    /// the look is not the player's then.
    pub const LOOK_SWIMS: u8 = 32;

    /// The same input with the action buttons held down marked.
    pub fn holding(mut self, primary: bool, secondary: bool) -> Self {
        self.buttons &= !(Self::PRIMARY | Self::SECONDARY);
        if primary {
            self.buttons |= Self::PRIMARY;
        }
        if secondary {
            self.buttons |= Self::SECONDARY;
        }
        self
    }

    /// The same input with the dive button held or not, and whether the
    /// look steers a swimmer up and down.
    pub fn diving(mut self, dive: bool, look_swims: bool) -> Self {
        self.buttons &= !(Self::DIVE | Self::LOOK_SWIMS);
        if dive {
            self.buttons |= Self::DIVE;
        }
        if look_swims {
            self.buttons |= Self::LOOK_SWIMS;
        }
        self
    }

    /// Build an input from a direction in the world's xz plane.
    pub fn new(seq: u32, dir_xz: [f64; 2], yaw_deg: f64, pitch_deg: f64, jump: bool, run: bool) -> Self {
        let q = |v: f64| (v.clamp(-1.0, 1.0) * 1000.0).round() as i16;
        let mut buttons = 0;
        if jump {
            buttons |= Self::JUMP;
        }
        if run {
            buttons |= Self::RUN;
        }
        Self {
            seq,
            move_x: q(dir_xz[0]),
            move_z: q(dir_xz[1]),
            yaw: (yaw_deg.rem_euclid(360.0) * 100.0).round() as u16 % 36000,
            pitch: (pitch_deg.clamp(-90.0, 90.0) * 100.0).round() as i16,
            buttons,
        }
    }

    pub fn jump(&self) -> bool {
        self.buttons & Self::JUMP != 0
    }

    pub fn run(&self) -> bool {
        self.buttons & Self::RUN != 0
    }

    pub fn dive(&self) -> bool {
        self.buttons & Self::DIVE != 0
    }

    pub fn look_swims(&self) -> bool {
        self.buttons & Self::LOOK_SWIMS != 0
    }

    /// The wanted direction, length at most 1.
    pub fn wish(&self) -> DVec3 {
        let v = DVec3::new(self.move_x as f64, 0.0, self.move_z as f64) / 1000.0;
        let l = v.length();
        if l > 1.0 { v / l } else { v }
    }

    pub fn yaw_deg(&self) -> f64 {
        self.yaw as f64 / 100.0
    }

    pub fn pitch_deg(&self) -> f64 {
        self.pitch as f64 / 100.0
    }
}

/// How characters move. Defaults suit a human-sized player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct CharacterParams {
    /// Half the width of the collision box, metres.
    pub half_width: f64,
    pub height: f64,
    /// Camera height above the feet.
    pub eye_height: f64,
    /// Speeds, metres per second.
    pub walk_speed: f64,
    pub run_speed: f64,
    /// Upward speed at take-off (6.5 m/s with gravity 22 gives a ~0.95 m jump).
    pub jump_speed: f64,
    pub gravity: f64,
    /// Highest ledge walked up without jumping, metres.
    pub step_up: f64,
    /// How fast the speed follows the controls, m/s per second.
    pub ground_accel: f64,
    pub air_accel: f64,
    pub max_fall_speed: f64,
    /// Swimming speed, metres per second (run adds 40%).
    pub swim_speed: f64,
    /// Speed of rising while the jump button is held in water, m/s.
    pub swim_up_speed: f64,
    /// Speed of going down while the dive button is held in water, m/s.
    /// 0: nobody can dive, neither with the button nor by looking down.
    pub dive_speed: f64,
    /// Swimming at the surface goes under when the way swum points at
    /// least this far down, degrees; less keeps the head out.
    pub dive_angle: f64,
    /// Fastest rise by itself of a body that is fully under water, m/s.
    pub rise_speed: f64,
    /// How fast the speed follows the controls in water, m/s per second.
    pub water_accel: f64,
    /// How strongly water slows movement, per second.
    pub water_drag: f64,
    /// Lift of a fully submerged character as a multiple of gravity:
    /// above 1 it floats (at 1.4 with about 70% of the body under water),
    /// below 1 it sinks.
    pub buoyancy: f64,
    /// Highest ledge above the feet a swimmer pulls itself onto, metres
    /// (a floating body has its feet about 1.3 m under the surface).
    pub water_exit: f64,
    /// How strongly the air slows a body off the ground, per second
    /// (0: no slowing, so long leaps keep their speed).
    pub air_drag: f64,
    /// A steady push, flying, gliding or a rope, when a game set one.
    pub motion: Motion,
    /// What it sits on: it does not walk then, it goes with that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<crate::riding::SeatPoint>,
}

/// How a body moves besides walking, set by a game (`game.set_motion`).
/// The player's own machine runs it too, so the view stays smooth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Motion {
    pub mode: MotionMode,
    /// Carried along at this velocity on top of its own movement (wind,
    /// a current, a conveyor), m/s.
    pub velocity: [f64; 3],
    /// A steady push that builds up speed (a jetpack, a magnet), m/s².
    pub accel: [f64; 3],
    /// Times the usual gravity; None: 1 (fly mode: 0).
    pub gravity: Option<f64>,
    /// How strongly the body is slowed, on the ground and off it, per second.
    pub drag: f64,
    /// Glide mode: fastest fall, m/s; None: 2.
    pub sink: Option<f64>,
    /// Fly and glide modes: speed, m/s; None: the run speed when running,
    /// else the walk speed.
    pub speed: Option<f64>,
    /// A rope from this point: the chest stays at most `length` metres
    /// from it, so the body swings.
    pub tether: Option<Tether>,
    /// Ends on this tick (the server takes it away then).
    pub until: Option<u64>,
}

/// A rope or chain holding a body near a point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tether {
    pub point: [f64; 3],
    pub length: f64,
}

/// How the controls move a body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MotionMode {
    /// Walk, run and jump, with gravity.
    #[default]
    Walk,
    /// No gravity; moves where it looks, jump rises.
    Fly,
    /// Falls slowly and steers through the air.
    Glide,
}

impl Motion {
    /// Nothing changes how the body moves.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    fn gravity_scale(&self) -> f64 {
        self.gravity.unwrap_or(if self.mode == MotionMode::Fly { 0.0 } else { 1.0 })
    }
}

/// The chest, which a tether holds: this share of the height above the feet.
pub const TETHER_AT: f64 = 0.8;

impl Default for CharacterParams {
    fn default() -> Self {
        Self {
            half_width: 0.3,
            height: 1.8,
            eye_height: 1.62,
            walk_speed: 4.5,
            run_speed: 7.5,
            jump_speed: 6.5,
            gravity: 22.0,
            step_up: 0.55,
            ground_accel: 60.0,
            air_accel: 14.0,
            max_fall_speed: 50.0,
            swim_speed: 2.6,
            swim_up_speed: 3.0,
            dive_speed: 3.0,
            dive_angle: 30.0,
            rise_speed: 0.6,
            water_accel: 12.0,
            water_drag: 4.0,
            buoyancy: 1.4,
            water_exit: 1.7,
            air_drag: 0.0,
            motion: Motion::default(),
            seat: None,
        }
    }
}

/// Changes to how characters move: only the fields given differ.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moves {
    /// Jump height, metres (kept when only gravity changes).
    pub jump: Option<f64>,
    /// Speeds, m/s.
    pub walk: Option<f64>,
    pub run: Option<f64>,
    /// m/s².
    pub gravity: Option<f64>,
    /// Highest step walked up, metres.
    pub step: Option<f64>,
    /// Body size, metres: height, width (both sides) and eye height
    /// (kept at the same share of the height when only the height changes).
    pub height: Option<f64>,
    pub width: Option<f64>,
    pub eye: Option<f64>,
    /// Steering off the ground, m/s per second.
    pub air_accel: Option<f64>,
    /// Slowing off the ground, per second.
    pub air_drag: Option<f64>,
    /// Fastest fall, m/s.
    pub max_fall: Option<f64>,
    /// Swimming, m/s: along (runs 40% faster), up with the jump button,
    /// down with the dive button (0: no diving) and rising by itself.
    pub swim: Option<f64>,
    pub swim_up: Option<f64>,
    pub dive: Option<f64>,
    pub rise: Option<f64>,
    /// How far down a swimmer at the surface must head to go under, degrees.
    pub dive_angle: Option<f64>,
    /// Lift in water as a multiple of gravity (below 1 it sinks).
    pub buoyancy: Option<f64>,
    /// A steady push, flying, gliding or a rope.
    pub motion: Option<Motion>,
}

impl Moves {
    /// `p` with these changes.
    pub fn apply(&self, p: &CharacterParams) -> CharacterParams {
        let mut p = p.clone();
        let height = self.jump.unwrap_or(p.jump_speed * p.jump_speed / (2.0 * p.gravity));
        p.gravity = self.gravity.unwrap_or(p.gravity);
        if self.jump.is_some() || self.gravity.is_some() {
            p.jump_speed = (2.0 * p.gravity * height).sqrt();
        }
        // Swimming slows down and speeds up with walking.
        if let Some(w) = self.walk {
            let k = if p.walk_speed > 0.0 { (w / p.walk_speed).min(2.0) } else { 1.0 };
            p.swim_speed *= k;
            p.dive_speed *= k;
            p.walk_speed = w;
        }
        p.run_speed = self.run.unwrap_or(p.run_speed);
        p.step_up = self.step.unwrap_or(p.step_up);
        if let Some(h) = self.height {
            let share = if p.height > 0.0 { p.eye_height / p.height } else { 0.9 };
            p.height = h;
            p.eye_height = h * share;
        }
        p.half_width = self.width.map_or(p.half_width, |w| w * 0.5);
        p.eye_height = self.eye.unwrap_or(p.eye_height).min(p.height);
        p.air_accel = self.air_accel.unwrap_or(p.air_accel);
        p.air_drag = self.air_drag.unwrap_or(p.air_drag);
        p.max_fall_speed = self.max_fall.unwrap_or(p.max_fall_speed);
        p.swim_speed = self.swim.unwrap_or(p.swim_speed);
        p.swim_up_speed = self.swim_up.unwrap_or(p.swim_up_speed);
        p.dive_speed = self.dive.unwrap_or(p.dive_speed);
        p.rise_speed = self.rise.unwrap_or(p.rise_speed);
        p.dive_angle = self.dive_angle.unwrap_or(p.dive_angle);
        p.buoyancy = self.buoyancy.unwrap_or(p.buoyancy);
        if let Some(m) = self.motion {
            p.motion = m;
        }
        p
    }

    /// Changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// These changes with `other`'s on top (fields it gives win).
    pub fn and(&self, other: &Moves) -> Moves {
        Moves {
            jump: other.jump.or(self.jump),
            walk: other.walk.or(self.walk),
            run: other.run.or(self.run),
            gravity: other.gravity.or(self.gravity),
            step: other.step.or(self.step),
            height: other.height.or(self.height),
            width: other.width.or(self.width),
            eye: other.eye.or(self.eye),
            air_accel: other.air_accel.or(self.air_accel),
            air_drag: other.air_drag.or(self.air_drag),
            max_fall: other.max_fall.or(self.max_fall),
            swim: other.swim.or(self.swim),
            swim_up: other.swim_up.or(self.swim_up),
            dive: other.dive.or(self.dive),
            rise: other.rise.or(self.rise),
            dive_angle: other.dive_angle.or(self.dive_angle),
            buoyancy: other.buoyancy.or(self.buoyancy),
            motion: other.motion.or(self.motion),
        }
    }
}

/// A change to how one character moves that adds up with the others it
/// has (a slow, a stun, a haste), unlike [`Moves`], whose settings replace
/// each other. Factors multiply: two slows of 0.5 make 0.25.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MoveEffect {
    /// Its name: adding one of the same name again replaces it (a slow
    /// that is refreshed), other names add up.
    pub name: String,
    /// Times the walk, run, swim and dive speeds.
    pub speed: f64,
    /// Times the jump height.
    pub jump: f64,
    /// Server tick it ends on; None: until a script ends it.
    pub until: Option<u64>,
}

impl MoveEffect {
    /// `p` with these effects, in order.
    pub fn apply_all(effects: &[MoveEffect], p: &mut CharacterParams) {
        for e in effects {
            p.walk_speed *= e.speed;
            p.run_speed *= e.speed;
            p.swim_speed *= e.speed;
            p.dive_speed *= e.speed;
            // Jump height goes with the square of the jump speed.
            p.jump_speed *= e.jump.max(0.0).sqrt();
        }
    }
}

/// A character's movement state: all a client needs to predict from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CharacterState {
    /// Centre of the feet, metres.
    pub pos: [f64; 3],
    /// Metres per second.
    pub vel: [f64; 3],
    pub on_ground: bool,
    /// Pressed against a wall last tick (moving into it sideways).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wall: bool,
}

impl CharacterState {
    pub fn at(pos: DVec3) -> Self {
        Self {
            pos: pos.to_array(),
            vel: [0.0; 3],
            on_ground: false,
            wall: false,
        }
    }

    pub fn pos(&self) -> DVec3 {
        DVec3::from_array(self.pos)
    }

    pub fn aabb(&self, p: &CharacterParams) -> Aabb {
        Aabb::standing(self.pos(), p.half_width, p.height)
    }
}

/// Move `v` towards `target` by at most `max`.
fn approach(v: DVec3, target: DVec3, max: f64) -> DVec3 {
    let d = target - v;
    let l = d.length();
    if l <= max || l == 0.0 { target } else { v + d * (max / l) }
}

/// At least this much of the body under water: swimming (slow strokes, no
/// footing needed, the jump button swims up).
pub const SWIM_DEPTH: f64 = 0.4;

/// Is a body with this share of it in liquid ([`submerged`]) under with its
/// eyes?
pub fn head_under(p: &CharacterParams, wet: f64) -> bool {
    p.height > 0.0 && wet >= (p.eye_height / p.height).clamp(SWIM_DEPTH, 1.0) - 1e-9
}

/// How much of a character standing at `feet` is in liquid, 0 (dry) to 1
/// (fully under): the share of its height, measured up the middle of the
/// body. Only compares and `+ - * /`, so every machine agrees.
pub fn submerged(w: &mut dyn VoxelWorld, p: &CharacterParams, feet: DVec3) -> f64 {
    let vs = w.voxel_size();
    let (lo, hi) = (feet.y, feet.y + p.height);
    if hi <= lo {
        return 0.0;
    }
    let (vx, vz) = ((feet.x / vs).floor() as i32, (feet.z / vs).floor() as i32);
    let mut wet = 0.0;
    for y in (lo / vs).floor() as i32..(hi / vs).ceil() as i32 {
        if w.liquid(glam::IVec3::new(vx, y, vz)) {
            let (a, b) = (y as f64 * vs, (y + 1) as f64 * vs);
            wet += b.min(hi) - a.max(lo);
        }
    }
    (wet / (hi - lo)).clamp(0.0, 1.0)
}

/// The wanted direction with its forward part tilted up or down to where
/// the character looks.
fn along_look(wish: DVec3, input: &Input) -> DVec3 {
    let (yaw, pitch) = (input.yaw_deg().to_radians(), input.pitch_deg().to_radians());
    let fwd = DVec3::new(yaw.cos(), 0.0, yaw.sin());
    let along = wish.dot(fwd);
    let side = wish - fwd * along;
    side + DVec3::new(fwd.x * pitch.cos(), pitch.sin(), fwd.z * pitch.cos()) * along
}

/// One tick of movement.
pub fn step(w: &mut dyn VoxelWorld, p: &CharacterParams, s: &CharacterState, input: &Input) -> CharacterState {
    if p.seat.is_some() {
        return *s;
    }
    let m = &p.motion;
    let mut vel = DVec3::from_array(s.vel);
    // How deep in water the body starts the tick decides how it moves.
    let wet = submerged(w, p, s.pos());
    let swimming = wet >= SWIM_DEPTH;
    let flying = m.mode == MotionMode::Fly;
    let gliding = m.mode == MotionMode::Glide && !s.on_ground && !swimming;
    let under = swimming && head_under(p, wet);
    let own_speed = |walk: f64, run: f64| m.speed.unwrap_or(if input.run() { run } else { walk });
    let speed = if flying || gliding {
        own_speed(p.walk_speed, p.run_speed)
    } else if swimming {
        p.swim_speed * if input.run() { 1.4 } else { 1.0 }
    } else {
        // Wading slows down the deeper it gets.
        (if input.run() { p.run_speed } else { p.walk_speed }) * (1.0 - wet)
    };
    let wish = input.wish();
    // Swimming along the look: always with the head under, and from the
    // surface once it points down steeply enough.
    let heading = (swimming && !flying && input.look_swims() && p.dive_speed > 0.0)
        .then(|| along_look(wish, input))
        .filter(|h| under || h.y <= -p.dive_angle.to_radians().sin() * wish.length() && h.y < 0.0);
    // How fast the swimmer itself goes up or down; None: as the water
    // lifts it.
    let stroke = if !swimming || flying || input.jump() {
        None // the jump button swims up below
    } else if input.dive() && p.dive_speed > 0.0 {
        Some(-p.dive_speed)
    } else {
        // Level swimming still drifts up a little.
        heading
            .filter(|_| wish != DVec3::ZERO)
            .map(|h| h.y * speed + p.rise_speed * (1.0 - h.y.abs()) * f64::from(p.buoyancy > 1.0))
    };
    if flying {
        // Where it looks, up and down too; jump rises.
        let mut target = along_look(wish, input);
        if input.jump() {
            target.y += 1.0;
        }
        let l = target.length();
        if l > 1.0 {
            target /= l;
        }
        vel = approach(vel, target * speed, p.ground_accel * DT);
    } else {
        let mut target = wish * speed;
        if let Some(h) = heading {
            target = DVec3::new(h.x, 0.0, h.z) * speed;
        }
        let accel = if swimming {
            p.water_accel
        } else if s.on_ground {
            p.ground_accel
        } else {
            p.air_accel
        };
        let h = approach(DVec3::new(vel.x, 0.0, vel.z), target, accel * DT);
        vel.x = h.x;
        vel.z = h.z;
    }
    let jumped = input.jump() && s.on_ground && !swimming && !flying;
    if jumped {
        vel.y = p.jump_speed;
    }
    if let Some(up) = stroke {
        // Strokes carry the body: neither gravity nor lift moves it.
        // A fast fall into the water is braked by its drag as well.
        let most = (p.water_accel + p.water_drag * (up - vel.y).abs()) * DT;
        vel.y += (up - vel.y).clamp(-most, most);
    } else {
        // Gravity, less the water's lift on the part of the body in it.
        let lift = -p.gravity * m.gravity_scale() * (1.0 - p.buoyancy * wet) * DT;
        if under && lift > 0.0 {
            // Fully under it only drifts up, so a diver can look around.
            vel.y = vel.y.max((vel.y + lift).min(p.rise_speed));
        } else {
            vel.y += lift;
        }
    }
    if wet > 0.0 && stroke.is_none() {
        vel.y -= vel.y * (p.water_drag * wet * DT).min(1.0);
        if swimming && input.jump() && vel.y < p.swim_up_speed {
            vel.y = (vel.y + p.water_accel * 2.0 * DT).min(p.swim_up_speed);
        }
    }
    // The game's steady push and slowing.
    vel += DVec3::from_array(m.accel) * DT;
    let drag = m.drag + if s.on_ground { 0.0 } else { p.air_drag };
    if drag > 0.0 {
        vel -= vel * (drag * DT).min(1.0);
    }
    let fastest_fall = if gliding {
        m.sink.unwrap_or(2.0).min(p.max_fall_speed)
    } else {
        p.max_fall_speed
    };
    vel.y = vel.y.max(-fastest_fall);
    let mut d = (vel + DVec3::from_array(m.velocity)) * DT;
    // A rope: the chest stays within its length of the point, and the
    // speed away from it is lost (so the body swings).
    if let Some(t) = m.tether
        && t.length >= 0.0
    {
        let chest = s.pos() + DVec3::Y * (p.height * TETHER_AT);
        let point = DVec3::from_array(t.point);
        let next = chest + d - point;
        let l = next.length();
        if l > t.length && l > 1e-9 {
            let dir = next / l;
            d = point + dir * t.length - chest;
            let out = vel.dot(dir);
            if out > 0.0 {
                vel -= dir * out;
            }
        }
    }

    // Vertical.
    let b0 = s.aabb(p);
    let (m, hit_y) = sweep_axis(w, &b0, 1, d.y);
    let b1 = b0.translate(DVec3::new(0.0, m, 0.0));
    let mut on_ground = hit_y && d.y < 0.0;
    if hit_y {
        vel.y = 0.0;
    }

    // Horizontal, climbing a step if a low ledge blocks the way.
    let flat = DVec3::new(d.x, 0.0, d.z);
    let (mut b2, mut hit) = move_box(w, &b1, flat);
    // From water a higher bank can be climbed (pulling oneself out), with
    // the head out: rocks under water are swum over.
    if (hit[0] || hit[2]) && (s.on_ground || on_ground || swimming) {
        let climbs = swimming && !under;
        let (up, _) = sweep_axis(w, &b1, 1, if climbs { p.water_exit.max(p.step_up) } else { p.step_up });
        let bu = b1.translate(DVec3::new(0.0, up, 0.0));
        let (bh, hit_h) = move_box(w, &bu, flat);
        let (down, landed) = sweep_axis(w, &bh, 1, -(up + 0.01));
        let bd = bh.translate(DVec3::new(0.0, down, 0.0));
        let progress = |b: &Aabb| {
            let m = b.min - b1.min;
            m.x * m.x + m.z * m.z
        };
        if landed && progress(&bd) > progress(&b2) + 1e-9 {
            b2 = bd;
            hit = [hit_h[0], false, hit_h[2]];
            on_ground = true;
        }
    }
    let wall = hit[0] || hit[2];
    if hit[0] {
        vel.x = 0.0;
    }
    if hit[2] {
        vel.z = 0.0;
    }

    // Stay on the ground walking down steps and slopes.
    if s.on_ground && !jumped && !on_ground && vel.y <= 0.0 && !swimming && !flying {
        let (m, h) = sweep_axis(w, &b2, 1, -p.step_up);
        if h {
            b2 = b2.translate(DVec3::new(0.0, m, 0.0));
            on_ground = true;
            vel.y = 0.0;
        }
    }

    let pos = DVec3::new((b2.min.x + b2.max.x) * 0.5, b2.min.y, (b2.min.z + b2.max.z) * 0.5);
    CharacterState {
        pos: pos.to_array(),
        vel: vel.to_array(),
        on_ground,
        wall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::TestWorld;
    use glam::IVec3;

    fn flat() -> TestWorld {
        TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        }
    }

    fn run(w: &mut TestWorld, s: &mut CharacterState, ticks: u32, input: Input) {
        let p = CharacterParams::default();
        for _ in 0..ticks {
            *s = step(w, &p, s, &input);
        }
    }

    #[test]
    fn lands_then_walks_at_walking_speed() {
        let mut w = flat();
        let mut s = CharacterState::at(DVec3::new(0.0, 2.0, 0.0));
        run(&mut w, &mut s, 60, Input::default());
        assert!(s.on_ground);
        assert!(s.pos[1].abs() < 1e-3);
        let fwd = Input::new(1, [1.0, 0.0], 0.0, 0.0, false, false);
        let x0 = s.pos[0];
        run(&mut w, &mut s, 30, fwd);
        // One second of walking: a little under 4.5 m (speeding up first).
        let dx = s.pos[0] - x0;
        assert!(dx > 4.0 && dx < 4.5, "{dx}");
        assert!(s.on_ground);
    }

    #[test]
    fn jumps_about_a_metre() {
        let mut w = flat();
        let mut s = CharacterState::at(DVec3::ZERO);
        run(&mut w, &mut s, 5, Input::default());
        let p = CharacterParams::default();
        let mut top: f64 = 0.0;
        s = step(&mut w, &p, &s, &Input::new(1, [0.0, 0.0], 0.0, 0.0, true, false));
        for _ in 0..40 {
            top = top.max(s.pos[1]);
            s = step(&mut w, &p, &s, &Input::default());
        }
        assert!(top > 0.8 && top < 1.1, "{top}");
        assert!(s.on_ground);
    }

    #[test]
    fn climbs_steps_but_not_walls() {
        let mut w = flat();
        // A 0.5 m ledge from x = 1 m on, then a 2 m wall at x = 3 m.
        for x in 16..80 {
            for z in -16..16 {
                for y in 0..8 {
                    w.solid.insert(IVec3::new(x, y, z));
                }
                if x >= 48 {
                    for y in 8..40 {
                        w.solid.insert(IVec3::new(x, y, z));
                    }
                }
            }
        }
        let mut s = CharacterState::at(DVec3::new(0.0, 0.0, 0.0));
        run(&mut w, &mut s, 3, Input::default());
        run(&mut w, &mut s, 60, Input::new(1, [1.0, 0.0], 0.0, 0.0, false, false));
        assert!((s.pos[1] - 0.5).abs() < 0.01, "on the ledge: {:?}", s.pos);
        assert!((s.pos[0] - (3.0 - 0.3)).abs() < 0.01, "against the wall: {:?}", s.pos);
    }

    #[test]
    fn the_same_inputs_give_the_same_path() {
        let inputs: Vec<Input> = (0..200)
            .map(|i| {
                Input::new(
                    i,
                    [((i % 7) as f64 - 3.0) / 3.0, ((i % 5) as f64 - 2.0) / 2.0],
                    0.0,
                    0.0,
                    i % 23 == 0,
                    i % 2 == 0,
                )
            })
            .collect();
        let path = || {
            let mut w = flat();
            w.solid.insert(IVec3::new(5, 0, 5));
            let p = CharacterParams::default();
            let mut s = CharacterState::at(DVec3::new(0.1, 0.5, 0.1));
            let mut out = Vec::new();
            for i in &inputs {
                s = step(&mut w, &p, &s, i);
                out.push(s);
            }
            out
        };
        assert_eq!(path(), path());
    }

    fn with_motion(m: Motion) -> CharacterParams {
        CharacterParams {
            motion: m,
            ..Default::default()
        }
    }

    #[test]
    fn flying_holds_height_and_rises_with_jump() {
        let mut w = flat();
        let p = with_motion(Motion {
            mode: MotionMode::Fly,
            ..Default::default()
        });
        let mut s = CharacterState::at(DVec3::new(0.0, 5.0, 0.0));
        for _ in 0..30 {
            s = step(&mut w, &p, &s, &Input::default());
        }
        assert!((s.pos[1] - 5.0).abs() < 1e-9, "no gravity: {:?}", s.pos);
        let up = Input::new(1, [0.0, 0.0], 0.0, 0.0, true, false);
        for _ in 0..30 {
            s = step(&mut w, &p, &s, &up);
        }
        assert!(s.pos[1] > 8.0, "rose: {:?}", s.pos);
        // Looking 45 degrees down and pushing forward dives.
        let dive = Input::new(1, [1.0, 0.0], 0.0, -45.0, false, false);
        let y = s.pos[1];
        for _ in 0..30 {
            s = step(&mut w, &p, &s, &dive);
        }
        assert!(s.pos[1] < y - 2.0 && s.pos[0] > 2.0, "{:?}", s.pos);
    }

    #[test]
    fn gliding_falls_slowly_and_air_settings_keep_a_leap() {
        let mut w = flat();
        let p = with_motion(Motion {
            mode: MotionMode::Glide,
            sink: Some(1.5),
            ..Default::default()
        });
        let mut s = CharacterState::at(DVec3::new(0.0, 20.0, 0.0));
        for _ in 0..60 {
            s = step(&mut w, &p, &s, &Input::default());
        }
        assert!(s.vel[1] >= -1.5 - 1e-9 && s.pos[1] > 16.0, "{:?}", s);
        // A leap with no air steering keeps its speed.
        let free = CharacterParams {
            air_accel: 0.0,
            ..Default::default()
        };
        let mut s = CharacterState::at(DVec3::new(0.0, 10.0, 0.0));
        s.vel = [9.0, 0.0, 0.0];
        for _ in 0..20 {
            s = step(&mut w, &free, &s, &Input::default());
        }
        assert!((s.vel[0] - 9.0).abs() < 1e-9, "{:?}", s.vel);
        let max_fall = Moves {
            max_fall: Some(3.0),
            ..Default::default()
        }
        .apply(&CharacterParams::default());
        let mut s = CharacterState::at(DVec3::new(0.0, 30.0, 0.0));
        for _ in 0..60 {
            s = step(&mut w, &max_fall, &s, &Input::default());
        }
        assert!(s.vel[1] >= -3.0 - 1e-9, "{:?}", s.vel);
    }

    #[test]
    fn a_rope_holds_the_body_and_it_swings() {
        let mut w = flat();
        let point = [0.0, 10.0, 0.0];
        let p = with_motion(Motion {
            tether: Some(Tether { point, length: 5.0 }),
            ..Default::default()
        });
        // Start to one side at the rope's length, falling.
        let chest = 1.8 * TETHER_AT;
        let mut s = CharacterState::at(DVec3::new(5.0, 10.0 - chest, 0.0));
        let mut min_x = 5.0f64;
        for _ in 0..60 {
            s = step(&mut w, &p, &s, &Input::default());
            let c = s.pos() + DVec3::Y * chest;
            assert!(c.distance(DVec3::from_array(point)) <= 5.0 + 1e-6, "{:?}", s.pos);
            min_x = min_x.min(s.pos[0]);
        }
        assert!(min_x < 0.0, "swung past the middle: {min_x}");
    }

    #[test]
    fn steady_carry_and_push_and_walls() {
        let mut w = flat();
        let p = with_motion(Motion {
            velocity: [2.0, 0.0, 0.0],
            ..Default::default()
        });
        let mut s = CharacterState::at(DVec3::ZERO);
        run(&mut w, &mut s, 3, Input::default());
        let x0 = s.pos[0];
        for _ in 0..30 {
            s = step(&mut w, &p, &s, &Input::default());
        }
        assert!((s.pos[0] - x0 - 2.0).abs() < 0.01, "carried 2 m: {:?}", s.pos);
        let jet = with_motion(Motion {
            accel: [0.0, 30.0, 0.0],
            ..Default::default()
        });
        for _ in 0..30 {
            s = step(&mut w, &jet, &s, &Input::default());
        }
        assert!(s.pos[1] > 1.0 && !s.on_ground, "{:?}", s);
        // A wall at x = 1 m: walking into it says so.
        for y in 0..40 {
            for z in -16..16 {
                w.solid.insert(IVec3::new(16, y, z));
            }
        }
        let mut s = CharacterState::at(DVec3::ZERO);
        run(&mut w, &mut s, 40, Input::new(1, [1.0, 0.0], 0.0, 0.0, false, false));
        assert!(s.wall && s.on_ground, "{s:?}");
    }

    #[test]
    fn body_size_changes_the_box_and_eyes() {
        let big = Moves {
            height: Some(3.6),
            width: Some(1.2),
            ..Default::default()
        }
        .apply(&CharacterParams::default());
        assert!((big.height - 3.6).abs() < 1e-9 && (big.half_width - 0.6).abs() < 1e-9);
        assert!((big.eye_height - 3.24).abs() < 1e-9, "eyes keep their share: {}", big.eye_height);
        let tiny = Moves {
            height: Some(0.5),
            eye: Some(0.4),
            ..Default::default()
        }
        .apply(&CharacterParams::default());
        assert!((tiny.eye_height - 0.4).abs() < 1e-9);
        // A tiny body walks through a 0.75 m high gap.
        let mut w = flat();
        for x in 16..24 {
            for z in -16..16 {
                for y in 12..40 {
                    w.solid.insert(IVec3::new(x, y, z));
                }
            }
        }
        let mut s = CharacterState::at(DVec3::ZERO);
        let go = Input::new(1, [1.0, 0.0], 0.0, 0.0, false, false);
        for _ in 0..60 {
            s = step(&mut w, &tiny, &s, &go);
        }
        assert!(s.pos[0] > 2.0, "went under: {:?}", s.pos);
        let mut s = CharacterState::at(DVec3::ZERO);
        run(&mut w, &mut s, 60, go);
        assert!(s.pos[0] < 1.0, "the usual body is stopped: {:?}", s.pos);
    }
}
