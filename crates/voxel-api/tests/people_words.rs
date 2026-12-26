//! What a text says of faces, hair, clothes and how somebody stands.

use std::sync::Arc;

use glam::Vec3;
use voxel_api::people::text;
use voxel_api::session::clay;
use voxel_clay::body::{FINE, Outfit};
use voxel_clay::report::report;
use voxel_clay::{Model, mesh};

fn read(lines: &str) -> Model {
    clay::parse(&format!("model a\n{lines}"), None).unwrap_or_else(|e| panic!("{lines}: {e}"))
}

/// What is wrong with a line, the third of its text.
fn fault(line: &str) -> String {
    let t = format!("model a\nperson woman\n{line}");
    match voxel_clay::parse(&t) {
        Ok(m) => text::person(&m).err().unwrap_or_else(|| panic!("{line} is taken")),
        Err(e) => e.to_string(),
    }
}

fn outfit(lines: &str) -> Arc<Outfit> {
    read(lines).body.expect("a body").outfit.expect("dressed")
}

/// Corners of what is worn, as it stands.
fn stands(m: &Model) -> Vec<Vec3> {
    let b = m.body.as_ref().expect("a body");
    b.outfit.as_ref().expect("dressed").posed(&b.moves(m)).0
}

fn joint(m: &Model, name: &str) -> Vec3 {
    let p = m.parts.iter().find(|p| p.name == name);
    p.unwrap_or_else(|| panic!("no {name}")).joint()
}

fn problems(m: &Model, kind: &str) -> Vec<(usize, String)> {
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&mesh(m, Default::default()), &names, Some(m));
    let of = r.problems.iter().filter(|p| p.kind == kind);
    of.map(|p| (p.line, p.text.clone())).collect()
}

#[test]
fn mistakes_name_their_line_and_what_would_do() {
    for (line, says) in [
        ("skin #d0a080 blush=2", "blush is 0 to 1"),
        ("skin #d0a080 lips=red_", "not a colour"),
        ("skin #d0a080 glitter=1", "lashes= liner="),
        ("hair bob #201010 parting=up", "left, middle or right"),
        ("hair bob #201010 fringe=3", "fringe is 0 to 1"),
        ("hair bob #201010 wave=-1", "wave is 0 to 1"),
        ("wear dress", "needs a colour"),
        ("wear dress #803030 length=tiny", "short, knee, calf, ankle"),
        ("wear dress #803030 length=3", "0.3 to 1.4"),
        ("wear dress #803030 flare=2", "0 to 0.6"),
        ("wear dress #803030 folds=90", "0 to 40"),
        ("wear dress #803030 ragged=2", "0 to 1"),
        ("wear top #803030 flare=0.1", "a dress, or a skirt"),
        ("wear skirt #803030 flare=0.1 pleats=9", "a dress, or a skirt without"),
        ("wear heels #803030 high=0.5", "0 to 0.12"),
        ("wear flats #803030 high=0.05", "flats has no 'high'"),
        ("wear shoes #803030 high=0.05", "heels, boots and sandals"),
        ("wear coat #803030 seams=#ffffff", "a top, trousers or a jumpsuit"),
        ("wear hood #803030 neck=vee", "hood has no 'neck'"),
        (
            "pose dance",
            "relaxed walk ready lunge heroic strike crouch kneel cheer folded on_hip",
        ),
        ("reach hand_r", "reach where?"),
        ("reach at=1,1,0", "hand"),
        ("aim hand_r", "aim at what place?"),
        ("aim hand_r at=1,1,0 with=side", "with=top or with=front"),
        ("grab hand_l", "grab what, with which hand?"),
        ("grab broom with hand_l", "no part 'broom'"),
    ] {
        let e = fault(line);
        assert!(e.contains(says) && e.contains("line 3"), "{line}: {e}");
    }
    let twice = voxel_clay::parse("model a\nperson man\nreach hand_l at=0.3,1,0\naim hand_l at=1,1,0").expect_err("twice");
    assert!(
        twice.to_string().contains("line 4") && twice.to_string().contains("somewhere already"),
        "{twice}"
    );
}

