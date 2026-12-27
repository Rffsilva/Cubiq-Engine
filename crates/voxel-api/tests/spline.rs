//! Splines: roads, walls, fences, trenches and rivers along a curve, each
//! one baked edit and one undo step.

use serde_json::json;
use voxel_api::spline::SplineRun;
use voxel_api::{Cancel, EditOp, ErrorCode, Session, SessionConfig};

fn op(v: serde_json::Value) -> EditOp {
    serde_json::from_value(v).unwrap()
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

fn ground(s: &Session, x: f64, z: f64) -> f64 {
    s.ground_height(&[[x, z]], &Cancel::default()).unwrap()[0].height.unwrap()
}

fn flat(d: &tempfile::TempDir) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s
}

#[test]
fn a_road_cuts_a_bump_fills_a_pit_and_undoes_in_one_step() {
    let d = tempfile::tempdir().unwrap();
    let mut s = flat(&d);
    // A rock bump and a pit on the road's line.
    s.edit(
        "me",
        &[
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [17, 0, -3], "max": [19, 1.5, 3]}, "material": "rock"})),
            op(json!({"op": "carve", "shape": {"kind": "box", "min": [35, -1, -3], "max": [37, 0, 3]}})),
        ],
        None,
    )
    .unwrap();
    let r = s
        .edit(
            "me",
            &[op(
                json!({"op": "spline", "kind": "road", "points": [[0, 0, 0], [25, 5, 0], [50, 9, 0]], "width": 4, "edge_material": "concrete"}),
            )],
            Some("road"),
        )
        .unwrap();
    assert_eq!(r.ops_applied, 1);
    // Far from the bump and the pit the road is asphalt at ground level,
    // with a concrete strip at its edges and grass beside it.
    assert_eq!(mat(&s, [3.0, -0.05, 0.0]), "asphalt");
    assert_eq!(mat(&s, [3.0, 0.05, 0.0]), "air");
    assert_eq!(mat(&s, [3.0, -0.05, 1.9]), "concrete");
    assert_eq!(mat(&s, [3.0, -0.05, -1.9]), "concrete");
    assert_eq!(mat(&s, [3.0, -0.05, 6.0]), "grass");
    // The bump is cut through: no 1.5 m rock wall left on the road, and
    // the surface climbs over what is left smoothly (well under 1.5 m).
    assert_eq!(mat(&s, [18.0, 1.4, 0.0]), "air");
    let over = ground(&s, 18.0, 0.0);
    assert!(over > 0.05 && over < 1.0, "road over the bump at {over}");
    assert_eq!(mat(&s, [18.0, over - 0.05, 0.0]), "asphalt");
    // The pit is filled: the road dips a little and has dirt under it.
    let dip = ground(&s, 36.0, 0.0);
    assert!(dip < 0.0 && dip > -0.7, "road over the pit at {dip}");
    assert_eq!(mat(&s, [36.0, dip - 0.05, 0.0]), "asphalt");
    assert_eq!(mat(&s, [36.0, dip - 0.4, 0.0]), "dirt");
    // No step along the road: neighbouring heights differ by little.
    let hs: Vec<f64> = (0..=100).map(|i| ground(&s, i as f64 * 0.5, 0.3)).collect();
    for w in hs.windows(2) {
        assert!((w[1] - w[0]).abs() <= 0.2, "step of {} m on the road", (w[1] - w[0]).abs());
    }
    // Level across: the same height on both sides of the centre.
    assert!((ground(&s, 18.0, -1.5) - ground(&s, 18.0, 1.5)).abs() < 1e-9);
    // One undo brings the bump and the pit back.
    s.undo("me").unwrap();
    assert_eq!(mat(&s, [18.0, 1.4, 0.0]), "rock");
    assert_eq!(mat(&s, [36.0, -0.5, 0.0]), "air");
    assert_eq!(mat(&s, [3.0, -0.05, 0.0]), "grass");
}

