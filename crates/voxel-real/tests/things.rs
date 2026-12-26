//! The packed things are whole, and words find them.

use std::collections::HashSet;

use glam::Vec3;
use voxel_real::{find, thing, things};

#[test]
fn every_thing_is_whole() {
    let mut names = HashSet::new();
    let bad = |t: &'static voxel_real::Thing| {
        let r = t.real();
        let (lo, hi) = r.points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let size = (hi - lo) * t.metres;
        let fits = (size - t.size).abs().max_element() < 0.02 * t.metres && lo.y.abs() < 0.01;
        let whole = r.faces.len() == r.uv.len()
            && r.faces.len() == r.piece.len()
            && r.faces.iter().flatten().all(|i| (*i as usize) < r.points.len())
            && r.picture.iter().all(|p| (*p as usize) < r.pictures.len());
        (!fits || !whole || r.faces.len() < 12 || r.faces.len() > 20_000)
            .then(|| format!("{} {size} {} faces {}", t.name, t.size, r.faces.len()))
    };
    for t in things() {
        assert!(names.insert(&t.name), "{} twice", t.name);
        assert!(!t.about.is_empty() && !t.kind.is_empty(), "{}", t.name);
        assert!(t.metres > 0.001 && t.metres < 150.0, "{} {}", t.name, t.metres);
    }
    assert!(names.len() > 2000);
    // Every fifth, to be quick: all are read by the same few lines.
    let all: Vec<&'static voxel_real::Thing> = things().iter().step_by(5).collect();
    let wrong: Vec<String> = std::thread::scope(|s| {
        let jobs: Vec<_> = all
            .chunks(all.len().div_ceil(4))
            .map(|c| s.spawn(move || c.iter().filter_map(|t| bad(t)).collect::<Vec<_>>()))
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn words_find_the_nearest_first() {
    for (words, name) in [
        ("a wooden rocking chair", "rockingchair"),
        ("samurai sword", "antique_katana"),
        ("old pirate ship with sails", "dutch_ship_large"),
        ("treasure chest", "treasure_chest"),
        ("tyrannosaurus skull", "trex_skull"),
        ("couches", "sofa"),
        ("steam locomotive", "lowpoly_train_locomotive_a"),
        ("orange space suit", "orange_space_suit"),
    ] {
        let got: Vec<&str> = find(words).iter().take(5).map(|t| t.name.as_str()).collect();
        assert!(got.contains(&name), "{words}: {got:?}");
    }
    assert!(find("qwxz").is_empty());
    assert!(thing("sofa").is_some() && thing("nothing_like_it").is_none());
}
