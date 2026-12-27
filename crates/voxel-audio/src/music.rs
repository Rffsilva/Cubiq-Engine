//! Music from words: a short looping tune made of chords, a melody, a bass
//! line, a pad and drums, all synthesised, so a game gets its own music
//! without recordings. The same settings and seed always give the same
//! tune, and the end runs into the start so it loops without a click.
//!
//! An agent cannot hear, so [`Composition`] also says what was written:
//! the chords per bar, the melody as note names and how busy each part is.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::RATE;
use crate::sfx::Rng;

/// Longest tune, seconds (as long as a Hum sound may be).
pub const MAX_SECONDS: f32 = crate::hum::MAX_SECONDS;
/// Most bars of a tune.
pub const MAX_BARS: u32 = 32;

/// The feeling of a tune: picks the scale, chords, tempo and sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    #[default]
    Happy,
    Calm,
    Heroic,
    Sad,
    Tense,
    Spooky,
    Action,
    Mystery,
}

impl Mood {
    pub const ALL: [Mood; 8] = [
        Mood::Happy,
        Mood::Calm,
        Mood::Heroic,
        Mood::Sad,
        Mood::Tense,
        Mood::Spooky,
        Mood::Action,
        Mood::Mystery,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Mood::Happy => "happy",
            Mood::Calm => "calm",
            Mood::Heroic => "heroic",
            Mood::Sad => "sad",
            Mood::Tense => "tense",
            Mood::Spooky => "spooky",
            Mood::Action => "action",
            Mood::Mystery => "mystery",
        }
    }

    /// What the mood is for, in words.
    pub fn about(self) -> &'static str {
        match self {
            Mood::Happy => "bright major tune: menus, villages, collecting",
            Mood::Calm => "slow and soft: exploring, building, peaceful places",
            Mood::Heroic => "bold major march: adventure, the start of a quest",
            Mood::Sad => "slow minor: loss, game over, rain",
            Mood::Tense => "minor with a pulse: danger near, timers, stealth",
            Mood::Spooky => "dark and sparse: caves, night, ghosts",
            Mood::Action => "fast minor with busy drums: fights, chases, bosses",
            Mood::Mystery => "floating and unsure: puzzles, ruins, secrets",
        }
    }

    /// Semitones of the scale from the key note.
    fn scale(self) -> [i32; 7] {
        match self {
            Mood::Happy | Mood::Heroic | Mood::Calm => [0, 2, 4, 5, 7, 9, 11],
            Mood::Sad | Mood::Action => [0, 2, 3, 5, 7, 8, 10],
            Mood::Tense => [0, 2, 3, 5, 7, 8, 11],
            Mood::Spooky => [0, 2, 3, 5, 7, 8, 11],
            Mood::Mystery => [0, 2, 3, 5, 7, 9, 10],
        }
    }

    /// Chords as scale steps (0 = the key chord), one per bar, repeated.
    fn progression(self, rng: &mut Rng) -> &'static [usize] {
        let options: &[&'static [usize]] = match self {
            Mood::Happy => &[&[0, 4, 5, 3], &[0, 3, 4, 0], &[0, 5, 3, 4]],
            Mood::Calm => &[&[0, 3, 0, 4], &[0, 5, 3, 0], &[0, 2, 3, 0]],
            Mood::Heroic => &[&[0, 6, 3, 4], &[0, 3, 4, 4], &[0, 4, 3, 4]],
            Mood::Sad => &[&[0, 5, 2, 6], &[0, 3, 5, 4], &[0, 5, 3, 4]],
            Mood::Tense => &[&[0, 0, 5, 4], &[0, 1, 0, 4], &[0, 5, 0, 4]],
            Mood::Spooky => &[&[0, 5, 0, 4], &[0, 3, 5, 4], &[0, 0, 5, 4]],
            Mood::Action => &[&[0, 6, 5, 6], &[0, 5, 6, 0], &[0, 3, 6, 4]],
            Mood::Mystery => &[&[0, 3, 0, 3], &[0, 6, 3, 0], &[0, 1, 3, 0]],
        };
        options[rng.next() as usize % options.len()]
    }

    fn tempo(self) -> u32 {
        match self {
            Mood::Happy => 120,
            Mood::Calm => 80,
            Mood::Heroic => 110,
            Mood::Sad => 70,
            Mood::Tense => 84,
            Mood::Spooky => 72,
            Mood::Action => 150,
            Mood::Mystery => 90,
        }
    }

    /// Chance an eighth note of the melody is a rest.
    fn rest(self) -> f32 {
        match self {
            Mood::Calm | Mood::Sad => 0.45,
            Mood::Spooky | Mood::Mystery => 0.55,
            Mood::Action | Mood::Heroic => 0.15,
            _ => 0.3,
        }
    }
}

