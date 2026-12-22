//! The language from text to verdict, and recordings from file to text.

use voxel_kata::{Body, Motion, bvh, change, compare::compare, eyes, matcher, moves, parse};

fn made(source: &str) -> Motion {
    parse(source).unwrap_or_else(|e| panic!("{source}\n{e:?}")).motion(60.0)
}

fn ready(name: &str) -> Motion {
    made(moves::source(name).unwrap_or_else(|| panic!("no move {name}")))
}

#[test]
fn every_move_that_comes_with_it_is_good() {
    for (name, _, source) in moves::MOVES {
        let kata = parse(source).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let seen = eyes::look(&kata.motion(60.0), kata.meant.as_ref().map(|m| m.what.as_str()));
        assert!(seen.scores.overall >= 8.0, "{name}: {}", seen.verdict);
        assert!(!seen.timeline.is_empty() && !seen.figures.is_empty());
    }
}

#[test]
fn moves_are_recognised() {
    for (name, what) in [
        ("walk", "walk"),
        ("run", "run"),
        ("front_kick", "kick"),
        ("roundhouse", "kick"),
        ("punches", "punch"),
        ("back_somersault", "backflip"),
        ("backflip", "backflip"),
        ("front_flip", "front flip"),
        ("cartwheel", "cartwheel"),
        ("jump", "jump"),
        ("dance", "dance"),
        ("idle", "stand and wait"),
    ] {
        let seen = eyes::look(&ready(name), None);
        assert_eq!(seen.looks_like[0].what, what, "{name}: {:?}", seen.looks_like);
    }
}

#[test]
fn the_same_number_means_the_same_left_and_right() {
    let m = made("pose a: arms swing=40 spread=30 twist=20; elbows bend=50; legs swing=30 spread=15; knees bend=60\nat 0 a\nat 1 a");
    let p = m.placed(0);
    let at = |n: &str| p.at[m.body.index(n).unwrap()];
    for (l, r) in [("hand_l", "hand_r"), ("foot_l", "foot_r"), ("knee_l", "knee_r")] {
        let (l, r) = (at(l), at(r));
        assert!(
            (l.x - r.x).abs() < 1e-9 && (l.y - r.y).abs() < 1e-9 && (l.z + r.z).abs() < 1e-9,
            "{l} {r}"
        );
    }
    assert!(at("hand_r").x > 0.2 && at("hand_r").z > 0.2, "forward and out: {}", at("hand_r"));
}

#[test]
fn a_hand_goes_where_it_is_told() {
    let m = made("pose a: hand_r at=0.4,1.3,0.1; foot_l at=0.25,0,-0.12; foot_r at=-0.1,0,0.12\nat 0 a\nat 0.5 a");
    let p = m.placed(10);
    let hand = p.at[m.body.index("hand_r").unwrap()];
    assert!(hand.distance(glam::DVec3::new(0.4, 1.3, 0.1)) < 0.01, "{hand}");
    assert!(p.end(&m.body, m.body.index("toe_l").unwrap()).y.abs() < 0.02);
}

#[test]
fn a_jump_falls_as_things_fall() {
    let source = |air: &str| {
        format!(
            "pose dip: legs swing=50; knees bend=80; feet point=-30; arms swing=-30\npose up: feet point=30; arms swing=150\nat 0 dip\nat 0.25 up\nat 0.75 up\nat 1 dip\n{air}"
        )
    };
    let seen = eyes::look(&made(&source("air 0.25-0.75")), Some("jump"));
    assert!((0.18..0.33).contains(&seen.facts.jump_height), "{:?}", seen.facts);
    assert!(!seen.problems.iter().any(|p| p.kind == "floating"), "{:?}", seen.problems);
    // Without it nothing leaves the floor, and the job is not done.
    let seen = eyes::look(&made(&source("")), Some("jump"));
    assert!(
        seen.problems.iter().any(|p| p.kind == "doesnt_fit" && p.level == "bad"),
        "{:?}",
        seen.problems
    );
}

#[test]
fn planted_feet_stay() {
    let m = made("at 0 stand\nat 0.5: hips fwd=0.12 bend=20; knees bend=30; legs swing=30\nat 1 stand: hips fwd=0\nplant foot_l 0-1");
    let i = m.body.index("foot_l").unwrap();
    let first = m.placed(0).at[i];
    for f in 0..m.frames() {
        assert!(
            m.placed(f).at[i].distance(first) < 0.01,
            "frame {f}: {} from {first}",
            m.placed(f).at[i]
        );
    }
}

