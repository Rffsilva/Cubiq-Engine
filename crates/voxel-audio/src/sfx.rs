//! Sound effects designed from numbers or from words, in the manner of
//! the classic game sound generators: one oscillator (square, saw, sine,
//! triangle or noise) with a pitch that slides, vibrato, an arpeggio jump,
//! a duty sweep, an attack-sustain-decay envelope, low- and high-pass
//! filters and an optional repeat. `preset` gives a starting point per
//! kind of sound ("coin", "jump", "explosion"...), `seed` a variation of
//! it, and `from_words` reads plain words ("a low, long, metallic
//! explosion") into settings. The same settings give the same samples on
//! every machine.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::RATE;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    #[default]
    Square,
    Saw,
    Sine,
    Triangle,
    Noise,
}

/// Everything that shapes a designed sound. Times are seconds, pitches Hz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct SfxParams {
    pub wave: Wave,
    /// Starting pitch, Hz (20 to 8000).
    pub freq: f32,
    /// Pitch change per second, in octaves (+ rises, - falls).
    pub slide: f32,
    /// Change of the slide per second (a curve).
    pub slide_accel: f32,
    /// Lowest pitch the slide may reach, Hz.
    pub min_freq: f32,
    /// Vibrato depth (share of the pitch, 0 to 0.5) and speed (Hz).
    pub vibrato_depth: f32,
    pub vibrato_speed: f32,
    /// Jump the pitch by this factor (2 = an octave up) after `arp_time`.
    pub arp_mult: f32,
    pub arp_time: f32,
    /// Square-wave duty (0.05 to 0.5) and its change per second.
    pub duty: f32,
    pub duty_sweep: f32,
    pub attack: f32,
    pub sustain: f32,
    /// Extra loudness at the start of the sustain (0 to 1): a punch.
    pub punch: f32,
    pub decay: f32,
    /// Low-pass cut-off, Hz (0: off); its change per second, in octaves.
    pub lowpass: f32,
    pub lowpass_sweep: f32,
    /// High-pass cut-off, Hz (0: off).
    pub highpass: f32,
    /// Start the pitch again every this many seconds (0: never).
    pub repeat: f32,
    /// A short echo: delay in seconds (0: off) and feedback (0 to 0.8).
    pub echo: f32,
    pub echo_feedback: f32,
    /// Overall loudness, 0 to 1.
    pub volume: f32,
}

impl Default for SfxParams {
    fn default() -> Self {
        Self {
            wave: Wave::Square,
            freq: 440.0,
            slide: 0.0,
            slide_accel: 0.0,
            min_freq: 20.0,
            vibrato_depth: 0.0,
            vibrato_speed: 6.0,
            arp_mult: 1.0,
            arp_time: 0.0,
            duty: 0.5,
            duty_sweep: 0.0,
            attack: 0.0,
            sustain: 0.1,
            punch: 0.0,
            decay: 0.2,
            lowpass: 0.0,
            lowpass_sweep: 0.0,
            highpass: 0.0,
            repeat: 0.0,
            echo: 0.0,
            echo_feedback: 0.3,
            volume: 0.7,
        }
    }
}

/// Longest designed sound, seconds.
pub const MAX_SECONDS: f32 = 8.0;

/// The kinds of sound `preset` knows, with what they are for.
pub const PRESETS: &[(&str, &str)] = &[
    ("coin", "picking up a coin or point: a bright jump up"),
    ("powerup", "a power-up or level up: a rising, wobbling tone"),
    ("jump", "a jump: a quick upward slide"),
    ("land", "landing: a short low thud"),
    ("hit", "a hit or hurt: a short harsh drop"),
    ("explosion", "an explosion: long falling noise"),
    ("laser", "a shot or laser: a fast falling zap"),
    ("blip", "a menu blip or select: a tiny beep"),
    ("door", "a mechanical door or switch: a low buzz that slides"),
    ("magic", "a spell or sparkle: a shimmering rising tone with echo"),
    ("alarm", "a warning or alarm: a repeating siren"),
    ("step", "a footstep: a soft short tick of noise"),
    ("splash", "water: a filtered burst of noise"),
    ("win", "a short happy fanfare: up and up"),
    ("lose", "a short sad fall"),
];