/// How a tune is made. Every field has a default; `compose` checks them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct MusicSpec {
    pub mood: Mood,
    /// Beats per minute, 50 to 200 (0: the mood's tempo).
    pub tempo: u32,
    /// Key note: C, C#, D, Eb, E, F, F#, G, Ab, A, Bb, B.
    pub key: String,
    /// Bars of four beats, 2 to 32, cut down so the tune fits 60 s. From
    /// bar 17 on the melody goes to a second idea.
    pub bars: u32,
    /// About how long the tune lasts, 4 to 60 s, instead of `bars` (0: as
    /// long as the bars take).
    pub seconds: f32,
    /// Which parts play.
    pub melody: bool,
    pub bass: bool,
    pub pad: bool,
    pub drums: bool,
    /// Melody sound: square (retro), triangle (soft), sine (pure), saw (bright).
    pub lead: Lead,
    /// Overall loudness, 0 to 1.
    pub volume: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lead {
    #[default]
    Square,
    Triangle,
    Sine,
    Saw,
}

impl Default for MusicSpec {
    fn default() -> Self {
        Self {
            mood: Mood::Happy,
            tempo: 0,
            key: "C".into(),
            bars: 8,
            seconds: 0.0,
            melody: true,
            bass: true,
            pad: true,
            drums: true,
            lead: Lead::Square,
            volume: 0.6,
        }
    }
}

/// One melody note, for reading the tune without hearing it.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Note {
    /// Bar (from 1) and beat (1 to 4.5, in eighths).
    pub bar: u32,
    pub beat: f32,
    /// Name with octave, e.g. "E5".
    pub note: String,
    /// Length in beats.
    pub beats: f32,
}

/// A written and rendered tune.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Composition {
    pub mood: Mood,
    pub tempo: u32,
    pub key: String,
    pub scale: String,
    pub bars: u32,
    pub seconds: f32,
    /// Chord name per bar ("C", "Am", "G", "F").
    pub chords: Vec<String>,
    pub melody: Vec<Note>,
    /// Parts that play.
    pub parts: Vec<String>,
    /// Drum hits per bar (kick, snare, hat).
    pub drum_hits_per_bar: [u32; 3],
    #[serde(skip)]
    #[schemars(skip)]
    pub samples: Vec<f32>,
}

const NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

/// Semitone of a key name, 0 for C.
pub fn key_semitone(key: &str) -> Option<i32> {
    let k = key.trim();
    let alias = |k: &str| -> Option<&str> {
        Some(match k {
            "Db" => "C#",
            "D#" => "Eb",
            "Gb" => "F#",
            "G#" => "Ab",
            "A#" => "Bb",
            _ => return None,
        })
    };
    let mut up = k.to_string();
    if let Some(c) = up.get_mut(0..1) {
        c.make_ascii_uppercase();
    }
    let k = alias(&up).unwrap_or(&up);
    NAMES.iter().position(|n| *n == k).map(|i| i as i32)
}

