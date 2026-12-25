//! Sound family: water, weather, wind, nature (rocks, rumbles).
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, Recipe, fight, generic, l};

/// A place's own sound (rain, wind, a stream, the sea): 10 s of it, as a game
/// plays it for a while and a short piece repeats audibly.
const PLACE: &[Layer] = &[l("take", "", 0.0, 1.0, 10.0).own().long(30.0).swell()];
/// One clap and its roll, from the strike.
const CLAP: &[Layer] = &[l("take", "", 0.0, 1.0, 6.0).own().long(30.0)];
/// Something poured: 6 s from the start.
const POUR: &[Layer] = &[l("take", "", 0.0, 1.0, 6.0).own().long(30.0).swell()];
/// A flush runs its course in about 8 s.
const FLUSH: &[Layer] = &[l("take", "", 0.0, 1.0, 8.0).own().long(30.0).swell()];
/// One splash: up to 3 s, from where it starts.
const SPLASH: &[Layer] = &[l("take", "", 0.0, 1.0, 3.0).own().long(12.0)];
/// A long low rumble: the highs rolled off, so stones and hiss sit far away.
const RUMBLE: &[Layer] = &[l("take", "rumble", 0.0, 1.0, 8.0).own().long(30.0).lp(2500.0).swell()];

/// This family's recipes.
pub(super) const RECIPES: &[Recipe] = &[
    // Water of no particular kind: every more particular recipe below names
    // what the water does, and outweighs this one.
    generic(
        "water: water splashing or moving",
        &[("water", 1.2), ("liquid", 0.8), ("puddle", 0.8), ("gargling", 0.7)],
        &["Water", "Liquid", "Splash, splatter", "Slosh"],
        None,
        ONE,
    )
    .rank(170),
    generic(
        "rain: rain falling, on a roof, a window or the ground",
        &[
            ("rain", 1.3),
            ("raining", 1.3),
            ("drizzle", 1.3),
            ("downpour", 1.3),
            ("raindrop", 1.1),
            ("raindrops", 1.1),
            ("hail", 1.1),
        ],
        &["Rain", "Rain on surface", "Raindrop"],
        None,
        PLACE,
    )
    .rank(180),
    generic(
        "thunder: thunder and lightning, near or far",
        &[
            ("thunderstorm", 1.4),
            ("thunder", 1.3),
            ("thunderclap", 1.3),
            ("lightning", 1.1),
            ("storm", 1.0),
        ],
        &["Thunder", "Thunderstorm"],
        None,
        CLAP,
    )
    .rank(7010),
    generic(
        "wind: wind blowing or howling",
        &[("wind", 1.1), ("windy", 1.1), ("gust", 1.0), ("breeze", 1.0), ("blizzard", 1.0)],
        &["Wind", "Wind noise (microphone)"],
        None,
        PLACE,
    )
    .rank(7020),
    generic(
        "waves: the sea, waves on a shore or rocks",
        &[
            ("waves", 1.3),
            ("wave", 1.3),
            ("surf", 1.3),
            ("ocean", 1.2),
            ("sea", 1.2),
            ("seashore", 1.2),
            ("shore", 0.8),
            ("beach", 0.8),
        ],
        &["Waves, surf", "Ocean"],
        None,
        PLACE,
    )
    .rank(7030),
    generic(
        "waterfall: a waterfall",
        &[("waterfall", 1.4), ("cascade", 1.0)],
        &["Waterfall"],
        None,
        PLACE,
    )
    .rank(7035),
    generic(
        "flow: water that keeps running (a stream, a river, a tap)",
        &[
            ("stream", 1.3),
            ("river", 1.3),
            ("brook", 1.3),
            ("creek", 1.3),
            ("faucet", 1.3),
            ("fountain", 1.3),
            ("shower", 1.1),
            ("tap", 0.7),
            ("water", 0.6),
            ("flowing", 0.7),
            ("sink", 0.7),
        ],
        &["Stream", "Water tap, faucet", "Water", "Trickle, dribble"],
        None,
        PLACE,
    )
    .rank(7040),
    // Drops need a few seconds to be heard as drops.
    generic(
        "drip: water dripping, drop by drop",
        &[
            ("drip", 1.3),
            ("dripping", 1.3),
            ("droplet", 1.3),
            ("droplets", 1.3),
            ("leaky", 1.3),
            ("drop", 0.7),
            ("drops", 0.7),
            ("water", 0.6),
        ],
        &["Drip", "Raindrop", "Plop"],
        None,
        PLACE,
    )
    .rank(7050),
    generic(
        "pour: something poured or filling up",
        &[("pour", 1.3), ("pouring", 1.3), ("poured", 1.3), ("filling", 0.9), ("water", 0.6)],
        &["Pour", "Fill (with liquid)", "Trickle, dribble"],
        None,
        POUR,
    )
    .rank(7060),
    // One splash, not a bed of them.
    generic(
        "splash: something falling into water, or a wet splatter",
        &[
            ("splash", 1.3),
            ("splashing", 1.3),
            ("splatter", 1.3),
            ("plop", 1.3),
            ("pond", 1.0),
            ("blood", 0.5),
        ],
        &["Splash, splatter", "Plop", "Slosh"],
        None,
        SPLASH,
    )
    .rank(7070),
    generic(
        "boil: water boiling or bubbling",
        &[
            ("boiling", 1.3),
            ("boil", 1.3),
            ("bubbling", 1.3),
            ("bubble", 1.3),
            ("bubbles", 1.3),
            ("simmering", 1.3),
            ("gurgling", 1.3),
        ],
        &["Boiling", "Gurgling"],
        None,
        PLACE,
    )
    .rank(7080),
    generic(
        "flush: a toilet flushing",
        &[("flush", 1.3), ("flushing", 1.3), ("toilet", 1.3)],
        &["Toilet flush"],
        None,
        FLUSH,
    )
    .rank(7090),
    // The ground moving: deep and long, not the crack of something breaking
    // (household's recipe). "rumble" alone stays light, so "thunder rumble"
    // is thunder.
    generic(
        "rumble: the ground rumbling (an avalanche, an earthquake, a landslide)",
        &[
            ("avalanche", 1.8),
            ("earthquake", 1.8),
            ("landslide", 1.8),
            ("rockslide", 1.8),
            ("rockfall", 1.8),
            ("tremor", 1.8),
            ("rumble", 0.9),
        ],
        &["Rumble"],
        None,
        RUMBLE,
    )
    .rank(7100),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("water", &["Water", "Splash, splatter", "Stream", "Pour", "Drip"]),
    ("splash", &["Splash, splatter", "Water", "Plop"]),
    ("pour", &["Pour", "Fill (with liquid)"]),
    ("drip", &["Drip", "Raindrop"]),
    ("dripping", &["Drip", "Raindrop"]),
    ("droplet", &["Drip", "Raindrop"]),
    ("rain", &["Rain", "Rain on surface", "Raindrop"]),
    ("thunder", &["Thunder", "Thunderstorm"]),
    ("thunderstorm", &["Thunderstorm", "Thunder", "Rain"]),
    ("wind", &["Wind", "Wind noise (microphone)", "Howl"]),
    ("wave", &["Waves, surf", "Ocean"]),
    ("stream", &["Stream", "Water", "Trickle, dribble"]),
    ("bubble", &["Gurgling"]),
    ("boil", &["Boiling", "Gurgling"]),
    ("rock", &["Crushing", "Rumble"]),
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
    ("waterfall", &["Waterfall"]),
    ("pond", &["Splash, splatter", "Plop", "Water"]),
    ("plop", &["Plop", "Splash, splatter"]),
    ("stone", &["Thump, thud", "Knock", "Crack"]),
    ("rumble", &["Rumble"]),
    ("earthquake", &["Rumble"]),
    ("avalanche", &["Rumble"]),
    ("landslide", &["Rumble"]),
    ("rockslide", &["Rumble"]),
    ("rockfall", &["Rumble"]),
    ("tremor", &["Rumble"]),
    ("hail", &["Rain on surface", "Rain"]),
    ("downpour", &["Rain", "Rain on surface"]),
    ("fountain", &["Stream", "Water"]),
    ("creek", &["Stream", "Trickle, dribble"]),
    ("shore", &["Waves, surf", "Ocean"]),
    ("beach", &["Waves, surf", "Ocean"]),
    ("cereal", &["Rattle", "Crunch"]),
];
