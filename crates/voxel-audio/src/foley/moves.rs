//! Sound family: whoosh, footsteps, run, cloth (and paper: the cloth-and-paper recipe).
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, ONE_HIT, Recipe, fight, generic, l};

/// One recording from its first moment: cloth, paper, wings and zips come up
/// slowly, and starting on the loudest moment would cut their beginning.
const SOFT: &[Layer] = &[l("take", "", 0.0, 1.0, 0.0).own().long(8.0).swell()];

/// This family's recipes.
pub(super) const RECIPES: &[Recipe] = &[
    fight(
        "whoosh: a swing through the air",
        &[
            ("whoosh", 1.2),
            ("swoosh", 1.2),
            ("swish", 1.2),
            ("swing", 1.1),
            ("woosh", 1.2),
            ("swipe", 1.0),
            ("slash", 0.8),
            ("miss", 0.8),
            ("thrust", 0.9),
            ("spin", 0.4),
            ("spinning", 0.4),
            ("flying", 0.6),
            ("past", 0.4),
            ("arrow", 0.5),
        ],
        &["Whoosh, swoosh, swish", "Arrow"],
        Some("whoosh"),
        &[l("air", "swish swoosh whoosh", 0.0, 1.0, 0.0).own().swell()],
    )
    .rank(60),
    Recipe {
        name: "footstep: one step (the surface from your words)",
        words: &[
            ("step", 1.2),
            ("footstep", 2.0),
            ("footsteps", 2.0),
            ("walk", 1.1),
            ("walking", 1.1),
            ("foot", 1.0),
            ("boots", 1.2),
            ("boot", 1.2),
            ("heels", 0.9),
            ("staircase", 0.6),
        ],
        classes: &["Walk, footsteps", "Run"],
        meant: Some("footstep"),
        real: Some("footstep"),
        layers: &[l("step", "footstep shoe walk", 0.0, 1.0, 0.0).own().long(5.0)],
        generic: false,
        rank: 0,
    }
    .rank(80),
    fight(
        "running step: a quick step",
        &[("run", 1.0), ("running", 1.0), ("sprint", 1.0), ("sprinting", 1.0), ("dash", 0.8)],
        &["Run", "Walk, footsteps"],
        Some("footstep"),
        &[l("step", "shoe run step", 0.0, 1.0, 0.0).own().long(5.0)],
    )
    .rank(90),
    generic(
        "cloth and paper: rustling, tearing, crumpling",
        &[
            ("cloth", 1.2),
            ("fabric", 1.2),
            ("rustle", 1.1),
            ("rustling", 1.1),
            ("tear", 1.0),
            ("tearing", 1.0),
            ("rip", 1.0),
            ("cut", 0.8),
            ("cuts", 0.8),
            ("cutting", 0.8),
            ("paper", 1.2),
            ("bag", 0.7),
            ("plastic", 0.7),
            ("crumple", 1.1),
            ("crumpling", 1.1),
            ("page", 1.0),
            ("envelope", 1.0),
        ],
        &["Rustle", "Tearing", "Crumpling, crinkling"],
        None,
        SOFT,
    )
    .rank(240),
    generic(
        "scissors: snipping",
        &[("scissors", 1.6), ("snip", 1.2), ("snipping", 1.2), ("cut", 0.8), ("cutting", 0.8)],
        &["Scissors"],
        None,
        SOFT,
    )
    .rank(4050),
    generic(
        "flapping: capes, flags, wings",
        &[
            ("flap", 1.0),
            ("flapping", 1.0),
            ("flutter", 1.0),
            ("fluttering", 1.0),
            ("cape", 1.0),
            ("flag", 1.0),
            ("banner", 1.0),
            ("wing", 0.8),
        ],
        &["Flap", "Bird flight, flapping wings"],
        None,
        SOFT,
    )
    .rank(4010),
    generic(
        "zipper: zipping up or down",
        &[("zipper", 1.2), ("zip", 1.1), ("unzip", 1.2)],
        &["Zipper (clothing)"],
        None,
        SOFT,
    )
    .rank(4020),
    generic(
        "cards: shuffling, dealing",
        &[("card", 0.9), ("shuffling", 0.8), ("shuffle", 0.8), ("riffle", 0.9)],
        &["Shuffling cards"],
        None,
        SOFT,
    )
    .rank(4030),
    generic(
        "leaves: rustling foliage",
        &[
            ("leaves", 0.9),
            ("leaf", 0.9),
            ("bush", 0.9),
            ("foliage", 1.2),
            ("rustle", 0.7),
            ("rustling", 0.7),
        ],
        &["Rustling leaves", "Rustle"],
        None,
        SOFT,
    )
    .rank(4040),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("step", &["Walk, footsteps"]),
    ("footstep", &["Walk, footsteps"]),
    ("walk", &["Walk, footsteps"]),
    ("run", &["Run", "Walk, footsteps"]),
    ("whoosh", &["Whoosh, swoosh, swish"]),
    ("swing", &["Whoosh, swoosh, swish"]),
    ("rustle", &["Rustle", "Rustling leaves"]),
    ("cloth", &["Tearing", "Rustle"]),
    ("cut", &["Tearing", "Scissors"]),
    ("rip", &["Tearing"]),
    ("fabric", &["Tearing", "Rustle"]),
    ("bush", &["Rustling leaves", "Rustle"]),
    ("flap", &["Flap", "Bird flight, flapping wings"]),
    ("flapping", &["Bird flight, flapping wings", "Flap"]),
    ("zipper", &["Zipper (clothing)"]),
    ("mud", &["Squish", "Splash, splatter"]),
    ("gravel", &["Crunch", "Walk, footsteps"]),
    ("snow", &["Crunch", "Walk, footsteps"]),
    ("crunch", &["Crunch"]),
    ("boot", &["Walk, footsteps"]),
    ("sprint", &["Run", "Walk, footsteps"]),
    ("swish", &["Whoosh, swoosh, swish"]),
    ("swoosh", &["Whoosh, swoosh, swish"]),
    ("swipe", &["Whoosh, swoosh, swish"]),
    ("thrust", &["Whoosh, swoosh, swish"]),
    ("spear", &["Whoosh, swoosh, swish"]),
    ("miss", &["Whoosh, swoosh, swish"]),
    ("war", &["Shout", "Yell", "Bellow"]),
    ("charge", &["Crowd", "Shout", "Cheering"]),
    ("gallop", &["Horse", "Clip-clop"]),
    ("cape", &["Flap", "Rustle"]),
    ("flag", &["Flap", "Wind"]),
];
