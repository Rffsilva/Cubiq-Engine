//! Particle effects: sparks, dust, smoke, splashes, magic.
//!
//! An [`Effect`] says how particles are born (a burst, a steady rate),
//! how they fly (speed, spread, gravity, drag), how long they live, and
//! how they look over their life (size, and materials from birth to
//! death: a glowing material glows). Particles are drawn as small voxel
//! cubes, so they match the world.
//!
//! The simulation is stateless: where particle `i` of an emitter is at
//! time `t` follows from the effect, the emitter's seed and `t` alone
//! (drag and gravity have a closed form). Every client draws the same
//! particles from one small cue, previews can show any moment, and
//! nothing is stored per particle.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Most particles alive in one emitter.
pub const MAX_PARTICLES: u32 = 400;
/// Longest an emitter may run, seconds.
pub const MAX_DURATION: f64 = 30.0;
/// Most particles drawn at once by one viewer, over all emitters.
pub const MAX_DRAWN: usize = 600;
/// Written in an effect's `materials` to mean the material of whatever
/// caused it (dust of the dug ground).
pub const SURFACE: &str = "surface";

fn one() -> f64 {
    1.0
}
fn up() -> [f64; 3] {
    [0.0, 1.0, 0.0]
}
fn life_default() -> [f64; 2] {
    [0.5, 1.0]
}
fn speed_default() -> [f64; 2] {
    [1.0, 3.0]
}
fn size_default() -> [f64; 2] {
    [0.1, 0.03]
}
fn spread_default() -> f64 {
    45.0
}
fn gravity_default() -> f64 {
    -9.8
}

/// How an effect looks and moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    #[serde(default)]
    pub description: String,
    /// Particles all at once when it starts.
    #[serde(default)]
    pub burst: u32,
    /// Particles per second while it runs (for `duration` seconds).
    #[serde(default)]
    pub rate: f64,
    /// How long `rate` keeps making particles, seconds (0 = burst only).
    #[serde(default)]
    pub duration: f64,
    /// Each particle lives between these seconds.
    #[serde(default = "life_default")]
    pub life: [f64; 2],
    /// Starting speed range, m/s.
    #[serde(default = "speed_default")]
    pub speed: [f64; 2],
    /// Main direction (turned with the emitter's direction).
    #[serde(default = "up")]
    pub direction: [f64; 3],
    /// Degrees particles stray from the direction: 0 a jet, 180 all
    /// around.
    #[serde(default = "spread_default")]
    pub spread: f64,
    /// Particles start this far from the centre, metres (a ball).
    #[serde(default)]
    pub radius: f64,
    /// Up and down pull, m/s² (-9.8 falls like a stone, positive rises
    /// like smoke).
    #[serde(default = "gravity_default")]
    pub gravity: f64,
    /// Air drag per second (0 none, 3 strong: smoke and dust stop fast).
    #[serde(default = "one")]
    pub drag: f64,
    /// Size at birth and at death, metres.
    #[serde(default = "size_default")]
    pub size: [f64; 2],
    /// Materials over the particle's life, birth first. Use a glowing
    /// material for fire and sparks; "surface" is the material of what
    /// caused the effect.
    pub materials: Vec<String>,
    /// Particles tumble as they fly.
    #[serde(default = "yes")]
    pub spin: bool,
}

fn yes() -> bool {
    true
}