#[test]
fn broken_movement_is_called_out() {
    for (source, kind) in [
        ("pose a: knee_l bend=-80\nat 0 stand\nat 0.5 a\nat 1 stand", "beyond_joint"),
        ("at 0 stand\nat 1 stand: hips fwd=2\nat 2 stand: hips fwd=2", "sliding_feet"),
        ("at 0 stand: hips up=0.5\nat 2 stand: hips up=0.5 fwd=0.01", "hovering"),
        ("at 0 stand: arms swing=0\nat 0.5: arms swing=60\nat 1: arms swing=0", "dead_parts"),
        (
            "pose a: arms swing=150; elbows bend=20\nat 0 stand\nat 0.5 stand\nat 0.51 a\nat 1 a",
            "pop",
        ),
    ] {
        let seen = eyes::look(&made(source), None);
        assert!(seen.problems.iter().any(|p| p.kind == kind), "{kind}: {:?}", seen.problems);
        assert!(seen.scores.overall < 9.0, "{kind}: {}", seen.verdict);
    }
}

#[test]
fn mistakes_name_their_line_and_a_fix() {
    let e = parse("body human\npose a: elbos bend=20\nat 0 a\nat 0.5 snpa\nkick 3").unwrap_err();
    assert_eq!(e.iter().map(|p| p.line).collect::<Vec<_>>(), [2, 4, 5], "{e:?}");
    assert!(e[0].message.contains("elbows"), "{}", e[0].message);
    assert!(e[1].message.contains("snap"), "{}", e[1].message);
    // Never a panic, whatever comes.
    for s in [
        "",
        "at",
        "at x y: z",
        "pose",
        "track hips 0:",
        "track nobody 0:1",
        "path 1",
        "body dragon",
        "at 0 stand\nat 1e9 stand",
        "loop\nlength 0",
        "bone",
    ] {
        let _ = parse(s).map(|k| k.motion(30.0));
    }
}

#[test]
fn a_recording_survives_the_whole_way_round() {
    // Motion to BVH, back, to Kata, and compared with where it began.
    let m = ready("roundhouse");
    let read = bvh::read(&bvh::write(&m), &bvh::Options::default()).unwrap();
    let c = compare(&m, &read);
    assert!(c.similarity > 97.0, "bvh: {} {:?}", c.similarity, c.measures);
    let r = matcher::match_motion(&read, &Default::default()).unwrap();
    assert!(
        r.comparison.similarity > 95.0,
        "{} {}",
        r.comparison.similarity,
        r.comparison.weakest
    );
    assert!(compare(&m, &made(&r.source)).similarity > 93.0);
}

#[test]
fn compare_tells_a_copy_from_another_move() {
    let (walk, run) = (ready("walk"), ready("run"));
    assert!(compare(&walk, &walk).similarity > 99.9);
    assert!(compare(&walk, &run).similarity < 45.0);
}

#[test]
fn other_bodies_do_the_same_move_on_the_floor() {
    let m = ready("cartwheel");
    for h in [1.1, 2.3] {
        let small = change::onto(&m, &Body::human(h));
        let seen = eyes::look(&small, Some("cartwheel"));
        assert_eq!(seen.looks_like[0].what, "cartwheel");
        assert!(
            !seen.problems.iter().any(|p| p.kind == "in_the_floor" && p.level == "bad"),
            "{h}: {:?}",
            seen.problems
        );
    }
}

#[test]
fn a_dog_moves_too() {
    let m = made(
        "body dog\nloop\nlength 0.8\npose a: arm_l swing=22; leg_r swing=22; arm_r swing=-22; leg_l swing=-22; tail lean=12\nat 0 a\nat 0.4 mirror a: tail lean=-12",
    );
    let seen = eyes::look(&m, None);
    assert!(seen.scores.overall > 5.0, "{}", seen.verdict);
    assert!(seen.looks_like.is_empty(), "the names are for people");
}

#[test]
fn the_guide_is_whole_and_its_examples_work() {
    let g = voxel_kata::language();
    for gone in ["JOBS_TABLE", "MOVES_LIST", "SCALE_LINE"] {
        assert!(!g.contains(gone));
    }
    for (name, ..) in moves::MOVES {
        assert!(g.contains(&format!("- `{name}`:")), "{name}");
    }
    let poses = "pose guard: hips turn=25; spine bend=6; arms swing=35; elbows bend=105\npose low = guard: knees bend=60; legs swing=50\npose other = mirror guard\npose strike = guard: arm_r swing=90; elbow_r bend=5";
    assert!(g.contains("pose low = guard: knees bend=60; legs swing=50"));
    parse(&format!("{poses}\nat 0 guard\nat 0.16 guard: hips fwd=0.06 up=-0.09\nat 0.50 strike snap: hips fwd=0.20\nat +0.07 same\nat 1.4 guard stop\nat 2 mirror guard\nlag 0.03\nplant foot_l 0-0.5\nair 0.72-1.30\nwave chest bend=2 every=3\nwave head twist=3 every=4 phase=0.25 on=0-2\nevent 0.50 hit")).unwrap();
    parse("base walk\nat 0: arm_r to=up").unwrap();
    parse("body custom\nbone root at=0,0.5,0\nbone tail parent=root at=-0.1,0,0 tip=-0.3,0,0\ntrack tail 0:0 1:30").unwrap();
}
