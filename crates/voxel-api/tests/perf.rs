//! Speed and sameness of the authoring ops on procedural terrain.
//!
//! Two kinds of test live here:
//!
//! - `same_results_*` (run by default): each op on a small area, with a
//!   fingerprint of everything it wrote (the journal's stored ops, whose
//!   stamps are content hashes of the voxels) compared with the value the
//!   engine produced before the ops were optimised. A speed-up that
//!   changes one voxel fails here.
//! - `bench_authoring` (ignored; run it in release): times the ops at the
//!   sizes people use and prints a table. See docs/performance.md.
//!
//! `PERF_PRINT=1` prints the fingerprints instead of checking them.

use std::time::Instant;

use glam::DVec3;
use serde_json::{Value, json};
use voxel_api::session::describe::DescribeArgs;
use voxel_api::spline::SplineRun;
use voxel_api::{Cancel, EditOp, Session, SessionConfig};

fn op(v: Value) -> EditOp {
    serde_json::from_value(v).unwrap()
}

/// A project with one terrain world open.
fn terrain(d: &tempfile::TempDir, style: &str, seed: u32) -> Session {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "terrain", &json!({"style": style}), seed, "", true).unwrap();
    s
}

fn ground(s: &Session, x: f64, z: f64) -> f64 {
    s.ground_height(&[[x, z]], &Cancel::default()).unwrap()[0].height.unwrap()
}

/// Everything the open world's journal holds, as one hash. Stamps are
/// named by the hash of their voxels, so this covers every voxel written.
fn fingerprint(s: &Session) -> String {
    let mut h = blake3::Hasher::new();
    for e in s.journal_since(0).unwrap().entries {
        h.update(serde_json::to_string(&e.record).unwrap().as_bytes());
        h.update(b"\n");
    }
    h.finalize().to_hex()[..16].to_string()
}

fn hash_json<T: serde::Serialize>(v: &T) -> String {
    blake3::hash(serde_json::to_string(v).unwrap().as_bytes()).to_hex()[..16].to_string()
}

/// A small prefab ("bush") cut from a block built away from the work.
fn bush(s: &mut Session) {
    let y = ground(s, -300.0, -300.0);
    s.edit(
        "t",
        &[
            op(json!({"op": "fill", "shape": {"kind": "box", "min": [-300.5, y, -300.5], "max": [-299.5, y + 1.0, -299.5]}, "material": "bark"})),
            op(json!({"op": "fill", "shape": {"kind": "sphere", "center": [-300, y + 1.5, -300], "radius": 0.8}, "material": "leaves"})),
        ],
        None,
    )
    .unwrap();
    s.prefab_from_region(
        "bush",
        [-301.0, y, -301.0],
        [-299.0, y + 2.5, -299.0],
        "",
        true,
        true,
        &Cancel::default(),
    )
    .unwrap();
}

fn road(len: f64) -> Value {
    // A gentle S: the length along the curve is a little over `len`.
    let k = len / 140.0;
    json!({"kind": "road", "points": [[0, 0, 0], [45.0 * k, 0, 14.0 * k], [95.0 * k, 0, -8.0 * k], [140.0 * k, 0, 6.0 * k]], "width": 6})
}

fn as_op(mut spline: Value) -> EditOp {
    spline["op"] = json!("spline");
    op(spline)
}

/// What the `spline_preview` tool computes: the plan and the ground map
/// under it.
fn preview(s: &Session, spline: &Value) -> String {
    let run: SplineRun = serde_json::from_value(spline.clone()).unwrap();
    let plan = s.spline_plan("spline", &run).unwrap();
    let pad = 4.0;
    let (x0, z0) = (plan.min[0] - pad, plan.min[1] - pad);
    let (x1, z1) = (plan.max[0] + pad, plan.max[1] + pad);
    let side = (x1 - x0).max(z1 - z0);
    let grid = s.ground_grid([x0, z0], [x1, z1], (side / 64.0).clamp(1.0, 4.0)).unwrap();
    let (lo, hi) = grid.range([x0, z0], [x1, z1]);
    hash_json(&(&plan.samples, &plan.ground, plan.area(), plan.steepest(), lo, hi))
}

