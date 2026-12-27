//! Game controllers (gamepads): which button does what, and what a
//! controller held one way or another makes the player do. Every control
//! has a default button and a game changes any of them with
//! `game.set_pad`, for every player or one: nothing is reserved.
//!
//! Nothing here reads a real controller. The game window does that
//! (`voxel-app/src/pads.rs`) and hands over a [`PadState`]; a play test's
//! bot hands over one an agent wrote (`play_step`'s `pad`). Both go
//! through the same [`Reader`], so a test shows what a player would get.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_ui::glass::lang::scene::Way;

use crate::keys::{Keys, MAX_OWN_CONTROLS, own_control_name};

/// The buttons, by where they sit on an Xbox controller: name, other
/// names it goes by, and what is printed on it on Xbox, PlayStation and
/// Switch controllers.
pub const BUTTONS: &[(&str, &[&str], [&str; 3])] = &[
    ("A", &["south", "cross"], ["A", "Cross", "B"]),
    ("B", &["east", "circle"], ["B", "Circle", "A"]),
    ("X", &["west", "square"], ["X", "Square", "Y"]),
    ("Y", &["north", "triangle"], ["Y", "Triangle", "X"]),
    ("LB", &["l1", "l"], ["LB", "L1", "L"]),
    ("RB", &["r1", "r"], ["RB", "R1", "R"]),
    ("LT", &["l2", "zl"], ["LT", "L2", "ZL"]),
    ("RT", &["r2", "zr"], ["RT", "R2", "ZR"]),
    ("LS", &["l3"], ["left stick click", "L3", "left stick click"]),
    ("RS", &["r3"], ["right stick click", "R3", "right stick click"]),
    ("Back", &["select", "view", "share", "create"], ["View", "Create", "Minus"]),
    ("Start", &["options", "menu", "plus"], ["Menu", "Options", "Plus"]),
    ("Up", &["dpadup"], ["D-pad up"; 3]),
    ("Down", &["dpaddown"], ["D-pad down"; 3]),
    ("Left", &["dpadleft"], ["D-pad left"; 3]),
    ("Right", &["dpadright"], ["D-pad right"; 3]),
    ("LeftStickUp", &[], ["left stick up"; 3]),
    ("LeftStickDown", &[], ["left stick down"; 3]),
    ("LeftStickLeft", &[], ["left stick left"; 3]),
    ("LeftStickRight", &[], ["left stick right"; 3]),
    ("RightStickUp", &[], ["right stick up"; 3]),
    ("RightStickDown", &[], ["right stick down"; 3]),
    ("RightStickLeft", &[], ["right stick left"; 3]),
    ("RightStickRight", &[], ["right stick right"; 3]),
];

/// The controls, their default buttons and what they do.
pub const CONTROLS: &[(&str, &[&str], &str)] = &[
    ("forward", &[], "walk forward (the walking stick does too)"),
    ("back", &[], "walk back"),
    ("left", &[], "walk left"),
    ("right", &[], "walk right"),
    ("jump", &["A"], "jump (held)"),
    ("run", &["LS"], "run: one press runs until the stick is let go (run_toggle)"),
    ("dive", &["RS"], "swim down (held; swimming forward looking down dives too)"),
    ("primary", &["RT"], "attack, use or mine (\"primary\" action, held for mining)"),
    ("secondary", &["LT"], "the \"secondary\" action, held too"),
    ("interact", &["X"], "talk, open, pick up (\"interact\" action)"),
    ("drop", &["B"], "\"drop\" action"),
    (
        "inventory",
        &["Y"],
        "open the engine's inventory, or the \"inventory\" action with game.set_inventory(p, false)",
    ),
    ("menu", &["Start"], "pause, or the \"menu\" action with own_menu"),
    ("scroll_up", &["LB"], "\"scroll_up\" action (the hotbar slot before)"),
    ("scroll_down", &["RB"], "\"scroll_down\" action (the next hotbar slot)"),
    ("key1", &["Up"], "\"key1\" action (hotbar, abilities)"),
    ("key2", &["Right"], "\"key2\" action"),
    ("key3", &["Down"], "\"key3\" action"),
    ("key4", &["Left"], "\"key4\" action"),
    ("key5", &[], "\"key5\" action"),
    ("key6", &[], "\"key6\" action"),
    ("key7", &[], "\"key7\" action"),
    ("key8", &[], "\"key8\" action"),
    ("key9", &[], "\"key9\" action"),
    ("key0", &[], "\"key0\" action"),
    ("menu_up", &["Up", "LeftStickUp"], "in a menu or conversation: to the button above"),
    ("menu_down", &["Down", "LeftStickDown"], "to the button below"),
    (
        "menu_left",
        &["Left", "LeftStickLeft"],
        "to the button on the left, or turn a slider down",
    ),
    (
        "menu_right",
        &["Right", "LeftStickRight"],
        "to the button on the right, or turn a slider up",
    ),
    ("menu_select", &["A"], "click it, or pick the answer"),
    ("menu_other", &["X"], "click it with the right mouse button (slots)"),
    ("menu_back", &["B"], "close the menu, or back a page"),
    ("menu_quit", &["Y"], "on the engine's own pause screen: quit the game"),
];

