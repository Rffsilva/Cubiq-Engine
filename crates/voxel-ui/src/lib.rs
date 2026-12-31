//! Game screens: a HUD (health, score, timer) or a menu (buttons), made of
//! elements pinned to a corner, edge or the centre of the screen.
//!
//! Sizes and offsets are in *units*: pixels of a 1920 x 1080 screen. On any
//! other screen they scale with its height, so a layout looks the same on
//! every window, and anchors keep elements at their edge when the screen
//! is wider or narrower. Text can show values that scripts set per player
//! (`"Score: {score}"`), and bars fill from a value (`value = "health"`).
//! Saved as TOML in `assets/ui/<name>.toml`.
//!
//! Screens written in the Glass language ([`glass`]) are [`Layout`]s too.

pub mod fonts;
pub mod glass;
pub mod letters;

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Height of the design screen, units.
pub const DESIGN_HEIGHT: f64 = 1080.0;
pub const DESIGN_WIDTH: f64 = 1920.0;
pub const MAX_ELEMENTS: usize = 400;
pub const MAX_TEXT: usize = 300;
/// Most values a script may set for one player.
pub const MAX_VALUES: usize = 1024;

/// Where an element is pinned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// (0, 0.5 or 1) across and down.
    fn frac(self) -> (f64, f64) {
        match self {
            Anchor::TopLeft => (0.0, 0.0),
            Anchor::Top => (0.5, 0.0),
            Anchor::TopRight => (1.0, 0.0),
            Anchor::Left => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::Right => (1.0, 0.5),
            Anchor::BottomLeft => (0.0, 1.0),
            Anchor::Bottom => (0.5, 1.0),
            Anchor::BottomRight => (1.0, 1.0),
        }
    }

    pub const ALL: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Center,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Text; `{name}` shows a value.
    #[default]
    Text,
    /// A box, behind other elements (list it first).
    Panel,
    /// Fills from `value` / `max` (a health bar).
    Bar,
    /// Text in a box that players can click; scripts get the
    /// `"ui_click"` event with the element's id.
    Button,
    /// A place for an item: a picture of a prefab with a count, a wear
    /// bar and a tooltip, from the value named by `value` (see
    /// [`SlotItem`]). With `click`, players can click it.
    Slot,
    /// The picture of a prefab or starter-library item named by `text`
    /// (`{name}` fills in a value, so a hotbar slot can show what the
    /// player holds); nothing shows while the name is empty.
    Icon,
    /// A field players type into (a name, an amount, an address). `text`
    /// is the starting text, `hint` shows while it is empty, `max` is how
    /// many letters it takes (default 100). Scripts get the `"ui_input"`
    /// event (player, id, text, screen) on Enter or when the field is
    /// left; the game's keys rest while it has the focus.
    Input,
}

/// What a slot shows. The value is the name of a prefab (its picture), or
/// a table of these.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SlotItem {
    /// Prefab whose picture is shown; empty: nothing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Shown in the corner when above 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<f64>,
    /// How much use is left, 0 to 1: a small bar (hidden when full).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f64>,
    /// Shown beside the mouse pointer while it is over the slot; the first
    /// line is the title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tip: String,
    /// Picked out with a bright frame (the hotbar's chosen slot).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on: bool,
    /// Greyed out (something the player cannot make yet).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
    /// A cooldown sweep: the share still cooling down, 0 to 1 (a dark
    /// wedge that shrinks clockwise). Set it once with `cooldown_until`
    /// instead to let the player's screen run it by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown: Option<f64>,
    /// Game time (`game.time()`) the cooldown ends; the sweep and the
    /// seconds left run on the player's screen with no more updates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<f64>,
    /// How long the whole cooldown is, seconds (with `cooldown_until`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_for: Option<f64>,
}

impl SlotItem {
    pub fn read(v: Option<&serde_json::Value>) -> Self {
        match v {
            Some(serde_json::Value::String(s)) => Self {
                icon: s.clone(),
                ..Default::default()
            },
            Some(v @ serde_json::Value::Object(_)) => serde_json::from_value(v.clone()).unwrap_or_default(),
            _ => Self::default(),
        }
    }

