//! Does it fit what it is meant to be? A sound can be clean and still be
//! wrong for its job: a footstep that booms, a door that beeps, a splash
//! that rings like metal, stealth music that rushes. `meant door` in the
//! source names the job; the ears then check the sound against what
//! players expect of it (the table below, which `meant` can override).

use super::listen::{Facts, Kind, Problem};

/// What players expect of one kind of sound. Each check is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expect {
    /// The words that name it ("step", "footstep").
    pub words: &'static [&'static str],
    /// What it should be like, in words (shown when it does not fit).
    pub like: &'static str,
    /// Music (checks tempo) or an effect (checks the sound).
    pub music: bool,
    /// How long it is heard (`heard_s`), seconds.
    pub heard_s: Option<(f32, f32)>,
    /// Noisiness, 0 (pure tone) to 1 (pure noise).
    pub noise: Option<(f32, f32)>,
    /// Most of the energy that may sit below 250 Hz, percent.
    pub low_max: Option<f32>,
    /// How far the main tone moves, semitones (+ rises).
    pub moves: Option<(f32, f32)>,
    /// Beats per minute.
    pub tempo: Option<(f32, f32)>,
}

const fn e(words: &'static [&'static str], like: &'static str) -> Expect {
    Expect {
        words,
        like,
        music: false,
        heard_s: None,
        noise: None,
        low_max: None,
        moves: None,
        tempo: None,
    }
}

/// What the ears expect, by job. Tuned to a person's ratings: each line
/// is a reason they gave for "doesn't fit".
pub fn table() -> Vec<Expect> {
    vec![
        Expect {
            heard_s: Some((0.0, 0.2)),
            noise: Some((0.4, 1.0)),
            low_max: Some(35.0),
            ..e(
                &["step", "steps", "footstep", "footsteps"],
                "a short, dry tick of noise with little low end (it booms otherwise)",
            )
        },
        Expect {
            heard_s: Some((0.0, 0.35)),
            noise: Some((0.3, 1.0)),
            low_max: Some(50.0),
            ..e(&["land", "landing"], "a short soft thud: noise with some low end, not a boom")
        },
        Expect {
            heard_s: Some((0.3, 3.0)),
            noise: Some((0.6, 1.0)),
            low_max: Some(20.0),
            ..e(
                &["splash", "water", "wave"],
                "a washy burst of noise that spreads out, no hard crack and no thump (those ring like metal)",
            )
        },
        Expect {
            noise: Some((0.25, 1.0)),
            ..e(
                &["door", "gate", "hatch"],
                "a mechanical sound: noise or grind in it, not a pure beep",
            )
        },
        Expect {
            heard_s: Some((0.18, 1.0)),
            ..e(
                &["laser", "zap", "blaster"],
                "a zap that lasts long enough to hear it fall (about 0.2 s or more)",
            )
        },
        Expect {
            heard_s: Some((0.35, 6.0)),
            noise: Some((0.6, 1.0)),
            ..e(&["explosion", "boom", "blast"], "a long burst of noise that rumbles away")
        },
        Expect {
            heard_s: Some((0.0, 0.25)),
            ..e(&["blip", "click", "select"], "a tiny short tone")
        },
        Expect {
            heard_s: Some((2.0, 20.0)),
            noise: Some((0.5, 1.0)),
            ..e(
                &[
                    "ambience",
                    "ambient",
                    "atmosphere",
                    "air",
                    "room",
                    "wind",
                    "courtyard",
                    "forest",
                    "night",
                ],
                "a steady bed of noise that lasts (2 s or more): air, room, wind, not a tune",
            )
        },
        Expect {
            heard_s: Some((0.25, 6.0)),
            noise: Some((0.15, 0.9)),
            ..e(
                &[
                    "creature", "monster", "animal", "beast", "growl", "roar", "snarl", "howl", "grunt", "hiss",
                ],
                "a voiced, rough sound that lasts (0.25 s or more): a buzzy tone through a narrow band with breath noise, roughened (tremolo, drive) and moving in pitch",
            )
        },
        Expect {
            heard_s: Some((1.5, 20.0)),
            noise: Some((0.0, 0.7)),
            ..e(
                &["tension", "suspense", "dread", "drone", "riser", "build", "film"],
                "held tones that last (1.5 s or more) and swell; more tone than noise",
            )
        },
        Expect {
            music: true,
            tempo: Some((50.0, 95.0)),
            ..e(
                &["stealth", "sneak", "sneaking", "tense"],
                "slow and held back (under 95 bpm), so the tension builds",
            )
        },
        Expect {
            music: true,
            tempo: Some((130.0, 220.0)),
            ..e(
                &["boss", "battle", "fight", "combat", "chase"],
                "fast and driving (130 bpm or more)",
            )
        },
        Expect {
            music: true,
            tempo: Some((50.0, 110.0)),
            ..e(
                &["calm", "sad", "peaceful", "lullaby", "sleep", "rain"],
                "unhurried (110 bpm or less)",
            )
        },
    ]
}

