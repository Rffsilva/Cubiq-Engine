use glam::{Quat, Vec3};
use voxel_human::{Figure, base::base, changes, check, parse};

fn make(words: &str) -> Figure {
    Figure::new(&parse(words).unwrap_or_else(|e| panic!("{words}: {e}")))
}

#[test]
fn people_are_built_like_people() {
    for words in [
        "man",
        "woman",
        "man athletic height=1.80",
        "woman athletic height=1.68",
        "man strong height=2.0",
        "woman heavy height=1.5",
        "man old slim",
        "woman old heavy",
        "man african=1",
        "woman asian=1",
        "man european=1 young",
    ] {
        let c = check(&make(words));
        assert!(c.problems.is_empty(), "{words}: {:#?}", c.problems);
        assert!((6.8..8.3).contains(&c.heads), "{words} is {} heads tall", c.heads);
    }
}

#[test]
fn a_wrong_body_is_caught() {
    for (words, what) in [
        ("man hand_size=1", "hand"),
        ("man neck_length=1 face_length=1", "head"),
        ("man upperlegs_height=1 lowerlegs_height=1", "hip joint above the floor"),
        ("woman foot_size=-1", "foot"),
    ] {
        let c = check(&make(words));
        assert!(c.problems.iter().any(|p| p.contains(what)), "{words}: {:?}", c.problems);
    }
}

#[test]
fn heights_are_kept() {
    for h in [1.4, 1.68, 1.8, 2.1] {
        let c = check(&make(&format!("woman height={h}")));
        assert!((c.height - h).abs() < 0.01, "asked for {h}, got {}", c.height);
    }
}

#[test]
fn both_sides_are_alike_and_arms_hang_free() {
    let f = make("woman athletic height=1.68");
    let at = |n: &str| {
        let mut p = Vec3::ZERO;
        let mut j = f.find(n);
        while let Some(i) = j {
            p += f.joints[i].at;
            j = f.joints[i].parent;
        }
        p
    };
    for n in ["arm", "elbow", "hand", "knee", "foot", "index3"] {
        let (l, r) = (at(&format!("{n}_l")), at(&format!("{n}_r")));
        assert!((l * Vec3::new(1.0, 1.0, -1.0)).distance(r) < 0.004, "{n}: {l} {r}");
        assert!(r.z > 0.0, "+z is its right");
    }
    let (arm, hand, thumb) = (at("arm_r"), at("hand_r"), at("thumb3_r"));
    assert!(hand.y < arm.y - 0.4 && (hand.x - arm.x).abs() < 0.03, "the arm hangs: {arm} {hand}");
    assert!(thumb.x > hand.x + 0.02, "thumbs in front: {thumb} {hand}");
    let (skin, _) = f.posed(&f.pose(|_| Quat::IDENTITY, Vec3::ZERO));
    let low = skin.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(low.abs() < 0.015, "it stands on the floor: {low}");
    assert!(at("toe_r").x > at("foot_r").x + 0.05, "toes forward");
}

#[test]
fn katas_turns_bend_the_right_way() {
    let f = make("man");
    let bent = |joint: &str, q: Quat, tip: &str| {
        let m = f.pose(|n| if n == joint { q } else { Quat::IDENTITY }, Vec3::ZERO);
        let i = f.find(tip).unwrap();
        m[i].transform_point3(f.joints[i].bound)
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    // About +z an elbow folds forward; the other way round a knee folds back.
    let rest = bent("elbow_r", Quat::IDENTITY, "hand_r");
    assert!(bent("elbow_r", Quat::from_rotation_z(quarter), "hand_r").x > rest.x + 0.2);
    let rest = bent("knee_r", Quat::IDENTITY, "foot_r");
    assert!(bent("knee_r", Quat::from_rotation_z(-quarter), "foot_r").x < rest.x - 0.3);
}

#[test]
fn the_mesh_is_whole() {
    let f = make("man");
    let n = f.at.len();
    assert!(
        [f.normal.len(), f.tangent.len(), f.uv.len(), f.joint.len(), f.weight.len()]
            .iter()
            .all(|l| *l == n)
    );
    for (i, w) in f.weight.iter().enumerate() {
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-3, "weights of {i}: {w:?}");
        assert!(f.joint[i].iter().all(|j| (*j as usize) < f.joints.len()));
    }
    let skin = f.part("skin").unwrap();
    let sizes: Vec<usize> = skin.levels.iter().map(Vec::len).collect();
    assert!(
        sizes[0] > 25_000 && sizes[1] <= 8000 && sizes[2] <= 2500 && sizes[3] <= 600 && sizes[3] > 0,
        "{sizes:?}"
    );
    for l in &skin.levels {
        // Coarser copies still look outward, and still fill the same space.
        let volume: f32 = l
            .iter()
            .map(|t| t.map(|i| f.at[i as usize]))
            .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
            .sum();
        assert!((0.055..0.11).contains(&volume), "{} faces hold {volume} cubic metres", l.len());
    }
    assert!(
        base()
            .parts
            .iter()
            .flat_map(|p| &p.levels)
            .flatten()
            .flatten()
            .all(|i| (*i as usize) < n)
    );
}

