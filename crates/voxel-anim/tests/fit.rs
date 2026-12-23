//! Movements put on rigs as games have them: slow walks, small animals,
//! many legs, loops.

use glam::DVec3;
use voxel_anim::kata::{clip, clip_sized, going};
use voxel_anim::{Animator, Clip, LocalPose, Motion, Part, Playing, Rig, builtin_rig};
use voxel_kata::eyes::{Sight, gauges};
use voxel_kata::moves;

fn part(name: &str, parent: &str, pivot: [f64; 3], offset: [f64; 3]) -> Part {
    Part {
        name: name.into(),
        model: "box".into(),
        parent: (!parent.is_empty()).then(|| parent.into()),
        pivot,
        offset,
        carry: None,
    }
}

/// A cat of 0.24 m, and how big its parts are.
fn cat() -> (Rig, Vec<DVec3>) {
    let mut parts = vec![
        part("hips", "", [-0.13, 0.2, 0.0], [0.0; 3]),
        part("spine", "hips", [0.06, 0.005, 0.0], [0.05, 0.0, 0.0]),
        part("chest", "spine", [0.11, 0.0, 0.0], [0.02, 0.0, 0.0]),
        part("neck", "chest", [0.06, 0.04, 0.0], [0.015, 0.02, 0.0]),
        part("head", "neck", [0.03, 0.045, 0.0], [0.02, 0.02, 0.0]),
        part("tail", "hips", [-0.075, 0.04, 0.0], [-0.035, 0.045, 0.0]),
        part("tail2", "tail", [-0.07, 0.09, 0.0], [-0.02, 0.065, 0.0]),
        part("tail3", "tail2", [-0.035, 0.13, 0.0], [0.01, 0.05, 0.0]),
    ];
    let mut size = vec![
        DVec3::new(0.16, 0.15, 0.125),
        DVec3::new(0.2, 0.135, 0.115),
        DVec3::new(0.15, 0.15, 0.115),
        DVec3::splat(0.07),
        DVec3::splat(0.1),
        DVec3::new(0.09, 0.11, 0.03),
        DVec3::new(0.06, 0.14, 0.03),
        DVec3::new(0.04, 0.1, 0.03),
    ];
    for (s, z) in [("l", -1.0), ("r", 1.0)] {
        for (n, p, at, off) in [
            ("arm", "chest", [0.03, -0.03, 0.035 * z], [0.0, -0.035, 0.0]),
            ("elbow", "arm", [0.0, -0.075, 0.0], [0.0, -0.03, 0.0]),
            ("hand", "elbow", [0.0, -0.06, 0.0], [0.01, -0.02, 0.0]),
            ("leg", "hips", [-0.01, -0.02, 0.04 * z], [0.01, -0.04, 0.0]),
            ("knee", "leg", [0.025, -0.085, 0.0], [-0.02, -0.02, 0.0]),
            ("foot", "knee", [-0.045, -0.045, 0.0], [0.01, -0.025, 0.0]),
        ] {
            let up = if matches!(p, "chest" | "hips") {
                p.into()
            } else {
                format!("{p}_{s}")
            };
            parts.push(part(&format!("{n}_{s}"), &up, at, off));
            size.push(DVec3::new(0.04, 0.05, 0.04));
        }
    }
    let rig = Rig {
        description: String::new(),
        smooth: None,
        parts,
        clips: Default::default(),
    };
    (rig, size)
}

/// How deep the lowest part is in the floor, metres, and which one.
fn deepest(rig: &Rig, size: &[DVec3], c: &Clip) -> (f64, String, f64) {
    let mut worst = (0.0, String::new(), 0.0);
    for f in 0..=(c.length * 30.0) as usize {
        let t = f as f64 / 30.0;
        for (i, p) in rig.pose(&rig.sample(c, t)).iter().enumerate() {
            let up = p.rot.inverse() * DVec3::Y;
            let low = p.centre.y - (up * size[i] / 2.0).length();
            if low < -worst.0 {
                worst = (-low, rig.parts[i].name.clone(), t);
            }
        }
    }
    worst
}

