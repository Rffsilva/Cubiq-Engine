//! The built-in person plays every ready movement as it was written.

use voxel_anim::builtin::builtin_rig;
use voxel_anim::kata::{clip, motion_of};
use voxel_kata::compare::compare;
use voxel_kata::moves;

#[test]
fn every_ready_movement_is_a_true_clip_of_the_human() {
    let rig = builtin_rig("human").unwrap();
    for auto in ["idle", "walk", "run", "jump", "fall"] {
        assert!(rig.clips.contains_key(auto), "{auto}");
    }
    for (name, _, source) in moves::MOVES {
        let mut kata = voxel_kata::parse(source).unwrap();
        if kata.body.kind != "human" {
            continue;
        }
        // Loops play on the spot; the game moves the body.
        kata.in_place = kata.looped;
        let (clip, missed) = clip(&rig, &kata, kata.looped);
        assert!(missed.is_empty(), "{name}: {missed:?}");
        let there = compare(&kata.motion(60.0), &motion_of(&rig, &clip));
        // The rig has no toes or fingers, so joints are compared, not tips;
        // some moves are written for other heights, so paths differ a bit.
        // Drawn moves cross in two or three pictures, so a hair of timing
        // is more millimetres.
        let pose = if kata.anime { 25.0 } else { 15.0 };
        for (what, most) in [("position", 60.0), ("pose", pose), ("turns", 3.0)] {
            let m = there.measures.iter().find(|m| m.name == what).unwrap();
            assert!(
                m.error < most,
                "{name}: {what} is {} {} off; {} {:?}",
                m.error,
                m.unit,
                there.note,
                there.measures.iter().map(|m| (m.name.as_str(), m.error)).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn feet_stay_where_they_step_on_every_built_in_person() {
    for who in ["player", "human", "person_blue"] {
        let rig = builtin_rig(who).unwrap();
        for part in ["elbow_l", "hand_r", "knee_l", "foot_r"] {
            assert!(rig.part_index(part).is_some(), "{who} {part}");
        }
        for name in ["walk", "run"] {
            let clip = &rig.clips[name];
            let speed = clip.speed.unwrap_or_else(|| panic!("{who} {name} has no speed"));
            assert_eq!(
                clip.events.iter().filter(|e| e.name == "step").count(),
                2,
                "{who} {name}: {:?}",
                clip.events
            );
            assert_eq!(clip.events[0].t, 0.0, "begins with a step");
            // Just after a landing the foot goes back as fast as the
            // character goes forward.
            let foot = |t: f64, i: usize| rig.pose(&rig.sample(clip, t))[i].centre.x;
            for (e, side) in clip.events.iter().zip(["foot_l", "foot_r"]) {
                let i = rig.part_index(side).unwrap();
                let (a, b) = (e.t + 0.06, e.t + 0.06 + 0.12 * clip.length);
                let back = (foot(a, i) - foot(b, i)) / (b - a);
                assert!((back / speed - 1.0).abs() < 0.3, "{who} {name} {side}: {back} against {speed} m/s");
            }
        }
        let (walk, run) = (rig.clips["walk"].speed.unwrap(), rig.clips["run"].speed.unwrap());
        assert!(walk > 0.7 && walk < 1.4 && run > 2.0 && run < 4.0, "{who}: {walk} {run}");
    }
}

#[test]
fn what_an_arm_carries_goes_with_the_hand() {
    use glam::{DQuat, DVec3};
    let rig = builtin_rig("player").unwrap();
    let (arm, elbow, hand) = (
        rig.part_index("arm_r").unwrap(),
        rig.part_index("elbow_r").unwrap(),
        rig.part_index("hand_r").unwrap(),
    );
    let feet = DVec3::new(3.0, 1.0, 2.0);
    let rest = rig.rest();
    let end = DVec3::new(0.0, -0.3, 0.0);
    // At rest: 0.3 m under the middle of the whole arm, as it was when the
    // arm was one piece.
    let (at, _) = rig.hold(&rig.place(&rest, feet, 0.0), arm, end);
    assert!((at + end).abs_diff_eq(feet + DVec3::new(0.0, 0.79, 0.28), 1e-3), "{}", at + end);
    // Bent at the elbow it goes with the hand; near the shoulder it stays.
    let mut bent = rest;
    bent.0[elbow].0 = DQuat::from_rotation_z(90f64.to_radians());
    let placed = rig.place(&bent, feet, 0.0);
    let (at, turn) = rig.hold(&placed, arm, end);
    assert!((at + turn * end).distance(placed[hand].1) < 0.1);
    assert_eq!(turn, placed[hand].2);
    assert_eq!(rig.hold(&placed, arm, DVec3::new(0.0, 0.2, 0.0)).1, placed[arm].2);
}

#[test]
fn steps_keep_pace_with_the_character() {
    use voxel_anim::{Animator, Motion, clip_rate, pick_clip};
    let rig = builtin_rig("player").unwrap();
    let going = |speed: f64| Motion {
        speed,
        on_ground: true,
        rise: 0.0,
        water: Default::default(),
    };
    for (speed, want) in [(0.0, "idle"), (1.0, "walk"), (4.5, "run"), (7.5, "sprint")] {
        assert_eq!(pick_clip(&rig, going(speed)), Some(want), "{speed}");
    }
    let walk = &rig.clips["walk"];
    let own = walk.speed.unwrap();
    assert_eq!(clip_rate(walk, own), 1.0);
    // Twelve seconds of walking a fifth faster than its own pace: a fifth
    // more steps, none lost between frames.
    let mut a = Animator::default();
    let (mut steps, mut t) = (0, 0.0);
    a.go(&rig, going(own * 1.2), t);
    while t < 12.0 {
        a.go(&rig, going(own * 1.2), t + 0.016);
        steps += a.events(&rig, t, t + 0.016).len();
        t += 0.016;
    }
    let want = 12.0 * 1.2 / walk.length * 2.0;
    assert!((steps as f64 - want).abs() <= 1.0, "{steps} steps, not {want}");
}

/// The everyday clips are kept ready in `src/baked`. After a change to
/// them or to the bodies: `BAKE=1 cargo test -p voxel-anim baked`.
#[test]
fn baked_clips_are_up_to_date() {
    for (who, file) in [("player", "person"), ("human", "human")] {
        let rig = builtin_rig(who).unwrap();
        let mut fresh = rig.clone();
        fresh.clips.clear();
        voxel_anim::human::everyday(&mut fresh);
        if std::env::var_os("BAKE").is_some() {
            let path = format!("{}/src/baked/{file}.toml", env!("CARGO_MANIFEST_DIR"));
            std::fs::write(path, toml::to_string(&fresh.clips).unwrap()).unwrap();
            continue;
        }
        assert!(rig.clips.keys().eq(fresh.clips.keys()), "{who}: {:?}", rig.clips.keys());
        for (name, clip) in &fresh.clips {
            let old = &rig.clips[name];
            assert!(
                (old.length - clip.length).abs() < 1e-3 && old.events.len() == clip.events.len(),
                "{who} {name}"
            );
            assert!((old.speed.unwrap_or(0.0) - clip.speed.unwrap_or(0.0)).abs() < 0.02, "{who} {name}");
            for i in 0..20 {
                let t = clip.length * i as f64 / 20.0;
                for (a, b) in rig.sample(old, t).0.iter().zip(&fresh.sample(clip, t).0) {
                    let off = (a.0.angle_between(b.0).to_degrees(), a.1.distance(b.1));
                    assert!(off.0 < 2.0 && off.1 < 0.01, "{who} {name} at {t}: {off:?}; run it with BAKE=1");
                }
            }
        }
    }
}

#[test]
fn moments_sit_on_the_parts_of_a_rig() {
    let kata = voxel_kata::parse(
        "body human\nhold sword hand_r length=0.9 blade\nat 0: arm_r swing=20\nat 1: arm_r swing=80\n\
         event 0.2-0.6 trail sword\nevent 0.5 hit hand_l\nevent 0.7 step\n",
    )
    .unwrap();
    for who in ["human", "player"] {
        let rig = builtin_rig(who).unwrap();
        let (clip, _) = clip(&rig, &kata, false);
        let find = |n: &str| clip.events.iter().find(|e| e.name == n).unwrap_or_else(|| panic!("{who} {n}"));
        let trail = find("trail");
        assert_eq!(trail.part.as_deref(), Some("hand_r"), "{who}");
        assert!((trail.t - 0.2).abs() < 1e-6 && (trail.until.unwrap() - 0.6).abs() < 1e-6);
        let [a, b] = trail.line.expect("a line").map(glam::DVec3::from_array);
        assert!((0.6..1.0).contains(&a.distance(b)), "{who}: {}", a.distance(b));
        let hit = find("hit");
        assert_eq!((hit.part.as_deref(), hit.until), (Some("hand_l"), None));
        assert!(hit.line.is_some());
        let step = find("step");
        assert!(step.part.is_none() && step.line.is_none());
        // A stretch is on from its start to its end.
        for (t, on) in [(0.1, false), (0.2, true), (0.5, true), (0.61, false)] {
            assert_eq!(clip.active(t).iter().any(|e| e.name == "trail"), on, "{who} {t}");
        }
        // It lives through a rig file.
        let back: voxel_anim::Clip = serde_json::from_str(&serde_json::to_string(&clip).unwrap()).unwrap();
        assert_eq!(back.events, clip.events);
    }
}

#[test]
fn stepped_movement_holds_each_drawing() {
    let rig = builtin_rig("human").unwrap();
    let kata = voxel_kata::parse("body human\nstep 10\nat 0: arm_r swing=0\nat 1: arm_r swing=90\n").unwrap();
    let (clip, _) = clip(&rig, &kata, false);
    let i = rig.part_index("hand_r").unwrap();
    let hand = |t: f64| rig.pose(&rig.sample(&clip, t))[i].centre;
    assert!(hand(0.51).distance(hand(0.59)) < 1e-6);
    assert!(hand(0.55).distance(hand(0.65)) > 0.02);
}

#[test]
fn a_person_swims_by_itself_and_a_rig_can_say_no() {
    use voxel_anim::{Motion, Water, human::lend_swimming, pick_clip};
    let mut rig = builtin_rig("player").unwrap();
    let go = |speed: f64, rise: f64, water: Water| Motion {
        speed,
        on_ground: false,
        rise,
        water,
    };
    use Water::{Afloat, Under};
    for (m, want) in [
        (go(2.6, 0.0, Afloat), "swim"),
        (go(0.1, 0.0, Afloat), "tread_water"),
        (go(2.4, 0.4, Under), "swim_under"),
        (go(1.6, -1.8, Under), "swim_down"),
        (go(0.0, 3.0, Under), "swim_up"),
        (go(0.0, 0.6, Under), "tread_water"),
    ] {
        assert_eq!(pick_clip(&rig, m), Some(want), "{m:?}");
    }
    let wades = Motion {
        on_ground: true,
        ..go(1.2, 0.0, Afloat)
    };
    assert_eq!(pick_clip(&rig, wades), Some("walk"));

    // Flat in the water, the head in front and near the surface (1.3 m).
    let at = |rig: &voxel_anim::Rig, clip: &str, t: f64, part: &str| {
        let i = rig.part_index(part).unwrap();
        rig.pose(&rig.sample(&rig.clips[clip], t))[i].centre
    };
    for i in 0..16 {
        let t = i as f64 * 0.1;
        let (head, hips) = (at(&rig, "swim", t, "head"), at(&rig, "swim", t, "hips"));
        assert!(head.x > hips.x + 0.4 && (1.25..1.65).contains(&head.y), "{t}: {head} {hips}");
        assert!(at(&rig, "swim_down", t, "head").y < 0.9 && at(&rig, "swim_up", t, "head").y > 1.3);
        assert!(at(&rig, "tread_water", t, "head").y > 1.45);
    }

    // One saved before there was swimming borrows it.
    let own = rig.clips.clone();
    rig.clips.retain(|n, _| !voxel_anim::human::SWIM_CLIPS.contains(&n.as_str()));
    assert_eq!(pick_clip(&rig, go(2.6, 0.0, Afloat)), Some("fall"));
    assert!(lend_swimming(&mut rig) && rig.clips.keys().eq(own.keys()));
    rig.swims = Some(false);
    assert_eq!(pick_clip(&rig, go(2.6, 0.0, Afloat)), Some("fall"));
    // One with a stroke of its own keeps it, and nothing is added.
    rig.swims = None;
    rig.clips.retain(|n, _| n == "swim");
    assert!(!lend_swimming(&mut rig));
    assert_eq!(pick_clip(&rig, go(2.4, 0.0, Under)), Some("swim"));
}

/// Real recordings made into loops: nothing swings out between two keys,
/// and an end that is a little off goes over into the start.
#[test]
fn looped_recordings_stay_near_their_keys() {
    let rig = builtin_rig("human").unwrap();
    for id in ["akimbo_stand", "march_stand", "waving_stand", "akimbo_walk", "pendulumhands_run"] {
        let mut kata = voxel_kata::parse(&format!("base 100style/{id}\nloop")).unwrap();
        kata.in_place = true;
        let c = clip(&rig, &kata, true).0;
        let turn = |k: &voxel_anim::Key| voxel_anim::euler(k.rot);
        for (part, keys) in &c.tracks {
            let i = rig.part_index(part).unwrap();
            let at = |t: f64| rig.sample(&c, t).0[i].0;
            for f in 0..(c.length * 30.0) as usize {
                let t = f as f64 / 30.0;
                let n = keys.partition_point(|k| k.t <= t);
                let (a, b) = (&keys[(n + keys.len() - 1) % keys.len()], &keys[n % keys.len()]);
                let long = (b.t - a.t).rem_euclid(c.length).max(1e-6);
                let u = ((t - a.t).rem_euclid(c.length) / long).clamp(0.0, 1.0);
                let off = turn(a).slerp(turn(b), u).angle_between(at(t)).to_degrees();
                assert!(off < 12.0, "{id}: {part} is {off:.0} degrees off its keys at {t:.2} s");
            }
            // One picture over the end is no more of a step than those around it.
            let step = |t: f64| {
                at(t.rem_euclid(c.length))
                    .angle_between(at((t + 1.0 / 60.0).rem_euclid(c.length)))
                    .to_degrees()
            };
            let (over, near) = (step(-1.0 / 60.0), step(-2.0 / 60.0).max(step(0.0)));
            assert!(
                over < near + 1.0 || over > 15.0,
                "{id}: {part} jumps {over:.1} degrees at the end, {near:.1} beside it"
            );
        }
    }
}
