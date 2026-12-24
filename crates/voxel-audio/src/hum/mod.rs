//! Hum: Cubiq's sound language, for agents that cannot hear.
//!
//! An agent writes a sound or a piece of music as short text: voices
//! (how something sounds: sources, filters, envelopes, effects) and parts
//! (what they play, bar by bar). The engine renders it to audio, and
//! [`listen`] turns any audio back into words and numbers (pitches,
//! chords, rhythm, tonal balance, roughness, problems, a verdict), so the
//! agent can tell whether it sounds good and what is wrong.
//!
//! See `LANGUAGE` for the full reference agents read.

// Signal code indexes several buffers in step; ranges read clearest.
#![allow(clippy::needless_range_loop)]

pub mod ast;
pub mod compare;
pub mod critique;
pub mod fft;
pub mod fit;
pub mod listen;
pub mod matcher;
pub mod parse;
pub mod presets;
pub mod real;
pub mod render;
pub mod spectral;
pub mod synth;
pub mod takes;
pub mod theory;

pub use ast::Song;
pub use parse::{HumError, parse};
pub use render::{Played, Rendered, render, render_with};

/// The language reference agents read (Markdown).
pub const LANGUAGE: &str = include_str!("LANGUAGE.md");

/// Longest sound, seconds (a project sound is at most 20 s).
pub const MAX_SECONDS: f32 = 20.0;

use schemars::JsonSchema;
use serde::Serialize;

/// A rendered song and what the ears and the score checks found.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Heard {
    pub listening: listen::Listening,
    pub score: critique::Critique,
}

/// Read, render and judge a Hum source.
pub fn hear(src: &str) -> Result<(Song, Rendered, Heard), Vec<HumError>> {
    let song = parse(src)?;
    let r = render(&song)?;
    let heard = judge(&song, &r);
    Ok((song, r, heard))
}

/// Read, render and judge a Hum source whose takes (real recordings) are
/// found by `loader`.
pub fn hear_with(src: &str, loader: &dyn takes::TakeLoader) -> Result<(Song, Rendered, Heard), Vec<HumError>> {
    let song = parse(src)?;
    let (song, prepared) = if song.voices.iter().any(|v| v.take.is_some()) {
        takes::resolve(&song, loader)?
    } else {
        (song, takes::Prepared::default())
    };
    let r = render::render_resolved(&song, &prepared)?;
    let heard = judge(&song, &r);
    Ok((song, r, heard))
}

/// Listen to a rendered song with what its source says.
pub fn judge(song: &Song, r: &Rendered) -> Heard {
    let bars = song.bars();
    let music = bars >= 2 && (song.looped || song.score_seconds() >= 3.0) && song.events.is_empty();
    let hints = listen::Hints {
        kind: if music { listen::Kind::Music } else { listen::Kind::Effect },
        tempo: (bars > 0).then_some(song.tempo),
        bar_beats: Some(song.bar_beats() as f32),
        looped: song.looped,
    };
    let mut listening = listen::listen(&r.samples, &hints);
    // A real recording's own hits and crackle are sudden by nature: only
    // jumps where no take plays count as clicks (cuts are faded).
    let takes: Vec<(f32, f32)> = r
        .played
        .iter()
        .filter(|p| song.voice(&p.voice).is_some_and(|v| v.take.is_some()))
        .map(|p| (p.t - 0.005, p.t + p.dur))
        .collect();
    if !takes.is_empty() && !listening.facts.clicks_s.is_empty() {
        listening
            .facts
            .clicks_s
            .retain(|c| !takes.iter().any(|(a, b)| (*a..*b).contains(c)));
        listening.problems.retain(|p| p.kind != "click");
        listening.problems.extend(listen::click_problem(&listening.facts.clicks_s));
    }
    let mut score = critique::critique(song, r);
    if let Some(m) = &song.meant {
        let tempo = music.then_some(song.tempo);
        score.issues.extend(fit::check(m, &listening.facts, tempo));
    }
    // The limiter holding a loud mix down flattens it: say so.
    if r.squashed > 0.25 && r.limited_db > 2.0 {
        score.issues.push(listen::Problem {
            severity: if r.squashed > 0.4 && r.limited_db > 6.0 {
                "bad"
            } else {
                "warn"
            }
            .into(),
            kind: "squashed".into(),
            what: format!(
                "the limiter holds the mix down (up to {:.0} dB, {:.0}% of the time): too loud for full scale, so hits lose punch and it sounds dull",
                r.limited_db,
                r.squashed * 100.0
            ),
            fix: format!(
                "lower 'gain' by about {:.0} dB or turn the loudest voices down (then raise it back only until this goes away)",
                r.limited_db.ceil()
            ),
        });
    }
    // Effects that say what they are get judged against real recordings
    // of that kind (glassy ringing hits and the like).
    if !music && let Some(kind) = song.meant.as_deref().and_then(real::kind_for) {
        listening.real = real::judge(&r.samples, kind);
        if let Some(r) = &listening.real {
            score.issues.extend(real::problems(r));
        }
    }
    listen::merge_exact(&mut listening, score.issues.clone());
    if let Some(k) = &song.key {
        listening.facts.key = Some(k.name());
    }
    if music {
        listening.facts.chords = score.chords.clone();
        listen::refresh(&mut listening);
    }
    Heard { listening, score }
}

