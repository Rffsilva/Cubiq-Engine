//! Sounds made from numbers: oscillators, filtered noise and envelopes.
//! Mono, 48 kHz. Loops (`*_loop`) end where they start so they can
//! repeat without a click.

use std::f32::consts::TAU;

use crate::RATE;

/// Name, description, tags, maker.
pub type SoundDef = (&'static str, &'static str, &'static [&'static str], fn() -> Vec<f32>);

pub const SOUNDS: &[SoundDef] = &[
    ("door_creak", "A wooden door creaking open.", &["house", "door"], door_creak),
    ("door_shut", "A heavy wooden door closing.", &["house", "door"], door_shut),
    (
        "chest_open",
        "A chest lid creaking open with a latch click.",
        &["treasure", "container"],
        chest_open,
    ),
    ("bell", "A village bell, one stroke.", &["village", "signal"], bell),
    (
        "gem_pickup",
        "A bright two-note chime for collecting gems.",
        &["pickup", "ui"],
        gem_pickup,
    ),
    (
        "level_up_chime",
        "A short happy arpeggio for levelling up.",
        &["ui", "reward"],
        level_up,
    ),
    ("jingle_win", "A victory fanfare, 2 s.", &["ui", "reward", "music"], jingle_win),
    ("jingle_lose", "A falling 'game over' tune, 2 s.", &["ui", "music"], jingle_lose),
    ("ui_click", "A soft interface click.", &["ui"], ui_click),
    ("ui_open", "A rising blip for opening a menu.", &["ui"], ui_open),
    ("ui_close", "A falling blip for closing a menu.", &["ui"], ui_close),
    ("ui_error", "A low double buzz: not allowed.", &["ui"], ui_error),
    ("sword_swing", "A sword cutting the air.", &["weapon", "combat"], sword_swing),
    ("sword_hit", "Metal striking metal.", &["weapon", "combat", "metal"], sword_hit),
    ("bow_shot", "A bow string twang and an arrow.", &["weapon", "combat"], bow_shot),
    ("boom", "A big explosion boom with a rumbling tail.", &["combat", "fire"], explosion),
    ("splash", "Something falling into water.", &["water"], splash),
    ("magic_cast", "A shimmering rising spell.", &["magic", "combat"], magic_cast),
    ("heal", "A soft rising chime for healing.", &["magic", "heal"], heal),
    (
        "fire_loop",
        "A crackling campfire, 4 s loop.",
        &["fire", "ambience", "loop"],
        fire_loop,
    ),
    (
        "wind_loop",
        "Wind over open land, 6 s loop.",
        &["ambience", "loop", "weather"],
        wind_loop,
    ),
    ("rain_loop", "Steady rain, 5 s loop.", &["ambience", "loop", "weather"], rain_loop),
    (
        "birds_loop",
        "Birds chirping in a forest, 6 s loop.",
        &["ambience", "loop", "forest"],
        birds_loop,
    ),
    ("wolf_howl", "A long wolf howl.", &["animal", "spooky"], wolf_howl),
    ("chicken_cluck", "A few chicken clucks.", &["animal", "farm"], chicken_cluck),
    ("sheep_baa", "A sheep's bleat.", &["animal", "farm"], sheep_baa),
    ("slime_squish", "A wet squish for slimes.", &["monster"], slime_squish),
    ("drum_hit", "A deep drum hit.", &["music"], drum_hit),
];

// ------------------------------------------------------------ the kit

fn n(seconds: f32) -> usize {
    (seconds * RATE as f32) as usize
}

fn t(i: usize) -> f32 {
    i as f32 / RATE as f32
}

/// Deterministic white noise.
struct Noise(u32);

impl Noise {
    fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9) | 1)
    }
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    fn unit(&mut self) -> f32 {
        self.next() * 0.5 + 0.5
    }
}

/// One-pole low pass.
struct Lp(f32);

impl Lp {
    fn run(&mut self, x: f32, cutoff: f32) -> f32 {
        let a = 1.0 - (-TAU * cutoff / RATE as f32).exp();
        self.0 += a * (x - self.0);
        self.0
    }
}

/// Resonant band pass (state variable filter).
#[derive(Default)]
struct Bp {
    low: f32,
    band: f32,
}

