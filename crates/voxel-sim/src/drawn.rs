//! How a figure is drawn, apart from what it does: in the body of another
//! rig, with another face, bent or stretched for a moment, and with held
//! drawings, some a second. Scripts set it (`game.set_model`, `game.bend`,
//! `game.smear`, `game.drawn`); the pose of its clips, its hits and what it
//! carries stay as they are.

use std::collections::BTreeMap;

use glam::DVec3;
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
    /// How a whole figure with a physics body leans: its turn (x, y, z, w)
    /// about its `pos`, in its own frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean: Option<[f64; 4]>,
    /// Parts that physics turns: wheels, the limbs of a ragdoll.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limbs: Vec<Limb>,
    /// Models that move on it: the wheels of a vehicle without a rig.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<Extra>,
    /// Ropes and springs from it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ropes: Vec<RopeView>,
    /// Its limbs hang limp: its clips do not move it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limp: Option<Limpness>,
}

/// How a limp figure is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Limpness {
    /// It gets up: game time that began, seconds, and how long it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<[f64; 2]>,
}

impl Limpness {
    /// The share of its clips in its pose at a game time.
    pub fn clips(&self, time: f64) -> f64 {
        self.up.map_or(0.0, |[from, takes]| ease(time - from, takes))
    }
}

/// A part of a rig as physics has it, in place of its clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Limb {
    pub part: String,
    /// Its turn (x, y, z, w) against the part it hangs from.
    pub turn: [f64; 4],
    /// Metres from its joint.
    #[serde(default, skip_serializing_if = "at_rest")]
    pub shift: [f64; 3],
    /// Turned on top of that about its own `z`, degrees: how far a wheel
    /// has rolled. Counts on past 360.
    #[serde(default, skip_serializing_if = "not_rolled")]
    pub roll: f64,
}

/// A model drawn on a thing, in its frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Extra {
    pub model: String,
    /// Metres from the thing's `pos` to the middle of the model.
    pub at: [f64; 3],
    pub turn: [f64; 4],
    /// As for [`Limb::roll`].
    #[serde(default, skip_serializing_if = "not_rolled")]
    pub roll: f64,
    /// Times the model's size.
    pub scale: f64,
}

/// A rope between two points, as it is drawn: it hangs when it is slack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RopeView {
    /// Its ends, metres from the `pos` of the thing it is on, in the
    /// world's axes.
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub length: f64,
    pub thick: f64,
    /// A material.
    pub made_of: String,
}

fn at_rest(v: &[f64; 3]) -> bool {
    *v == [0.0; 3]
}

fn not_rolled(v: &f64) -> bool {
    *v == 0.0
}

/// Between two turns, the short way.
fn mix_turn(a: [f64; 4], b: [f64; 4], w: f64) -> [f64; 4] {
    let same = a.iter().zip(&b).map(|(a, b)| a * b).sum::<f64>();
    let s = if same < 0.0 { -1.0 } else { 1.0 };
    let q: [f64; 4] = std::array::from_fn(|i| a[i] + (b[i] * s - a[i]) * w);
    let l = q.iter().map(|c| c * c).sum::<f64>().sqrt();
    if l > 1e-9 { q.map(|c| c / l) } else { b }
}

fn mix<const N: usize>(a: [f64; N], b: [f64; N], w: f64) -> [f64; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * w)
}

/// Between two turns of a thing, for drawing the time between two updates.
pub fn turn_between(a: [f64; 4], b: [f64; 4], w: f64) -> [f64; 4] {
    mix_turn(a, b, w)
}

impl RopeView {
    /// The points it goes through, from one end to the other: a straight
    /// line when it is taut, else a hanging curve as long as the rope.
    pub fn points(&self) -> Vec<DVec3> {
        let (a, b) = (DVec3::from_array(self.from), DVec3::from_array(self.to));
        if a.distance(b) >= self.length * 0.999 {
            return vec![a, b];
        }
        const N: usize = 14;
        let curve = |sag: f64| -> Vec<DVec3> {
            (0..=N)
                .map(|i| {
                    let t = i as f64 / N as f64;
                    a.lerp(b, t) - DVec3::Y * (4.0 * sag * t * (1.0 - t))
                })
                .collect()
        };
        let long = |sag: f64| curve(sag).windows(2).map(|w| w[0].distance(w[1])).sum::<f64>();
        let (mut lo, mut hi) = (0.0, self.length);
        for _ in 0..24 {
            let m = (lo + hi) * 0.5;
            if long(m) < self.length { lo = m } else { hi = m }
        }
        curve(lo)
    }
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

    /// What physics moves, `w` of the way from `before` to this.
    pub fn between(&mut self, before: &Drawn, w: f64) {
        if let (Some(b), Some(a)) = (&mut self.lean, before.lean) {
            *b = mix_turn(a, *b, w);
        }
        for (b, a) in self.limbs.iter_mut().zip(&before.limbs) {
            if a.part == b.part {
                b.turn = mix_turn(a.turn, b.turn, w);
                b.shift = mix(a.shift, b.shift, w);
                b.roll = a.roll + (b.roll - a.roll) * w;
            }
        }
        for (b, a) in self.extras.iter_mut().zip(&before.extras) {
            if a.model == b.model {
                b.at = mix(a.at, b.at, w);
                b.turn = mix_turn(a.turn, b.turn, w);
                b.roll = a.roll + (b.roll - a.roll) * w;
            }
        }
        if self.ropes.len() == before.ropes.len() {
            for (b, a) in self.ropes.iter_mut().zip(&before.ropes) {
                b.from = mix(a.from, b.from, w);
                b.to = mix(a.to, b.to, w);
                b.length = a.length + (b.length - a.length) * w;
            }
        }
    }

    /// Fewer digits: millimetres, ten-thousandths of a turn, tenths of a
    /// degree are plenty to draw.
    pub fn round(&mut self) {
        let to = |v: &mut [f64], n: f64| v.iter_mut().for_each(|c| *c = (*c * n).round() / n);
        if let Some(l) = &mut self.lean {
            to(l, 1e4);
        }
        for l in &mut self.limbs {
            to(&mut l.turn, 1e4);
            to(&mut l.shift, 1e3);
            l.roll = (l.roll * 10.0).round() / 10.0;
        }
        for x in &mut self.extras {
            to(&mut x.at, 1e3);
            to(&mut x.turn, 1e4);
            x.roll = (x.roll * 10.0).round() / 10.0;
        }
        for r in &mut self.ropes {
            to(&mut r.from, 1e3);
            to(&mut r.to, 1e3);
            r.length = (r.length * 1e3).round() / 1e3;
        }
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
    fn a_slack_rope_hangs_as_long_as_it_is() {
        let mut r = RopeView {
            from: [0.0; 3],
            to: [3.0, 0.0, 0.0],
            length: 5.0,
            thick: 0.05,
            made_of: "bark".into(),
        };
        let p = r.points();
        let long: f64 = p.windows(2).map(|w| w[0].distance(w[1])).sum();
        assert!((long - 5.0).abs() < 0.01 && p[7].y < -1.5, "{long} {p:?}");
        r.length = 3.0;
        assert_eq!(r.points().len(), 2);
    }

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
