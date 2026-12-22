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
        for (what, most) in [("position", 60.0), ("pose", 15.0), ("turns", 3.0)] {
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
