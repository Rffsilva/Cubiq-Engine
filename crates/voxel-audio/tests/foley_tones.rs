//! Bells, alarms, sirens, clocks, clicks and tills: the words pick the
//! right recipe and name the right classes.

use voxel_audio::foley::{class_weights, classes_for, design_or_explain, is_abstract};
use voxel_audio::library::Shelf;

fn weight(words: &str, class: &str) -> f32 {
    class_weights(words, &[]).iter().find(|x| x.0 == class).map(|x| x.1).unwrap_or(0.0)
}

/// Which recipe the words pick, as said when an empty library has nothing.
fn recipe(words: &str) -> String {
    let e = design_or_explain(words, &Shelf::default(), 0).unwrap_err();
    e.recipe.unwrap_or_default().split(':').next().unwrap_or("").to_string()
}

#[test]
fn whose_siren_it_is_does_not_pick_the_vehicle_or_the_fire() {
    for w in [
        "police siren",
        "ambulance siren",
        "fire truck siren",
        "air raid siren",
        "police car siren",
    ] {
        assert_eq!(recipe(w), "siren", "{w}");
    }
    assert_eq!(recipe("truck driving past"), "vehicle");
}

#[test]
fn alarms_clocks_clicks_and_tills_have_their_own_recipes() {
    for (w, r) in [
        ("fire alarm", "alarm"),
        ("smoke detector beeping", "alarm"),
        ("buzzer", "buzzer"),
        ("clock ticking", "clock"),
        ("mouse click", "click"),
        ("light switch click", "click"),
        ("cash register", "till"),
        ("church bell", "bell"),
        ("gong", "bell"),
        ("bow string release", "string"),
    ] {
        assert_eq!(recipe(w), r, "{w}");
    }
}

#[test]
fn neighbours_keep_their_recipes() {
    assert_eq!(recipe("mouse squeak"), "squeaking");
    assert_eq!(recipe("fire crackling"), "fire");
    assert_eq!(recipe("keyboard typing"), "typing");
    assert_eq!(recipe("camera shutter"), "machine");
    assert_eq!(recipe("car horn"), "vehicle");
}

#[test]
fn each_siren_names_its_own_class_first() {
    assert!(weight("ambulance siren", "Ambulance (siren)") > weight("ambulance siren", "Emergency vehicle"));
    assert!(weight("police siren", "Police car (siren)") > weight("police siren", "Emergency vehicle"));
    assert!(weight("fire truck siren", "Fire engine, fire truck (siren)") > weight("fire truck siren", "Truck"));
    assert!(classes_for("air raid siren").contains(&"Civil defense siren"));
}

#[test]
fn tones_in_the_world_are_not_abstract() {
    for w in [
        "church bell",
        "fire alarm",
        "cash register",
        "mouse click",
        "police siren",
        "buzzer",
    ] {
        assert!(!is_abstract(w), "{w}");
    }
}
