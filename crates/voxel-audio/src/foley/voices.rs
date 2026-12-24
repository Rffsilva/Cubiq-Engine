//! Sound family: voices, crowd, body sounds.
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
        "voices: people (a shout, a cry, laughter, a crowd)",
        &[
            ("crowd", 1.2),
            ("cheer", 1.1),
            ("cheering", 1.1),
            ("applause", 1.2),
            ("clapping", 1.0),
            ("laugh", 1.2),
            ("laughing", 1.2),
            ("scream", 1.2),
            ("screaming", 1.2),
            ("shout", 1.2),
            ("shouting", 1.2),
            ("yell", 1.2),
            ("cry", 1.0),
            ("crying", 1.0),
            ("grunt", 1.2),
            ("groan", 1.2),
            ("pain", 0.6),
            ("breathing", 1.0),
            ("cough", 1.2),
            ("coughing", 1.2),
            ("sneeze", 1.2),
            ("sneezing", 1.2),
            ("whisper", 1.2),
            ("whispering", 1.2),
            ("voice", 1.2),
            ("speech", 1.2),
            ("talk", 1.0),
            ("murmur", 1.1),
            ("gasp", 1.0),
            ("gasping", 1.0),
            ("snoring", 1.2),
            ("burp", 1.2),
            ("hiccup", 1.2),
            ("war", 0.5),
            ("children", 0.8),
            ("baby", 0.8),
            ("man", 0.4),
            ("woman", 0.4),
            ("soldiers", 0.5),
        ],
        &[
            "Speech",
            "Shout",
            "Yell",
            "Screaming",
            "Laughter",
            "Crowd",
            "Cheering",
            "Grunt",
            "Groan",
            "Human voice",
        ],
        None,
        ONE,
    )
    .rank(220),
    generic(
        "body: a heartbeat, a stomach",
        &[
            ("heartbeat", 1.3),
            ("heart", 1.1),
            ("stomach", 0.7),
            ("rumbling", 0.6),
            ("pulse", 1.0),
        ],
        &["Heart sounds, heartbeat", "Stomach rumble"],
        None,
        ONE,
    )
    .rank(300),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("crowd", &["Crowd", "Cheering", "Hubbub, speech noise, speech babble"]),
    ("cheer", &["Cheering", "Crowd", "Applause"]),
    ("applause", &["Applause", "Clapping"]),
    ("laugh", &["Laughter", "Giggle"]),
    ("scream", &["Screaming", "Yell"]),
    ("shout", &["Shout", "Yell"]),
    ("cry", &["Shout", "Yell", "Crying, sobbing"]),
    ("grunt", &["Grunt", "Groan"]),
    ("voice", &["Speech"]),
    ("yell", &["Yell", "Shout"]),
    ("blood", &["Splash, splatter", "Squish"]),
    ("splatter", &["Splash, splatter", "Squish"]),
    ("baby", &["Baby cry, infant cry", "Crying, sobbing", "Baby laughter"]),
    ("sneeze", &["Sneeze"]),
    ("cough", &["Cough", "Throat clearing"]),
    ("clap", &["Clapping", "Applause", "Hands"]),
    ("breath", &["Breathing", "Pant", "Gasp"]),
    ("breathing", &["Breathing", "Pant", "Gasp"]),
    ("pant", &["Pant", "Breathing"]),
    ("gasp", &["Gasp", "Breathing"]),
    ("giggle", &["Giggle", "Laughter"]),
    ("chuckle", &["Chuckle, chortle", "Laughter"]),
    ("snore", &["Snoring", "Breathing"]),
    ("snoring", &["Snoring", "Breathing"]),
    ("finger", &["Finger snapping", "Clicking"]),
    ("murmur", &["Hubbub, speech noise, speech babble", "Chatter", "Crowd"]),
    ("chatter", &["Chatter", "Hubbub, speech noise, speech babble"]),
    ("heartbeat", &["Heart sounds, heartbeat", "Heart murmur"]),
    ("heart", &["Heart sounds, heartbeat", "Heart murmur"]),
    ("stomach", &["Stomach rumble"]),
];
