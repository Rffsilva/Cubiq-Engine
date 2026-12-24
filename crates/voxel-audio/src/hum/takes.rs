//! Takes: real recordings played by Hum voices. A [`TakeLoader`] finds a
//! recording by name (a library id or a file in the game's sounds
//! folder); [`prepare`] cuts and shapes each of a take's recordings once
//! (trim, onset, level, reverse, fades) before the voice plays them at
//! its notes, through its own envelope, filters and effects.

use std::collections::HashMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::Serialize;

use super::ast::{Song, Take, TakeSource};
use super::parse::HumError;
use crate::RATE;

const SR: f32 = RATE as f32;

/// Who made a recording and under which licence: it goes into the game's
/// credits when a sound uses it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct TakeCredit {
    /// The id or file name it was found by.
    pub id: String,
    /// Its file (relative to its library, or to the game's sounds folder).
    pub file: String,
    /// "CC0-1.0", "CC-BY-4.0"... ("unknown" when nobody said).
    pub licence: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// The pack or page it came from.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Where it was found: "game", "builtin" or the library's folder.
    pub library: String,
}

/// A recording, decoded: mono samples at [`RATE`].
#[derive(Clone, Debug)]
pub struct Recording {
    pub samples: Arc<[f32]>,
    pub credit: TakeCredit,
}

/// Finds recordings for takes.
pub trait TakeLoader {
    /// The recording a take names: a library id, or a file (it ends in
    /// .wav, .ogg or .flac) in the game's sounds folder. The error says
    /// what to do.
    fn load(&self, name: &str) -> Result<Recording, String>;
}

/// No recordings at hand (a bare render): every take is an error that
/// says where takes work.
pub struct NoTakes;

impl TakeLoader for NoTakes {
    fn load(&self, name: &str) -> Result<Recording, String> {
        Err(format!(
            "'{name}' is a recording, and this render has no sound library: write the sound with sound_write (the engine finds recordings in the game's sounds folder and its sound libraries)"
        ))
    }
}

/// One recording a sound used, for reports and credits.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct UsedTake {
    /// The take (voice) that played it.
    pub take: String,
    pub credit: TakeCredit,
    /// The cut played: start and length, seconds of the recording.
    pub from: f32,
    pub seconds: f32,
}

/// Every take voice's cuts, ready to play.
#[derive(Clone, Debug, Default)]
pub struct Prepared {
    pub cuts: HashMap<String, Vec<Arc<[f32]>>>,
    pub used: Vec<UsedTake>,
}

/// Load and shape every take of a song, and fill in the lengths of `at`
/// events that left them out (the whole cut). Errors name the take's line
/// and what to do.
pub fn resolve(song: &Song, loader: &dyn TakeLoader) -> Result<(Song, Prepared), Vec<HumError>> {
    let mut errors = Vec::new();
    let mut p = Prepared::default();
    for v in &song.voices {
        let Some(t) = &v.take else { continue };
        let mut cuts = Vec::new();
        for s in &t.sources {
            match loader.load(&s.name).and_then(|r| {
                let (cut, from) = shape(t, s, &r.samples)?;
                Ok((cut, from, r.credit))
            }) {
                Ok((cut, from, credit)) => {
                    p.used.push(UsedTake {
                        take: v.name.clone(),
                        credit,
                        from,
                        seconds: cut.len() as f32 / SR,
                    });
                    cuts.push(Arc::from(cut));
                }
                Err(e) => errors.push(HumError {
                    line: v.line,
                    message: format!("take '{}': {e}", v.name),
                }),
            }
        }
        p.cuts.insert(v.name.clone(), cuts);
    }
    let mut out = song.clone();
    for e in &mut out.events {
        if e.length > 0.0 {
            continue;
        }
        let v = song.voice(&e.voice);
        match (v.and_then(|v| v.take.as_ref()), v.and_then(|v| p.cuts.get(&v.name))) {
            (Some(t), Some(cuts)) => {
                let longest = cuts.iter().map(|c| c.len()).max().unwrap_or(0) as f32 / SR;
                let ratio = t.speed * (t.semi / 12.0).exp2();
                e.length = (longest / ratio.max(0.01)).clamp(0.005, super::MAX_SECONDS);
            }
            (None, _) if v.is_some() => errors.push(HumError {
                line: e.line,
                message: format!(
                    "'{}' is a voice, not a take: give the length, 'at {} {} x 0.3'",
                    e.voice, e.seconds, e.voice
                ),
            }),
            // A missing voice or a take that failed is reported elsewhere.
            _ => e.length = 0.005,
        }
    }
    if errors.is_empty() { Ok((out, p)) } else { Err(errors) }
}

