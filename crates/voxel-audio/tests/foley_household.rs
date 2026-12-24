//! Household words: the classes they name, and which recording wins when a
//! library holds both the right sound and a louder-named wrong one.

use voxel_audio::foley::{class_weights, classes_for, design_or_explain};
use voxel_audio::library::Shelf;

fn leads(words: &str, class: &str) {
    let w = class_weights(words, &[]);
    let top = w.iter().map(|x| x.1).fold(0.0, f32::max);
    let c = w.iter().find(|x| x.0 == class).map(|x| x.1).unwrap_or(0.0);
    assert!(c > 0.0 && c >= top - 1e-4, "'{words}' should mean {class} first: {w:?}");
}

#[test]
fn the_action_leads_over_the_thing() {
    leads("door slam", "Slam");
    leads("drawer opening", "Drawer open or close");
    leads("kitchen cupboard shut", "Cupboard open or close");
    leads("keys jingling", "Keys jangling");
    leads("creaky floorboard", "Creak");
    leads("frying eggs", "Frying (food)");
    leads("brushing teeth", "Toothbrush");
    leads("chopping carrots", "Chop");
}

#[test]
fn household_words_name_their_classes() {
    for (words, class) in [
        ("stick of celery, crunchy", "Crunch"),
        ("tyre going flat", "Hiss"),
        ("dry twig underfoot", "Crack"),
        ("maraca shaker", "Maraca"),
        ("filling the sink", "Sink (filling or washing)"),
        ("ping pong rally", "Bouncing"),
        ("clicking a pen", "Clicking"),
        ("rats in the wall", "Rodents, rats, mice"),
    ] {
        assert!(classes_for(words).contains(&class), "'{words}': {:?}", classes_for(words));
    }
}

/// The recipe each phrase picks, read from what an empty library says it
/// searched for.
#[test]
fn each_household_sound_has_its_own_recipe() {
    let shelf = Shelf::default();
    for (words, recipe) in [
        ("heavy oak door slamming", "door slam"),
        ("sliding glass door", "sliding door"),
        ("kitchen drawer", "drawer and cupboard"),
        ("car door shut", "door slam"),
        ("bunch of keys", "keys"),
        ("washing the dishes", "dishes"),
        ("bacon sizzling", "frying"),
        ("electric toothbrush", "toothbrush"),
        ("gulping water down", "drinking"),
        ("snapping your fingers", "finger snap"),
        ("old typewriter", "typing"),
        ("hand saw", "sawing"),
        ("splitting firewood", "chopping wood"),
        ("dry twig snapping", "wood breaking"),
        ("window shattering", "glass breaking"),
        ("car crash", "crash"),
        ("knocking on a wooden door", "door"),
    ] {
        let e = design_or_explain(words, &shelf, 0).unwrap_err();
        let got = e.recipe.unwrap_or_default();
        assert_eq!(got.split(':').next(), Some(recipe), "'{words}'");
    }
}