#[test]
fn a_road_at_fixed_heights_bridges_a_gap() {
    let d = tempfile::tempdir().unwrap();
    let mut s = flat(&d);
    s.edit(
        "me",
        &[op(
            json!({"op": "carve", "shape": {"kind": "box", "min": [8, -6, -6], "max": [16, 0, 6]}}),
        )],
        None,
    )
    .unwrap();
    s.edit(
        "me",
        &[op(
            json!({"op": "spline", "kind": "path", "points": [[0, 0, 0], [24, 0, 0]], "follow_ground": false, "material": "bark"}),
        )],
        None,
    )
    .unwrap();
    // A slab half a metre thick spans the gap; under it is still air.
    assert_eq!(mat(&s, [12.0, -0.05, 0.0]), "bark");
    assert_eq!(mat(&s, [12.0, -0.45, 0.0]), "bark");
    assert_eq!(mat(&s, [12.0, -1.0, 0.0]), "air");
    assert_eq!(mat(&s, [12.0, -0.05, 3.0]), "air");
    assert_eq!(mat(&s, [2.0, -0.05, 0.0]), "bark");
}

#[test]
fn walls_fences_and_loops() {
    let d = tempfile::tempdir().unwrap();
    let mut s = flat(&d);
    // A closed wall round a yard.
    s.edit(
        "me",
        &[op(json!({
            "op": "spline", "kind": "wall", "closed": true, "height": 2, "width": 0.5,
            "points": [[0, 0, 0], [12, 0, 0], [12, 0, 12], [0, 0, 12]],
            "material": "brick_red", "edge_material": "concrete"
        }))],
        None,
    )
    .unwrap();
    for p in [[0.0, 0.0], [12.0, 0.0], [12.0, 12.0], [0.0, 12.0]] {
        assert_eq!(mat(&s, [p[0], 1.0, p[1]]), "brick_red", "wall at {p:?}");
        assert_eq!(mat(&s, [p[0], 1.95, p[1]]), "concrete");
        assert_eq!(mat(&s, [p[0], 2.1, p[1]]), "air");
    }
    // The loop closes: the wall also stands between the last and first
    // points, and the yard inside is untouched.
    let mut hit = false;
    for i in 0..40 {
        hit |= mat(&s, [-2.0 + i as f64 * 0.1, 1.0, 6.0]) == "brick_red";
    }
    assert!(hit, "no wall on the closing side");
    assert_eq!(mat(&s, [6.0, 1.0, 6.0]), "air");
    assert_eq!(mat(&s, [6.0, -0.05, 6.0]), "grass");

    // A straight fence: posts every 2 m with two rails between.
    s.edit(
        "me",
        &[op(
            json!({"op": "spline", "kind": "fence", "points": [[30, 0, 0], [40, 0, 0]], "post_spacing": 2}),
        )],
        None,
    )
    .unwrap();
    for x in [30.0, 32.0, 34.0, 36.0, 38.0, 40.0] {
        assert_eq!(mat(&s, [x, 0.2, 0.0]), "bark", "post at {x}");
        assert_eq!(mat(&s, [x, 1.15, 0.0]), "bark");
    }
    // Between posts: rails at about 0.5 and 1 m, air elsewhere.
    assert_eq!(mat(&s, [33.0, 0.2, 0.0]), "air");
    assert_eq!(mat(&s, [33.0, 0.5, 0.0]), "bark");
    assert_eq!(mat(&s, [33.0, 0.75, 0.0]), "air");
    assert_eq!(mat(&s, [33.0, 0.95, 0.0]), "bark");
    assert_eq!(mat(&s, [33.0, 1.15, 0.0]), "air");
    // The ground under the fence is untouched.
    assert_eq!(mat(&s, [33.0, -0.05, 0.0]), "grass");
}

#[test]
fn trenches_and_rivers() {
    let d = tempfile::tempdir().unwrap();
    let mut s = flat(&d);
    s.edit(
        "me",
        &[op(
            json!({"op": "spline", "kind": "trench", "points": [[0, 0, 0], [10, 0, 0]], "width": 3, "depth": 1}),
        )],
        None,
    )
    .unwrap();
    // Full depth in the middle, sloped sides, untouched beyond the edge.
    assert_eq!(mat(&s, [5.0, -0.9, 0.0]), "air");
    assert_ne!(mat(&s, [5.0, -1.1, 0.0]), "air");
    let side = ground(&s, 5.0, 1.0);
    assert!(side < -0.2 && side > -0.9, "the side slopes: {side}");
    assert!((ground(&s, 5.0, 4.0)).abs() < 1e-9);

    // A river given a solid material says that nobody will swim in it.
    let river = SplineRun {
        points: vec![[0.0, 0.0, 20.0], [10.0, 0.0, 22.0], [20.0, 0.0, 20.0]],
        kind: voxel_api::spline::SplineKind::River,
        ..Default::default()
    };
    let icy = SplineRun {
        material: Some("snow".into()),
        ..river.clone()
    };
    let plan = s.spline_plan("spline", &icy).unwrap();
    assert!(plan.notes.iter().any(|n| n.contains("not a liquid")), "{:?}", plan.notes);

    // Left alone it is filled with the built-in water, a little below
    // the banks.
    let plan = s.spline_plan("spline", &river).unwrap();
    assert!(plan.notes.is_empty());
    s.edit("me", &[EditOp::Spline(river)], None).unwrap();
    assert_eq!(mat(&s, [10.0, -1.0, 22.0]), "water");
    assert_eq!(mat(&s, [10.0, -0.3, 22.0]), "water");
    assert_eq!(mat(&s, [10.0, -0.1, 22.0]), "air");
    assert_ne!(mat(&s, [10.0, -1.6, 22.0]), "water");
    // The banks hold it in: just outside the river is ground, not water.
    assert_eq!(mat(&s, [10.0, -0.05, 25.0]), "grass");
}