    /// The share still cooling down at game time `now`, 0 to 1, and the
    /// seconds left when it runs by itself.
    pub fn cooling(&self, now: f64) -> Option<(f64, Option<f64>)> {
        if let Some(until) = self.cooldown_until {
            let left = until - now;
            if left <= 0.0 {
                return None;
            }
            let total = self.cooldown_for.filter(|t| *t > 0.0).unwrap_or(left.max(1e-6));
            return Some(((left / total).clamp(0.0, 1.0), Some(left)));
        }
        self.cooldown.filter(|c| *c > 0.001).map(|c| (c.min(1.0), None))
    }

    /// The count as shown, "" for one or none.
    pub fn count_text(&self) -> String {
        match self.count {
            Some(n) if n > 1.0 => format!("{}", n as i64),
            _ => String::new(),
        }
    }
}

fn white() -> String {
    "#FFFFFF".into()
}
fn font() -> f64 {
    32.0
}
fn hundred() -> String {
    "100".into()
}

/// A number given as a number or as text ("100" or 100).
fn text_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Text(String),
        Number(f64),
    }
    Ok(match Either::deserialize(d)? {
        Either::Text(t) => t,
        Either::Number(n) => value_text(&serde_json::json!(n)),
    })
}

/// Where text sits in its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

impl Align {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One thing on screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Element {
    /// Name, for scripts (button clicks, `show_if`) and the editor.
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub anchor: Anchor,
    /// From the anchor, units (pixels of a 1080-high screen); x right,
    /// y down. The element's own matching point sits there: a
    /// bottom-right element's bottom-right corner.
    #[serde(default)]
    pub offset: [f64; 2],
    /// Width and height, units.
    pub size: [f64; 2],
    /// Text (text, button; bars show it over the bar). `{name}` is
    /// replaced by the player's value of that name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Text size, units (default 32).
    #[serde(default = "font")]
    pub font: f64,
    /// Where the text sits in the box: left, center (default) or right.
    #[serde(default, skip_serializing_if = "Align::is_default")]
    pub align: Align,
    /// Text colour, or the bar's fill, "#RRGGBB" or "#RRGGBBAA", or
    /// "{name}": the colour a value holds (scripts change it with
    /// game.ui_set, as "#RRGGBB"; white while it has none).
    #[serde(default = "white")]
    pub color: String,
    /// Box colour behind it (panels, buttons, bars' empty part); "{name}"
    /// takes it from a value too (none while it has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Slots: the value name of the item shown ([`SlotItem`]).
    /// Bars: the value name (or a number) that sets how full it is...
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// ...out of this (a value name or number, default 100). Inputs: how
    /// many letters they take.
    #[serde(default = "hundred", deserialize_with = "text_or_number")]
    pub max: String,
    /// Show only while this value is set and not 0, "" or "false".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub show_if: String,
    /// Slots: players can click it (`"ui_click"`), and the mouse points
    /// instead of looking while it shows. Buttons always can.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub click: bool,
    /// Slots: drawn at the mouse pointer (the stack a player carries).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
    /// Clicks on it stay on the screen instead of reaching the world
    /// behind it (games that take world clicks with a screen open,
    /// `game.set_pointer{world_clicks = true}`). Unset: panels, buttons,
    /// slots, bars and icons catch clicks; text catches them only on a
    /// background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch_clicks: Option<bool>,
    /// Inputs: grey text shown while the field is empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// Slots: the sunk edge (dark top and left, light bottom and right);
    /// `false` draws a flat box (dark, flat designs).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub frame: bool,
}

fn yes() -> bool {
    true
}
fn is_yes(b: &bool) -> bool {
    *b
}

/// Letters an input takes at most, whatever its `max` says.
pub const MAX_INPUT: usize = 1000;

/// A screen layout.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Layout {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Drawn in order (later on top).
    #[serde(default)]
    pub elements: Vec<Element>,
    /// Example values, for previews in the editor and for agents.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preview: BTreeMap<String, serde_json::Value>,
    /// The screen is written in the Glass language; `elements` is empty.
    #[serde(skip)]
    #[schemars(skip)]
    pub glass: Option<glass::Screen>,
}

