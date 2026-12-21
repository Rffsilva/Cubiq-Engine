//! Marks scripts put over the world for players to see: name labels on
//! entities, rising text (damage numbers), beams between two points or
//! entities, rings on the ground, and particle effects that follow an
//! entity. The server keeps them and sends the list when it changes;
//! clients draw them over the view and bots read them as text.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_sim::{EntityId, Sim, TICK_HZ};

use crate::proto::EffectCue;

/// Most marks at once in a game.
pub const MAX_MARKS: usize = 256;
/// Most effects following entities at once.
pub const MAX_FOLLOWS: usize = 64;

/// Where a mark is: a place, or an entity (and a place relative to it,
/// metres above its feet).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Anchor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// The place, or the offset from the entity.
    pub pos: [f64; 3],
    /// On an entity: more offset that turns with it, metres to its right,
    /// up and ahead of where it faces (a hand, a gun barrel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<[f64; 3]>,
}

impl Anchor {
    pub fn at(pos: DVec3) -> Self {
        Self {
            entity: None,
            pos: pos.to_array(),
            facing: None,
        }
    }

    pub fn on(id: u32, offset: DVec3) -> Self {
        Self {
            entity: Some(id),
            pos: offset.to_array(),
            facing: None,
        }
    }

    /// The place now, given where entities are and which way they face
    /// (feet, yaw in degrees; None: the entity is gone).
    pub fn resolve(&self, entity: impl Fn(u32) -> Option<(DVec3, f64)>) -> Option<DVec3> {
        let p = DVec3::from_array(self.pos);
        match self.entity {
            Some(id) => entity(id).map(|(e, yaw)| {
                let turned = self.facing.map_or(DVec3::ZERO, |[r, u, f]| {
                    let (s, c) = yaw.to_radians().sin_cos();
                    DVec3::new(-s, 0.0, c) * r + DVec3::Y * u + DVec3::new(c, 0.0, s) * f
                });
                e + p + turned
            }),
            None => Some(p),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    /// A name tag that stays over an entity.
    Label,
    /// Text that rises and fades (damage numbers, "+5").
    Text,
    /// A line from `at` to `to`.
    Beam,
    /// A circle on the ground round `at`, `radius` metres (growing to
    /// `to_radius`).
    Ring,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mark {
    pub id: u32,
    pub kind: MarkKind,
    pub at: Anchor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Anchor>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// "#rrggbb" or "#rrggbbaa".
    pub color: String,
    /// Text height or line width, in pixels at 1080 lines.
    pub size: f32,
    #[serde(default)]
    pub radius: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_radius: Option<f64>,
    /// Metres per second the text rises.
    #[serde(default)]
    pub rise: f64,
    /// Server tick it started on.
    pub start: u64,
    /// How long it shows; 0: until a script removes it.
    #[serde(default)]
    pub seconds: f64,
    /// Only this player sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<u32>,
}

impl Mark {
    /// How far through its life it is at `time` seconds of server time,
    /// 0 to 1 (always 0 for marks that stay).
    pub fn age(&self, time: f64) -> f64 {
        if self.seconds <= 0.0 {
            return 0.0;
        }
        ((time - self.start as f64 / TICK_HZ as f64) / self.seconds).clamp(0.0, 1.0)
    }

    fn ended(&self, tick: u64) -> bool {
        self.seconds > 0.0 && tick as f64 > self.start as f64 + self.seconds * TICK_HZ as f64
    }

    /// One line for bots and logs: `label "Ana" on 12`, `text "-5" at ...`.
    pub fn describe(&self) -> String {
        let at = match self.at.entity {
            Some(id) => format!("on {id}"),
            None => format!("at [{:.1}, {:.1}, {:.1}]", self.at.pos[0], self.at.pos[1], self.at.pos[2]),
        };
        let kind = match self.kind {
            MarkKind::Label => "label",
            MarkKind::Text => "text",
            MarkKind::Beam => "beam",
            MarkKind::Ring => "ring",
        };
        let mut s = format!("{kind} {at}");
        if !self.text.is_empty() {
            s = format!("{kind} \"{}\" {at}", self.text);
        }
        if let Some(to) = &self.to {
            match to.entity {
                Some(id) => s.push_str(&format!(" to {id}")),
                None => s.push_str(&format!(" to [{:.1}, {:.1}, {:.1}]", to.pos[0], to.pos[1], to.pos[2])),
            }
        }
        if self.kind == MarkKind::Ring {
            s.push_str(&format!(" radius {:.1}", self.radius));
            if let Some(r) = self.to_radius {
                s.push_str(&format!(" growing to {r:.1}"));
            }
        }
        // Colour often carries the meaning (a red ring warns), so bots get
        // it in words and exactly.
        if let Some(c) = parse_color(&self.color) {
            s.push_str(&format!(" {} {}", color_name([c[0], c[1], c[2]]), self.color));
        }
        if self.seconds > 0.0 {
            s.push_str(&format!(" for {:.1} s", self.seconds));
        }
        s
    }
}

/// A particle effect shown again and again where an entity is.
#[derive(Clone, Debug)]
pub struct Follow {
    pub id: u32,
    pub cue: EffectCue,
    pub entity: u32,
    pub offset: DVec3,
    pub every: u64,
    pub next: u64,
    pub until: u64,
    pub only: Option<u32>,
}

/// The marks of a game and a count of changes (clients get the list again
/// when it changed).
#[derive(Clone, Debug, Default)]
pub struct Marks {
    pub list: Vec<Mark>,
    pub follows: Vec<Follow>,
    pub changes: u64,
    next_id: u32,
}

/// A colour as "#rrggbb" or "#rrggbbaa" (also "rrggbb"), or None.
/// A plain name for a colour: red, orange, yellow, green, cyan, blue,
/// purple, pink, brown, white, grey or black (dark/light in front when it
/// helps).
pub fn color_name(rgb: [u8; 3]) -> String {
    let [r, g, b] = rgb.map(|c| c as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let sat = if max > 0.0 { d / max } else { 0.0 };
    if max < 0.15 {
        return "black".into();
    }
    if sat < 0.2 {
        return match max {
            v if v > 0.85 => "white",
            v if v > 0.35 => "grey",
            _ => "dark grey",
        }
        .into();
    }
    let hue = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let name = match hue {
        h if !(15.0..345.0).contains(&h) => "red",
        h if h < 40.0 => {
            if max < 0.6 {
                "brown"
            } else {
                "orange"
            }
        }
        h if h < 70.0 => "yellow",
        h if h < 160.0 => "green",
        h if h < 200.0 => "cyan",
        h if h < 260.0 => "blue",
        h if h < 290.0 => "purple",
        _ => "pink",
    };
    if max < 0.45 && name != "brown" {
        format!("dark {name}")
    } else if sat < 0.45 && max > 0.8 {
        format!("light {name}")
    } else {
        name.into()
    }
}

pub fn parse_color(s: &str) -> Option<[u8; 4]> {
    let h = s.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

impl Marks {
    fn new_id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    /// Add a mark (its id is set here). Err when there are too many.
    pub fn add(&mut self, mut m: Mark) -> Result<u32, String> {
        if m.kind == MarkKind::Label
            && let Some(e) = m.at.entity
        {
            // One label per entity (and player who sees it): a new one
            // replaces it.
            self.list
                .retain(|o| !(o.kind == MarkKind::Label && o.at.entity == Some(e) && o.only == m.only));
        }
        if self.list.len() >= MAX_MARKS {
            return Err(format!(
                "at most {MAX_MARKS} marks at once (remove some with game.unmark, or give seconds)"
            ));
        }
        m.id = self.new_id();
        let id = m.id;
        self.list.push(m);
        self.changes += 1;
        Ok(id)
    }

    /// Remove the label on an entity.
    pub fn unlabel(&mut self, entity: u32, only: Option<u32>) {
        let n = self.list.len();
        self.list
            .retain(|o| !(o.kind == MarkKind::Label && o.at.entity == Some(entity) && o.only == only));
        if self.list.len() != n {
            self.changes += 1;
        }
    }

    pub fn follow(&mut self, mut f: Follow) -> Result<u32, String> {
        if self.follows.len() >= MAX_FOLLOWS {
            return Err(format!("at most {MAX_FOLLOWS} following effects at once"));
        }
        f.id = self.new_id();
        let id = f.id;
        self.follows.push(f);
        Ok(id)
    }

    /// Remove a mark or a following effect by id. False: none had it.
    pub fn remove(&mut self, id: u32) -> bool {
        let (n, f) = (self.list.len(), self.follows.len());
        self.list.retain(|m| m.id != id);
        self.follows.retain(|m| m.id != id);
        if self.list.len() != n {
            self.changes += 1;
        }
        self.list.len() != n || self.follows.len() != f
    }

    /// One tick: forget ended marks and those on entities that are gone;
    /// returns the effects to show now (and who sees them).
    pub fn step(&mut self, sim: &Sim) -> Vec<(EffectCue, Option<EntityId>)> {
        let tick = sim.tick;
        let alive = |id: Option<u32>| id.is_none_or(|i| sim.entities.contains_key(&EntityId(i)));
        let n = self.list.len();
        self.list
            .retain(|m| !m.ended(tick) && alive(m.at.entity) && alive(m.to.and_then(|t| t.entity)));
        if self.list.len() != n {
            self.changes += 1;
        }
        self.follows
            .retain(|f| tick <= f.until && sim.entities.contains_key(&EntityId(f.entity)));
        let mut out = Vec::new();
        for f in &mut self.follows {
            if tick < f.next {
                continue;
            }
            f.next = tick + f.every.max(1);
            if let Some(e) = sim.entities.get(&EntityId(f.entity)) {
                let mut cue = f.cue.clone();
                cue.pos = (e.pos() + f.offset).to_array();
                out.push((cue, f.only.map(EntityId)));
            }
        }
        out
    }

    /// The marks a player sees.
    pub fn for_player(&self, entity: EntityId) -> Vec<Mark> {
        self.list.iter().filter(|m| m.only.is_none_or(|o| o == entity.0)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(parse_color("#ff8000"), Some([255, 128, 0, 255]));
        assert_eq!(parse_color("ff800080"), Some([255, 128, 0, 128]));
        assert_eq!(parse_color("red"), None);
        let name = |h: &str| {
            let c = parse_color(h).unwrap();
            color_name([c[0], c[1], c[2]])
        };
        assert_eq!(name("#ff0000"), "red");
        assert_eq!(name("#ff3030"), "red");
        assert_eq!(name("#ff8000"), "orange");
        assert_eq!(name("#ffff00"), "yellow");
        assert_eq!(name("#00c000"), "green");
        assert_eq!(name("#2060ff"), "blue");
        assert_eq!(name("#a020f0"), "purple");
        assert_eq!(name("#ffffff"), "white");
        assert_eq!(name("#101010"), "black");
        assert_eq!(name("#ffa0a0"), "light red");
    }

    #[test]
    fn rings_say_their_colour() {
        let ring = Mark {
            id: 1,
            kind: MarkKind::Ring,
            at: Anchor::at(DVec3::new(1.0, 0.0, 2.0)),
            to: None,
            text: String::new(),
            color: "#ff2020".into(),
            size: 4.0,
            radius: 3.0,
            to_radius: Some(6.0),
            rise: 0.0,
            start: 0,
            seconds: 2.0,
            only: None,
        };
        assert_eq!(
            ring.describe(),
            "ring at [1.0, 0.0, 2.0] radius 3.0 growing to 6.0 red #ff2020 for 2.0 s"
        );
    }

    #[test]
    fn labels_replace_and_marks_end() {
        let mut m = Marks::default();
        let mark = |kind, seconds| Mark {
            id: 0,
            kind,
            at: Anchor::on(7, DVec3::Y * 2.0),
            to: None,
            text: "Ana".into(),
            color: "#ffffff".into(),
            size: 14.0,
            radius: 0.0,
            to_radius: None,
            rise: 0.0,
            start: 0,
            seconds,
            only: None,
        };
        m.add(mark(MarkKind::Label, 0.0)).unwrap();
        m.add(mark(MarkKind::Label, 0.0)).unwrap();
        assert_eq!(m.list.len(), 1, "one label per entity");
        let t = m.add(mark(MarkKind::Text, 1.0)).unwrap();
        assert!(m.list[1].describe().starts_with("text \"Ana\" on 7"));
        assert!(m.list[1].ended(TICK_HZ as u64 + 1));
        assert!(m.remove(t));
        assert!(!m.remove(t));
        m.unlabel(7, None);
        assert!(m.list.is_empty());
    }
}
