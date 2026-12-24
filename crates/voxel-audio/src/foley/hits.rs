//! Sound family: punches, kicks, blocks, body falls, landings, bone, ball games.
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, ONE_HIT, Recipe, fight, generic, l};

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
            ("elbow", 0.8),
            ("headbutt", 1.3),
            ("smack", 0.8),
            ("slap", 1.0),
            ("hit", 0.35),
            ("strike", 0.35),
            ("blow", 0.4),
            ("melee", 0.6),
            ("bash", 0.6),
            ("stomach", 0.3),
            ("face", 0.3),
            ("bag", 0.3),
            ("palm", 0.5),
            ("forearm", 0.6),
            ("stab", 0.8),
            ("stabs", 0.8),
            ("flesh", 0.6),
            ("block", 0.5),
        ],
        &["Whack, thwack", "Slap, smack", "Thump, thud", "Thunk"],
        Some("punch"),
        &[
            l("body", "punch heavy impact", 0.0, 0.9, 0.3).own(),
            l("crack", "hits punches hit", -5.0, 1.0, 0.18),
            l("thump", "punch heavy impact", -9.0, 0.75, 0.25).lp(300.0),
        ],
    )
    .rank(30),
    Recipe {
        name: "landing: a body on the ground: the fall, a slap and a low thud",
        words: &[
            ("land", 1.0),
            ("landing", 1.0),
            ("thud", 1.0),
            ("fall", 1.0),
            ("bodyfall", 1.3),
            ("drop", 0.7),
            ("dropping", 0.7),
            ("dropped", 0.7),
            ("body", 0.5),
            ("slam", 0.6),
            ("down", 0.8),
            ("tumble", 1.0),
            ("roll", 0.8),
            ("dodge", 0.6),
            ("ground", 0.3),
            ("dirt", 0.3),
            ("gravel", 0.3),
            ("mud", 0.3),
        ],
        classes: &["Thump, thud", "Thunk"],
        meant: Some("landing"),
        real: Some("bodyfall"),
        layers: &[
            l("foot", "shoe land", 0.0, 1.0, 0.35).own(),
            l("body", "punch heavy impact", -8.0, 0.75, 0.3).lp(900.0),
            l("slap", "wet towel floor", -10.0, 1.0, 0.25).lp(3000.0),
        ],
        generic: false,
        rank: 0,
    }
    .rank(70),
    fight(
        "bone break: a crack of bone",
        &[("bone", 1.3), ("snap", 0.5), ("crack", 0.4)],
        &["Crack", "Breaking", "Snap"],
        None,
        &[l("crack", "bone break snap", 0.0, 1.0, 0.0).own()],
    )
    .rank(100),
    generic(
        "ball games: a ball struck, bounced or rolling into pins",
        &[
            ("ball", 0.9),
            ("basketball", 1.2),
            ("tennis", 1.2),
            ("golf", 1.2),
            ("baseball", 1.2),
            ("bowling", 1.3),
            ("pins", 0.8),
            ("puck", 1.2),
            ("bat", 0.5),
        ],
        &["Bouncing", "Whack, thwack", "Knock", "Bang"],
        None,
        ONE_HIT,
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
    ("bounce", &["Bouncing"]),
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
