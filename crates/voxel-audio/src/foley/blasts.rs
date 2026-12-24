//! Sound family: explosions, fire, electricity, magic, guns, bows.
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
        "explosion: a low boom, a crunch on top and a rumbling tail",
        &[
            ("explosion", 1.2),
            ("explode", 1.2),
            ("boom", 1.0),
            ("blast", 1.0),
            ("bomb", 1.0),
            ("grenade", 1.0),
            ("detonate", 1.0),
            ("shockwave", 1.0),
            ("eruption", 0.8),
            ("volcano", 0.8),
            ("firework", 0.8),
            ("fireworks", 0.8),
            ("firecracker", 0.8),
        ],
        &["Explosion", "Boom", "Burst, pop"],
        Some("explosion"),
        &[
            l("low", "low frequency explosion", 0.0, 0.85, 0.0),
            l("crunch", "explosion crunch", -3.0, 0.85, 0.0).own(),
            l("tail", "earth spell impact", -8.0, 1.0, 2.0).long(4.0),
        ],
    )
    .rank(40),
    generic(
        "gun: a shot",
        &[
            ("gun", 1.2),
            ("gunshot", 1.3),
            ("pistol", 1.2),
            ("rifle", 1.2),
            ("shot", 0.6),
            ("shoot", 0.8),
            ("cannon", 1.0),
            ("bullet", 0.9),
            ("machine", 0.2),
        ],
        &["Gunshot, gunfire", "Machine gun", "Cap gun", "Artillery fire", "Explosion"],
        Some("explosion"),
        ONE_HIT,
    )
    .rank(50),
    fight(
        "zap: an electric zap with sparks",
        &[
            ("zap", 1.2),
            ("electric", 1.1),
            ("electricity", 1.1),
            ("spark", 1.0),
            ("sparks", 1.0),
            ("lightning", 0.5),
            ("shock", 0.8),
            ("static", 0.6),
        ],
        &["Zap", "Buzz", "Crackle", "Static", "Electricity"],
        Some("electricity"),
        &[
            l("zap", "electro zap electric", 0.0, 1.0, 0.0).own(),
            l("sparks", "electric sparks", -8.0, 1.0, 0.5).hp(1500.0),
        ],
    )
    .rank(130),
    fight(
        "fire: a burst of flame",
        &[
            ("fire", 1.0),
            ("flame", 1.0),
            ("flames", 1.0),
            ("burn", 1.0),
            ("burning", 1.0),
            ("fireball", 1.2),
            ("torch", 1.0),
            ("campfire", 1.2),
            ("crackling", 0.6),
        ],
        &["Fire", "Crackle"],
        Some("fire"),
        &[l("fire", "fire flame burn", 0.0, 1.0, 1.5).own().long(12.0).swell()],
    )
    .rank(140),
    generic(
        "magic: a spell, a magic sound",
        &[
            ("magic", 1.2),
            ("spell", 1.2),
            ("cast", 0.6),
            ("arcane", 1.1),
            ("heal", 1.0),
            ("teleport", 1.0),
            ("portal", 1.0),
            ("ice", 0.4),
        ],
        &["Sound effect", "Whoosh, swoosh, swish"],
        None,
        ONE,
    )
    .rank(340),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    ("arrow", &["Arrow", "Whoosh, swoosh, swish"]),
    ("explosion", &["Explosion", "Boom", "Burst, pop"]),
    ("boom", &["Boom", "Explosion"]),
    ("gun", &["Gunshot, gunfire", "Machine gun", "Cap gun"]),
    ("gunshot", &["Gunshot, gunfire", "Cap gun"]),
    ("pistol", &["Gunshot, gunfire", "Cap gun"]),
    ("cannon", &["Artillery fire", "Explosion", "Boom"]),
    ("firework", &["Fireworks", "Firecracker", "Burst, pop"]),
    ("fire", &["Fire", "Crackle"]),
    ("crackle", &["Crackle", "Fire"]),
    ("zap", &["Buzz", "Crackle", "Static"]),
    ("electric", &["Buzz", "Crackle", "Static"]),
    ("magic", &["Sound effect", "Whoosh, swoosh, swish"]),
    ("bow", &["Arrow", "Whoosh, swoosh, swish"]),
    ("flame", &["Fire", "Crackle"]),
    ("torch", &["Fire", "Crackle"]),
    ("campfire", &["Fire", "Crackle"]),
    ("burn", &["Fire", "Crackle"]),
    ("fireball", &["Fire", "Whoosh, swoosh, swish", "Explosion"]),
    ("lightning", &["Thunder", "Thunderstorm", "Explosion"]),
    ("spark", &["Crackle", "Buzz"]),
    ("blast", &["Explosion", "Boom"]),
    ("grenade", &["Explosion", "Boom"]),
    ("bomb", &["Explosion", "Boom"]),
    ("shockwave", &["Boom", "Explosion", "Thump, thud"]),
    ("rifle", &["Gunshot, gunfire", "Cap gun"]),
    ("firecracker", &["Firecracker", "Burst, pop", "Fireworks"]),
    ("spell", &["Sound effect", "Whoosh, swoosh, swish"]),
];