#[cfg(test)]
mod shortcuts {
    #[test]
    fn music_and_effects_from_words_are_valid_hum() {
        for (i, words) in [
            "calm village",
            "fast boss fight in E",
            "spooky cave, no drums",
            "heroic march",
            "tense stealth",
            "happy menu retro",
        ]
        .iter()
        .enumerate()
        {
            let (spec, _) = crate::music::from_words(words);
            let c = crate::music::compose(&spec, i as u32).unwrap();
            let src = crate::music::to_hum(&spec, &c, words);
            let (_, r, heard) = super::hear(&src).unwrap_or_else(|e| panic!("{words}: {e:?}\n{src}"));
            assert!(!r.samples.is_empty());
            eprintln!("{words}: {}", heard.listening.verdict);
        }
        for (k, _) in crate::sfx::PRESETS {
            let p = crate::sfx::preset(k, 0).unwrap();
            let src = p.to_hum(k);
            let (_, r, heard) = super::hear(&src).unwrap_or_else(|e| panic!("{k}: {e:?}\n{src}"));
            assert!(r.samples.iter().any(|x| x.abs() > 0.01), "{k} silent\n{src}");
            eprintln!("{k}: {}", heard.listening.verdict);
            // The shortcut's effects are layered and leveled: never a
            // plain beep, a thud or a "bad" problem.
            let p = &heard.listening.problems;
            assert!(
                !p.iter().any(|x| [
                    "plain",
                    "smeared",
                    "static",
                    "unsettled",
                    "warble",
                    "sag",
                    "boing",
                    "thin_hit",
                    "chirp"
                ]
                .contains(&x.kind.as_str())
                    || x.severity == "bad"),
                "{k}: {:?}\n{src}",
                p.iter().map(|x| &x.what).collect::<Vec<_>>()
            );
        }
    }

    fn kinds(src: &str) -> Vec<String> {
        let (_, _, h) = super::hear(src).unwrap();
        h.listening.problems.iter().map(|p| format!("{}:{}", p.severity, p.kind)).collect()
    }

    // Rules tuned to a person's good/okay/bad ratings of 12 sounds.
    #[test]
    fn a_bare_beep_is_plain_and_a_layered_one_is_not() {
        let beep = "voice b: osc square; amp 0.003 0.05 1 0.1; level 6\nat 0 b C5 0.2\n";
        assert!(kinds(beep).contains(&"warn:plain".to_string()), "{:?}", kinds(beep));
        let layered = "reverb 0.12\nvoice b: osc square unison=3 detune=7; filter lp cut=2000 env=1.5 d=0.2; amp 0.003 0.05 1 0.1; level 6\n\
                       voice t: noise 1 hp=2500; amp 0.001 0.015 0 0.03; level -8\nat 0 b C5 0.2\nat 0 t x 0.01\n";
        assert!(!kinds(layered).iter().any(|k| k.ends_with(":plain")), "{:?}", kinds(layered));
    }

    #[test]
    fn an_explosion_with_no_crack_is_a_thud() {
        let thud = "voice body = boom\nat 0 body x 1.2\n";
        assert!(kinds(thud).contains(&"bad:muddy".to_string()), "{:?}", kinds(thud));
        let with_crack = "voice body = boom\nvoice crack = crack\nat 0 body x 1.2\nat 0 crack x 0.3 0.9\n";
        assert!(!kinds(with_crack).iter().any(|k| k.starts_with("bad:")), "{:?}", kinds(with_crack));
    }

