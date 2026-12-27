//! Vehicles on their wheels and boats on the water.

use glam::{DVec3, IVec3};
use voxel_sim::body::Body;
use voxel_sim::collide::TestWorld;
use voxel_sim::exact;
use voxel_sim::vehicle::{Controls, Vehicle, VehicleKind, VehicleSpec, WheelSpec};
use voxel_sim::{Entity, EntityId, Sim, SimEvent};

const VS: f64 = 0.0625;

fn world(solid: impl Fn(IVec3) -> bool, lo: [i32; 3], hi: [i32; 3]) -> TestWorld {
    let mut w = TestWorld {
        vs: VS,
        ground_below: Some(0),
        ..Default::default()
    };
    for x in lo[0]..hi[0] {
        for y in lo[1]..hi[1] {
            for z in lo[2]..hi[2] {
                let v = IVec3::new(x, y, z);
                if solid(v) {
                    w.solid.insert(v);
                }
            }
        }
    }
    w
}

fn flat() -> TestWorld {
    world(|_| false, [0; 3], [0; 3])
}

/// A van like the one of the benchmark: 3.6 m long, 1.8 wide, 1.6 high on
/// wheels of 36 cm.
fn van(sim: &mut Sim, at: [f64; 3], yaw: f64, change: impl FnOnce(&mut VehicleSpec)) -> u32 {
    let wheel = |x: f64, z: f64| WheelSpec {
        at: [x, 0.36, z],
        radius: 0.36,
        width: None,
        steer: None,
        drive: None,
        part: None,
        model: Some("wheel".into()),
    };
    let mut spec = VehicleSpec {
        wheels: vec![wheel(1.1, 0.78), wheel(1.1, -0.78), wheel(-1.15, 0.78), wheel(-1.15, -0.78)],
        ..Default::default()
    };
    change(&mut spec);
    let size = DVec3::new(3.6, 1.6, 1.8);
    let n = (size / VS).round().as_ivec3();
    let up = 0.4 + size.y * 0.5;
    let foot = DVec3::from_array(at);
    let mut b = Body::from_voxels(n, vec![true; (n.x * n.y * n.z) as usize], VS, foot + DVec3::Y * up).unwrap();
    b.rot = exact::facing(yaw);
    b.set_mass(1400.0);
    b.density = if spec.kind == VehicleKind::Boat { 350.0 } else { 700.0 };
    b.com = DVec3::new(0.0, -0.35, 0.0);
    b.origin = DVec3::NEG_Y * up;
    b.make_exact();
    b.vehicle = Some(Box::new(Vehicle::new(spec, &mut b, DVec3::NEG_Y * up).unwrap()));
    let mut e = Entity::new("van", at);
    e.rot = Some(b.rot.to_array());
    e.body = Some(Box::new(b));
    sim.spawn(e).0
}

fn body(sim: &Sim, id: u32) -> &Body {
    sim.entities[&EntityId(id)].body.as_ref().unwrap()
}

fn drive(sim: &mut Sim, id: u32, throttle: f64, steer: f64) {
    let c = Controls {
        throttle,
        steer,
        ..Default::default()
    };
    set(sim, id, c);
}

fn set(sim: &mut Sim, id: u32, c: Controls) {
    let b = sim.entities.get_mut(&EntityId(id)).unwrap().body.as_mut().unwrap();
    b.vehicle.as_mut().unwrap().controls = Some(c);
}

fn run(sim: &mut Sim, w: &mut TestWorld, ticks: usize) -> Vec<SimEvent> {
    (0..ticks).flat_map(|_| sim.step(w)).collect()
}

fn lean(sim: &Sim, id: u32) -> f64 {
    exact::heading(body(sim, id).rot).1
}

fn foot(sim: &Sim, id: u32) -> DVec3 {
    body(sim, id).entity_pos()
}

#[test]
fn it_stands_on_its_wheels_and_sleeps() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), flat());
    let id = van(&mut sim, [0.0, 0.0, 0.0], 30.0, |_| {});
    run(&mut sim, &mut w, 90);
    let (p, l) = (foot(&sim, id), lean(&sim, id));
    println!("{p:?} lean {l} asleep {}", body(&sim, id).sleeping);
    assert!(p.length() < 0.02 && l < 0.5 && body(&sim, id).sleeping);
}