/// One of the engine's controls that work in menus and nowhere else.
fn of_menus(control: &str) -> bool {
    control.starts_with("menu_") && CONTROLS.iter().any(|c| c.0 == control)
}

/// The control's keys are off (`game.set_keys{drop = false}`) and so are
/// the default buttons of the same control.
fn keys_off(keys: &Keys, control: &str) -> bool {
    keys.bind.get(control).is_some_and(|k| k.is_empty())
}

/// A button's name as the engine writes it ("cross" and "south" are "A"),
/// or None for one it does not know.
pub fn button_name(name: &str) -> Option<&'static str> {
    let n: String = name.trim().chars().filter(|c| !matches!(c, ' ' | '_' | '-')).collect();
    BUTTONS
        .iter()
        .find(|b| b.0.eq_ignore_ascii_case(&n) || b.1.iter().any(|a| a.eq_ignore_ascii_case(&n)))
        .map(|b| b.0)
}

fn button_list(names: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for k in names {
        let n = button_name(k).ok_or_else(|| {
            let all: Vec<_> = BUTTONS.iter().map(|b| b.0).collect();
            format!("'{k}' is not a controller button the engine knows ({})", all.join(", "))
        })?;
        if !out.iter().any(|o| o == n) {
            out.push(n.into());
        }
    }
    Ok(out)
}

/// What a player plays with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    /// Keyboard and mouse.
    #[default]
    Keys,
    /// A controller with Xbox names on its buttons (also any the engine
    /// does not know the make of).
    Xbox,
    Playstation,
    Switch,
}

