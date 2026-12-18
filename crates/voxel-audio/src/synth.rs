//! Built-in sounds, made from numbers rather than recordings: each is a
//! short burst of filtered noise and ringing tones shaped like the
//! surface it comes from (stone clicks, wood knocks, metal rings, grass
//! rustles). The same name, surface and variant always give the same
//! samples, on every machine.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::RATE;

/// What a surface sounds like. Every material maps to one (by name).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    #[default]
    Stone,
    Dirt,
    Grass,
    Sand,
    Snow,
    Wood,
    Metal,
    Glass,
    Water,
}

impl Surface {
    pub const ALL: [Surface; 9] = [
        Surface::Stone,
        Surface::Dirt,
        Surface::Grass,
        Surface::Sand,
        Surface::Snow,
        Surface::Wood,
        Surface::Metal,
        Surface::Glass,
        Surface::Water,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Surface::Stone => "stone",
            Surface::Dirt => "dirt",
            Surface::Grass => "grass",
            Surface::Sand => "sand",
            Surface::Snow => "snow",
            Surface::Wood => "wood",
            Surface::Metal => "metal",
            Surface::Glass => "glass",
            Surface::Water => "water",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == s)
    }

    /// The surface a material sounds like, from words in its name
    /// ("brick_red" is stone, "oak_planks" wood). Unknown names: stone.
    pub fn of_material(name: &str) -> Self {
        let n = name.to_ascii_lowercase();
        let has = |w: &[&str]| w.iter().any(|x| n.contains(x));
        if has(&["water", "lava", "mud"]) {
            Surface::Water
        } else if has(&["snow"]) {
            Surface::Snow
        } else if has(&["grass", "moss", "leaf", "leaves", "hay", "flower"]) {
            Surface::Grass
        } else if has(&["sand", "gravel"]) {
            Surface::Sand
        } else if has(&["dirt", "soil", "earth", "clay"]) {
            Surface::Dirt
        } else if has(&["wood", "bark", "plank", "log", "oak", "pine"]) {
            Surface::Wood
        } else if has(&["metal", "iron", "steel", "gold", "copper", "lattice"]) {
            Surface::Metal
        } else if has(&["glass", "ice", "crystal"]) {
            Surface::Glass
        } else {
            Surface::Stone
        }
    }
}

/// Built-in sound names and what they are for.
pub const SOUNDS: &[(&str, &str)] = &[
    ("step", "a footstep on the surface"),
    ("land", "landing after a jump or a fall"),
    ("jump", "pushing off the ground"),
    ("dig", "voxels dug away"),
    ("build", "voxels placed"),
    ("break", "a piece of the world breaking off"),
    ("impact", "something heavy hitting the surface"),
    ("coin", "a pick-up chime"),
    ("beep", "a short interface beep"),
    ("goal", "a short rising fanfare"),
    ("hurt", "a dull hit"),
    ("whoosh", "something fast going past"),
];

pub fn is_builtin(name: &str) -> bool {
    SOUNDS.iter().any(|s| s.0 == name)
}

/// Small deterministic noise.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9) ^ 0x1234_5678 | 1)
    }
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// One-pole low-pass.
struct Lp {
    a: f32,
    y: f32,
}

impl Lp {
    fn new(cut: f32) -> Self {
        Self {
            a: 1.0 - (-2.0 * std::f32::consts::PI * cut / RATE as f32).exp(),
            y: 0.0,
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        self.y += self.a * (x - self.y);
        self.y
    }
}

/// One-pole high-pass.
struct Hp(Lp);

impl Hp {
    fn new(cut: f32) -> Self {
        Self(Lp::new(cut))
    }
    fn run(&mut self, x: f32) -> f32 {
        x - self.0.run(x)
    }
}

fn len(s: f32) -> usize {
    (s * RATE as f32) as usize
}

/// A sound being built: add layers at times, then finish.
struct Buf(Vec<f32>);

impl Buf {
    fn new(seconds: f32) -> Self {
        Self(vec![0.0; len(seconds)])
    }

    /// Filtered noise with a fast attack and an exponential decay.
    #[allow(clippy::too_many_arguments)]
    fn noise(&mut self, rng: &mut Rng, at: f32, decay: f32, lp: f32, hp: f32, gain: f32) {
        let (mut l, mut h) = (Lp::new(lp), Hp::new(hp));
        let start = len(at);
        let n = len(decay * 6.0).min(self.0.len().saturating_sub(start));
        let attack = len(0.002).max(1) as f32;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let env = (i as f32 / attack).min(1.0) * (-t / decay).exp();
            self.0[start + i] += h.run(l.run(rng.next())) * env * gain;
        }
    }