#[test]
fn every_change_changes_something() {
    let plain = make("man").at;
    for (name, k) in changes() {
        for v in if k.down.is_empty() { vec!["1"] } else { vec!["1", "-1"] } {
            let f = make(&format!("man {name}={v}"));
            let far = f.at.iter().zip(&plain).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
            assert!(far > 0.0002, "{name}={v} moves nothing ({far})");
            assert!(f.at.iter().all(|p| p.is_finite()));
        }
    }
}

#[test]
fn short_names_and_mistakes() {
    for (short, long) in voxel_human::person::SHORT {
        assert!(changes().contains_key(*long), "{short} means '{long}', which is not there");
    }
    assert!(parse("man nose=1").unwrap_err().contains("nose_width"));
    assert!(parse("man age=12").unwrap_err().contains("18"));
    assert!(parse("giraffe").is_err());
}

#[test]
fn the_file_holds_a_skin() {
    let b = voxel_human::glb::glb(&make("woman"), false, &["skin", "eye"]);
    assert_eq!(&b[..4], b"glTF");
    let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
    let j: serde_json::Value = serde_json::from_slice(&b[20..20 + n]).unwrap();
    assert_eq!(j["skins"][0]["joints"].as_array().unwrap().len(), make("woman").joints.len());
    assert!(j["meshes"].as_array().unwrap().iter().any(|m| m["name"] == "skin.3"));
}

#[test]
fn strong_people_show_their_muscles() {
    // How far the upper arm swells and dips against a straight line.
    let (soft, strong) = (make("man muscle=0.5"), make("man muscle=0.95"));
    let area = |f: &Figure| {
        let arm = f.joints[f.find("arm_l").unwrap()].bound;
        let elbow = f.joints[f.find("elbow_l").unwrap()].bound;
        let along = (elbow - arm).normalize();
        let used: std::collections::BTreeSet<u32> = f.part("skin").unwrap().levels[0].iter().flatten().copied().collect();
        let round = |t: f32| {
            let c = arm.lerp(elbow, t);
            used.iter()
                .map(|i| f.at[*i as usize] - c)
                .filter(|v| v.dot(along).abs() < 0.015 && v.length() < 0.12)
                .map(|v| v.length())
                .fold(0.0, f32::max)
        };
        round(0.55) / round(0.95)
    };
    assert!(area(&strong) > area(&soft) * 1.03, "{} {}", area(&strong), area(&soft));
}

#[test]
fn every_corner_is_held_whole() {
    for f in [make("woman"), make("man strong")] {
        for w in &f.weight {
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-3, "{w:?}");
            assert!(w.iter().all(|w| (0.0..=1.001).contains(w)), "{w:?}");
        }
    }
}