#[test]
fn a_dress_ends_where_its_length_says() {
    let hem = |l: &str| {
        let m = read(&format!("person woman\nhair none\nwear dress #aa2020 {l}"));
        stands(&m).iter().map(|p| p.y).fold(f32::MAX, f32::min)
    };
    let (short, knee, calf, ankle) = (hem("length=short"), hem(""), hem("length=calf"), hem("length=ankle"));
    assert_eq!(knee, hem("length=knee"), "to the knee when nothing is said");
    let hips = joint(&read("person woman"), "hips").y;
    for (is, share) in [(short, 0.66), (knee, 0.50), (calf, 0.30), (ankle, 0.09)] {
        assert!((is - hips * share).abs() < 0.025, "{is} for {}", hips * share);
    }
    let by = hem("length=0.5") - hem("length=0.8");
    assert!((by - 0.3).abs() < 0.02, "metres: {by}");
}

#[test]
fn flare_and_folds_shape_the_hem_and_ragged_tears_it() {
    let out = |l: &str| outfit(&format!("person woman\nhair none\nwear skirt #aa2020 length=calf {l}"));
    let wide = |o: &Outfit| o.at.iter().map(|p| p.z).fold(0.0, f32::max);
    let (narrow, broad) = (wide(&out("flare=0 folds=0")), wide(&out("flare=0.3 folds=0")));
    assert!((0.15..0.35).contains(&(broad - narrow)), "{narrow} {broad}");
    assert!(wide(&out("flare=0.3 folds=12")) > broad + 0.01);
    let area = |o: &Outfit| {
        let of = o.faces.iter().map(|t| t.map(|i| o.at[i as usize]));
        of.map(|p| (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5).sum::<f32>()
    };
    let (whole, torn) = (area(&out("folds=0")), area(&out("folds=0 ragged=1")));
    assert!(torn < whole * 0.97 && torn > whole * 0.5, "{torn} of {whole}");
}

#[test]
fn a_skirt_stays_clear_of_the_legs_in_every_pose() {
    for pose in ["relaxed", "walk", "ready", "lunge"] {
        let m = read(&format!(
            "person woman\nhair none\nwear skirt #aa2020 length=calf flare=0.15\npose {pose}"
        ))
        .posed();
        let b = m.body.as_ref().expect("a body");
        let cloth = b.cloth(&m).expect("clothes");
        let at = b.figure.posed(&b.moves(&m)).0;
        let own = |i: usize| b.figure.joints[b.figure.joint[i][0] as usize].name.starts_with("leg");
        let skin = b.figure.part("tights").expect("tights");
        let legs: std::collections::BTreeSet<usize> = skin.levels[0].iter().flatten().map(|i| *i as usize).filter(|i| own(*i)).collect();
        let through = legs
            .iter()
            .filter(|i| cloth.over(0, at[**i], 0.03).is_some_and(|o| o.0 > 0.004))
            .count();
        assert!(through * 100 < legs.len(), "{pose}: {through} of {}", legs.len());
    }
}

#[test]
fn heels_lift_the_body_and_the_toes_stay_on_the_floor() {
    let stand = |l: &str| read(&format!("person woman\n{l}"));
    let (flat, high) = (stand("wear flats #aa2020"), stand("wear heels #aa2020 high=0.08"));
    let up = |n: &str| joint(&high, n).y - joint(&flat, n).y;
    assert!((0.04..0.08).contains(&up("foot_r")), "{}", up("foot_r"));
    assert!((up("head") - up("foot_r")).abs() < 1e-3, "all above goes with the ankle");
    assert!(up("toe_r").abs() < 0.012, "{}", up("toe_r"));
    let low = high
        .body
        .as_ref()
        .expect("a body")
        .figure
        .at
        .iter()
        .map(|p| p.y)
        .fold(f32::MAX, f32::min);
    assert!(low.abs() < 0.006, "{low}");
    // As much as the word on the person's own line.
    let word = stand("wear flats #aa2020").parts.len();
    assert_eq!(word, flat.parts.len());
    let own = read("person woman heels=0.08");
    assert!((joint(&own, "head").y - joint(&high, "head").y).abs() < 1e-4);
}

#[test]
fn seams_are_too_fine_for_voxels_and_panels_are_not() {
    let suit = |l: &str| {
        outfit(&format!(
            "person woman\nhair none\nwear jumpsuit #202020 cut=tight front=plain neck=high loose=0.004 {l}"
        ))
    };
    let count = |o: &Outfit, f: &dyn Fn(u32, Vec3) -> bool| {
        let of = o.faces.iter().zip(&o.layer);
        of.filter(|(t, l)| f(**l, o.paint[t[0] as usize].rgb)).count()
    };
    let o = suit("seams=#00ff00 panels=#ff0000");
    assert!(count(&o, &|l, c| c.y > 0.9 && c.x < 0.1 && l == FINE) > 100);
    assert_eq!(count(&o, &|l, c| c.y > 0.9 && c.x < 0.1 && l != FINE), 0);
    assert!(count(&o, &|l, c| c.x > 0.9 && c.y < 0.1 && l < o.cloth) > 100);
}

#[test]
fn a_hood_hides_the_hair_under_it() {
    let dark = |l: &str| {
        let o = outfit(&format!("person woman\nhair crop #ff0000\n{l}"));
        let of = o.faces.iter().zip(&o.layer).filter(|(_, l)| **l >= o.cloth && **l != FINE);
        of.filter(|(t, _)| o.at[t[0] as usize].x < 0.0).count()
    };
    let (free, under) = (dark("wear top #202020"), dark("wear top #202020\nwear hood #202020"));
    assert!(free > 500 && under == 0, "{free} {under}");
}

#[test]
fn hair_parts_and_hangs_as_long_as_it_says() {
    let hair = |l: &str| {
        let o = outfit(&format!("person woman\nwear dress #202020\nhair long #ff0000 {l}"));
        let m = read("person woman");
        let f = &m.body.as_ref().expect("a body").figure;
        let rest = f.pose(|_| glam::Quat::IDENTITY, Vec3::ZERO);
        let at = o.posed(&rest).0;
        let of = o.faces.iter().zip(&o.layer).filter(|(_, l)| **l >= o.cloth && **l != FINE);
        let all: Vec<Vec3> = of.map(|(t, _)| at[t[0] as usize]).collect();
        all
    };
    let end = |l: &str| hair(l).iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let by = end("length=0.2") - end("length=0.4");
    assert!((0.13..0.27).contains(&by), "{by}");
    assert_ne!(hair("parting=left"), hair("parting=right"));
    // A fringe is hair before the forehead.
    let m = read("person woman");
    let (eye, front) = (joint(&m, "eye_r"), |l: &str| {
        let on = |p: &&Vec3| p.z.abs() < 0.03 && p.y > joint(&m, "eye_r").y + 0.02 && p.y < joint(&m, "eye_r").y + 0.05 && p.x > 0.05;
        hair(l).iter().filter(on).count()
    });
    assert!(eye.y > 1.4);
    assert!(front("fringe=1") > front("fringe=0") + 20);
}

#[test]
fn a_softer_face_has_a_smaller_chin() {
    let wide = |w: &str| {
        let m = read(&format!("person {w}"));
        let (b, head) = (m.body.as_ref().expect("a body"), joint(&m, "head").y);
        let jaw = b.figure.at.iter().filter(|p| p.x > 0.06 && (p.y - head).abs() < 0.02);
        jaw.map(|p| p.z).fold(0.0, f32::max)
    };
    assert_eq!(wide("woman"), wide("woman soft=1"), "a woman's when nothing is said");
    assert_eq!(wide("man"), wide("man soft=0"));
    assert!(wide("woman soft=1") < wide("woman soft=0"));
}

#[test]
fn pose_words_keep_the_feet_on_the_floor() {
    for word in [
        "relaxed",
        "relaxed side=left",
        "walk",
        "ready",
        "lunge side=right",
        "folded",
        "heroic",
        "strike",
        "crouch",
        "kneel",
        "cheer",
        "on_hip",
    ] {
        let m = read(&format!("person woman\npose {word}")).posed();
        let b = m.body.as_ref().expect("a body");
        let low = b.figure.posed(&b.moves(&m)).0.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        assert!(low.abs() < 0.025, "{word}: {low}");
    }
}

#[test]
fn a_line_of_its_own_wins_over_the_word() {
    let head = |l: &str| {
        let m = read(&format!("person man\n{l}")).posed();
        let h = m.parts.iter().find(|p| p.name == "head").expect("a head");
        let c = m.parts.iter().find(|p| p.name == "neck").expect("a neck");
        Vec3::from((c.frame.inverse() * h.frame).matrix3.x_axis)
    };
    let own = head("pose head twist=40");
    for t in ["pose ready\npose head twist=40", "pose head twist=40\npose ready"] {
        assert!((head(t) - own).length() < 1e-4, "{t}");
    }
}

#[test]
fn hands_come_to_where_they_reach_aim_and_grab() {
    let stick = "part stick in hand_r\n  cyl r=0.012 height=0.9 at=0,0.2,0";
    let place = |m: &Model, n: &str| m.parts.iter().find(|p| p.stem == n).expect("a part").frame;
    let m = read(&format!("person man\n{stick}\nreach hand_r at=0.35,1.2,0.1 up=up")).posed();
    let f = place(&m, "stick");
    let is = Vec3::from(f.translation);
    assert!(is.distance(Vec3::new(0.35, 1.2, 0.1)) < 0.012, "{is}");
    assert!(Vec3::from(f.matrix3.y_axis).y > 0.99);
    assert!(m.notes.is_empty(), "{:?}", m.notes);

    let to = Vec3::new(3.0, 1.0, 0.5);
    let m = read(&format!("person man\n{stick}\npose lunge\naim hand_r at=3,1,0.5")).posed();
    let f = place(&m, "stick");
    let way = (to - Vec3::from(f.translation)).normalize();
    assert!(Vec3::from(f.matrix3.y_axis).normalize().dot(way) > 0.999);

    let m = read(&format!(
        "person man\n{stick}\nreach hand_r at=0.33,1.2,0.05\ngrab stick with hand_l at=0,-0.12,0"
    ))
    .posed();
    let at = place(&m, "stick").transform_point3(Vec3::new(0.0, -0.12, 0.0));
    let far = joint(&m, "hand_l").distance(at);
    assert!((0.04..0.13).contains(&far), "the wrist is a palm away: {far}");

    let m = read("person man\nreach hand_r at=3,1,0");
    assert!(
        m.notes
            .iter()
            .any(|n| n.contains("line 3") && n.contains("hand_r does not get there")),
        "{:?}",
        m.notes
    );
}

#[test]
fn paint_and_badges_lie_on_the_cloth() {
    let lines = "person man\ncolor gold #ffd000\nwear top #203080\n";
    let m = read(&format!(
        "{lines}to chest\n  paint box at=0.12,0.05,0 size=0.2,0.06,0.06 color=gold"
    ));
    let gold = |m: &Model| {
        let w = m.body.as_ref().expect("a body").worn(m, false).expect("clothes");
        w.paint.iter().filter(|p| p.rgb.x > 0.9 && p.rgb.z < 0.1).count()
    };
    assert!(gold(&m) > 50, "{}", gold(&m));
    // On a head it is not for hats.
    let hat = read("person man\nhair none\ncolor gold #ffd000\nwear hood #203080\nto head\n  paint box size=0.6 color=gold");
    assert_eq!(gold(&hat), 0);

    let badge = |x: f32, cling: &str| {
        let m = read(&format!(
            "{lines}part badge on chest {cling} at={x},0.08,-0.09\n  cyl r=0.03 height=0.01 turn=90,0,0 color=gold"
        ));
        let all = mesh(&m, Default::default());
        let id = m.parts.iter().position(|p| p.name == "badge").expect("a badge") as u32;
        let cloth = m.body.as_ref().expect("a body").cloth(&m).expect("clothes");
        let of: Vec<u32> = all.faces.iter().zip(&all.part).filter(|f| *f.1 == id).flat_map(|f| *f.0).collect();
        of.iter()
            .filter_map(|i| cloth.over(0, all.at[*i as usize], 0.05))
            .map(|o| o.0)
            .fold(f32::MAX, f32::min)
    };
    assert!(badge(0.125, "") < -0.01, "sunk in the shirt");
    assert!(badge(0.125, "cling") > -0.001, "{}", badge(0.125, "cling"));
}

#[test]
fn cloth_that_cuts_through_plates_is_told() {
    let clothes = "person man\nwear trousers #303030\nwear top #203080\n";
    let pad = |x: f32| {
        problems(
            &read(&format!(
                "{clothes}part pad on leg_r\n  box at={x},-0.2,0 size=0.05,0.2,0.12 round=0.02 color=#ffd000"
            )),
            "under cloth",
        )
    };
    let cut = pad(0.115);
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert!(cut[0].0 == 6 && cut[0].1.contains("cuts through 'pad"), "{cut:?}");
    assert!(pad(0.17).is_empty(), "{:?}", pad(0.17));

    // A skirt that lies half over the thigh plates that are worn over it.
    let plate = "wear plate thighs #90a0b0 loose=0.006";
    let knight = |a: &str, b: &str| {
        problems(
            &read(&format!(
                "person man strong\nwear trousers #303030 cut=tight\n{a}\n{b}\npose relaxed side=left"
            )),
            "under cloth",
        )
    };
    let cut = knight("wear skirt #303030 length=0.42 flare=0.06 folds=14", plate);
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert!(cut[0].0 == 5 && cut[0].1.contains("plate on the thighs"), "{cut:?}");
    // Put on after the plates it hangs over them, which is no fault.
    let over = knight(plate, "wear skirt #303030 length=0.42 flare=0.06 folds=14");
    assert!(over.is_empty(), "{over:?}");
    let none = knight("wear belt #503020", plate);
    assert!(none.is_empty(), "{none:?}");
}

/// How many corners of each colour there are.
fn dyes(o: &Outfit) -> std::collections::BTreeMap<[u8; 3], usize> {
    let mut n = std::collections::BTreeMap::new();
    for c in &o.paint {
        *n.entry(c.rgb.to_array().map(|v| (v * 255.0).round() as u8)).or_insert(0) += 1;
    }
    n
}

#[test]
fn camouflage_has_all_its_colours_in_fair_shares() {
    let bare = "person man\nhair none\nwear trousers #101010 creases=0\n";
    let of = |line: &str| {
        dyes(&outfit(&format!(
            "{bare}wear jacket #ff0000 front=plain neck=round pockets=0 creases=0 {line}"
        )))
    };
    for line in ["camo=#00ff00,#0000ff,#ff00ff", "camo=#00ff00,#0000ff,#ff00ff pixels=0.015"] {
        let all = of(line);
        let four = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 0, 255]].map(|c| all.get(&c).copied().unwrap_or(0));
        let sum: usize = four.iter().sum();
        assert!(four.iter().all(|n| *n * 20 > sum), "{line}: {four:?}");
    }
    assert!(!of("").contains_key(&[0, 255, 0]));
    // One with a name brings its colours, also that of the cloth.
    assert!(dyes(&outfit(&format!("{bare}wear jacket camo=desert creases=0"))).len() >= 5);
    for (line, says) in [
        ("wear jacket #ff0000 camo=pink", "there is no camo 'pink'"),
        ("wear jacket #ff0000 pixels=0.01", "about a pattern"),
        ("wear jacket #ff0000 pouches=2", "a vest or a belt"),
        ("wear vest #ff0000 length=1", "vest"),
        ("wear cape", "needs a colour"),
    ] {
        let e = fault(line);
        assert!(e.contains(says) && e.contains("line 3"), "{line}: {e}");
    }
}