impl Bp {
    fn run(&mut self, x: f32, freq: f32, q: f32) -> f32 {
        let f = 2.0 * (std::f32::consts::PI * freq.min(RATE as f32 / 6.0) / RATE as f32).sin();
        let high = x - self.low - self.band / q;
        self.band += f * high;
        self.low += f * self.band;
        self.band
    }
}

/// Attack then exponential decay.
fn env(time: f32, attack: f32, decay: f32) -> f32 {
    if time < attack {
        time / attack.max(1e-4)
    } else {
        (-(time - attack) / decay).exp()
    }
}

/// A sine whose frequency follows `freq(t)`.
fn sweep(len: f32, freq: impl Fn(f32) -> f32, amp: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut ph = 0.0f32;
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            ph = (ph + freq(tt) / RATE as f32).fract();
            (ph * TAU).sin() * amp(tt)
        })
        .collect()
}

/// A note with a few harmonics (a soft square-ish tone).
fn note(len: f32, f: f32, attack: f32, decay: f32, bright: f32) -> Vec<f32> {
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            let p = TAU * f * tt;
            let s = p.sin() + bright * (3.0 * p).sin() / 3.0 + bright * 0.5 * (2.0 * p).sin() / 2.0;
            s * env(tt, attack, decay) * 0.5
        })
        .collect()
}

/// Mix `b` into `a` starting at `at` seconds, scaled by `gain`.
fn mix(a: &mut Vec<f32>, b: &[f32], at: f32, gain: f32) {
    let o = n(at);
    if a.len() < o + b.len() {
        a.resize(o + b.len(), 0.0);
    }
    for (i, x) in b.iter().enumerate() {
        a[o + i] += x * gain;
    }
}

/// Scale so the loudest sample is `peak`, with short fades at the ends.
fn finish(mut v: Vec<f32>, peak: f32) -> Vec<f32> {
    let fade = n(0.004).min(v.len() / 4);
    let len = v.len();
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        v[i] *= g;
        v[len - 1 - i] *= g;
    }
    let m = v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if m > 0.0 {
        for x in &mut v {
            *x *= peak / m;
        }
    }
    v
}

/// Make a loop seamless: cross-fade the last `xf` seconds into the start.
fn looped(mut v: Vec<f32>, xf: f32) -> Vec<f32> {
    let k = n(xf).min(v.len() / 3);
    let len = v.len();
    for i in 0..k {
        let g = i as f32 / k as f32;
        v[i] = v[i] * g + v[len - k + i] * (1.0 - g);
    }
    v.truncate(len - k);
    let m = v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    for x in &mut v {
        *x *= 0.7 / m.max(1e-6);
    }
    v
}

/// Filtered noise burst: band-passed at `freq(t)`, shaped by `amp(t)`.
fn noise_band(len: f32, seed: u32, q: f32, freq: impl Fn(f32) -> f32, amp: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut r = Noise::new(seed);
    let mut bp = Bp::default();
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            bp.run(r.next(), freq(tt), q) * amp(tt)
        })
        .collect()
}

/// A creak: a buzzy tone whose pitch wobbles, through a wooden body.
fn creak(len: f32, f0: f32, f1: f32, seed: u32) -> Vec<f32> {
    let mut r = Noise::new(seed);
    let mut ph = 0.0f32;
    let mut bp = Bp::default();
    let mut bp2 = Bp::default();
    let mut wob = 0.0f32;
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            let u = tt / len;
            wob += (r.next() * 0.5 - wob) * 0.0008;
            let f = (f0 + (f1 - f0) * u) * (1.0 + wob * 0.6 + 0.08 * (TAU * 7.0 * tt).sin());
            ph = (ph + f / RATE as f32).fract();
            // Stick-slip: a sharp pulse each cycle.
            let pulse = if ph < 0.08 { 1.0 - ph / 0.08 } else { 0.0 };
            let body = bp.run(pulse, 900.0, 4.0) + 0.6 * bp2.run(pulse, 2300.0, 6.0);
            body * (u * 8.0).min(1.0) * ((1.0 - u) * 6.0).min(1.0)
        })
        .collect()
}

/// A wooden knock: low thud plus a short resonant body.
fn knock(len: f32, freq: f32, seed: u32) -> Vec<f32> {
    let mut r = Noise::new(seed);
    let mut lp = Lp(0.0);
    let mut bp = Bp::default();
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            let x = r.next() * env(tt, 0.001, 0.02);
            let thud = (TAU * freq * 0.5 * tt).sin() * env(tt, 0.002, 0.09);
            lp.run(x, 1800.0) * 0.8 + bp.run(x, freq, 8.0) * 1.5 + thud
        })
        .collect()
}

