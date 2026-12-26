//! Hair, clothes and skin written in Clay.

use voxel_api::people::{Person, text};
use voxel_api::session::clay;
use voxel_api::{Session, SessionConfig};

const SAMURAI: &str = include_str!("data/samurai.clay");

fn person(text_: &str) -> Person {
    text::person(&voxel_clay::parse(text_).expect("reads"))
        .expect("dresses")
        .expect("a person")
}

fn fault(line: &str) -> String {
    let t = format!("model a\nperson man\n{line}");
    let m = match voxel_clay::parse(&t) {
        Ok(m) => m,
        Err(e) => return e.to_string(),
    };
    text::person(&m).expect_err(line)
}

#[test]
fn the_text_and_the_file_are_the_same_person() {
    let of_file: Person = serde_json::from_str(include_str!("data/samurai.json")).expect("reads");
    assert_eq!(
        serde_json::to_value(person(SAMURAI)).expect("json"),
        serde_json::to_value(of_file).expect("json")
    );
}

#[test]
fn what_is_not_said_stays_usual() {
    let p = person("model a\nperson man\nhair crop");
    assert_eq!(p.wear.len(), 3, "everyday clothes");
    assert!(p.lips.is_none());
    let p = person("model a\nperson man\nwear none");
    assert!(p.wear.is_empty() && !p.covered());
    let plain = voxel_clay::parse("model a\nperson man").expect("reads");
    assert!(plain.dress.is_none());
}

#[test]
fn mistakes_name_their_line() {
    for (line, says) in [
        ("wear toga #fff", "cannot be worn"),
        ("wear top", "needs a colour"),
        ("wear top #aa3030 pleats=3", "only a skirt"),
        ("wear top #aa3030 neck=wide", "round vee"),
        ("wear skirt #aa3030 hem=1", "two numbers"),
        ("hair mohawk", "there is no hair"),
        ("hair crop #111 shine=1", "hair has no 'shine'"),
        ("eyes", "eyes need a colour"),
        ("skin purplish", "not a colour"),
    ] {
        let e = fault(line);
        assert!(e.contains(says) && e.contains("line 3"), "{line}: {e}");
    }
    assert!(voxel_clay::parse("model a\nball size=1\nhair bun").is_err(), "nobody to wear it");
}

#[test]
fn voxels_wear_the_clothes() {
    let t = "model a\nperson woman\nhair none\nwear trousers #2030c0\nwear top #c02020 arms=0.9";
    let m = clay::parse(t, None).expect("reads").posed();
    let bare = clay::parse("model a\nperson woman", None).expect("reads").posed();
    let v = voxel_clay::voxels::voxels(&m, 0.0156, true);
    let share = |f: &dyn Fn(glam::Vec3) -> bool| v.cells.iter().filter(|c| f(c.1.rgb)).count();
    let red = share(&|c| c.x > c.z * 2.0 && c.x > c.y * 2.5);
    let blue = share(&|c| c.z > c.x * 2.0);
    assert!(red > 1000 && blue > 1000, "{red} red and {blue} blue of {}", v.cells.len());
    // A picture's faces too, moved by the parts they are on.
    let (a, b) = (
        voxel_clay::mesh(&m, Default::default()),
        voxel_clay::mesh(&bare, Default::default()),
    );
    assert!(a.faces.len() > b.faces.len() + 1000);
}

#[test]
fn other_shapes_are_worn_on_the_same_joints() {
    let t = "model a\noutput smooth\nperson man\nwear trousers #333\nto head\ncyl r=0.13 height=0.1 at=0,0.2,0 color=#aa2020";
    let m = clay::parse(t, None).expect("reads");
    let (p, worn) = clay::dressed(&m).expect("makes").expect("a person");
    let mut made = voxel_api::people::make(&p).expect("a body");
    let n = made.meshes.len();
    made.wear(&voxel_api::people::mould::Mould::read(&worn.expect("a hat")).expect("reads"));
    assert!(made.meshes.len() > n);
    let head = made.figure.find("head").expect("a head") as u8;
    let hat = &made.meshes[n].is;
    assert!(hat.vertices.iter().all(|v| v.joint[0] == head), "the hat turns with the head");
    let top = made.meshes[0].is.vertices.iter().map(|v| v.at[1]).fold(f32::MIN, f32::max);
    assert!(hat.vertices.iter().all(|v| (v.at[1] - top).abs() < 0.3), "and sits there");
}

