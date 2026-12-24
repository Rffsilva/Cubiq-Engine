//! Sound family: blades, metal, sword clash, scrape.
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
        "sword clash: a short steel impact, a slower steel under it and a little body (short, like real clashes)",
        &[
            ("clash", 1.2),
            ("clang", 0.7),
            ("parry", 1.2),
            ("katana", 1.0),
            ("sabre", 1.0),
            ("saber", 1.0),
            ("sword", 0.5),
            ("dagger", 0.5),
            ("blade", 0.4),
            ("steel", 0.4),
            ("block", 0.3),
            ("axe", 0.2),
        ],
        &["Clang", "Chink, clink", "Ding", "Sword"],
        Some("blade_clash"),
        &[
            l("steel", "sword clash blade", 0.0, 1.0, 0.2).hp(300.0).own(),
            l("steel2", "sword clash blade", -9.0, 0.85, 0.14).hp(300.0).at(0.004),
            l("body", "punch heavy impact", -12.0, 0.9, 0.12),
        ],
    )
    .rank(10),
    fight(
        "metal hit: metal struck (an anvil, a pipe, armour, a shield), ringing a little",
        &[
            ("metal", 1.0),
            ("pipe", 1.0),
            ("anvil", 1.3),
            ("hammer", 0.6),
            ("armor", 0.9),
            ("armour", 0.9),
            ("shield", 0.9),
            ("helmet", 1.0),
            ("bucket", 1.0),
            ("pan", 1.0),
            ("pot", 0.9),
            ("iron", 0.9),
            ("mace", 0.6),
            ("clang", 0.8),
            ("clanking", 0.6),
            ("bang", 0.4),
            ("hit", 0.2),
            ("spoon", 0.4),
        ],
        &["Clang", "Ding", "Bang", "Anvil", "Hammer"],
        Some("metal_clang"),
        &[
            l("metal", "metal clang hit", 0.0, 1.0, 0.6).own(),
            l("thud", "metal impact heavy", -10.0, 0.9, 0.2).lp(2000.0),
        ],
    )
    .rank(20),
    generic(
        "scrape: something scraped, dragged or drawn",
        &[
            ("scrape", 1.2),
            ("scraping", 1.2),
            ("drawn", 0.9),
            ("draw", 0.7),
            ("sheath", 1.2),
            ("unsheathe", 1.2),
            ("drag", 1.0),
            ("dragged", 1.0),
            ("grind", 1.0),
            ("grinding", 1.0),
            ("slide", 0.8),
            ("sliding", 0.8),
            ("sanding", 1.3),
            ("sweeping", 1.0),
            ("digging", 1.0),
            ("shovel", 1.0),
            ("squeak", 0.7),
            ("squeaky", 0.7),
            ("creak", 1.2),
            ("creaking", 1.2),
        ],
        &["Scrape", "Squeal", "Grind", "Rub", "Creak", "Squeak"],
        None,
        ONE,
    )
    .rank(250),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("metal", &["Clang", "Ding", "Bang"]),
    ("anvil", &["Clang", "Hammer"]),
    ("hammer", &["Hammer", "Clang", "Knock"]),
    ("sword", &["Clang", "Chink, clink"]),
    ("clash", &["Clang", "Chink, clink"]),
    ("scrape", &["Scrape", "Squeal"]),
    ("blade", &["Clang", "Chink, clink"]),
    ("katana", &["Clang", "Chink, clink", "Ding"]),
    ("dagger", &["Clang", "Chink, clink"]),
    ("parry", &["Clang", "Chink, clink", "Ding"]),
    ("clang", &["Clang", "Ding"]),
    ("shield", &["Clang", "Bang", "Thump, thud"]),
    ("armor", &["Clang", "Clatter", "Jingle, tinkle"]),
    ("armour", &["Clang", "Clatter", "Jingle, tinkle"]),
    ("helmet", &["Clang", "Ding", "Bang"]),
    ("mace", &["Clang", "Bang"]),
    ("pipe", &["Clang", "Ding", "Bang"]),
    ("sheath", &["Scrape", "Clang", "Squeal"]),
    ("mail", &["Jingle, tinkle", "Clatter"]),
    ("clank", &["Clatter", "Clang", "Jingle, tinkle"]),
];
