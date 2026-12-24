//! Sound family: explosions, fire, electricity, magic, guns, bows.
//!
//! This family's recipes and its part of the word -> AudioSet class table.
//! Both are registered in [`super::FAMILIES`]; the shared core (recipe
//! choice, scoring, version judging) is in `mod.rs`. A new recipe needs a
//! `.rank(N)`: when two recipes' words weigh the same, the lower rank wins.

#[allow(unused_imports)]
use super::{Layer, ONE, ONE_BED, Recipe, fight, generic, l};

/// This family's recipes.
pub(super) const RECIPES: &[Recipe] = &[
    // One real recording of a blast already holds its crack, its boom and
    // its tail: layers put on top only pull it away from a real one.
    generic(
        "explosion: one real blast, whole",
        &[
            ("explosion", 1.2),
            ("explode", 1.2),
            ("boom", 1.0),
            ("blast", 1.0),
            ("bomb", 1.0),
            ("grenade", 1.0),
            ("detonate", 1.0),
            ("detonation", 1.0),
            ("dynamite", 1.0),
            ("shockwave", 1.0),
        ],
        &["Explosion", "Boom", "Burst, pop"],
        Some("explosion"),
        &[l("blast", "explosion", 0.0, 1.0, 4.0).own().long(5.0)],
    )
    .rank(40),
    generic(
        "far explosion: a blast heard from a distance",
        &[
            ("explosion", 1.2),
            ("explode", 1.2),
            ("boom", 1.0),
            ("blast", 1.0),
            ("bomb", 1.0),
            ("bombing", 1.0),
            ("far", 0.3),
            ("distant", 0.3),
            ("distance", 0.3),
        ],
        &["Explosion", "Boom", "Thunder", "Rumble"],
        Some("explosion"),
        &[l("blast", "distant explosion", 0.0, 1.0, 4.0).own().long(5.0)],
    )
    .rank(3010),
    generic(
        "fireworks: a burst in the sky and its crackle",
        &[("firework", 1.2), ("fireworks", 1.2), ("firecracker", 1.2), ("rocket", 0.4)],
        &["Fireworks", "Firecracker", "Burst, pop"],
        Some("explosion"),
        &[l("burst", "fireworks", 0.0, 1.0, 4.0).own().long(12.0)],
    )
    .rank(3020),
    generic(
        "volcano: rock and gas breaking out, a long rumble",
        &[
            ("volcano", 1.2),
            ("volcanic", 1.2),
            ("eruption", 1.2),
            ("erupt", 1.2),
            ("lava", 1.0),
            ("magma", 1.0),
        ],
        &["Eruption", "Rumble", "Boom"],
        Some("explosion"),
        &[l("eruption", "volcano eruption rumble", 0.0, 1.0, 4.0).own().long(30.0).swell()],
    )
    .rank(3030),
    // A single shot is short; bursts of fire (their own recipe) are not.
    generic(
        "gun: a shot",
        &[
            ("gun", 1.2),
            ("gunshot", 1.3),
            ("gunfire", 1.3),
            ("pistol", 1.2),
            ("handgun", 1.2),
            ("revolver", 1.2),
            ("rifle", 1.2),
            ("shotgun", 1.2),
            ("shot", 0.6),
            ("shoot", 0.8),
            ("bullet", 0.9),
        ],
        &["Gunshot, gunfire", "Cap gun", "Explosion"],
        Some("explosion"),
        &[l("shot", "gunshot", 0.0, 1.0, 2.5).own().long(2.6)],
    )
    .rank(50),
    generic(
        "cannon: one big gun",
        &[
            ("cannon", 1.3),
            ("artillery", 1.3),
            ("howitzer", 1.3),
            ("mortar", 1.0),
            ("tank", 0.4),
            ("shot", 0.3),
        ],
        &["Artillery fire", "Explosion", "Boom", "Gunshot, gunfire"],
        Some("explosion"),
        &[l("shot", "cannon", 0.0, 1.0, 4.0).own().long(5.0)],
    )
    .rank(3040),
    generic(
        "machine gun: a burst of shots",
        &[
            ("gun", 1.2),
            ("gunfire", 1.2),
            ("rifle", 1.2),
            ("machine", 0.4),
            ("machinegun", 1.4),
            ("minigun", 1.4),
            ("automatic", 0.4),
            ("burst", 0.3),
        ],
        &["Machine gun", "Gunshot, gunfire", "Fusillade"],
        None,
        &[l("burst", "machine gun", 0.0, 1.0, 3.0).own().long(12.0)],
    )
    .rank(3050),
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
        ],
        &["Zap", "Buzz", "Crackle", "Static", "Electricity"],
        Some("electricity"),
        &[
            l("zap", "electro zap electric", 0.0, 1.0, 0.0).own(),
            l("sparks", "electric sparks", -8.0, 1.0, 0.5).hp(1500.0),
        ],
    )
    .rank(130),
    generic(
        "electric shaver: a small motor buzzing",
        &[
            ("shaver", 1.4),
            ("razor", 1.4),
            ("clipper", 1.0),
            ("trimmer", 1.0),
            ("electric", 0.4),
        ],
        &["Electric shaver, electric razor"],
        None,
        ONE_BED,
    )
    .rank(3060),
    generic(
        "static: the hiss and crackle of an untuned radio",
        &[("static", 1.0), ("interference", 1.0), ("television", 0.3), ("tv", 0.3)],
        &["Static", "White noise", "Radio"],
        None,
        ONE_BED,
    )
    .rank(3070),
    fight(
        "fire: a burst of flame",
        &[
            ("fire", 0.9),
            ("launch", 0.3),
            ("flame", 1.0),
            ("flames", 1.0),
            ("fireball", 1.2),
            ("flamethrower", 1.2),
            ("ignite", 1.0),
            ("burst", 0.3),
            ("whoosh", 0.3),
        ],
        &["Whoosh, swoosh, swish", "Fire"],
        Some("fire"),
        &[l("fire", "flame whoosh ignite", 0.0, 1.0, 1.5).own().long(8.0).swell()],
    )
    .rank(140),
    generic(
        "burning fire: flames and crackling that go on",
        &[
            ("fire", 1.0),
            ("flame", 0.9),
            ("flames", 0.9),
            ("burn", 1.0),
            ("burning", 1.0),
            ("torch", 1.0),
            ("campfire", 1.3),
            ("bonfire", 1.3),
            ("fireplace", 1.3),
            ("crackling", 0.6),
            ("crackle", 0.6),
        ],
        &["Fire", "Crackle"],
        Some("fire"),
        ONE_BED,
    )
    .rank(3080),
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
    ("flame", &["Fire", "Whoosh, swoosh, swish", "Crackle"]),
    ("torch", &["Fire", "Crackle"]),
    ("campfire", &["Fire", "Crackle"]),
    ("burn", &["Fire", "Crackle"]),
    ("fireball", &["Whoosh, swoosh, swish", "Fire"]),
    ("lightning", &["Thunder", "Thunderstorm", "Explosion"]),
    ("spark", &["Buzz", "Crackle"]),
    ("blast", &["Explosion", "Boom"]),
    ("grenade", &["Explosion", "Boom"]),
    ("bomb", &["Explosion", "Boom"]),
    ("explode", &["Explosion", "Boom", "Burst, pop"]),
    ("detonate", &["Explosion", "Boom"]),
    ("detonation", &["Explosion", "Boom"]),
    ("volcano", &["Eruption", "Rumble"]),
    ("lava", &["Eruption", "Rumble"]),
    ("static", &["Static", "Radio"]),
    ("interference", &["Static", "Radio"]),
    ("shaver", &["Electric shaver, electric razor"]),
    ("razor", &["Electric shaver, electric razor"]),
    ("machinegun", &["Machine gun", "Gunshot, gunfire", "Fusillade"]),
    ("artillery", &["Artillery fire", "Explosion", "Boom"]),
    ("bonfire", &["Fire", "Crackle"]),
    ("fireplace", &["Fire", "Crackle"]),
    ("shockwave", &["Boom", "Explosion", "Thump, thud"]),
    ("rifle", &["Gunshot, gunfire", "Cap gun"]),
    ("firecracker", &["Firecracker", "Burst, pop", "Fireworks"]),
    ("spell", &["Sound effect", "Whoosh, swoosh, swish"]),
];