#[test]
fn a_saved_text_says_who_the_rig_shows() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").expect("a project");
    let write = |s: &mut Session, text: &str| {
        let b = clay::build(text, Default::default(), true).expect("builds");
        s.clay_save("amy", &b, 16, true).expect("saves")
    };
    let hat = "model amy\noutput smooth\nperson woman\nwear trousers #333\nwear top #a33\nto head\ncyl r=0.13 height=0.1 at=0,0.2,0 color=#aa2020";
    let out = write(&mut s, hat);
    assert_eq!(out.person.as_deref(), Some("assets/people/amy.json"));
    assert!(out.smooth.is_some(), "the hat");
    let rig = s.rig_get("amy").expect("a rig");
    assert_eq!(rig.smooth.as_deref(), Some("amy"));
    let p = s.person_get("amy").expect("a person");
    assert_eq!((p.wear.len(), p.clay.as_deref()), (2, Some("amy")));
    assert!(s.rig_person(&rig).expect("draws").is_some());

    // Without shapes there is no second file.
    let out = write(&mut s, "model amy\noutput smooth\nperson woman\nhair bob");
    assert!(out.smooth.is_none() && s.person_get("amy").expect("a person").clay.is_none());
    // A text that no longer says who it is shows the plain model again.
    write(&mut s, "model amy\noutput smooth\nperson woman");
    assert_eq!(s.rig_get("amy").expect("a rig").smooth.as_deref(), Some("clay/amy"));
    assert!(s.person_get("amy").is_err());
    // Someone chosen for the rig by hand stays.
    s.person_save("bea", &p).expect("saves");
    let mut rig = s.rig_get("amy").expect("a rig");
    rig.smooth = Some("bea".into());
    s.rig_save("amy", &rig).expect("saves");
    write(&mut s, "model amy\noutput smooth\nperson woman");
    assert_eq!(s.rig_get("amy").expect("a rig").smooth.as_deref(), Some("bea"));
}

#[test]
fn a_film_shows_who_the_text_says() {
    let d = tempfile::tempdir().expect("a folder");
    let put = |n: &str, t: &str| std::fs::write(d.path().join(n), t).expect("writes");
    put(
        "amy.clay",
        "model amy\noutput smooth\nperson woman\nwear trousers #333\nwear top #a33\nto head\ncyl r=0.13 height=0.1 at=0,0.2,0 color=#aa2020",
    );
    put("amy.kata", "at 0 stand\nat 1 stand: arm_r spread=90\n");
    put(
        "film.json",
        r#"{"seconds": 1, "fps": 10, "width": 64, "height": 64,
         "camera": {"fov": 45, "keys": [{"t": 0, "pos": [4, 1, 0], "look_at": [0, 1, 0]}]},
         "actors": [{"clay": "amy.clay", "motion": "amy.kata"}]}"#,
    );
    let mut set = voxel_api::film::Set::load(&d.path().join("film.json")).expect("loads");
    let w = set.scene(0.5).expect("draws");
    assert!(w.objects.is_empty());
    // Her body, and the hat on it.
    assert_eq!(w.people.len(), 1);
    assert!(w.people[0].meshes.len() > 1);
}

#[test]
fn voxels_unless_the_text_says_smooth() {
    let smooth = |t: &str| voxel_clay::parse(t).expect("reads").smooth;
    assert!(!smooth("person man\nwear trousers #333") && !smooth("body human height=1.75"));
    assert!(smooth("output smooth\nperson man") && smooth("output smooth\nball size=1"));
}

#[test]
fn new_clothes_say_what_is_wrong_with_them() {
    for (line, says) in [
        ("wear trousers #333333 cut=baggy", "tight, straight, wide"),
        ("wear belt #333333 cut=wide", "sleeves or legs"),
        ("wear trousers #333333 pockets=3", "0, 2 (in front), 4"),
        ("wear top #333333 pockets=3", "0, 1, 2"),
        ("wear top #333333 front=shut", "plain buttons zip open"),
        ("wear top #333333 front=buttons buttons=pale", "not a colour"),
        ("hair crop #111111 beard=wizard", "moustache goatee full"),
        ("hair crop #111111 beard=full beard_color=grey_", "not a colour"),
    ] {
        let e = fault(line);
        assert!(e.contains(says) && e.contains("line 3"), "{line}: {e}");
    }
}