/// An element placed on a screen of a given size, in pixels.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Placed {
    pub index: usize,
    pub id: String,
    pub kind: Kind,
    /// Left, top, width, height, pixels.
    pub rect: [f64; 4],
    /// Text with values filled in.
    pub text: String,
    /// Pixels.
    pub font: f64,
    pub align: Align,
    pub color: [u8; 4],
    pub background: Option<[u8; 4]>,
    /// Bars: how full, 0..1.
    pub fill: f64,
    /// Slots: what is in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<SlotItem>,
    /// Players can click it.
    pub click: bool,
    /// Drawn at the mouse pointer.
    pub follow: bool,
    /// Clicks on it do not reach the world behind ([`Element::catch_clicks`]).
    pub catches: bool,
    /// Inputs: shown while empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// Inputs: letters it takes at most (0 for other kinds).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub letters: usize,
    /// Slots: drawn with the sunk edge.
    pub frame: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The thing that can be clicked a controller goes to from the one with the
/// id `focus` (`way` None: stays, if it still shows). Without one: the
/// first that is not the way out.
pub fn steer(placed: &[Placed], focus: Option<&str>, way: Option<voxel_glass::Way>) -> Option<String> {
    let all: Vec<&Placed> = placed.iter().filter(|p| p.click && !p.follow).collect();
    let Some(here) = focus.and_then(|f| all.iter().find(|p| p.id == f)) else {
        return all.iter().find(|p| p.id != "close").or(all.first()).map(|p| p.id.clone());
    };
    let others: Vec<_> = all.iter().filter(|p| p.id != here.id).collect();
    let rects: Vec<_> = others.iter().map(|p| p.rect.map(|v| v as f32)).collect();
    let next = way.and_then(|w| voxel_glass::scene::nearest(here.rect.map(|v| v as f32), &rects, w));
    Some(next.map_or(here, |i| others[i]).id.clone())
}

/// The value name of "{name}" (a colour or picture taken from a value).
pub fn value_ref(s: &str) -> Option<&str> {
    let n = s.strip_prefix('{')?.strip_suffix('}')?;
    (!n.is_empty() && !n.contains(['{', '}'])).then_some(n)
}

/// A colour: "#RRGGBB", "#RRGGBBAA", or "{name}" for the colour the value
/// `name` holds.
pub fn colour_with(s: &str, values: &BTreeMap<String, serde_json::Value>) -> Option<[u8; 4]> {
    match value_ref(s) {
        Some(n) => colour(values.get(n)?.as_str()?),
        None => colour(s),
    }
}

/// "#RRGGBB" or "#RRGGBBAA".
pub fn colour(s: &str) -> Option<[u8; 4]> {
    let h = s.strip_prefix('#')?;
    let b = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        6 => Some([b(0)?, b(2)?, b(4)?, 255]),
        8 => Some([b(0)?, b(2)?, b(4)?, b(6)?]),
        _ => None,
    }
}

