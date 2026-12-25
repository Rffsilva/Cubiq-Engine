//! `real sofa_02 height=0.8`: real things in Clay.

use glam::Vec3;
use voxel_clay::{Fine, Mesh, mesh, parse, real_words};

fn made(text: &str) -> Mesh {
    let m = parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    mesh(&m, Fine::default())
}

fn refused(text: &str) -> String {
    match parse(text) {
        Ok(_) => panic!("taken: {text}"),
        Err(e) => e.to_string(),
    }
}

fn range(m: &Mesh) -> (Vec3, Vec3) {
    m.at.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)))
}

#[test]
fn it_has_the_size_and_place_asked_for() {
    let (lo, hi) = range(&made("model m\nreal barrel height=2 at=1,0.5,0\n"));
    assert!((lo.y - 0.5).abs() < 0.02 && (hi.y - 2.5).abs() < 0.02, "{lo} {hi}");
    assert!(((lo.x + hi.x) * 0.5 - 1.0).abs() < 0.03, "{lo} {hi}");
    // Without a size it is as large as the real one.
    let (lo, hi) = range(&made("model m\nreal sofa_02\n"));
    let e = hi - lo;
    assert!(e.y > 0.5 && e.y < 1.3 && e.z > 1.4 && e.z < 3.0, "{e}");
}

#[test]
fn a_wrong_name_or_piece_says_what_there_is() {
    let e = refused("model m\nreal old_wooden_chair_9\n");
    assert!(e.contains("chair") && e.contains("the nearest are"), "{e}");
    let e = refused("model m\nreal brass_goblets piece=99\n");
    assert!(e.contains("loose pieces"), "{e}");
    assert!(refused("model m\nreal\n").contains("needs the name"));
}

#[test]
fn one_piece_is_less_than_the_whole() {
    let wide = |t: &str| {
        let (lo, hi) = range(&made(t));
        (hi - lo).z
    };
    let (all, one) = (wide("model m\nreal brass_goblets\n"), wide("model m\nreal brass_goblets piece=1\n"));
    assert!(one < 0.6 * all && one > 0.0, "{one} {all}");
}

#[test]
fn the_list_is_there_and_words_choose_from_it() {
    let all = real_words(None);
    assert!(all.contains("sofa_02") && all.contains("- weapon: ") && !all.contains("ALL_THINGS"));
    let some = real_words(Some("red armchair"));
    assert!(some.lines().count() <= 12 && some.contains("chair"), "{some}");
}
