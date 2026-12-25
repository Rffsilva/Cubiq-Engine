//! The blades and metal family: which recipe the words pick, and what a
//! recording of it should be heard as.

use voxel_audio::foley::{class_weights, classes_for, design_or_explain, is_abstract};
use voxel_audio::library::Shelf;

/// The recipe the words pick, up to its first colon (an empty library has
/// nothing that fits, and says which recipe looked).
fn recipe(words: &str) -> String {
    let shelf = Shelf::new(None, &[], false);
    let e = design_or_explain(words, &shelf, 1).expect_err("an empty library has nothing");
    e.recipe.unwrap_or_default().split(':').next().unwrap_or_default().to_string()
}

#[test]
fn each_blade_sound_has_its_own_recipe() {
    for (words, want) in [
        ("two swords clashing hard", "sword clash"),
        ("katana parry", "sword clash"),
        ("sabre clash", "sword clash"),
        ("hammer on an anvil", "anvil"),
        ("metal pipe hit", "metal hit"),
        ("mace hits armour", "metal hit"),
        ("sword hits a shield", "metal hit"),
        ("frying pan hit with a spoon", "metal hit"),
        ("shield bash", "shield bash"),
        ("metal bucket dropped", "metal dropped"),
        ("a pan falls on the floor", "metal dropped"),
        ("armour clanking", "armour and chains"),
        ("sword drawn from its sheath", "sword drawn"),
        ("unsheathe a katana", "sword drawn"),
        ("hammering nails into a plank", "hammering"),
        ("sandpaper on wood", "rubbing"),
        ("sweeping leaves with a broom", "sweeping"),
        ("digging a hole with a spade", "digging"),
        ("squeaking rubber", "balloon rubbed"),
        ("table dragged over stone", "dragging"),
        ("metal scrape", "scrape"),
        ("dagger scraping on a sword", "scrape"),
    ] {
        assert_eq!(recipe(words), want, "{words}");
    }
}

#[test]
fn what_happens_names_the_sound_not_the_thing() {
    // A blade that is scraped or drawn is not heard as a clash.
    assert_eq!(classes_for("dagger scraping on a sword"), ["Scrape", "Squeal"]);
    assert_eq!(classes_for("metal scrape").first(), Some(&"Scrape"));
    assert!(classes_for("sword clash").contains(&"Chink, clink"));
    assert!(classes_for("hammering a nail").contains(&"Tools"));
}

#[test]
fn a_clash_is_heard_as_steel_first() {
    let w = class_weights("sword clash", &["clash".into(), "sword".into()]);
    let best = w.iter().max_by(|a, b| a.1.total_cmp(&b.1)).expect("a clash names classes");
    assert!(["Chink, clink", "Clang"].contains(&best.0), "{best:?}");
}

#[test]
fn blades_are_never_abstract() {
    for words in ["sword clash", "metal scrape", "shield bash", "hammering a nail"] {
        assert!(!is_abstract(words), "{words}");
    }
}
