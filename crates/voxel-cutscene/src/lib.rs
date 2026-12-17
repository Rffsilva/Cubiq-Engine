//! Cutscenes: the camera flies through keyframes while the game watches.
//!
//! A cutscene is a list of camera keys (a time, where the camera is, what
//! it looks at, its field of view) and captions. Between keys the camera
//! follows a smooth curve (Catmull-Rom) through all the positions, so it
//! never stops at a key unless told to; `cut` jumps instead. The same
//! [`Cutscene::sample`] drives the editor preview, players' cameras in a
//! game and agents' rendered frames, so all three see the same shot.
//! Saved as TOML in `assets/cutscenes/<name>.toml`.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Longest cutscene, seconds.
pub const MAX_SECONDS: f64 = 600.0;
pub const MAX_KEYS: usize = 200;
pub const MAX_CAPTIONS: usize = 100;
pub const MAX_CAPTION_CHARS: usize = 300;

fn yes() -> bool {
    true
}

fn fov() -> f64 {
    60.0
}

/// One camera keyframe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    /// Seconds from the start.
    pub t: f64,
    /// Camera position, metres.
    pub pos: [f64; 3],
    /// The point it looks at, metres.
    pub look_at: [f64; 3],
    /// Horizontal field of view, degrees (default 60; smaller zooms in).
    #[serde(default = "fov")]
    pub fov: f64,
    /// Jump straight to this key at its time instead of flying to it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Stay still on this key until the next key's time (then fly or cut).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
}

/// Text shown at the bottom of the screen for a while.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Caption {
    /// Seconds from the start.
    pub t: f64,
    /// How long it stays, seconds.
    pub seconds: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cutscene {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Black bars at the top and bottom while it plays (default true).
    #[serde(default = "yes")]
    pub bars: bool,
    /// Start slowly and come to rest at the end (default true).
    #[serde(default = "yes")]
    pub ease: bool,
    /// Camera keys, in time order. The first is usually at t = 0.
    pub keys: Vec<Key>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<Caption>,
}

/// Where the camera is at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Shot {
    pub pos: [f64; 3],
    pub look_at: [f64; 3],
    pub fov: f64,
    /// Degrees; 0 looks along +x, 90 along +z.
    pub yaw: f64,
    /// Degrees; negative looks down.
    pub pitch: f64,
}

impl Shot {
    fn new(pos: DVec3, look_at: DVec3, fov: f64) -> Self {
        let d = look_at - pos;
        let flat = (d.x * d.x + d.z * d.z).sqrt();
        let (yaw, pitch) = if d.length() < 1e-9 {
            (0.0, 0.0)
        } else {
            (d.z.atan2(d.x).to_degrees(), d.y.atan2(flat).to_degrees())
        };
        Self {
            pos: pos.to_array(),
            look_at: look_at.to_array(),
            fov,
            yaw,
            pitch,
        }
    }
}

/// Catmull-Rom between b and c (a and d are the neighbours), u in 0..1.
fn catmull(a: DVec3, b: DVec3, c: DVec3, d: DVec3, u: f64) -> DVec3 {
    let u2 = u * u;
    let u3 = u2 * u;
    0.5 * ((2.0 * b) + (c - a) * u + (2.0 * a - 5.0 * b + 4.0 * c - d) * u2 + (3.0 * b - a - 3.0 * c + d) * u3)
}

fn smooth(u: f64) -> f64 {
    u * u * (3.0 - 2.0 * u)
}

impl Cutscene {
    /// Seconds until the last key or caption ends.
    pub fn length(&self) -> f64 {
        let k = self.keys.last().map_or(0.0, |k| k.t);
        let c = self.captions.iter().map(|c| c.t + c.seconds).fold(0.0, f64::max);
        k.max(c)
    }

