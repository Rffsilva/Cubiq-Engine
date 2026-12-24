//! Sound family: voices, crowd, body sounds.
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, ONE_HIT, Recipe, fight, generic, l};

/// A street: the recording the words find, and traffic going by under it.
const STREET: &[Layer] = &[
    l("street", "", 0.0, 1.0, 4.0).own().long(30.0).swell(),
    l("traffic", "city street traffic", -3.0, 1.0, 4.0).long(30.0).swell(),
];

/// This family's recipes. One per kind of voice, so that each looks for its
/// own classes: a laugh must not lose to a clear recording of speech.
pub(super) const RECIPES: &[Recipe] = &[
    generic(
        "shouting voices: a shout, a scream, a war cry",
        &[
            ("scream", 1.2),
            ("shout", 1.2),
            ("yell", 1.2),
            ("shriek", 1.2),
            ("holler", 1.2),
            ("cry", 0.9),
            ("war", 0.5),
            ("battle", 0.3),
            ("man", 0.4),
            ("woman", 0.4),
            ("soldiers", 0.5),
        ],
        &["Shout", "Yell", "Screaming", "Bellow", "Children shouting"],
        None,
        ONE,
    )
    .rank(220),
    generic(
        "voices in pain or effort: a grunt, a groan",
        &[
            ("grunt", 1.2),
            ("groan", 1.2),
            ("moan", 1.2),
            ("pain", 0.6),
            ("hurt", 0.6),
            ("man", 0.4),
            ("woman", 0.4),
        ],
        &["Grunt", "Groan", "Wail, moan"],
        None,
        ONE,
    )
    .rank(9010),
    generic(
        "weeping voices: a baby, a person crying",
        &[
            ("crying", 1.0),
            ("sob", 1.2),
            ("sobbing", 1.2),
            ("weep", 1.2),
            ("whimper", 1.0),
            ("baby", 0.8),
            ("infant", 0.8),
            ("man", 0.4),
            ("woman", 0.4),
            ("children", 0.4),
        ],
        &["Baby cry, infant cry", "Crying, sobbing", "Whimper"],
        None,
        ONE,
    )
    .rank(9020),
    generic(
        "laughing voices: a laugh, a giggle, a chuckle",
        &[
            ("laugh", 1.2),
            ("laughter", 1.2),
            ("giggle", 1.2),
            ("giggling", 1.2),
            ("chuckle", 1.2),
            ("chuckling", 1.2),
            ("cackle", 1.2),
            ("cackling", 1.2),
            ("children", 0.8),
            ("baby", 0.8),
            ("man", 0.4),
            ("woman", 0.4),
        ],
        &["Laughter", "Giggle", "Chuckle, chortle", "Belly laugh", "Baby laughter", "Snicker"],
        None,
        ONE,
    )
    .rank(9030),
    generic(
        "crowd: people together (cheering, applause, murmur)",
        &[
            ("crowd", 1.2),
            ("audience", 1.2),
            ("cheer", 1.1),
            ("applause", 1.2),
            ("murmur", 1.1),
            ("hubbub", 1.2),
            ("chatter", 1.1),
            ("riot", 1.0),
            ("war", 0.3),
            ("soldiers", 0.5),
        ],
        &["Crowd", "Cheering", "Applause", "Hubbub, speech noise, speech babble", "Chatter"],
        None,
        ONE_BED,
    )
    .rank(9040),
    generic(
        "street: people and traffic together",
        &[
            ("street", 1.0),
            ("city", 0.5),
            ("busy", 0.4),
            ("crowd", 0.3),
            ("people", 0.3),
            ("traffic", 0.3),
        ],
        &["Traffic noise, roadway noise", "Hubbub, speech noise, speech babble", "Vehicle"],
        None,
        STREET,
    )
    .rank(9045),
    generic(
        "children: playing, shouting",
        &[
            ("children", 0.9),
            ("kids", 0.9),
            ("playground", 1.2),
            ("schoolyard", 1.2),
            ("playing", 0.4),
        ],
        &["Children playing", "Children shouting", "Child speech, kid speaking"],
        None,
        ONE_BED,
    )
    .rank(9050),
    generic(
        "hands: clapping, a finger snap",
        &[("clapping", 1.0), ("clap", 1.0), ("finger", 0.8), ("snap", 0.5), ("hands", 0.4)],
        &["Clapping", "Hands", "Finger snapping"],
        None,
        ONE,
    )
    .rank(9060),
    generic(
        "breath and throat: breathing, a cough, a sneeze, a burp",
        &[
            ("breathing", 1.0),
            ("breath", 1.0),
            ("panting", 1.0),
            ("gasp", 1.0),
            ("sigh", 1.0),
            ("yawn", 1.0),
            ("sniff", 1.0),
            ("cough", 1.2),
            ("sneeze", 1.2),
            ("sneezing", 1.2),
            ("snoring", 1.2),
            ("snore", 1.2),
            ("burp", 1.2),
            ("belch", 1.2),
            ("hiccup", 1.2),
            ("throat", 0.8),
            ("man", 0.4),
            ("woman", 0.4),
            ("baby", 0.4),
        ],
        &[],
        None,
        ONE,
    )
    .rank(9070),
    generic(
        "speaking voices: speech, a whisper",
        &[
            ("voice", 1.2),
            ("speech", 1.2),
            ("talk", 1.0),
            ("whisper", 1.2),
            ("man", 0.4),
            ("woman", 0.4),
        ],
        &["Speech", "Whispering"],
        None,
        ONE,
    )
    .rank(9080),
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
///
/// Left out on purpose, as other sounds are described with them: "stomach"
/// (a knee to the stomach does not rumble) and "clap" (a thunder clap is not
/// hands). "stomach rumbling" and "clapping" are AudioSet's own names.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("crowd", &["Crowd", "Hubbub, speech noise, speech babble", "Cheering"]),
    ("cheer", &["Cheering", "Crowd", "Applause"]),
    ("applause", &["Applause", "Clapping"]),
    ("laugh", &["Laughter", "Giggle"]),
    ("scream", &["Screaming", "Yell"]),
    ("shout", &["Shout", "Yell"]),
    ("cry", &["Crying, sobbing", "Shout", "Yell"]),
    ("grunt", &["Grunt", "Groan"]),
    ("voice", &["Speech"]),
    ("yell", &["Yell", "Shout"]),
    ("blood", &["Splash, splatter", "Squish"]),
    ("splatter", &["Splash, splatter", "Squish"]),
    ("baby", &["Baby cry, infant cry", "Crying, sobbing", "Baby laughter"]),
    ("sneeze", &["Sneeze"]),
    ("cough", &["Cough", "Throat clearing"]),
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
    ("children", &["Children playing", "Children shouting", "Child speech, kid speaking"]),
    ("kids", &["Children playing", "Children shouting", "Child speech, kid speaking"]),
    ("playground", &["Children playing", "Children shouting"]),
    ("belch", &["Burping, eructation"]),
    ("sob", &["Crying, sobbing", "Whimper"]),
    ("sobbing", &["Crying, sobbing", "Whimper"]),
    ("weep", &["Crying, sobbing", "Whimper"]),
    ("moan", &["Wail, moan", "Groan"]),
    ("audience", &["Applause", "Crowd", "Cheering"]),
    ("whisper", &["Whispering"]),
];
