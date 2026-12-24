//! Sound family: bells, alarms, tones, instruments, whistles, UI and abstract sounds.
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, ONE_HIT, Recipe, fight, generic, l};

/// This family's recipes.
pub(super) const RECIPES: &[Recipe] = &[
    generic(
        "bell: a bell, chime or gong",
        &[
            ("bell", 1.3),
            ("bells", 1.3),
            ("chime", 1.2),
            ("chimes", 1.2),
            ("gong", 1.3),
            ("ding", 0.8),
            ("doorbell", 1.3),
            ("ringing", 0.4),
        ],
        &[
            "Bell",
            "Church bell",
            "Ding",
            "Chime",
            "Wind chime",
            "Gong",
            "Jingle bell",
            "Bicycle bell",
            "Doorbell",
        ],
        None,
        ONE,
    )
    .rank(160),
    generic(
        "string: a bow string or a plucked string released",
        &[
            ("bow", 0.9),
            ("string", 1.0),
            ("twang", 1.3),
            ("bowstring", 1.3),
            ("pluck", 1.0),
            ("release", 0.3),
        ],
        &["Plucked string instrument", "Arrow"],
        None,
        ONE_HIT,
    )
    .rank(330),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("bell", &["Bell", "Church bell", "Ding", "Jingle bell", "Bicycle bell"]),
    ("chime", &["Chime", "Wind chime", "Bell"]),
    ("gong", &["Gong", "Bell"]),
    ("doorbell", &["Doorbell", "Ding-dong"]),
    ("siren", &["Siren", "Emergency vehicle"]),
    ("click", &["Clicking", "Tick", "Tap"]),
    ("clock", &["Tick-tock", "Tick", "Clock"]),
    ("typing", &["Typing", "Computer keyboard"]),
    ("alarm", &["Alarm", "Beep, bleep"]),
    ("whistle", &["Whistle", "Whistling"]),
    ("beep", &["Beep, bleep"]),
    ("whistling", &["Whistling", "Whistle"]),
    ("tick", &["Tick-tock", "Tick", "Clock"]),
    ("phone", &["Telephone bell ringing", "Ringtone", "Telephone"]),
    ("telephone", &["Telephone bell ringing", "Ringtone", "Telephone"]),
    ("ringtone", &["Ringtone", "Telephone"]),
    ("dial", &["Dial tone", "Telephone dialing, DTMF"]),
    ("tv", &["Television", "Speech"]),
    ("television", &["Television", "Speech"]),
    ("radio", &["Radio", "Speech"]),
    ("cash", &["Cash register"]),
];
