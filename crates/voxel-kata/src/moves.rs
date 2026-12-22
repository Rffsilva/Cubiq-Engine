//! Movements that come with the language: use them as they are, start from
//! one with `base NAME`, or read them to see how a move is written.
//!
//! Most were copied by the matcher from the CMU motion capture database
//! (mocap.cs.cmu.edu, made with funding from NSF EIA-0196217): free to use
//! in products, but not to be sold as motion data. The others say
//! "written by hand".

/// Name, what it is, source.
pub const MOVES: &[(&str, &str, &str)] = &[
    (
        "idle",
        "Standing, shifting the weight a little; a loop",
        include_str!("moves/idle.kata"),
    ),
    ("walk", "An even walk at 1.1 m/s; a loop", include_str!("moves/walk.kata")),
    ("run", "A run at 3.2 m/s; a loop", include_str!("moves/run.kata")),
    ("walk_back", "Walking backward; a loop", include_str!("moves/walk_back.kata")),
    (
        "sidestep",
        "Stepping to the right, facing forward; a loop",
        include_str!("moves/sidestep.kata"),
    ),
    ("sneak", "Sneaking with exaggerated steps; a loop", include_str!("moves/sneak.kata")),
    ("march", "Marching with high knees; a loop", include_str!("moves/march.kata")),
    ("limp", "Walking with a hurt leg; a loop", include_str!("moves/limp.kata")),
    ("crawl", "Crawling on hands and knees; a loop", include_str!("moves/crawl.kata")),
    ("jump", "A high jump on the spot", include_str!("moves/jump.kata")),
    ("long_jump", "A jump forward", include_str!("moves/long_jump.kata")),
    (
        "cheer",
        "Both fists up with a small jump. Written by hand",
        include_str!("moves/cheer.kata"),
    ),
    (
        "fall",
        "In the air, coming down: legs tread, arms out for balance. Written by hand; a loop",
        include_str!("moves/fall.kata"),
    ),
    (
        "fall_down",
        "The feet are pulled away: a fall on the back",
        include_str!("moves/fall_down.kata"),
    ),
    (
        "kick",
        "A front kick with the right foot, from a stance",
        include_str!("moves/kick.kata"),
    ),
    (
        "front_kick",
        "A right front kick from a guard, written by hand",
        include_str!("moves/front_kick.kata"),
    ),
    (
        "roundhouse",
        "A karate roundhouse kick to the head (mawashi geri)",
        include_str!("moves/roundhouse.kata"),
    ),
    ("jump_kick", "A jumping, spinning kick", include_str!("moves/jump_kick.kata")),
    (
        "ball_kick",
        "A run-up and a kick of a ball on the ground",
        include_str!("moves/ball_kick.kata"),
    ),
    ("punch", "Two punches, left and right", include_str!("moves/punch.kata")),
    ("punches", "A flurry of punches", include_str!("moves/punches.kata")),
    ("slash", "Sword swings with the right hand", include_str!("moves/slash.kata")),
    ("throw", "A baseball pitch", include_str!("moves/throw.kata")),
    ("wave", "A small wave with the right hand", include_str!("moves/wave.kata")),
    ("bow", "A bow from the waist. Written by hand", include_str!("moves/bow.kata")),
    (
        "pick_up",
        "Bending to pick something up from the floor",
        include_str!("moves/pick_up.kata"),
    ),
    ("dance", "Salsa steps with a turn", include_str!("moves/dance.kata")),
    ("charleston", "Charleston dance steps", include_str!("moves/charleston.kata")),
    ("jumping_jacks", "Jumping jacks; a loop", include_str!("moves/jumping_jacks.kata")),
    ("cartwheel", "A cartwheel to the right", include_str!("moves/cartwheel.kata")),
    ("backflip", "A standing backflip", include_str!("moves/backflip.kata")),
    (
        "back_somersault",
        "A standing backflip, written by hand: read it to see how a flip is made",
        include_str!("moves/back_somersault.kata"),
    ),
    ("front_flip", "A front flip", include_str!("moves/front_flip.kata")),
];

pub fn source(name: &str) -> Option<&'static str> {
    MOVES.iter().find(|m| m.0 == name).map(|m| m.2)
}