/// Inharmonic ringing partials: bells, metal.
fn ring(len: f32, f: f32, partials: &[(f32, f32, f32)]) -> Vec<f32> {
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            partials
                .iter()
                .map(|&(ratio, amp, decay)| (TAU * f * ratio * tt).sin() * amp * env(tt, 0.002, decay))
                .sum()
        })
        .collect()
}

fn midi(k: f32) -> f32 {
    440.0 * 2f32.powf((k - 69.0) / 12.0)
}

// ------------------------------------------------------------ sounds

fn door_creak() -> Vec<f32> {
    let mut v = creak(1.1, 160.0, 260.0, 1);
    mix(&mut v, &knock(0.2, 220.0, 2), 0.0, 0.3);
    finish(v, 0.8)
}

fn door_shut() -> Vec<f32> {
    let mut v = knock(0.6, 140.0, 3);
    mix(&mut v, &knock(0.25, 320.0, 4), 0.03, 0.4);
    let rattle = ring(0.3, 900.0, &[(1.0, 0.2, 0.04), (1.7, 0.15, 0.03)]);
    mix(&mut v, &rattle, 0.02, 0.5);
    finish(v, 0.9)
}

fn chest_open() -> Vec<f32> {
    let mut v = ring(0.12, 2400.0, &[(1.0, 0.6, 0.015), (1.5, 0.4, 0.01)]);
    mix(&mut v, &creak(0.7, 220.0, 330.0, 5), 0.08, 1.0);
    finish(v, 0.8)
}

fn bell() -> Vec<f32> {
    let v = ring(
        3.0,
        330.0,
        &[
            (0.5, 0.5, 2.2),
            (1.0, 1.0, 1.6),
            (1.19, 0.5, 1.2),
            (1.5, 0.35, 0.9),
            (2.0, 0.4, 0.7),
            (2.74, 0.25, 0.4),
            (3.76, 0.15, 0.25),
        ],
    );
    finish(v, 0.85)
}

fn gem_pickup() -> Vec<f32> {
    let mut v = note(0.25, midi(88.0), 0.003, 0.08, 0.2);
    mix(&mut v, &note(0.45, midi(95.0), 0.003, 0.18, 0.2), 0.07, 1.0);
    finish(v, 0.7)
}

fn level_up() -> Vec<f32> {
    let mut v = Vec::new();
    for (k, key) in [72.0, 76.0, 79.0, 84.0].iter().enumerate() {
        mix(&mut v, &note(0.5, midi(*key), 0.005, 0.18, 0.6), k as f32 * 0.09, 1.0);
    }
    mix(&mut v, &note(0.6, midi(88.0), 0.005, 0.3, 0.3), 0.36, 0.7);
    finish(v, 0.75)
}

fn jingle_win() -> Vec<f32> {
    let mut v = Vec::new();
    let tune = [
        (67.0, 0.0, 0.15),
        (72.0, 0.15, 0.15),
        (76.0, 0.3, 0.15),
        (79.0, 0.45, 0.35),
        (76.0, 0.85, 0.15),
        (79.0, 1.0, 0.9),
    ];
    for (k, at, len) in tune {
        mix(&mut v, &note(len + 0.2, midi(k), 0.005, len * 0.8, 0.7), at, 1.0);
        mix(&mut v, &note(len + 0.2, midi(k - 12.0), 0.005, len * 0.8, 0.3), at, 0.4);
    }
    mix(&mut v, &note(1.0, midi(60.0), 0.01, 0.5, 0.2), 1.0, 0.5);
    finish(v, 0.75)
}

fn jingle_lose() -> Vec<f32> {
    let mut v = Vec::new();
    let tune = [(67.0, 0.0), (66.0, 0.35), (65.0, 0.7), (64.0, 1.05)];
    for (i, (k, at)) in tune.iter().enumerate() {
        let len = if i == 3 { 1.0 } else { 0.4 };
        let wob: Vec<f32> = sweep(
            len,
            |tt| midi(*k) * (1.0 + 0.01 * (TAU * 5.0 * tt).sin()),
            |tt| env(tt, 0.01, len * 0.6) * 0.5,
        );
        mix(&mut v, &wob, *at, 1.0);
    }
    finish(v, 0.7)
}

