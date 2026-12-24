//! How a figure is drawn, apart from what it does: in the body of another
//! rig, with another face, bent or stretched for a moment, and with held
//! drawings, some a second. Scripts set it (`game.set_model`, `game.bend`,
//! `game.smear`, `game.drawn`); the pose of its clips, its hits and what it
//! carries stay as they are.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DT;
use crate::acting::ease;

/// Parts bent, and stretches told of, at once.
pub const MAX_BENDS: usize = 32;
pub const MAX_SMEARS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Drawn {
    /// The rig whose parts are drawn on its joints (none: its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Parts drawn from other rigs: a face. Part -> rig.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bends: Vec<Bend>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smears: Vec<Smear>,
    /// Drawings a second (none: a new one for every picture).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
}

/// A part turned, shifted and sized on top of its clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Shape {
    /// Degrees about x, y and z, as in a clip's keys.
    pub turn: [f64; 3],
    /// Metres.
    pub shift: [f64; 3],
    /// Along its own axes, with all that hangs from it (1: as it is).
    pub size: [f64; 3],
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            turn: [0.0; 3],
            shift: [0.0; 3],
            size: [1.0; 3],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bend {
    pub part: String,
    pub from: Shape,
    pub to: Shape,
    pub since: u64,
    /// Seconds from one to the other.
    pub fade: f64,
}

impl Bend {
    pub fn at(&self, time: f64) -> Shape {
        let w = ease(time - self.since as f64 * DT + 1e-9, self.fade);
        let mix = |a: [f64; 3], b: [f64; 3]| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w);
        Shape {
            turn: mix(self.from.turn, self.to.turn),
            shift: mix(self.from.shift, self.to.shift),
            size: mix(self.from.size, self.to.size),
        }
    }
}

/// Squashed or stretched for a picture or two.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Smear {
    /// The part, with all that hangs from it (none: the whole figure).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Which way, in the figure's own frame (it faces +x); of length 1.
    pub along: [f64; 3],
    /// Times as long that way (below 1: squashed). It gets thinner or
    /// thicker the other ways, so that it stays as big as it was.
    pub by: f64,
    pub since: u64,
    pub seconds: f64,
}

impl Smear {
    /// `rate`: drawings a second; it is in one of them at least.
    pub fn shows(&self, time: f64, rate: Option<f64>) -> bool {
        let s = time - self.since as f64 * DT;
        (-1e-6..self.lasts(rate) - 1e-6).contains(&s)
    }

    fn lasts(&self, rate: Option<f64>) -> f64 {
        rate.map_or(self.seconds, |r| self.seconds.max(1.0 / r))
    }
}

impl Drawn {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The moment of the drawing that shows at `time`.
    pub fn moment(&self, time: f64) -> f64 {
        match self.rate {
            Some(r) => (time * r + 1e-6).floor() / r,
            None => time,
        }
    }

    pub fn bend(&mut self, part: &str, to: Shape, fade: f64, tick: u64) {
        let old = self.bends.iter().position(|b| b.part == part).map(|i| self.bends.remove(i));
        let from = old.map_or_else(Shape::default, |b| b.at(tick as f64 * DT));
        self.bends.push(Bend {
            part: part.into(),
            from,
            to,
            since: tick,
            fade,
        });
    }

    /// Forgets what is over.
    pub fn tidy(&mut self, tick: u64) {
        // A held drawing shows the past.
        let now = self.moment(tick as f64 * DT);
        let rate = self.rate;
        let over = |since: u64, takes: f64| now > since as f64 * DT + takes;
        self.bends.retain(|b| b.to != Shape::default() || !over(b.since, b.fade));
        self.smears.retain(|s| !over(s.since, s.lasts(rate)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_are_held_and_bends_go_on_from_where_they_are() {
        let mut d = Drawn {
            rate: Some(12.0),
            ..Default::default()
        };
        // Five pictures in a row at 60 a second.
        for n in 0..24 {
            let of = |k: i32| d.moment((n * 5 + k) as f64 / 60.0);
            assert!((0..5).all(|k| of(k) == of(0)) && of(5) > of(0));
        }
        let shut = Shape {
            size: [1.0, 0.1, 1.0],
            ..Default::default()
        };
        d.bend("eyes", shut, 0.2, 0);
        assert!((d.bends[0].at(0.1).size[1] - 0.55).abs() < 1e-6);
        d.bend("eyes", Shape::default(), 0.2, 3);
        assert!((d.bends[0].at(0.1).size[1] - 0.55).abs() < 1e-6);
        d.tidy(6);
        assert_eq!(d.bends.len(), 1);
        d.tidy(20);
        assert!(d.bends.is_empty() && !d.is_empty());
    }
}