#[test]
fn it_speeds_up_turns_and_brakes() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), flat());
    let id = van(&mut sim, [0.0; 3], 0.0, |_| {});
    drive(&mut sim, id, 1.0, 0.0);
    let mut to_60 = 0;
    for t in 0..300 {
        run(&mut sim, &mut w, 1);
        if to_60 == 0 && body(&sim, id).vel.x > 12.0 {
            to_60 = t;
        }
    }
    let v = body(&sim, id).vel.length();
    println!("12 m/s after {:.1} s, then {v:.1} m/s, z {}", to_60 as f64 / 30.0, foot(&sim, id).z);
    assert!((14.0..18.5).contains(&v) && (30..100).contains(&to_60) && foot(&sim, id).z.abs() < 0.1);
    // Steering right goes towards +z, and it does not fall over.
    drive(&mut sim, id, 0.6, 1.0);
    let mut most = 0.0f64;
    for _ in 0..240 {
        run(&mut sim, &mut w, 1);
        most = most.max(lean(&sim, id));
    }
    let yaw = exact::heading(body(&sim, id).rot).0;
    println!("leans {most:.1}, yaw {yaw:.0}, at {:?}", foot(&sim, id));
    assert!(foot(&sim, id).z > 5.0 && most < 25.0 && most > 0.5);
    set(
        &mut sim,
        id,
        Controls {
            brake: 1.0,
            ..Default::default()
        },
    );
    let (from, v) = (foot(&sim, id), body(&sim, id).vel.length());
    run(&mut sim, &mut w, 60);
    let far = foot(&sim, id).distance(from);
    println!("stops from {v:.1} m/s in {far:.1} m, now {}", body(&sim, id).vel.length());
    assert!(body(&sim, id).vel.length() < 0.1 && far < v * v / 12.0);
}

#[test]
fn a_high_one_falls_over_when_the_game_wants_that() {
    for (roll, falls) in [(0.2, false), (1.0, true)] {
        let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), flat());
        let id = van(&mut sim, [0.0; 3], 0.0, |s| (s.roll, s.grip) = (roll, 1.5));
        sim.entities.get_mut(&EntityId(id)).unwrap().body.as_mut().unwrap().com = DVec3::Y * 0.3;
        drive(&mut sim, id, 1.0, 0.0);
        run(&mut sim, &mut w, 100);
        drive(&mut sim, id, 1.0, 1.0);
        let mut most = 0.0f64;
        for _ in 0..90 {
            run(&mut sim, &mut w, 1);
            most = most.max(lean(&sim, id));
        }
        println!("roll {roll}: leans {most:.0}");
        assert_eq!(most > 60.0, falls);
    }
}

#[test]
fn it_climbs_kerbs_and_steps_and_is_stopped_by_walls() {
    // A kerb of 19 cm at 6 m, stairs of one voxel up to 1.5 m, a wall.
    let up = |v: IVec3| {
        let x = v.x as f64 * VS;
        let top = if x < 6.0 {
            0.0
        } else if x < 12.0 {
            0.19
        } else {
            (0.19 + (x - 12.0) * 0.3).min(1.5)
        };
        (v.y as f64) * VS < top || x > 25.0
    };
    let mut w = world(up, [90, 0, -40], [420, 60, 40]);
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let id = van(&mut sim, [0.0; 3], 0.0, |_| {});
    drive(&mut sim, id, 0.6, 0.0);
    let mut most = 0.0f64;
    let mut hit = 0.0f64;
    for _ in 0..240 {
        for e in run(&mut sim, &mut w, 1) {
            if let SimEvent::Impact { speed, .. } = e {
                hit = hit.max(speed);
            }
        }
        most = most.max(lean(&sim, id));
    }
    let p = foot(&sim, id);
    println!("{p:?} leaned {most:.0}, hit at {hit:.1}");
    assert!((p.y - 1.5).abs() < 0.15 && p.x > 22.0 && p.x < 23.4 && most < 35.0 && hit > 4.0);
}