#[test]
fn plans_measure_and_bad_input_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let mut s = flat(&d);
    let run = |v: serde_json::Value| -> SplineRun { serde_json::from_value(v).unwrap() };
    let plan = s
        .spline_plan("spline", &run(json!({"points": [[0, 0, 0], [30, 0, 0]], "width": 4})))
        .unwrap();
    assert!((plan.length - 30.0).abs() < 1e-6);
    let (core, all) = plan.area();
    // 30 x 4 m plus round ends; shoulders add 2 m each side.
    assert!((core - (120.0 + std::f64::consts::PI * 4.0)).abs() < 2.0, "core {core}");
    assert!(all > core + 100.0);
    assert!(plan.steepest().0 < 1e-6);
    assert_eq!(plan.distance(15.0, 1.0).map(|d| d.round()), Some(1.0));
    assert_eq!(plan.distance(15.0, 9.0), None);
    // A ramp at fixed heights: 3 m up over 30 m is 10%.
    let ramp = s
        .spline_plan("spline", &run(json!({"points": [[0, 0, 0], [30, 3, 0]], "follow_ground": false})))
        .unwrap();
    assert!((ramp.steepest().0 - 10.0).abs() < 0.5, "{}", ramp.steepest().0);
    assert!((ramp.climb_and_drop().0 - 3.0).abs() < 1e-6);
    // Planning changed nothing.
    assert_eq!(mat(&s, [15.0, -0.05, 0.0]), "grass");

    let bad = |v: serde_json::Value| s.spline_plan("ops[0]", &run(v)).err().unwrap();
    assert_eq!(bad(json!({"points": [[0, 0, 0]]})).field.as_deref(), Some("ops[0].points"));
    assert_eq!(bad(json!({"points": [[0, 0, 0], [400, 0, 0]]})).code, ErrorCode::LimitExceeded);
    assert_eq!(
        bad(json!({"points": [[0, 0, 0], [0, 5, 0]]})).field.as_deref(),
        Some("ops[0].points[1]")
    );
    assert_eq!(
        bad(json!({"points": [[0, 0, 0], [9, 0, 0]], "width": 99})).field.as_deref(),
        Some("ops[0].width")
    );
    assert_eq!(
        bad(json!({"points": [[0, 0, 0], [9, 0, 0]], "closed": true})).field.as_deref(),
        Some("ops[0].closed")
    );
    assert_eq!(
        bad(json!({"points": [[0, 0, 0], [9, 0, 0]], "material": "nope"})).field.as_deref(),
        Some("ops[0].material")
    );
    // A failed op in a batch leaves the world as it was.
    let e = s.edit(
        "me",
        &[
            op(json!({"op": "spline", "points": [[0, 0, 0], [9, 0, 0]]})),
            op(json!({"op": "spline", "points": [[0, 0, 0]]})),
        ],
        None,
    );
    assert!(e.is_err());
    assert_eq!(mat(&s, [5.0, -0.05, 0.0]), "grass");
}

