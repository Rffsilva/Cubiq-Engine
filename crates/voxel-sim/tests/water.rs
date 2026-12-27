//! Water in the simulation: liquid voxels are not solid, characters float
//! and swim, bodies float or sink by density, and scripts hear about it.

use glam::{DVec3, IVec3};
use voxel_sim::body::Body;
use voxel_sim::collide::{TestWorld, overlaps_solid};
use voxel_sim::controller::{self, CharacterParams, CharacterState, Input};
use voxel_sim::{Aabb, Entity, NavParams, Sim, SimEvent, VoxelWorld, nav};

const VS: f64 = 0.0625;

/// A 4 x 4 m pond, 2 m deep, in flat ground whose top is at y = 0. The
/// water stands 0.25 m below the banks.
fn pond() -> TestWorld {
    let mut w = TestWorld {
        vs: VS,
        ground_below: Some(-32),
        water: Some((IVec3::new(-32, -32, -32), IVec3::new(32, -4, 32))),
        ..Default::default()
    };
    for x in -96..96 {
        for z in -96..96 {
            if (-32..32).contains(&x) && (-32..32).contains(&z) {
                continue;
            }
            for y in -32..0 {
                w.solid.insert(IVec3::new(x, y, z));
            }
        }
    }
    w
}

fn run(w: &mut TestWorld, s: &mut CharacterState, ticks: u32, input: Input) {
    let p = CharacterParams::default();
    for _ in 0..ticks {
        *s = controller::step(w, &p, s, &input);
    }
}

#[test]
fn liquid_is_not_solid_for_boxes_rays_or_paths() {
    let mut w = pond();
    let in_water = IVec3::new(0, -10, 0);
    assert!(w.liquid(in_water) && !w.solid(in_water));
    // A box in the water touches nothing solid.
    let b = Aabb::standing(DVec3::new(0.0, -1.5, 0.0), 0.3, 1.0);
    assert!(!overlaps_solid(&mut w, &b));
    // A ray shot down passes through the water and stops at the bed.
    let (d, _) = voxel_sim::hit::ray_voxels(&mut w, DVec3::new(0.0, 1.0, 0.0), DVec3::NEG_Y, 10.0).unwrap();
    assert!((d - 3.0).abs() < 1e-6, "the bed is 3 m below: {d}");
    // Sight lines cross the pond under water.
    assert!(nav::line_of_sight(&mut w, DVec3::new(-1.5, -1.0, 0.0), DVec3::new(1.5, -1.0, 0.0)));
    // Nobody stands on the water, and the deep bed is not a floor for
    // walkers; the bank is.
    let p = NavParams::default();
    assert_eq!(nav::floor_near(&mut w, &p, DVec3::new(0.0, -0.25, 0.0), 0.5, 0.5), None);
    assert!(!nav::fits(&mut w, &p, DVec3::new(0.0, -2.0, 0.0)));
    assert!(nav::fits(&mut w, &p, DVec3::new(3.0, 0.0, 0.0)));
    // A walk across goes round the pond, not through it.
    let path = nav::find_path(&mut w, &p, DVec3::new(-3.5, 0.0, 0.0), DVec3::new(3.5, 0.0, 0.0)).unwrap();
    assert!(
        path.points.iter().all(|q| q.pos[0].abs() >= 1.7 || q.pos[2].abs() >= 1.7),
        "{path:?}"
    );
}

#[test]
fn a_character_falls_in_floats_and_swims_out() {
    let mut w = pond();
    let p = CharacterParams::default();
    let mut s = CharacterState::at(DVec3::new(0.0, 2.0, 0.0));
    run(&mut w, &mut s, 240, Input::default());
    // Floating: off the bed, head above the water (surface at -0.25 m),
    // and still.
    assert!(!s.on_ground, "{s:?}");
    let wet = controller::submerged(&mut w, &p, s.pos());
    assert!((0.6..0.8).contains(&wet), "about 70% under: {wet}");
    assert!(s.pos[1] > -1.9 && s.pos[1] + p.eye_height > -0.25, "{s:?}");
    assert!(s.vel[1].abs() < 0.05, "{s:?}");
    let rest = s.pos[1];

    // The jump button swims up; letting go sinks back to floating.
    run(&mut w, &mut s, 30, Input::new(1, [0.0, 0.0], 0.0, 0.0, true, false));
    assert!(s.pos[1] > rest + 0.3, "{} from {rest}", s.pos[1]);
    run(&mut w, &mut s, 200, Input::default());
    assert!((s.pos[1] - rest).abs() < 0.05, "{} from {rest}", s.pos[1]);

    // Swimming is slower than walking.
    let x0 = s.pos[0];
    run(&mut w, &mut s, 15, Input::new(2, [1.0, 0.0], 0.0, 0.0, false, false));
    let v = (s.pos[0] - x0) / 0.5;
    assert!(v > 1.0 && v <= p.swim_speed + 1e-9, "{v}");

    // Swimming on to the bank climbs out of the water and walks away.
    let mut ticks = 0;
    while !(s.on_ground && s.pos[0] > 2.5) && ticks < 60 {
        run(&mut w, &mut s, 1, Input::new(3, [1.0, 0.0], 0.0, 0.0, false, false));
        ticks += 1;
    }
    assert!(s.on_ground && s.pos[0] > 2.5 && s.pos[1].abs() < 1e-3, "{s:?}");
    assert_eq!(controller::submerged(&mut w, &p, s.pos()), 0.0);
}