fn graph() -> Value {
    json!({
        "nodes": {
            "n": {"type": "noise", "scale": 9, "octaves": 3},
            "s": {"type": "slope"},
            "flat": {"type": "remap", "in": "s", "from": [25, 5]},
            "bumps": {"type": "mul", "a": "n", "b": 1.5},
            "road": {"type": "distance", "points": [[0, 0], [60, 60]]},
            "near": {"type": "remap", "in": "road", "from": [6, 2]}
        },
        "outputs": [
            {"type": "raise", "amount": "bumps"},
            {"type": "paint", "mask": "near", "materials": [{"material": "sand"}, {"material": "dirt"}], "depth": 0.3},
            {"type": "scatter", "mask": "flat", "prefabs": [{"prefab": "bush"}], "density": 6, "spacing": 2}
        ]
    })
}

fn nav(s: &Session, from: [f64; 2], to: [f64; 2]) -> (voxel_sim::NavPath, f64, f64) {
    let a = DVec3::new(from[0], ground(s, from[0], from[1]), from[1]);
    let b = DVec3::new(to[0], ground(s, to[0], to[1]), to[1]);
    let p = voxel_sim::NavParams::default();
    let mut w = s.sim_world().unwrap();
    let t = Instant::now();
    let path = voxel_sim::nav::find_path(&mut w, &p, a, b).unwrap();
    let cold = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let again = voxel_sim::nav::find_path(&mut w, &p, a, b).unwrap();
    let warm = t.elapsed().as_secs_f64();
    assert_eq!(hash_json(&path), hash_json(&again));
    (path, cold, warm)
}

fn check(name: &str, got: &str, want: &str) {
    if std::env::var("PERF_PRINT").is_ok() {
        println!("    (\"{name}\", \"{got}\"),");
    } else {
        assert_eq!(got, want, "{name}: the result changed (fingerprint {got}, was {want})");
    }
}

// ------------------------------------------------------------ sameness

#[test]
fn same_results_spline() {
    for (style, seed, len, want_preview, want) in [
        ("gentle", 1, 36.0, "1de5a421ebf387eb", "847bc48e418f02d1"),
        ("mountains", 7, 24.0, "f7fad390add090fd", "8d254ceb74ea3012"),
    ] {
        let d = tempfile::tempdir().unwrap();
        let mut s = terrain(&d, style, seed);
        let r = road(len);
        check(&format!("spline preview {style}"), &preview(&s, &r), want_preview);
        s.edit("t", &[as_op(r)], None).unwrap();
        // A river and a fence across the road: they read what it built.
        // (Fingerprints updated when rivers started filling with the
        // built-in water.)
        let river = json!({"op": "spline", "kind": "river", "points": [[8, 0, -9], [10, 0, 9]], "width": 3});
        let fence = json!({"op": "spline", "kind": "fence", "points": [[2, 0, 6], [14, 0, 7], [20, 0, 12]]});
        let wall = json!({"op": "spline", "kind": "wall", "points": [[2, 0, -6], [14, 0, -7]], "closed": false});
        s.edit("t", &[op(river), op(fence), op(wall)], None).unwrap();
        check(&format!("spline build {style}"), &fingerprint(&s), want);
    }
}

#[test]
fn same_results_texture() {
    let d = tempfile::tempdir().unwrap();
    let mut s = terrain(&d, "mountains", 3);
    let y = ground(&s, 6.0, 6.0);
    let shape = json!({"kind": "box", "min": [0, y - 5.0, 0], "max": [12, y + 5.0, 12]});
    let mats = json!([{"material": "sand", "weight": 2}, {"material": "dirt"}, {"material": "moss_rock"}]);
    for (pattern, depth) in [
        ("patches", Value::Null),
        ("random", json!(0.5)),
        ("layers", Value::Null),
        ("height", json!(1.0)),
        ("slope", json!(0.25)),
    ] {
        let mut o = json!({"op": "texture", "shape": shape, "materials": mats, "pattern": pattern, "scale": 1.5, "seed": 5});
        if !depth.is_null() {
            o["depth"] = depth;
        }
        s.edit("t", &[op(o)], None).unwrap();
    }
    // A sphere, and only some materials.
    s.edit(
        "t",
        &[op(
            json!({"op": "texture", "shape": {"kind": "sphere", "center": [6, y, 6], "radius": 4},
            "materials": [{"material": "rock"}, {"material": "grass"}], "only": ["sand", "dirt"], "pattern": "patches"}),
        )],
        None,
    )
    .unwrap();
    check("texture", &fingerprint(&s), "8699fac257fb154c");
}