/// Clothes are cut from the tights: loose ones puff up at the shoulders.
#[test]
fn tights_lie_close_over_the_shoulders() {
    for f in [make("woman"), make("man"), make("man strong")] {
        let ids = |n: &str| -> std::collections::BTreeSet<u32> { f.part(n).unwrap().levels[0].iter().flatten().copied().collect() };
        let skin = ids("skin");
        let arm = f.joints[f.find("arm_r").unwrap()].bound;
        let mut off: Vec<f32> = ids("tights")
            .iter()
            .map(|i| f.at[*i as usize])
            .filter(|p| (*p - arm).length() < 0.10)
            .map(|p| {
                let far = |i: &&u32| (f.at[**i as usize] - p).length_squared();
                let s = *skin.iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap() as usize;
                (p - f.at[s]).dot(f.normal[s])
            })
            .collect();
        off.sort_by(f32::total_cmp);
        assert!(off[off.len() / 2] < 0.004, "{:?}", off[off.len() / 2]);
        assert!(off[off.len() * 9 / 10] < 0.006, "{:?}", off[off.len() * 9 / 10]);
    }
}

#[test]
fn a_hand_says_what_it_was_told() {
    use voxel_human::hand::Hand;
    for t in ["fist", "point thumb=0", "grip thick=0.05", "open index=0.5 little=1"] {
        assert_eq!(Hand::parse(t).expect(t).text(), t);
    }
    for (t, says) in [
        ("claw", "rest fist grip"),
        ("fist toe=1", "toe"),
        ("grip thick=2", "thick"),
        ("fist index=3", "index"),
    ] {
        let e = Hand::parse(t).expect_err(t);
        assert!(e.contains(says), "{t}: {e}");
    }
}

#[test]
fn fingers_close_more_round_thinner_things() {
    use voxel_human::hand::Hand;
    let f = make("man");
    let bend = |t: f32| {
        Hand::new("grip")
            .turn("index2_r", &f.closes(true, t))
            .map_or(0.0, |q| q.angle_between(Quat::IDENTITY))
    };
    assert!(
        bend(0.02) > bend(0.04) && bend(0.04) > bend(0.08),
        "{} {} {}",
        bend(0.02),
        bend(0.04),
        bend(0.08)
    );
}

#[test]
fn a_smile_lifts_the_corners_of_the_mouth_and_a_shout_drops_the_chin() {
    let chin = |w: &str| {
        let f = make(w);
        let part = f.part("teeth").expect("teeth");
        part.levels[0]
            .iter()
            .flatten()
            .map(|i| f.at[*i as usize].y)
            .fold(f32::MAX, f32::min)
    };
    assert!(chin("man smile=0") - chin("man shout") > 0.01);
    let (glad, sad, plain) = (make("man smile"), make("man frown"), make("man"));
    let far = |a: &Figure, b: &Figure| a.at.iter().zip(&b.at).map(|(p, q)| (*p - *q).length()).fold(0.0, f32::max);
    assert!(far(&glad, &plain) > 0.003 && far(&sad, &plain) > 0.003);
    assert!(parse("man smile=2").is_err() && parse("man mouth_open=-1").is_err());
}

#[test]
fn a_bust_is_closed_and_stands_on_its_end() {
    let f = make("woman bust");
    let skin = f.part("skin").expect("skin");
    // Corners at one place are one: seams of the texture are no holes.
    let mut places: Vec<Vec3> = Vec::new();
    let used: std::collections::BTreeSet<u32> = skin.levels[0]
        .iter()
        .flatten()
        .copied()
        .filter(|i| f.at[*i as usize].y < 0.2)
        .collect();
    let mut one = std::collections::HashMap::new();
    for i in used {
        let p = f.at[i as usize];
        let k = places.iter().position(|q| q.distance(p) < 5e-5);
        one.insert(i, k.unwrap_or(places.len()));
        if k.is_none() {
            places.push(p);
        }
    }
    let mut edges = std::collections::HashMap::new();
    for t in &skin.levels[0] {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            if let (Some(a), Some(b)) = (one.get(&t[a]), one.get(&t[b]))
                && a != b
            {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
            }
        }
    }
    let open = edges.values().filter(|n| **n != 0).count();
    assert!(open == 0 && edges.len() > 500, "{open} of {} edges have one side", edges.len());
    let rest = f.posed(&f.pose(|_| Quat::IDENTITY, Vec3::ZERO)).0;
    let low = skin.levels[0]
        .iter()
        .flatten()
        .map(|i| rest[*i as usize].y)
        .fold(f32::MAX, f32::min);
    assert!(low.abs() < 0.003, "{low}");
}