fn ui_click() -> Vec<f32> {
    let mut v = noise_band(0.03, 6, 3.0, |_| 3000.0, |tt| env(tt, 0.0005, 0.006));
    mix(&mut v, &sweep(0.03, |_| 1800.0, |tt| env(tt, 0.0005, 0.008) * 0.4), 0.0, 1.0);
    finish(v, 0.6)
}

fn ui_open() -> Vec<f32> {
    finish(sweep(0.12, |tt| 600.0 + tt * 8000.0, |tt| env(tt, 0.003, 0.05)), 0.6)
}

fn ui_close() -> Vec<f32> {
    finish(sweep(0.12, |tt| 1500.0 - tt * 7000.0, |tt| env(tt, 0.003, 0.05)), 0.6)
}

fn ui_error() -> Vec<f32> {
    let buzz = |len: f32| -> Vec<f32> {
        (0..n(len))
            .map(|i| {
                let tt = t(i);
                let saw = (130.0 * tt).fract() * 2.0 - 1.0;
                saw * if tt < len - 0.01 { 1.0 } else { 0.0 } * 0.5
            })
            .collect()
    };
    let mut v = buzz(0.11);
    mix(&mut v, &buzz(0.11), 0.16, 1.0);
    let mut lp = Lp(0.0);
    let v = v.iter().map(|x| lp.run(*x, 1200.0)).collect();
    finish(v, 0.6)
}

fn sword_swing() -> Vec<f32> {
    finish(
        noise_band(
            0.35,
            7,
            4.0,
            |tt| 500.0 + 3500.0 * (std::f32::consts::PI * tt / 0.35).sin(),
            |tt| (std::f32::consts::PI * tt / 0.35).sin().powi(2),
        ),
        0.7,
    )
}

fn sword_hit() -> Vec<f32> {
    let mut v = ring(
        1.2,
        1250.0,
        &[
            (1.0, 0.6, 0.5),
            (1.48, 0.5, 0.35),
            (2.13, 0.35, 0.25),
            (2.9, 0.3, 0.15),
            (4.1, 0.2, 0.08),
        ],
    );
    mix(&mut v, &noise_band(0.08, 8, 1.0, |_| 4000.0, |tt| env(tt, 0.0005, 0.015)), 0.0, 1.5);
    finish(v, 0.85)
}

fn bow_shot() -> Vec<f32> {
    // A plucked string (Karplus-Strong) then a quick whoosh.
    let period = (RATE as f32 / 98.0) as usize;
    let mut r = Noise::new(9);
    let mut buf: Vec<f32> = (0..period).map(|_| r.next()).collect();
    let mut v = Vec::with_capacity(n(0.6));
    for i in 0..n(0.6) {
        let j = i % period;
        let next = buf[(j + 1) % period];
        let out = buf[j];
        buf[j] = 0.5 * (out + next) * 0.996;
        v.push(out * 0.6);
    }
    mix(
        &mut v,
        &noise_band(0.25, 10, 3.0, |tt| 3000.0 - tt * 6000.0, |tt| env(tt, 0.02, 0.06)),
        0.02,
        0.8,
    );
    finish(v, 0.8)
}

fn explosion() -> Vec<f32> {
    let len = 2.4;
    let mut r = Noise::new(11);
    let mut lp = Lp(0.0);
    let mut lp2 = Lp(0.0);
    let v = (0..n(len))
        .map(|i| {
            let tt = t(i);
            let cutoff = 200.0 + 4000.0 * (-tt * 6.0).exp();
            let crack = lp.run(r.next(), cutoff) * env(tt, 0.002, 0.6);
            let boom = (TAU * (45.0 + 30.0 * (-tt * 8.0).exp()) * tt).sin() * env(tt, 0.004, 0.5);
            let rumble = lp2.run(r.next(), 120.0) * 4.0 * env(tt, 0.05, 1.0);
            crack * 1.2 + boom + rumble
        })
        .collect();
    finish(v, 0.95)
}

fn splash() -> Vec<f32> {
    let mut v = noise_band(0.7, 12, 0.8, |tt| 2500.0 - tt * 2500.0, |tt| env(tt, 0.004, 0.18));
    let mut r = Noise::new(13);
    for k in 0..9 {
        let at = 0.05 + r.unit() * 0.5;
        let f = 500.0 + r.unit() * 900.0;
        let bubble = sweep(0.08, move |tt| f * (1.0 + tt * 12.0), |tt| env(tt, 0.002, 0.025));
        mix(&mut v, &bubble, at, 0.35 - k as f32 * 0.02);
    }
    finish(v, 0.8)
}

