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
        "sword clash: a short bright steel clink, a slower steel under it and a little body",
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
            l("steel", "sword clash blade", 0.0, 1.0, 0.28).own(),
            l("steel2", "sword clash blade", -12.0, 0.85, 0.3).hp(300.0).at(0.004),
            l("body", "punch heavy impact", -12.0, 0.9, 0.12),
        ],
    )
    .rank(10),
    generic(
        "metal hit: metal struck (a pipe, armour, a shield), ringing a little",
        &[
            ("metal", 1.0),
            ("pipe", 1.0),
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
            l("metal", "metal hit impact strike", 0.0, 1.0, 0.9).own(),
            l("thud", "metal impact heavy", -8.0, 0.9, 0.3),
        ],
    )
    .rank(20),
    fight(
        "shield bash: a heavy thump of wood and iron, no ring",
        &[("bash", 1.0), ("shield", 0.6), ("ram", 0.8)],
        &["Thump, thud", "Bang", "Whack, thwack"],
        Some("punch"),
        &[
            l("thump", "heavy wood impact thud", 0.0, 0.95, 0.5).own(),
            l("iron", "metal impact heavy", -14.0, 0.9, 0.2).lp(3000.0),
        ],
    )
    .rank(2005),
    generic(
        "anvil: a hammer on an anvil or hot steel on it",
        &[("anvil", 1.4), ("blacksmith", 1.2), ("forge", 0.9), ("hammer", 0.6)],
        &["Clang", "Ding", "Hammer"],
        Some("metal_clang"),
        &[l("take", "anvil hammer steel blacksmith", 0.0, 1.0, 0.9).own()],
    )
    .rank(2007),
    generic(
        "metal dropped: a bucket, pots, pans or tools falling and clattering",
        &[
            ("bucket", 1.0),
            ("pan", 0.9),
            ("pot", 0.9),
            ("tray", 0.9),
            ("lid", 0.7),
            ("wrench", 0.9),
            ("metal", 0.6),
            ("tin", 0.7),
            ("drop", 0.6),
            ("dropped", 0.6),
            ("fall", 0.6),
            ("clatter", 1.0),
            ("clattering", 1.0),
        ],
        &["Clang", "Clatter", "Dishes, pots, and pans", "Bang"],
        Some("metal_clang"),
        &[l("take", "drop dropped fall falling metal clatter", 0.0, 1.0, 1.6).own().long(6.0)],
    )
    .rank(2010),
    generic(
        "armour and chains: metal pieces clanking and jingling as someone moves",
        &[
            ("clanking", 1.1),
            ("clank", 1.1),
            ("armor", 0.8),
            ("armour", 0.8),
            ("chainmail", 1.4),
            ("mail", 0.8),
            ("chain", 1.0),
            ("jingling", 0.7),
            ("knight", 0.7),
        ],
        &["Clatter", "Jingle, tinkle", "Clang"],
        None,
        &[l("take", "armor chain chainmail clank rattle jingle", 0.0, 1.0, 4.0)
            .own()
            .long(8.0)],
    )
    .rank(2020),
    generic(
        "sword drawn: a blade sliding out of its sheath",
        &[
            ("drawn", 0.9),
            ("draw", 0.7),
            ("drawing", 0.7),
            ("sheath", 1.2),
            ("sheathe", 1.2),
            ("scabbard", 1.2),
            ("unsheathe", 1.4),
            ("unsheathed", 1.4),
            ("sharpen", 1.2),
            ("sword", 0.4),
            ("blade", 0.3),
            ("katana", 0.4),
            ("dagger", 0.3),
        ],
        &["Scrape", "Squeal", "Clang", "Zing"],
        None,
        &[l("take", "sword draw drawn sheath unsheath scabbard", 0.0, 1.0, 2.0)
            .own()
            .long(5.0)
            .swell()],
    )
    .rank(2030),
    generic(
        "hammering: a hammer driving a nail, tool on wood",
        &[("hammer", 0.7), ("nail", 1.0), ("mallet", 1.1), ("carpenter", 0.8)],
        &["Hammer", "Tools", "Knock", "Wood"],
        None,
        &[l("take", "hammer hammering nail wood", 0.0, 1.0, 1.5).own().long(6.0)],
    )
    .rank(2040),
    generic(
        "rubbing: sanding, filing or scrubbing, stroke after stroke",
        &[
            ("sanding", 1.4),
            ("sandpaper", 1.4),
            ("filing", 1.2),
            ("rasp", 1.1),
            ("rubbing", 1.2),
            ("rub", 1.2),
            ("scrubbing", 1.2),
            ("scrub", 1.2),
        ],
        &["Rub", "Sanding", "Scrape", "Filing (rasp)"],
        None,
        &[l("take", "sanding sandpaper rubbing scrubbing file", 0.0, 1.0, 1.4)
            .own()
            .long(10.0)
            .swell()],
    )
    .rank(2050),
    generic(
        "sweeping: a broom or a brush over a floor",
        &[("sweeping", 1.2), ("sweep", 1.0), ("broom", 1.2)],
        &["Rub", "Scrape"],
        None,
        &[l("take", "sweep sweeping broom floor", 0.0, 1.0, 1.4).own().long(10.0).swell()],
    )
    .rank(2055),
    generic(
        "digging: a shovel cutting into earth or gravel",
        &[("digging", 1.2), ("dig", 1.2), ("shovel", 1.2), ("shoveling", 1.2), ("spade", 1.1)],
        &["Scrape", "Crunch", "Rub"],
        None,
        &[l("take", "dig digging shovel shoveling spade dirt", 0.0, 1.0, 1.4)
            .own()
            .long(8.0)
            .swell()],
    )
    .rank(2060),
    generic(
        "squeak: rubber, plastic or a dry joint squeaking",
        &[("squeak", 0.8), ("squeaky", 0.8), ("squeal", 0.9), ("rubber", 0.5)],
        &["Squeak", "Squeal"],
        None,
        &[l("take", "squeak rubber balloon shoe plastic", 0.0, 1.0, 0.0).own().long(8.0)],
    )
    .rank(2070),
    generic(
        "dragging: furniture or something heavy pulled over a floor",
        &[("drag", 1.1), ("dragged", 1.1), ("dragging", 1.1), ("slide", 0.8), ("sliding", 0.8)],
        &["Scrape", "Squeak", "Rub"],
        None,
        &[l("take", "drag dragging slide sliding scrape", 0.0, 1.0, 1.4)
            .own()
            .long(8.0)
            .swell()],
    )
    .rank(2080),
    generic(
        "scrape: metal or stone scraped",
        &[
            ("scrape", 1.2),
            ("scraping", 1.2),
            ("grind", 1.0),
            ("grinding", 1.0),
            ("scratch", 0.7),
            ("creak", 1.2),
            ("creaking", 1.2),
        ],
        &["Scrape", "Squeal", "Grind", "Rub", "Creak", "Squeak"],
        None,
        &[l("take", "scrape scraping scratch grind", 0.0, 1.0, 1.4).own().long(8.0).swell()],
    )
    .rank(250),
];