/// Cut and shape one recording for a take: (samples, start in the file).
fn shape(t: &Take, s: &TakeSource, x: &[f32]) -> Result<(Vec<f32>, f32), String> {
    let total = x.len() as f32 / SR;
    let from = s.from.unwrap_or(t.from);
    if from >= total {
        return Err(format!(
            "'{}' starts at {from} s, after its end (it lasts {total:.2} s): cut earlier",
            s.name
        ));
    }
    let a = (from * SR) as usize;
    let mut start = a;
    if t.onset {
        // The first 5 ms frame at half the loudest (in amplitude), less
        // 8 ms; the length then counts from there.
        let f = (0.005 * SR) as usize;
        let frames: Vec<f32> = x[a..]
            .chunks(f)
            .map(|c| c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32)
            .collect();
        let top = frames.iter().cloned().fold(0.0f32, f32::max);
        if top > 0.0
            && let Some(k) = frames.iter().position(|e| *e >= top * 0.25)
        {
            start = (a + k * f).saturating_sub((0.008 * SR) as usize).max(a);
        }
    }
    let b = match s.len.or(t.len) {
        Some(l) => (start + (l * SR) as usize).min(x.len()),
        None => x.len(),
    };
    let mut y: Vec<f32> = x[start..b].to_vec();
    if y.len() < 16 {
        return Err(format!("the cut of '{}' is empty: give a longer length", s.name));
    }
    let mean = y.iter().map(|v| *v as f64).sum::<f64>() / y.len() as f64;
    for v in y.iter_mut() {
        *v -= mean as f32;
    }
    if let Some(target) = t.norm {
        let rms = loudest_rms(&y, (0.05 * SR) as usize);
        if rms < 1e-6 {
            return Err(format!("the cut of '{}' is silent: cut another part", s.name));
        }
        // At most +40 dB: a near-silent cut stays quiet instead of hiss.
        let g = (10f32.powf(target / 20.0) / rms).min(100.0);
        for v in y.iter_mut() {
            *v *= g;
        }
    }
    if t.reverse {
        y.reverse();
    }
    let n = y.len();
    let fi = ((t.fade_in * SR) as usize).min(n / 2);
    let fo = ((t.fade_out * SR) as usize).min(n / 2);
    for i in 0..fi {
        let g = (std::f32::consts::FRAC_PI_2 * i as f32 / fi as f32).sin();
        y[i] *= g * g;
    }
    for i in 0..fo {
        let g = (std::f32::consts::FRAC_PI_2 * i as f32 / fo as f32).sin();
        y[n - 1 - i] *= g * g;
    }
    Ok((y, start as f32 / SR))
}

/// RMS of the loudest `win` samples (hops of a quarter window).
pub fn loudest_rms(x: &[f32], win: usize) -> f32 {
    let win = win.clamp(1, x.len().max(1));
    let hop = (win / 4).max(1);
    let mut best = 0.0f64;
    let mut i = 0;
    while i < x.len() {
        let e = &x[i..(i + win).min(x.len())];
        let p = e.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / win as f64;
        best = best.max(p);
        if i + win >= x.len() {
            break;
        }
        i += hop;
    }
    best.sqrt() as f32
}

/// Which cut hit `hit` of a take plays, and how far it is moved (cents,
/// dB): from the song's seed, so the same text always gives the same
/// sound and another seed another one.
pub fn pick(t: &Take, n: usize, seed: u32, voice: &str, hit: usize) -> (usize, f32, f32) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ seed as u64;
    for b in voice.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    h = (h ^ hit as u64).wrapping_mul(0x100_0000_01b3);
    let mut r = || {
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        (h >> 11) as f64 / (1u64 << 53) as f64
    };
    let which = match t.pick {
        super::ast::Pick::Cycle => (seed as usize + hit) % n.max(1),
        super::ast::Pick::Random => ((r() * n as f64) as usize).min(n.saturating_sub(1)),
    };
    let cents = (r() * 2.0 - 1.0) as f32 * t.vary_cents;
    let db = (r() * 2.0 - 1.0) as f32 * t.vary_db;
    (which, cents, db)
}