fn note_name(midi: i32) -> String {
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

fn midi_hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// Read plain words into settings: a mood ("happy", "calm", "heroic",
/// "sad", "tense", "spooky", "action", "mystery" and close words like
/// "boss", "cave", "village", "menu"), then changes ("fast", "slow",
/// "no drums", "drums only", "soft", "loud", "retro", "smooth", "short",
/// "long"). Returns the settings and the words it used.
pub fn from_words(text: &str) -> (MusicSpec, Vec<String>) {
    let t = text.to_lowercase();
    let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &[&str]| w.iter().any(|x| words.contains(x));
    let mut used = Vec::new();
    const MOODS: &[(Mood, &[&str])] = &[
        (
            Mood::Action,
            &["action", "boss", "fight", "battle", "chase", "combat", "intense", "epic"],
        ),
        (
            Mood::Spooky,
            &["spooky", "scary", "horror", "ghost", "creepy", "haunted", "dark", "cave", "dungeon"],
        ),
        (
            Mood::Tense,
            &["tense", "danger", "stealth", "suspense", "timer", "nervous", "urgent"],
        ),
        (Mood::Sad, &["sad", "melancholy", "gameover", "loss", "rain", "lonely", "tragic"]),
        (
            Mood::Mystery,
            &["mystery", "mysterious", "puzzle", "ruins", "secret", "magic", "ancient"],
        ),
        (
            Mood::Heroic,
            &["heroic", "adventure", "quest", "brave", "march", "triumphant", "hero", "title"],
        ),
        (
            Mood::Calm,
            &[
                "calm", "peaceful", "relaxing", "ambient", "explore", "gentle", "night", "lullaby", "farm",
            ],
        ),
        (
            Mood::Happy,
            &["happy", "cheerful", "fun", "bright", "village", "town", "menu", "shop", "upbeat"],
        ),
    ];
    let mood = MOODS.iter().find(|(_, ws)| has(ws)).map(|(m, _)| *m).unwrap_or_default();
    used.push(format!("mood: {}", mood.name()));
    let mut s = MusicSpec {
        mood,
        ..MusicSpec::default()
    };
    if matches!(mood, Mood::Calm | Mood::Sad | Mood::Mystery) {
        s.lead = Lead::Triangle;
    }
    if matches!(mood, Mood::Calm | Mood::Spooky) {
        s.drums = false;
    }
    if mood == Mood::Happy {
        // A warm bell lead: a bare chip lead sounds soulless unless the
        // words ask for retro.
        s.lead = Lead::Sine;
    }
    let base = mood.tempo();
    let mut tweak = |cond: bool, what: &str, f: &mut dyn FnMut(&mut MusicSpec)| {
        if cond {
            f(&mut s);
            used.push(what.into());
        }
    };
    tweak(has(&["fast", "quick", "energetic", "frantic"]), "faster", &mut |s| {
        s.tempo = (base * 5 / 4).min(200)
    });
    tweak(has(&["slow", "lazy", "sleepy"]), "slower", &mut |s| {
        s.tempo = (base * 3 / 4).max(50)
    });
    tweak(has(&["soft", "quiet", "background"]), "softer", &mut |s| s.volume = 0.4);
    tweak(has(&["loud", "big"]), "louder", &mut |s| s.volume = 0.8);
    tweak(has(&["retro", "8bit", "chiptune", "arcade"]), "retro (square lead)", &mut |s| {
        s.lead = Lead::Square
    });
    tweak(has(&["smooth", "pure", "flute", "soothing"]), "smooth (sine lead)", &mut |s| {
        s.lead = Lead::Sine
    });
    tweak(has(&["bright", "sharp", "synth"]), "bright (saw lead)", &mut |s| s.lead = Lead::Saw);
    tweak(has(&["drums", "beat", "percussion"]), "with drums", &mut |s| s.drums = true);
    tweak(t.contains("no drums") || has(&["drumless"]), "no drums", &mut |s| s.drums = false);
    tweak(t.contains("drums only") || t.contains("only drums"), "drums only", &mut |s| {
        s.drums = true;
        s.melody = false;
        s.pad = false;
        s.bass = false;
    });
    tweak(t.contains("no melody") || has(&["backing", "loop"]), "no melody", &mut |s| {
        s.melody = false
    });
    tweak(has(&["short", "jingle", "sting"]), "short (4 bars)", &mut |s| s.bars = 4);
    tweak(has(&["long"]), "long (16 bars)", &mut |s| s.bars = 16);
    for w in &words {
        let k = if w.len() <= 2 { key_semitone(w) } else { None };
        // "in a cave" is not a key: the note A needs "key a" or "in a minor".
        let said = if *w == "a" {
            t.contains("key a") || t.contains("in a major") || t.contains("in a minor")
        } else {
            t.contains(&format!("in {w}")) || t.contains(&format!("key {w}"))
        };
        if let Some(k) = k
            && said
        {
            s.key = NAMES[k as usize].into();
            used.push(format!("key {}", s.key));
            break;
        }
    }
    (s, used)
}

impl MusicSpec {
    /// The tempo that will be used.
    pub fn bpm(&self) -> u32 {
        if self.tempo == 0 { self.mood.tempo() } else { self.tempo }
    }

    /// Check the settings, naming the first one out of range.
    pub fn validate(&self) -> Result<(), (&'static str, String)> {
        if self.tempo != 0 && !(50..=200).contains(&self.tempo) {
            return Err(("tempo", "50 to 200 beats per minute (0: the mood's)".into()));
        }
        if key_semitone(&self.key).is_none() {
            return Err(("key", format!("'{}' is not a key; use one of {}", self.key, NAMES.join(", "))));
        }
        if !(2..=MAX_BARS).contains(&self.bars) {
            return Err(("bars", format!("2 to {MAX_BARS} bars")));
        }
        if self.seconds != 0.0 && !(4.0..=MAX_SECONDS).contains(&self.seconds) {
            return Err(("seconds", format!("4 to {MAX_SECONDS} (0: as long as the bars take)")));
        }
        if !(self.volume.is_finite() && (0.0..=1.0).contains(&self.volume)) {
            return Err(("volume", "0 to 1".into()));
        }
        if !(self.melody || self.bass || self.pad || self.drums) {
            return Err(("melody", "turn on at least one part (melody, bass, pad, drums)".into()));
        }
        Ok(())
    }

    /// Bars that fit in [`MAX_SECONDS`] at this tempo.
    pub fn fitted_bars(&self) -> u32 {
        let bar_s = 4.0 * 60.0 / self.bpm() as f32;
        let fit = (MAX_SECONDS / bar_s).floor() as u32;
        // Whole progressions (4 bars) loop best; keep at least 2.
        let want = match self.seconds {
            s if s > 0.0 => ((s / bar_s / 4.0).round() as u32 * 4).clamp(2, MAX_BARS),
            _ => self.bars,
        };
        let b = want.min(fit).max(2);
        if b >= 4 { b / 4 * 4 } else { b }
    }
}

/// Write and render a tune. The same spec and seed give the same samples.
pub fn compose(spec: &MusicSpec, seed: u32) -> Result<Composition, (&'static str, String)> {
    spec.validate()?;
    let mut rng = Rng::new(seed ^ 0x5EED_0001);
    let mood = spec.mood;
    let bpm = spec.bpm();
    let bars = spec.fitted_bars();
    let beat_s = 60.0 / bpm as f32;
    let len = (bars as f32 * 4.0 * beat_s * RATE as f32).round() as usize;
    let key = key_semitone(&spec.key).expect("validated");
    let scale = mood.scale();
    let prog = mood.progression(&mut rng);
    // Scale step to MIDI note, from the key's root near middle C.
    let root = 60 + key;
    let step_midi = |step: i32| -> i32 {
        let o = step.div_euclid(7);
        root + 12 * o + scale[step.rem_euclid(7) as usize]
    };

    let mut out = vec![0f32; len];
    let mut chords = Vec::new();
    let mut melody = Vec::new();
    let mut drum_hits = [0u32; 3];

    // A one-bar rhythm and shape the melody repeats over each chord, so it
    // sounds like a tune and not random notes; every fourth bar changes.
    let motif: Vec<Option<i32>> = (0..8)
        .map(|i| {
            let strong = i % 2 == 0;
            let rest = if strong { mood.rest() * 0.5 } else { mood.rest() };
            if i > 0 && (rng.next() as f32 / u32::MAX as f32) < rest {
                None
            } else {
                Some([0, 2, 4, 2, 1, 4, 3, 5][rng.next() as usize % 8] - if strong { 0 } else { 1 })
            }
        })
        .collect();

    // Long tunes get a second idea, so a minute is not one bar over and
    // over: the first one turned round and a little higher.
    let second: Vec<Option<i32>> = (0..8).map(|i| motif[(i + 4) % 8].map(|s| s + 2)).collect();

    let lead_wave = spec.lead;
    let vol = spec.volume;
    for bar in 0..bars {
        let deg = prog[bar as usize % prog.len()] as i32;
        let bar_t = bar as f32 * 4.0 * beat_s;
        let triad = [step_midi(deg), step_midi(deg + 2), step_midi(deg + 4)];
        let third = (triad[1] - triad[0]).rem_euclid(12);
        let fifth = (triad[2] - triad[0]).rem_euclid(12);
        let suffix = match (third, fifth) {
            (4, 7) => "",
            (3, 7) => "m",
            (3, 6) => "dim",
            (4, 8) => "aug",
            _ => "?",
        };
        chords.push(format!("{}{}", NAMES[triad[0].rem_euclid(12) as usize], suffix));

        if spec.pad {
            for (i, n) in triad.iter().enumerate() {
                let f = midi_hz((*n - 12) as f32);
                tone(&mut out, bar_t, 4.0 * beat_s, f, Osc::Sine, 0.35, 0.4, 0.09 * vol, i as f32);
            }
        }
        if spec.bass {
            let f = midi_hz((triad[0] - 24) as f32);
            let pattern: &[(f32, f32)] = match mood {
                Mood::Action | Mood::Tense => &[(0.0, 0.5), (1.0, 0.5), (2.0, 0.5), (3.0, 0.5)],
                Mood::Calm | Mood::Sad | Mood::Spooky => &[(0.0, 3.8)],
                _ => &[(0.0, 1.5), (2.0, 1.5)],
            };
            for (at, l) in pattern {
                tone(
                    &mut out,
                    bar_t + at * beat_s,
                    l * beat_s,
                    f,
                    Osc::Triangle,
                    0.005,
                    0.08,
                    0.32 * vol,
                    0.0,
                );
            }
        }
        if spec.melody {
            let vary = bar % 4 == 3;
            let motif = if (16..24).contains(&bar) { &second } else { &motif };
            let last = bar + 1 == bars;
            let mut i = 0;
            while i < 8 {
                let Some(mut step) = motif[i] else {
                    i += 1;
                    continue;
                };
                if vary && i >= 4 {
                    step += [1, -1, 2][rng.next() as usize % 3];
                }
                // Hold the note through following rests (up to a beat).
                let mut l = 1;
                while i + l < 8 && motif[i + l].is_none() && (l < 2 || last) {
                    l += 1;
                }
                if last && i + l >= 8 {
                    // End on the key note so the loop lands home.
                    step = -deg;
                }
                // A note a semitone from a chord tone rubs (a minor
                // second or ninth): move it a scale step to one that sits.
                let rubs = |n: i32| triad.iter().any(|t| matches!((n - t).rem_euclid(12), 1 | 11));
                let home = last && i + l >= 8;
                if !home
                    && rubs(step_midi(deg + step))
                    && let Some(s) = [step - 1, step + 1].into_iter().find(|s| !rubs(step_midi(deg + s)))
                {
                    step = s;
                }
                let n = step_midi(deg + step) + 12;
                let at = bar_t + i as f32 * 0.5 * beat_s;
                let osc = match lead_wave {
                    Lead::Square => Osc::Square,
                    Lead::Triangle => Osc::Triangle,
                    Lead::Sine => Osc::Sine,
                    Lead::Saw => Osc::Saw,
                };
                let loud = if matches!(osc, Osc::Square | Osc::Saw) { 0.12 } else { 0.2 };
                tone(
                    &mut out,
                    at,
                    l as f32 * 0.5 * beat_s * 0.9,
                    midi_hz(n as f32),
                    osc,
                    0.01,
                    0.06,
                    loud * vol,
                    0.0,
                );
                melody.push(Note {
                    bar: bar + 1,
                    beat: 1.0 + i as f32 * 0.5,
                    note: note_name(n),
                    beats: l as f32 * 0.5,
                });
                i += l;
            }
        }
        if spec.drums {
            let (kicks, snares, hats): (&[f32], &[f32], f32) = match mood {
                Mood::Action => (&[0.0, 1.5, 2.0, 2.5], &[1.0, 3.0], 0.25),
                Mood::Tense => (&[0.0, 2.0], &[3.0], 0.5),
                Mood::Calm | Mood::Sad | Mood::Spooky | Mood::Mystery => (&[0.0], &[2.0], 1.0),
                _ => (&[0.0, 2.0], &[1.0, 3.0], 0.5),
            };
            for k in kicks {
                kick(&mut out, bar_t + k * beat_s, 0.5 * vol);
                drum_hits[0] += 1;
            }
            for sn in snares {
                noise_hit(&mut out, bar_t + sn * beat_s, 0.14, 0.22 * vol, false, &mut rng);
                drum_hits[1] += 1;
            }
            let mut h = 0.0;
            while h < 4.0 {
                noise_hit(&mut out, bar_t + h * beat_s, 0.035, 0.07 * vol, true, &mut rng);
                drum_hits[2] += 1;
                h += hats;
            }
        }
    }

    // Keep it under full scale.
    let peak = out.iter().fold(0f32, |m, x| m.max(x.abs()));
    if peak > 0.95 {
        let g = 0.95 / peak;
        out.iter_mut().for_each(|x| *x *= g);
    }

    let mut parts = Vec::new();
    for (on, n) in [
        (spec.melody, "melody"),
        (spec.bass, "bass"),
        (spec.pad, "pad"),
        (spec.drums, "drums"),
    ] {
        if on {
            parts.push(n.to_string());
        }
    }
    let scale_name = match mood {
        Mood::Happy | Mood::Heroic | Mood::Calm => "major",
        Mood::Sad | Mood::Action => "minor",
        Mood::Tense => "harmonic minor",
        Mood::Spooky => "harmonic minor",
        Mood::Mystery => "dorian",
    };
    Ok(Composition {
        mood,
        tempo: bpm,
        key: NAMES[key as usize].into(),
        scale: scale_name.into(),
        bars,
        seconds: len as f32 / RATE as f32,
        chords,
        melody,
        parts,
        drum_hits_per_bar: drum_hits.map(|h| h / bars),
        samples: out,
    })
}

/// The tune of a [`Composition`] written in Hum, the engine's sound
/// language: real instruments for each part, the same chords and melody,
/// a bass line and drums for the mood. This is what `music_compose`
/// renders and saves, so the agent can read and change every note.
pub fn to_hum(spec: &MusicSpec, c: &Composition, words: &str) -> String {
    let key = key_semitone(&c.key).unwrap_or(0);
    let mode = match c.scale.as_str() {
        "harmonic minor" => "harmonic_minor",
        other => other,
    };
    let mood = c.mood;
    let lead = match spec.lead {
        Lead::Square => "chip",
        Lead::Triangle => "flute",
        Lead::Sine => "bell",
        Lead::Saw => "lead",
    };
    let pad = match mood {
        Mood::Spooky | Mood::Mystery => "choir",
        Mood::Heroic => "strings",
        Mood::Action | Mood::Tense => "strings",
        _ => "pad",
    };
    let bass = if spec.lead == Lead::Square { "chipbass" } else { "bass" };
    let mut out = String::new();
    out += &format!("// music_compose: {words}\n");
    // The ears check the tempo fits the job ("stealth" wants it slow).
    if !words.trim().is_empty() {
        out += &format!("meant {}\n", words.replace('=', " "));
    }
    out += &format!("tempo {}\nkey {} {}\nloop\nreverb 0.12\n", c.tempo, NAMES[key as usize], mode);
    // About -17 LUFS: music sits under the effects.
    let gain = 20.0 * spec.volume.max(0.05).log10() + 2.0;
    out += &format!("gain {gain:.1}\n\n");
    if spec.melody {
        out += &format!("voice melody = {lead}\n");
    }
    if spec.pad {
        out += &format!("voice chords = {pad}\n");
    }
    if spec.bass {
        out += &format!("voice low = {bass}\n");
    }
    if spec.drums {
        out += "voice kick = kick\nvoice snare = snare\nvoice hat = hat\n";
    }
    // Slow or drumless pieces get a broken-chord part so something always
    // moves (the ears call a piece with under one new sound a second
    // sparse and boring).
    let slow = matches!(mood, Mood::Calm | Mood::Sad | Mood::Spooky | Mood::Mystery);
    let arp = spec.pad && (!spec.drums || slow);
    if arp {
        let v = match mood {
            Mood::Spooky | Mood::Mystery => "bell",
            Mood::Calm | Mood::Sad => "harp",
            _ => "pluck",
        };
        out += &format!("voice arp = {v}\n  delay 3/16 0.25 0.2\n");
    }
    out += "\n";
    // Chord roots and triads per bar from the chord names.
    let triads: Vec<Vec<i32>> = c
        .chords
        .iter()
        .map(|name| {
            let (root, q) = split_chord(name);
            let r = 48 + root;
            match q {
                "m" => vec![r, r + 3, r + 7],
                "dim" => vec![r, r + 3, r + 6],
                "aug" => vec![r, r + 4, r + 8],
                _ => vec![r, r + 4, r + 7],
            }
        })
        .collect();
    if spec.melody {
        // Eight slots (eighths) per bar.
        let mut bars = vec![vec![".".to_string(); 8]; c.bars as usize];
        for n in &c.melody {
            let b = (n.bar - 1) as usize;
            let slot = ((n.beat - 1.0) * 2.0).round() as usize;
            let len = (n.beats * 2.0).round().max(1.0) as usize;
            if b < bars.len() && slot < 8 {
                let strong = slot.is_multiple_of(2);
                bars[b][slot] = format!(
                    "{}{}",
                    n.note,
                    if slot == 0 {
                        "!"
                    } else if strong {
                        ""
                    } else {
                        "?"
                    }
                );
                for k in 1..len {
                    if slot + k < 8 {
                        bars[b][slot + k] = "-".into();
                    }
                }
            }
        }
        // Vary the rhythm inside each four-bar phrase, so the melody does
        // not stop and start the same way in every bar: the second bar
        // repeats its first held note as two eighths, the fourth holds
        // its last note to the bar line (a cadence).
        let is_note = |x: &str| x != "." && x != "-";
        for (i, bar) in bars.iter_mut().enumerate() {
            match i % 4 {
                1 => {
                    if let Some(k) = (0..7).find(|k| is_note(&bar[*k]) && bar[k + 1] == "-") {
                        let note: String = bar[k].trim_end_matches(['!', '?']).to_string();
                        bar[k + 1] = format!("{note}?");
                    }
                }
                3 => {
                    if let Some(k) = (0..8).rev().find(|k| is_note(&bar[*k])) {
                        for slot in bar.iter_mut().skip(k + 1) {
                            *slot = "-".into();
                        }
                    }
                }
                _ => {}
            }
        }
        out += "melody vol=-2: ";
        out += &bar_line(&bars);
    }
    if spec.pad {
        let bars: Vec<Vec<String>> = triads
            .iter()
            .map(|t| vec![format!("[{}]", t.iter().map(|m| note_name(*m)).collect::<Vec<_>>().join(" "))])
            .collect();
        out += "chords vol=-8: ";
        out += &bar_line(&bars);
    }
    if arp {
        // Chord tones an octave up, as eighths; the second half of a long
        // loop climbs higher so it does not repeat the first.
        let half = triads.len() / 2;
        // The melody note sounding at each eighth, to steer around clashes.
        let mut mel = vec![[None::<i32>; 8]; triads.len()];
        for n in &c.melody {
            let b = (n.bar.max(1) - 1) as usize;
            let slot = ((n.beat - 1.0) * 2.0).round().max(0.0) as usize;
            let len = (n.beats * 2.0).round().max(1.0) as usize;
            let Some(m) = crate::hum::theory::parse_note(&n.note, 4) else {
                continue;
            };
            for k in slot..(slot + len).min(8) {
                if b < mel.len() {
                    mel[b][k] = Some(m.round() as i32);
                }
            }
        }
        let bars: Vec<Vec<String>> = triads
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let up = if triads.len() >= 8 && i >= half { 24 } else { 12 };
                let midi = |k: usize| t[k % 3] + up + if k >= 3 { 12 } else { 0 };
                let tension = |m: i32, j: usize| {
                    mel.get(i)
                        .and_then(|row| row[j])
                        .map(|x| crate::hum::listen::pair_tension(m, x))
                        .unwrap_or(0.0)
                };
                // Swap a chord tone that rubs against the melody for the
                // chord tone that rubs least.
                let pick = |k: usize, j: usize| -> i32 {
                    if tension(midi(k), j) < 0.3 {
                        return midi(k);
                    }
                    (0..4)
                        .map(midi)
                        .min_by(|a, b| tension(*a, j).total_cmp(&tension(*b, j)))
                        .unwrap_or(midi(k))
                };
                let order: [usize; 8] = if triads.len() >= 8 && i >= half {
                    [3, 2, 1, 0, 1, 2, 3, 2]
                } else {
                    [0, 1, 2, 3, 2, 1, 2, 1]
                };
                order
                    .iter()
                    .enumerate()
                    .map(|(j, k)| {
                        format!(
                            "{}{}",
                            note_name(pick(*k, j)),
                            if j == 0 {
                                "!"
                            } else if j % 2 == 1 {
                                "?"
                            } else {
                                ""
                            }
                        )
                    })
                    .collect()
            })
            .collect();
        out += "arp vol=-7: ";
        out += &bar_line(&bars);
    }
    if spec.bass {
        let bars: Vec<Vec<String>> = triads
            .iter()
            .map(|t| {
                let r = note_name(t[0] - 12);
                let pat: Vec<&str> = match mood {
                    Mood::Action | Mood::Tense => vec!["R", ".", "R", ".", "R", ".", "R", "."],
                    Mood::Calm | Mood::Sad | Mood::Spooky => vec!["R", "-", "-", "-", "-", "-", "-", "."],
                    _ => vec!["R", "-", "-", ".", "R", "-", "-", "."],
                };
                // Accent the downbeat and soften the rest: a played feel.
                let mut first = true;
                pat.iter()
                    .enumerate()
                    .map(|(j, x)| {
                        if *x != "R" {
                            return x.to_string();
                        }
                        let mark = if first {
                            "!"
                        } else if j % 4 == 0 {
                            ""
                        } else {
                            "?"
                        };
                        first = false;
                        format!("{r}{mark}")
                    })
                    .collect()
            })
            .collect();
        out += "low vol=-4: ";
        out += &bar_line(&bars);
    }
    if spec.drums {
        let (kicks, snares, hats): (&[f32], &[f32], f32) = match mood {
            Mood::Action => (&[0.0, 1.5, 2.0, 2.5], &[1.0, 3.0], 0.25),
            Mood::Tense => (&[0.0, 2.0], &[3.0], 0.5),
            Mood::Calm | Mood::Sad | Mood::Spooky | Mood::Mystery => (&[0.0], &[2.0], 1.0),
            _ => (&[0.0, 2.0], &[1.0, 3.0], 0.5),
        };
        let grid = |hits: &[f32], slots: usize| -> String {
            (0..slots)
                .map(|i| {
                    let beat = i as f32 * 4.0 / slots as f32;
                    if hits.iter().any(|h| (h - beat).abs() < 1e-3) { "x" } else { "." }
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        // Bar by bar, so the loop develops: the second half of a long
        // loop gets busier hats, and each phrase ends with a snare fill.
        let n = c.bars.max(1) as usize;
        let hat_slots = (4.0 / hats.min(0.5)) as usize;
        let mut k_bars = Vec::new();
        let mut s_bars = Vec::new();
        let mut h_bars = Vec::new();
        for b in 0..n {
            let fill = n >= 4 && b % 4 == 3;
            let second = n >= 8 && b >= n / 2;
            k_bars.push(grid(kicks, 8).split(' ').map(String::from).collect::<Vec<_>>());
            let mut sn: Vec<String> = grid(snares, 8).split(' ').map(String::from).collect();
            if fill {
                // The last beat: two soft hits leading back to the top.
                sn[6] = "x".into();
                sn[7] = "x?".into();
            }
            s_bars.push(sn);
            let step = if second { (hats / 2.0).max(0.25) } else { hats };
            let hits: Vec<f32> = (0..(4.0 / step) as usize).map(|i| i as f32 * step).collect();
            let slots = if second { (4.0 / step.min(0.5)) as usize } else { hat_slots };
            // Busier hats are soft off the beat, so they shimmer, not tick.
            let soft = |(i, x): (usize, &str)| {
                if x == "x" && second && i % 2 == 1 {
                    "x?".to_string()
                } else {
                    x.to_string()
                }
            };
            h_bars.push(grid(&hits, slots).split(' ').enumerate().map(soft).collect::<Vec<_>>());
        }
        out += "kick: ";
        out += &bar_line(&k_bars);
        out += "snare vol=-2: ";
        out += &bar_line(&s_bars);
        out += "hat vol=-4: ";
        out += &bar_line(&h_bars);
    }
    out
}

fn split_chord(name: &str) -> (i32, &str) {
    let two = name
        .get(..2)
        .and_then(key_semitone)
        .filter(|_| name.len() >= 2 && (name.as_bytes()[1] == b'#' || name.as_bytes()[1] == b'b'));
    match two {
        Some(r) => (r, &name[2..]),
        None => (name.get(..1).and_then(key_semitone).unwrap_or(0), name.get(1..).unwrap_or("")),
    }
}

fn bar_line(bars: &[Vec<String>]) -> String {
    let mut s = String::from("|");
    for (i, b) in bars.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            s += "\n  |";
        }
        s += &format!(" {} |", b.join(" "));
    }
    s + "\n"
}