#[test]
fn same_results_scatter_and_graph() {
    let d = tempfile::tempdir().unwrap();
    let mut s = terrain(&d, "gentle", 2);
    bush(&mut s);
    s.edit(
        "t",
        &[op(
            json!({"op": "scatter", "prefabs": [{"prefab": "bush"}], "min": [0, 0], "max": [24, 24],
            "density": 12, "spacing": 1, "on": ["grass"], "seed": 9}),
        )],
        None,
    )
    .unwrap();
    check("scatter", &fingerprint(&s), "97abc7c53d6dc8e3");
    s.edit(
        "t",
        &[op(
            json!({"op": "graph", "graph": graph(), "min": [30, 30], "max": [50, 50], "seed": 4}),
        )],
        None,
    )
    .unwrap();
    check("graph", &fingerprint(&s), "ec65b4039d312d9b");
}

#[test]
fn same_results_describe_and_nav() {
    let d = tempfile::tempdir().unwrap();
    let mut s = terrain(&d, "mountains", 5);
    let y = ground(&s, 10.0, 10.0);
    s.edit(
        "t",
        &[op(
            json!({"op": "fill", "shape": {"kind": "box", "min": [8, y, 8], "max": [12, y + 3.0, 12]}, "material": "concrete"}),
        )],
        None,
    )
    .unwrap();
    let c = Cancel::default();
    for (detail, area) in [(2u8, json!({"min": [-40, -40], "max": [60, 60]})), (1, Value::Null)] {
        let args = DescribeArgs {
            detail,
            area: serde_json::from_value(area).unwrap(),
        };
        let dsc = s.world_summary(&args, &c).unwrap();
        let v = serde_json::to_value(&dsc).unwrap();
        check(
            &format!("describe {detail}"),
            &hash_json(&v["grid"]),
            if detail == 2 { "18ef51630b9adb49" } else { "3cdfc64eb4bf6cd1" },
        );
    }
    let g = terrain(&tempfile::tempdir().unwrap(), "gentle", 1);
    let (path, _, _) = nav(&g, [0.0, 0.0], [14.0, 9.0]);
    check("nav gentle", &hash_json(&path), "64fe113376f56442");
    // (Updated when paths stopped walking along the rims of drops: the
    // mountain path is longer and safer; and when ways down off ledges were
    // found: the same path, 8 more squares looked at.)
    let (path, _, _) = nav(&s, [0.0, 0.0], [9.0, 14.0]);
    check("nav mountains", &hash_json(&path), "e490b1244a21b9af");
}

#[test]
fn same_results_templates() {
    for (name, want) in [
        ("coin_hunt", "00d9477fcde8812b"),
        ("race", "ba4c3ca914d7b7f6"),
        ("arena_survival", "241017f0a4637a81"),
        ("parkour", "7fbec292336ec392"),
    ] {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        s.template_apply(name, "lvl", &Value::Null).unwrap();
        let mut h = blake3::Hasher::new();
        h.update(fingerprint(&s).as_bytes());
        h.update(&s.entities_bytes().unwrap());
        check(&format!("template {name}"), &h.finalize().to_hex()[..16], want);
    }
}