impl Effect {
    /// Problems, each naming its field.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut bad = |f: &str, m: &str| out.push((f.to_string(), m.to_string()));
        let fin = |v: &[f64]| v.iter().all(|x| x.is_finite());
        if self.materials.is_empty() || self.materials.len() > 8 {
            bad("materials", "give 1 to 8 materials");
        }
        if self.burst == 0 && (self.rate <= 0.0 || self.duration <= 0.0) {
            bad("burst", "give a burst, or a rate with a duration");
        }
        if !(fin(&[self.rate, self.duration]) && self.rate >= 0.0 && self.rate <= 2000.0) {
            bad("rate", "0 to 2000 per second");
        }
        if !(0.0..=MAX_DURATION).contains(&self.duration) {
            bad("duration", "0 to 30 seconds");
        }
        if !(fin(&self.life) && self.life[0] > 0.0 && self.life[1] >= self.life[0] && self.life[1] <= 20.0) {
            bad("life", "[shortest, longest] seconds, above 0, at most 20");
        }
        if !(fin(&self.speed) && self.speed[0] >= 0.0 && self.speed[1] >= self.speed[0] && self.speed[1] <= 200.0) {
            bad("speed", "[slowest, fastest] m/s, 0 to 200");
        }
        if !(fin(&self.direction) && DVec3::from_array(self.direction).length() > 1e-6) {
            bad("direction", "a non-zero [x, y, z]");
        }
        if !(self.spread.is_finite() && (0.0..=180.0).contains(&self.spread)) {
            bad("spread", "0 to 180 degrees");
        }
        if !(self.radius.is_finite() && (0.0..=50.0).contains(&self.radius)) {
            bad("radius", "0 to 50 m");
        }
        if !(self.gravity.is_finite() && self.gravity.abs() <= 100.0) {
            bad("gravity", "-100 to 100 m/s²");
        }
        if !(self.drag.is_finite() && (0.0..=50.0).contains(&self.drag)) {
            bad("drag", "0 to 50");
        }
        if !(fin(&self.size) && self.size.iter().all(|s| (0.0..=4.0).contains(s)) && self.size.iter().any(|s| *s > 0.0)) {
            bad("size", "[birth, death] metres, 0 to 4");
        }
        if self.count() > MAX_PARTICLES {
            bad(
                "burst",
                &format!("at most {MAX_PARTICLES} particles in all (burst + rate x duration)"),
            );
        }
        out
    }

    /// Particles the effect makes in all.
    pub fn count(&self) -> u32 {
        self.burst
            .saturating_add((self.rate * self.duration).ceil().clamp(0.0, u32::MAX as f64) as u32)
    }

    /// Seconds from start until the last particle dies.
    pub fn length(&self) -> f64 {
        self.duration + self.life[1]
    }
}

/// Hash for per-particle randomness, stable everywhere.
fn hash(a: u32, b: u32) -> u32 {
    let mut h = a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

fn unit(h: u32) -> f64 {
    h as f64 / u32::MAX as f64
}

/// One running effect.
#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub effect: String,
    pub pos: DVec3,
    /// Turns the effect's direction: its +y goes along this.
    pub dir: DVec3,
    /// What "surface" means for this emitter.
    pub surface: Option<String>,
    pub seed: u32,
    /// When it started, seconds on the viewer's clock.
    pub start: f64,
    /// Seconds of the effect per second of the clock: below 1 in slow
    /// motion (`game.time_scale`).
    pub pace: f64,
}

/// One particle at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub pos: DVec3,
    pub size: f64,
    pub rotation: DQuat,
    /// Name of the material it shows now.
    pub material: String,
}

/// Position after `t` seconds with linear drag `k` and gravity `g`.
fn fly(p0: DVec3, v0: DVec3, g: DVec3, k: f64, t: f64) -> DVec3 {
    if k < 1e-6 {
        return p0 + v0 * t + g * (0.5 * t * t);
    }
    let e = (-k * t).exp();
    p0 + (v0 - g / k) * ((1.0 - e) / k) + g * (t / k)
}

/// A unit vector `spread` degrees around +y at most, then turned onto
/// `axis`.
fn cone(axis: DVec3, spread_deg: f64, u: f64, v: f64) -> DVec3 {
    let cos_max = spread_deg.to_radians().cos();
    let c = 1.0 - u * (1.0 - cos_max);
    let s = (1.0 - c * c).max(0.0).sqrt();
    let a = v * std::f64::consts::TAU;
    let local = DVec3::new(s * a.cos(), c, s * a.sin());
    DQuat::from_rotation_arc(DVec3::Y, axis.normalize_or(DVec3::Y)) * local
}

impl Emitter {
    /// Whether every particle has died by `now`.
    pub fn done(&self, fx: &Effect, now: f64) -> bool {
        now - self.start > fx.length()
    }

