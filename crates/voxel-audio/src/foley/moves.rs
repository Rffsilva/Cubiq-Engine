//! Sound family: whoosh, footsteps, run, cloth (and paper: the cloth-and-paper recipe).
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
        classes: &["Walk, footsteps"],
        meant: Some("footstep"),
        real: Some("footstep"),
        layers: &[l("step", "footstep shoe walk", 0.0, 1.0, 0.22).own().long(1.5)],
        generic: false,
        rank: 0,
    }
    .rank(80),
    fight(
        "running step: a quick step",
        &[("run", 1.0), ("running", 1.0), ("sprint", 1.0), ("sprinting", 1.0), ("dash", 0.8)],
        &["Run", "Walk, footsteps"],
        Some("footstep"),
        &[l("step", "shoe run step", 0.0, 1.0, 0.25).own().long(1.5)],
    )
    .rank(90),
    generic(
        "cloth and paper: rustling, tearing, flapping",
        &[
            ("cloth", 1.2),
            ("fabric", 1.2),
            ("cape", 1.0),
            ("flag", 1.0),
            ("flapping", 0.9),
            ("flap", 0.9),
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
            ("crumpling", 1.1),
            ("leaves", 0.9),
            ("page", 1.0),
            ("envelope", 1.0),
            ("zipper", 1.2),
            ("scissors", 1.0),
            ("wings", 0.8),
            ("cards", 0.8),
        ],
        &[
            "Rustle",
            "Tearing",
            "Crumpling, crinkling",
            "Flap",
            "Zipper (clothing)",
            "Rustling leaves",
        ],
        None,
        ONE,
    )
    .rank(240),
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
    ("rustle", &["Rustle", "Crumpling, crinkling"]),
    ("cloth", &["Rustle", "Tearing"]),
    ("flap", &["Flap", "Bird flight, flapping wings"]),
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
