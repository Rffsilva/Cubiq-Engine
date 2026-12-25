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

/// How long the edges with a face on one side only are, all together.
fn open_edges(m: &Mesh) -> f32 {
    let key = |i: u32| (m.at[i as usize] * 1e4).round().as_ivec3().to_array();
    let mut seen = std::collections::HashMap::new();
    for t in &m.faces {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let e = (key(a).min(key(b)), key(a).max(key(b)));
            let long = m.at[a as usize].distance(m.at[b as usize]);
            seen.entry(e).or_insert((0, long)).0 += 1;
        }
    }
    seen.values().filter(|s| s.0 == 1).map(|s| s.1).sum()
}

#[test]
fn a_cut_leaves_the_rest_whole() {
    let plain = made("model m\nreal barrel height=1\n");
    let cut = made("model m\nreal barrel height=1\ncut box at=0,1,0 size=2,1,2\n");
    let ((lo, _), (cut_lo, cut_hi)) = (range(&plain), range(&cut));
    assert!((lo - cut_lo).abs().max_element() < 0.01, "{lo} {cut_lo}");
    assert!((cut_hi.y - 0.5).abs() < 0.01, "{cut_hi}");
    // Closed by the wall of the cut, or open along one ring at the most.
    assert!(
        open_edges(&cut) < open_edges(&plain) + 6.0,
        "{} {}",
        open_edges(&cut),
        open_edges(&plain)
    );
    // Nothing is left in the cut.
    assert!(cut.at.iter().all(|p| p.y < 0.51));
}

#[test]
fn a_new_colour_goes_to_one_of_its_main_colours() {
    let green = |t: &str| {
        let m = made(t);
        let of = |p: &voxel_clay::Paint| p.rgb.y > 1.5 * p.rgb.x.max(p.rgb.z);
        m.paint.iter().filter(|p| of(p)).count() as f32 / m.paint.len() as f32
    };
    let own = green("model m\nreal bolt_action_rifle_7_62\n");
    let new = green("model m\nreal bolt_action_rifle_7_62 color1=#1fa01f\n");
    assert!(own < 0.05 && new > 0.25 && new < 0.95, "{own} {new}");
    assert!(refused("model m\nreal katana_stand color3=#ff0000\n").contains("main colour"));
}

#[test]
fn a_thin_blade_is_whole_in_voxels() {
    let m = parse("model m\nreal antique_katana height=1\n").unwrap();
    let v = voxel_clay::voxels::voxels(&m, 1.0 / 64.0, false);
    let rows: std::collections::HashSet<i32> = v.cells.iter().map(|c| c.0.y).collect();
    let (lo, hi) = (rows.iter().min().unwrap(), rows.iter().max().unwrap());
    assert!(
        rows.len() as i32 == hi - lo + 1 && hi - lo > 58,
        "{} of {}",
        rows.len(),
        hi - lo + 1
    );
}
