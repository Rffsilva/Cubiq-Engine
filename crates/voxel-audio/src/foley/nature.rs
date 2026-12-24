//! Sound family: water, weather, wind, nature (rocks, rumbles).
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
        "water: water splashing, pouring, dripping or flowing",
        &[
            ("water", 1.2),
            ("splash", 1.1),
            ("splashing", 1.1),
            ("pour", 1.0),
            ("pouring", 1.0),
            ("drip", 1.0),
            ("dripping", 1.0),
            ("drop", 0.3),
            ("wave", 1.0),
            ("waves", 1.0),
            ("sea", 0.9),
            ("stream", 1.0),
            ("river", 1.0),
            ("waterfall", 1.2),
            ("bubble", 1.0),
            ("bubbles", 1.0),
            ("boiling", 1.0),
            ("pond", 0.8),
            ("puddle", 0.8),
            ("splatter", 0.9),
            ("blood", 0.5),
            ("liquid", 0.8),
            ("flush", 0.8),
            ("tap", 0.4),
            ("shower", 0.9),
            ("gargling", 0.7),
        ],
        &[
            "Water",
            "Splash, splatter",
            "Pour",
            "Drip",
            "Stream",
            "Waves, surf",
            "Bubble",
            "Liquid",
            "Trickle, dribble",
        ],
        None,
        ONE,
    )
    .rank(170),
    generic(
        "weather: rain, thunder or wind",
        &[
            ("rain", 1.2),
            ("drizzle", 1.2),
            ("thunder", 1.2),
            ("thunderstorm", 1.3),
            ("storm", 1.0),
            ("wind", 1.1),
            ("gust", 1.0),
            ("breeze", 1.0),
            ("hail", 1.0),
            ("lightning", 0.9),
        ],
        &[
            "Rain",
            "Rain on surface",
            "Raindrop",
            "Thunder",
            "Thunderstorm",
            "Wind",
            "Wind noise (microphone)",
        ],
        None,
        ONE_BED,
    )
    .rank(180),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("water", &["Water", "Splash, splatter", "Stream", "Pour", "Drip"]),
    ("splash", &["Splash, splatter", "Water", "Plop"]),
    ("pour", &["Pour", "Water", "Fill (with liquid)"]),
    ("drip", &["Drip", "Water", "Raindrop"]),
    ("rain", &["Rain", "Rain on surface", "Raindrop"]),
    ("thunder", &["Thunder", "Thunderstorm"]),
    ("thunderstorm", &["Thunderstorm", "Thunder", "Rain"]),
    ("wind", &["Wind", "Wind noise (microphone)", "Howl"]),
    ("wave", &["Waves, surf", "Ocean"]),
    ("stream", &["Stream", "Water", "Trickle, dribble"]),
    ("bubble", &["Gurgling"]),
    ("boil", &["Boiling", "Gurgling"]),
    ("rock", &["Breaking", "Crushing", "Rumble"]),
    ("rubble", &["Breaking", "Crushing", "Rumble"]),
    ("drizzle", &["Rain", "Raindrop", "Rain on surface"]),
    ("gust", &["Wind", "Wind noise (microphone)"]),
    ("breeze", &["Wind", "Rustling leaves"]),
    ("leaves", &["Rustling leaves", "Rustle"]),
    ("leaf", &["Rustling leaves", "Rustle"]),
    ("sea", &["Waves, surf", "Ocean"]),
    ("ocean", &["Ocean", "Waves, surf"]),
    ("surf", &["Waves, surf", "Ocean"]),
    ("river", &["Stream", "Water"]),
    ("brook", &["Stream", "Trickle, dribble"]),
    ("waterfall", &["Waterfall", "Stream", "Water"]),
    ("pond", &["Plop", "Splash, splatter", "Water"]),
    ("plop", &["Plop", "Splash, splatter"]),
    ("stone", &["Thump, thud", "Knock", "Crack"]),
    ("rumble", &["Rumble"]),
    ("earthquake", &["Rumble"]),
    ("avalanche", &["Rumble"]),
    ("landslide", &["Rumble"]),
];
