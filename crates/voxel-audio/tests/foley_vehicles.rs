//! The vehicles and machines family: which recipe the words pick, and which
//! AudioSet classes they name.

use voxel_audio::foley::{classes_for, design_or_explain};
use voxel_audio::library::Shelf;

/// The recipe picked for these words, read from the explanation an empty
/// library gives.
fn recipe(words: &str) -> String {
    let empty = Shelf::new(None, &[] as &[std::path::PathBuf], false);
    design_or_explain(words, &empty, 0)
        .expect_err("an empty library has nothing")
        .recipe
        .unwrap_or_default()
}

#[test]
fn each_kind_of_vehicle_and_machine_has_its_own_recipe() {
    for (words, want) in [
        ("car engine start", "engine:"),
        ("motorbike revving", "road:"),
        ("engine idling", "engine:"),
        ("truck driving by", "road:"),
        ("traffic noise", "road:"),
        ("tires screeching", "skid:"),
        ("car horn", "horn:"),
        ("police siren", "siren:"),
        ("truck air brake", "air brake:"),
        ("reversing truck beeps", "reversing:"),
        ("ice cream truck jingle", "ice cream van:"),
        ("train horn", "rail:"),
        ("subway train arriving", "rail:"),
        ("propeller plane", "aircraft:"),
        ("boat motor", "boat:"),
        ("bicycle riding", "bicycle:"),
        ("skateboard rolling", "skateboard:"),
        ("electric drill", "power tool:"),
        ("lawn mower", "power tool:"),
        ("washing machine", "appliance:"),
        ("ceiling fan", "appliance:"),
        ("air conditioner humming", "appliance:"),
        ("sewing machine", "running mechanism:"),
        ("gears grinding", "running mechanism:"),
        ("camera shutter", "camera:"),
        ("clock ticking", "device:"),
    ] {
        let got = recipe(words);
        assert!(got.starts_with(want), "'{words}' picked '{got}', not '{want}'");
    }
}

#[test]
fn neighbouring_words_stay_with_their_own_family() {
    for words in ["eating ice cream", "machine gun", "door slam", "arrow flying past", "sword scrape"] {
        let got = recipe(words);
        for ours in ["ice cream van:", "running mechanism:", "appliance:", "aircraft:", "road:"] {
            assert!(!got.starts_with(ours), "'{words}' picked '{got}'");
        }
    }
}

#[test]
fn a_specific_word_never_settles_for_any_vehicle() {
    for (words, first) in [
        ("truck", "Truck"),
        ("bus", "Bus"),
        ("motorcycle", "Motorcycle"),
        ("train", "Train"),
        ("helicopter", "Helicopter"),
        ("bicycle", "Bicycle"),
        ("lawn mower", "Lawn mower"),
        ("fan", "Mechanical fan"),
    ] {
        let c = classes_for(words);
        assert_eq!(c.first(), Some(&first), "{words}: {c:?}");
        assert!(!c.contains(&"Vehicle"), "{words}: {c:?}");
    }
}
