//! The language from text to verdict, and recordings from file to text.

use glam::DVec3;
use voxel_kata::{Body, Motion, bvh, change, compare::compare, eyes, flat, matcher, moves, parse};

fn made(source: &str) -> Motion {
    parse(source).unwrap_or_else(|e| panic!("{source}\n{e:?}")).motion(60.0)
}

fn ready(name: &str) -> Motion {
    made(moves::source(name).unwrap_or_else(|| panic!("no move {name}")))
}

#[test]
fn every_move_that_comes_with_it_is_good() {
    let check = |moves: &[(&str, &str, &str)]| {
        for (name, _, source) in moves {
            let kata = parse(source).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let seen = eyes::look_kata(&kata);
            assert!(seen.scores.overall >= 8.0, "{name}: {}", seen.verdict);
            assert!(!seen.timeline.is_empty() && !seen.figures.is_empty());
        }
    };
    std::thread::scope(|s| {
        for some in moves::MOVES.chunks(moves::MOVES.len().div_ceil(4)) {
            s.spawn(move || check(some));
        }
    });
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
    let i = m.body.index("toe_l").unwrap();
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

/// Where a joint is at a time.
fn at(m: &Motion, name: &str, t: f64) -> glam::DVec3 {
    m.placed((t * m.fps).round() as usize).at[m.body.index(name).unwrap()]
}

#[test]
fn places_win_whatever_the_order() {
    let a = made("at 0 stand\nat 1: foot_r at=0.35,0,0.1; hips bend=5; foot_r point=20; hand_l at=0.4,1.2,-0.1; chest lean=4");
    let b = made("at 0 stand\nat 1: hips bend=5; chest lean=4; hand_l at=0.4,1.2,-0.1; foot_r point=20 at=0.35,0,0.1");
    assert_eq!(a, b);
    assert!(at(&a, "hand_l", 1.0).distance(glam::DVec3::new(0.4, 1.2, -0.1)) < 0.01);
    // A pose made from another keeps its places when only the trunk
    // changes, and lets go of a limb that is moved by its angles.
    let m = made("pose a: foot_l at=0.3,0,-0.1; foot_r at=-0.3,0,0.1\nat 0 a\nat 1 a: hips lean=2 bend=8\nat 2 a: leg_r swing=80");
    assert!(at(&m, "foot_l", 1.0).distance(at(&m, "foot_l", 0.0)) < 0.01);
    assert!(at(&m, "foot_r", 2.0).y > 0.4);
    // The heel comes up and the ball of the foot stays.
    let m = made("at 0: foot_l at=0,0,-0.1; foot_r at=0,0,0.1\nat 1: foot_l at=0,0,-0.1; foot_r at=0,0,0.1; foot_r point=35");
    assert!(at(&m, "foot_r", 1.0).y > at(&m, "foot_r", 0.0).y + 0.04);
    assert!(at(&m, "toe_r", 1.0).distance(at(&m, "toe_r", 0.0)) < 0.01);
}

#[test]
fn a_place_in_the_world_holds_while_the_body_moves() {
    let m = made(
        "at 0: foot_l on=0.2,0,-0.1; foot_r on=-0.2,0,0.1; hand_l on=0.5,1.2,-0.2\nat 1: hips fwd=0.25 turn=15; foot_l on=0.2,0,-0.1; foot_r on=-0.2,0,0.1; hand_l on=0.5,1.2,-0.2",
    );
    for (name, most) in [("toe_l", 0.015), ("hand_l", 0.01)] {
        for t in [0.25, 0.5, 0.75, 1.0] {
            let d = at(&m, name, t).distance(at(&m, name, 0.0));
            // Toes swing with the body's turn a little.
            assert!(d < most + if name == "toe_l" { 0.04 } else { 0.0 }, "{name} {t}: {d}");
        }
    }
    // Two hands on one thing.
    let m = made("at 0: hand_r at=0.4,1.1,0.05; hand_l at=0.4,1.0,-0.02\nat 0.5: arm_r swing=150; elbow_r bend=40\ngrip hand_l hand_r");
    let gap = |t| at(&m, "hand_l", t).distance(at(&m, "hand_r", t));
    assert!((gap(0.5) - gap(0.0)).abs() < 0.03, "{} {}", gap(0.0), gap(0.5));
    // Hands carry a body that is upside down.
    let m = made("at 0: hips bend=180; arms swing=178; hand_l at=0,0.05,-0.17; hand_r at=0,0.05,0.17\nat 1 same");
    assert!(at(&m, "hips", 0.5).y > 0.95, "{}", at(&m, "hips", 0.5));
}

#[test]
fn loops_climb_and_turn_back() {
    let m = made("loop\nat 0: hips up=0.5\nat 1: hips up=0.8\nat 2: hips up=1.1");
    assert!(at(&m, "hips", 1.95).y > at(&m, "hips", 1.0).y + 0.2);
    let m = made("loop\nlength 0.8\npose a: hips turn=28\nat 0 a\nat 0.4 mirror a");
    let seen = eyes::look(&m, None);
    assert!(!seen.problems.iter().any(|p| p.kind == "loop_seam"), "{:?}", seen.problems);
}

#[test]
fn slips_of_the_pen_are_told() {
    let told = |src: &str, word: &str| {
        let e = parse(src).unwrap_err();
        assert!(e.iter().any(|p| p.message.contains(word)), "{e:?}");
    };
    told("pose cut: arm_r swing=90\nat 0 cut", "cannot be called");
    told("at 0 stand\nat 1 stand\nair 0.3-1", "on a beat");
    told("at 0 stand\nat 1 stand\ngrip hand_l", "two hands");
}

#[test]
fn the_eyes_catch_skating_and_jolts() {
    let kinds = |src: &str| eyes::look(&made(src), None).problems.iter().map(|p| p.kind).collect::<Vec<_>>();
    let jolt =
        "at 0 stand\nat 0.5: hips fwd=0.1; knees bend=30; legs swing=15\nat 0.55: hips fwd=0.7; knees bend=30; legs swing=15\nat 1 same";
    assert!(kinds(jolt).contains(&"jolt"), "{:?}", kinds(jolt));
    let dog = "body dog\nat 0 stand\nat 1: hips fwd=3";
    assert!(kinds(dog).contains(&"sliding_feet"), "{:?}", kinds(dog));
    let seen = eyes::look(&made(dog), None);
    assert!(seen.verdict.contains("Not a person"));
    assert!(!seen.heights.is_empty());
}

#[test]
fn comparing_looks_past_the_skeleton_and_the_cut() {
    let kick = made(moves::source("front_kick").unwrap());
    // The same move by a taller body that starts a little later, elsewhere.
    let tall = change::onto(&kick, &voxel_kata::Body::human(1.95));
    let n = tall.frames();
    let mut late = tall.cut(8, n);
    late.root.iter_mut().for_each(|p| p.x += 2.0);
    let same = compare(&kick, &late);
    let other = compare(&kick, &made(moves::source("sit_stand").unwrap()));
    assert!(same.similarity > 80.0, "{same:?}");
    assert!(other.similarity < 45.0 && other.standing_still.is_some(), "{other:?}");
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
    parse(&format!("{poses}\nat 0 guard\nat 0.16 guard: hips fwd=0.06 up=-0.09\nat 0.50 strike snap: hips fwd=0.20\nat +0.07 same\nat 1.4 guard stop\nat 2 mirror guard\nlag 0.03\nplant foot_l 0-0.5\nair 1.4-2\nwave chest bend=2 every=3\nwave head twist=3 every=4 phase=0.25 on=0-2\nevent 0.50 hit")).unwrap();
    parse("base walk\nat 0: arm_r to=up").unwrap();
    parse("body custom\nbone root at=0,0.5,0\nbone tail parent=root at=-0.1,0,0 tip=-0.3,0,0\ntrack tail 0:0 1:30").unwrap();
}

/// How far the first held thing is off a direction at `t`, degrees.
fn off(m: &Motion, t: f64, to: DVec3) -> f64 {
    let p = m.placed((t * m.fps).round() as usize);
    m.body.held[0].way(&p).angle_between(to).to_degrees()
}

#[test]
fn a_held_thing_points_where_it_is_told() {
    let ways = [
        ("front+up", DVec3::new(1.0, 1.0, 0.0)),
        ("back+up", DVec3::new(-1.0, 1.0, 0.0)),
        ("up", DVec3::Y),
        // Just against the way it lies in the hanging hand.
        ("-0.9659258,0.2588190,0", DVec3::new(-0.9659258, 0.258819, 0.0)),
        ("1,-0.3,-0.5", DVec3::new(1.0, -0.3, -0.5)),
        ("left", -DVec3::Z),
        ("across", -DVec3::Z),
    ];
    for hand in ["at=0.4,1.2,0.1", "at=0.16,1.75,0.05", "swing=60"] {
        for (way, to) in ways {
            for lag in ["", "\nlag 0.02"] {
                let m = made(&format!(
                    "hold sword hand_r length=0.8 blade{lag}\npose a: spine bend=10 twist=20; arm_r spread=5; {} {hand}; sword to={way}\nat 0 a\nat 0.5 a: hips turn=0\nat 1 a",
                    if hand.starts_with("at") { "hand_r" } else { "arm_r" }
                ));
                assert!(off(&m, 0.5, to) < 0.5, "{hand} {way}: {:.1} degrees off", off(&m, 0.5, to));
            }
        }
    }
}

#[test]
fn a_thrust_keeps_its_point_on_the_target() {
    let m = made(
        "hold sword hand_r length=0.8 angle=40 blade\npose a: hand_r at=0.2,1.1,0.2; sword to_on=front\npose b: hips turn=-30; spine bend=20; hand_r at=0.6,1.3,0.1; sword to_on=front\nat 0 a\nat 0.4 b snap",
    );
    for f in 0..m.frames() {
        assert!(off(&m, f as f64 / m.fps, DVec3::X) < 1.0, "{f}");
    }
}

#[test]
fn both_hands_stay_on_the_sword() {
    let m = made(moves::source("sword_cut").unwrap());
    let h = &m.body.held[0];
    let o = h.also[0];
    for f in 0..m.frames() {
        let p = m.placed(f);
        let fist = p.at[o.hand] + p.rot[o.hand] * o.grasp.palm;
        assert!(fist.distance(h.fist(&p) + h.way(&p) * o.at) < 0.01, "{f}");
    }
    // Mirrored it is a left-handed cut.
    let mut k = parse(moves::source("sword_cut").unwrap()).unwrap();
    k.mirror = true;
    let l = k.motion(60.0);
    let (a, b) = (m.placed(40), l.placed(40));
    let (x, y) = (h.tip(&a), l.body.held[0].tip(&b));
    assert!(x.distance(DVec3::new(y.x, y.y, -y.z)) < 1e-6);
    assert_eq!(l.body.bones[l.body.held[0].hand].name, "hand_l");
}

#[test]
fn a_torch_stays_upright_on_a_walk() {
    let m = made("base walk\nhold torch hand_r length=0.4\nat 0: torch to=up");
    for f in 0..m.frames() {
        assert!(off(&m, f as f64 / m.fps, DVec3::Y) < 0.1);
    }
}

#[test]
fn a_track_gives_exact_directions() {
    let m = made("hold sword hand_r\nat 0: arm_r swing=60\nat 1: arm_r swing=90\ntrack sword 0:1,0,0 1:0,1,0");
    assert!(off(&m, 0.0, DVec3::X) < 0.1 && off(&m, 1.0, DVec3::Y) < 0.1);
}

#[test]
fn a_forearm_rolls_without_changing_the_bend() {
    let m = made("at 0: elbow_r bend=90 roll=70; elbow_l bend=90 roll=70\nat 1 same");
    let p = m.placed(10);
    for s in ["_l", "_r"] {
        let i = |n: &str| m.body.index(&format!("{n}{s}")).unwrap();
        let fore = p.at[i("hand")] - p.at[i("elbow")];
        assert!(fore.normalize().distance(DVec3::X) < 1e-6);
        // The palm, which faces in at rest, is nearly down.
        let inward = if s == "_r" { -DVec3::Z } else { DVec3::Z };
        assert!((p.rot[i("hand")] * inward).y < -0.9);
    }
}

#[test]
fn eyes_see_what_a_blade_does_wrong() {
    let kinds = |src: &str| -> Vec<&'static str> { eyes::look(&made(src), None).problems.iter().map(|p| p.kind).collect() };
    let cut = |edge: &str, low: &str| {
        format!(
            "hold sword hand_r length=0.8 blade\npose a: hand_r at=0.2,1.7,0.2; sword to=-0.3,1,0 edge=up\npose b: hand_r at=0.6,1.1,0.2; sword to={low} edge={edge}\nat 0 a\nat 0.3 a\nat 0.45 b linear\nat 1 b"
        )
    };
    assert!(!kinds(&cut("down", "1,0,0")).contains(&"edge_off"));
    assert!(kinds(&cut("right", "1,0,0")).contains(&"edge_off"));
    assert!(kinds(&cut("down", "0.1,-1,0").replace("length=0.8", "length=1.3")).contains(&"in_the_floor"));
    assert!(kinds("hold staff hand_r length=0.8\nat 0: hand_r at=0.5,1.2,0; staff to=back\nat 1 same").contains(&"through_body"));
    let far = "hold bar hand_r length=1\ngrip hand_l bar at=0.9\nat 0: arm_r spread=90; bar to=right\nat 1 same";
    assert!(kinds(far).contains(&"lost_grip"));
}

#[test]
fn mistakes_about_held_things_say_what_to_write() {
    let told = |src: &str, word: &str| {
        let e = parse(src).unwrap_err();
        assert!(e.iter().any(|p| p.message.contains(word)), "{e:?}");
    };
    told("hold sword foot_r\nat 0 stand", "a name and a hand");
    told("hold sword hand_r\nat 0: sword to=sideways", "to=front+up");
    told("hold sword hand_r\nat 0: sword edge=down", "where it points first");
    told("hold sword hand_r\ngrip hand_r sword\nat 0 stand", "holds it already");
    told("hold head hand_r\nat 0 stand", "already the name");
}

/// A movement filmed from the side and a little above, as flat joints.
fn filmed(m: &Motion, yaw: f64) -> serde_json::Value {
    let a = yaw.to_radians();
    let eye = flat::Eye {
        t: 0.0,
        at: m.root[m.frames() / 2] - DVec3::new(a.cos(), -0.12, a.sin()) * 4.5,
        yaw,
        pitch: -7.0,
        roll: 0.0,
    };
    let names = [
        "nose",
        "left_ear",
        "right_ear",
        "left_shoulder",
        "right_shoulder",
        "left_elbow",
        "right_elbow",
        "left_wrist",
        "right_wrist",
        "left_hip",
        "right_hip",
        "left_knee",
        "right_knee",
        "left_ankle",
        "right_ankle",
    ];
    let mut v = flat::filmed(m, &eye, glam::DVec2::new(1280.0, 720.0), 45.0, &names);
    v["camera"] = serde_json::json!({"pos": eye.at.to_array(), "yaw_deg": yaw, "pitch_deg": -7.0});
    v
}

/// Metres a joint is off, from the hips, in the middle of all.
fn apart(a: &Motion, b: &Motion) -> f64 {
    let b = b.resampled(a.fps);
    let mut all = Vec::new();
    for f in 0..a.frames().min(b.frames()) {
        let (p, q) = (a.placed(f), b.placed(f));
        for n in ["arm", "elbow", "hand", "knee", "foot"] {
            for s in ["_l", "_r"] {
                let i = a.body.index(&format!("{n}{s}")).unwrap();
                all.push((p.at[i] - p.at[0]).distance(q.at[i] - q.at[0]));
            }
        }
    }
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

#[test]
fn flat_joints_become_the_movement_that_was_filmed() {
    let m = parse(moves::source("front_kick").unwrap()).unwrap().motion(15.0);
    let v = filmed(&m, 70.0);
    let l = flat::lift(&flat::Flat::from_json(&v).unwrap()).unwrap();
    assert!(l.off < 0.03, "{} m off the picture", l.off);
    assert!(apart(&m, &l.motion) < 0.09, "{} m apart", apart(&m, &l.motion));
    // It stands where it stood, on the floor.
    let (a, b) = (m.root[0], l.motion.root[0]);
    assert!(a.distance(b) < 0.25, "{a} {b}");
}

#[test]
fn a_hint_moves_a_joint_nearer() {
    let m = made("at 0: arm_r swing=60; elbow_r bend=40\nat 0.6 same");
    let mut v = filmed(&m.resampled(15.0), 180.0);
    let far = |v: &serde_json::Value| {
        let l = flat::lift(&flat::Flat::from_json(v).unwrap()).unwrap().motion;
        let p = l.placed(4);
        // The camera looks along -x: nearer is more x.
        p.at[l.body.index("hand_r").unwrap()].x - p.at[l.body.index("chest").unwrap()].x
    };
    let was = far(&v);
    v["hints"] = serde_json::json!([{"t": 0.0, "to": 0.6, "joint": "right_wrist", "farther_than": "chest", "by": 0.1}]);
    let now = far(&v);
    assert!(now < -0.05 && now < was - 0.05, "{was} {now}");
}

#[test]
fn mistakes_in_flat_joints_say_what_to_write() {
    let told = |v: serde_json::Value, word: &str| {
        let e = flat::Flat::from_json(&v).unwrap_err();
        assert!(e.contains(word), "{e}");
    };
    use serde_json::json;
    told(json!({"frames": []}), "\"size\": [1280, 720]");
    told(json!({"size": [100, 100], "frames": [[[1, 2]]]}), "joints");
    told(json!({"size": [100, 100], "joints": "halpe", "frames": []}), "coco");
    told(json!({"size": [100, 100], "frames": [{"paw": [1, 2]}]}), "paw");
    told(json!({"size": [100, 100], "frames": [{"t": 1}, {"t": 1}]}), "not after");
    let mut v = filmed(&made("at 0 stand\nat 0.3 same"), 90.0);
    v["hints"] = json!([{"t": 0.1, "joint": "hand_r"}]);
    told(v, "nearer_than");
}

#[test]
fn waves_and_lag_close_a_loop() {
    let src = "body human height=1.75\nloop\nlag 0.05\nat 0 stand: arms swing=20; head twist=20\nat 0.6: arms swing=-30; head twist=-20\nlength 1.327\nwave chest bend=8 every=0.5\nwave arm_l spread=10 every=3";
    let m = parse(src).unwrap().motion(60.0);
    let (n, k) = (m.frames(), m.body.bones.len());
    let step = |a: usize, b: usize| {
        (0..k)
            .map(|i| m.turns[a * k + i].angle_between(m.turns[b * k + i]).to_degrees())
            .fold(0.0, f64::max)
    };
    let usual = (1..n).map(|f| step(f - 1, f)).fold(0.0, f64::max);
    assert!(step(n - 1, 0) <= usual, "{} over the seam, {usual} elsewhere", step(n - 1, 0));
}

#[test]
fn a_base_is_put_on_the_body_the_text_names() {
    let small = parse("body dog height=0.2\nbase dog_walk\nwave tail lean=8 every=1").unwrap();
    let big = parse(voxel_kata::moves::source("dog_walk").unwrap()).unwrap();
    assert!((small.body.bones[0].at.y - 0.19).abs() < 1e-6);
    let (a, b) = (small.motion(60.0), big.motion(60.0));
    let way = |m: &voxel_kata::motion::Motion| m.root[m.frames() - 1].x - m.root[0].x;
    assert!((way(&a) * 3.0 - way(&b)).abs() < 0.02, "{} {}", way(&a), way(&b));
    let low = a
        .all_placed()
        .iter()
        .map(|p| voxel_kata::motion::lowest(&a.body, p))
        .fold(1.0, f64::min);
    assert!(low > -0.01, "{low}");
}

const DRAWN: &str = "body human
style anime
pose a: arm_r swing=-60; elbow_r bend=100
pose b: hips bend=15; hand_r at=0.8,1.4,0.1; leg_l swing=45; knee_l bend=40; leg_r swing=-40
at 0 a
at 0.3 a stop
at 0.35 b snap
at 0.6 b stop
at 1.0 a stop
";

#[test]
fn a_moment_knows_its_part_and_its_end() {
    let k = parse(&format!(
        "{DRAWN}event 0.35 hit hand_r\nevent 0.3-0.4 trail foot_l\nevent 0.5 step\n"
    ))
    .unwrap();
    let e: Vec<_> = k.events.iter().map(|e| (e.t, e.until, e.name.as_str(), e.on.as_deref())).collect();
    assert!(e.contains(&(0.35, None, "hit", Some("hand_r"))), "{e:?}");
    assert!(e.contains(&(0.3, Some(0.4), "trail", Some("foot_l"))), "{e:?}");
    assert!(e.contains(&(0.5, None, "step", None)), "{e:?}");
    let k = parse(&format!("{DRAWN}mirror\nevent 0.35 hit hand_r\n")).unwrap();
    assert_eq!(k.side_of(&k.events[0]).as_deref(), Some("hand_l"));
    let wrong = parse(&format!("{DRAWN}event 0.35 hit hnad_r\n")).unwrap_err();
    assert!(format!("{wrong:?}").contains("hand_r"), "{wrong:?}");
}

#[test]
fn a_freeze_and_a_tempo_change_when_things_play() {
    let plain = parse(DRAWN).unwrap();
    let k = parse(&format!(
        "{DRAWN}freeze 0.4 0.2\ntempo 0.6-1.0 0.5\nevent 0.35 hit\nevent 0.8 late\n"
    ))
    .unwrap();
    assert!((k.played(0.35) - 0.35).abs() < 1e-9);
    assert!((k.played(0.6) - 0.8).abs() < 1e-9);
    assert!((k.played(0.8) - 1.2).abs() < 1e-9);
    let (m, p) = (k.motion(60.0), plain.motion(60.0));
    assert!((m.length() - 1.6).abs() < 0.04, "{}", m.length());
    let at = |m: &Motion, t: f64| m.placed((t * 60.0).round() as usize).at[m.body.index("hand_r").unwrap()];
    assert!(at(&m, 0.45).distance(at(&m, 0.55)) < 1e-6, "it moves in the freeze");
    assert!(at(&m, 1.2).distance(at(&p, 0.8)) < 0.02);
}

#[test]
fn a_drawn_blow_is_judged_as_one() {
    let good = parse(moves::source("heavy_punch").unwrap()).unwrap();
    assert!(eyes::look_kata(&good).scores.overall >= 8.0);
    let kinds = |text: &str| -> Vec<&str> {
        let seen = eyes::look_kata(&parse(&format!("body human\nstyle anime\n{text}event 0.5 hit hand_r\n")).unwrap());
        assert!(seen.scores.overall < 8.0, "{}", seen.verdict);
        seen.problems.iter().map(|p| p.kind).collect()
    };
    let slow = kinds("at 0: arm_r swing=20\nat 0.5: arm_r swing=80\nat 1.0: arm_r swing=20\n");
    assert!(slow.contains(&"soft_hit") && slow.contains(&"small_pose"), "{slow:?}");
    let sudden = kinds(
        "at 0: arm_r swing=70\nat 0.45: arm_r swing=70\nat 0.5: arm_r swing=80\nat 0.55: arm_r swing=0\nat 0.6: arm_r swing=80\nat 0.65: arm_r swing=0\nat 1.0: arm_r swing=0\n",
    );
    assert!(sudden.contains(&"no_windup") && sudden.contains(&"no_hold"), "{sudden:?}");
}

#[test]
fn moments_of_a_base_come_along() {
    let k = parse("base heavy_punch\nspeed 2\n").unwrap();
    let was = parse(moves::source("heavy_punch").unwrap()).unwrap();
    let hit = |k: &voxel_kata::Kata| {
        let e = k.events.iter().find(|e| e.name == "heavy_hit").expect("the hit");
        (k.played(e.t), e.on.clone())
    };
    let ((a, on), (b, was_on)) = (hit(&k), hit(&was));
    assert!((a - b / 2.0).abs() < 0.02, "{a} {b}");
    assert_eq!(on, was_on);
}

fn pair(a: &str, b: &str) -> Result<voxel_kata::together::Together, String> {
    use voxel_kata::together::{Fighter, together};
    let one = |name: &str, source: &str, x: f64, face: f64| Fighter {
        name: name.into(),
        source: source.into(),
        at: [x, 0.0],
        face,
        scale: 1.0,
    };
    together(&[one("a", a, 0.0, 0.0), one("b", b, 1.5, 180.0)], &|t| {
        parse(t).map_err(|e| format!("{e:?}"))
    })
}

const STANDS: &str = "body human\nstyle anime\nat 0: hips bend=0\nat 1.0: hips bend=0\n";

/// Folded by a blow, sword in hand: the forearm rolls the other way round
/// on the way, which once threw the blade about for a single picture.
#[test]
fn a_sword_never_flips_over_for_one_picture() {
    let k = parse(include_str!("folded.kata")).unwrap();
    // Whether a picture falls into it depends on where the pictures fall.
    for fps in (240..300).step_by(3) {
        let m = k.motion(fps as f64);
        let h = &m.body.held[0];
        let tips: Vec<DVec3> = m.all_placed().iter().map(|p| h.tip(p)).collect();
        let most = tips.windows(2).map(|w| w[0].distance(w[1])).fold(0.0, f64::max);
        assert!(most < 0.3, "the tip goes {most:.2} m in one picture of {fps} a second");
    }
}

#[test]
fn a_swing_nobody_can_see_is_said() {
    let blow = |from: f64, ease: &str| {
        let text = format!(
            "body human\nstyle anime\nat 0: arm_r swing=-60\nat {from}: arm_r swing=-60\nat 0.5 {ease}: arm_r swing=95\nat 1: arm_r swing=95\n"
        );
        eyes::look_kata(&parse(&text).unwrap()).problems.iter().any(|p| p.kind == "skips")
    };
    assert!(blow(0.488, "linear"));
    assert!(!blow(0.43, "linear"));
    assert!(!blow(0.43, "snap"), "a short snap is spread out");
    assert!(!blow(0.4, "cut"), "a cut is meant to jump");
}

#[test]
fn a_hand_meets_the_middle_of_a_blade() {
    let guard = "body human\nstyle anime\nhold sword hand_r length=0.9 butt=0.2\nat 0: hand_r at=0.4,1.1,0.1; sword to=0,1,0\nat 1: hand_r at=0.4,1.1,0.1; sword to=0,1,0\n";
    let hand =
        |on: &str| format!("body human\nstyle anime\nat 0: hips fwd=0.5\nat 0.5: hips fwd=0.5; hand_r on={on}\nat 1: hips fwd=0.5\n");
    let y = |on: &str| {
        let t = pair(&hand(on), guard).unwrap();
        let line = t.fighters[0].source.lines().find(|l| l.contains("on=")).unwrap().to_string();
        line.rsplit("on=")
            .next()
            .unwrap()
            .split(',')
            .nth(1)
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    let (mid, tip) = (y("b.sword*0.5+0,0,0"), y("b.sword+0,0,0"));
    assert!((tip - mid - 0.45).abs() < 0.02, "{mid} {tip}");
}

#[test]
fn a_place_too_far_away_is_said() {
    let far = |x: f64| {
        eyes::look_kata(
            &parse(&format!(
                "body human\nat 0: foot_l on=0,0,-0.1\nat 1: hips fwd=0.1; foot_l on={x},0,-0.1\n"
            ))
            .unwrap(),
        )
    };
    let said = |x: f64| {
        far(x)
            .problems
            .iter()
            .any(|p| p.kind == "out_of_reach" && p.what.contains("left foot"))
    };
    assert!(said(3.0));
    assert!(!said(0.3));
}

#[test]
fn a_fist_finds_the_other_fighter() {
    let blow = |place: &str| {
        format!(
            "body human\nstyle anime\nat 0: arm_r swing=-50; elbow_r bend=110\nat 0.3: arm_r swing=-50; elbow_r bend=110\n\
             at 0.36 snap: hips fwd=0.7 bend=8; hand_r {place}\nat 0.6: hips fwd=0.7 bend=8; hand_r {place}\nat 1.0: hips fwd=0.7\nevent 0.36 hit hand_r\n"
        )
    };
    let t = pair(&blow("on=b.head@0.36"), STANDS).unwrap();
    assert_eq!(t.blows.len(), 1);
    assert!(t.blows[0].lands, "{}", t.verdict);
    assert_eq!(t.blows[0].nearest, "b.head", "{t:?}");
    assert!(t.blows[0].gap > -0.08, "{}", t.blows[0].gap);
    // The text it gives back stands alone.
    let alone = &t.fighters[0].source;
    assert!(!alone.contains("b.head") && parse(alone).is_ok(), "{alone}");
    // Nobody there: it says by how much.
    let t = pair(&blow("at=0.6,2.2,0.3"), STANDS).unwrap();
    assert!(!t.blows[0].lands && t.verdict.contains("miss"), "{}", t.verdict);
    for (wrong, says) in [("on=c.head@0.3", "no other fighter 'c'"), ("on=b.wing@0.3", "no part 'wing'")] {
        let e = pair(&blow(wrong), STANDS).unwrap_err();
        assert!(e.contains(says) && e.contains("a: line"), "{e}");
    }
    let e = pair(&format!("pose x: hand_r on=b.head\n{STANDS}"), STANDS).unwrap_err();
    assert!(e.contains("say when"), "{e}");
}

#[test]
fn bodies_in_each_other_and_lonely_freezes_are_named() {
    let walks = "body human\nstyle anime\nat 0: hips bend=0\nat 0.5: hips fwd=1.5\nat 1.0: hips fwd=1.5\nfreeze 0.5 0.2\n";
    let t = pair(walks, STANDS).unwrap();
    assert!(!t.through.is_empty() && t.verdict.contains("inside"), "{}", t.verdict);
    assert!(t.notes.iter().any(|n| n.contains("freeze")), "{:?}", t.notes);
    let t = pair(STANDS, STANDS).unwrap();
    assert!(t.through.is_empty() && t.notes.is_empty(), "{t:?}");
}

#[test]
fn a_hand_can_be_put_by_the_hips() {
    let at = |up: f64| {
        let m = made(&format!(
            "body human\nat 0: hips up={up}; hand_r by=0.3,0.4,0.2\nat 1: hips up={up}; hand_r by=0.3,0.4,0.2\n"
        ));
        let p = m.placed(10);
        p.at[m.body.index("hand_r").unwrap()] - p.at[0]
    };
    assert!(at(0.0).distance(at(2.0)) < 0.01, "{} {}", at(0.0), at(2.0));
    assert!((at(2.0).y - 0.4).abs() < 0.08);
}

#[test]
fn a_grip_goes_by_the_time_it_plays() {
    let text = |stop: &str| format!("{}\nfreeze 0.05 {stop}\n", moves::source("sword_overhead").unwrap());
    for stop in ["0.05", "0.5"] {
        let seen = eyes::look_kata(&parse(&text(stop)).unwrap());
        assert!(seen.problems.iter().all(|p| p.kind != "lost_grip"), "{stop}: {:?}", seen.problems);
    }
}

#[test]
fn a_dash_is_not_scored_as_sliding() {
    for name in ["dash_in", "side_step", "sword_thrust_dash"] {
        let k = parse(moves::source(name).unwrap()).unwrap();
        assert!(!eyes::look_kata(&k).verdict.contains("slid"), "{name}");
    }
}

#[test]
fn recordings_with_biovision_names_are_read() {
    let m = ready("walk");
    let mut text = bvh::write(&m);
    for (s, side) in [("_l", "Left"), ("_r", "Right")] {
        for (ours, theirs) in [
            ("collar", "Collar"),
            ("arm", "Shoulder"),
            ("elbow", "Elbow"),
            ("hand", "Wrist"),
            ("leg", "Hip"),
            ("knee", "Knee"),
            ("foot", "Ankle"),
            ("toe", "Toe"),
        ] {
            text = text.replace(&format!("JOINT {ours}{s}\n"), &format!("JOINT {side}{theirs}\n"));
        }
    }
    let read = bvh::read(&text, &bvh::Options::default()).unwrap();
    let names = |b: &Body| b.bones.iter().map(|b| b.name.clone()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names(&read.body), names(&m.body));
}

/// Badly placed markers make a knee fold backwards: on another body it
/// folds forwards, and the foot is where it was.
#[test]
fn a_knee_that_was_recorded_backwards_is_put_right() {
    let mut m = made("pose a: legs swing=10; knees bend=25\npose b: legs swing=20; knees bend=30\nat 0 a\nat 1 b");
    let n = m.body.bones.len();
    let (leg, knee, foot) = ("leg_l", "knee_l", "foot_l");
    let [leg, knee, foot] = [leg, knee, foot].map(|b| m.body.index(b).unwrap());
    let half = glam::DQuat::from_rotation_y(std::f64::consts::PI);
    let feet: Vec<_> = m.all_placed();
    for f in 0..m.frames() {
        let t = &mut m.turns[f * n..(f + 1) * n];
        // The thigh leans back and turns about; the foot still points ahead.
        t[leg] = glam::DQuat::from_rotation_z(-0.6) * t[leg] * half;
        t[foot] = half * t[foot];
    }
    let was = m.placed(5);
    let now = change::onto(&m, &Body::human(1.75));
    let p = now.placed(5);
    assert!(p.at[foot].distance(was.at[foot]) < 0.03, "{} {}", p.at[foot], was.at[foot]);
    let ahead = |p: &voxel_kata::motion::Placed| p.at[knee].x - (p.at[leg].x + p.at[foot].x) / 2.0;
    assert!(ahead(&was) < 0.0 && ahead(&p) > 0.0, "{} {}", ahead(&was), ahead(&p));
    assert!(ahead(&feet[5]) > 0.0);
}

#[test]
fn life_moves_what_was_left_out_and_keeps_what_was_put_down() {
    let src = "pose stand: foot_l at=0,0,-0.12; foot_r at=0,0,0.12; arms swing=5 spread=8; elbows bend=15\nat 0 stand\n\
               at 0.6 stand: hand_r at=0.45,1.45,0.1; hips up=-0.05\nat 1.4 stand: hand_r at=0.45,1.45,0.1; hips up=-0.05\nat 2 stand\n";
    let (dead, live) = (made(src), made(&format!("{src}life 1\n")));
    let of = |m: &Motion, n: &str| m.body.index(n).unwrap();
    assert_eq!(dead.frames(), live.frames());
    let far = |n: &str, f: usize| dead.placed(f).at[of(&dead, n)].distance(live.placed(f).at[of(&live, n)]);
    // The hand is where it was put, and the feet stand.
    for f in [36, 60, 84] {
        assert!(far("hand_r", f) < 0.01, "{f}: {}", far("hand_r", f));
    }
    for f in 0..live.frames() {
        assert!(far("foot_l", f).max(far("foot_r", f)) < 0.015, "{f}");
    }
    // The rest of the body answers.
    let most = |n: &str| (0..live.frames()).map(|f| far(n, f)).fold(0.0, f64::max);
    assert!(most("head") > 0.005 && most("hand_l") > 0.01, "{} {}", most("head"), most("hand_l"));
    assert!(parse("body dog\nlife 1\nat 0\nat 1").is_err());
}

#[test]
fn a_loop_with_life_still_closes() {
    let m = made(&format!("{}\nlife 1\n", moves::source("jumping_jacks").unwrap()));
    assert!(m.looped);
    // From the hips, for the recording drifts a little.
    let hand = m.body.index("hand_r").unwrap();
    let at = |f: usize| m.placed(f % m.frames()).at[hand] - m.placed(f % m.frames()).at[0];
    let step = |f: usize| at(f).distance(at(f + 1));
    let n = m.frames();
    assert!(step(n - 1) < 1.5 * step(n - 2).max(step(n)) + 0.01, "{} {}", step(n - 1), step(n));
}