#[derive(Clone, Copy)]
enum Osc {
    Sine,
    Triangle,
    Square,
    Saw,
}

/// Add a note. Sound past the end wraps to the start, so the tune loops.
#[allow(clippy::too_many_arguments)]
fn tone(out: &mut [f32], at: f32, len_s: f32, hz: f32, osc: Osc, attack: f32, release: f32, gain: f32, phase: f32) {
    let n = out.len();
    let start = (at * RATE as f32) as usize;
    let total = ((len_s + release) * RATE as f32) as usize;
    let mut ph = phase * 0.37;
    let dt = hz / RATE as f32;
    for i in 0..total {
        let t = i as f32 / RATE as f32;
        let env = if t < attack {
            t / attack.max(1e-4)
        } else if t < len_s {
            1.0
        } else {
            1.0 - (t - len_s) / release.max(1e-4)
        };
        let v = match osc {
            Osc::Sine => (ph * std::f32::consts::TAU).sin(),
            Osc::Triangle => 4.0 * (ph - (ph + 0.5).floor()).abs() - 1.0,
            Osc::Square => {
                if ph.fract() < 0.5 {
                    0.8
                } else {
                    -0.8
                }
            }
            Osc::Saw => 2.0 * ph.fract() - 1.0,
        };
        out[(start + i) % n] += v * env.max(0.0) * gain;
        ph += dt;
    }
}

