//! What a figure does about the things round it while its clips play: a
//! paw that reaches the mug that is really there, a head that looks at who
//! comes in, feet on the stairs. Scripts set it (`game.reach`,
//! `game.look_at`, `game.feet`), everyone who draws the figure works the
//! pose out from it (crate voxel-anim, module aim).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DT;

/// Limbs and heads one figure may be told about at once.
pub const MAX_AIMS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Acting {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reach: Vec<Reach>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub look: Vec<Look>,
    /// Its feet stand on the ground that is under them, on steps up to
    /// this high, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feet: Option<f64>,
}

/// A place that may move: a point of the world, or one on an entity.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Goal {
    /// The entity it is on (none: `offset` is a point of the world).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// And the part of its rig.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Metres; on an entity from its `pos` (or the part's centre) in its
    /// own turn: x forward, y up, z to its right. Grows with its scale.
    pub offset: [f64; 3],
}

/// Seconds that go by like a clip's: held with it, slower with it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Clock {
    /// The tick `at` counts from, and the seconds shown then.
    pub since: u64,
    pub at: f64,
    /// Seconds of it per second of game.
    pub speed: f64,
}

impl Clock {
    /// What it shows at `time` (seconds of game time).
    pub fn at(&self, time: f64) -> f64 {
        self.at + (time - self.since as f64 * DT).max(0.0) * self.speed
    }

    pub fn set_speed(&mut self, speed: f64, tick: u64) {
        self.at = self.at(tick as f64 * DT);
        (self.since, self.speed) = (tick, speed);
    }
}

/// The end of a limb on its way to a place, there, and back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reach {
    pub part: String,
    /// The highest part that moves (none: found by itself).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    /// The point of the part that gets there, metres from its joint.
    pub point: [f64; 3],
    pub to: Goal,
    pub weight: f64,
    pub clock: Clock,
    /// It goes with the clip a script plays (and ends with it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
    /// Seconds of the clock: it leaves the clip, is there, and lets go
    /// (none: it stays until told otherwise).
    pub from: f64,
    pub hit: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    /// Seconds it takes to go back.
    pub back: f64,
}

/// From 0 to 1, slow at both ends; at once when it takes no time.
pub(crate) fn ease(t: f64, takes: f64) -> f64 {
    let x = if takes > 1e-6 {
        (t / takes).clamp(0.0, 1.0)
    } else {
        f64::from(t >= 0.0)
    };
    x * x * (3.0 - 2.0 * x)
}

impl Reach {
    /// How much of it shows at `time` (seconds of game time).
    pub fn shows(&self, time: f64) -> f64 {
        let s = self.clock.at(time);
        // On the hit it is there, whatever rounding does to the seconds.
        let come = ease(s - self.from + 1e-9, self.hit - self.from);
        let go = self.until.map_or(0.0, |u| ease(s - u, self.back));
        self.weight * come * (1.0 - go)
    }

    /// The tick it is there on, or now when that is past.
    pub fn hit_time(&self, time: f64) -> f64 {
        let left = self.hit - self.clock.at(time);
        if left > 0.0 && self.clock.speed > 0.0 {
            time + left / self.clock.speed
        } else {
            time
        }
    }

    fn over(&self, time: f64) -> bool {
        self.until.is_some_and(|u| self.clock.at(time) > u + self.back)
    }

    /// Lets go now, unless it already has.
    pub fn release(&mut self, tick: u64, back: Option<f64>) {
        self.clock.set_speed(1.0, tick);
        self.clip = false;
        if self.until.is_none_or(|u| u > self.clock.at) {
            // From as much as shows now, so that it does not jump.
            self.weight = self.shows(tick as f64 * DT);
            (self.from, self.hit) = (self.clock.at, self.clock.at);
            self.until = Some(self.clock.at);
            self.back = back.unwrap_or(self.back);
        }
    }
}

/// A head that looks at a place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Look {
    pub part: String,
    pub to: Goal,
    pub weight: f64,
    /// Degrees it turns at the most, to a side and up or down.
    pub turn: f64,
    pub tilt: f64,
    /// The tick it began on, and the one it looks away again from.
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// Seconds it takes to turn there, and back.
    pub fade: f64,
}

impl Look {
    pub fn shows(&self, time: f64) -> f64 {
        let come = ease(time - self.since as f64 * DT, self.fade);
        let go = self.until.map_or(0.0, |u| ease(time - u as f64 * DT, self.fade));
        self.weight * come * (1.0 - go)
    }

    fn over(&self, time: f64) -> bool {
        self.until.is_some_and(|u| time > u as f64 * DT + self.fade)
    }

