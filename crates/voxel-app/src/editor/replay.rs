//! Plays a timed list of controls into the real game window
//! (`cubiq play --replay FILE`): demos, trailers and window tests with no
//! person at the keyboard. The game quits when the list ends (after the
//! last `--shots` picture). A file that cannot be read stops `cubiq play`
//! with an error before the window opens.

use glam::DVec3;
use serde::Deserialize;
use voxel_egui::egui;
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
    /// Hold the dive button down (true) or let go (false).
    pub dive: Option<bool>,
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
    /// Keep looking at the nearest entity of this kind, at most 25 degrees
    /// up or down.
    pub track: Option<String>,
    /// Chat lines to send.
    pub say: Vec<String>,
    /// Move the mouse pointer to this place of the view: 0 to 1 from the
    /// left and from the top. It stays there, drawn in the window (hover,
    /// the game's "pointer" event, drags with `mouse_down`).
    pub pointer: Option<[f64; 2]>,
    /// Type this into the text field that was clicked (the built-in "Play
    /// together" screen).
    #[serde(rename = "type")]
    pub typed: Option<String>,
    /// Click the button or slot of the game screen with this id: the
    /// pointer moves to its middle, then clicks.
    pub click: Option<String>,
    /// Click at this place of the view (0 to 1): the world, or whatever
    /// screen element is there.
    pub click_at: Option<[f64; 2]>,
    /// With `click` / `click_at`: the right button.
    pub right: bool,
    /// Hold Shift for this step's clicks and mouse buttons.
    pub shift: bool,
    /// Press a mouse button down at the pointer ("left", "right",
    /// "middle"); move the pointer in later steps to drag.
    pub mouse_down: Option<voxel_sim::PointerButton>,
    /// Let a mouse button go at the pointer.
    pub mouse_up: Option<voxel_sim::PointerButton>,
    /// Hold a game controller like this until a later step changes it.
    /// From then on it alone walks and presses, not the fields above.
    pub pad: Option<PadHeld>,
}

/// A controller in a replay's hands.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PadHeld {
    /// Buttons down: "A", "RT", "Down"...
    pub hold: Vec<String>,
    /// Sticks: [x to the right, y up], -1 to 1.
    pub left: [f64; 2],
    pub right: [f64; 2],
    /// "xbox" (default), "playstation" or "switch".
    pub kind: Option<voxel_net::pad::Device>,
}

/// A mouse change a replay makes, in the frame it is due.
#[derive(Debug, Clone)]
enum Mouse {
    /// Move to a place of the view (0 to 1).
    To([f64; 2]),
    /// Move to the middle of a screen element.
    ToElement(String),
    Button(voxel_sim::PointerButton, bool, bool),
    Type(String),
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
    dive: bool,
    hold: bool,
    hold_secondary: bool,
    hold_jump: bool,
    controls: std::collections::BTreeSet<String>,
    jump: f64,
    aim: Aim,
    /// Mouse changes still to make, one batch a frame (a click's press and
    /// release go in frames of their own).
    mouse: std::collections::VecDeque<Vec<Mouse>>,
    /// Where the pointer is now (0 to 1 of the view).
    pointer: Option<[f64; 2]>,
    pad: Option<PadHeld>,
    /// Clicks that found no such screen element.
    pub problems: Vec<String>,
}