fn kick(out: &mut [f32], at: f32, gain: f32) {
    let n = out.len();
    let start = (at * RATE as f32) as usize;
    let total = (0.25 * RATE as f32) as usize;
    let mut ph = 0f32;
    for i in 0..total {
        let t = i as f32 / RATE as f32;
        let f = 50.0 + 110.0 * (-t * 30.0).exp();
        ph += f / RATE as f32;
        out[(start + i) % n] += (ph * std::f32::consts::TAU).sin() * (-t * 14.0).exp() * gain;
    }
}

fn noise_hit(out: &mut [f32], at: f32, len_s: f32, gain: f32, bright: bool, rng: &mut Rng) {
    let n = out.len();
    let start = (at * RATE as f32) as usize;
    let total = (len_s * RATE as f32) as usize;
    let mut prev = 0f32;
    for i in 0..total {
        let t = i as f32 / len_s / RATE as f32;
        let w = rng.signed();
        // Bright: difference of noise (high-pass); else plain noise.
        let v = if bright { w - prev } else { w };
        prev = w;
        out[(start + i) % n] += v * (1.0 - t).powi(2) * gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mood_composes_and_loops() {
        for m in Mood::ALL {
            let spec = MusicSpec {
                mood: m,
                ..MusicSpec::default()
            };
            let c = compose(&spec, 3).unwrap();
            assert!(c.seconds <= MAX_SECONDS + 0.01, "{m:?} {}", c.seconds);
            assert_eq!(c.chords.len() as u32, c.bars);
            assert!(!c.melody.is_empty());
            let peak = c.samples.iter().fold(0f32, |a, x| a.max(x.abs()));
            assert!(peak > 0.05 && peak <= 0.951, "{m:?} peak {peak}");
            // Same seed, same tune.
            assert_eq!(compose(&spec, 3).unwrap().samples, c.samples);
            // The melody ends on the key note.
            assert!(c.melody.last().unwrap().note.starts_with(&c.key), "{m:?} {:?}", c.melody.last());
        }
    }

    #[test]
    fn keys_and_chords() {
        assert_eq!(key_semitone("a"), Some(9));
        assert_eq!(key_semitone("Gb"), Some(6));
        assert_eq!(key_semitone("H"), None);
        let c = compose(
            &MusicSpec {
                key: "A".into(),
                mood: Mood::Sad,
                ..MusicSpec::default()
            },
            1,
        )
        .unwrap();
        assert_eq!(c.chords[0], "Am");
        let c = compose(&MusicSpec::default(), 1).unwrap();
        assert_eq!(c.chords[0], "C");
    }

    #[test]
    fn words_and_limits() {
        let (s, used) = from_words("fast boss fight music in D, retro");
        assert_eq!(s.mood, Mood::Action);
        assert_eq!(s.key, "D");
        assert!(s.tempo > 150, "{used:?}");
        let (s, _) = from_words("calm night village");
        assert_eq!(s.mood, Mood::Calm);
        assert!(!s.drums);
        let (s, _) = from_words("drums only");
        assert!(s.drums && !s.melody && !s.pad && !s.bass);
        // Slow and long gets cut to fit.
        let c = compose(
            &MusicSpec {
                tempo: 60,
                bars: 32,
                ..MusicSpec::default()
            },
            0,
        )
        .unwrap();
        assert_eq!(c.bars, 12);
        // Asked for by length: whole phrases, near it.
        let c = compose(
            &MusicSpec {
                seconds: 45.0,
                ..MusicSpec::default()
            },
            0,
        )
        .unwrap();
        assert!(
            (c.seconds - 45.0).abs() < 6.0 && c.bars.is_multiple_of(4),
            "{} s, {} bars",
            c.seconds,
            c.bars
        );
        assert!(
            compose(
                &MusicSpec {
                    tempo: 400,
                    ..MusicSpec::default()
                },
                0
            )
            .is_err()
        );
    }
}
