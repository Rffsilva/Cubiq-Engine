use voxel_animal::{Body, Form, Size, base, bases, pose, poses};

/// Every edge of every piece is shared by two faces going opposite ways.
#[test]
fn all_bases_in_all_poses_are_closed_pieces_on_the_ground() {
    assert!(bases().len() >= 20);
    for b in bases() {
        for p in poses() {
            let a = Body::new(b, &Form::default(), p, Size::Long(1.0));
            let mut low = f32::MAX;
            for c in &a.pieces {
                let mut sum = std::collections::HashMap::<(u32, u32), i32>::new();
                for t in &c.faces {
                    for k in 0..3 {
                        let (x, y) = (t[k], t[(k + 1) % 3]);
                        *sum.entry((x.min(y), x.max(y))).or_default() += if x < y { 1 } else { -1 };
                    }
                }
                assert!(sum.values().all(|n| *n == 0), "{} {} {}", b.name, p.name, a.joints[c.joint].name);
                for q in &c.points {
                    assert!(q.is_finite(), "{} {}", b.name, p.name);
                    let turn = a.joints[c.joint].frame * c.along;
                    low = low.min(turn.transform_point3(*q).y);
                }
            }
            assert!(low.abs() < 0.003, "{} {}: {low}", b.name, p.name);
        }
    }
}

#[test]
fn proportions_change_what_they_name() {
    let (cat, stand) = (base("tiger").unwrap(), pose("stand").unwrap());
    let long = |f: Form| {
        let a = Body::new(cat, &f, stand, Size::Long(1.0));
        let at = |n: &str| a.joints[a.joint(n).unwrap()].frame.translation;
        let neck = at("neck").distance(at("head")) / a.unit;
        let leg = at("arm_r").distance(at("elbow_r")) / a.unit;
        (neck, leg)
    };
    let (neck, leg) = long(Form::default());
    let (neck2, leg2) = long(Form {
        neck: 2.0,
        leg: [1.5; 2],
        ..Form::default()
    });
    assert!((neck2 / neck - 2.0).abs() < 1e-3, "{}", neck2 / neck);
    assert!((leg2 / leg - 1.5).abs() < 0.02, "{}", leg2 / leg);
}

#[test]
fn the_back_is_as_high_as_said_in_any_pose() {
    for p in ["stand", "sit", "run"] {
        let a = Body::new(base("wolf").unwrap(), &Form::default(), pose(p).unwrap(), Size::Back(0.8));
        assert!((a.back - 0.8).abs() < 1e-4);
    }
    let a = Body::new(base("wolf").unwrap(), &Form::default(), pose("sit").unwrap(), Size::Tall(0.8));
    assert!((a.tall - 0.8).abs() < 1e-4);
}

/// Evenness is the mean angle between a face and the next.
#[test]
fn soft_evens_the_skin_and_keeps_the_joints() {
    let (cat, stand) = (base("tiger").unwrap(), pose("stand").unwrap());
    let make = |soft: f32| {
        let a = Body::new(cat, &Form { soft, ..Form::default() }, stand, Size::Long(1.0));
        let (mut sum, mut n) = (0.0, 0.0f32);
        for c in &a.pieces {
            let mut at = std::collections::HashMap::new();
            for t in &c.faces {
                let [p, q, r] = t.map(|i| c.points[i as usize]);
                let way = (q - p).cross(r - p).normalize_or_zero();
                for k in 0..3 {
                    if let Some(o) = at.insert((t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3])), way) {
                        sum += way.dot(o).clamp(-1.0, 1.0).acos();
                        n += 1.0;
                    }
                }
            }
        }
        let head = a.joints[a.joint("head").unwrap()].frame.translation - a.joints[0].frame.translation;
        (sum / n, head / a.unit)
    };
    let (hard, soft) = (make(0.0), make(0.7));
    assert!(soft.0 < hard.0 * 0.9, "{} {}", soft.0, hard.0);
    assert!(soft.1.distance(hard.1) < 1e-3);
}

/// The trunk rises only as far as the forelegs reach the ground.
#[test]
fn who_sits_has_fore_and_hind_paws_on_the_ground() {
    for name in ["hound", "shepherd", "cat", "tiger", "bear", "horse", "rabbit"] {
        let a = Body::new(
            base(name).unwrap_or_else(|| panic!("{name}")),
            &Form::default(),
            pose("sit").unwrap(),
            Size::Long(1.0),
        );
        for paw in ["toe_r", "toe_l", "fingers_r", "fingers_l"] {
            let j = a.joint(paw).unwrap();
            let low = a.pieces.iter().filter(|c| c.joint == j).flat_map(|c| {
                let turn = a.joints[j].frame * c.along;
                c.points.iter().map(move |q| turn.transform_point3(*q).y)
            });
            let low = low.fold(f32::MAX, f32::min);
            assert!(low < 0.03, "{name} {paw}: {low}");
        }
    }
}