/// The words of a `meant` line, lower case.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Read `len=0-0.2 noise=0.4-1 low=35 moves=-60--5 tempo=60-95` overrides.
fn overrides(text: &str, x: &mut Expect) -> Result<(), String> {
    let range = |v: &str| -> Option<(f32, f32)> {
        // "a-b" where b may be negative ("-60--5").
        let i = v[1..].find('-')? + 1;
        Some((v[..i].parse().ok()?, v[i + 1..].parse().ok()?))
    };
    for tok in text.split_whitespace().filter(|t| t.contains('=')) {
        let (k, v) = tok.split_once('=').unwrap_or_default();
        let bad = || format!("meant: '{tok}' needs a range like {k}=0.1-0.3");
        match k {
            "len" | "heard" => x.heard_s = Some(range(v).ok_or_else(bad)?),
            "noise" => x.noise = Some(range(v).ok_or_else(bad)?),
            "moves" | "move" => x.moves = Some(range(v).ok_or_else(bad)?),
            "tempo" => x.tempo = Some(range(v).ok_or_else(bad)?),
            "low" => x.low_max = Some(v.parse().map_err(|_| "meant: low is a percent: 'low=35'".to_string())?),
            _ => return Err(format!("meant: unknown check '{k}' (len, noise, low, moves, tempo)")),
        }
    }
    Ok(())
}

/// Check a `meant` line: errors in its overrides come back as text.
pub fn check_line(text: &str) -> Result<(), String> {
    overrides(text, &mut Expect::default())
}

/// What the job named by `meant` expects, overrides applied.
pub fn expect_for(meant: &str, music: bool) -> Option<Expect> {
    let named: Vec<&str> = meant.split_whitespace().filter(|t| !t.contains('=')).collect();
    let w = words(&named.join(" "));
    let mut x = table()
        .into_iter()
        .find(|x| x.music == music && x.words.iter().any(|k| w.iter().any(|m| m == k)))
        .unwrap_or_else(|| Expect {
            music,
            ..Expect::default()
        });
    overrides(meant, &mut x).ok()?;
    let any = x.heard_s.is_some() || x.noise.is_some() || x.low_max.is_some() || x.moves.is_some() || x.tempo.is_some();
    any.then_some(x)
}

/// Where the sound misses what it is meant to be.
pub fn check(meant: &str, f: &Facts, tempo: Option<f32>) -> Vec<Problem> {
    let music = f.kind == Kind::Music;
    let Some(x) = expect_for(meant, music) else {
        return Vec::new();
    };
    let mut why = Vec::new();
    let mut fix = Vec::new();
    let heard = f.heard_s;
    if let Some((lo, hi)) = x.heard_s {
        if heard < lo {
            why.push(format!("it is over in {heard:.2} s (wants {lo:.2} s or more)"));
            fix.push("hold or decay longer");
        } else if heard > hi {
            why.push(format!("it rings for {heard:.2} s (wants {hi:.2} s at most)"));
            fix.push("shorten the decay");
        }
    }
    if let Some((lo, hi)) = x.noise {
        if f.noisiness < lo {
            why.push(format!(
                "it is {:.0}% noise, a plain tone (wants {:.0}% or more)",
                f.noisiness * 100.0,
                lo * 100.0
            ));
            fix.push("add a noise layer");
        } else if f.noisiness > hi {
            why.push(format!(
                "it is {:.0}% noise (wants {:.0}% at most)",
                f.noisiness * 100.0,
                hi * 100.0
            ));
            fix.push("add a tone");
        }
    }
    if let Some(max) = x.low_max {
        let low: f32 = f.bands.iter().filter(|b| b.hz[1] <= 250.0).map(|b| b.share).sum();
        if low > max {
            why.push(format!("{low:.0}% of it is below 250 Hz, a boom (wants {max:.0}% at most)"));
            fix.push("high-pass it and drop any low body");
        }
    }
    if let Some((lo, hi)) = x.moves {
        let m = f.pitch_move;
        if m < lo || m > hi {
            let heard = if m.abs() < 0.5 {
                "its pitch is heard as steady".to_string()
            } else {
                format!("its pitch moves {m:+.0} semitones")
            };
            why.push(format!("{heard} (wants {lo:+.0} to {hi:+.0})"));
            fix.push("move the pitch further, over a longer note");
        }
    }
    if let (Some((lo, hi)), Some(t)) = (x.tempo, tempo)
        && (t < lo || t > hi)
    {
        why.push(format!("it runs at {t:.0} bpm (wants {lo:.0} to {hi:.0})"));
        fix.push(if t > hi { "slow the tempo" } else { "raise the tempo" });
    }
    if why.is_empty() {
        return Vec::new();
    }
    vec![Problem {
        severity: "bad".into(),
        kind: "doesnt_fit".into(),
        what: format!(
            "Does not fit '{}': {}. It should be {}.",
            meant.split_whitespace().filter(|t| !t.contains('=')).collect::<Vec<_>>().join(" "),
            why.join("; "),
            if x.like.is_empty() { "what the meant line asks" } else { x.like }
        ),
        fix: fix.join("; "),
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn film_tension_and_ambience_have_expectations() {
        let t = expect_for("film tension", false).expect("tension is known");
        assert_eq!(t.heard_s, Some((1.5, 20.0)));
        let a = expect_for("night courtyard ambience", false).expect("ambience is known");
        assert_eq!(a.noise, Some((0.5, 1.0)));
    }
}