#[test]
fn wading_in_shallow_water_still_walks_and_jumps() {
    // Knee-deep water over flat ground.
    let mut w = TestWorld {
        vs: VS,
        ground_below: Some(0),
        water: Some((IVec3::new(-400, 0, -400), IVec3::new(400, 6, 400))),
        ..Default::default()
    };
    let p = CharacterParams::default();
    let mut s = CharacterState::at(DVec3::new(0.0, 0.5, 0.0));
    run(&mut w, &mut s, 30, Input::default());
    assert!(s.on_ground && s.pos[1].abs() < 1e-3, "{s:?}");
    let x0 = s.pos[0];
    run(&mut w, &mut s, 30, Input::new(1, [1.0, 0.0], 0.0, 0.0, false, false));
    let dx = s.pos[0] - x0;
    assert!(dx > 2.5 && dx < p.walk_speed, "slower than on dry land: {dx}");
    let mut top: f64 = 0.0;
    s = controller::step(&mut w, &p, &s, &Input::new(2, [0.0, 0.0], 0.0, 0.0, true, false));
    for _ in 0..40 {
        s = controller::step(&mut w, &p, &s, &Input::default());
        top = top.max(s.pos[1]);
    }
    assert!(top > 0.6, "{top}");
}

/// The simulation with one player, and the events of `ticks` steps.
fn steps(sim: &mut Sim, w: &mut TestWorld, ticks: u32) -> Vec<SimEvent> {
    (0..ticks).flat_map(|_| sim.step(w)).collect()
}

#[test]
fn the_sim_reports_entering_and_leaving_water() {
    let mut w = pond();
    let mut sim = Sim::new(&[], DVec3::new(0.0, 1.0, 0.0));
    let (pid, eid, _) = sim.join("ann", &mut w);
    assert!(!sim.in_water(eid));
    let ev = steps(&mut sim, &mut w, 60);
    assert_eq!(
        ev.iter()
            .filter(|e| matches!(e, SimEvent::EnterWater { entity } if *entity == eid))
            .count(),
        1,
        "{ev:?}"
    );
    assert!(sim.in_water(eid));
    let mut ev = Vec::new();
    for seq in 1..=45 {
        sim.push_input(pid, Input::new(seq, [1.0, 0.0], 0.0, 0.0, false, false));
        ev.extend(sim.step(&mut w));
    }
    assert!(ev.contains(&SimEvent::LeaveWater { entity: eid }), "{ev:?}");
    assert!(!sim.in_water(eid));
}

#[test]
fn bodies_float_or_sink_by_density() {
    let mut w = pond();
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let spawn = |sim: &mut Sim, x: f64, density: Option<f64>| {
        let size = IVec3::splat(6);
        let pos = DVec3::new(x, 0.5, 0.0);
        let mut body = Body::from_voxels(size, vec![true; 216], VS, pos).unwrap();
        if let Some(d) = density {
            body.density = d;
        }
        let mut e = Entity::new("debris", pos.to_array());
        e.rot = Some([0.0, 0.0, 0.0, 1.0]);
        e.body = Some(Box::new(body));
        sim.spawn(e)
    };
    let stone = spawn(&mut sim, -1.0, None);
    let wood = spawn(&mut sim, 1.0, Some(500.0));
    let ev = steps(&mut sim, &mut w, 300);
    let y = |id| sim.entities[&id].pos[1];
    // Stone lies on the bed (top of the bed at -2 m), wood floats at the
    // surface (-0.25 m), about half under.
    assert!(y(stone) < -1.7, "{}", y(stone));
    assert!((y(wood) + 0.25).abs() < 0.15, "{}", y(wood));
    assert!(ev.contains(&SimEvent::EnterWater { entity: stone }) && ev.contains(&SimEvent::EnterWater { entity: wood }));
    assert!(sim.in_water(stone) && sim.in_water(wood));
}

/// A lake 12 m deep, its surface at y = 0.
fn lake() -> TestWorld {
    TestWorld {
        vs: VS,
        ground_below: Some(-192),
        water: Some((IVec3::new(-800, -192, -800), IVec3::new(800, 0, 800))),
        ..Default::default()
    }
}