#[test]
fn a_tree_on_one_side_turns_it_round() {
    let mut w = world(|_| true, [160, 0, 8], [168, 60, 16]);
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let id = van(&mut sim, [0.0; 3], 0.0, |_| {});
    drive(&mut sim, id, 1.0, 0.0);
    run(&mut sim, &mut w, 75);
    let yaw = exact::heading(body(&sim, id).rot).0;
    println!("{:?} yaw {yaw:.0}", foot(&sim, id));
    assert!(yaw > 8.0, "it swings round the tree: {yaw}");
}

#[test]
fn it_stays_on_a_hill_and_pushes_a_crate() {
    let up = |v: IVec3| (v.y as f64) * VS < (v.x as f64 * VS) * 0.3 && v.x > 0;
    let mut w = world(up, [0, 0, -30], [300, 90, 30]);
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let id = van(&mut sim, [6.0, 2.8, 0.0], 0.0, |_| {});
    run(&mut sim, &mut w, 60);
    let a = foot(&sim, id);
    run(&mut sim, &mut w, 200);
    let b = foot(&sim, id);
    println!("{a:?} {b:?} lean {}", lean(&sim, id));
    assert!(a.distance(b) < 0.1 && (lean(&sim, id) - 16.7).abs() < 4.0);
    // Up it goes.
    drive(&mut sim, id, 1.0, 0.0);
    run(&mut sim, &mut w, 60);
    assert!(foot(&sim, id).x > b.x + 4.0, "{:?}", foot(&sim, id));
}

#[test]
fn a_bicycle_stays_up_and_a_boat_goes_where_it_is_steered() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), flat());
    let id = van(&mut sim, [0.0; 3], 0.0, |s| {
        s.wheels.truncate(3);
        s.wheels.remove(1);
        s.wheels.iter_mut().for_each(|w| w.at[2] = 0.0);
    });
    drive(&mut sim, id, 0.7, 0.0);
    run(&mut sim, &mut w, 90);
    drive(&mut sim, id, 0.7, 0.5);
    let mut most = 0.0f64;
    for _ in 0..90 {
        run(&mut sim, &mut w, 1);
        most = most.max(lean(&sim, id));
    }
    println!("bicycle leans {most:.0} into the bend, at {:?}", foot(&sim, id));
    assert!((5.0..55.0).contains(&most) && foot(&sim, id).z > 2.0);

    let mut sim = Sim::new(&[], DVec3::ZERO);
    let mut w = TestWorld {
        vs: VS,
        ground_below: Some(-160),
        water: Some((IVec3::new(-2000, -160, -2000), IVec3::new(2000, 0, 2000))),
        ..Default::default()
    };
    let id = van(&mut sim, [0.0, -0.9, 0.0], 0.0, |s| {
        s.kind = VehicleKind::Boat;
        s.wheels.clear();
        s.top_speed = 9.0;
    });
    run(&mut sim, &mut w, 60);
    let y = foot(&sim, id).y;
    drive(&mut sim, id, 1.0, 0.0);
    run(&mut sim, &mut w, 150);
    let v = body(&sim, id).vel;
    println!("floats at {y:.2}, goes {v:?}");
    assert!(y < -0.5 && y > -1.6 && (6.0..9.5).contains(&v.x));
    drive(&mut sim, id, 1.0, 1.0);
    run(&mut sim, &mut w, 45);
    let (yaw, lean) = exact::heading(body(&sim, id).rot);
    println!("yaw {yaw:.0} lean {lean:.0}");
    assert!((40.0..100.0).contains(&yaw) && lean < 25.0);
}

fn walks(seq: u32, dir: [f64; 2], yaw: f64) -> voxel_sim::Input {
    voxel_sim::Input::new(seq, dir, yaw, 0.0, false, false)
}