/// How far up or down `track` turns the view, degrees.
const TRACK_PITCH: f64 = 25.0;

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
        for (i, b) in steps.iter().enumerate().flat_map(|(i, s)| s.pad.iter().map(move |p| (i, p))) {
            if let Some(b) = b.hold.iter().find(|b| voxel_net::pad::button_name(b).is_none()) {
                return Err(format!("step {i}: a controller has no button '{b}'"));
            }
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
        ui.inventory_open &= self.pad.is_some();
        self.time += dt;
        self.jump -= dt;
        let mut presses = Vec::new();
        while let Some(s) = self.steps.get_mut(self.next).filter(|s| s.t <= self.time) {
            self.walk = s.walk.unwrap_or(self.walk);
            self.run = s.run.unwrap_or(self.run);
            self.dive = s.dive.unwrap_or(self.dive);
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
            self.pad = s.pad.take().or(self.pad.take());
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
            self.mouse.extend(mouse_of(s));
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
                .map(|d| {
                    // One lying at the player's feet is not worth a look
                    // straight down: the view keeps the fight in it.
                    let (y, p) = angles(d);
                    (y, p.clamp(-TRACK_PITCH, TRACK_PITCH))
                }),
        };
        let (yaw, pitch) = view;
        if let Some((y, p)) = target {
            // Ease towards it, the short way round.
            let k = 1.0 - (-dt * 7.0).exp();
            let off = (y - yaw.to_degrees() as f64 + 180.0).rem_euclid(360.0) - 180.0;
            *yaw += (off * k).to_radians() as f32;
            *pitch += ((p - pitch.to_degrees() as f64) * k).to_radians() as f32;
        }
        if self.pad.is_some() {
            // What it does was worked out with the last picture.
            return self.next == self.steps.len() && self.mouse.is_empty();
        }
        let (sin, cos) = (*yaw as f64).sin_cos();
        let [f, r] = self.walk;
        let c = &mut ui.controls;
        c.dir_xz = [cos * f - sin * r, sin * f + cos * r];
        c.yaw_deg = yaw.to_degrees() as f64;
        c.pitch_deg = pitch.to_degrees() as f64;
        c.jump = self.jump > 0.0 || self.hold_jump;
        c.run = self.run;
        c.dive = self.dive;
        c.primary = self.hold;
        c.secondary = self.hold_secondary;
        ui.held_controls = self.controls.clone();
        let cp = (*pitch as f64).cos();
        let dir = [cos * cp, (*pitch as f64).sin(), sin * cp];
        ui.press = presses.into_iter().map(|k| (k, dir)).collect();
        // Done once the last step is in and its clicks are made.
        self.next == self.steps.len() && self.mouse.is_empty()
    }
}

impl Replay {
    /// How the controller is held now, if the replay plays with one.
    pub fn pad(&self) -> Option<(voxel_net::pad::Device, voxel_net::pad::PadState)> {
        let p = self.pad.as_ref()?;
        let state = voxel_net::pad::PadState {
            down: p.hold.iter().filter_map(|b| voxel_net::pad::button_name(b)).collect(),
            left: p.left,
            right: p.right,
            triggers: [0.0; 2],
        };
        Some((p.kind.unwrap_or(voxel_net::pad::Device::Xbox), state))
    }
}

/// The mouse changes of a step, one batch a frame.
fn mouse_of(s: &Step) -> Vec<Vec<Mouse>> {
    let mut batches = Vec::new();
    {
        use voxel_sim::PointerButton as B;
        let shift = s.shift;
        let button = if s.right { B::Right } else { B::Left };
        let mut now = Vec::new();
        if let Some(p) = s.pointer {
            now.push(Mouse::To(p));
        }
        if let Some(b) = s.mouse_down {
            now.push(Mouse::Button(b, true, shift));
        }
        if let Some(b) = s.mouse_up {
            now.push(Mouse::Button(b, false, shift));
        }
        let click = match (&s.click, s.click_at) {
            (Some(id), _) => Some(Mouse::ToElement(id.clone())),
            (None, Some(p)) => Some(Mouse::To(p)),
            (None, None) => None,
        };
        if !now.is_empty() {
            batches.push(now);
        }
        if let Some(to) = click {
            // Point at it, press, let go: a frame each, as a hand would.
            batches.push(vec![to]);
            batches.push(vec![Mouse::Button(button, true, shift)]);
            batches.push(vec![Mouse::Button(button, false, shift)]);
        }
        if let Some(t) = &s.typed {
            // After the click has put the cursor in the field.
            batches.push(vec![]);
            batches.push(vec![Mouse::Type(t.clone())]);
        }
    }
    batches
}