impl Device {
    pub fn name(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Xbox => "xbox",
            Self::Playstation => "playstation",
            Self::Switch => "switch",
        }
    }

    pub fn is_pad(self) -> bool {
        self != Self::Keys
    }

    /// By the maker's USB number.
    pub fn of_vendor(vendor: u16) -> Self {
        match vendor {
            0x054c => Self::Playstation,
            0x057e => Self::Switch,
            _ => Self::Xbox,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stick {
    Left,
    Right,
    /// Neither.
    Off,
}

/// How a game uses controllers (`game.set_pad`). Only the controls it
/// changed are kept; the rest use their defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PadMap {
    /// Control name (see [`CONTROLS`]) -> its buttons; empty: no button.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bind: BTreeMap<String, Vec<String>>,
    /// Buttons of the controls the game made itself.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub own: BTreeMap<String, Vec<String>>,
    /// The stick that walks.
    pub walk: Stick,
    /// The stick that turns the view.
    pub look: Stick,
    /// Degrees a second the view turns with the stick all the way over.
    pub look_speed: f64,
    /// The same up and down.
    pub look_speed_y: f64,
    /// Pushing the stick up looks down.
    pub invert_y: bool,
    /// 1: the view turns evenly with the stick; more: finer near the
    /// middle.
    pub look_curve: f64,
    /// How far a stick moves before it counts, 0 to 0.9.
    pub dead_zone: f64,
    /// How far a trigger or a stick used as a button goes before it
    /// counts as pressed, 0.05 to 1.
    pub press_at: f64,
    /// One press of `run` runs until the walking stick is let go; false:
    /// only while it is held.
    pub run_toggle: bool,
    /// Controllers do nothing in this game when false.
    pub on: bool,
}

impl Default for PadMap {
    fn default() -> Self {
        Self {
            bind: BTreeMap::new(),
            own: BTreeMap::new(),
            walk: Stick::Left,
            look: Stick::Right,
            look_speed: 200.0,
            look_speed_y: 130.0,
            invert_y: false,
            look_curve: 2.0,
            dead_zone: 0.15,
            press_at: 0.4,
            run_toggle: true,
            on: true,
        }
    }
}

/// The numbers of [`PadMap`]: name, least, most.
pub const NUMBERS: &[(&str, f64, f64)] = &[
    ("look_speed", 0.0, 2000.0),
    ("look_speed_y", 0.0, 2000.0),
    ("look_curve", 0.2, 6.0),
    ("dead_zone", 0.0, 0.9),
    ("press_at", 0.05, 1.0),
];

impl PadMap {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The buttons of a control now. A control whose keys the game took
    /// away has no default button either.
    pub fn buttons(&self, control: &str, keys: &Keys) -> Vec<String> {
        if let Some(b) = self.own.get(control).or_else(|| self.bind.get(control)) {
            return b.clone();
        }
        if keys_off(keys, control) {
            return Vec::new();
        }
        let c = CONTROLS.iter().find(|c| c.0 == control);
        let mut out: Vec<String> = c.map(|c| c.1.iter().map(|b| b.to_string()).collect()).unwrap_or_default();
        if control == "dive" {
            // A button the game uses for something else is the game's.
            let taken = |b: &String| self.own.values().chain(self.bind.values()).any(|u| u.contains(b));
            out.retain(|b| !taken(b));
        }
        out
    }

    /// Set a control's buttons (names checked). An empty list: no button.
    pub fn set(&mut self, control: &str, buttons: &[String]) -> Result<(), String> {
        if !CONTROLS.iter().any(|c| c.0 == control) {
            let numbers = NUMBERS.iter().map(|n| n.0);
            let all: Vec<_> = CONTROLS.iter().map(|c| c.0).chain(numbers).collect();
            return Err(format!(
                "there is no control or setting '{control}' (there are {}, walk, look, invert_y, run_toggle, on, and controls for those the game made)",
                all.join(", ")
            ));
        }
        self.bind.insert(control.into(), button_list(buttons)?);
        Ok(())
    }

    /// Give a control of the game's own its buttons.
    pub fn set_own(&mut self, name: &str, buttons: &[String]) -> Result<(), String> {
        own_control_name(name)?;
        if name != "dive" && CONTROLS.iter().any(|c| c.0 == name) {
            return Err(format!("'{name}' is one of the engine's controls; set its buttons directly"));
        }
        if !self.own.contains_key(name) && self.own.len() >= MAX_OWN_CONTROLS {
            return Err(format!("a game may make at most {MAX_OWN_CONTROLS} controls"));
        }
        self.own.insert(name.into(), button_list(buttons)?);
        Ok(())
    }

    pub fn set_number(&mut self, name: &str, v: f64) -> Result<(), String> {
        let Some((_, lo, hi)) = NUMBERS.iter().find(|n| n.0 == name) else {
            return self.set(name, &[]);
        };
        if !(*lo..=*hi).contains(&v) {
            return Err(format!("{name} must be {lo} to {hi}"));
        }
        match name {
            "look_speed" => self.look_speed = v,
            "look_speed_y" => self.look_speed_y = v,
            "look_curve" => self.look_curve = v,
            "dead_zone" => self.dead_zone = v,
            _ => self.press_at = v,
        }
        Ok(())
    }

    pub fn set_stick(&mut self, name: &str, v: &str) -> Result<(), String> {
        let s = match v {
            "left" => Stick::Left,
            "right" => Stick::Right,
            "off" => Stick::Off,
            _ => return Err(format!("{name} takes \"left\", \"right\" or \"off\", not '{v}'")),
        };
        if name == "walk" {
            self.walk = s;
        } else {
            self.look = s;
        }
        Ok(())
    }

    /// Every control with its buttons now: the engine's, then the game's.
    pub fn all(&self, keys: &Keys) -> Vec<(String, Vec<String>)> {
        let own: BTreeSet<&String> = self.own.keys().chain(keys.own.keys()).collect();
        let names = CONTROLS.iter().map(|c| c.0).chain(own.into_iter().map(String::as_str));
        names.map(|c| (c.to_string(), self.buttons(c, keys))).collect()
    }

    /// Things about the buttons that players with a controller would trip
    /// over, one sentence each.
    pub fn problems(&self, keys: &Keys) -> Vec<String> {
        if !self.on {
            return vec!["controllers are off in this game (game.set_pad{on = false})".into()];
        }
        let mut out = Vec::new();
        for name in keys.own.keys() {
            if self.buttons(name, keys).is_empty() {
                out.push(format!(
                    "the game's control '{name}' has no controller button: game.set_pad{{controls = {{{name} = \"RS\"}}}}"
                ));
            }
        }
        let mut users: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (c, buttons) in self.all(keys) {
            // In a menu the same buttons do other things.
            if !of_menus(&c) {
                for b in buttons {
                    users.entry(b).or_default().push(c.clone());
                }
            }
        }
        for (b, c) in users.iter().filter(|u| u.1.len() > 1) {
            out.push(format!("button {b} does {} things at once: {}", c.len(), c.join(", ")));
        }
        for (stick, side) in [(self.walk, "walk"), (self.look, "look")] {
            let name = match stick {
                Stick::Left => "LeftStick",
                Stick::Right => "RightStick",
                Stick::Off => continue,
            };
            for (b, c) in users.iter().filter(|u| u.0.starts_with(name)) {
                out.push(format!("{b} does {} while that stick is also {side}", c.join(", ")));
            }
        }
        if self.walk == self.look && self.walk != Stick::Off {
            out.push("walk and look use the same stick".into());
        }
        if self.buttons("menu_select", keys).is_empty() {
            out.push("menu_select has no button: menus and conversations cannot be used".into());
        }
        out
    }
}

/// What to call a control's key or button when telling this player about
/// it: "E", "left mouse button", "X", "Square".
pub fn prompt(control: &str, device: Device, keys: &Keys, pad: &PadMap) -> String {
    if device.is_pad() {
        let kind = device as usize - 1;
        if let Some(b) = pad.buttons(control, keys).first() {
            return BUTTONS.iter().find(|x| x.0 == b).map_or(b.clone(), |x| x.2[kind].into());
        }
        let walks = matches!(control, "forward" | "back" | "left" | "right");
        return match pad.walk {
            Stick::Left if walks => "left stick".into(),
            Stick::Right if walks => "right stick".into(),
            _ => String::new(),
        };
    }
    let k = keys.keys(control).into_iter().next();
    match k.as_deref() {
        // The wheel is not a key a game can change.
        None if control == "scroll_up" => "mouse wheel up".into(),
        None if control == "scroll_down" => "mouse wheel down".into(),
        None => String::new(),
        Some("MouseLeft") => "left mouse button".into(),
        Some("MouseRight") => "right mouse button".into(),
        Some("MouseMiddle") => "middle mouse button".into(),
        Some("Escape") => "Esc".into(),
        Some(k) => k.into(),
    }
}

/// How a controller is held at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadState {
    /// Buttons down, by their engine names. Triggers and sticks used as
    /// buttons are worked out from the fields below.
    pub down: BTreeSet<&'static str>,
    /// Left and right stick: x to the right, y up, -1 to 1.
    pub left: [f64; 2],
    pub right: [f64; 2],
    /// Left and right trigger, 0 to 1.
    pub triggers: [f64; 2],
}