/// The clothes and hair of a text, standing at rest.
fn outfit(lines: &str) -> std::sync::Arc<voxel_clay::body::Outfit> {
    let m = clay::parse(&format!("model a\nperson man height=1.8\nhair none\n{lines}"), None).expect("reads");
    m.body.expect("a body").outfit.expect("dressed")
}

/// Half the width of what is worn between two heights, one side.
fn wide(o: &voxel_clay::body::Outfit, low: f32, high: f32) -> f32 {
    let side = |p: &&glam::Vec3| p.y > low && p.y < high && p.z > 0.0;
    let (a, b) =
        o.at.iter()
            .filter(side)
            .fold((f32::MAX, 0.0f32), |(a, b), p| (a.min(p.z), b.max(p.z)));
    (b - a) * 0.5
}

#[test]
fn legs_end_as_wide_as_their_cut_says() {
    let shin = |cut: &str| wide(&outfit(&format!("wear trousers #333333{cut}")), 0.14, 0.20);
    let (tight, plain, straight, wide) = (shin(" cut=tight"), shin(""), shin(" cut=straight"), shin(" cut=1.2"));
    assert_eq!(plain, straight, "straight when nothing is said");
    assert!(tight < straight * 0.9 && straight < wide * 0.9, "{tight} {straight} {wide}");
}

#[test]
fn a_coat_is_one_cloth_down_to_where_it_ends() {
    let long = |low: f32| {
        let o = outfit(&format!("wear trousers #333333\nwear coat #aa2020 low={low}"));
        let coat = |i: &u32| o.paint[*i as usize].rgb.x > 0.4;
        let y = o.faces.iter().flatten().filter(|i| coat(i)).map(|i| o.at[*i as usize].y);
        y.fold(f32::MAX, f32::min)
    };
    let (hips, knees) = (long(0.10), long(0.45));
    assert!((hips - knees - 0.35).abs() < 0.02, "{hips} {knees}");
}

#[test]
fn nothing_shows_through_an_open_front_but_the_shirt() {
    let o = outfit("wear trousers #333333\nwear top #20a020\nwear jacket #aa2020 gap=0.12");
    let red = |i: usize| o.paint[i].rgb.x > 0.4;
    let ahead = o.at.iter().enumerate().filter(|(_, p)| p.x > 0.05 && p.y > 1.05 && p.y < 1.3);
    let near = ahead.filter(|(i, _)| red(*i)).map(|(_, p)| p.z.abs()).fold(f32::MAX, f32::min);
    assert!((0.03..0.08).contains(&near), "{near}");
}

#[test]
fn buttons_pockets_and_cuffs_are_pieces_of_their_own() {
    let cloth = |l: &&u32| **l != voxel_clay::body::FINE;
    let layers = |l: &str| outfit(l).layer.iter().filter(cloth).max().expect("cloth") + 1;
    let plain = layers("wear top #333333 arms=1");
    // Collar and cuffs.
    assert_eq!(layers("wear top #333333 arms=1 neck=collar"), plain + 2);
    // The strip and the buttons on it.
    assert_eq!(layers("wear top #333333 arms=1 front=buttons"), plain + 2);
    // Each has a patch, a flap and a button.
    assert_eq!(layers("wear top #333333 arms=1 pockets=2"), plain + 6);
}

#[test]
fn an_afro_is_a_ball_and_a_beard_goes_with_the_jaw() {
    let top = |hair: &str| {
        let m = clay::parse(&format!("model a\nperson man\nhair {hair} #111111\nwear none"), None).expect("reads");
        let o = m.body.expect("a body").outfit.expect("hair");
        o.at.iter().map(|p| p.y).fold(0.0, f32::max)
    };
    let more = top("afro length=0.1").max(0.0) - top("crop");
    assert!((0.04..0.12).contains(&more), "{more}");
    let p = person("model a\nperson man\nhair none beard=full\nwear trousers #333333");
    let made = voxel_api::people::make(&p).expect("a man");
    let jaw = made.figure.find("jaw").expect("a jaw") as u8;
    let beard = made.meshes[0].is.parts.last().expect("a beard");
    let on = beard.levels[0].iter().flatten().filter(|i| {
        let v = &made.meshes[0].is.vertices[**i as usize];
        (0..4).any(|k| v.joint[k] == jaw && v.weight[k] > 60)
    });
    assert!(on.count() * 3 > beard.levels[0].len(), "it opens with the mouth");
}