impl Replay {
    /// This frame's mouse events for the view `rect` (points), and where
    /// the pointer is to be drawn. `screen` is the game screen shown;
    /// `glass` finds the middle of a thing on the Glass screens as they
    /// stand now (0 to 1), whatever page is open.
    pub fn mouse(
        &mut self,
        rect: egui::Rect,
        screen: Option<&(
            std::sync::Arc<voxel_ui::Layout>,
            std::collections::BTreeMap<String, serde_json::Value>,
        )>,
        glass: &dyn Fn(&str) -> Option<[f64; 2]>,
    ) -> (Vec<egui::Event>, Option<egui::Pos2>) {
        let at = |p: [f64; 2]| rect.min + egui::vec2(p[0] as f32 * rect.width(), p[1] as f32 * rect.height());
        let mut out = Vec::new();
        for m in self.mouse.pop_front().unwrap_or_default() {
            match m {
                Mouse::To(p) => self.pointer = Some([p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)]),
                Mouse::ToElement(id) => {
                    let (w, h) = (rect.width() as f64, rect.height() as f64);
                    let placed = glass(&id).or_else(|| {
                        let (l, v) = screen?;
                        let r = l.place(w, h, v).into_iter().find(|e| e.id == id)?.rect;
                        Some([(r[0] + r[2] * 0.5) / w.max(1.0), (r[1] + r[3] * 0.5) / h.max(1.0)])
                    });
                    match placed {
                        Some(p) => self.pointer = Some(p),
                        None => {
                            let line = match screen {
                                Some(_) => format!("--replay: the screen shows no element '{id}' to click"),
                                None => format!("--replay: no game screen is shown, so '{id}' cannot be clicked"),
                            };
                            eprintln!("{line}");
                            self.problems.push(line);
                            // Its press and release click nothing.
                            self.mouse.pop_front();
                            self.mouse.pop_front();
                        }
                    }
                }
                Mouse::Type(t) => out.push(egui::Event::Text(t)),
                Mouse::Button(b, down, shift) => {
                    let pos = at(self.pointer.unwrap_or([0.5, 0.5]));
                    out.push(egui::Event::PointerButton {
                        pos,
                        button: match b {
                            voxel_sim::PointerButton::Left => egui::PointerButton::Primary,
                            voxel_sim::PointerButton::Right => egui::PointerButton::Secondary,
                            voxel_sim::PointerButton::Middle => egui::PointerButton::Middle,
                        },
                        pressed: down,
                        modifiers: egui::Modifiers {
                            shift,
                            ..Default::default()
                        },
                    });
                }
            }
        }
        let p = self.pointer.map(at);
        if let Some(p) = p {
            // Every frame, so the real cursor cannot take it elsewhere.
            out.insert(0, egui::Event::PointerMoved(p));
        }
        (out, p)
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

    #[test]
    fn the_mouse_points_clicks_buttons_and_drags() {
        use voxel_ui::{Kind, Layout};
        let mut r = Replay::parse(
            r#"[{"t":0,"pointer":[0.25,0.5],"mouse_down":"left"},{"t":0,"pointer":[0.75,0.5],"mouse_up":"left","shift":true},
                {"t":0,"click":"button1"},{"t":0,"click":"nope"}]"#,
        )
        .unwrap();
        let steps = std::mem::take(&mut r.steps);
        for s in &steps {
            r.mouse.extend(mouse_of(s));
        }
        let mut l = Layout::default();
        l.add(Kind::Button);
        let screen = (std::sync::Arc::new(l), Default::default());
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1920.0, 1080.0));
        let mut frames = Vec::new();
        while !r.mouse.is_empty() {
            frames.push(r.mouse(rect, Some(&screen), &|_| None).0);
        }
        let pressed = |e: &egui::Event| match e {
            egui::Event::PointerButton {
                pos, pressed, modifiers, ..
            } => Some((pos.x, *pressed, modifiers.shift)),
            _ => None,
        };
        let buttons: Vec<_> = frames.iter().flatten().filter_map(pressed).collect();
        // A drag from a quarter to three quarters across, then the button's click.
        assert_eq!(
            buttons,
            [
                (480.0, true, false),
                (1440.0, false, true),
                (960.0, true, false),
                (960.0, false, false)
            ]
        );
        assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
        assert!(r.problems[0].contains("'nope'"));
    }
}