    #[test]
    fn short_effects_are_not_smeared_boxy_shrill_or_static() {
        let smeared =
            "voice b: osc pulse fixed=880 unison=3 detune=7; pitch jump=7@0.05; reverb 0.15 0.25; amp 0.002 0.05 1 0.1\nat 0 b x 0.1\n";
        assert!(kinds(smeared).contains(&"warn:smeared".to_string()), "{:?}", kinds(smeared));
        let boxy = "voice b: osc pulse fixed=260; pitch slide=3; reverb 0.15 0.25; amp 0.002 0.05 1 0.1\nat 0 b x 0.1\n";
        assert!(kinds(boxy).contains(&"bad:muddy".to_string()), "{:?}", kinds(boxy));
        let shrill = "voice b: osc saw fixed=1500; pitch slide=-4; reverb 0.15 0.25; amp 0.002 0.05 1 0.1\nat 0 b x 0.1\n";
        assert!(kinds(shrill).contains(&"bad:harsh".to_string()), "{:?}", kinds(shrill));
        let blur = "voice b: osc tri fixed=880; pitch jump=7@0.05; amp 0.002 0.05 1 0.1\n  reverb 0.3 0.5\nat 0 b x 0.1\n";
        assert!(kinds(blur).contains(&"warn:smeared".to_string()), "{:?}", kinds(blur));
        let glitch = "voice b: osc tri fixed=880; pitch from=7 time=0.03; amp 0.002 0.05 1 0.05\nat 0 b x 0.03\n";
        assert!(kinds(glitch).contains(&"bad:unsettled".to_string()), "{:?}", kinds(glitch));
        let warble = "voice b: osc sine fixed=660; pitch vib=18/2; amp 0.04 0.05 1 0.5\nat 0 b x 0.34\n";
        assert!(kinds(warble).contains(&"bad:warble".to_string()), "{:?}", kinds(warble));
        let sag = "voice b: osc pulse fixed=880; pitch slide=-3; amp 0.002 0.05 1 0.1\nat 0 b x 0.1\n";
        assert!(kinds(sag).contains(&"warn:sag".to_string()), "{:?}", kinds(sag));
        let boing = "voice n: noise 1 lp=2000; amp 0.002 0.05 1 0.3\nvoice b: osc sine fixed=140; pitch from=7 time=0.12; amp 0.002 0.05 0 0.2\nat 0 n x 0.1\nat 0 b x 0.1\n";
        assert!(kinds(boing).contains(&"bad:boing".to_string()), "{:?}", kinds(boing));
        let tick = "voice n: noise 1 lp=3000; amp 0.002 0.01 0 0.03\nat 0 n x 0.01\n";
        assert!(kinds(tick).contains(&"bad:thin_hit".to_string()), "{:?}", kinds(tick));
        let chirp = "voice b: osc tri fixed=1000; pitch from=7 time=0.03; amp 0.002 0.05 1 0.05\nat 0 b x 0.08\n";
        assert!(kinds(chirp).contains(&"bad:chirp".to_string()), "{:?}", kinds(chirp));
        let flat =
            "voice b: osc pulse fixed=1000; filter lp cut=3000 env=1.5 d=0.05; reverb 0.15 0.25; amp 0.002 0.05 1 0.05\nat 0 b x 0.03\n";
        assert!(kinds(flat).contains(&"warn:static".to_string()), "{:?}", kinds(flat));
    }

    #[test]
    fn a_melody_with_one_stop_start_rhythm_is_boring() {
        let same = "tempo 100\nloop\nvoice m = flute\nvoice p = pad\n\
                    m: | C5 D5 E5 - | D5 E5 F5 - | E5 F5 G5 - | D5 E5 C5 - |\n\
                    p: | {C} | {Dm} | {C} | {G} |\n";
        assert!(kinds(same).contains(&"warn:same_rhythm".to_string()), "{:?}", kinds(same));
        let varied = "tempo 100\nloop\nvoice m = flute\nvoice p = pad\n\
                      m: | C5 D5 E5 - | (D5 E5)*2 F5 . | E5 - - G5 | C5 - - - |\n\
                      p: | {C} | {Dm} | {C} | {G} |\n";
        assert!(!kinds(varied).iter().any(|k| k.ends_with(":same_rhythm")), "{:?}", kinds(varied));
    }

    #[test]
    fn a_slow_loop_with_few_notes_is_sparse() {
        let slow = "tempo 70\nloop\nvoice p = pad\np: | [C4 E4 G4] | [A3 C4 E4] | [F3 A3 C4] | [G3 B3 D4] |\n";
        assert!(kinds(slow).contains(&"warn:sparse".to_string()), "{:?}", kinds(slow));
    }

    #[test]
    fn a_sound_that_misses_its_job_does_not_fit() {
        let beep = "meant door\nvoice b: osc square fixed=560; pitch slide=7; amp 0.03 0.05 1 0.15; reverb 0.15 0.25\nat 0 b x 0.4\n";
        assert!(kinds(beep).contains(&"bad:doesnt_fit".to_string()), "{:?}", kinds(beep));
        let boomy = "meant footstep\nvoice n: noise 1 lp=600; amp 0.002 0.05 1 0.08\nvoice b: osc sine fixed=60; amp 0.002 0.05 0 0.1; level +6\nat 0 n x 0.05\nat 0 b x 0.06\n";
        assert!(kinds(boomy).contains(&"bad:doesnt_fit".to_string()), "{:?}", kinds(boomy));
        let rushed = "tempo 120\nloop\nmeant tense stealth\nvoice p = pad\nvoice m = flute\n\
                      p: | {Am} | {F} | {E} | {Am} |\nm: | A4 C5 E5 - | F5 E5 C5 - | B4 - E5 - | A4 - - - |\n";
        assert!(kinds(rushed).contains(&"bad:doesnt_fit".to_string()), "{:?}", kinds(rushed));
        // Overrides on the line set the checks.
        let ok = "meant door noise=0-1\nvoice b: osc square fixed=560; pitch slide=7; amp 0.03 0.05 1 0.15\nat 0 b x 0.4\n";
        assert!(!kinds(ok).contains(&"bad:doesnt_fit".to_string()), "{:?}", kinds(ok));
        assert!(super::parse("meant door len=x\n").is_err());
    }
}
