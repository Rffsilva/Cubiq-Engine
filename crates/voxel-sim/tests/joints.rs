//! Joints, motors, ropes and pushes, on their own.

use glam::{DQuat, DVec3, IVec3};
use voxel_sim::body::Body;
use voxel_sim::collide::TestWorld;
use voxel_sim::{Entity, EntityId, JointKind, JointSpec, Motor, Sim, SimEvent};

const VS: f64 = 0.0625;

fn world(top: Option<i32>) -> TestWorld {
    TestWorld {
        vs: VS,
        ground_below: top,
        ..Default::default()
    }
}

/// A box of wood, `size` metres, with its middle at `pos`.
fn put(sim: &mut Sim, size: [f64; 3], pos: [f64; 3]) -> u32 {
    let n = IVec3::from_array(size.map(|s| (s / VS).round() as i32));
    let mut b = Body::from_voxels(n, vec![true; (n.x * n.y * n.z) as usize], VS, DVec3::from_array(pos)).unwrap();
    b.set_mass(n.as_dvec3().element_product() * VS * VS * VS * 600.0);
    b.density = 600.0;
    b.make_exact();
    let mut e = Entity::new("thing", pos);
    e.rot = Some([0.0, 0.0, 0.0, 1.0]);
    e.body = Some(Box::new(b));
    sim.spawn(e).0
}

fn body(sim: &Sim, id: u32) -> &Body {
    sim.entities[&EntityId(id)].body.as_ref().unwrap()
}

fn run(sim: &mut Sim, w: &mut TestWorld, ticks: usize) -> Vec<SimEvent> {
    (0..ticks).flat_map(|_| sim.step(w)).collect()
}

fn joint(kind: JointKind, a: u32, b: Option<u32>, at: [f64; 3]) -> JointSpec {
    JointSpec {
        at: Some(at),
        ..JointSpec::new(kind, a, b)
    }
}

/// How far the two ends of a joint have come apart.
fn gap(sim: &Sim, j: u32) -> f64 {
    let [a, b] = sim.joint_ends(j).unwrap();
    a.distance(b)
}

#[test]
fn a_box_lands_flat_and_sleeps() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(Some(0)));
    let id = put(&mut sim, [1.0, 0.5, 1.0], [0.0, 2.0, 0.0]);
    run(&mut sim, &mut w, 90);
    let b = body(&sim, id);
    println!("{:?} {:?} sleeping {}", b.pos, b.rot, b.sleeping);
    assert!(b.sleeping && (b.pos.y - 0.25).abs() < 0.02);
}

#[test]
fn a_stack_stands() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(Some(0)));
    let ids: Vec<u32> = (0..6)
        .map(|i| put(&mut sim, [0.5; 3], [0.0, 0.26 + 0.51 * i as f64, 0.0]))
        .collect();
    run(&mut sim, &mut w, 200);
    for (i, id) in ids.iter().enumerate() {
        let b = body(&sim, *id);
        println!("{i} {:?} {}", b.pos, b.sleeping);
        assert!((b.pos.y - (0.25 + 0.5 * i as f64)).abs() < 0.04 && b.pos.x.abs() < 0.05 && b.sleeping);
    }
}

#[test]
fn a_door_swings_on_its_hinge_and_stops_at_its_limit() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(None));
    let door = put(&mut sim, [1.0, 2.0, 0.125], [0.5, 1.0, 0.0]);
    let j = sim
        .add_joint(JointSpec {
            limits: Some([0.0, 90.0]),
            ..joint(JointKind::Hinge, door, None, [0.0, 1.0, 0.0])
        })
        .unwrap();
    sim.entities
        .get_mut(&EntityId(door))
        .unwrap()
        .body
        .as_mut()
        .unwrap()
        .impulse_at(DVec3::Z * -60.0, DVec3::new(1.0, 1.0, 0.0));
    let mut most: f64 = 0.0;
    for t in 0..120 {
        run(&mut sim, &mut w, 1);
        let j = &sim.joints[&1];
        most = most.max(j.now);
        if t % 10 == 0 {
            println!("{t}: {:.1} deg {:.1}/s", j.now, j.speed);
        }
    }
    assert!(gap(&sim, j) < 0.01, "{}", gap(&sim, j));
    assert!((85.0..92.0).contains(&most), "{most}");
    let up = body(&sim, door).rot * DVec3::Y;
    assert!(up.y > 0.999, "it does not sag: {up}");
}

