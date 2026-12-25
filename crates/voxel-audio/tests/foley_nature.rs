//! Words for water, weather and the ground: which recipe makes them, and what
//! they are heard as.

use voxel_audio::foley::{class_weights, classes_for, design_or_explain};
use voxel_audio::library::Shelf;

/// The recipe the words pick, by its short name.
fn recipe(words: &str) -> String {
    // With an empty library nothing is made, and the answer says which recipe was meant.
    let e = design_or_explain(words, &Shelf::default(), 0).unwrap_err();
    let name = e.recipe.unwrap_or_default();
    name.split(':').next().unwrap_or("").to_string()
}

#[test]
fn what_the_water_does_picks_the_recipe() {
    for (words, want) in [
        ("rain on a window", "rain"),
        ("light drizzle", "rain"),
        ("distant thunder rumble", "thunder"),
        ("lightning strike", "thunder"),
        ("wind howling through trees", "wind"),
        ("waves crashing on rocks", "waves"),
        ("small brook in the forest", "flow"),
        ("water tap running", "flow"),
        ("waterfall", "waterfall"),
        ("water dripping", "drip"),
        ("water drops in a cave", "drip"),
        ("pouring water into a glass", "pour"),
        ("filling a cup with water", "pour"),
        ("splash into water", "splash"),
        ("boiling water", "boil"),
        ("toilet flush", "flush"),
        ("water", "water"),
    ] {
        assert_eq!(recipe(words), want, "{words}");
    }
}

#[test]
fn the_ground_moving_is_a_rumble_not_a_break() {
    for words in ["avalanche rumble", "earthquake rumble", "rockslide on a mountain"] {
        assert_eq!(recipe(words), "rumble", "{words}");
        assert!(classes_for(words).contains(&"Rumble"), "{words}");
    }
    // Loose stones on the move have recordings of their own.
    assert_eq!(recipe("rocks sliding, landslide"), "rocks");
    assert_eq!(recipe("rocks crumbling"), "rocks");
    // Breaking things stay with the break recipe.
    assert_eq!(recipe("ice breaking"), "break");
}

#[test]
fn other_families_keep_their_words() {
    assert_eq!(recipe("splashing footsteps in puddles"), "footstep");
    assert_eq!(recipe("knocking on a wooden door"), "door");
    assert_ne!(recipe("kettle whistling"), "boil");
    assert_ne!(recipe("dog howling"), "wind");
}

#[test]
fn dripping_names_its_class() {
    // "dripping" does not stem to "drip": the table has to say it itself.
    let w = class_weights("water dripping", &["dripping".to_string()]);
    let drip = w.iter().find(|x| x.0 == "Drip").map_or(0.0, |x| x.1);
    assert!(drip >= 0.9, "{w:?}");
}