impl PadState {
    /// Nothing is touched (but for the drift of worn sticks).
    pub fn idle(&self) -> bool {
        let far = |s: [f64; 2]| s[0].hypot(s[1]) > 0.3;
        self.down.is_empty() && !far(self.left) && !far(self.right) && self.triggers.iter().all(|t| *t < 0.2)
    }

    /// Everything that counts as a button down.
    fn buttons(&self, at: f64) -> BTreeSet<&'static str> {
        let mut out = self.down.clone();
        for (t, n) in self.triggers.iter().zip(["LT", "RT"]) {
            if *t >= at {
                out.insert(n);
            }
        }
        const STICKS: [[&str; 4]; 2] = [
            ["LeftStickUp", "LeftStickDown", "LeftStickLeft", "LeftStickRight"],
            ["RightStickUp", "RightStickDown", "RightStickLeft", "RightStickRight"],
        ];
        for ([x, y], n) in [self.left, self.right].into_iter().zip(STICKS) {
            // One way at a time, so that a menu does not go two ways.
            if x.abs().max(y.abs()) >= at {
                let i = if y.abs() >= x.abs() {
                    usize::from(y < 0.0)
                } else {
                    2 + usize::from(x > 0.0)
                };
                out.insert(n[i]);
            }
        }
        out
    }
}