#[test]
fn a_road_over_hills_is_smooth_and_blends_into_the_ground() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "terrain", &json!({}), 7, "", true).unwrap();
    let run = SplineRun {
        points: vec![[0.0, 0.0, 0.0], [14.0, 0.0, 6.0], [26.0, 0.0, -4.0], [40.0, 0.0, 2.0]],
        width: Some(4.0),
        ..Default::default()
    };
    let plan = s.spline_plan("spline", &run).unwrap();
    let before: Vec<f64> = plan.samples.iter().map(|p| ground(&s, p[0], p[2])).collect();
    let far = ground(&s, 20.0, 30.0);
    s.edit("me", &[EditOp::Spline(run.clone())], None).unwrap();
    // Along the centre the built surface is the planned one: asphalt, at
    // the planned height, never far from where the ground was.
    let mut worst: f64 = 0.0;
    for (i, p) in plan.samples.iter().enumerate().step_by(8) {
        let h = ground(&s, p[0], p[2]);
        assert!((h - p[1]).abs() <= 0.07, "sample {i}: built {h}, planned {}", p[1]);
        assert_eq!(mat(&s, [p[0], h - 0.05, p[2]]), "asphalt", "sample {i}");
        worst = worst.max((h - before[i]).abs());
    }
    assert!(worst < 3.0, "the road strays {worst} m from the ground");
    // No steps along it.
    for w in plan.samples.windows(2) {
        assert!((w[1][1] - w[0][1]).abs() < 0.2);
    }
    // Level across the road, 1.5 m either side of a centre sample.
    let i = plan.samples.len() / 2;
    let (a, b) = (plan.samples[i - 1], plan.samples[i + 1]);
    let (nx, nz) = (-(b[2] - a[2]), b[0] - a[0]);
    let l = (nx * nx + nz * nz).sqrt();
    let (nx, nz) = (nx / l * 1.5, nz / l * 1.5);
    let c = plan.samples[i];
    let (left, right) = (ground(&s, c[0] + nx, c[2] + nz), ground(&s, c[0] - nx, c[2] - nz));
    assert!((left - right).abs() <= 0.13, "tilted across: {left} vs {right}");
    // Ground well away is untouched, and one undo restores the rest.
    assert_eq!(ground(&s, 20.0, 30.0), far);
    s.undo("me").unwrap();
    for (i, p) in plan.samples.iter().enumerate().step_by(16) {
        assert_eq!(ground(&s, p[0], p[2]), before[i]);
    }
    // Replaying the journal gives the same world: build again, reopen.
    s.edit("me", &[EditOp::Spline(run)], None).unwrap();
    let built: Vec<f64> = plan.samples.iter().step_by(16).map(|p| ground(&s, p[0], p[2])).collect();
    drop(s);
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_open("g").unwrap();
    s.world_open("w").unwrap();
    let again: Vec<f64> = plan.samples.iter().step_by(16).map(|p| ground(&s, p[0], p[2])).collect();
    assert_eq!(built, again);
}

/// Far away the ground is made of bigger voxels that round up. A road, a
/// smoothed or lowered hill must not have the ground from before lie on
/// it there, as strips of grass across the asphalt.
#[test]
fn nothing_of_the_old_ground_lies_on_a_road_seen_from_afar() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("w", "terrain", &json!({}), 7, "", true).unwrap();
    let run = SplineRun {
        points: vec![[0.0, 0.0, 0.0], [14.0, 0.0, 6.0], [26.0, 0.0, -4.0], [40.0, 0.0, 2.0]],
        width: Some(6.0),
        ..Default::default()
    };
    let plan = s.spline_plan("spline", &run).unwrap();
    s.edit("me", &[EditOp::Spline(run)], None).unwrap();
    let source = s.world_source().unwrap().1;
    for level in 1..=2i8 {
        let vs = 0.0625 * f64::from(1 << level);
        let mut far = voxel_api::query::Sampler::new(source.clone(), level);
        let (mut seen, mut other) = (0, Vec::new());
        for p in &plan.samples {
            let at = |y: f64| glam::DVec3::new(p[0], y, p[2]);
            // Down from 3 m above the road to the first voxel.
            let top = (0..).map(|k| p[1] + 3.0 - k as f64 * vs).find(|y| far.voxel_at(at(*y)) != 0);
            let name = mat_of(&s, far.voxel_at(at(top.unwrap())));
            seen += 1;
            if name != "asphalt" {
                other.push((p[0], name, top.unwrap() - p[1]));
            }
        }
        assert!(
            seen > 50 && other.is_empty(),
            "level {level}: {} of {seen}: {:?}",
            other.len(),
            other.first()
        );
    }
}

fn mat_of(s: &Session, id: u16) -> String {
    s.materials().label(id)
}