    /// The camera at `t` seconds (held at the ends).
    pub fn sample(&self, t: f64) -> Option<Shot> {
        let keys = &self.keys;
        let first = keys.first()?;
        let shot = |k: &Key| Shot::new(DVec3::from_array(k.pos), DVec3::from_array(k.look_at), k.fov);
        if keys.len() == 1 || t <= first.t {
            return Some(shot(first));
        }
        let last = keys.last().expect("not empty");
        if t >= last.t {
            return Some(shot(last));
        }
        let i = keys.windows(2).position(|w| t < w[1].t).expect("t is inside");
        let (k0, k1) = (&keys[i], &keys[i + 1]);
        if k0.hold || k1.cut {
            return Some(shot(k0));
        }
        let mut u = (t - k0.t) / (k1.t - k0.t);
        if self.ease {
            let n = keys.len() - 1;
            u = match (i == 0, i + 1 == n) {
                (true, true) => smooth(u),
                // Ease in over the first segment, out over the last; the
                // speed matches the plain curve where they meet.
                (true, false) => u * u * (2.0 - u),
                (false, true) => 1.0 - (1.0 - u) * (1.0 - u) * (1.0 + u),
                _ => u,
            };
        }
        // Neighbours for the curve: a cut or hold breaks it, like an end.
        let p = |j: usize| DVec3::from_array(keys[j].pos);
        let l = |j: usize| DVec3::from_array(keys[j].look_at);
        let before = i > 0 && !k0.cut && !keys[i - 1].hold;
        let after = i + 2 < keys.len() && !keys[i + 2].cut && !k1.hold;
        let (pa, la) = if before {
            (p(i - 1), l(i - 1))
        } else {
            (2.0 * p(i) - p(i + 1), 2.0 * l(i) - l(i + 1))
        };
        let (pd, ld) = if after {
            (p(i + 2), l(i + 2))
        } else {
            (2.0 * p(i + 1) - p(i), 2.0 * l(i + 1) - l(i))
        };
        let pos = catmull(pa, p(i), p(i + 1), pd, u);
        let look = catmull(la, l(i), l(i + 1), ld, u);
        let fov = k0.fov + (k1.fov - k0.fov) * u;
        Some(Shot::new(pos, look, fov))
    }

    /// Captions showing at `t`.
    pub fn captions_at(&self, t: f64) -> Vec<&str> {
        self.captions
            .iter()
            .filter(|c| t >= c.t && t < c.t + c.seconds)
            .map(|c| c.text.as_str())
            .collect()
    }

    /// Problems, each with the field it is about.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut p = |f: String, m: &str| out.push((f, m.to_string()));
        if self.keys.is_empty() {
            p("keys".into(), "give at least one camera key");
        }
        if self.keys.len() > MAX_KEYS {
            p("keys".into(), &format!("at most {MAX_KEYS} keys"));
        }
        if self.captions.len() > MAX_CAPTIONS {
            p("captions".into(), &format!("at most {MAX_CAPTIONS} captions"));
        }
        if self.description.chars().count() > 500 {
            p("description".into(), "at most 500 characters");
        }
        let mut prev = f64::NEG_INFINITY;
        for (i, k) in self.keys.iter().enumerate() {
            let f = |n: &str| format!("keys[{i}].{n}");
            if !(k.t.is_finite() && (0.0..=MAX_SECONDS).contains(&k.t)) {
                p(f("t"), &format!("seconds from 0 to {MAX_SECONDS}"));
            } else if k.t <= prev {
                p(f("t"), "keys must be in time order, each later than the one before");
            }
            prev = k.t;
            if !k.pos.iter().chain(k.look_at.iter()).all(|v| v.is_finite() && v.abs() < 1e7) {
                p(f("pos"), "positions must be finite numbers");
            } else if (DVec3::from_array(k.pos) - DVec3::from_array(k.look_at)).length() < 0.01 {
                p(f("look_at"), "must be away from pos (it is what the camera looks at)");
            }
            if !(10.0..=150.0).contains(&k.fov) {
                p(f("fov"), "10 to 150 degrees");
            }
        }
        for (i, c) in self.captions.iter().enumerate() {
            let f = |n: &str| format!("captions[{i}].{n}");
            if !(c.t.is_finite() && (0.0..=MAX_SECONDS).contains(&c.t)) {
                p(f("t"), &format!("seconds from 0 to {MAX_SECONDS}"));
            }
            if !(c.seconds.is_finite() && c.seconds > 0.0 && c.seconds <= 60.0) {
                p(f("seconds"), "more than 0, at most 60");
            }
            if c.text.trim().is_empty() || c.text.chars().count() > MAX_CAPTION_CHARS {
                p(f("text"), &format!("1 to {MAX_CAPTION_CHARS} characters"));
            }
        }
        out
    }
}

pub fn parse(text: &str) -> Result<Cutscene, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

pub fn to_text(c: &Cutscene) -> Result<String, String> {
    toml::to_string(c).map_err(|e| e.to_string())
}