/// What the player does with the controller this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadFrame {
    /// Walking: forward and to the right, together at most 1 long.
    pub walk: [f64; 2],
    /// How far the view turns: to the right and up, degrees.
    pub turn: [f64; 2],
    /// Controls held down, the game's own among them.
    pub held: BTreeSet<String>,
    /// Controls that went down this frame.
    pub pressed: BTreeSet<String>,
    /// In a menu: the way to go.
    pub way: Option<Way>,
}

impl PadFrame {
    pub fn held(&self, control: &str) -> bool {
        self.held.contains(control)
    }

    pub fn pressed(&self, control: &str) -> bool {
        self.pressed.contains(control)
    }

    /// The action buttons pressed.
    pub fn actions(&self) -> impl Iterator<Item = voxel_sim::ActionKind> + '_ {
        let all = voxel_sim::ActionKind::ALL.into_iter();
        all.filter(|a| self.pressed(a.name()))
    }

    /// The walking direction in the world, [x, z], for a view that looks
    /// this way (degrees).
    pub fn dir_xz(&self, yaw_deg: f64) -> [f64; 2] {
        let (s, c) = yaw_deg.to_radians().sin_cos();
        let [f, r] = self.walk;
        [c * f - s * r, s * f + c * r]
    }
}

/// Seconds a direction is held before a menu goes on by itself, and
/// between its steps then.
const REPEAT_AFTER: f64 = 0.4;
const REPEAT_EVERY: f64 = 0.12;

const WAYS: [(&str, Way); 4] = [
    ("menu_up", Way::Up),
    ("menu_down", Way::Down),
    ("menu_left", Way::Left),
    ("menu_right", Way::Right),
];

/// Turns how a controller is held into what the player does, frame by
/// frame.
#[derive(Clone, Debug, Default)]
pub struct Reader {
    last: BTreeSet<&'static str>,
    /// Held since before a menu opened or closed: they count again after
    /// they were let go (the A that closed a menu is not a jump).
    spent: BTreeSet<&'static str>,
    menu: bool,
    running: bool,
    way: Option<Way>,
    /// Seconds until the menu goes on by itself.
    repeat: f64,
}

impl Reader {
    /// Was anything down when last read?
    pub fn holds(&self) -> bool {
        !self.last.is_empty()
    }