/// Forward along +x, looking `pitch` degrees up.
fn swim(pitch: f64) -> Input {
    Input::new(1, [1.0, 0.0], 0.0, pitch, false, false).diving(false, true)
}

fn afloat(w: &mut TestWorld) -> CharacterState {
    let mut s = CharacterState::at(DVec3::new(0.0, -1.2, 0.0));
    run(w, &mut s, 120, Input::default());
    s
}

#[test]
fn swimming_where_one_looks_dives_and_comes_back_up() {
    let mut w = lake();
    let p = CharacterParams::default();
    let under = |w: &mut TestWorld, s: &CharacterState| {
        let wet = controller::submerged(w, &p, s.pos());
        controller::head_under(&p, wet)
    };
    let mut s = afloat(&mut w);
    let rest = s.pos[1];
    assert!(!under(&mut w, &s));
    // Looking ahead or a little down keeps the head out.
    for pitch in [0.0, -20.0] {
        run(&mut w, &mut s, 60, swim(pitch));
        assert!((s.pos[1] - rest).abs() < 0.1 && !under(&mut w, &s), "{pitch}: {s:?}");
    }
    // Looking down dives, no faster than swimming.
    run(&mut w, &mut s, 90, swim(-50.0));
    assert!(s.pos[1] < rest - 3.0 && under(&mut w, &s), "{s:?}");
    assert!(DVec3::from_array(s.vel).length() <= p.swim_speed + 1e-9, "{s:?}");
    // Down there, letting go drifts up slowly, and level strokes too.
    for input in [Input::default(), swim(0.0)] {
        let y = s.pos[1];
        run(&mut w, &mut s, 30, input);
        let up = s.pos[1] - y;
        assert!(up > 0.0 && up < p.rise_speed + 0.05, "{input:?}: {up}");
    }
    // Looking up swims to the surface and floats there, head out.
    run(&mut w, &mut s, 300, swim(50.0));
    assert!((s.pos[1] - rest).abs() < 0.15 && !under(&mut w, &s), "{s:?}");
}

#[test]
fn the_dive_button_goes_down_to_the_bed_and_jump_comes_up() {
    let mut w = lake();
    let mut s = afloat(&mut w);
    let down = Input::default().diving(true, false);
    run(&mut w, &mut s, 30, down);
    assert!(s.pos[1] < -3.0, "{s:?}");
    run(&mut w, &mut s, 200, down);
    assert!((s.pos[1] + 12.0).abs() < 0.01 && s.on_ground, "{s:?}");
    run(&mut w, &mut s, 60, Input::new(1, [0.0, 0.0], 0.0, 0.0, true, false));
    assert!(s.pos[1] > -7.5, "{s:?}");
}

#[test]
fn a_held_camera_or_no_diving_keeps_swimmers_up() {
    let mut w = lake();
    let mut s = afloat(&mut w);
    let rest = s.pos[1];
    // A game's own camera from above: the look does not steer.
    run(&mut w, &mut s, 90, Input::new(1, [1.0, 0.0], 0.0, -70.0, false, false));
    assert!((s.pos[1] - rest).abs() < 0.05, "{s:?}");
    // A game without diving.
    let p = voxel_sim::Moves {
        dive: Some(0.0),
        ..Default::default()
    }
    .apply(&CharacterParams::default());
    for _ in 0..90 {
        s = controller::step(&mut w, &p, &s, &swim(-70.0).diving(true, true));
    }
    assert!((s.pos[1] - rest).abs() < 0.05, "{s:?}");
}

#[test]
fn a_fall_into_deep_water_is_braked_while_swimming_on() {
    let mut w = lake();
    let mut s = CharacterState::at(DVec3::new(0.0, 8.0, 0.0));
    run(&mut w, &mut s, 90, swim(0.0));
    assert!(s.pos[1] > -7.0, "{s:?}");
    // And comes up again although it only swims ahead.
    run(&mut w, &mut s, 400, swim(0.0));
    assert!(s.pos[1] > -1.6, "{s:?}");
}

#[test]
fn a_rock_under_water_is_not_jumped_up() {
    let mut w = lake();
    for y in -192..-168 {
        for z in -20..20 {
            for x in 20..40 {
                w.solid.insert(IVec3::new(x, y, z));
            }
        }
    }
    // On the bed, swimming level against a rock 1.5 m high.
    let mut s = CharacterState::at(DVec3::new(0.5, -12.0, 0.0));
    let mut fastest: f64 = 0.0;
    for _ in 0..60 {
        let y = s.pos[1];
        run(&mut w, &mut s, 1, swim(0.0));
        fastest = fastest.max(s.pos[1] - y);
    }
    assert!(fastest < 0.6, "carried up {fastest} m in one tick");
}
