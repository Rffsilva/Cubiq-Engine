//! Particle effects for the library. Steady ones (fire, smoke, rain) run
//! for their duration; a script starts them again to keep them going.

use voxel_fx::Effect;

/// Name, description, tags.
pub const LIST: &[(&str, &str, &[&str])] = &[
    (
        "fire",
        "Campfire flames licking upwards for 10 s; put it on the campfire prop.",
        &["fire", "light", "camp"],
    ),
    (
        "torch_flame",
        "A small flickering flame for torches and candles, 10 s.",
        &["fire", "light", "dungeon"],
    ),
    (
        "chimney_smoke",
        "Slow grey smoke drifting up from a chimney, 20 s.",
        &["smoke", "house", "village"],
    ),
    ("embers", "Glowing embers floating up from a fire, 10 s.", &["fire", "camp"]),
    ("explosion", "A burst of fire, sparks and smoke.", &["fire", "combat"]),
    ("magic_sparkle", "Violet sparkles swirling outwards: spells, portals.", &["magic"]),
    ("heal_aura", "Green lights rising around a character for 2 s.", &["magic", "heal"]),
    ("level_up", "A golden burst shooting upwards.", &["reward", "ui"]),
    ("poof", "A white puff: something appears or vanishes.", &["magic", "spawn"]),
    ("coin_sparkle", "A few gold glints: a pickup was collected.", &["pickup", "reward"]),
    (
        "fireflies",
        "Glowing fireflies drifting slowly over 20 s.",
        &["nature", "night", "light"],
    ),
    (
        "falling_leaves",
        "Leaves drifting down from a tree, 20 s.",
        &["nature", "forest", "autumn"],
    ),
    ("rain", "Rain falling over a 12 m wide area, 15 s.", &["weather"]),
    (
        "snow",
        "Snowflakes drifting down over a 12 m wide area, 20 s.",
        &["weather", "winter"],
    ),
    ("hit", "A quick white flash of chips: a blow lands.", &["combat"]),
];