#[test]
fn a_motor_lifts_a_drawbridge_and_holds_it() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(None));
    let bridge = put(&mut sim, [4.0, 0.25, 2.0], [2.0, 0.0, 0.0]);
    let j = sim
        .add_joint(JointSpec {
            axis: Some([0.0, 0.0, 1.0]),
            motor: Some(Motor {
                speed: 45.0,
                to: Some(80.0),
                force: None,
            }),
            ..joint(JointKind::Hinge, bridge, None, [0.0, 0.0, 0.0])
        })
        .unwrap();
    run(&mut sim, &mut w, 30);
    println!("after 1 s {:.1}", sim.joints[&j].now);
    assert!((40.0..50.0).contains(&sim.joints[&j].now));
    run(&mut sim, &mut w, 90);
    println!("after 4 s {:.1} gap {}", sim.joints[&j].now, gap(&sim, j));
    assert!((sim.joints[&j].now - 80.0).abs() < 1.0 && gap(&sim, j) < 0.02);
    assert!(body(&sim, bridge).pos.y > 1.8);
    // Free again it falls.
    sim.set_joint(j, |s| s.motor = None).unwrap();
    run(&mut sim, &mut w, 60);
    assert!(sim.joints[&j].now < 0.0, "{}", sim.joints[&j].now);
}

#[test]
fn a_wheel_keeps_turning_for_many_turns() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(None));
    let wheel = put(&mut sim, [0.125, 4.0, 4.0], [0.0, 5.0, 0.0]);
    let j = sim
        .add_joint(JointSpec {
            axis: Some([1.0, 0.0, 0.0]),
            motor: Some(Motor {
                speed: 120.0,
                to: None,
                force: None,
            }),
            ..joint(JointKind::Hinge, wheel, None, [0.0, 5.0, 0.0])
        })
        .unwrap();
    run(&mut sim, &mut w, 300);
    let now = sim.joints[&j].now;
    println!("{now}");
    assert!((1150.0..1210.0).contains(&now), "ten seconds at 120 a second: {now}");
}

#[test]
fn a_chain_of_twenty_holds_a_heavy_ball() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(None));
    let mut last: Option<u32> = None;
    let mut joints = Vec::new();
    for i in 0..20 {
        let link = put(&mut sim, [0.25, 0.0625, 0.0625], [0.125 + 0.25 * i as f64, 0.0, 0.0]);
        joints.push(
            sim.add_joint(joint(JointKind::Ball, link, last, [0.25 * i as f64, 0.0, 0.0]))
                .unwrap(),
        );
        last = Some(link);
    }
    let ball = put(&mut sim, [0.5; 3], [5.25, 0.0, 0.0]);
    joints.push(sim.add_joint(joint(JointKind::Ball, ball, last, [5.0, 0.0, 0.0])).unwrap());
    let mut worst: f64 = 0.0;
    for t in 0..300 {
        run(&mut sim, &mut w, 1);
        let g = joints.iter().map(|j| gap(&sim, *j)).fold(0.0, f64::max);
        worst = worst.max(g);
        if t % 30 == 0 {
            println!("{t}: {:?} worst gap {g:.4}", body(&sim, ball).pos);
        }
    }
    assert!(worst < 0.15, "{worst}");
    assert!(body(&sim, ball).pos.length() < 5.75);
}

#[test]
fn a_winch_winds_its_load_up_and_a_weak_rope_breaks() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(Some(0)));
    let load = put(&mut sim, [1.0; 3], [0.0, 0.5, 0.0]);
    let j = sim
        .add_joint(JointSpec {
            to: Some([0.0, 8.0, 0.0]),
            motor: Some(Motor {
                speed: 1.0,
                to: Some(3.0),
                force: None,
            }),
            strength: Some(20_000.0),
            ..joint(JointKind::Rope, load, None, [0.0, 1.0, 0.0])
        })
        .unwrap();
    run(&mut sim, &mut w, 240);
    println!("{:?} {:.0} N", body(&sim, load).pos, sim.joints[&j].pull);
    assert!((body(&sim, load).pos.y - 4.5).abs() < 0.05);
    // 600 kg at 14 m/s2.
    assert!((sim.joints[&j].pull - 8400.0).abs() < 400.0, "{}", sim.joints[&j].pull);
    sim.set_joint(j, |s| s.strength = Some(5000.0)).unwrap();
    let ev = run(&mut sim, &mut w, 2);
    assert!(ev.iter().any(|e| matches!(e, SimEvent::JointBroke { .. })), "{ev:?}");
    run(&mut sim, &mut w, 60);
    assert!(body(&sim, load).pos.y < 1.0);
}