/// A starting point: a slow push in towards `target` from `pos`.
pub fn example(pos: DVec3, target: DVec3) -> Cutscene {
    let side = (target - pos).cross(DVec3::Y).normalize_or_zero() * 4.0;
    Cutscene {
        description: "a slow move towards the subject".into(),
        bars: true,
        ease: true,
        keys: vec![
            Key {
                t: 0.0,
                pos: pos.to_array(),
                look_at: target.to_array(),
                fov: 60.0,
                cut: false,
                hold: false,
            },
            Key {
                t: 4.0,
                pos: (pos.lerp(target, 0.4) + side + DVec3::Y).to_array(),
                look_at: target.to_array(),
                fov: 50.0,
                cut: false,
                hold: false,
            },
        ],
        captions: vec![Caption {
            t: 0.5,
            seconds: 3.0,
            text: "CHANGE ME".into(),
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(t: f64, x: f64) -> Key {
        Key {
            t,
            pos: [x, 10.0, 0.0],
            look_at: [x, 0.0, 10.0],
            fov: 60.0,
            cut: false,
            hold: false,
        }
    }

    fn scene(keys: Vec<Key>) -> Cutscene {
        Cutscene {
            description: String::new(),
            bars: true,
            ease: false,
            keys,
            captions: vec![],
        }
    }

    #[test]
    fn passes_through_every_key_and_holds_at_the_ends() {
        let c = scene(vec![key(0.0, 0.0), key(2.0, 10.0), key(5.0, 20.0)]);
        for k in &c.keys {
            let s = c.sample(k.t).unwrap();
            assert!((DVec3::from_array(s.pos) - DVec3::from_array(k.pos)).length() < 1e-9);
        }
        assert_eq!(c.sample(-1.0).unwrap().pos, [0.0, 10.0, 0.0]);
        assert_eq!(c.sample(99.0).unwrap().pos, [20.0, 10.0, 0.0]);
        // Between keys it moves on, without stopping at the middle one.
        let a = c.sample(1.9).unwrap().pos[0];
        let b = c.sample(2.1).unwrap().pos[0];
        assert!(a < 10.0 && b > 10.0, "{a} {b}");
        // Looking down and along +z.
        let s = c.sample(0.0).unwrap();
        assert!((s.yaw - 90.0).abs() < 1e-9);
        assert!((s.pitch + 45.0).abs() < 1e-9);
        assert_eq!(c.length(), 5.0);
    }

    #[test]
    fn cuts_and_holds() {
        let mut k1 = key(2.0, 10.0);
        k1.cut = true;
        let mut k2 = key(4.0, 20.0);
        k2.hold = true;
        let c = scene(vec![key(0.0, 0.0), k1, k2, key(6.0, 30.0)]);
        assert_eq!(c.sample(1.99).unwrap().pos[0], 0.0, "stays until the cut");
        assert_eq!(c.sample(2.0).unwrap().pos[0], 10.0);
        assert_eq!(c.sample(5.0).unwrap().pos[0], 20.0, "held");
    }

    #[test]
    fn easing_starts_slow_and_ends_at_rest() {
        let mut c = scene(vec![key(0.0, 0.0), key(2.0, 10.0), key(4.0, 20.0)]);
        c.ease = true;
        let x = |t: f64| c.sample(t).unwrap().pos[0];
        assert!(x(0.1) - x(0.0) < 0.1);
        assert!(x(4.0) - x(3.9) < 0.1);
        let mut last = -1.0;
        for i in 0..=40 {
            let v = x(i as f64 * 0.1);
            assert!(v >= last - 1e-9, "moves forward only");
            last = v;
        }
    }

    #[test]
    fn problems_name_fields_and_text_round_trips() {
        let mut c = scene(vec![key(1.0, 0.0), key(1.0, 5.0)]);
        c.keys[1].fov = 5.0;
        c.captions.push(Caption {
            t: 0.0,
            seconds: 0.0,
            text: String::new(),
        });
        let p: Vec<String> = c.problems().into_iter().map(|p| p.0).collect();
        assert_eq!(p, ["keys[1].t", "keys[1].fov", "captions[0].seconds", "captions[0].text"]);
        let e = example(DVec3::new(0.0, 5.0, -10.0), DVec3::ZERO);
        assert!(e.problems().is_empty());
        assert_eq!(parse(&to_text(&e).unwrap()).unwrap(), e);
        assert_eq!(e.captions_at(1.0), ["CHANGE ME"]);
        assert!(e.captions_at(3.6).is_empty());
    }
}