#[test]
fn cloth_folds_where_the_pose_bends_it_and_not_at_all_when_told() {
    let made = |rest: &str| {
        outfit(&format!(
            "person man\nhair none\nwear jacket #808080 front=plain neck=round pockets=0 {rest}"
        ))
    };
    let shades = |o: &Outfit| {
        let grey = o.paint.iter().filter(|c| (c.rgb.x - c.rgb.z).abs() < 0.004);
        let all: std::collections::BTreeSet<u8> = grey.map(|c| (c.rgb.y * 255.0) as u8).collect();
        all.len()
    };
    let (flat, still, bent) = (made("creases=0"), made(""), made("\npose elbow_r bend=100"));
    assert!(shades(&flat) < 8 && shades(&still) > 24, "{} {}", shades(&flat), shades(&still));
    // The right sleeve folds more, nothing else changes.
    assert_eq!(still.at.len(), bent.at.len());
    let moved: Vec<Vec3> = (0..still.at.len())
        .filter(|i| still.at[*i].distance(bent.at[*i]) > 0.002)
        .map(|i| still.at[i])
        .collect();
    assert!(moved.len() > 100 && moved.iter().all(|p| p.z > 0.15), "{}", moved.len());
}

#[test]
fn a_cape_hangs_as_long_as_it_is_told() {
    let low = |length: f32| {
        let m = read(&format!("person man height=1.8\nhair none\nwear cape #ff0000 length={length}"));
        let o = m.body.as_ref().and_then(|b| b.outfit.clone()).expect("dressed");
        let red = |i: &usize| o.paint[*i].rgb.x > 5.0 * o.paint[*i].rgb.y + 0.05;
        let at = stands(&m);
        (0..at.len()).filter(red).map(|i| at[i].y).fold(f32::MAX, f32::min)
    };
    let by = low(0.6) - low(1.0);
    assert!((by - 0.4).abs() < 0.03, "{by}");
}

