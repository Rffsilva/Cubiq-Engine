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
pub mod critique;
pub mod fft;
pub mod listen;
pub mod parse;
pub mod presets;
pub mod render;
pub mod theory;

pub use ast::Song;
pub use parse::{HumError, parse};
pub use render::{Played, Rendered, render};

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
    let score = critique::critique(song, r);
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
        }
    }
}