/// The other generators go through the same sampler: a world made from
/// data (layers, biomes, caves, scatter), a flat one and the forest.
#[test]
fn same_results_other_generators() {
    // (Updated when JSON maps started keeping their order, a feature the
    // Anthropic SDK turns on: journal text changed, terrain did not.
    // Updated again when the ready-made layered example got
    // climate_spread 2.5 so it makes its desert and tundra; worlds saved
    // without the setting stay as they were, see voxel-gen's golden
    // chunk hashes. All that build with a spline or a graph changed when
    // their stamps started to hold the air above what they change,
    // 2026-12-27: the voxels are the same.)
    for (generator, params, want) in [
        ("layered", Value::Null, "ad78bfab55e3ed79"),
        ("flat", json!({"height": 2}), "a8b54b9c5dc403b4"),
        ("forest", Value::Null, "b1028bf03f7bd1f7"),
    ] {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        s.world_create("lvl", generator, &params, 11, "", true).unwrap();
        let grid = s.ground_grid([-20.0, -20.0], [40.0, 30.0], 2.0).unwrap();
        let (lo, hi) = grid.range([-20.0, -20.0], [40.0, 30.0]);
        let y = ground(&s, 4.0, 4.0);
        s.edit(
            "t",
            &[
                op(json!({"op": "spline", "kind": "path", "points": [[-6, 0, -3], [6, 0, 2], [14, 0, 12]], "width": 2})),
                op(
                    json!({"op": "texture", "shape": {"kind": "box", "min": [0, y - 3.0, 0], "max": [9, y + 3.0, 9]},
                    "materials": [{"material": "sand"}, {"material": "moss_rock"}], "pattern": "slope", "depth": 0.5}),
                ),
                op(json!({"op": "fill", "shape": {"kind": "sphere", "center": [4, y + 1.0, 4], "radius": 1.5}, "material": "concrete"})),
            ],
            None,
        )
        .unwrap();
        let stats = s
            .region_stats([-4.0, y - 4.0, -4.0], [12.0, y + 6.0, 12.0], &Cancel::default())
            .unwrap();
        let dsc = s
            .world_summary(&DescribeArgs { detail: 2, area: None }, &Cancel::default())
            .unwrap();
        // A path, or why there is none (the forest may put a tree there).
        // Ground under trees is the ground, not the leaves (forest
        // fingerprint changed for that, 2026-12-19).
        let ends = [[-8.0, -8.0], [12.0, 6.0]].map(|[x, z]| DVec3::new(x, ground(&s, x, z), z));
        let found = voxel_sim::nav::find_path(&mut s.sim_world().unwrap(), &voxel_sim::NavParams::default(), ends[0], ends[1]);
        let path = found.map_err(|e| format!("{e:?}"));
        let mut h = blake3::Hasher::new();
        h.update(hash_json(&(lo, hi, grid.height(3.3, -7.1), grid.height(31.0, 22.5))).as_bytes());
        h.update(fingerprint(&s).as_bytes());
        h.update(hash_json(&stats).as_bytes());
        h.update(hash_json(&serde_json::to_value(&dsc).unwrap()["grid"]).as_bytes());
        h.update(hash_json(&path).as_bytes());
        check(&format!("generator {generator}"), &h.finalize().to_hex()[..16], want);
    }
}

// --------------------------------------------------------------- speed

/// `PERF_ONLY=texture` runs only the parts whose name contains the word.
fn want(part: &str) -> bool {
    std::env::var("PERF_ONLY").map_or(true, |w| part.contains(&w))
}

fn row(name: &str, secs: f64, note: &str) {
    println!("| {name:<34} | {:>9.1} ms | {note}", secs * 1000.0);
}