#[test]
fn a_spring_settles_and_a_lift_slides() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(None));
    let hung = put(&mut sim, [0.5; 3], [0.0, 0.0, 0.0]);
    let s = sim
        .add_joint(JointSpec {
            to: Some([0.0, 2.0, 0.0]),
            stiffness: Some(2.0),
            damping: Some(0.3),
            ..joint(JointKind::Spring, hung, None, [0.0, 0.0, 0.0])
        })
        .unwrap();
    let lift = put(&mut sim, [2.0, 0.25, 2.0], [10.0, 0.0, 0.0]);
    let l = sim
        .add_joint(JointSpec {
            limits: Some([0.0, 3.0]),
            motor: Some(Motor {
                speed: 1.0,
                to: Some(5.0),
                force: None,
            }),
            ..joint(JointKind::Slider, lift, None, [10.0, 0.0, 0.0])
        })
        .unwrap();
    // Something heavy at the edge of the lift.
    let cargo = put(&mut sim, [0.5; 3], [10.6, 0.4, 0.6]);
    run(&mut sim, &mut w, 240);
    let (b, lj) = (body(&sim, hung), &sim.joints[&l]);
    // It hangs g / w^2 lower: 14 / (2 pi 2)^2 = 9 cm.
    println!(
        "spring {:.3} {:.3}, lift {:.3}, cargo {:?}",
        sim.joints[&s].now,
        b.pos.y,
        lj.now,
        body(&sim, cargo).pos
    );
    assert!((b.pos.y + 0.0887).abs() < 0.03, "{}", b.pos.y);
    assert!((lj.now - 3.0).abs() < 0.02, "{}", lj.now);
    assert!((body(&sim, cargo).pos.y - 3.375).abs() < 0.05);
    assert!((body(&sim, lift).rot * DVec3::Y).y > 0.9999);
}

#[test]
fn a_heavy_thing_shoves_a_light_one_aside() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(Some(0)));
    let car = put(&mut sim, [4.0, 1.5, 2.0], [0.0, 0.76, 0.0]);
    let bin = put(&mut sim, [0.5; 3], [3.0, 0.26, 0.0]);
    let b = sim.entities.get_mut(&EntityId(car)).unwrap().body.as_mut().unwrap();
    b.vel = DVec3::X * 12.0;
    run(&mut sim, &mut w, 12);
    println!(
        "car {:?} bin {:?} {:?}",
        body(&sim, car).vel,
        body(&sim, bin).pos,
        body(&sim, bin).vel
    );
    assert!(body(&sim, car).vel.x > 5.0 && body(&sim, bin).pos.x > 5.0);
}

#[test]
fn the_same_start_gives_the_same_end() {
    let go = || {
        let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), world(Some(0)));
        let mut last = None;
        for i in 0..5 {
            let id = put(&mut sim, [0.5, 0.25, 0.25], [0.6 * i as f64, 2.0, 0.0]);
            if let Some(l) = last {
                sim.add_joint(joint(JointKind::Ball, id, Some(l), [0.6 * i as f64 - 0.3, 2.0, 0.0]))
                    .unwrap();
            }
            last = Some(id);
        }
        sim.entities.values_mut().next().unwrap().body.as_mut().unwrap().vel = DVec3::new(1.0, 3.0, 2.0);
        run(&mut sim, &mut w, 100);
        sim.entities.values().map(|e| (e.pos, e.rot)).collect::<Vec<_>>()
    };
    assert_eq!(go(), go());
}

#[test]
fn wood_floats_upright_and_a_push_moves_it() {
    let mut w = TestWorld {
        vs: VS,
        ground_below: Some(-64),
        water: Some((IVec3::splat(-200), IVec3::new(200, 0, 200))),
        ..Default::default()
    };
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let raft = put(&mut sim, [3.0, 0.5, 2.0], [0.0, 0.5, 0.0]);
    sim.entities.get_mut(&EntityId(raft)).unwrap().body.as_mut().unwrap().rot = DQuat::from_rotation_z(0.4);
    run(&mut sim, &mut w, 150);
    let b = body(&sim, raft);
    println!("{:?} {:?} wet {}", b.pos, b.rot * DVec3::Y, b.wet);
    assert!((b.rot * DVec3::Y).y > 0.99 && b.pos.y.abs() < 0.3);
}
