//! Sound family: bells, alarms, tones, instruments, whistles, UI and abstract sounds.
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, ONE_HIT, Recipe, fight, generic, l};

/// One struck ring (a bell, a gong, a chime): from the strike, long enough
/// for its tail. Recordings of bells are often long, so longer ones count.
const ONE_RING: &[Layer] = &[l("take", "", 0.0, 1.0, 5.0).own().long(30.0)];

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
        ONE_RING,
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
    generic(
        "siren: a siren of an emergency vehicle or a warning siren",
        &[
            // Outweighs the vehicle and fire words that say whose siren.
            ("siren", 2.8),
            ("police", 0.3),
            ("ambulance", 1.0),
            ("raid", 0.3),
        ],
        &["Siren", "Emergency vehicle", "Civil defense siren"],
        None,
        ONE_BED,
    )
    .rank(10010),
    generic(
        "alarm: an alarm or a warning beeper",
        &[("alarm", 1.4), ("beeper", 1.3), ("detector", 1.0), ("smoke", 0.4)],
        &["Alarm", "Fire alarm", "Smoke detector, smoke alarm", "Beep, bleep"],
        None,
        ONE_BED,
    )
    .rank(10020),
    generic(
        "buzzer: a door, game show or machine buzzer",
        &[("buzzer", 1.6)],
        &["Buzzer"],
        None,
        ONE_BED,
    )
    .rank(10060),
    generic(
        "clock: a clock or watch ticking",
        &[("clock", 1.3), ("watch", 0.7), ("tick", 1.0), ("metronome", 1.3), ("pendulum", 1.2)],
        &["Tick-tock", "Tick", "Clock"],
        None,
        ONE_BED,
    )
    .rank(10030),
    generic(
        "click: one click of a switch, a button or a mouse",
        &[("click", 1.4), ("switch", 1.1), ("mouse", 0.3), ("toggle", 1.0)],
        &["Clicking", "Tick", "Tap"],
        None,
        ONE_HIT,
    )
    .rank(10040),
    generic(
        "till: a cash register",
        &[("cash", 1.2), ("register", 0.9), ("till", 1.0), ("checkout", 0.9)],
        &["Cash register", "Mechanisms", "Ding"],
        None,
        ONE_RING,
    )
    .rank(10050),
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
    ("radio", &["Radio", "Static"]),
    ("cash", &["Cash register"]),
    ("switch", &["Clicking", "Tick"]),
    ("police", &["Police car (siren)"]),
    ("ambulance", &["Ambulance (siren)"]),
    ("raid", &["Civil defense siren"]),
    ("ringing", &["Bell", "Telephone bell ringing"]),
    ("detector", &["Smoke detector, smoke alarm", "Beep, bleep"]),
];