/// This family's everyday words and the AudioSet classes (what a listening
/// model like YAMNet names) a recording of them is heard as.
pub(super) const WORD_CLASSES: &[(&str, &[&str])] = &[
    // What happens names the sound, not the thing it happens to: "sword",
    // "blade", "dagger" and "metal" are left out, so "dagger scraping on a
    // sword" is a scrape and "sword drawn" is not a clash.
    ("anvil", &["Clang", "Ding", "Hammer"]),
    ("hammer", &["Hammer", "Clang", "Knock"]),
    ("clash", &["Chink, clink", "Clang", "Ding"]),
    ("parry", &["Chink, clink", "Clang", "Ding"]),
    ("katana", &["Chink, clink", "Clang", "Ding"]),
    ("clang", &["Clang", "Ding"]),
    ("scrape", &["Scrape", "Squeal"]),
    ("shield", &["Thump, thud", "Bang", "Clang"]),
    ("armor", &["Clang", "Clatter", "Jingle, tinkle"]),
    ("armour", &["Clang", "Clatter", "Jingle, tinkle"]),
    ("helmet", &["Clang", "Ding", "Bang"]),
    ("mace", &["Clang", "Bang"]),
    ("pipe", &["Clang", "Ding", "Bang"]),
    ("bucket", &["Clang", "Clatter", "Bang"]),
    ("nail", &["Hammer", "Tools", "Knock"]),
    ("sheath", &["Scrape", "Squeal", "Clang"]),
    ("sharpen", &["Scrape", "Filing (rasp)", "Squeal"]),
    ("sanding", &["Rub", "Scrape", "Sanding"]),
    ("rubbing", &["Rub", "Scrape"]),
    ("sweeping", &["Rub", "Scrape"]),
    ("digging", &["Scrape", "Crunch"]),
    ("dragged", &["Scrape", "Rub", "Squeak"]),
    ("squeal", &["Squeal", "Squeak"]),
    ("mail", &["Jingle, tinkle", "Clatter"]),
    ("clank", &["Clatter", "Clang", "Jingle, tinkle"]),
];