/// Read a cut at a fractional position (4-point cubic).
#[inline]
pub fn read(x: &[f32], pos: f64) -> f32 {
    let i = pos.floor() as isize;
    let f = (pos - i as f64) as f32;
    let at = |k: isize| -> f32 { if k < 0 || k as usize >= x.len() { 0.0 } else { x[k as usize] } };
    let (y0, y1, y2, y3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

/// Loaders for tests and tools: recordings held in memory by name.
#[derive(Default)]
pub struct InMemory(pub HashMap<String, Recording>);

impl TakeLoader for InMemory {
    fn load(&self, name: &str) -> Result<Recording, String> {
        self.0
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no recording '{name}'; find one with sound_find"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hum::{hear, hear_with, parse};

    fn sine(hz: f32, secs: f32) -> Vec<f32> {
        (0..(secs * SR) as usize)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / SR).sin() * 0.5)
            .collect()
    }

    fn shelf() -> InMemory {
        let mut m = InMemory::default();
        for (n, hz) in [("tone-a", 440.0), ("tone-b", 1000.0), ("sfx/low.wav", 110.0)] {
            m.0.insert(
                n.to_string(),
                Recording {
                    samples: sine(hz, 0.5).into(),
                    credit: TakeCredit {
                        id: n.into(),
                        file: format!("{n}.wav"),
                        licence: "CC-BY-4.0".into(),
                        author: "Tester".into(),
                        ..Default::default()
                    },
                },
            );
        }
        // A hit: loud at once, dying away.
        let hit: Vec<f32> = (0..(0.4 * SR) as usize)
            .map(|i| (std::f32::consts::TAU * 300.0 * i as f32 / SR).sin() * (-(i as f32) / (0.05 * SR)).exp())
            .collect();
        m.0.insert(
            "hit".into(),
            Recording {
                samples: hit.into(),
                credit: TakeCredit::default(),
            },
        );
        m
    }

    /// Zero crossings a second over a stretch: about twice the pitch.
    fn hz(x: &[f32]) -> f32 {
        let z = x.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        z as f32 / 2.0 / (x.len() as f32 / SR)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_take_line_reads_and_writes_back() {
        let src = "take steel = tone-a@0.1+0.3 \"sfx/my clang.wav\" builtin/impact_metal_heavy_000: trim 0.05 0.2; speed 0.8; semi -3; reverse; fade 0.01 0.05; norm -9; onset; vary 30 2; pick random\n  filter hp cut=300\n  level -3\nat 0 steel x\n";
        let song = parse(src).unwrap();
        let v = song.voice("steel").unwrap();
        let t = v.take.as_ref().unwrap();
        assert_eq!(t.sources.len(), 3);
        assert_eq!(t.sources[0].from, Some(0.1));
        assert_eq!(t.sources[0].len, Some(0.3));
        assert_eq!(t.sources[1].name, "sfx/my clang.wav");
        assert!(t.sources[1].is_file());
        assert_eq!((t.from, t.len, t.speed, t.semi), (0.05, Some(0.2), 0.8, -3.0));
        assert!(t.reverse && t.onset);
        assert_eq!((t.fade_in, t.fade_out, t.norm), (0.01, 0.05, Some(-9.0)));
        assert_eq!((t.vary_cents, t.vary_db, t.pick), (30.0, 2.0, crate::hum::ast::Pick::Random));
        assert_eq!(v.filters.len(), 1);
        assert_eq!(v.level_db, -3.0);
        assert_eq!(song.events[0].length, 0.0, "no length: the whole take");
        // Written back as text, it reads the same.
        let line = t.text("steel");
        let again = parse(&format!("{line}\nat 0 steel x\n")).unwrap();
        assert_eq!(again.voice("steel").unwrap().take.as_ref(), Some(t), "{line}");
        // Defaults write nothing extra.
        let plain = parse("take a = tone-a\n").unwrap();
        assert_eq!(plain.voice("a").unwrap().take.as_ref().unwrap().text("a"), "take a = tone-a");
    }

    #[test]
    fn take_mistakes_say_what_to_do() {
        for (src, says) in [
            ("take = tone-a\n", "needs a name"),
            ("take a\n", "take NAME = SOURCE"),
            ("take a = tone-a@x\n", "@FROM"),
            ("take a = tone-a: speed 9\n", "0.25 to 4"),
            ("take a = tone-a: osc saw\n", "voice of their own"),
            ("take a = tone-a: wobble 3\n", "take modules"),
            ("take a = \"open.wav\n", "closing quote"),
            ("voice v = pluck\nat 0 v C4\n", "not a take"),
        ] {
            let e = match parse(src) {
                Err(e) => e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"),
                Ok(song) => crate::hum::render_with(&song, &shelf())
                    .err()
                    .unwrap()
                    .iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            assert!(e.contains(says), "{src}: {e}");
        }
    }

    #[test]
    fn a_take_plays_its_recording_at_the_note() {
        let src = |note: &str, extra: &str| format!("limit off\ntake t = tone-a: norm off{extra}\nat 0 t {note} 0.4\n");
        let r = |s: String| hear_with(&s, &shelf()).unwrap().1.samples;
        let x = r(src("x", ""));
        let f = hz(&x[2400..16800]);
        assert!((f - 440.0).abs() < 8.0, "{f}");
        // The level is the file's own (norm off), at the default velocity.
        assert!((rms(&x[2400..16800]) - 0.5 / 2f32.sqrt()).abs() < 0.01);
        let up = r(src("C5", ""));
        assert!((hz(&up[2400..9600]) - 880.0).abs() < 15.0, "{}", hz(&up[2400..9600]));
        let slow = r(src("x", "; speed 0.5"));
        assert!((hz(&slow[2400..16800]) - 220.0).abs() < 6.0);
        let semi = r(src("x", "; semi 12"));
        assert!((hz(&semi[2400..9600]) - 880.0).abs() < 15.0);
        // A cut: 0.1 s of it, then quiet.
        let cut = r(src("x", "; trim 0.1 0.1"));
        assert!(rms(&cut[(0.15 * SR) as usize..(0.25 * SR) as usize]) < 1e-3);
    }

    #[test]
    fn whole_takes_reversed_and_normalised() {
        let (song, r, _) = hear_with("limit off\ntake h = hit\nat 0 h x\n", &shelf()).unwrap();
        assert!((song.events[0].length - 0.4).abs() < 0.01, "{}", song.events[0].length);
        assert!((r.samples.len() as f32 / SR - 0.42).abs() < 0.05, "{}", r.samples.len());
        // Loudest 50 ms at -12 dBFS (the default norm).
        let loud = loudest_rms(&r.samples, 2400);
        let want = -12.0;
        assert!((20.0 * loud.log10() - want).abs() < 0.5, "{} {want}", 20.0 * loud.log10());
        let (_, rev, _) = hear_with("limit off\ntake h = hit: reverse\nat 0 h x\n", &shelf()).unwrap();
        let n = rev.samples.len();
        assert!(rms(&rev.samples[n * 3 / 4..]) > 5.0 * rms(&rev.samples[..n / 4]));
        assert_eq!(r.takes.len(), 1);
    }

    #[test]
    fn a_pool_cycles_and_the_seed_moves_it() {
        let src = |seed: u32| format!("limit off\nseed {seed}\ntake t = tone-a tone-b: norm off\nat 0 t x 0.3\nat 0.5 t x 0.3\n");
        let x = hear_with(&src(0), &shelf()).unwrap().1.samples;
        let (a, b) = (hz(&x[2400..12000]), hz(&x[26400..36000]));
        assert!((a - 440.0).abs() < 10.0 && (b - 1000.0).abs() < 20.0, "{a} {b}");
        let y = hear_with(&src(1), &shelf()).unwrap().1.samples;
        assert!((hz(&y[2400..12000]) - 1000.0).abs() < 20.0);
        // Same text, same samples.
        assert_eq!(x, hear_with(&src(0), &shelf()).unwrap().1.samples);
        // Vary: the same recording hit twice is not the same twice.
        let v = hear_with(
            "limit off\ntake t = tone-a: norm off; vary 50 3\nat 0 t x 0.3\nat 0.5 t x 0.3\n",
            &shelf(),
        )
        .unwrap()
        .1
        .samples;
        let (r1, r2) = (rms(&v[2400..12000]), rms(&v[26400..36000]));
        assert!((r1 - r2).abs() > 0.002 || (hz(&v[2400..12000]) - hz(&v[26400..36000])).abs() > 2.0);
    }

    #[test]
    fn takes_layer_with_voices_and_files_and_say_when_missing() {
        let src = "take body = sfx/low.wav\ntake top = tone-b: filter hp cut=500; level -6\nvoice crack = crack\nat 0 body x 0.4\nat 0.01 top x 0.2\nat 0 crack x 0.1\n";
        let (_, r, heard) = hear_with(src, &shelf()).unwrap();
        assert!(rms(&r.samples) > 0.01);
        assert_eq!(r.takes.len(), 2);
        assert!(
            r.takes
                .iter()
                .any(|t| t.credit.licence == "CC-BY-4.0" && t.credit.author == "Tester")
        );
        assert!(!heard.listening.verdict.is_empty());
        // No library: the error says where takes work.
        let e = hear(src).err().unwrap();
        assert!(e[0].message.contains("sound_write"), "{e:?}");
        assert_eq!(e[0].line, 1);
        // A name nobody has: the loader's words, on the take's line.
        let e = hear_with("voice v = pluck\ntake t = nothing-here\nat 0 t x\n", &shelf())
            .err()
            .unwrap();
        assert_eq!(e[0].line, 2);
        assert!(e[0].message.contains("sound_find"), "{e:?}");
        let e = hear_with("take t = hit@3\nat 0 t x\n", &shelf()).err().unwrap();
        assert!(e[0].message.contains("after its end"), "{e:?}");
    }

    #[test]
    fn takes_play_in_bars_too() {
        let src = "tempo 120\ntake k = hit: onset\nk: | x . x . |\n";
        let (_, r, _) = hear_with(src, &shelf()).unwrap();
        let beat = (0.5 * SR) as usize;
        assert!(rms(&r.samples[..beat / 2]) > 10.0 * rms(&r.samples[beat..beat + beat / 2]));
        assert!(rms(&r.samples[2 * beat..2 * beat + beat / 2]) > 0.01);
    }
}