/// `cargo test --release -p voxel-api --test perf -- --ignored --nocapture`
#[test]
#[ignore = "a benchmark: run it in release"]
fn bench_authoring() {
    let c = Cancel::default();
    println!("| op                                 |        time | result");

    // Spline: a 146 m road over hills, looked at, then built.
    if want("spline") {
        let d = tempfile::tempdir().unwrap();
        let mut s = terrain(&d, "gentle", 1);
        let r = road(140.0);
        let t = Instant::now();
        let p = preview(&s, &r);
        row("spline preview, 146 m road", t.elapsed().as_secs_f64(), &p);
        let t = Instant::now();
        let e = s.edit("t", &[as_op(r.clone())], None).unwrap();
        row(
            "spline build, 146 m road",
            t.elapsed().as_secs_f64(),
            &format!("{} {}", e.active_ops_in_world, fingerprint(&s)),
        );
        let t = Instant::now();
        s.undo("t").unwrap();
        s.redo("t").unwrap();
        row("undo + redo of the road", t.elapsed().as_secs_f64(), "");

        // The same on mountains.
        let d = tempfile::tempdir().unwrap();
        let mut s = terrain(&d, "mountains", 7);
        let t = Instant::now();
        let p = preview(&s, &r);
        s.edit("t", &[as_op(r)], None).unwrap();
        row(
            "spline preview + build, mountains",
            t.elapsed().as_secs_f64(),
            &format!("{p} {}", fingerprint(&s)),
        );
    }

    // Texture: 32 x 32 x 16 m of ground.
    for (pattern, depth) in [("patches", Value::Null), ("slope", json!(0.5))] {
        if !want("texture") {
            continue;
        }
        let d = tempfile::tempdir().unwrap();
        let mut s = terrain(&d, "gentle", 1);
        let y = ground(&s, 16.0, 16.0);
        let mut o = json!({"op": "texture", "shape": {"kind": "box", "min": [0, y - 8.0, 0], "max": [32, y + 8.0, 32]},
            "materials": [{"material": "sand"}, {"material": "dirt"}, {"material": "rock"}], "pattern": pattern, "scale": 2});
        if !depth.is_null() {
            o["depth"] = depth;
        }
        let t = Instant::now();
        s.edit("t", &[op(o)], None).unwrap();
        row(
            &format!("texture 32x32x16 m, {pattern}"),
            t.elapsed().as_secs_f64(),
            &fingerprint(&s),
        );
    }

    // Scatter: 64 x 64 m of bushes.
    if want("scatter graph describe") {
        let d = tempfile::tempdir().unwrap();
        let mut s = terrain(&d, "gentle", 1);
        bush(&mut s);
        let t = Instant::now();
        let e = s
            .edit(
                "t",
                &[op(
                    json!({"op": "scatter", "prefabs": [{"prefab": "bush"}], "min": [0, 0], "max": [64, 64],
                "density": 10, "spacing": 1.5, "on": ["grass"]}),
                )],
                None,
            )
            .unwrap();
        row(
            "scatter 64x64 m",
            t.elapsed().as_secs_f64(),
            &format!("{} placed {}", e.active_ops_in_world - 2, fingerprint(&s)),
        );

        // Graph: raise, paint and scatter over 64 x 64 m.
        let t = Instant::now();
        s.edit(
            "t",
            &[op(json!({"op": "graph", "graph": graph(), "min": [100, 100], "max": [164, 164]}))],
            None,
        )
        .unwrap();
        row("graph run 64x64 m", t.elapsed().as_secs_f64(), &fingerprint(&s));

        // Describe: the edited world, then bare terrain.
        let t = Instant::now();
        let dsc = s.world_summary(&DescribeArgs { detail: 2, area: None }, &c).unwrap();
        row(
            "world_summary detail 2, edited",
            t.elapsed().as_secs_f64(),
            &hash_json(&serde_json::to_value(&dsc).unwrap()["grid"]),
        );
        let d = tempfile::tempdir().unwrap();
        let s = terrain(&d, "mountains", 5);
        let t = Instant::now();
        let dsc = s.world_summary(&DescribeArgs { detail: 2, area: None }, &c).unwrap();
        row(
            "world_summary detail 2, mountains",
            t.elapsed().as_secs_f64(),
            &hash_json(&serde_json::to_value(&dsc).unwrap()["grid"]),
        );
    }

    // Path finding: 72 m, first search and again.
    for style in ["gentle", "mountains"] {
        if !want("nav") {
            continue;
        }
        let d = tempfile::tempdir().unwrap();
        let s = terrain(&d, style, 1);
        let (path, cold, warm) = nav(&s, [0.0, 0.0], [60.0, 40.0]);
        let what = format!(
            "{:.0} m, {} squares, complete {}, {}",
            path.length,
            path.explored,
            path.complete,
            hash_json(&path)
        );
        row(&format!("nav 72 m cold, {style}"), cold, &what);
        row(&format!("nav 72 m warm, {style}"), warm, "");
    }

    // Templates.
    for name in ["coin_hunt", "race", "arena_survival", "parkour"] {
        if !want("template") {
            continue;
        }
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        let t = Instant::now();
        s.template_apply(name, "lvl", &Value::Null).unwrap();
        row(&format!("template_apply {name}"), t.elapsed().as_secs_f64(), &fingerprint(&s));
    }
}
