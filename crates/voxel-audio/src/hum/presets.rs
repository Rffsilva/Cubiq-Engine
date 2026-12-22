//! Built-in voices, written in Hum itself so an agent can read exactly
//! what each one is (`voice lead = pluck` starts from one; lines under it
//! replace that part: a new `osc` replaces all the preset's sources, a
//! new `filter` its filters, a new effect its effects).

use super::ast::Voice;
use super::parse::module_into;

/// Name, what it is for, and its modules.
pub const PRESETS: &[(&str, &str, &str)] = &[
    // Pitched instruments.
    (
        "piano",
        "soft electric piano: chords, gentle melodies",
        "osc sine fm=1:1.4 fmdecay=0.5; osc sine oct=1 level=0.2 fm=3:0.6 fmdecay=0.15; amp 0.003 1.6 0.12 0.35; eq high=-2",
    ),
    (
        "pluck",
        "short bright pluck: arpeggios, fast melodies",
        "osc saw; osc square oct=-1 level=0.3; filter lp cut=700 res=0.2 env=2.5 d=0.22 key=0.5; amp 0.002 0.35 0 0.18; level +8",
    ),
    (
        "pad",
        "slow wide chords that fill the background",
        "osc saw unison=5 detune=16; osc tri oct=-1 level=0.4; filter lp cut=1100 res=0.1 key=0.3; amp 0.5 1 0.8 1.2; chorus 0.35; reverb 0.35 0.8; level -2",
    ),
    (
        "strings",
        "bowed strings: long notes, swells",
        "osc saw unison=3 detune=9; filter lp cut=2400 res=0.05 key=0.4; amp 0.18 0.4 0.85 0.5; pitch vib=5.5/0.1; reverb 0.25 0.7; level -5",
    ),
    (
        "lead",
        "singing synth lead for melodies",
        "osc saw unison=2 detune=7; osc square level=0.35; filter lp cut=2600 res=0.15 key=0.5; amp 0.01 0.25 0.7 0.2; pitch vib=5/0.12 glide=0.03; delay 3/16 0.25 0.15",
    ),
    (
        "flute",
        "breathy soft flute",
        "osc sine; osc tri level=0.25; noise 0.05 color=pink hp=1500 lp=6000; amp 0.06 0.2 0.85 0.15; pitch vib=5/0.1; reverb 0.2; level -2",
    ),
    (
        "bell",
        "glassy bell: chimes, pickups, magic",
        "osc sine fm=3.5:3 fmdecay=0.7; osc sine oct=2 level=0.15 fm=1.4:1 fmdecay=0.3; amp 0.001 2.5 0 1.5; reverb 0.25; level -3",
    ),
    (
        "organ",
        "steady organ",
        "osc sine; osc sine oct=1 level=0.5; osc sine oct=2 level=0.25; osc sine semi=19 level=0.15; amp 0.01 0.1 1 0.08; tremolo 6 0.12; level -1",
    ),
    (
        "choir",
        "soft 'aah' voices",
        "osc saw unison=4 detune=18; filter bp cut=850 res=0.35 key=0.2; filter lp cut=2800; amp 0.35 0.5 0.85 0.6; pitch vib=4.5/0.08; reverb 0.4 0.8",
    ),
    (
        "brass",
        "bold brass stabs and fanfares",
        "osc saw unison=2 detune=5; filter lp cut=700 res=0.15 env=2 a=0.04 d=0.25 key=0.5; amp 0.03 0.2 0.75 0.15; pitch from=-1 time=0.06; level -3",
    ),
    (
        "marimba",
        "wooden mallet: cheerful, light",
        "osc sine; osc sine oct=2 semi=0 level=0.25 decay=0.08; amp 0.001 0.45 0 0.2; level +6",
    ),
    (
        "harp",
        "plucked harp",
        "osc tri; osc sine oct=1 level=0.3; filter lp cut=1800 env=1.5 d=0.4 key=0.5; amp 0.002 1.2 0 0.6; reverb 0.25; level +3",
    ),
    (
        "bass",
        "round synth bass",
        "osc saw; osc sine oct=-1 level=0.6; filter lp cut=320 res=0.25 env=1.6 d=0.15 key=0.3; amp 0.004 0.3 0.65 0.08; level +4",
    ),
    (
        "sub",
        "deep sine bass you feel more than hear",
        "osc sine; osc tri level=0.15; amp 0.004 0.2 0.9 0.08; level -5",
    ),
    (
        "chip",
        "retro square lead (8-bit)",
        "osc square pw=0.25; amp 0.002 0.06 0.7 0.04; level -5",
    ),
    (
        "chipbass",
        "retro triangle bass (8-bit)",
        "osc tri; amp 0.002 0.05 0.9 0.03; level -3",
    ),
    // Drums: hit them with x.
    (
        "kick",
        "kick drum: the beat's thump",
        "osc sine fixed=48; osc sine fixed=48 level=0.4 decay=0.02 hp=600; pitch from=36 time=0.07; amp 0.001 0.38 0 0.05; drive 0.25; level +4",
    ),
    (
        "snare",
        "snare drum: the backbeat crack",
        "osc tri fixed=190 decay=0.07; pitch from=5 time=0.03; noise 0.75 hp=1400 lp=9000 decay=0.16; amp 0.001 0.22 0 0.05; level +15",
    ),
    ("hat", "closed hi-hat: ticks", "noise 1 hp=7500; amp 0.001 0.045 0 0.02; level +10"),
    ("openhat", "open hi-hat: sizzle", "noise 1 hp=6500; amp 0.001 0.35 0 0.12; level +2"),
    (
        "clap",
        "hand clap",
        "noise 1 hp=900 lp=5500; amp 0.001 0.14 0 0.05; reverb 0.2 0.3; level +10",
    ),
    (
        "tom",
        "tom drum (pitched by note)",
        "osc sine; pitch from=7 time=0.12; amp 0.001 0.4 0 0.1; note G2; level +4",
    ),
    (
        "shaker",
        "soft shaker",
        "noise 0.8 hp=4500 lp=11000; amp 0.015 0.06 0 0.03; level +6",
    ),
    (
        "crash",
        "crash cymbal",
        "noise 1 hp=3500; osc square fixed=540 fm=1.48:4 level=0.15 hp=2000; amp 0.001 1.8 0 0.6; level -4",
    ),
    // Effect sources.
    (
        "boom",
        "deep explosion body: layer a crack on top or it is only a thud",
        "osc brown lp=900; osc sine fixed=55 level=0.8; pitch from=12 time=0.3; filter lp cut=500 env=2 d=0.4; amp 0.004 0.9 0 0.6; drive 0.35; level +2",
    ),
    (
        "crack",
        "bright noise snap: the bite of explosions, hits and breaks",
        "noise 1 hp=1500; amp 0.001 0.05 0 0.2; drive 0.3; reverb 0.2 0.5; level +4",
    ),
    (
        "whoosh",
        "air moving past: swings, dashes",
        "osc pink; filter bp cut=500 res=0.45 env=2.5 a=0.25 d=0.35; amp 0.2 0.3 0 0.3; level +11",
    ),
    (
        "zap",
        "laser or spark",
        "osc square; osc saw level=0.4 semi=7; pitch from=24 time=0.18; filter lp cut=2500 env=2 d=0.15; amp 0.002 0.2 0 0.08; reverb 0.15 0.4; level +9",
    ),
    (
        "blip",
        "short UI blip",
        "osc square pw=0.3; osc sine oct=1 level=0.3; pitch from=7 time=0.03; filter lp cut=2500 env=1.5 d=0.05; amp 0.004 0.08 0 0.05; reverb 0.12 0.3; level +14",
    ),
    (
        "growl",
        "creature voice: growls, roars, snarls (play it low, E2-E3; pitch slide for a roar)",
        "osc saw; noise 0.6 color=pink; filter bp cut=1100 res=0.35; filter lp cut=3000; amp 0.05 0.4 0.7 0.25; pitch vib=6/0.3; tremolo 18 0.35; drive 0.2; level +4",
    ),
    (
        "rumble",
        "low steady rumble: engines, earthquakes",
        "osc brown lp=300; osc sine fixed=40 level=0.4; amp 0.3 1 0.8 0.6; tremolo 7 0.3; level +5",
    ),
];

