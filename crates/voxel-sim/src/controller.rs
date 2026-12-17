//! Character controller: walk, run, jump, fall, climb voxel steps.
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
    /// -9000..9000); for others to see, not used by movement.
    pub yaw: u16,
    pub pitch: i16,
    /// [`Input::JUMP`], [`Input::RUN`].
    pub buttons: u8,
}

impl Input {
    pub const JUMP: u8 = 1;
    pub const RUN: u8 = 2;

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
}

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
}

impl CharacterState {
    pub fn at(pos: DVec3) -> Self {
        Self {
            pos: pos.to_array(),
            vel: [0.0; 3],
            on_ground: false,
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

/// One tick of movement.
pub fn step(w: &mut dyn VoxelWorld, p: &CharacterParams, s: &CharacterState, input: &Input) -> CharacterState {
    let mut vel = DVec3::from_array(s.vel);
    let speed = if input.run() { p.run_speed } else { p.walk_speed };
    let target = input.wish() * speed;
    let accel = if s.on_ground { p.ground_accel } else { p.air_accel };
    let h = approach(DVec3::new(vel.x, 0.0, vel.z), target, accel * DT);
    vel.x = h.x;
    vel.z = h.z;
    let jumped = input.jump() && s.on_ground;
    if jumped {
        vel.y = p.jump_speed;
    }
    vel.y = (vel.y - p.gravity * DT).max(-p.max_fall_speed);
    let d = vel * DT;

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
    if (hit[0] || hit[2]) && (s.on_ground || on_ground) {
        let (up, _) = sweep_axis(w, &b1, 1, p.step_up);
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
    if hit[0] {
        vel.x = 0.0;
    }
    if hit[2] {
        vel.z = 0.0;
    }

    // Stay on the ground walking down steps and slopes.
    if s.on_ground && !jumped && !on_ground && vel.y <= 0.0 {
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
}