pub fn make(name: &str) -> Option<Effect> {
    let text = match name {
        "fire" => {
            r#"
description = "campfire flames licking upwards"
burst = 6
rate = 30
duration = 10.0
life = [0.35, 0.8]
speed = [0.6, 1.6]
spread = 18
radius = 0.25
gravity = 2.5
drag = 1.5
size = [0.13, 0.03]
materials = ["lib_flame", "lib_flame", "lib_ember", "lib_ember"]
"#
        }
        "torch_flame" => {
            r#"
description = "a small flickering flame"
burst = 3
rate = 24
duration = 10.0
life = [0.2, 0.45]
speed = [0.2, 0.6]
spread = 12
radius = 0.04
gravity = 1.5
drag = 2.0
size = [0.06, 0.015]
materials = ["lib_spark", "lib_flame", "lib_ember"]
"#
        }
        "chimney_smoke" => {
            r#"
description = "slow grey smoke drifting up"
burst = 2
rate = 7
duration = 20.0
life = [3.0, 5.0]
speed = [0.3, 0.7]
spread = 12
radius = 0.15
gravity = 0.6
drag = 0.6
size = [0.2, 0.7]
materials = ["lib_smoke", "lib_white"]
"#
        }
        "embers" => {
            r#"
description = "glowing embers floating up"
rate = 8
duration = 10.0
life = [1.0, 2.2]
speed = [0.4, 1.4]
spread = 30
radius = 0.3
gravity = 0.8
drag = 0.8
size = [0.03, 0.01]
materials = ["lib_flame", "lib_ember"]
"#
        }
        "explosion" => {
            r#"
description = "a burst of fire, sparks and smoke"
burst = 160
rate = 40
duration = 0.6
life = [0.4, 1.8]
speed = [3.0, 9.0]
spread = 180
radius = 0.3
gravity = -2.0
drag = 2.2
size = [0.35, 0.08]
materials = ["lib_spark", "lib_flame", "lib_ember", "lib_smoke"]
"#
        }
        "magic_sparkle" => {
            r#"
description = "violet sparkles swirling outwards"
burst = 50
rate = 20
duration = 1.0
life = [0.5, 1.2]
speed = [0.8, 2.5]
spread = 180
radius = 0.2
gravity = 0.3
drag = 1.6
size = [0.06, 0.0]
materials = ["lib_spark", "lib_magic", "lib_crystal"]
"#
        }
        "heal_aura" => {
            r#"
description = "green lights rising around a character"
rate = 40
duration = 2.0
life = [0.6, 1.2]
speed = [0.6, 1.2]
spread = 8
radius = 0.5
gravity = 0.8
drag = 0.5
size = [0.06, 0.0]
materials = ["lib_white", "lib_heal"]
"#
        }
        "level_up" => {
            r#"
description = "a golden burst shooting upwards"
burst = 80
life = [0.6, 1.4]
speed = [3.0, 7.0]
spread = 30
radius = 0.3
gravity = -4.0
drag = 1.0
size = [0.08, 0.02]
materials = ["lib_spark", "lib_flame", "lib_gold"]
"#
        }
        "poof" => {
            r#"
description = "a white puff"
burst = 40
life = [0.3, 0.7]
speed = [1.0, 2.5]
spread = 180
radius = 0.3
gravity = 0.5
drag = 4.0
size = [0.25, 0.4]
materials = ["lib_white", "lib_smoke"]
"#
        }
        "coin_sparkle" => {
            r#"
description = "a few gold glints"
burst = 18
life = [0.25, 0.5]
speed = [1.0, 2.5]
spread = 180
gravity = -1.0
drag = 2.0
size = [0.05, 0.0]
materials = ["lib_spark", "lib_gold"]
spin = false
"#
        }
        "fireflies" => {
            r#"
description = "glowing fireflies drifting slowly"
burst = 10
rate = 2
duration = 20.0
life = [4.0, 7.0]
speed = [0.1, 0.4]
spread = 180
radius = 3.0
gravity = 0.0
drag = 0.0
size = [0.035, 0.03]
materials = ["lib_spark", "lib_flame", "lib_spark"]
spin = false
"#
        }
        "falling_leaves" => {
            r#"
description = "leaves drifting down"
rate = 4
duration = 20.0
life = [3.0, 5.0]
speed = [0.1, 0.5]
direction = [0.0, -1.0, 0.0]
spread = 60
radius = 2.5
gravity = -0.4
drag = 1.0
size = [0.07, 0.06]
materials = ["lib_leaf_autumn", "lib_leaf", "lib_flower_yellow"]
"#
        }
        "rain" => {
            r#"
description = "rain falling over an area; place it about 8 m up"
rate = 24
duration = 15.0
life = [0.8, 1.0]
speed = [8.0, 10.0]
direction = [0.0, -1.0, 0.0]
spread = 3
radius = 6.0
gravity = -9.8
drag = 0.0
size = [0.03, 0.03]
materials = ["lib_glass", "lib_water_blue"]
spin = false
"#
        }
        "snow" => {
            r#"
description = "snowflakes drifting down; place it about 6 m up"
rate = 18
duration = 20.0
life = [3.5, 4.5]
speed = [0.3, 0.8]
direction = [0.0, -1.0, 0.0]
spread = 25
radius = 6.0
gravity = -0.6
drag = 0.6
size = [0.05, 0.04]
materials = ["lib_snow", "lib_white"]
"#
        }
        "hit" => {
            r#"
description = "a quick flash of chips"
burst = 20
life = [0.12, 0.3]
speed = [2.0, 5.0]
spread = 70
gravity = -6.0
drag = 3.0
size = [0.06, 0.01]
materials = ["lib_white", "lib_spark", "surface"]
"#
        }
        _ => return None,
    };
    Some(voxel_fx::parse(text).expect("library effect parses"))
}