/// A value as text: strings as they are, whole numbers without ".0".
pub fn value_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            Some(f) => format!("{:.2}", f).trim_end_matches('0').trim_end_matches('.').to_string(),
            None => n.to_string(),
        },
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Replace `{name}` with values ("" when not set).
pub fn fill(text: &str, values: &BTreeMap<String, serde_json::Value>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        match rest[i + 1..].find('}') {
            Some(j) => {
                let name = &rest[i + 1..i + 1 + j];
                if let Some(v) = values.get(name) {
                    out.push_str(&value_text(v));
                }
                rest = &rest[i + 2 + j..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn number(s: &str, values: &BTreeMap<String, serde_json::Value>) -> Option<f64> {
    s.trim().parse::<f64>().ok().or_else(|| values.get(s.trim())?.as_f64())
}

fn truthy(v: Option<&serde_json::Value>) -> bool {
    match v {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(serde_json::Value::String(s)) => !s.is_empty() && s != "false",
        Some(_) => true,
    }
}

impl Element {
    /// Do clicks on it stay on the screen? ([`Self::catch_clicks`])
    pub fn catches_clicks(&self) -> bool {
        self.catch_clicks.unwrap_or(match self.kind {
            Kind::Text => self.background.is_some(),
            _ => true,
        })
    }

    /// Inputs: how many letters it takes (`max`, default 100, at most
    /// [`MAX_INPUT`]).
    pub fn letters(&self) -> usize {
        self.max
            .trim()
            .parse::<f64>()
            .map_or(100, |m| m.clamp(1.0, MAX_INPUT as f64) as usize)
    }

    /// Does it free the mouse while it shows (buttons, clickable slots,
    /// inputs)?
    pub fn takes_pointer(&self) -> bool {
        self.clickable() || self.kind == Kind::Input
    }

    /// Can players click it?
    pub fn clickable(&self) -> bool {
        self.kind == Kind::Button || (self.kind == Kind::Slot && self.click)
    }

    /// Its rectangle on a screen (left, top, width, height), pixels.
    pub fn rect(&self, width: f64, height: f64) -> [f64; 4] {
        let s = height / DESIGN_HEIGHT;
        let (fx, fy) = self.anchor.frac();
        let (w, h) = (self.size[0] * s, self.size[1] * s);
        let x = fx * width + self.offset[0] * s - fx * w;
        let y = fy * height + self.offset[1] * s - fy * h;
        [x, y, w, h]
    }

    /// The offset that puts its rectangle's top-left at (x, y) pixels.
    pub fn offset_for(&self, x: f64, y: f64, width: f64, height: f64) -> [f64; 2] {
        let s = height / DESIGN_HEIGHT;
        let (fx, fy) = self.anchor.frac();
        let (w, h) = (self.size[0] * s, self.size[1] * s);
        [(x - fx * width + fx * w) / s, (y - fy * height + fy * h) / s]
    }
}

impl Layout {
    /// The elements to draw on a `width` x `height` screen with these
    /// values, in drawing order.
    pub fn place(&self, width: f64, height: f64, values: &BTreeMap<String, serde_json::Value>) -> Vec<Placed> {
        if let Some(g) = &self.glass {
            return g.place(width, height, values);
        }
        let s = height / DESIGN_HEIGHT;
        let mut out = Vec::new();
        for (index, e) in self.elements.iter().enumerate() {
            if !e.show_if.is_empty() && !truthy(values.get(&e.show_if)) {
                continue;
            }
            let fill_frac = if e.kind == Kind::Bar {
                let v = number(&e.value, values).unwrap_or(0.0);
                let m = number(&e.max, values).unwrap_or(100.0);
                if m > 0.0 { (v / m).clamp(0.0, 1.0) } else { 0.0 }
            } else {
                0.0
            };
            out.push(Placed {
                index,
                id: e.id.clone(),
                kind: e.kind,
                rect: e.rect(width, height),
                text: fill(&e.text, values),
                font: e.font * s,
                align: e.align,
                color: colour_with(&e.color, values).unwrap_or([255; 4]),
                background: e.background.as_deref().and_then(|b| colour_with(b, values)),
                fill: fill_frac,
                item: (e.kind == Kind::Slot).then(|| SlotItem::read(values.get(&e.value))),
                click: e.clickable(),
                follow: e.kind == Kind::Slot && e.follow,
                catches: e.catches_clicks(),
                hint: if e.kind == Kind::Input { e.hint.clone() } else { String::new() },
                letters: if e.kind == Kind::Input { e.letters() } else { 0 },
                frame: e.frame,
            });
        }
        out
    }

    /// The button or clickable slot under a point (pixels), topmost first.
    pub fn button_at(&self, x: f64, y: f64, width: f64, height: f64, values: &BTreeMap<String, serde_json::Value>) -> Option<String> {
        self.place(width, height, values)
            .into_iter()
            .rev()
            .find(|p| p.click && !p.follow && x >= p.rect[0] && y >= p.rect[1] && x < p.rect[0] + p.rect[2] && y < p.rect[1] + p.rect[3])
            .map(|p| p.id)
    }

    /// What is under a point (pixels): the topmost element there (not one
    /// that follows the pointer), and whether any element there catches
    /// clicks, so they do not reach the world behind.
    pub fn under(&self, x: f64, y: f64, width: f64, height: f64, values: &BTreeMap<String, serde_json::Value>) -> (Option<String>, bool) {
        let mut top = None;
        let mut catches = false;
        for p in self.place(width, height, values).into_iter().rev() {
            if p.follow || x < p.rect[0] || y < p.rect[1] || x >= p.rect[0] + p.rect[2] || y >= p.rect[1] + p.rect[3] {
                continue;
            }
            if top.is_none() {
                top = Some(p.id.clone());
            }
            catches |= p.catches;
        }
        (top, catches)
    }

    /// Problems, each with the field it is about.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if self.elements.len() > MAX_ELEMENTS {
            out.push(("elements".into(), format!("at most {MAX_ELEMENTS} elements")));
        }
        let mut ids = std::collections::HashSet::new();
        for (i, e) in self.elements.iter().enumerate() {
            let f = |n: &str| format!("elements[{i}].{n}");
            if e.id.is_empty() || e.id.len() > 64 || !e.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                out.push((f("id"), "1 to 64 letters, digits, '_' or '-'".into()));
            } else if !ids.insert(e.id.as_str()) {
                out.push((f("id"), format!("'{}' is used twice", e.id)));
            }
            if !e.size.iter().all(|v| v.is_finite() && *v > 0.0 && *v <= 4000.0) {
                out.push((f("size"), "width and height from 0 to 4000 units".into()));
            }
            if !e.offset.iter().all(|v| v.is_finite() && v.abs() <= 4000.0) {
                out.push((f("offset"), "-4000 to 4000 units".into()));
            }
            if !(4.0..=300.0).contains(&e.font) {
                out.push((f("font"), "4 to 300 units".into()));
            }
            if e.text.chars().count() > MAX_TEXT {
                out.push((f("text"), format!("at most {MAX_TEXT} characters")));
            }
            if colour(&e.color).is_none() && value_ref(&e.color).is_none() {
                out.push((f("color"), "\"#RRGGBB\", \"#RRGGBBAA\" or \"{value name}\"".into()));
            }
            if e.background
                .as_deref()
                .is_some_and(|b| colour(b).is_none() && value_ref(b).is_none())
            {
                out.push((f("background"), "\"#RRGGBB\", \"#RRGGBBAA\" or \"{value name}\"".into()));
            }
            if e.kind == Kind::Bar && e.value.is_empty() {
                out.push((f("value"), "a bar needs a value name (or number) to fill from".into()));
            }
            if e.kind == Kind::Slot && e.value.is_empty() {
                out.push((f("value"), "a slot needs the name of the value that holds its item".into()));
            }
            if e.kind == Kind::Input && e.max.trim().parse::<f64>().map_or(true, |m| !(1.0..=MAX_INPUT as f64).contains(&m)) {
                out.push((f("max"), format!("an input's max is how many letters it takes: 1 to {MAX_INPUT}")));
            }
            if e.hint.chars().count() > MAX_TEXT {
                out.push((f("hint"), format!("at most {MAX_TEXT} characters")));
            }
        }
        out
    }

    /// Letters its texts and hints (and the string values given) show
    /// as empty boxes: "'title': ←, ✓" for each element with some. `own`
    /// are the project's fonts.
    pub fn missing_letters(&self, values: &BTreeMap<String, serde_json::Value>, own: &[Vec<u8>]) -> Vec<String> {
        let mut out = Vec::new();
        for e in &self.elements {
            if matches!(e.kind, Kind::Panel | Kind::Icon) {
                continue;
            }
            let text = format!("{} {}", fill(&e.text, values), e.hint);
            let m = fonts::missing(&text, own);
            if !m.is_empty() {
                let list: Vec<String> = m.iter().map(|c| format!("{c} (U+{:04X})", *c as u32)).collect();
                out.push(format!("'{}': {}", e.id, list.join(", ")));
            }
        }
        out
    }

    /// Value names its text (`{name}`), bars and `show_if` use, sorted.
    pub fn value_names(&self) -> Vec<String> {
        if let Some(g) = &self.glass {
            return g.glass.values();
        }
        let mut v = std::collections::BTreeSet::new();
        for e in &self.elements {
            let mut rest = e.text.as_str();
            while let Some(i) = rest.find('{') {
                let Some(j) = rest[i..].find('}') else { break };
                v.insert(rest[i + 1..i + j].to_string());
                rest = &rest[i + j + 1..];
            }
            for c in std::iter::once(&e.color).chain(e.background.as_ref()) {
                if let Some(n) = value_ref(c) {
                    v.insert(n.to_string());
                }
            }
            for n in [&e.value, &e.max, &e.show_if] {
                if !n.trim().is_empty() && n.trim().parse::<f64>().is_err() {
                    v.insert(n.trim().to_string());
                }
            }
        }
        v.into_iter().collect()
    }

    /// A new element of `kind`, placed in the middle, with a free id.
    pub fn add(&mut self, kind: Kind) -> usize {
        let base = match kind {
            Kind::Text => "text",
            Kind::Panel => "panel",
            Kind::Bar => "bar",
            Kind::Button => "button",
            Kind::Slot => "slot",
            Kind::Icon => "icon",
            Kind::Input => "input",
        };
        let mut n = 1;
        while self.elements.iter().any(|e| e.id == format!("{base}{n}")) {
            n += 1;
        }
        let (size, text, bg, value) = match kind {
            Kind::Text => ([400.0, 60.0], "Text", None, ""),
            Kind::Panel => ([500.0, 300.0], "", Some("#00000099"), ""),
            Kind::Bar => ([400.0, 36.0], "{health}", Some("#00000099"), "health"),
            Kind::Button => ([300.0, 80.0], "Play", Some("#2B5D8CE6"), ""),
            Kind::Slot => ([72.0, 72.0], "", Some("#00000080"), "item"),
            Kind::Icon => ([96.0, 96.0], "{held}", Some("#00000066"), ""),
            Kind::Input => ([420.0, 64.0], "", Some("#000000B0"), ""),
        };
        self.elements.push(Element {
            id: format!("{base}{n}"),
            kind,
            anchor: Anchor::Center,
            offset: [0.0, 0.0],
            size,
            text: text.into(),
            font: 32.0,
            align: Default::default(),
            color: if kind == Kind::Bar { "#D83A3A".into() } else { white() },
            background: bg.map(String::from),
            value: value.into(),
            max: hundred(),
            show_if: String::new(),
            click: false,
            follow: false,
            catch_clicks: None,
            hint: if kind == Kind::Input { "Type here".into() } else { String::new() },
            frame: true,
        });
        self.elements.len() - 1
    }
}

pub fn parse(text: &str) -> Result<Layout, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

pub fn to_text(l: &Layout) -> Result<String, String> {
    toml::to_string(l).map_err(|e| e.to_string())
}

/// The name of the inventory and quest log screen.
pub const INVENTORY: &str = "inventory";

/// The name of the conversation box (`game.talk`).
pub const DIALOGUE: &str = "dialogue";

/// The engine's own screens and the ready Glass screen each one is. A
/// project's `assets/ui/<name>.glass` (or `.toml`) replaces one.
pub const BUILTIN: &[(&str, &str)] = &[(INVENTORY, "bag"), (DIALOGUE, "dialogue")];

/// The Glass text of one of the engine's own screens, in a look.
pub fn builtin(name: &str, look: &str) -> Option<String> {
    let (_, ready) = BUILTIN.iter().find(|b| b.0 == name)?;
    // Line by line: a checkout on Windows can end the lines with \r\n.
    let line = |l: &str| match l.starts_with("look ") {
        true => format!("look {look}\n"),
        false => format!("{l}\n"),
    };
    Some(voxel_glass::ready_screen(ready)?.lines().map(line).collect())
}

/// A starting HUD: health bar, score, a message line.
pub fn example() -> Layout {
    let el = |id: &str, kind: Kind, anchor: Anchor, offset: [f64; 2], size: [f64; 2], text: &str| Element {
        id: id.into(),
        kind,
        anchor,
        offset,
        size,
        text: text.into(),
        font: 32.0,
        align: Default::default(),
        color: white(),
        background: None,
        value: String::new(),
        max: hundred(),
        show_if: String::new(),
        click: false,
        follow: false,
        catch_clicks: None,
        hint: String::new(),
        frame: true,
    };
    let mut health = el(
        "health",
        Kind::Bar,
        Anchor::BottomLeft,
        [40.0, -40.0],
        [420.0, 40.0],
        "{health} / 100",
    );
    health.value = "health".into();
    health.color = "#D83A3A".into();
    health.background = Some("#000000A0".into());
    health.font = 26.0;
    let mut score = el(
        "score",
        Kind::Text,
        Anchor::TopRight,
        [-40.0, 30.0],
        [400.0, 60.0],
        "Score: {score}",
    );
    score.font = 40.0;
    let mut msg = el("message", Kind::Text, Anchor::Center, [0.0, -250.0], [1200.0, 80.0], "{message}");
    msg.font = 48.0;
    msg.color = "#FFE27A".into();
    msg.show_if = "message".into();
    Layout {
        glass: None,
        description: "health, score and a message line".into(),
        elements: vec![health, score, msg],
        preview: BTreeMap::from([
            ("health".into(), serde_json::json!(72)),
            ("score".into(), serde_json::json!(1250)),
            ("message".into(), serde_json::json!("Find the key!")),
        ]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_keep_elements_at_their_edges_and_scale_with_height() {
        let l = example();
        let v = l.preview.clone();
        let p = l.place(1920.0, 1080.0, &v);
        // Health bar: bottom-left corner 40 units in from the corner.
        assert_eq!(p[0].rect, [40.0, 1080.0 - 40.0 - 40.0, 420.0, 40.0]);
        assert!((p[0].fill - 0.72).abs() < 1e-9);
        assert_eq!(p[0].text, "72 / 100");
        // Score: top-right.
        assert_eq!(p[1].rect, [1920.0 - 40.0 - 400.0, 30.0, 400.0, 60.0]);
        assert_eq!(p[1].text, "Score: 1250");
        // Half the height: everything half size, still at the corner.
        let q = l.place(1000.0, 540.0, &v);
        assert_eq!(q[1].rect, [1000.0 - 20.0 - 200.0, 15.0, 200.0, 30.0]);
        assert_eq!(q[1].font, 20.0);
        // The message hides without its value.
        let mut v2 = v.clone();
        v2.remove("message");
        assert_eq!(l.place(1920.0, 1080.0, &v2).len(), 2);
    }

    #[test]
    fn offsets_round_trip_and_buttons_are_found() {
        let mut l = Layout::default();
        let i = l.add(Kind::Button);
        l.elements[i].anchor = Anchor::BottomRight;
        let e = &l.elements[i];
        let o = e.offset_for(1500.0, 800.0, 1920.0, 1080.0);
        let mut e2 = e.clone();
        e2.offset = o;
        let r = e2.rect(1920.0, 1080.0);
        assert!((r[0] - 1500.0).abs() < 1e-9 && (r[1] - 800.0).abs() < 1e-9);
        l.elements[i] = e2;
        let v = BTreeMap::new();
        assert_eq!(l.button_at(1510.0, 810.0, 1920.0, 1080.0, &v).as_deref(), Some("button1"));
        assert_eq!(l.button_at(10.0, 10.0, 1920.0, 1080.0, &v), None);
        assert_eq!(l.add(Kind::Button), 1);
        assert_eq!(l.elements[1].id, "button2");
    }

    #[test]
    fn panels_catch_clicks_and_bare_text_lets_them_through() {
        let mut l = Layout::default();
        let p = l.add(Kind::Panel);
        let t = l.add(Kind::Text);
        let v = BTreeMap::new();
        // Both are centred: the text lies over the panel.
        assert_eq!(l.under(960.0, 540.0, 1920.0, 1080.0, &v), (Some(l.elements[t].id.clone()), true));
        assert_eq!(l.under(5.0, 5.0, 1920.0, 1080.0, &v), (None, false));
        l.elements[p].catch_clicks = Some(false);
        assert!(!l.under(960.0, 540.0, 1920.0, 1080.0, &v).1);
        l.elements[t].background = Some("#000000".into());
        assert!(l.under(960.0, 540.0, 1920.0, 1080.0, &v).1);
    }

    #[test]
    fn slots_show_items_and_take_clicks_when_asked() {
        let mut l = Layout::default();
        let i = l.add(Kind::Slot);
        assert!(l.problems().is_empty());
        let mut v = BTreeMap::from([("item".to_string(), serde_json::json!("pick"))]);
        let at = |l: &Layout, v: &BTreeMap<_, _>| l.place(1920.0, 1080.0, v).remove(0);
        assert_eq!(at(&l, &v).item.unwrap().icon, "pick");
        v.insert("item".into(), serde_json::json!({"icon": "dirt", "count": 12, "on": true}));
        let it = at(&l, &v).item.unwrap();
        assert_eq!((it.count_text().as_str(), it.on, it.left), ("12", true, None));
        // A hotbar shows items without taking the mouse.
        assert_eq!(l.button_at(960.0, 540.0, 1920.0, 1080.0, &v), None);
        l.elements[i].click = true;
        assert_eq!(l.button_at(960.0, 540.0, 1920.0, 1080.0, &v).as_deref(), Some("slot1"));
        // The carried stack never blocks what is under it.
        l.elements[i].follow = true;
        assert_eq!(l.button_at(960.0, 540.0, 1920.0, 1080.0, &v), None);
        v.remove("item");
        assert_eq!(at(&l, &v).item, Some(SlotItem::default()));
        l.elements[i].value.clear();
        assert_eq!(l.problems()[0].0, "elements[0].value");
    }

    #[test]
    fn built_in_screens_are_sound() {
        for (name, _) in BUILTIN {
            for look in ["plain", "parchment"] {
                let text = builtin(name, look).unwrap_or_else(|| panic!("{name}"));
                assert!(text.contains(&format!("\nlook {look}\n")), "{name}: {look}");
                glass::read(&text, &|_| None, glass::fonts(&[])).unwrap_or_else(|e| panic!("{name}: {e}"));
            }
        }
        assert!(builtin("nope", "plain").is_none());
    }

    #[test]
    fn problems_and_text() {
        let mut l = example();
        l.elements[1].id = "health".into();
        l.elements[2].color = "red".into();
        let p: Vec<String> = l.problems().into_iter().map(|p| p.0).collect();
        assert_eq!(p, ["elements[1].id", "elements[2].color"]);
        let e = example();
        assert_eq!(parse(&to_text(&e).unwrap()).unwrap(), e);
        assert_eq!(
            fill("{a}/{b}/{c", &BTreeMap::from([("a".into(), serde_json::json!(1.5))])),
            "1.5//{c"
        );
        assert_eq!(colour("#10203040"), Some([16, 32, 48, 64]));
        assert_eq!(example().value_names(), ["health", "message", "score"]);
    }

    #[test]
    fn colours_and_icons_from_values() {
        let mut l = Layout::default();
        let i = l.add(Kind::Icon);
        l.elements[i].text = "{slot1}".into();
        l.elements[i].background = Some("{slot1_bg}".into());
        assert!(l.problems().is_empty(), "{:?}", l.problems());
        assert_eq!(l.value_names(), ["slot1", "slot1_bg"]);
        let v = BTreeMap::from([
            ("slot1".to_string(), serde_json::json!("pickaxe")),
            ("slot1_bg".to_string(), serde_json::json!("#FFCC00")),
        ]);
        let p = &l.place(1920.0, 1080.0, &v)[0];
        assert_eq!(
            (p.kind, p.text.as_str(), p.background),
            (Kind::Icon, "pickaxe", Some([255, 204, 0, 255]))
        );
        let p = &l.place(1920.0, 1080.0, &BTreeMap::new())[0];
        assert_eq!((p.text.as_str(), p.background), ("", None), "no value: no picture, no box");
        l.elements[i].color = "{".into();
        assert_eq!(l.problems()[0].0, "elements[0].color");
    }
}