fn magic_cast() -> Vec<f32> {
    let len = 1.4;
    let mut v: Vec<f32> = Vec::new();
    for (k, ratio) in [1.0f32, 1.25, 1.5, 2.0].iter().enumerate() {
        let r = *ratio;
        let s = sweep(
            len,
            move |tt| 330.0 * r * (1.0 + tt * 0.6) * (1.0 + 0.02 * (TAU * 6.0 * tt + k as f32).sin()),
            |tt| (tt / 0.3).min(1.0) * ((len - tt) / 0.5).clamp(0.0, 1.0) * 0.3,
        );
        mix(&mut v, &s, 0.0, 1.0);
    }
    mix(
        &mut v,
        &noise_band(len, 14, 6.0, |tt| 3000.0 + 4000.0 * tt, |tt| (tt / len) * 0.4),
        0.0,
        1.0,
    );
    finish(v, 0.75)
}

fn heal() -> Vec<f32> {
    let mut v = Vec::new();
    for (k, key) in [72.0f32, 76.0, 79.0, 83.0, 86.0].iter().enumerate() {
        let f = midi(*key);
        mix(
            &mut v,
            &sweep(0.9, move |_| f, |tt| env(tt, 0.03, 0.35) * 0.4),
            k as f32 * 0.12,
            1.0,
        );
    }
    finish(v, 0.65)
}

fn fire_loop() -> Vec<f32> {
    let len = 4.4;
    let mut r = Noise::new(15);
    let mut lp = Lp(0.0);
    let mut v: Vec<f32> = (0..n(len)).map(|_| lp.run(r.next(), 500.0) * 0.8).collect();
    let mut pr = Noise::new(16);
    for _ in 0..70 {
        let at = pr.unit() * (len - 0.05);
        let f = 1500.0 + pr.unit() * 4000.0;
        let gain = 0.15 + pr.unit() * 0.5;
        let pop = noise_band(0.03, pr.0, 2.0, move |_| f, |tt| env(tt, 0.0003, 0.004));
        mix(&mut v, &pop, at, gain);
    }
    looped(v, 0.4)
}

fn wind_loop() -> Vec<f32> {
    let len = 6.6;
    let mut r = Noise::new(17);
    let mut bp = Bp::default();
    let v: Vec<f32> = (0..n(len))
        .map(|i| {
            let tt = t(i);
            let gust = 0.6 + 0.4 * (TAU * tt / 3.3).sin() * (TAU * tt / 1.1 + 1.0).sin().abs();
            bp.run(r.next(), 300.0 + 500.0 * gust, 1.5) * gust
        })
        .collect();
    looped(v, 0.6)
}

fn rain_loop() -> Vec<f32> {
    let len = 5.5;
    let mut r = Noise::new(18);
    let mut lp = Lp(0.0);
    let mut v: Vec<f32> = (0..n(len))
        .map(|_| {
            let x = r.next();
            x - lp.run(x, 1500.0)
        })
        .map(|x| x * 0.35)
        .collect();
    let mut pr = Noise::new(19);
    for _ in 0..400 {
        let at = pr.unit() * (len - 0.02);
        let f = 2000.0 + pr.unit() * 5000.0;
        mix(
            &mut v,
            &noise_band(0.012, pr.0, 4.0, move |_| f, |tt| env(tt, 0.0002, 0.003)),
            at,
            0.2 + pr.unit() * 0.3,
        );
    }
    looped(v, 0.5)
}

fn chirp(f: f32, len: f32) -> Vec<f32> {
    sweep(
        len,
        move |tt| f * (1.0 + 0.4 * (TAU * tt / len).sin()) + 400.0 * (TAU * 30.0 * tt).sin(),
        move |tt| (std::f32::consts::PI * tt / len).sin().powi(2) * 0.4,
    )
}