#[test]
fn hard_pieces_and_prints_say_what_is_wrong_with_them() {
    for (line, says) in [
        ("wear plate #99a", "a plate where?"),
        ("wear plate knees #99a", "cannot be on 'knees'"),
        ("wear plate chest chest #99a", "there twice"),
        ("wear plate chest #99a pockets=2", "plate has no 'pockets'"),
        ("wear plate chest #zzz", "not a colour"),
        ("wear helmet #99a face=beak", "open nasal cheeks closed"),
        ("wear gloves #421 edge=0.004", "gloves has no 'edge'"),
        ("wear top #eee wavy=#a00", "wavy"),
        ("wear top #eee striped", "striped"),
        ("wear top #eee stripes=reddish", "not a colour"),
        ("wear top #eee stripes=#a00 check=#00a", "one pattern"),
        ("wear top #eee every=0.05", "about a pattern"),
        ("wear top #eee check=#a00 run=up", "run is for stripes"),
        ("wear boots #321 stripes=#a00", "cloth"),
    ] {
        let e = fault(line);
        assert!(e.contains(says) && e.contains("line 3"), "{line}: {e}");
    }
}

/// Clothes by the colour they have, and how many faces each has.
fn dyes(o: &voxel_clay::body::Outfit) -> std::collections::BTreeMap<[u8; 3], usize> {
    let mut n = std::collections::BTreeMap::new();
    for c in &o.paint {
        *n.entry(c.rgb.to_array().map(|v| (v * 255.0).round() as u8)).or_insert(0) += 1;
    }
    n
}

#[test]
fn a_print_is_two_colours_and_a_check_a_third_where_they_cross() {
    let of = |print: &str| dyes(&outfit(&format!("wear top #ffffff creases=0{print}")));
    let (plain, striped, check) = (of(""), of(" stripes=#ff0000"), of(" check=#ff0000"));
    assert!(!plain.contains_key(&[255, 0, 0]) && striped.contains_key(&[255, 0, 0]));
    assert_eq!(striped.len(), plain.len() + 1);
    assert_eq!(check.len(), plain.len() + 2);
    // A colour with stripes gives them to the cloth.
    let m = clay::parse(
        "model a\nperson man\ncolor sail #ffffff stripes=#0000ff every=0.08\nwear top sail",
        None,
    )
    .expect("reads");
    assert!(dyes(m.body.as_ref().expect("a body").outfit.as_ref().expect("dressed")).contains_key(&[0, 0, 255]));
}

#[test]
fn plates_lie_outside_the_shirt_and_fit_who_wears_them() {
    for who in ["man", "woman heavy", "man strong height=2.0"] {
        let t = format!("model a\nperson {who}\nhair none\nwear top #ff0000\nwear plate chest #0000ff");
        let m = clay::parse(&t, None).expect("reads");
        let o = m.body.expect("a body").outfit.expect("dressed");
        // Straight ahead, over the breast: metal in front, cloth behind it.
        let blue = |i: usize| o.paint[i].rgb.z > 0.5 && o.paint[i].rgb.x < 0.1;
        let red = |i: usize| o.paint[i].rgb.x > 0.5 && o.paint[i].rgb.z < 0.1;
        let plate: Vec<f32> = (0..o.at.len()).filter(|i| blue(*i)).map(|i| o.at[i].y).collect();
        let mid = (plate.iter().fold(f32::MAX, |a, b| a.min(*b)) + plate.iter().fold(0.0f32, |a, b| a.max(*b))) * 0.5;
        let front = |metal: bool| {
            let mine = (0..o.at.len()).filter(|i| if metal { blue(*i) } else { red(*i) });
            let near = mine.map(|i| o.at[i]).filter(|p| (p.y - mid).abs() < 0.03 && p.z.abs() < 0.03);
            near.fold(f32::MIN, |a, p| a.max(p.x))
        };
        let gap = front(true) - front(false);
        assert!((0.002..0.05).contains(&gap), "{who}: {gap}");
    }
}