#[test]
fn a_cat_sits_on_the_floor() {
    let (rig, size) = cat();
    for name in ["dog_sit", "dog_walk", "dog_trot"] {
        let kata = voxel_kata::parse(moves::source(name).unwrap()).unwrap();
        let (c, missed) = clip_sized(&rig, &kata, kata.looped, &|i| Some(size[i]));
        assert!(missed.is_empty(), "{name}: {missed:?}");
        let (deep, part, t) = deepest(&rig, &size, &c);
        println!("{name}: {part} {deep:.3} m in the floor at {t:.2} s");
        assert!(deep < 0.012, "{name}: {part} is {deep:.3} m in the floor at {t:.2} s");
    }
    // It does sit: the hips end near the floor, the chest stays up.
    let kata = voxel_kata::parse(moves::source("dog_sit").unwrap()).unwrap();
    let (c, _) = clip_sized(&rig, &kata, false, &|i| Some(size[i]));
    let end = rig.pose(&rig.sample(&c, c.length));
    let hips = end[0].centre.y;
    assert!((0.06..0.12).contains(&hips), "hips at {hips}");
    assert!(end[2].centre.y > hips + 0.06, "chest at {}", end[2].centre.y);
}

#[test]
fn slow_walks_keep_their_feet_where_they_stand() {
    let human = builtin_rig("human").unwrap();
    for name in ["walk", "sad_walk", "old_walk", "limp"] {
        let kata = voxel_kata::parse(moves::source(name).unwrap()).unwrap();
        let (c, _) = clip(&human, &kata, true);
        let m = going(&human, &c);
        let placed = m.all_placed();
        for foot in ["foot_l", "foot_r"] {
            let i = m.body.index(foot).unwrap();
            let rest = m.body.rest()[i].y;
            // The longest time the ankle is as low as in standing.
            let (mut best, mut from) = (0..0, 0);
            for (f, p) in placed.iter().enumerate() {
                if p.at[i].y > rest + 0.012 {
                    from = f + 1;
                } else if f + 1 - from > best.len() {
                    best = from..f + 1;
                }
            }
            // Landing and leaving roll the ankle; between, it stands still.
            let k = best.len() / 5;
            let on = &placed[best.start + k..best.end - k];
            assert!(on.len() > 4, "{name} {foot}: {best:?}");
            let far = on.iter().map(|p| p.at[i].distance(on[0].at[i])).fold(0.0, f64::max);
            assert!(far < 0.012, "{name}: {foot} creeps {:.1} mm", far * 1000.0);
        }
    }
}

#[test]
fn many_legs_on_the_spot_are_not_called_sliding() {
    let kata = voxel_kata::parse(moves::source("insect_walk").unwrap()).unwrap();
    let b = &kata.body;
    for size in [1.0, 4.0] {
        let mut parts: Vec<Part> = (b.bones.iter().enumerate())
            .map(|(i, x)| {
                let tip = x.tip.filter(|_| b.children(i).next().is_none()).unwrap_or_default();
                let up = x.parent.map_or("", |p| b.bones[p].name.as_str());
                part(&x.name, up, (x.at * size).to_array(), (tip * size / 2.0).to_array())
            })
            .collect();
        // Something tall on its back does not make its feet stand higher.
        parts.push(part("mast", "chest", [0.0; 3], [0.0, 0.4 * size, 0.0]));
        let rig = Rig {
            description: String::new(),
            smooth: None,
            parts,
            clips: Default::default(),
        };
        let (c, _) = clip(&rig, &kata, true);
        assert!(c.speed.is_some());
        let s = Sight::new(&going(&rig, &c));
        let g = gauges(&s);
        assert!(g.skate < 0.15 && g.slip < 0.1 && g.glide < 0.1, "{g:?}");
        for (i, on) in &s.feet {
            let share = on.iter().filter(|x| **x).count() as f64 / on.len() as f64;
            assert!((0.3..0.6).contains(&share), "{}: down {share:.2} of the time", b.bones[*i].name);
        }
    }
}

#[test]
fn a_key_a_hair_past_the_end_is_the_end() {
    let mut rig = cat().0;
    let key = |t: f64| voxel_anim::Key {
        t,
        rot: [0.0, 0.0, t],
        pos: [0.0; 3],
        ease: Default::default(),
    };
    let c = Clip {
        length: 1.526,
        looping: false,
        tracks: [("hips".to_string(), vec![key(0.0), key(1.53)])].into(),
        events: Vec::new(),
        speed: None,
    };
    rig.clips.insert("wag".into(), c);
    assert_eq!(rig.check(), Vec::<String>::new());
    rig.tidy();
    assert_eq!(rig.clips["wag"].tracks["hips"][1].t, 1.526);
    rig.clips.get_mut("wag").unwrap().tracks.get_mut("hips").unwrap()[1].t = 1.6;
    assert_eq!(rig.check().len(), 1);
}

