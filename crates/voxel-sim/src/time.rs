//! Slow motion: time that runs slower (or faster, or stands still) for
//! everything, for a place, or for chosen entities (`game.time_scale`).
//!
//! A [`Slow`] has a name; setting one of the same name again replaces it,
//! so a game can have a slow place and a whole-world slow at once. Where
//! several cover an entity their scales multiply. One that goes back to 1
//! is forgotten once its fade is over.

use std::collections::BTreeSet;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::entity::{Entity, EntityId};

/// The slowest and fastest time may run: 0 stands still, 4 is four times
/// as fast.
pub const MAX_SCALE: f64 = 4.0;

/// Slows a game may have at once.
pub const MAX_SLOWS: usize = 32;

/// One slow (or fast) time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Slow {
    /// Its name ("main" when a script gives none).
    pub name: String,
    /// Seconds of game per second at the end of its fade: 0.25 is four
    /// times slower, 0 stands still.
    pub scale: f64,
    /// The scale its fade starts from.
    #[serde(default = "one")]
    pub from: f64,
    /// The tick its fade starts.
    #[serde(default)]
    pub since: u64,
    /// Ticks its fade takes (0: at once).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade: u64,
    /// Entities it leaves alone (the cat in focus mode).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub except: BTreeSet<u32>,
    /// Only these entities (none: every entity, or every one in `place`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<BTreeSet<u32>>,
    /// Only within this ball: centre and radius, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<([f64; 3], f64)>,
}

fn one() -> f64 {
    1.0
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

impl Slow {
    /// Its scale at `tick` (on its way during the fade).
    pub fn scale_at(&self, tick: u64) -> f64 {
        if self.fade == 0 || tick >= self.since + self.fade {
            return self.scale;
        }
        let k = tick.saturating_sub(self.since) as f64 / self.fade as f64;
        self.from + (self.scale - self.from) * k
    }

    /// Its scale at a moment between ticks (`tick` counted in fractions).
    pub fn scale_at_time(&self, tick: f64) -> f64 {
        if self.fade == 0 || tick >= (self.since + self.fade) as f64 {
            return self.scale;
        }
        let k = ((tick - self.since as f64) / self.fade as f64).clamp(0.0, 1.0);
        self.from + (self.scale - self.from) * k
    }

    /// Whether it slows something that is `id` (none: a sound or effect at
    /// no entity) at `pos`.
    pub fn covers(&self, id: Option<u32>, pos: DVec3) -> bool {
        if let Some(id) = id {
            if self.except.contains(&id) {
                return false;
            }
            if self.only.as_ref().is_some_and(|o| !o.contains(&id)) {
                return false;
            }
        } else if self.only.is_some() {
            return false;
        }
        match self.place {
            Some((c, r)) => DVec3::from_array(c).distance(pos) <= r,
            None => true,
        }
    }

    /// In words: "main: x0.25 (x0.62 now, 0.5 s of fade left), except 12".
    pub fn describe(&self, tick: u64) -> String {
        let r = |v: f64| (v * 100.0).round() / 100.0;
        let mut out = format!("{}: x{}", self.name, r(self.scale));
        if self.scale == 0.0 {
            out.push_str(" (time stands still)");
        }
        let left = (self.since + self.fade).saturating_sub(tick);
        if left > 0 {
            out.push_str(&format!(
                " (x{} now, {} s of fade left)",
                r(self.scale_at(tick)),
                r(left as f64 * crate::DT)
            ));
        }
        let list = |s: &BTreeSet<u32>| s.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
        if let Some(o) = &self.only {
            out.push_str(&format!(", only {}", list(o)));
        }
        if !self.except.is_empty() {
            out.push_str(&format!(", except {}", list(&self.except)));
        }
        if let Some((c, rad)) = self.place {
            out.push_str(&format!(", within {} m of ({}, {}, {})", r(rad), r(c[0]), r(c[1]), r(c[2])));
        }
        out
    }

    /// Done: back at 1 after its fade, nothing left to slow.
    pub fn over(&self, tick: u64) -> bool {
        self.scale == 1.0 && tick >= self.since + self.fade
    }
}

/// The slows a game has now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Slows {
    pub list: Vec<Slow>,
    /// Counts changes, for who sends them on.
    #[serde(skip)]
    pub changes: u64,
}