    pub fn release(&mut self, tick: u64, fade: Option<f64>) {
        if self.until.is_none_or(|u| u > tick) {
            self.weight = self.shows(tick as f64 * DT);
            // It is as far as it got.
            self.since = tick.saturating_sub((self.fade / DT).ceil() as u64 + 1);
            self.until = Some(tick);
            self.fade = fade.unwrap_or(self.fade);
        }
    }
}

impl Acting {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Forgets what is over.
    pub fn tidy(&mut self, tick: u64) {
        let now = tick as f64 * DT;
        self.reach.retain(|r| !r.over(now));
        self.look.retain(|l| !l.over(now));
    }

    /// The clip a script plays ended or made way for another one.
    pub fn clip_ended(&mut self, tick: u64) {
        for r in self.reach.iter_mut().filter(|r| r.clip) {
            r.release(tick, None);
        }
    }

    /// The clip a script plays goes on at another speed.
    pub fn clip_speed(&mut self, speed: f64, tick: u64) {
        for r in self.reach.iter_mut().filter(|r| r.clip) {
            r.clock.set_speed(speed, tick);
        }
    }

    /// Sets a limb off to a place; what it reached for before lets go.
    pub fn reach(&mut self, r: Reach, tick: u64) {
        self.let_go(Some(&r.part), None, tick);
        self.reach.push(r);
        // The oldest are the ones on their way back.
        while self.reach.len() > MAX_AIMS {
            self.reach.remove(0);
        }
    }

    /// Lets one limb go, or all of them; true if one was reaching.
    pub fn let_go(&mut self, part: Option<&str>, back: Option<f64>, tick: u64) -> bool {
        let mut any = false;
        for r in self.reach.iter_mut().filter(|r| part.is_none_or(|p| p == r.part)) {
            any |= r.until.is_none_or(|u| u > r.clock.at(tick as f64 * DT));
            r.release(tick, back);
        }
        any
    }

    pub fn look(&mut self, l: Look, tick: u64) {
        self.look_away(Some(&l.part), Some(l.fade), tick);
        self.look.push(l);
        while self.look.len() > MAX_AIMS {
            self.look.remove(0);
        }
    }

    pub fn look_away(&mut self, part: Option<&str>, fade: Option<f64>, tick: u64) -> bool {
        let mut any = false;
        for l in self.look.iter_mut().filter(|l| part.is_none_or(|p| p == l.part)) {
            any |= l.until.is_none_or(|u| u > tick);
            l.release(tick, fade);
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paw() -> Reach {
        Reach {
            part: "paw_r".into(),
            top: None,
            point: [0.0; 3],
            to: Goal::default(),
            weight: 1.0,
            clock: Clock {
                since: 30,
                at: 0.0,
                speed: 1.0,
            },
            clip: true,
            from: 0.1,
            hit: 0.3,
            until: Some(0.5),
            back: 0.2,
        }
    }

    #[test]
    fn a_reach_comes_stays_and_goes_with_its_clip() {
        let mut a = Acting {
            reach: vec![paw()],
            ..Default::default()
        };
        let at = |a: &Acting, s: f64| a.reach[0].shows(1.0 + s);
        for (s, want) in [(0.05, 0.0), (0.2, 0.5), (0.3, 1.0), (0.45, 1.0), (0.6, 0.5), (0.8, 0.0)] {
            assert!((at(&a, s) - want).abs() < 1e-6, "{s}: {}", at(&a, s));
        }
        // Held on the hit for half a second.
        a.clip_speed(0.0, 30 + 9);
        assert_eq!(at(&a, 0.7), 1.0);
        a.clip_speed(1.0, 30 + 24);
        assert!((at(&a, 1.1) - 0.5).abs() < 1e-6);
        a.tidy(30 + 33);
        assert_eq!(a.reach.len(), 1);
        a.tidy(30 + 40);
        assert!(a.is_empty());
    }

    #[test]
    fn letting_go_does_not_jump() {
        let mut a = Acting {
            reach: vec![paw()],
            ..Default::default()
        };
        // Half way there the clip is changed.
        let before = a.reach[0].shows(1.2);
        a.clip_ended(36);
        assert!((a.reach[0].shows(1.2) - before).abs() < 1e-6);
        assert!(a.reach[0].shows(1.25) < before);
        assert_eq!(a.reach[0].shows(1.5), 0.0);
        let look = |since| Look {
            part: "head".into(),
            to: Goal::default(),
            weight: 1.0,
            turn: 70.0,
            tilt: 40.0,
            since,
            until: None,
            fade: 0.4,
        };
        a.look(look(30), 30);
        a.look(look(36), 36);
        assert_eq!(a.look.len(), 2);
        assert!((a.look[0].shows(1.2) - 0.5).abs() < 1e-6);
        assert!(a.look_away(Some("head"), None, 45));
        assert!(!a.look_away(Some("head"), None, 46));
    }
}
