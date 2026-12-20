//! Plays a timed list of controls into the real game window
//! (`cubiq play --replay FILE`): demos, trailers and window tests with no
//! person at the keyboard. The game quits when the list ends (after the
//! last `--shots` picture). A file that cannot be read stops `cubiq play`
//! with an error before the window opens.

use glam::DVec3;
use serde::Deserialize;
use voxel_sim::ActionKind;

use super::play::{Play, PlayUi};

/// What changes at one moment. Walking, running and holding last until a
/// later step changes them.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Step {
    /// Seconds since the game was ready.
    pub t: f64,
    /// Walk: forward and right, -1 to 1 each, relative to the view.
    pub walk: Option<[f64; 2]>,
    pub run: Option<bool>,
    /// Hold jump for a moment (a tap).
    pub jump: bool,
    /// Hold jump down (true) or let go (false) until a later step changes it.
    pub hold_jump: Option<bool>,
    /// Hold the primary (left) button down or let go.
    pub hold: Option<bool>,
    /// Hold the secondary (right) button down or let go.
    pub hold_secondary: Option<bool>,
    /// Hold game-made controls (`game.set_keys{controls = ...}`) down
    /// (true) or let go (false).
    pub controls: std::collections::BTreeMap<String, bool>,
    /// Actions to press: "primary", "secondary", "key1", "interact"...
    pub press: Vec<ActionKind>,
    /// Turn to this yaw and pitch, degrees.
    pub look: Option<[f64; 2]>,
    /// Turn to this point of the world, metres, and stay on it.
    pub look_at: Option<[f64; 3]>,
    /// Keep looking at the nearest entity of this kind.
    pub track: Option<String>,
    /// Chat lines to send.
    pub say: Vec<String>,
}

#[derive(Debug, Default)]
enum Aim {
    #[default]
    Free,
    Angles(f64, f64),
    Point(DVec3),
    Kind(String),
}

#[derive(Debug, Default)]
pub struct Replay {
    steps: Vec<Step>,
    next: usize,
    time: f64,
    walk: [f64; 2],
    run: bool,
    hold: bool,
    hold_secondary: bool,
    hold_jump: bool,
    controls: std::collections::BTreeSet<String>,
    jump: f64,
    aim: Aim,
}

impl Replay {
    /// A JSON list of [`Step`]s, in order of time.
    pub fn parse(text: &str) -> Result<Self, String> {
        let steps: Vec<Step> = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if steps.is_empty() {
            return Err("no steps".into());
        }
        if let Some(w) = steps.windows(2).find(|w| w[1].t < w[0].t) {
            return Err(format!("step at {} s comes after the one at {} s", w[1].t, w[0].t));
        }
        Ok(Self {
            steps,
            ..Default::default()
        })
    }

    /// One frame: set the controls and the view (yaw, pitch in radians).
    /// True when the list has ended.
    pub fn drive(&mut self, dt: f64, game: &mut Play, ui: &mut PlayUi, view: (&mut f32, &mut f32)) -> bool {
        // Keys someone types meanwhile do nothing (Esc still quits).
        ui.inventory_open = false;
        self.time += dt;
        self.jump -= dt;
        let mut presses = Vec::new();
        while let Some(s) = self.steps.get_mut(self.next).filter(|s| s.t <= self.time) {
            self.walk = s.walk.unwrap_or(self.walk);
            self.run = s.run.unwrap_or(self.run);
            self.hold = s.hold.unwrap_or(self.hold);
            self.hold_secondary = s.hold_secondary.unwrap_or(self.hold_secondary);
            self.hold_jump = s.hold_jump.unwrap_or(self.hold_jump);
            for (name, down) in &s.controls {
                if *down {
                    self.controls.insert(name.clone());
                } else {
                    self.controls.remove(name);
                }
            }
            if s.jump {
                self.jump = 0.15;
            }
            presses.append(&mut s.press);
            if let Some([y, p]) = s.look {
                self.aim = Aim::Angles(y, p);
            }
            if let Some(p) = s.look_at {
                self.aim = Aim::Point(p.into());
            }
            if let Some(k) = s.track.take() {
                self.aim = Aim::Kind(k);
            }
            for line in &s.say {
                game.client.core.chat(line);
            }
            self.next += 1;
        }
        let eye = game.client.core.eye();
        let target = match &self.aim {
            Aim::Free => None,
            Aim::Angles(y, p) => Some((*y, *p)),
            Aim::Point(p) => Some(angles(*p - eye)),
            Aim::Kind(k) => game
                .client
                .core
                .view(game.now())
                .iter()
                .filter(|e| e.kind == *k)
                .map(|e| DVec3::from(e.pos) + DVec3::Y * 0.9 - eye)
                .min_by(|a, b| a.length().total_cmp(&b.length()))
                .map(angles),
        };
        let (yaw, pitch) = view;
        if let Some((y, p)) = target {
            // Ease towards it, the short way round.
            let k = 1.0 - (-dt * 7.0).exp();
            let off = (y - yaw.to_degrees() as f64 + 180.0).rem_euclid(360.0) - 180.0;
            *yaw += (off * k).to_radians() as f32;
            *pitch += ((p - pitch.to_degrees() as f64) * k).to_radians() as f32;
        }
        let (sin, cos) = (*yaw as f64).sin_cos();
        let [f, r] = self.walk;
        let c = &mut ui.controls;
        c.dir_xz = [cos * f - sin * r, sin * f + cos * r];
        c.yaw_deg = yaw.to_degrees() as f64;
        c.pitch_deg = pitch.to_degrees() as f64;
        c.jump = self.jump > 0.0 || self.hold_jump;
        c.run = self.run;
        c.primary = self.hold;
        c.secondary = self.hold_secondary;
        ui.held_controls = self.controls.clone();
        let cp = (*pitch as f64).cos();
        let dir = [cos * cp, (*pitch as f64).sin(), sin * cp];
        ui.press = presses.into_iter().map(|k| (k, dir)).collect();
        self.next == self.steps.len()
    }
}

/// Yaw and pitch in degrees (yaw 0 = +x, 90 = +z).
fn angles(d: DVec3) -> (f64, f64) {
    (
        d.z.atan2(d.x).to_degrees(),
        d.y.atan2(d.x.hypot(d.z)).to_degrees().clamp(-89.0, 89.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_checked() {
        let r = Replay::parse(r#"[{"t":0,"walk":[1,0]},{"t":2,"press":["key1","primary"]}]"#).unwrap();
        assert_eq!(r.steps[1].press, [ActionKind::Key1, ActionKind::Primary]);
        assert!(Replay::parse("[]").is_err());
        assert!(Replay::parse(r#"[{"t":2},{"t":1}]"#).is_err(), "out of order");
        assert!(Replay::parse(r#"[{"t":2,"wlak":[1,0]}]"#).is_err(), "typo");
        assert_eq!(angles(DVec3::new(0.0, 0.0, 2.0)), (90.0, 0.0));
        let r = Replay::parse(r#"[{"t":0,"hold_jump":true,"hold_secondary":true,"controls":{"reload":true}},{"t":1,"hold_jump":false}]"#)
            .unwrap();
        assert_eq!(r.steps[0].hold_jump, Some(true));
        assert_eq!(r.steps[0].hold_secondary, Some(true));
        assert_eq!(r.steps[0].controls.get("reload"), Some(&true));
    }
}
