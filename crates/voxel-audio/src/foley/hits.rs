//! Sound family: punches, kicks, blocks, body falls, landings, bone, ball games.
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, ONE_HIT, Recipe, fight, generic, l};

/// A hit as one recording: the thing itself, cut to its own length.
const HIT: &[Layer] = &[l("hit", "", 0.0, 1.0, 0.5).own().long(0.8)];

/// This family's recipes.
pub(super) const RECIPES: &[Recipe] = &[
    fight(
        "punch: a heavy punch, the crack of the hit and a low thump",
        &[
            ("punch", 1.0),
            ("fist", 1.0),
            ("jab", 1.0),
            ("uppercut", 1.3),
            ("kick", 0.9),
            ("knee", 0.8),
            ("elbow", 1.2),
            ("headbutt", 1.3),
            ("bump", 0.6),
            ("hit", 0.35),
            ("strike", 0.35),
            ("blow", 0.4),
            ("melee", 0.6),
            ("bash", 0.6),
            ("stomach", 0.3),
            ("belly", 0.3),
            ("gut", 0.3),
            ("ribs", 0.3),
            ("chin", 0.3),
            ("jaw", 0.3),
            ("face", 0.3),
            ("bag", 0.3),
            ("boxer", 0.8),
            ("boxing", 0.8),
            ("palm", 0.5),
            ("forearm", 0.6),
            ("flesh", 0.6),
            ("block", 0.5),
            ("blocking", 0.5),
        ],
        &["Whack, thwack", "Slap, smack", "Thump, thud", "Thunk"],
        Some("punch"),
        &[
            l("body", "punch", 0.0, 1.0, 0.45).own().long(0.8).must("punch fist boxing kick"),
            l("thump", "punch heavy impact", -9.0, 0.75, 0.25).lp(300.0),
        ],
    )
    .rank(30),
    fight(
        "stab: a blade going into flesh, a dull hit with a wet edge",
        &[("stab", 1.2), ("stabbing", 1.2), ("impale", 1.2), ("flesh", 0.6), ("meat", 0.6)],
        &["Whack, thwack", "Thump, thud", "Thunk", "Squish"],
        Some("punch"),
        &[
            l("body", "stab flesh punch", 0.0, 1.0, 0.45)
                .own()
                .long(0.8)
                .must("stab flesh meat punch"),
            l("wet", "squish splat", -10.0, 1.0, 0.25).must("squish splat squelch"),
        ],
    )
    .rank(1010),
    fight(
        "slap: an open hand on skin",
        &[("slap", 1.0), ("smack", 0.8), ("spank", 1.0), ("cheek", 0.4), ("face", 0.3)],
        &["Slap, smack", "Whack, thwack", "Hands"],
        Some("punch"),
        &[l("slap", "slap", 0.0, 1.0, 0.4).own().long(0.8).must("slap smack")],
    )
    .rank(1020),
    Recipe {
        name: "landing: a body on the ground: the fall and a low thud",
        words: &[
            ("land", 1.0),
            ("landing", 1.0),
            ("thud", 1.0),
            ("fall", 1.0),
            ("falling", 1.0),
            ("bodyfall", 1.3),
            ("collapse", 1.0),
            ("drop", 0.7),
            ("dropping", 0.7),
            ("dropped", 0.7),
            ("body", 0.5),
            ("slam", 0.6),
            ("thrown", 0.6),
            ("down", 0.8),
            ("tumble", 1.0),
            ("tumbling", 1.0),
            ("roll", 0.8),
            ("dodge", 0.6),
            ("ground", 0.3),
            ("dirt", 0.3),
            ("earth", 0.3),
        ],
        classes: &["Thump, thud", "Thunk"],
        meant: Some("landing"),
        real: Some("bodyfall"),
        layers: &[
            l("fall", "body fall", 0.0, 1.0, 0.6)
                .long(1.7)
                .own()
                .must("bodyfall fall land landing"),
            l("thud", "punch heavy impact", -9.0, 0.75, 0.3).lp(400.0),
        ],
        generic: false,
        rank: 0,
    }
    .rank(70),
    Recipe {
        name: "fall in mud: a wet, heavy landing",
        words: &[
            ("mud", 0.7),
            ("muddy", 0.7),
            ("fall", 1.0),
            ("falling", 1.0),
            ("land", 1.0),
            ("landing", 1.0),
            ("drop", 0.7),
            ("down", 0.8),
            ("body", 0.5),
            ("slam", 0.6),
        ],
        classes: &["Squish", "Splash, splatter", "Thump, thud"],
        meant: None,
        real: Some("bodyfall"),
        layers: &[
            l("wet", "mud squelch splat", 0.0, 1.0, 0.8)
                .long(2.5)
                .must("mud squelch splat squish"),
            l("fall", "body fall thud", -2.0, 0.9, 0.5).long(1.7).must("bodyfall fall thud"),
        ],
        generic: false,
        rank: 0,
    }
    .rank(1030),
    Recipe {
        name: "fall on gravel: a landing and the stones it moves",
        words: &[
            ("gravel", 0.6),
            ("pebbles", 0.6),
            ("fall", 1.0),
            ("falling", 1.0),
            ("land", 1.0),
            ("landing", 1.0),
            ("drop", 0.7),
            ("dropping", 0.7),
            ("down", 0.8),
            ("body", 0.5),
            ("slam", 0.6),
            ("tumble", 1.0),
            ("roll", 0.8),
        ],
        classes: &["Thump, thud", "Crunch"],
        meant: None,
        real: Some("bodyfall"),
        layers: &[
            l("stones", "gravel impact fall", -4.0, 1.0, 0.8).long(2.5).must("gravel pebbles"),
            l("fall", "body fall thud", 0.0, 0.9, 0.5).long(1.7).must("bodyfall fall thud"),
        ],
        generic: false,
        rank: 0,
    }
    .rank(1040),
    fight(
        "stone dropped: a stone, a brick or a rock on hard ground",
        &[
            ("stone", 0.6),
            ("rock", 0.5),
            ("brick", 0.7),
            ("drop", 0.7),
            ("dropping", 0.7),
            ("dropped", 0.7),
            ("fall", 0.9),
            ("falling", 0.9),
        ],
        &["Thump, thud", "Thunk", "Knock", "Crack"],
        None,
        &[
            l("stone", "stone brick rock impact drop", 0.0, 0.9, 0.9)
                .own()
                .long(1.5)
                .must("stone brick rock paver"),
            l("thud", "punch heavy impact", -9.0, 0.75, 0.3).lp(400.0),
        ],
    )
    .rank(1100),
    fight(
        "bone break: a crack of bone",
        &[("bone", 1.3), ("snap", 0.5), ("crack", 0.4)],
        &["Crack", "Breaking"],
        None,
        &[l("crack", "bone break crack", 0.0, 1.0, 0.0)
            .own()
            .must("bone neck knuckle celery crunch")],
    )
    .rank(100),
    generic(
        "bouncing ball: a ball on the floor",
        &[
            ("ball", 0.9),
            ("basketball", 1.2),
            ("bounce", 0.9),
            ("bouncing", 0.9),
            ("dribble", 1.0),
            ("dribbling", 1.0),
        ],
        &["Basketball bounce", "Bouncing"],
        None,
        &[l("bounce", "ball bounce", 0.0, 1.0, 2.6)
            .own()
            .long(4.0)
            .must("ball basketball bounce dribble")],
    )
    .rank(1050),
    generic(
        "bowling: the ball into the pins",
        &[("bowling", 1.5), ("pins", 0.8), ("skittles", 1.0)],
        &["Clatter", "Bang", "Smash, crash", "Breaking"],
        None,
        &[l("pins", "bowling strike", 0.0, 1.0, 1.6).own().long(6.0).must("tenpin")],
    )
    .rank(1060),
    generic(
        "tennis: a ball on a racket",
        &[
            ("tennis", 1.3),
            ("racket", 1.2),
            ("racquet", 1.2),
            ("squash", 0.6),
            ("badminton", 1.3),
            ("ball", 0.9),
        ],
        &["Whack, thwack", "Tap", "Knock"],
        None,
        &[l("hit", "tennis ball hit", 0.0, 1.0, 0.5)
            .own()
            .long(1.0)
            .must("tennis racket squash badminton")],
    )
    .rank(1070),
    generic(
        "golf: a club on a ball",
        &[("golf", 1.4), ("putt", 1.0), ("ball", 0.9)],
        &["Whack, thwack", "Tap", "Knock"],
        None,
        &[l("hit", "golf ball hit swing", 0.0, 1.0, 0.6).own().long(1.0).must("golf")],
    )
    .rank(1080),
    generic(
        "baseball: a bat on a ball",
        &[("baseball", 1.4), ("softball", 1.4), ("bat", 0.5), ("ball", 0.9)],
        &["Whack, thwack", "Crack", "Bang", "Knock"],
        None,
        &[l("hit", "baseball bat hit", 0.0, 1.0, 0.5).own().long(1.0).must("baseball bat")],
    )
    .rank(1090),
    generic(
        "ball games: a ball struck",
        &[
            ("ball", 0.9),
            ("cricket", 0.4),
            ("puck", 1.2),
            ("bat", 0.4),
            ("ping", 0.5),
            ("pong", 1.0),
        ],
        &["Whack, thwack", "Tap", "Knock", "Bang"],
        None,
        HIT,
    )
    .rank(310),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("punch", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("kick", &["Whack, thwack", "Thump, thud"]),
    ("slap", &["Slap, smack", "Whack, thwack"]),
    ("fall", &["Thump, thud", "Thunk"]),
    ("thud", &["Thump, thud", "Thunk"]),
    ("bounce", &["Bouncing", "Basketball bounce"]),
    ("basketball", &["Basketball bounce", "Bouncing", "Thump, thud"]),
    ("dribble", &["Basketball bounce", "Bouncing"]),
    ("dribbling", &["Basketball bounce", "Bouncing"]),
    ("tennis", &["Whack, thwack", "Tap", "Thunk"]),
    ("golf", &["Whack, thwack", "Whoosh, swoosh, swish", "Tap"]),
    ("baseball", &["Whack, thwack", "Crack", "Bang"]),
    ("racket", &["Whack, thwack", "Tap"]),
    ("fist", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("stab", &["Whack, thwack", "Thump, thud", "Thunk"]),
    ("flesh", &["Whack, thwack", "Slap, smack"]),
    ("forearm", &["Whack, thwack", "Thump, thud"]),
    ("thrown", &["Thump, thud", "Thunk"]),
    ("collapse", &["Thump, thud", "Thunk"]),
    ("tumble", &["Thump, thud", "Thunk"]),
    ("jab", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("uppercut", &["Whack, thwack", "Slap, smack", "Thump, thud"]),
    ("knee", &["Whack, thwack", "Thump, thud", "Thunk"]),
    ("elbow", &["Whack, thwack", "Thump, thud", "Thunk"]),
    ("headbutt", &["Thump, thud", "Thunk", "Whack, thwack"]),
    ("smack", &["Slap, smack", "Whack, thwack"]),
    ("bash", &["Bang", "Thump, thud", "Clang"]),
    ("strike", &["Whack, thwack", "Thump, thud"]),
    ("land", &["Thump, thud", "Thunk"]),
    ("landing", &["Thump, thud", "Thunk"]),
    ("bodyfall", &["Thump, thud", "Thunk"]),
    ("bone", &["Crack", "Breaking"]),
    ("snap", &["Crack", "Breaking"]),
    ("bowling", &["Bang", "Clatter", "Thump, thud"]),
];