#[test]
fn a_swing_over_the_torso_leaves_the_legs_running() {
    let mut rig = builtin_rig("player").unwrap();
    let kata = voxel_kata::parse(moves::source("slash").unwrap()).unwrap();
    let slash = clip(&rig, &kata, true).0;
    let long = slash.length;
    rig.clips.insert("slash".into(), slash);
    let part = |n: &str| rig.part_index(n).unwrap();
    let off = |a: &LocalPose, b: &LocalPose, n: &str| a.0[part(n)].0.angle_between(b.0[part(n)].0).to_degrees();
    let run = Motion {
        speed: 5.0,
        on_ground: true,
        rise: 0.0,
    };
    let start = 2.0;
    let cut = Playing {
        over: Some("torso"),
        until: Some(start + long),
        ..Playing::new("slash", start)
    };
    let (mut plain, mut both) = (Animator::default(), Animator::default());
    let (mut swung, mut last): (f64, Option<LocalPose>) = (0.0, None);
    for f in 0..240 {
        let t = f as f64 / 60.0;
        plain.go(&rig, run, t);
        both.go(&rig, run, t);
        both.play_over((t >= start && t < start + long).then_some(cut), t);
        let (a, b) = (plain.local_pose(&rig, t), both.local_pose(&rig, t));
        for leg in ["hips", "leg_l", "knee_r", "foot_l"] {
            assert!(off(&a, &b, leg) < 1e-3, "{leg} at {t}");
        }
        let arm = off(&a, &b, "arm_r");
        swung = swung.max(arm);
        if t < start || t > start + long {
            assert!(arm < 1e-3, "{arm} at {t}");
        }
        // It comes and goes without a jump.
        if let Some(l) = &last {
            assert!(off(l, &b, "arm_r") < 45.0, "{} at {t}", off(l, &b, "arm_r"));
        }
        last = Some(b);
    }
    assert!(swung > 40.0, "{swung}");
    // Pictures of a game show the same, with no history.
    let still = rig.pose_with(Some("run"), Some(cut), start + long / 2.0);
    let legs = rig.pose_at(Some(("run", 0.0)), start + long / 2.0);
    assert!(off(&still, &legs, "knee_l") < 1e-6 && off(&still, &legs, "arm_r") > 10.0);
    assert!(rig.branch("nose").is_none());
}

#[test]
fn a_clip_taken_off_fades() {
    let rig = builtin_rig("human").unwrap();
    let arm = rig.part_index("arm_r").unwrap();
    let mut a = Animator::default();
    a.play(Some("idle"), 0.0);
    let idle = a.local_pose(&rig, 1.0).0[arm].0;
    let over = Playing {
        over: Some("arm_r"),
        ..Playing::new("run", 1.0)
    };
    a.play_over(Some(over), 1.0);
    a.local_pose(&rig, 1.4);
    a.play_over(None, 1.4);
    let from = |p: LocalPose| p.0[arm].0.angle_between(idle).to_degrees();
    let (soon, later) = (from(a.local_pose(&rig, 1.401)), from(a.local_pose(&rig, 1.6)));
    assert!(soon > 5.0 && later < 2.0, "{soon} {later}");
}

#[test]
fn rig_files_keep_their_numbers_together() {
    let mut rig = builtin_rig("human").unwrap();
    let text = voxel_anim::to_text(&rig).unwrap();
    assert_eq!(voxel_anim::parse(&text).unwrap(), rig);
    let (lines, keys) = (
        text.lines().count(),
        rig.clips.values().flat_map(|c| c.tracks.values()).map(Vec::len).sum::<usize>(),
    );
    assert!(lines < keys * 6, "{lines} lines for {keys} keys");
    // Words that look like numbers in a file stay as they are.
    rig.description = "odd = [\n1.0,\n]\nwords".into();
    assert_eq!(voxel_anim::parse(&voxel_anim::to_text(&rig).unwrap()).unwrap(), rig);
}