    /// The live particles at `now`, appended to `out`.
    pub fn particles(&self, fx: &Effect, now: f64, out: &mut Vec<Particle>) {
        let age = now - self.start;
        if age < 0.0 || age > fx.length() {
            return;
        }
        let axis =
            DQuat::from_rotation_arc(DVec3::Y, self.dir.normalize_or(DVec3::Y)) * DVec3::from_array(fx.direction).normalize_or(DVec3::Y);
        let g = DVec3::Y * fx.gravity;
        let n = fx.count().min(MAX_PARTICLES);
        let rated = n.saturating_sub(fx.burst);
        for i in 0..n {
            let born = if i < fx.burst || rated == 0 {
                0.0
            } else {
                (i - fx.burst) as f64 / rated as f64 * fx.duration
            };
            let r = |k: u32| unit(hash(self.seed ^ k.wrapping_mul(0x632b_e5ab), i));
            let life = fx.life[0] + (fx.life[1] - fx.life[0]) * r(1);
            let t = age - born;
            if t < 0.0 || t > life {
                continue;
            }
            let d = cone(axis, fx.spread, r(2), r(3));
            let speed = fx.speed[0] + (fx.speed[1] - fx.speed[0]) * r(4);
            let start = if fx.radius > 0.0 {
                cone(DVec3::Y, 180.0, r(5), r(6)) * (fx.radius * r(7).cbrt())
            } else {
                DVec3::ZERO
            };
            let f = t / life;
            let size = fx.size[0] + (fx.size[1] - fx.size[0]) * f;
            if size <= 0.0 {
                continue;
            }
            let m = ((f * fx.materials.len() as f64) as usize).min(fx.materials.len() - 1);
            let name = &fx.materials[m];
            let material = if name == SURFACE {
                self.surface.clone().unwrap_or_else(|| "dirt".into())
            } else {
                name.clone()
            };
            let rotation = if fx.spin {
                let axis = cone(DVec3::Y, 180.0, r(8), r(9));
                DQuat::from_axis_angle(axis, t * (2.0 + 6.0 * r(10)))
            } else {
                DQuat::IDENTITY
            };
            out.push(Particle {
                pos: fly(self.pos + start, d * speed, g, fx.drag, t),
                size,
                rotation,
                material,
            });
        }
    }
}