pub fn names() -> Vec<&'static str> {
    PRESETS.iter().map(|p| p.0).collect()
}

/// A built-in voice by name.
pub fn voice(name: &str) -> Option<Voice> {
    let (_, _, text) = PRESETS.iter().find(|p| p.0 == name)?;
    let mut v = Voice::new(name);
    for m in text.split(';') {
        module_into(&mut v, m.trim()).unwrap_or_else(|e| panic!("preset {name}: {e}"));
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_preset_reads() {
        for (n, _, _) in super::PRESETS {
            assert!(super::voice(n).is_some());
        }
    }
}

#[cfg(test)]
mod levels {
    /// Prints each preset's loudness playing four C4 quarter notes (or
    /// hits), to keep the built-ins balanced with each other.
    #[test]
    #[ignore]
    fn preset_loudness() {
        for (n, _, _) in super::PRESETS {
            let src = format!("tempo 120\nvoice v = {n}\nv: | C4 C4 C4 C4 | x x x x |\n");
            let song = super::super::parse(&src).unwrap();
            let r = super::super::render(&song).unwrap();
            let l = super::super::listen::listen(&r.samples, &Default::default());
            eprintln!(
                "{n:10} loudest {:6.1} LUFS  integrated {:6.1}  limited {:.1}",
                l.facts.loudest_lufs, l.facts.loudness_lufs, r.limited_db
            );
        }
    }
}