impl Slows {
    /// Set `slow`, replacing one of the same name; its fade starts from
    /// what that one showed at `tick`. Errors on a scale out of 0..=4, a
    /// bad place, or too many.
    pub fn set(&mut self, mut slow: Slow, tick: u64) -> Result<(), String> {
        if !(0.0..=MAX_SCALE).contains(&slow.scale) || !slow.scale.is_finite() {
            return Err(format!("time scale {} is out of 0 to {MAX_SCALE}", slow.scale));
        }
        if let Some((c, r)) = slow.place
            && (!(r > 0.0 && r.is_finite()) || c.iter().any(|v| !v.is_finite()))
        {
            return Err("a slow place needs a centre and a radius above 0".into());
        }
        let was = self.list.iter().position(|s| s.name == slow.name);
        slow.from = was.map_or(1.0, |i| self.list[i].scale_at(tick));
        slow.since = tick;
        match was {
            Some(i) => self.list[i] = slow,
            None if self.list.len() >= MAX_SLOWS => return Err(format!("a game may have {MAX_SLOWS} slows at once")),
            None => self.list.push(slow),
        }
        self.list.retain(|s| !s.over(tick));
        self.changes += 1;
        Ok(())
    }

    /// Forget those that are over.
    pub fn tidy(&mut self, tick: u64) {
        let n = self.list.len();
        self.list.retain(|s| !s.over(tick));
        if self.list.len() != n {
            self.changes += 1;
        }
    }

    /// How fast time runs for `id` (none: something at no entity) at `pos`,
    /// on `tick`: 1 when no slow covers it.
    pub fn scale_for(&self, id: Option<u32>, pos: DVec3, tick: u64) -> f64 {
        self.list.iter().filter(|s| s.covers(id, pos)).map(|s| s.scale_at(tick)).product()
    }

    /// [`Slows::scale_for`] between ticks (clients, every picture).
    pub fn scale_for_time(&self, id: Option<u32>, pos: DVec3, tick: f64) -> f64 {
        self.list
            .iter()
            .filter(|s| s.covers(id, pos))
            .map(|s| s.scale_at_time(tick))
            .product()
    }

    /// How fast time runs for an entity on `tick`.
    pub fn scale_of(&self, e: &Entity, tick: u64) -> f64 {
        self.scale_for(Some(e.id.0), e.pos(), tick)
    }

    /// Whether any slow is set.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Takes away entities that left the game from every list.
    pub fn forget(&mut self, id: EntityId) {
        for s in &mut self.list {
            s.except.remove(&id.0);
            if let Some(o) = &mut s.only {
                o.remove(&id.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow(name: &str, scale: f64) -> Slow {
        Slow {
            name: name.into(),
            scale,
            from: 1.0,
            since: 0,
            fade: 0,
            except: BTreeSet::new(),
            only: None,
            place: None,
        }
    }

    #[test]
    fn fades_from_what_showed_and_multiplies() {
        let mut s = Slows::default();
        let mut a = slow("main", 0.25);
        a.fade = 10;
        s.set(a, 100).unwrap();
        assert_eq!(s.scale_for(None, DVec3::ZERO, 100), 1.0);
        assert!((s.scale_for(None, DVec3::ZERO, 105) - 0.625).abs() < 1e-9);
        assert_eq!(s.scale_for(None, DVec3::ZERO, 110), 0.25);
        // Going back fades from 0.25.
        let mut b = slow("main", 1.0);
        b.fade = 10;
        s.set(b, 200).unwrap();
        assert!((s.scale_for(None, DVec3::ZERO, 205) - 0.625).abs() < 1e-9);
        s.tidy(210);
        assert!(s.is_empty());
        // A place and an except.
        let mut p = slow("pond", 0.5);
        p.place = Some(([10.0, 0.0, 0.0], 2.0));
        p.except.insert(7);
        s.set(p, 300).unwrap();
        s.set(slow("main", 0.5), 300).unwrap();
        assert_eq!(s.scale_for(Some(3), DVec3::new(10.0, 0.0, 1.0), 300), 0.25);
        assert_eq!(s.scale_for(Some(7), DVec3::new(10.0, 0.0, 1.0), 300), 0.5);
        assert_eq!(s.scale_for(Some(3), DVec3::new(20.0, 0.0, 0.0), 300), 0.5);
        assert!(s.set(slow("x", 5.0), 300).is_err());
    }
}