/// A small deterministic random source.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u32) -> Self {
        Self(u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    pub(crate) fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
    /// -1 to 1.
    pub(crate) fn signed(&mut self) -> f32 {
        self.next() as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// The settings for a kind of sound (`PRESETS`), varied by `seed` (0: the
/// plain preset).
pub fn preset(kind: &str, seed: u32) -> Option<SfxParams> {
    let d = SfxParams::default();
    let mut p = match kind {
        "coin" => SfxParams {
            wave: Wave::Square,
            freq: 880.0,
            arp_mult: 1.5,
            arp_time: 0.06,
            duty: 0.4,
            sustain: 0.05,
            punch: 0.5,
            decay: 0.25,
            ..d
        },
        "powerup" => SfxParams {
            wave: Wave::Square,
            freq: 300.0,
            slide: 2.2,
            vibrato_depth: 0.08,
            vibrato_speed: 14.0,
            duty: 0.3,
            sustain: 0.25,
            decay: 0.3,
            repeat: 0.18,
            ..d
        },
        "jump" => SfxParams {
            wave: Wave::Square,
            freq: 260.0,
            slide: 3.0,
            duty: 0.25,
            sustain: 0.08,
            decay: 0.15,
            lowpass: 4000.0,
            ..d
        },
        "land" => SfxParams {
            wave: Wave::Noise,
            freq: 140.0,
            slide: -2.0,
            sustain: 0.02,
            punch: 0.6,
            decay: 0.12,
            lowpass: 900.0,
            ..d
        },
        "hit" => SfxParams {
            wave: Wave::Saw,
            freq: 420.0,
            slide: -5.0,
            sustain: 0.04,
            punch: 0.7,
            decay: 0.14,
            lowpass: 3000.0,
            ..d
        },
        "explosion" => SfxParams {
            wave: Wave::Noise,
            freq: 160.0,
            slide: -0.8,
            sustain: 0.25,
            punch: 0.8,
            decay: 1.0,
            lowpass: 2400.0,
            lowpass_sweep: -1.5,
            volume: 0.9,
            ..d
        },
        "laser" => SfxParams {
            wave: Wave::Saw,
            freq: 1500.0,
            slide: -6.0,
            min_freq: 120.0,
            duty: 0.2,
            sustain: 0.06,
            decay: 0.12,
            ..d
        },
        "blip" => SfxParams {
            wave: Wave::Square,
            freq: 1000.0,
            duty: 0.5,
            sustain: 0.03,
            decay: 0.04,
            volume: 0.5,
            ..d
        },
        "door" => SfxParams {
            wave: Wave::Saw,
            freq: 70.0,
            slide: 0.6,
            vibrato_depth: 0.05,
            vibrato_speed: 22.0,
            attack: 0.03,
            sustain: 0.45,
            decay: 0.15,
            lowpass: 700.0,
            ..d
        },
        "magic" => SfxParams {
            wave: Wave::Sine,
            freq: 660.0,
            slide: 1.2,
            vibrato_depth: 0.12,
            vibrato_speed: 18.0,
            attack: 0.04,
            sustain: 0.3,
            decay: 0.5,
            echo: 0.11,
            echo_feedback: 0.45,
            ..d
        },
        "alarm" => SfxParams {
            wave: Wave::Square,
            freq: 600.0,
            slide: 1.5,
            duty: 0.4,
            sustain: 1.2,
            decay: 0.1,
            repeat: 0.3,
            lowpass: 3500.0,
            volume: 0.55,
            ..d
        },
        "step" => SfxParams {
            wave: Wave::Noise,
            freq: 900.0,
            sustain: 0.01,
            decay: 0.06,
            lowpass: 2500.0,
            highpass: 200.0,
            volume: 0.5,
            ..d
        },
        "splash" => SfxParams {
            wave: Wave::Noise,
            freq: 600.0,
            slide: -0.5,
            attack: 0.01,
            sustain: 0.1,
            decay: 0.45,
            lowpass: 1800.0,
            lowpass_sweep: -1.0,
            highpass: 150.0,
            ..d
        },
        "win" => SfxParams {
            wave: Wave::Square,
            freq: 523.0,
            arp_mult: 1.335,
            arp_time: 0.12,
            duty: 0.35,
            sustain: 0.3,
            decay: 0.45,
            repeat: 0.24,
            echo: 0.09,
            echo_feedback: 0.3,
            ..d
        },
        "lose" => SfxParams {
            wave: Wave::Triangle,
            freq: 440.0,
            slide: -1.0,
            vibrato_depth: 0.03,
            vibrato_speed: 5.0,
            sustain: 0.6,
            decay: 0.5,
            ..d
        },
        _ => return None,
    };
    if seed != 0 {
        let mut r = Rng::new(seed);
        p.freq = (p.freq * (1.0 + 0.25 * r.signed())).clamp(30.0, 8000.0);
        p.slide *= 1.0 + 0.3 * r.signed();
        p.sustain = (p.sustain * (1.0 + 0.3 * r.signed())).max(0.005);
        p.decay = (p.decay * (1.0 + 0.3 * r.signed())).max(0.01);
        p.duty = (p.duty + 0.1 * r.signed()).clamp(0.05, 0.5);
        if p.arp_mult != 1.0 {
            p.arp_mult = (p.arp_mult * (1.0 + 0.1 * r.signed())).max(1.05);
        }
    }
    Some(p)
}

/// The words that name each kind.
const KINDS: &[(&str, &[&str])] = &[
    ("coin", &["coin", "pickup", "collect", "point", "gem", "ding"]),
    ("powerup", &["powerup", "power", "levelup", "upgrade", "bonus"]),
    ("jump", &["jump", "hop", "bounce", "spring"]),
    ("land", &["land", "thud", "drop", "fall"]),
    ("hit", &["hit", "hurt", "damage", "punch", "ouch", "impact"]),
    ("explosion", &["explosion", "explode", "boom", "blast", "bomb"]),
    ("laser", &["laser", "shoot", "shot", "zap", "gun", "blaster", "pew"]),
    ("blip", &["blip", "menu", "select", "click", "beep", "ui"]),
    ("door", &["door", "switch", "lever", "machine", "gate"]),
    ("magic", &["magic", "spell", "sparkle", "heal", "teleport", "shimmer"]),
    ("alarm", &["alarm", "siren", "warning", "alert"]),
    ("step", &["step", "footstep", "walk", "tick"]),
    ("splash", &["splash", "water", "swim", "drip"]),
    ("win", &["win", "victory", "fanfare", "success"]),
    ("lose", &["lose", "fail", "death", "die", "gameover", "sad"]),
];

/// Do the words name a sound that synthesis can make (rather than only
/// describe one)?
pub fn names_a_kind(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| PRESETS.iter().any(|p| p.0 == w) || KINDS.iter().any(|(_, ws)| ws.contains(&w)))
}

/// Read plain words into settings: a kind ("coin", "laser", "explosion",
/// and close words like "pickup", "shoot", "boom"), then changes ("high",
/// "low", "short", "long", "soft", "loud", "bright", "dark", "metallic",
/// "wobbly", "echo", "rising", "falling", "retro", "smooth"). Returns the
/// settings and the words it used.
pub fn from_words(text: &str, seed: u32) -> (SfxParams, Vec<String>) {
    let t = text.to_lowercase();
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &[&str]| w.iter().any(|x| words.contains(x));
    let mut used = Vec::new();
    let kind = KINDS.iter().find(|(_, ws)| has(ws)).map(|(k, _)| *k).unwrap_or("blip");
    used.push(format!("kind: {kind}"));
    let mut p = preset(kind, seed).expect("preset");
    let mut tweak = |cond: bool, what: &str, f: &mut dyn FnMut(&mut SfxParams)| {
        if cond {
            f(&mut p);
            used.push(what.into());
        }
    };
    tweak(has(&["high", "tiny", "small", "squeaky"]), "higher", &mut |p| {
        p.freq = (p.freq * 2.0).min(8000.0)
    });
    tweak(has(&["low", "deep", "big", "huge", "heavy"]), "lower", &mut |p| {
        p.freq = (p.freq * 0.5).max(30.0)
    });
    tweak(has(&["short", "quick", "fast", "snappy"]), "shorter", &mut |p| {
        p.sustain *= 0.5;
        p.decay *= 0.5;
    });
    tweak(has(&["long", "slow", "lingering"]), "longer", &mut |p| {
        p.sustain *= 2.0;
        p.decay *= 2.0;
    });
    tweak(has(&["soft", "quiet", "gentle"]), "softer", &mut |p| p.volume *= 0.55);
    tweak(has(&["loud", "strong"]), "louder", &mut |p| p.volume = (p.volume * 1.3).min(1.0));
    tweak(has(&["bright", "sharp", "crisp"]), "brighter", &mut |p| {
        p.lowpass = 0.0;
        p.highpass = p.highpass.max(300.0);
    });
    tweak(has(&["dark", "muffled", "dull", "underwater"]), "darker", &mut |p| {
        p.lowpass = 900.0
    });
    tweak(has(&["metallic", "metal", "robot", "robotic"]), "metallic", &mut |p| {
        p.wave = Wave::Square;
        p.duty = 0.12;
        p.vibrato_depth = 0.02;
        p.vibrato_speed = 40.0;
    });
    tweak(has(&["wobbly", "wobble", "vibrato", "warble"]), "wobbly", &mut |p| {
        p.vibrato_depth = 0.12;
        p.vibrato_speed = 9.0;
    });
    tweak(has(&["echo", "echoing", "cave", "hall"]), "echo", &mut |p| {
        p.echo = 0.14;
        p.echo_feedback = 0.45;
    });
    tweak(has(&["rising", "up", "ascending"]), "rising", &mut |p| {
        p.slide = p.slide.abs().max(1.5)
    });
    tweak(has(&["falling", "down", "descending"]), "falling", &mut |p| {
        p.slide = -p.slide.abs().max(1.5)
    });
    tweak(has(&["smooth", "pure", "flute"]), "smooth (sine)", &mut |p| {
        if p.wave != Wave::Noise {
            p.wave = Wave::Sine;
        }
    });
    tweak(has(&["retro", "8bit", "chiptune", "arcade"]), "retro (square)", &mut |p| {
        if p.wave != Wave::Noise {
            p.wave = Wave::Square;
        }
    });
    (p, used)
}

impl SfxParams {
    /// Check the settings, naming the first one out of range.
    pub fn validate(&self) -> Result<(), (&'static str, String)> {
        let finite = [
            self.freq,
            self.slide,
            self.slide_accel,
            self.min_freq,
            self.vibrato_depth,
            self.vibrato_speed,
            self.arp_mult,
            self.arp_time,
            self.duty,
            self.duty_sweep,
            self.attack,
            self.sustain,
            self.punch,
            self.decay,
            self.lowpass,
            self.lowpass_sweep,
            self.highpass,
            self.repeat,
            self.echo,
            self.echo_feedback,
            self.volume,
        ]
        .iter()
        .all(|x| x.is_finite());
        if !finite {
            return Err(("sound", "every number must be finite".into()));
        }
        if !(20.0..=8000.0).contains(&self.freq) {
            return Err(("freq", "20 to 8000 Hz".into()));
        }
        if self.attack < 0.0 || self.sustain < 0.0 || self.decay < 0.0 {
            return Err(("attack", "attack, sustain and decay can't be negative".into()));
        }
        if self.seconds() > MAX_SECONDS {
            return Err(("sustain", format!("attack + sustain + decay (+ echo tail) at most {MAX_SECONDS} s")));
        }
        if self.seconds() < 0.01 {
            return Err(("sustain", "the sound must last at least 0.01 s".into()));
        }
        if !(0.0..=1.0).contains(&self.volume) {
            return Err(("volume", "0 to 1".into()));
        }
        if !(0.0..=0.8).contains(&self.echo_feedback) {
            return Err(("echo_feedback", "0 to 0.8".into()));
        }
        Ok(())
    }

    /// The sound's length, seconds, with its echo tail.
    pub fn seconds(&self) -> f32 {
        let body = self.attack + self.sustain + self.decay;
        if self.echo > 0.0 { body + self.echo * 4.0 } else { body }
    }

    /// Render the sound: mono samples at [`RATE`], -1 to 1.
    pub fn render(&self, seed: u32) -> Vec<f32> {
        let rate = RATE as f32;
        let body = self.attack + self.sustain + self.decay;
        let n = (self.seconds() * rate) as usize;
        let mut out = vec![0.0f32; n];
        let mut noise = Rng::new(seed ^ 0x5EED);
        let mut phase = 0.0f32;
        let mut noise_val = 0.0f32;
        let mut lp = 0.0f32;
        let mut hp_prev_in = 0.0f32;
        let mut hp = 0.0f32;
        let mut t_rep = 0.0f32;
        let mut slide = self.slide;
        let mut freq = self.freq;
        let mut arp_done = false;
        let mut lowpass = self.lowpass;
        let body_n = (body * rate) as usize;
        for (i, o) in out.iter_mut().enumerate().take(body_n.min(n)) {
            let t = i as f32 / rate;
            t_rep += 1.0 / rate;
            if self.repeat > 0.0 && t_rep >= self.repeat {
                t_rep = 0.0;
                freq = self.freq;
                slide = self.slide;
                arp_done = false;
            }
            if !arp_done && self.arp_time > 0.0 && t_rep >= self.arp_time {
                freq *= self.arp_mult;
                arp_done = true;
            }
            slide += self.slide_accel / rate;
            freq = (freq * (slide / rate).exp2()).clamp(self.min_freq.max(10.0), 12000.0);
            let vib = 1.0 + self.vibrato_depth * (std::f32::consts::TAU * self.vibrato_speed * t).sin();
            let f = freq * vib;
            let prev_phase = phase;
            phase = (phase + f / rate).fract();
            let duty = (self.duty + self.duty_sweep * t).clamp(0.05, 0.95);
            let s = match self.wave {
                Wave::Square => {
                    if phase < duty {
                        1.0
                    } else {
                        -1.0
                    }
                }
                Wave::Saw => phase * 2.0 - 1.0,
                Wave::Sine => (std::f32::consts::TAU * phase).sin(),
                Wave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
                Wave::Noise => {
                    // A new random value each cycle (pitched noise).
                    if phase < prev_phase {
                        noise_val = noise.signed();
                    }
                    noise_val
                }
            };
            // Envelope.
            let env = if t < self.attack {
                t / self.attack.max(1e-6)
            } else if t < self.attack + self.sustain {
                let u = (t - self.attack) / self.sustain.max(1e-6);
                1.0 + self.punch * (1.0 - u)
            } else {
                let u = (t - self.attack - self.sustain) / self.decay.max(1e-6);
                (1.0 - u).max(0.0)
            };
            let mut v = s * env;
            if lowpass > 0.0 {
                lowpass = (lowpass * (self.lowpass_sweep / rate).exp2()).clamp(30.0, 20000.0);
                let a = 1.0 - (-std::f32::consts::TAU * lowpass / rate).exp();
                lp += a * (v - lp);
                v = lp;
            }
            if self.highpass > 0.0 {
                let rc = 1.0 / (std::f32::consts::TAU * self.highpass);
                let a = rc / (rc + 1.0 / rate);
                hp = a * (hp + v - hp_prev_in);
                hp_prev_in = v;
                v = hp;
            }
            *o = v * self.volume * 0.8;
        }
        if self.echo > 0.0 {
            let d = (self.echo * rate) as usize;
            for i in d..n {
                out[i] += out[i - d] * self.echo_feedback;
            }
        }
        // Never clip; fade the last 5 ms.
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        if peak > 0.99 {
            let k = 0.99 / peak;
            out.iter_mut().for_each(|x| *x *= k);
        }
        let fade = ((0.005 * rate) as usize).min(n);
        for k in 0..fade {
            out[n - 1 - k] *= k as f32 / fade as f32;
        }
        out
    }
}

impl SfxParams {
    /// The same sound written in Hum, the engine's sound language, so it
    /// can be read, changed line by line and judged like any other.
    /// Close to [`SfxParams::render`], not identical: Hum has no duty
    /// sweep, slide curve or repeat.
    pub fn to_hum(&self, words: &str) -> String {
        let src = self.hum_layers(words, 0.0);
        // Set the level by ear: render once, then aim the loudest moment
        // at about -13 LUFS (short sounds read quieter, so they get more).
        let target = if self.attack + self.sustain + self.decay < 0.25 {
            -12.0
        } else {
            -13.5
        };
        match crate::hum::hear(&src) {
            Ok((_, _, h)) if h.listening.facts.loudest_lufs > -90.0 => {
                let gain = (target - h.listening.facts.loudest_lufs).clamp(-18.0, 30.0);
                self.hum_layers(words, gain)
            }
            _ => src,
        }
    }

    /// The effect as Hum: the main tone plus the layers that keep it
    /// from sounding like a bare beep (an attack transient, body or
    /// brightness, movement and a little room).
    fn hum_layers(&self, words: &str, gain_db: f32) -> String {
        // `gain` goes up to 12 dB; the rest raises every voice's level.
        let extra = (gain_db - 12.0).max(0.0);
        let gain_db = gain_db.min(12.0);
        let noise = self.wave == Wave::Noise;
        // The kind ("kind: hit, ...") picks a few kind-specific layers.
        let kind = words
            .split("kind:")
            .nth(1)
            .and_then(|k| k.split([',', ' ']).find(|w| !w.is_empty()))
            .unwrap_or("");
        let ui = matches!(kind, "blip");
        let impact = matches!(kind, "hit" | "land");
        // Water washes (no crack, no thump: those ring like a metal
        // plate); footsteps stay dry and light (a low body booms).
        let wash = kind == "splash";
        let light = kind == "step";
        // Hold long enough for a pitch jump to be heard, and a tone with
        // a pitch move long enough for the pitch to land (a sweep inside
        // 50 ms sounds like an off-key glitch).
        let mut gate = (self.attack + self.sustain).max(0.005);
        if self.arp_time > 0.0 && self.arp_mult != 1.0 {
            gate = gate.max(self.arp_time + 0.04);
        }
        if kind == "laser" {
            // Long enough to hear the zap fall.
            gate = gate.max(0.22);
        }
        if !noise {
            gate = gate.max(0.06);
        } else {
            // A noise hit over in a few ms is a thin tick.
            gate = gate.max(0.05);
        }
        let mut v = Vec::new();
        let wave = match self.wave {
            Wave::Square => format!("osc pulse pw={:.2} fixed={:.1}", self.duty.clamp(0.05, 0.95), self.freq),
            Wave::Saw => format!("osc saw fixed={:.1}", self.freq),
            Wave::Sine => format!("osc sine fixed={:.1}", self.freq),
            Wave::Triangle => format!("osc tri fixed={:.1}", self.freq),
            Wave::Noise => format!("noise 1 lp={:.0}", (self.freq * 4.0).clamp(200.0, 16000.0)),
        };
        let mut main_hz = self.freq.max(20.0);
        while main_hz < 500.0 {
            main_hz *= 2.0;
        }
        let osc_at = |hz: f32| match self.wave {
            Wave::Square => format!("osc pulse pw={:.2} fixed={hz:.1}", self.duty.clamp(0.05, 0.95)),
            // A raw saw buzzes cheaply in a short effect: a square with a
            // touch of saw keeps the edge without the buzz.
            Wave::Saw => format!("osc square fixed={hz:.1}; osc saw fixed={hz:.1} level=0.3"),
            Wave::Sine => format!("osc sine fixed={hz:.1}"),
            _ => format!("osc tri fixed={hz:.1}"),
        };
        if noise {
            v.push(wave);
        } else if ui {
            // Menu blips: a round triangle with a little edge an octave
            // up; a square alone at 1 kHz is harsh.
            v.push(format!("osc tri fixed={main_hz:.1}"));
            v.push(format!("osc pulse pw=0.3 fixed={:.1} level=0.25", main_hz * 2.0));
        } else {
            // Tones below 500 Hz sit in the boxy, muddy range: play them
            // an octave or two up. One clean source, no low layer under
            // it (it thickens the low mids) and no detuned copies (they
            // smear).
            v.push(osc_at(main_hz));
        }
        let mut pitch = Vec::new();
        if self.slide != 0.0 {
            let mut st = (self.slide * 12.0 * gate).clamp(-60.0, 60.0);
            // A small slide on a tone sags like a wrong note: move boldly
            // (a fifth at least). Noise just darkens or brightens.
            if !noise && st.abs() < 7.0 {
                st = 7.0f32.copysign(st);
            }
            if kind == "laser" && st < 0.0 {
                st = st.min(-12.0);
            }
            pitch.push(format!("slide={st:.2}"));
        }
        if self.vibrato_depth > 0.0 && kind != "magic" {
            // Slow and shallow: fast, deep vibrato warbles out of tune.
            pitch.push(format!(
                "vib={:.1}/{:.2}",
                self.vibrato_speed.min(6.0),
                (12.0 * (1.0 + self.vibrato_depth).log2()).min(0.4)
            ));
        }
        if self.arp_time > 0.0 && self.arp_mult != 1.0 {
            pitch.push(format!("jump={:.2}@{:.3}", 12.0 * self.arp_mult.log2(), self.arp_time));
        }
        if pitch.is_empty() && !noise {
            // One flat pitch sounds dull: a clean jump up a fifth halfway
            // (a fast drop-in chirp reads as off-key).
            pitch.push(format!("jump=7@{:.3}", (gate * 0.5).max(0.03)));
        }
        if !pitch.is_empty() {
            v.push(format!("pitch {}", pitch.join(" ")));
        }
        // A filter that closes as the sound fades: movement.
        let cut = if self.lowpass > 0.0 {
            self.lowpass.max(main_hz * 3.0).clamp(10.0, 20000.0)
        } else if noise {
            (self.freq * 4.0).clamp(400.0, 12000.0)
        } else if self.wave == Wave::Saw {
            // A raw saw is piercing: keep its filter near the pitch.
            (main_hz * 2.5).clamp(800.0, 6000.0)
        } else if main_hz >= 1200.0 {
            // High tones: keep only a few harmonics, or they shrill.
            (main_hz * 3.0).clamp(1500.0, 10000.0)
        } else {
            (main_hz * 6.0).clamp(1500.0, 10000.0)
        };
        v.push(format!(
            "filter lp cut={:.0} env=1.5 d={:.3}",
            (cut * 0.6).max(10.0),
            (gate + self.decay).max(0.02)
        ));
        if self.highpass > 0.0 || noise {
            // Noise bodies leave the lows to the sine body under them.
            let hp = if wash || light {
                self.highpass.max(400.0)
            } else if noise {
                self.highpass.max(200.0)
            } else {
                self.highpass
            };
            v.push(format!("filter hp cut={:.0}", hp.clamp(10.0, 20000.0)));
        }
        v.push(format!(
            "amp {:.3} 0.05 1 {:.3}",
            self.attack.max(if wash { 0.015 } else { 0.002 }),
            self.decay.max(if wash {
                0.4
            } else if light {
                0.05
            } else if kind == "laser" {
                0.15
            } else if noise {
                0.08
            } else {
                0.005
            })
        ));
        if self.echo > 0.0 && noise {
            // Echoes of a noise hit come back as pops: a bigger room
            // instead, and a longer tail.
            v.push(format!("reverb {:.2} 0.8", (0.2 + self.echo_feedback * 0.4).min(0.5)));
        } else if self.echo > 0.0 {
            // Keep echoes short: a long trail drags.
            v.push(format!("delay {:.3} {:.2} 0.35", self.echo.min(2.0), self.echo_feedback.min(0.3)));
        }
        if kind == "magic" {
            // A shimmer, not a wobble (vibrato reads as out of tune).
            v.push("tremolo 9 0.35".into());
        }
        let level = (20.0 * self.volume.max(0.01).log10() + 6.0 + extra).min(24.0);
        v.push(format!("level {level:.1}"));
        // A small room only for noise and long sounds: on a short tone
        // the tail blurs it into mud.
        if (noise || gate >= 0.3) && !(noise && self.echo > 0.0) {
            v.push(if wash { "reverb 0.25 0.5" } else { "reverb 0.15 0.25" }.into());
        }
        let mut out = format!("// {words}\n");
        if !kind.is_empty() {
            // The ears check that it fits the job.
            out += &format!("meant {kind}\n");
        }
        if gain_db != 0.0 {
            out += &format!("gain {gain_db:.1}\n");
        }
        out += &format!("voice fx: {}\n", v.join("; "));
        if impact {
            // Hits and landings need an impact under the tone: a short,
            // soft noise thump (without it they sound thin and cheap).
            out += &format!(
                "voice thump: noise 1 hp=150 lp=2500; amp 0.003 0.08 0 0.08; level {:.1}\n",
                extra + 2.0
            );
        }
        if kind == "door" {
            // A door is a machine: a grinding rattle while it moves and a
            // clunk when it stops (a tone alone is a beep).
            out += &format!(
                "voice grind: noise 1 hp=250 lp=1800; tremolo 24 0.7; amp 0.02 0.05 1 0.08; level {:.1}\n",
                extra + 12.0
            );
            out += &format!(
                "voice clunk: noise 1 hp=150 lp=2200; amp 0.002 0.06 0 0.1; drive 0.3; level {:.1}\n",
                extra + 6.0
            );
        }
        if kind == "magic" {
            // Sparkle an octave and a fifth up: a lone sine is thin.
            out += &format!(
                "voice sparkle: osc tri fixed={:.1}; pitch slide=7; tremolo 13 0.6; amp 0.08 0.1 0.6 0.3; level {:.1}\n",
                main_hz * 3.0,
                extra - 8.0
            );
        }
        if wash {
            // Spray: a fluttering hiss on top of the wash.
            out += &format!(
                "voice spray: noise 1 hp=3000 lp=9000; tremolo 17 0.6; amp 0.01 0.1 0.4 0.4; level {:.1}\n",
                extra - 4.0
            );
        } else if noise {
            // Noise hits get a pitched body under them and a crack on top.
            // Felt, not heard as a note: keep the body under 80 Hz.
            let body = (self.freq * 0.25).clamp(45.0, 70.0);
            // Steps get no body (it booms); landings a soft one.
            let body_db = match kind {
                "step" => -40.0,
                "land" => -7.0,
                _ => -2.0,
            };
            out += &format!(
                "voice body: osc sine fixed={body:.1}; pitch from=7 time=0.12; amp 0.002 0.05 0 {:.3}; level {:.1}\n",
                (self.decay * 0.6).clamp(0.05, 1.5),
                extra + body_db
            );
            out += &format!(
                "voice crack: noise 1 hp=1500 lp=5000; amp 0.004 0.06 0 {:.3}; drive 0.3; level {:.1}\n",
                (self.decay * 0.35).clamp(0.05, 0.5),
                // Soft, short hits (steps, taps) get only a hint of crack.
                extra - if self.decay < 0.15 { 8.0 } else { 0.0 }
            );
        }
        out += &format!("at 0 fx x {gate:.3}\n");
        if impact {
            out += "at 0 thump x 0.03\n";
        }
        if kind == "door" {
            out += &format!("at 0 grind x {gate:.3}\nat {gate:.3} clunk x 0.03\n");
        }
        if kind == "magic" {
            out += &format!("at 0.05 sparkle x {gate:.3}\n");
        }
        if wash {
            out += &format!("at 0 spray x {:.3}\n", gate.max(0.1));
        } else if noise {
            out += &format!("at 0 body x {:.3}\nat 0 crack x 0.02\n", gate.max(0.06));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn every_preset_renders_and_is_stable() {
        for (k, _) in PRESETS {
            let p = preset(k, 0).unwrap();
            p.validate().unwrap_or_else(|e| panic!("{k}: {e:?}"));
            let a = p.render(1);
            assert!(!a.is_empty() && rms(&a) > 0.01, "{k} is silent");
            assert!(a.iter().all(|x| x.abs() <= 1.0), "{k} clips");
            assert_eq!(a, p.render(1), "{k} is not deterministic");
            let v = preset(k, 7).unwrap();
            assert_ne!(v, p, "{k}: a seed varies it");
        }
        assert!(preset("nope", 0).is_none());
    }

    #[test]
    fn words_choose_kind_and_changes() {
        let (p, used) = from_words("a low, long explosion with echo", 0);
        let base = preset("explosion", 0).unwrap();
        assert!(used.contains(&"kind: explosion".to_string()), "{used:?}");
        assert!(p.freq < base.freq && p.decay > base.decay && p.echo > 0.0);
        let (p, used) = from_words("quick retro laser shot", 3);
        assert_eq!(p.wave, Wave::Square);
        assert!(used.iter().any(|u| u == "shorter"));
        let (_, used) = from_words("something", 0);
        assert_eq!(used[0], "kind: blip");
    }

    #[test]
    fn a_rising_sound_rises() {
        let p = SfxParams {
            wave: Wave::Sine,
            freq: 200.0,
            slide: 2.0,
            sustain: 1.0,
            decay: 0.0,
            ..Default::default()
        };
        let s = p.render(0);
        let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let q = s.len() / 4;
        assert!(crossings(&s[3 * q..]) > crossings(&s[..q]) * 2);
    }
}