fn birds_loop() -> Vec<f32> {
    let len = 6.5;
    let mut v = vec![0.0; n(len)];
    let mut r = Noise::new(20);
    let mut at = 0.1;
    while at < len - 0.6 {
        let f = 2500.0 + r.unit() * 2500.0;
        let notes = 2 + (r.unit() * 4.0) as i32;
        for k in 0..notes {
            let l = 0.05 + r.unit() * 0.08;
            mix(
                &mut v,
                &chirp(f * (1.0 + 0.1 * k as f32), l),
                at + k as f32 * 0.11,
                0.5 + r.unit() * 0.5,
            );
        }
        at += 0.4 + r.unit() * 0.9;
    }
    let mut wind = Noise::new(21);
    let mut lp = Lp(0.0);
    for x in &mut v {
        *x += lp.run(wind.next(), 300.0) * 0.15;
    }
    v.truncate(n(len));
    looped(v, 0.5)
}

fn wolf_howl() -> Vec<f32> {
    let len = 2.8;
    let f = |tt: f32| {
        let u = tt / len;
        let base = if u < 0.25 {
            380.0 + u * 4.0 * 300.0
        } else {
            680.0 - (u - 0.25) * 280.0
        };
        base * (1.0 + 0.012 * (TAU * 5.5 * tt).sin())
    };
    let amp = |tt: f32| (tt / 0.3).min(1.0) * ((len - tt) / 0.6).clamp(0.0, 1.0);
    let mut v = sweep(len, f, amp);
    let h2 = sweep(len, move |tt| f(tt) * 2.0, move |tt| amp(tt) * 0.3);
    let h3 = sweep(len, move |tt| f(tt) * 3.0, move |tt| amp(tt) * 0.12);
    mix(&mut v, &h2, 0.0, 1.0);
    mix(&mut v, &h3, 0.0, 1.0);
    finish(v, 0.75)
}

/// A buzzy voice through two formant filters.
fn voice(len: f32, f: impl Fn(f32) -> f32, f1: f32, f2: f32, amp: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut ph = 0.0f32;
    let (mut a, mut b) = (Bp::default(), Bp::default());
    (0..n(len))
        .map(|i| {
            let tt = t(i);
            ph = (ph + f(tt) / RATE as f32).fract();
            let saw = ph * 2.0 - 1.0;
            (a.run(saw, f1, 5.0) + 0.7 * b.run(saw, f2, 6.0)) * amp(tt)
        })
        .collect()
}

fn chicken_cluck() -> Vec<f32> {
    let mut v = Vec::new();
    for (k, at) in [0.0f32, 0.18, 0.33, 0.62].iter().enumerate() {
        let l = if k == 3 { 0.25 } else { 0.09 };
        let c = voice(
            l,
            move |tt| 420.0 + 300.0 * (tt / l),
            900.0,
            2400.0,
            move |tt| env(tt, 0.004, l * 0.4),
        );
        mix(&mut v, &c, *at, 1.0);
    }
    finish(v, 0.7)
}

fn sheep_baa() -> Vec<f32> {
    let len = 0.9;
    let v = voice(
        len,
        |tt| 330.0 * (1.0 + 0.06 * (TAU * 9.0 * tt).sin()),
        700.0,
        1800.0,
        |tt| (tt / 0.05).min(1.0) * ((len - tt) / 0.3).clamp(0.0, 1.0),
    );
    finish(v, 0.7)
}

fn slime_squish() -> Vec<f32> {
    let mut v = noise_band(0.35, 22, 3.0, |tt| 400.0 + 1200.0 * tt, |tt| env(tt, 0.01, 0.08));
    mix(
        &mut v,
        &sweep(0.2, |tt| 180.0 + 500.0 * tt, |tt| env(tt, 0.005, 0.05) * 0.6),
        0.02,
        1.0,
    );
    finish(v, 0.7)
}

fn drum_hit() -> Vec<f32> {
    let mut v = sweep(0.8, |tt| 60.0 + 80.0 * (-tt * 25.0).exp(), |tt| env(tt, 0.001, 0.25));
    mix(&mut v, &noise_band(0.1, 23, 1.0, |_| 1200.0, |tt| env(tt, 0.0005, 0.02)), 0.0, 0.6);
    finish(v, 0.9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loops_join_without_a_jump() {
        for (name, _, _, f) in SOUNDS {
            if name.ends_with("_loop") {
                let v = f();
                let (a, b) = (v[0], v[v.len() - 1]);
                assert!((a - b).abs() < 0.25, "{name}: {a} vs {b}");
                assert!(v.len() as f32 / RATE as f32 >= 3.0, "{name} too short to loop");
            }
        }
    }
}