#[test]
fn one_line_makes_a_plate_for_each_place() {
    let p = person("model a\nperson man\nwear top #eee\nwear plate chest shoulders shins #99a\nwear helmet #99a face=closed");
    let on: Vec<String> = p.wear.iter().filter_map(|w| w.on).map(|o| format!("{o:?}")).collect();
    assert_eq!((p.wear.len(), on.join(" ").as_str()), (5, "Chest Shoulders Shins"));
}

#[test]
fn a_hand_and_dreads_are_in_the_file_too() {
    let p = person("model a\nperson man smile\nhair dreads length=0.4\nhand_r point thumb=0");
    let j = serde_json::to_value(&p).expect("json");
    assert_eq!((j["hair"].as_str(), j["hand_r"].as_str()), (Some("dreads"), Some("point thumb=0")));
    assert!(p.hand_l.is_none());
    let of = |hair: &str| {
        let m = clay::parse(&format!("model a\nperson man\nhair {hair}"), None).expect("reads");
        m.body.expect("a body").outfit.expect("dressed").at.len()
    };
    assert!(of("dreads") > of("none") + 5000);
}

#[test]
fn a_dressed_bust_is_only_the_top() {
    let of = |w: &str| {
        let m = clay::parse(
            &format!("model a\nperson man{w}\nhair crop\nwear top #eee\nwear trousers #333"),
            None,
        )
        .expect("reads");
        let o = m.body.expect("a body").outfit.expect("dressed");
        let used: std::collections::BTreeSet<u32> = o.faces.iter().flatten().copied().collect();
        let y = used.iter().map(|i| o.at[*i as usize].y);
        (y.clone().fold(f32::MAX, f32::min), y.fold(f32::MIN, f32::max))
    };
    let (low, high) = of(" bust");
    assert!(low.abs() < 0.02 && (0.4..0.75).contains(&high), "{low} {high}");
    assert!(of("").1 > 1.6);
}

/// Colours by part of a dressed person cut for a rig: how many voxels are
/// mostly red, green and blue.
fn by_part(text: &str) -> std::collections::HashMap<String, [usize; 3]> {
    let m = clay::parse(text, None).expect("reads");
    let v = voxel_clay::voxels::voxels_in(&m, 0.0078125, true, &[], true);
    let mut out = std::collections::HashMap::new();
    for (_, c, part) in v.cells.iter().chain(&v.under) {
        let n: &mut [usize; 3] = out.entry(m.parts[*part as usize].name.clone()).or_default();
        n[c.rgb.max_position()] += 1;
    }
    out
}

#[test]
fn a_bent_joint_shows_cloth_and_a_garment_ends_in_one_line() {
    // Skin is green, the shirt red, the trousers blue.
    let who = "person man athletic\nskin #10d010\nhair none\nwear top #d01010 arms=1";
    let n = by_part(&format!("model a\n{who}\nwear trousers #1010d0"));
    for (part, own) in [
        ("spine", 0),
        ("arm_l", 0),
        ("elbow_r", 0),
        ("leg_l", 2),
        ("leg_r", 2),
        ("knee_l", 2),
    ] {
        let c = n[part];
        let all: usize = c.iter().sum();
        assert!(c[1] * 50 < all, "{part} shows skin where it bends: {c:?}");
        assert!(c[own] * 100 > all * 97, "{part} mixes two garments: {c:?}");
    }
    // What is bare stays bare.
    let short = by_part("model a\nperson man athletic\nskin #10d010\nhair none\nwear top #d01010 arms=0.3\nwear trousers #1010d0 legs=0.4");
    for part in ["hand_l", "elbow_l", "knee_r"] {
        let c = short[part];
        assert!(c[1] * 10 > c.iter().sum::<usize>() * 7, "{part} is not bare: {c:?}");
    }
    // Legs under a skirt are legs.
    let skirt = by_part("model a\nperson woman\nskin #10d010\nhair none\nwear dress #d01010");
    assert!(skirt["knee_l"][1] > 0);
}