#[test]
fn a_rider_sits_astride_with_the_hands_before_the_belly() {
    let m = read("person man height=1.8\npose ride").posed();
    let (hips, hand) = (joint(&m, "hips"), joint(&m, "hand_r"));
    let (l, r) = (joint(&m, "knee_l"), joint(&m, "knee_r"));
    assert!(r.z - l.z > 0.45 && r.x > hips.x + 0.2, "{l} {r} {hips}");
    assert!(hand.x > hips.x + 0.2 && (hand.y - hips.y).abs() < 0.3, "{hand} {hips}");
}

#[test]
fn no_hair_comes_out_of_a_helmet_over_the_brow() {
    let m = read("person man\nhair crop #00ff00\nwear top #202020\nwear helmet #404040 face=combat");
    let (o, eye) = (m.body.as_ref().and_then(|b| b.outfit.clone()).expect("dressed"), joint(&m, "eye_r"));
    let at = stands(&m);
    // Of the hair and not the brows, which are thin and lower.
    let hair = |i: &usize| o.paint[*i].rgb.y > 0.2 && o.paint[*i].rgb.x < 0.05;
    let out = (0..at.len())
        .filter(hair)
        .filter(|i| at[*i].x > eye.x - 0.02 && at[*i].y > eye.y + 0.035 && at[*i].z.abs() < 0.04);
    assert_eq!(out.count(), 0);
}