    /// `menu`: a menu or a conversation has the controls.
    pub fn read(&mut self, s: &PadState, map: &PadMap, keys: &Keys, menu: bool, dt: f64) -> PadFrame {
        let mut out = PadFrame::default();
        if !map.on {
            *self = Self::default();
            return out;
        }
        let down = s.buttons(map.press_at);
        if menu != self.menu {
            self.menu = menu;
            self.spent = self.last.clone();
            (self.running, self.way) = (false, None);
        }
        self.spent.retain(|b| down.contains(b));
        for (control, buttons) in map.all(keys) {
            // `menu` works in both, so that it can close what it opened.
            if control != "menu" && of_menus(&control) != menu {
                continue;
            }
            let on = |b: &String| down.contains(b.as_str()) && !self.spent.contains(b.as_str());
            let fresh = |b: &String| on(b) && !self.last.contains(b.as_str());
            // A second button of a control already held is no new press.
            let was = buttons.iter().any(|b| on(b) && self.last.contains(b.as_str()));
            if !was && buttons.iter().any(fresh) {
                out.pressed.insert(control.clone());
            }
            if buttons.iter().any(on) {
                out.held.insert(control);
            }
        }
        self.last = down;
        if menu {
            let held = WAYS.iter().find(|w| out.held(w.0)).map(|w| w.1);
            // A slow frame counts as a short one: a hitch while a button
            // is down must not move twice.
            self.repeat -= dt.min(REPEAT_EVERY * 0.5);
            if held != self.way {
                self.repeat = REPEAT_AFTER;
                out.way = held;
            } else if self.repeat <= 0.0 {
                self.repeat = REPEAT_EVERY;
                out.way = held;
            }
            self.way = held;
            return out;
        }
        let stick = |which: Stick| {
            let v = match which {
                Stick::Left => s.left,
                Stick::Right => s.right,
                Stick::Off => [0.0; 2],
            };
            let far = v[0].hypot(v[1]);
            if far <= map.dead_zone.max(1e-6) {
                return ([0.0; 2], 0.0);
            }
            ([v[0] / far, v[1] / far], ((far - map.dead_zone) / (1.0 - map.dead_zone)).min(1.0))
        };
        let (d, far) = stick(map.walk);
        let ax = |p: &str, n: &str| f64::from(out.held(p)) - f64::from(out.held(n));
        let w = [d[1] * far + ax("forward", "back"), d[0] * far + ax("right", "left")];
        let long = w[0].hypot(w[1]).max(1.0);
        out.walk = [w[0] / long, w[1] / long];
        let (d, far) = stick(map.look);
        let far = far.powf(map.look_curve) * dt;
        let up = if map.invert_y { -1.0 } else { 1.0 };
        out.turn = [d[0] * far * map.look_speed, d[1] * far * map.look_speed_y * up];
        if map.run_toggle {
            if out.pressed("run") {
                self.running = !self.running;
            }
            self.running &= out.walk != [0.0; 2];
            if self.running {
                out.held.insert("run".into());
            } else {
                out.held.remove("run");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(down: &[&'static str]) -> PadState {
        PadState {
            down: down.iter().copied().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn names() {
        assert_eq!(button_name("cross"), Some("A"));
        assert_eq!(button_name("D-pad up"), Some("Up"));
        assert_eq!(button_name("left_stick_up"), Some("LeftStickUp"));
        assert_eq!(button_name("paddle"), None);
        for (_, buttons, _) in CONTROLS {
            assert!(buttons.iter().all(|b| button_name(b) == Some(b)));
        }
        // Every control of the keyboard has one here.
        assert!(crate::keys::CONTROLS.iter().all(|k| CONTROLS.iter().any(|c| c.0 == k.0)));
        assert_eq!(PadMap::default().problems(&Keys::default()), Vec::<String>::new());
    }

    #[test]
    fn presses_and_holds() {
        let (map, keys, mut r) = (PadMap::default(), Keys::default(), Reader::default());
        let f = r.read(&held(&["A"]), &map, &keys, false, 0.1);
        assert!(f.pressed("jump") && f.held("jump"));
        let f = r.read(&held(&["A"]), &map, &keys, false, 0.1);
        assert!(!f.pressed("jump") && f.held("jump"));
        let pull = PadState {
            triggers: [0.0, 0.9],
            ..Default::default()
        };
        let f = r.read(&pull, &map, &keys, false, 0.1);
        assert_eq!(f.actions().collect::<Vec<_>>(), [voxel_sim::ActionKind::Primary]);
    }

    #[test]
    fn a_button_that_closed_a_menu_does_nothing_until_let_go() {
        let (map, keys, mut r) = (PadMap::default(), Keys::default(), Reader::default());
        r.read(&held(&[]), &map, &keys, true, 0.1);
        assert!(r.read(&held(&["A"]), &map, &keys, true, 0.1).pressed("menu_select"));
        assert!(!r.read(&held(&["A"]), &map, &keys, false, 0.1).held("jump"));
        r.read(&held(&[]), &map, &keys, false, 0.1);
        assert!(r.read(&held(&["A"]), &map, &keys, false, 0.1).pressed("jump"));
    }

    #[test]
    fn sticks_walk_turn_and_run() {
        let (mut map, keys, mut r) = (PadMap::default(), Keys::default(), Reader::default());
        let mut s = PadState {
            left: [0.0, 1.0],
            right: [1.0, 0.0],
            ..Default::default()
        };
        let f = r.read(&s, &map, &keys, false, 0.5);
        assert_eq!((f.walk, f.turn), ([1.0, 0.0], [100.0, 0.0]));
        // Drift inside the dead zone is nothing.
        s.right = [0.1, 0.1];
        s.down.insert("LS");
        let f = r.read(&s, &map, &keys, false, 0.5);
        assert!(f.turn == [0.0; 2] && f.held("run"));
        s.down.clear();
        assert!(r.read(&s, &map, &keys, false, 0.5).held("run"));
        s.left = [0.0; 2];
        assert!(!r.read(&s, &map, &keys, false, 0.5).held("run"));
        (map.walk, map.look, map.invert_y) = (Stick::Right, Stick::Left, true);
        s.left = [0.0, 1.0];
        assert_eq!(r.read(&s, &map, &keys, false, 1.0).turn, [0.0, -130.0]);
    }

    #[test]
    fn a_menu_goes_on_while_the_stick_is_held() {
        let (map, keys, mut r) = (PadMap::default(), Keys::default(), Reader::default());
        let s = PadState {
            left: [0.1, -1.0],
            ..Default::default()
        };
        let steps = (0..30)
            .filter(|_| r.read(&s, &map, &keys, true, 1.0 / 30.0).way == Some(Way::Down))
            .count();
        assert!((4..=7).contains(&steps), "{steps}");
    }

    #[test]
    fn games_change_buttons_and_hear_of_mistakes() {
        let (mut map, mut keys) = (PadMap::default(), Keys::default());
        keys.set("drop", &[]).unwrap();
        assert!(map.buttons("drop", &keys).is_empty(), "taken from the keys and the controller");
        keys.set_own("reload", &["R".into()]).unwrap();
        assert!(map.problems(&keys)[0].contains("reload"));
        map.set_own("reload", &["circle".into()]).unwrap();
        assert!(map.problems(&keys).is_empty());
        map.set("jump", &["B".into()]).unwrap();
        assert!(map.problems(&keys)[0].contains("jump, reload"), "{:?}", map.problems(&keys));
        assert!(map.set("fly", &[]).is_err() && map.set("jump", &["Q".into()]).is_err());
        assert!(map.set_number("dead_zone", 2.0).is_err() && map.set_own("menu_up", &[]).is_err());
        assert_eq!(prompt("interact", Device::Playstation, &keys, &map), "Square");
        assert_eq!(prompt("interact", Device::Keys, &keys, &map), "E");
        assert_eq!(prompt("forward", Device::Xbox, &keys, &map), "left stick");
    }
}
