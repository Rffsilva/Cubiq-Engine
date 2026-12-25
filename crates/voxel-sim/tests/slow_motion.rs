//! `game.time_scale`: slow motion for all but chosen entities.

use std::collections::BTreeSet;

use glam::{DVec3, IVec3};
use voxel_sim::body::Body;
use voxel_sim::collide::TestWorld;
use voxel_sim::projectile::Shot;
use voxel_sim::{Entity, EntityId, Input, Sim, Slow};

const VS: f64 = 0.0625;

fn flat() -> TestWorld {
    TestWorld {
        vs: VS,
        ground_below: Some(0),
        ..Default::default()
    }
}

fn ball(sim: &mut Sim, x: f64) -> EntityId {
    let pos = DVec3::new(x, 6.0, 0.0);
    let body = Body::from_voxels(IVec3::splat(4), vec![true; 64], VS, pos).unwrap();
    let mut e = Entity::new("debris", pos.to_array());
    e.rot = Some([0.0, 0.0, 0.0, 1.0]);
    e.body = Some(Box::new(body));
    sim.spawn(e)
}

/// Ticks until the ball is near the ground.
fn fall_ticks(slow: Option<f64>) -> u32 {
    let mut w = flat();
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let b = ball(&mut sim, 0.0);
    if let Some(s) = slow {
        sim.slows.set(slow_all(s, BTreeSet::new()), 0).unwrap();
    }
    for n in 1..2000 {
        sim.step(&mut w);
        if sim.entities[&b].pos[1] < 0.5 {
            return n;
        }
    }
    panic!("never fell");
}

fn slow_all(scale: f64, except: BTreeSet<u32>) -> Slow {
    Slow {
        name: "main".into(),
        scale,
        from: 1.0,
        since: 0,
        fade: 0,
        except,
        only: None,
        place: None,
    }
}

#[test]
fn a_falling_ball_takes_four_times_as_long_and_the_cat_still_runs() {
    let (full, slow) = (fall_ticks(None), fall_ticks(Some(0.25)));
    let k = slow as f64 / full as f64;
    assert!((3.6..4.4).contains(&k), "{full} ticks at full speed, {slow} at 0.25");

    // Two players run the same way; the slow leaves out the cat.
    let mut w = flat();
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let (pc, cat, _) = sim.join("cat", &mut w);
    let (pd, dog, _) = sim.join("dog", &mut w);
    sim.entities.get_mut(&dog).unwrap().pos[2] = 5.0;
    if let Some(c) = sim.entities.get_mut(&dog).unwrap().character.as_mut() {
        c.pos[2] = 5.0;
    }
    sim.slows.set(slow_all(0.25, BTreeSet::from([cat.0])), sim.tick).unwrap();
    let x0 = (sim.entities[&cat].pos[0], sim.entities[&dog].pos[0]);
    for i in 1..=60 {
        sim.push_input(pc, Input::new(i, [1.0, 0.0], 0.0, 0.0, false, true));
        sim.push_input(pd, Input::new(i, [1.0, 0.0], 0.0, 0.0, false, true));
        sim.step(&mut w);
    }
    let run = |id: EntityId, x0: f64| sim.entities[&id].pos[0] - x0;
    let (c, d) = (run(cat, x0.0), run(dog, x0.1));
    let full_run = sim.params.run_speed * 2.0;
    assert!(c > full_run * 0.9, "the cat ran {c} m in 2 s");
    assert!(d < c * 0.3 && d > c * 0.2, "the dog ran {d} m, the cat {c} m");
    assert_eq!(sim.entities[&dog].slow, Some(0.25));
    assert_eq!(sim.entities[&cat].slow, None);
}

#[test]
fn a_shot_flies_slower_and_stands_still_at_zero() {
    let mut w = flat();
    let mut sim = Sim::new(&[], DVec3::ZERO);
    let shot = |sim: &mut Sim| {
        sim.shoot(Shot {
            from: DVec3::new(0.0, 3.0, 0.0),
            vel: DVec3::new(10.0, 0.0, 0.0),
            gravity: 0.0,
            life: 5.0,
            ..Default::default()
        })
    };
    let fast = shot(&mut sim);
    sim.step(&mut w);
    sim.slows.set(slow_all(0.25, BTreeSet::from([fast.0])), sim.tick).unwrap();
    let slow = shot(&mut sim);
    for _ in 0..30 {
        sim.step(&mut w);
    }
    let x = |id: EntityId, sim: &Sim| sim.entities[&id].pos[0];
    assert!((x(fast, &sim) - 10.0 * 31.0 / 30.0).abs() < 0.05, "{}", x(fast, &sim));
    assert!((x(slow, &sim) - 2.5).abs() < 0.05, "{}", x(slow, &sim));
    // Its launch is drawn on the slower curve from where it is.
    let p = sim.entities[&slow].projectile.as_ref().unwrap();
    assert_eq!(p.v0, [2.5, 0.0, 0.0]);
    // Time stands still: it stays, and its time does not run out.
    sim.slows.set(slow_all(0.0, BTreeSet::from([fast.0])), sim.tick).unwrap();
    let at = x(slow, &sim);
    for _ in 0..400 {
        sim.step(&mut w);
    }
    assert_eq!(x(slow, &sim), at);
    // Back at full speed it flies on.
    sim.slows.set(slow_all(1.0, BTreeSet::new()), sim.tick).unwrap();
    sim.step(&mut w);
    assert!(x(slow, &sim) > at + 0.3);
}