#[test]
fn in_voxels_a_shoe_stands_on_one_row_of_sole_and_the_face_is_free() {
    let cell = 0.026;
    let m = read(
        "output voxels\nperson woman height=1.68\nskin #e0b090\nhair long #ffe000 length=0.5\nwear dress #0000ff length=knee\nwear flats #ff0000",
    );
    let v = voxel_clay::voxels::voxels(&m, cell, false);
    let low = v.cells.iter().map(|c| c.0.y).min().expect("cells");
    let rows = |k: i32, f: &dyn Fn(Vec3) -> bool| v.cells.iter().filter(|c| c.0.y == low + k).filter(|c| f(c.1.rgb)).count();
    let (dark, red) = (|c: Vec3| c.max_element() < 0.3, |c: Vec3| c.x > 0.3 && c.y < 0.2);
    let ground: Vec<_> = v
        .cells
        .iter()
        .filter(|c| c.0.y == low && !dark(c.1.rgb))
        .map(|c| (c.0, c.1.rgb))
        .collect();
    assert!(ground.is_empty(), "only sole on the ground: {ground:?}");
    assert!(rows(0, &dark) > 20 && rows(1, &red) > 20, "{} {}", rows(0, &dark), rows(1, &red));
    assert_eq!(rows(1, &dark), 0);
    // Seen from the front, at the height of the nose: four cells of skin.
    let eye = joint(&m, "eye_r");
    let y = ((eye.y - 0.03) / cell).floor() as i32;
    let at = |c: glam::IVec3| (v.origin / cell).round().as_ivec3() + c;
    let mut front = std::collections::BTreeMap::new();
    for c in v.cells.iter().filter(|c| at(c.0).y == y) {
        let p = at(c.0);
        let e = front.entry(p.z).or_insert((p.x, c.1.rgb));
        if p.x > e.0 {
            *e = (p.x, c.1.rgb);
        }
    }
    let skin = front.values().filter(|c| c.1.z > 0.3).count();
    assert!(skin >= 4, "{front:?}");
}