#[test]
fn a_player_gets_in_drives_and_gets_out() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::new(0.0, 0.0, 3.0)), flat());
    let id = van(&mut sim, [0.0; 3], 90.0, |_| {});
    let (pid, me, _) = sim.join("ann", &mut w);
    run(&mut sim, &mut w, 5);
    let seat = voxel_sim::riding::Seat {
        on: EntityId(id),
        at: DVec3::new(0.5, 0.6, -0.4),
        yaw: 0.0,
        drives: true,
        toward: false,
        eye: 1.2,
    };
    sim.sit(me, seat).unwrap();
    // Looking along +z, the way it faces: forward.
    for s in 1..90 {
        sim.push_input(pid, walks(s, [0.0, 1.0], 90.0));
        run(&mut sim, &mut w, 1);
    }
    let (at, van_at) = (sim.entities[&me].pos(), foot(&sim, id));
    println!("van {van_at:?} ann {at:?}");
    assert!(van_at.z > 15.0 && at.distance(van_at) < 1.0 && at.y > 0.5);
    assert_eq!(sim.params_of(me).seat.unwrap().on, id);
    let out = sim.stand(&mut w, me, None).unwrap();
    let side = (out - foot(&sim, id)).x.abs();
    println!("out {out:?}");
    assert!(side > 1.1 && out.y < 0.2 && sim.params_of(me).seat.is_none());
    // Nobody drives: it stops.
    run(&mut sim, &mut w, 90);
    assert!(body(&sim, id).vel.length() < 0.05);
}

#[test]
fn somebody_in_the_way_is_run_over_and_a_raft_carries() {
    let (mut sim, mut w) = (Sim::new(&[], DVec3::new(12.0, 0.0, 0.0)), flat());
    let id = van(&mut sim, [0.0; 3], 0.0, |_| {});
    let (_, me, _) = sim.join("ann", &mut w);
    drive(&mut sim, id, 1.0, 0.0);
    let events = run(&mut sim, &mut w, 90);
    let hit = events.iter().find_map(|e| match e {
        SimEvent::RunInto { entity, by, speed } if *entity == me && by.0 == id => Some(*speed),
        _ => None,
    });
    println!("{hit:?} {:?}", sim.entities[&me].pos());
    assert!(hit.unwrap() > 6.0 && sim.entities[&me].pos().x > 14.0);

    // Standing on the roof of one that drives slowly.
    let (mut sim, mut w) = (Sim::new(&[], DVec3::new(-0.5, 2.05, 0.0)), flat());
    let id = van(&mut sim, [0.0; 3], 0.0, |s| s.top_speed = 3.0);
    let (_, me, _) = sim.join("ann", &mut w);
    sim.entities.get_mut(&me).unwrap().character.as_mut().unwrap().pos = [-0.5, 2.3, 0.0];
    run(&mut sim, &mut w, 15);
    drive(&mut sim, id, 0.4, 0.0);
    run(&mut sim, &mut w, 150);
    let (at, van_at) = (sim.entities[&me].pos(), foot(&sim, id));
    println!("{at:?} on {van_at:?}");
    assert!(van_at.x > 6.0 && (at.x - van_at.x + 0.5).abs() < 0.6 && at.y > 1.95);
}

#[test]
fn a_light_thing_it_knocks_over_is_no_crash() {
    // A cone of 6 kg, asleep, and a crate as heavy as the van.
    for (kg, hard) in [(6.0, false), (1400.0, true)] {
        for z in [0.0, 0.7] {
            let (mut sim, mut w) = (Sim::new(&[], DVec3::ZERO), flat());
            let id = van(&mut sim, [0.0; 3], 0.0, |_| {});
            let n = IVec3::splat(if hard { 16 } else { 7 });
            let half = n.y as f64 * VS * 0.5;
            let mut b = Body::from_voxels(n, vec![true; (n.x * n.y * n.z) as usize], VS, DVec3::new(20.0, half, z)).unwrap();
            b.set_mass(kg);
            b.make_exact();
            let mut e = Entity::new("cone", [20.0, half, z]);
            e.rot = Some([0.0, 0.0, 0.0, 1.0]);
            e.body = Some(Box::new(b));
            let cone = sim.spawn(e).0;
            run(&mut sim, &mut w, 40);
            drive(&mut sim, id, 1.0, 0.0);
            let (mut mine, mut its) = (0.0f64, 0.0f64);
            for e in run(&mut sim, &mut w, 110) {
                if let SimEvent::Impact { entity, speed } = e {
                    if entity.0 == id {
                        mine = mine.max(speed);
                    } else if entity.0 == cone {
                        its = its.max(speed);
                    }
                }
            }
            println!("{kg} kg at {z}: van {mine:.1}, thing {its:.1}, van at {:?}", foot(&sim, id));
            assert!(its > 6.0, "{its}");
            assert_eq!(mine > 5.0, hard, "{mine}");
        }
    }
}