/// Effects every project has: dust (digging, landings), debris (pieces
/// breaking off), sparks, smoke and a splash. A project file with the same
/// name replaces one.
pub fn builtin() -> BTreeMap<String, Effect> {
    let e = |text: &str| -> Effect { toml::from_str(text).expect("built-in effect parses") };
    let mut m = BTreeMap::new();
    m.insert(
        "dust".into(),
        e(r#"
description = "a puff of the ground's own material: digging, building, landing"
burst = 14
life = [0.35, 0.8]
speed = [0.8, 2.4]
spread = 70
gravity = -6.0
drag = 3.0
size = [0.08, 0.02]
materials = ["surface"]
"#),
    );
    m.insert(
        "debris".into(),
        e(r#"
description = "chunks flying when a piece breaks off"
burst = 24
life = [0.6, 1.4]
speed = [2.0, 5.0]
spread = 80
gravity = -9.8
drag = 0.6
size = [0.12, 0.06]
materials = ["surface"]
"#),
    );
    m.insert(
        "sparks".into(),
        e(r#"
description = "bright sparks: hits on metal, magic, fuses"
burst = 30
life = [0.2, 0.6]
speed = [3.0, 7.0]
spread = 60
gravity = -9.8
drag = 1.5
size = [0.05, 0.015]
materials = ["placed", "lattice_a"]
"#),
    );
    m.insert(
        "smoke".into(),
        e(r#"
description = "grey smoke rising and spreading for a few seconds"
burst = 4
rate = 14
duration = 2.0
life = [1.2, 2.4]
speed = [0.4, 1.2]
spread = 25
radius = 0.2
gravity = 0.9
drag = 1.2
size = [0.15, 0.5]
materials = ["concrete", "roof"]
"#),
    );
    m.insert(
        "splash".into(),
        e(r#"
description = "water drops thrown up and falling back"
burst = 36
life = [0.5, 1.0]
speed = [2.0, 4.5]
spread = 35
gravity = -9.8
drag = 0.4
size = [0.07, 0.03]
materials = ["window"]
"#),
    );
    m
}

/// Parse an effect file (TOML).
pub fn parse(text: &str) -> Result<Effect, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

pub fn to_text(fx: &Effect) -> Result<String, String> {
    toml::to_string(fx).map_err(|e| e.to_string())
}

/// Live emitters for one viewer: add cues, read particles each frame,
/// forget finished ones.
#[derive(Default)]
pub struct Emitters {
    pub list: Vec<Emitter>,
    next_seed: u32,
}

impl Emitters {
    pub fn add(&mut self, effect: &str, pos: DVec3, dir: DVec3, surface: Option<String>, now: f64) {
        self.add_paced(effect, pos, dir, surface, now, 1.0);
    }

    /// [`Emitters::add`] playing `pace` times as fast (slow motion).
    pub fn add_paced(&mut self, effect: &str, pos: DVec3, dir: DVec3, surface: Option<String>, now: f64, pace: f64) {
        self.next_seed = self.next_seed.wrapping_add(0x9e37_79b9);
        self.list.push(Emitter {
            effect: effect.to_string(),
            pos,
            dir,
            surface,
            seed: self.next_seed,
            start: now,
            pace: pace.max(0.0),
        });
        // Keep the newest when too many run at once.
        if self.list.len() > 64 {
            self.list.remove(0);
        }
    }

    /// Particles of every running emitter at `now` (at most
    /// [`MAX_DRAWN`], nearest emitters first), dropping finished emitters.
    pub fn particles(&mut self, effects: &mut dyn FnMut(&str) -> Option<Effect>, now: f64, eye: DVec3) -> Vec<Particle> {
        let mut out = Vec::new();
        let mut keep = Vec::new();
        let mut list = std::mem::take(&mut self.list);
        list.sort_by(|a, b| a.pos.distance_squared(eye).total_cmp(&b.pos.distance_squared(eye)));
        for em in list {
            let Some(fx) = effects(&em.effect) else { continue };
            // Its own clock: slower in slow motion.
            let now = em.start + (now - em.start) * em.pace;
            if em.done(&fx, now) {
                continue;
            }
            if out.len() < MAX_DRAWN {
                em.particles(&fx, now, &mut out);
            }
            keep.push(em);
        }
        out.truncate(MAX_DRAWN);
        self.list = keep;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_valid() {
        for (n, fx) in builtin() {
            assert!(fx.problems().is_empty(), "{n}: {:?}", fx.problems());
            let back = parse(&to_text(&fx).unwrap()).unwrap();
            assert_eq!(back, fx);
        }
    }

    #[test]
    fn same_seed_same_particles_and_they_fall() {
        let fx = builtin()["sparks"].clone();
        let em = Emitter {
            effect: "sparks".into(),
            pos: DVec3::new(0.0, 10.0, 0.0),
            dir: DVec3::Y,
            surface: None,
            seed: 7,
            start: 1.0,
            pace: 1.0,
        };
        let (mut a, mut b) = (Vec::new(), Vec::new());
        em.particles(&fx, 1.1, &mut a);
        em.particles(&fx, 1.1, &mut b);
        assert_eq!(a, b);
        assert_eq!(a.len(), 30);
        // Thrown up within the cone at first...
        assert!(a.iter().all(|p| p.pos.y > 10.0));
        // ...and none left once all have died.
        let mut c = Vec::new();
        em.particles(&fx, 1.0 + fx.length() + 0.01, &mut c);
        assert!(c.is_empty());
        assert!(em.done(&fx, 1.0 + fx.length() + 0.01));
    }

    #[test]
    fn drag_matches_stepping() {
        // The closed form agrees with small Euler steps.
        let (p0, v0, g, k) = (DVec3::ZERO, DVec3::new(3.0, 5.0, 0.0), DVec3::new(0.0, -9.8, 0.0), 1.3);
        let (mut p, mut v) = (p0, v0);
        let dt = 1e-4;
        for _ in 0..10_000 {
            v += (g - v * k) * dt;
            p += v * dt;
        }
        assert!((fly(p0, v0, g, k, 1.0) - p).length() < 1e-2);
    }

    #[test]
    fn smoke_rises_and_surface_is_replaced() {
        let fx = builtin()["smoke"].clone();
        let em = Emitter {
            effect: "smoke".into(),
            pos: DVec3::ZERO,
            dir: DVec3::Y,
            surface: Some("sand".into()),
            seed: 1,
            start: 0.0,
            pace: 1.0,
        };
        let mut v = Vec::new();
        em.particles(&fx, 1.5, &mut v);
        assert!(!v.is_empty());
        assert!(v.iter().map(|p| p.pos.y).sum::<f64>() / v.len() as f64 > 0.5);
        let dust = builtin()["dust"].clone();
        let mut d = Vec::new();
        em.particles(&dust, 0.1, &mut d);
        assert!(d.iter().all(|p| p.material == "sand"));
        // Problems name the field.
        let mut bad = fx.clone();
        bad.spread = 400.0;
        assert_eq!(bad.problems()[0].0, "spread");
    }
}