    /// A ringing tone (a mode of the struck thing), optionally gliding.
    fn ring(&mut self, at: f32, freq: f32, to: f32, decay: f32, gain: f32) {
        let start = len(at);
        let n = len(decay * 6.0).min(self.0.len().saturating_sub(start));
        let mut ph = 0.0f32;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let f = freq + (to - freq) * (t / (decay * 6.0)).min(1.0);
            ph += f / RATE as f32;
            let env = (i as f32 / 48.0).min(1.0) * (-t / decay).exp();
            self.0[start + i] += (ph * std::f32::consts::TAU).sin() * env * gain;
        }
    }

    /// Many tiny grains over a span (sand, snow, gravel, rustling).
    #[allow(clippy::too_many_arguments)]
    fn grains(&mut self, rng: &mut Rng, at: f32, span: f32, count: usize, lp: f32, hp: f32, gain: f32) {
        for _ in 0..count {
            let t = at + (rng.next() * 0.5 + 0.5) * span;
            let g = gain * (0.4 + 0.6 * (rng.next() * 0.5 + 0.5)) * (1.0 - (t - at) / span * 0.6);
            self.noise(rng, t, 0.004, lp, hp, g);
        }
    }

    /// The sound of hitting a surface, `hard` 0..1.
    fn hit(&mut self, rng: &mut Rng, at: f32, s: Surface, hard: f32, pitch: f32) {
        let g = 0.35 + 0.65 * hard;
        match s {
            Surface::Stone => {
                self.noise(rng, at, 0.018, 7000.0, 300.0, 0.9 * g);
                self.ring(at, 1100.0 * pitch, 1000.0 * pitch, 0.012, 0.25 * g);
                self.ring(at, 2500.0 * pitch, 2400.0 * pitch, 0.008, 0.12 * g);
            }
            Surface::Dirt => {
                self.noise(rng, at, 0.045, 1400.0, 60.0, 1.0 * g);
                self.ring(at, 110.0 * pitch, 80.0 * pitch, 0.04, 0.5 * g);
            }
            Surface::Grass => {
                self.grains(rng, at, 0.12, 18, 5000.0, 900.0, 0.6 * g);
                self.noise(rng, at, 0.04, 900.0, 80.0, 0.4 * g);
            }
            Surface::Sand => {
                self.grains(rng, at, 0.10, 30, 7000.0, 1500.0, 0.7 * g);
                self.noise(rng, at, 0.03, 1200.0, 100.0, 0.35 * g);
            }
            Surface::Snow => {
                self.grains(rng, at, 0.16, 26, 3500.0, 700.0, 0.7 * g);
                self.noise(rng, at, 0.05, 800.0, 60.0, 0.3 * g);
            }
            Surface::Wood => {
                self.noise(rng, at, 0.012, 3000.0, 150.0, 0.6 * g);
                self.ring(at, 210.0 * pitch, 190.0 * pitch, 0.05, 0.6 * g);
                self.ring(at, 560.0 * pitch, 540.0 * pitch, 0.03, 0.3 * g);
            }
            Surface::Metal => {
                self.noise(rng, at, 0.008, 9000.0, 1000.0, 0.5 * g);
                for (f, d, a) in [(830.0, 0.25, 0.30), (1270.0, 0.2, 0.22), (2210.0, 0.14, 0.15), (3470.0, 0.09, 0.08)] {
                    self.ring(at, f * pitch, f * pitch, d * (0.5 + hard), a * g);
                }
            }
            Surface::Glass => {
                self.noise(rng, at, 0.006, 12000.0, 2500.0, 0.5 * g);
                self.ring(at, 2350.0 * pitch, 2350.0 * pitch, 0.09, 0.25 * g);
                self.ring(at, 3800.0 * pitch, 3800.0 * pitch, 0.06, 0.15 * g);
            }
            Surface::Water => {
                self.noise(rng, at, 0.09, 1800.0, 120.0, 0.8 * g);
                for k in 0..3 {
                    let t = at + 0.02 + k as f32 * 0.035 * (1.0 + rng.next() * 0.3);
                    let f = (500.0 + 300.0 * (rng.next() + 1.0)) * pitch;
                    self.ring(t, f, f * 1.8, 0.015, 0.2 * g);
                }
            }
        }
    }

    fn finish(mut self, gain: f32) -> Vec<f32> {
        // Trim silence at the end and keep peaks below full scale.
        let last = self.0.iter().rposition(|x| x.abs() > 1e-4).map_or(1, |i| i + 1);
        self.0.truncate(last);
        let peak = self.0.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
        let k = gain / peak.max(gain);
        // Fade the last 5 ms.
        let n = self.0.len();
        let fade = len(0.005).min(n);
        for (i, x) in self.0.iter_mut().enumerate() {
            *x *= k;
            if i + fade >= n {
                *x *= (n - i) as f32 / fade as f32;
            }
        }
        self.0
    }
}

/// A built-in sound: mono samples at [`RATE`], peaks below 1. `variant`
/// changes the noise and the pitch slightly (so repeated footsteps differ).
pub fn synth(name: &str, surface: Surface, variant: u32) -> Option<Vec<f32>> {
    let mut rng = Rng::new(variant.wrapping_mul(7919).wrapping_add(surface as u32 * 131 + name.len() as u32));
    let pitch = 1.0 + rng.next() * 0.05;
    let s = surface;
    let out = match name {
        "step" => {
            let mut b = Buf::new(0.4);
            b.hit(&mut rng, 0.0, s, 0.3, pitch);
            b.finish(0.45)
        }
        "jump" => {
            let mut b = Buf::new(0.3);
            b.hit(&mut rng, 0.0, s, 0.15, pitch * 1.1);
            b.noise(&mut rng, 0.0, 0.05, 1500.0, 200.0, 0.2);
            b.finish(0.35)
        }
        "land" => {
            let mut b = Buf::new(0.6);
            b.hit(&mut rng, 0.0, s, 0.8, pitch * 0.9);
            b.ring(0.0, 75.0, 50.0, 0.07, 0.8);
            b.hit(&mut rng, 0.05, s, 0.3, pitch);
            b.finish(0.8)
        }
        "dig" => {
            let mut b = Buf::new(0.6);
            for k in 0..4 {
                b.hit(
                    &mut rng,
                    k as f32 * 0.055,
                    s,
                    0.7 - k as f32 * 0.12,
                    pitch * (1.0 - k as f32 * 0.04),
                );
            }
            b.noise(&mut rng, 0.0, 0.12, 900.0, 60.0, 0.35);
            b.finish(0.75)
        }
        "build" => {
            let mut b = Buf::new(0.4);
            b.hit(&mut rng, 0.0, s, 0.6, pitch * 1.05);
            b.ring(0.0, 320.0 * pitch, 300.0 * pitch, 0.03, 0.4);
            b.finish(0.7)
        }
        "break" => {
            let mut b = Buf::new(1.6);
            b.noise(&mut rng, 0.0, 0.025, 12000.0, 1800.0, 1.0);
            b.hit(&mut rng, 0.01, s, 1.0, pitch * 0.8);
            b.noise(&mut rng, 0.02, 0.35, 350.0, 25.0, 1.2);
            for k in 0..6 {
                let t = 0.05 + k as f32 * 0.07 + rng.next().abs() * 0.04;
                b.hit(&mut rng, t, s, 0.5, pitch * 0.9);
            }
            b.finish(0.95)
        }
        "impact" => {
            let mut b = Buf::new(0.9);
            b.ring(0.0, 90.0 * pitch, 55.0 * pitch, 0.08, 1.0);
            b.hit(&mut rng, 0.0, s, 1.0, pitch * 0.85);
            b.noise(&mut rng, 0.0, 0.12, 500.0, 30.0, 0.6);
            b.finish(0.9)
        }
        "coin" => {
            let mut b = Buf::new(0.6);
            b.ring(0.0, 988.0, 988.0, 0.04, 0.6);
            b.ring(0.07, 1319.0, 1319.0, 0.07, 0.6);
            b.ring(0.07, 2638.0, 2638.0, 0.03, 0.1);
            b.finish(0.6)
        }
        "beep" => {
            let mut b = Buf::new(0.2);
            b.ring(0.0, 880.0, 880.0, 0.03, 0.6);
            b.finish(0.45)
        }
        "goal" => {
            let mut b = Buf::new(1.2);
            for (k, f) in [523.25f32, 659.25, 783.99, 1046.5].iter().enumerate() {
                let t = k as f32 * 0.11;
                b.ring(t, *f, *f, if k == 3 { 0.12 } else { 0.05 }, 0.5);
                b.ring(t, f * 2.0, f * 2.0, 0.03, 0.1);
            }
            b.finish(0.65)
        }
        "hurt" => {
            let mut b = Buf::new(0.6);
            b.ring(0.0, 160.0 * pitch, 70.0 * pitch, 0.05, 0.9);
            b.noise(&mut rng, 0.0, 0.04, 1200.0, 100.0, 0.5);
            b.finish(0.75)
        }
        "whoosh" => {
            let mut b = Buf::new(0.6);
            let n = len(0.5);
            let mut lp = Lp::new(300.0);
            let mut hp = Hp::new(150.0);
            for (i, v) in b.0.iter_mut().take(n).enumerate() {
                let t = i as f32 / n as f32;
                lp.a = 1.0 - (-2.0 * std::f32::consts::PI * (300.0 + 2500.0 * t) / RATE as f32).exp();
                let env = (t * std::f32::consts::PI).sin().powi(2);
                *v += hp.run(lp.run(rng.next())) * env;
            }
            b.finish(0.6)
        }
        _ => return None,
    };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_on_every_surface_is_short_loud_enough_and_repeatable() {
        for (name, _) in SOUNDS {
            for s in Surface::ALL {
                let a = synth(name, s, 1).unwrap();
                assert!(!a.is_empty() && a.len() < RATE as usize * 2, "{name} {s:?} {}", a.len());
                let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(peak > 0.1 && peak <= 1.0, "{name} {s:?} {peak}");
                assert_eq!(a, synth(name, s, 1).unwrap());
            }
        }
        assert_ne!(synth("step", Surface::Stone, 1), synth("step", Surface::Stone, 2));
        assert!(synth("nope", Surface::Stone, 0).is_none());
        assert_eq!(Surface::of_material("brick_red"), Surface::Stone);
        assert_eq!(Surface::of_material("bark"), Surface::Wood);
        assert_eq!(Surface::of_material("grass"), Surface::Grass);
    }
}
