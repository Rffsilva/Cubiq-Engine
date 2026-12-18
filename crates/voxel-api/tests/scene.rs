//! Scenes (check, apply, export, files) and world_describe.

use serde_json::{Value, json};
use voxel_api::session::describe::DescribeArgs;
use voxel_api::session::entities::EntityPlace;
use voxel_api::session::scene::{Scene, SceneApplyOptions, SceneExportOptions, parse_text};
use voxel_api::{Cancel, ErrorCode, Session, SessionConfig};

fn session(root: &std::path::Path) -> Session {
    Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    })
}

fn scene(v: Value) -> Scene {
    serde_json::from_value(v).unwrap()
}

fn mat(s: &Session, p: [f64; 3]) -> String {
    s.voxel_get(&[p]).unwrap()[0].material_name.clone()
}

/// A project with a small prefab "post": a 0.5 m wide, 2 m tall rock post.
fn project(root: &std::path::Path) -> Session {
    let mut s = session(root);
    s.project_create("g", None, "").unwrap();
    s.world_create("shop", "empty", &json!({}), 1, "", false).unwrap();
    let ops = serde_json::from_value::<Vec<voxel_api::EditOp>>(json!([
        {"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [0.5, 2, 0.5]}, "material": "rock"}
    ]))
    .unwrap();
    s.edit("t", &ops, None).unwrap();
    s.prefab_from_region("post", [-1.0; 3], [3.0; 3], "", true, false, &Cancel::new(None))
        .unwrap();
    s
}

/// A small level: a walled yard with a floor material of its own, two
/// posts, light, a spawn, a goal trigger and a coin.
fn yard() -> Scene {
    scene(json!({
        "description": "a walled yard",
        "world": {"generator": "flat", "params": {"height": 0}},
        "steps": [
            {"id": "tiles", "op": "material", "name": "yard_tile", "color": "#c8b090"},
            {"op": "require", "prefabs": ["post"], "materials": ["yard_tile"]},
            {"id": "floor", "op": "paint", "shape": {"kind": "box", "min": [-6, -0.5, -6], "max": [6, 0.1, 6]}, "material": "yard_tile"},
            {"id": "wall", "op": "fill", "shape": {"kind": "box", "min": [-6, 0, 5.5], "max": [6, 2, 6]}, "material": "brick_red"},
            {"id": "gate", "op": "carve", "shape": {"kind": "box", "min": [-1, 0, 5.4], "max": [1, 1.8, 6.1]}},
            {"id": "post-a", "op": "stamp", "prefab": "post", "at": [-3, 0, 0]},
            {"id": "post-b", "op": "stamp", "prefab": "post", "at": [3, 0, 0], "on_ground": true},
            {"op": "lighting", "time": 17.5},
            {"id": "start", "op": "spawn", "pos": [0, 0, -4], "yaw": 90},
            {"id": "goal", "op": "trigger", "name": "goal", "pos": [0, 0, 5.75], "size": [2, 2, 1]},
            {"id": "coin", "op": "entity", "kind": "coin", "name": "coin_1", "pos": [0, 0.5, 0], "on_ground": true,
             "script": "kit/pickup", "props": {"value": 5}}
        ]
    }))
}

#[test]
fn check_names_the_step_and_field_of_every_error() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let good = s.scene_check(&yard()).unwrap();
    assert!(good.ok && good.problems.is_empty(), "{good:?}");
    assert_eq!((good.steps, good.ops["stamp"], good.ops["spawn"]), (11, 2, 1));

    let bad = scene(json!({
        "world": {"generator": "flat", "params": {"hieght": 3}},
        "steps": [
            {"id": "a", "op": "fill", "shape": {"kind": "sphere", "center": [0, 0, 0], "radius": 0.001}, "material": "rock"},
            {"id": "b", "op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "marble"},
            {"id": "c", "op": "stamp", "prefab": "tower", "at": [0, 0, 0]},
            {"id": "d", "op": "stamp", "prefab": "post", "at": [0, 0, 0], "rotation": 45},
            {"id": "e", "op": "entity", "kind": "prop", "model": "statue", "pos": [0, 0, 0]},
            {"id": "f", "op": "spawn", "pos": [0, 0, 0], "colour": "red"},
            {"id": "a", "op": "lighting", "time": 30},
            {"op": "require", "scripts": ["door", "kit/door"], "screens": ["hud"]},
            {"op": "scatter", "prefabs": [{"prefab": "pine"}], "min": [0, 0], "max": [9, 9], "density": 1},
            {"op": "entity", "kind": "coin", "pos": [0, 0, 0], "script": "bonus"},
            {"op": "dance"}
        ]
    }));
    let c = s.scene_check(&bad).unwrap();
    assert!(!c.ok);
    let find = |field: &str| {
        c.problems
            .iter()
            .find(|p| p.field == field)
            .unwrap_or_else(|| panic!("no problem at {field}: {:#?}", c.problems))
    };
    assert!(find("world.params").message.contains("hieght"));
    let p = find("steps[0].shape.radius");
    assert_eq!((p.step, p.id.as_deref()), (Some(0), Some("a")));
    assert!(find("steps[1].material").hint.is_some());
    assert!(find("steps[2].prefab").message.contains("tower"));
    assert!(find("steps[3].rotation").message.contains("0, 90, 180 or 270"));
    assert!(find("steps[4].model").message.contains("statue"));
    assert!(find("steps[5].colour").message.contains("unknown field"));
    assert!(find("steps[6].id").message.contains("step 0 already has the id 'a'"));
    assert_eq!(find("steps[6].time").step, Some(6));
    assert!(find("steps[7].scripts[0]").hint.as_ref().unwrap().contains("script_write"));
    assert!(find("steps[7].screens[0]").message.contains("no screen 'hud'"));
    assert!(
        !c.problems.iter().any(|p| p.field == "steps[7].scripts[1]"),
        "kit scripts are built in"
    );
    assert!(find("steps[8].prefabs[0].prefab").message.contains("pine"));
    let w = find("steps[9].script");
    assert_eq!(w.severity, "warning");
    assert!(find("steps[10].op").hint.as_ref().unwrap().contains("trigger"));
    assert_eq!((c.errors, c.warnings), (13, 1), "{:#?}", c.problems);
    // Errors come first.
    assert_eq!(c.problems.last().unwrap().severity, "warning");

    // Nothing was changed by checking, and apply refuses the scene whole.
    let before = s.world_info("").unwrap().journal_entries;
    let e = s
        .scene_apply("t", "bad", &bad, &SceneApplyOptions::default(), &Cancel::new(None))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidArgument);
    // (The world settings are not looked at: the open world exists.)
    assert!(e.message.contains("12 errors") && e.message.contains("nothing was changed"), "{e}");
    assert!(e.hint.unwrap().contains("scene_check"));
    assert_eq!(s.world_info("").unwrap().journal_entries, before);
    assert!(s.entity_list().unwrap().is_empty());
    assert!(s.world_list().unwrap().iter().all(|w| w.name != "nowhere"));
}

#[test]
fn apply_builds_a_level_on_flat_ground() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let c = Cancel::new(None);
    let opts = SceneApplyOptions {
        world: Some("yard".into()),
        only: vec![],
    };
    let r = s.scene_apply("me", "yard", &yard(), &opts, &c).unwrap();
    assert!(r.created_world && r.world == "yard" && r.steps_applied == 11, "{r:?}");
    assert_eq!(s.world_name().unwrap(), "yard");
    // Voxels: floor painted, wall with a gate, both posts on the ground.
    assert_eq!(mat(&s, [2.0, -0.1, 2.0]), "yard_tile");
    assert_eq!(mat(&s, [4.0, 1.0, 5.75]), "brick_red");
    assert_eq!(mat(&s, [0.0, 1.0, 5.75]), "air");
    assert_eq!(mat(&s, [-3.0, 1.5, 0.0]), "rock");
    assert_eq!(mat(&s, [3.0, 1.5, 0.0]), "rock");
    assert_eq!(s.lighting().unwrap().time, Some(17.5));
    let list = s.entity_list().unwrap();
    assert_eq!(list.len(), 3);
    let coin = list.iter().find(|e| e.name == "coin_1").unwrap();
    assert_eq!((coin.pos, coin.script.as_deref()), ([0.0, 0.5, 0.0], Some("kit/pickup")));
    assert_eq!(coin.props["value"], json!(5));
    assert_eq!(list.iter().find(|e| e.kind == "trigger").unwrap().size, Some([2.0, 2.0, 1.0]));

    // Per step: what was made. Voxel steps before the on_ground stamp
    // share one journal entry; the stamp that needed the ground is next.
    let step = |id: &str| r.steps.iter().find(|x| x.id.as_deref() == Some(id)).unwrap();
    assert_eq!(step("floor").seq, step("post-a").seq);
    assert!(step("post-b").seq > step("post-a").seq);
    assert_eq!(step("post-b").pos, Some([3.0, 0.0, 0.0]));
    assert_eq!(step("coin").entity, Some(coin.id));
    assert_eq!((r.journal_entries.len(), r.entity_ids.len()), (2, 3));
    assert!(r.changed_min.unwrap()[0] <= -6.0 && r.changed_max.unwrap()[1] >= 2.0);

    // Journaled like any edit: labelled, and undone with undo.
    let h = s.history(10, 0).unwrap();
    assert_eq!(h.items[0].label.as_deref(), Some("scene yard"));
    s.undo("me").unwrap();
    s.undo("me").unwrap();
    assert_eq!(mat(&s, [4.0, 1.0, 5.75]), "air");
    assert_eq!(mat(&s, [2.0, -0.1, 2.0]), "grass");

    // Applying again is refused before anything changes: the names exist.
    let e = s.scene_apply("me", "yard", &yard(), &opts, &c).unwrap_err();
    assert_eq!(e.field.as_deref(), Some("steps[9].name"), "{e}");
    assert!(e.message.contains("step 9 (id 'goal')"), "{e}");

    // A subset by id and index, in the scene's order.
    let only = SceneApplyOptions {
        world: None,
        only: vec![json!("wall"), json!(2)],
    };
    let r = s.scene_apply("me", "yard", &yard(), &only, &c).unwrap();
    assert_eq!(r.steps.iter().map(|x| x.step).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(mat(&s, [0.0, 1.0, 5.75]), "brick_red", "the gate was not carved this time");
    assert!(!r.created_world && r.entity_ids.is_empty());
}

#[test]
fn apply_follows_the_ground_on_terrain() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let c = Cancel::new(None);
    let sc = scene(json!({
        "world": {"generator": "terrain", "params": {"style": "gentle"}, "seed": 7},
        "steps": [
            {"id": "pad", "op": "fill", "shape": {"kind": "cylinder", "base": [40, -200, 40], "height": 260, "radius": 3}, "material": "concrete"},
            {"id": "on-pad", "op": "spawn", "pos": [40, 0, 40], "on_ground": true},
            {"id": "post", "op": "stamp", "prefab": "post", "at": [10, 0, -20], "on_ground": true},
            {"id": "far", "op": "spawn", "pos": [-30, 0, 15], "on_ground": true},
            {"id": "path", "op": "spline", "kind": "path", "points": [[-30, 0, 15], [-10, 0, 0], [10, 0, -18]]}
        ]
    }));
    let opts = SceneApplyOptions {
        world: Some("hills".into()),
        only: vec![],
    };
    let r = s.scene_apply("me", "hills", &sc, &opts, &c).unwrap();
    let ground = |x: f64, z: f64| s.ground_height(&[[x, z]], &c).unwrap()[0].height.unwrap();
    let list = s.entity_list().unwrap();
    // The first spawn stands on the pad built by the step before it.
    assert!((list[0].pos[1] - 60.0).abs() < 0.07, "{:?}", list[0].pos);
    // The second stands on the hills, wherever they are (the path that
    // was laid afterwards levels the ground a little under it).
    assert!((list[1].pos[1] - ground(-30.0, 15.0)).abs() < 1.0, "{:?}", list[1].pos);
    let post = r.steps.iter().find(|x| x.id.as_deref() == Some("post")).unwrap().pos.unwrap();
    assert!(post[1].abs() > 0.01, "the hills are not at y = 0 there: {post:?}");
    assert_eq!(mat(&s, [post[0], post[1] + 1.0, post[2]]), "rock");
    assert_eq!(mat(&s, [post[0], post[1] + 2.5, post[2]]), "air");
    assert_eq!(
        s.voxel_get(&[[-10.0, ground(-10.0, 0.0) - 0.05, 0.0]]).unwrap()[0].material_name,
        "sand"
    );
}

#[test]
fn a_step_that_fails_while_running_takes_the_others_back() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let c = Cancel::new(None);
    // The check cannot know there is no ground under the last step in an
    // empty world.
    let sc = scene(json!({
        "world": {"generator": "empty"},
        "steps": [
            {"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [4, 1, 4]}, "material": "rock"},
            {"op": "lighting", "time": 3},
            {"op": "spawn", "pos": [2, 0, 2], "on_ground": true},
            {"id": "lost", "op": "entity", "kind": "coin", "pos": [50, 0, 50], "on_ground": true}
        ]
    }));
    let opts = SceneApplyOptions {
        world: Some("void".into()),
        only: vec![],
    };
    let e = s.scene_apply("me", "void", &sc, &opts, &c).unwrap_err();
    assert_eq!(e.code, ErrorCode::FailedPrecondition);
    assert_eq!(e.field.as_deref(), Some("steps[3].pos"));
    assert!(e.message.contains("step 3 (id 'lost')") && e.message.contains("undone"), "{e}");
    assert_eq!(mat(&s, [2.0, 0.5, 2.0]), "air");
    assert!(s.entity_list().unwrap().is_empty());
    assert_eq!(s.lighting().unwrap().time, None);
    assert_eq!(s.world_info("").unwrap().active_ops, 0);
}

#[test]
fn export_then_apply_reproduces_entities_and_prefabs() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let c = Cancel::new(None);
    let opts = |w: &str| SceneApplyOptions {
        world: Some(w.into()),
        only: vec![],
    };
    s.scene_apply("me", "yard", &yard(), &opts("yard"), &c).unwrap();
    // More than the scene made: a turned, mirrored stamp and a sculpted
    // bump (which a scene cannot say).
    let ops = serde_json::from_value::<Vec<voxel_api::EditOp>>(json!([
        {"op": "stamp", "prefab": "post", "at": [1.03, 0, -3.3], "rotation": 90, "mirror": true},
        {"op": "sculpt", "brush": "raise", "path": [[-4, 0, -4]], "radius": 1.5}
    ]))
    .unwrap();
    s.edit("me", &ops, None).unwrap();

    let x = s.scene_export(&SceneExportOptions::default()).unwrap();
    assert_eq!((x.entities, x.edit_ops), (3, 6), "{x:?}");
    assert!(x.skipped_ops >= 1 && x.notes[0].contains("left out"), "{:?}", x.notes);
    let w = x.scene.world.as_ref().unwrap();
    assert_eq!((w.generator.as_str(), w.params["height"].as_f64()), ("flat", Some(0.0)));
    let op = |name: &str| x.scene.steps.iter().filter(|st| st["op"] == name).count();
    assert_eq!(
        (
            op("material"),
            op("require"),
            op("stamp"),
            op("spawn"),
            op("trigger"),
            op("entity"),
            op("lighting")
        ),
        (1, 1, 3, 1, 1, 1, 1)
    );
    // It reads as the JSON an agent would write.
    let text = serde_json::to_string_pretty(&x.scene).unwrap();
    assert!(
        text.contains("\"prefab\": \"post\"") && text.contains("\"material\": \"yard_tile\""),
        "{text}"
    );
    assert_eq!(parse_text(&text, false).unwrap(), x.scene);
    assert!(s.scene_check(&scene(json!({"steps": x.scene.steps.clone()}))).is_ok());

    // Saved, listed, read back and applied into a world that does not exist.
    let info = s.scene_save("yard-copy", &x.scene).unwrap();
    assert_eq!((info.steps, info.generator.as_deref()), (x.steps, Some("flat")));
    assert_eq!(s.scene_list().unwrap().len(), 1);
    let back = s.scene_get("yard-copy").unwrap();
    assert_eq!(back, x.scene);
    let original = s.entity_list().unwrap();
    s.scene_apply("me", "yard-copy", &back, &opts("yard-2"), &c).unwrap();
    assert_eq!(s.world_name().unwrap(), "yard-2");
    assert_eq!(s.entity_list().unwrap(), original, "same entities, ids included");
    assert_eq!(s.lighting().unwrap().time, Some(17.5));
    assert_eq!(mat(&s, [4.0, 1.0, 5.75]), "brick_red");
    assert_eq!(mat(&s, [0.0, 1.0, 5.75]), "air");

    // The same prefab copies stand in the same places in both worlds.
    let placed = |s: &Session| {
        let dsc = s.world_describe(&DescribeArgs { detail: 2, area: None }, &c).unwrap();
        serde_json::to_value(&dsc.prefabs_placed.prefabs).unwrap()
    };
    let copy = placed(&s);
    assert_eq!(copy[0]["prefab"], "post");
    assert_eq!(copy[0]["count"], 3);
    s.world_open("yard").unwrap();
    assert_eq!(placed(&s), copy);
    // And exporting the copy gives the same steps again.
    s.world_open("yard-2").unwrap();
    let again = s.scene_export(&SceneExportOptions::default()).unwrap();
    assert_eq!(again.scene.steps, x.scene.steps);
    assert_eq!(again.skipped_ops, 0);

    // Without edits: only settings, lighting and entities.
    let light = s.scene_export(&SceneExportOptions { edits: false, max_ops: 10 }).unwrap();
    assert_eq!((light.edit_ops, light.entities), (0, 3));
    assert!(light.notes[0].contains("edits: false"));
}

#[test]
fn scene_files_json_and_toml() {
    let d = tempfile::tempdir().unwrap();
    let s = project(d.path());
    assert!(s.scene_list().unwrap().is_empty());
    assert_eq!(s.scene_get("nope").unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(s.scene_save("Bad Name", &yard()).unwrap_err().field.as_deref(), Some("name"));
    // A scene that does not parse is not saved, and the error says where.
    let e = s
        .scene_save("x", &scene(json!({"steps": [{"op": "spawn", "pos": [0, 0, 0]}, {"op": "spawn"}]})))
        .unwrap_err();
    assert_eq!(e.field.as_deref(), Some("steps[1].pos"), "{e}");
    assert_eq!(
        s.scene_save("x", &scene(json!({"steps": []}))).unwrap_err().field.as_deref(),
        Some("steps")
    );

    s.scene_save("yard", &yard()).unwrap();
    let dir = d.path().join("g/assets/scenes");
    assert!(dir.join("yard.json").exists());
    // A scene written by hand as TOML is read the same way.
    std::fs::write(
        dir.join("camp.toml"),
        "description = \"by hand\"\n[[steps]]\nop = \"spawn\"\npos = [1.0, 0.0, 2.0]\n[[steps]]\nop = \"fill\"\nmaterial = \"rock\"\nshape = { kind = \"box\", min = [0, 0, 0], max = [1, 1, 1] }\n",
    )
    .unwrap();
    let list = s.scene_list().unwrap();
    assert_eq!(
        list.iter().map(|i| (i.name.as_str(), i.file.as_str(), i.steps)).collect::<Vec<_>>(),
        [("camp", "toml", 2), ("yard", "json", 11)]
    );
    let camp = s.scene_get("camp").unwrap();
    assert!(s.scene_check(&camp).unwrap().ok);
    s.scene_delete("camp").unwrap();
    s.scene_delete("yard").unwrap();
    assert_eq!(s.scene_delete("yard").unwrap_err().code, ErrorCode::NotFound);
    assert!(s.scene_list().unwrap().is_empty());
}

#[test]
fn describe_summarises_a_world_in_one_bounded_answer() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let c = Cancel::new(None);
    let opts = SceneApplyOptions {
        world: Some("yard".into()),
        only: vec![],
    };
    s.scene_apply("me", "yard", &yard(), &opts, &c).unwrap();
    s.scene_save("yard", &yard()).unwrap();
    s.script_write("rules", "game.on(\"join\", function(p) end)").unwrap();
    let place = |s: &mut Session, v: Value| s.entity_place(&serde_json::from_value::<EntityPlace>(v).unwrap()).unwrap();
    let buried = place(&mut s, json!({"kind": "prop", "model": "post", "pos": [4, -3, -4]}));
    let high = place(&mut s, json!({"kind": "spawn", "name": "sky", "pos": [-4, 6, -4]}));
    place(&mut s, json!({"kind": "coin", "pos": [2, 3, 2], "script": "kit/pickup"}));

    let w = s.world_describe(&DescribeArgs { detail: 1, area: None }, &c).unwrap();
    assert_eq!((w.world.as_str(), w.generator.as_str()), ("yard", "flat"));
    assert_eq!(w.terrain, "flat ground at y = 0 m (grass over dirt)");
    let e = w.edited.unwrap();
    assert!(e[0][0] <= -6.0 && e[1][0] >= 6.0 && e[1][1] >= 2.0, "{e:?}");
    assert_eq!(
        w.ground,
        Some([0.0, 0.0]),
        "the lawn (probes are coarse: `edited` has the wall's height)"
    );
    let g = w.grid.as_ref().unwrap();
    assert_eq!((g.cell_m, g.columns, g.rows, g.cells.len()), (32.0, 2, 2, 4));
    assert_eq!(w.area.min, [-32.0, -32.0]);
    let cell = g.cells.iter().find(|c| c.x == 0.0 && c.z == 0.0).unwrap();
    assert!(cell.edits >= 3 && cell.prefabs == 1 && cell.entities >= 2, "{cell:?}");
    assert!(cell.surface.is_some() && cell.ground.unwrap()[0] == 0.0);
    assert_eq!((w.prefabs_placed.total, w.prefabs_placed.prefabs[0].prefab.as_str()), (2, "post"));
    assert_eq!(w.prefabs_placed.prefabs[0].positions, [[-3.0, 0.0, 0.0], [3.0, 0.0, 0.0]]);
    assert_eq!(w.entities.total, 6);
    let kinds: Vec<(&str, usize)> = w.entities.kinds.iter().map(|k| (k.kind.as_str(), k.count)).collect();
    assert_eq!(kinds, [("spawn", 2), ("trigger", 1), ("coin", 2), ("prop", 1)]);
    let coin = &w.entities.kinds[2].items[0];
    assert_eq!((coin.name.as_str(), coin.script.as_deref()), ("coin_1", Some("kit/pickup")));
    assert_eq!(coin.props.as_ref().unwrap()["value"], json!(5));
    assert_eq!(w.assets.scripts.names, ["rules"]);
    assert_eq!(w.assets.scenes.names, ["yard"]);
    assert_eq!(w.assets.prefabs.names, ["post"]);
    assert_eq!(w.assets.materials.names, ["yard_tile"]);
    assert_eq!(w.lighting.time, Some(17.5));
    assert_eq!((w.journal.active_ops, w.journal.can_undo, w.pins.open), (5, true, 0));
    // Problems: the buried prop and the spawn in the air, nothing else
    // (the hovering coin has a script, the trigger is a volume).
    let kinds: Vec<(&str, Option<u32>)> = w.problems.iter().map(|p| (p.kind.as_str(), p.entity)).collect();
    assert_eq!(
        kinds,
        [("underground", Some(buried.id)), ("floating", Some(high.id))],
        "{:#?}",
        w.problems
    );
    assert!(w.problems[1].message.contains("6.0 m above the ground") && w.problems[1].message.contains("sky"));

    // Levels of detail and a box to look closer.
    let brief = s.world_describe(&DescribeArgs { detail: 0, area: None }, &c).unwrap();
    assert!(brief.grid.is_none() && brief.entities.kinds[0].items.is_empty() && brief.entities.kinds[0].more == 2);
    let near = s
        .world_describe(
            &DescribeArgs {
                detail: 2,
                area: Some(voxel_api::session::describe::Area {
                    min: [-8.0, -8.0],
                    max: [-1.0, 1.0],
                }),
            },
            &c,
        )
        .unwrap();
    assert_eq!(near.grid.as_ref().unwrap().cell_m, 16.0);
    assert_eq!((near.entities.total, near.prefabs_placed.total), (1, 1), "only what is in the box");
    assert_eq!(
        s.world_describe(&DescribeArgs { detail: 3, area: None }, &c)
            .unwrap_err()
            .field
            .as_deref(),
        Some("detail")
    );

    // Bounded however much there is: 600 entities and 300 stamps far apart.
    let mut steps = Vec::new();
    for i in 0..300 {
        let (x, z) = ((i % 20) as f64 * 97.0, (i / 20) as f64 * 113.0);
        steps.push(json!({"op": "stamp", "prefab": "post", "at": [x, 0, z]}));
        steps.push(json!({"op": "entity", "kind": "coin", "pos": [x, 3, z + 2.0], "props": {"value": i}}));
        steps.push(json!({"op": "entity", "kind": format!("thing{}", i % 30), "pos": [x + 2.0, 0, z]}));
    }
    s.scene_apply("me", "many", &scene(json!({"steps": steps})), &SceneApplyOptions::default(), &c)
        .unwrap();
    for detail in 0..=2 {
        let big = s.world_describe(&DescribeArgs { detail, area: None }, &c).unwrap();
        let bytes = serde_json::to_string(&big).unwrap().len();
        assert!(bytes < [8, 40, 110][detail as usize] * 1024, "detail {detail}: {bytes} bytes");
        assert_eq!((big.entities.total, big.prefabs_placed.total), (606, 302));
        if detail > 0 {
            let g = big.grid.unwrap();
            assert!(
                g.cells.len() <= [0, 100, 400][detail as usize] && g.cell_m >= 64.0,
                "{} cells of {}",
                g.cells.len(),
                g.cell_m
            );
            assert!(big.problems.len() <= 30 && big.problems_more > 0);
        }
    }
}

#[test]
fn describe_reads_terrain_heights() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project(d.path());
    let c = Cancel::new(None);
    s.world_create("hills", "terrain", &json!({"style": "gentle"}), 3, "", false)
        .unwrap();
    let t = std::time::Instant::now();
    let w = s.world_describe(&DescribeArgs { detail: 1, area: None }, &c).unwrap();
    eprintln!("describe of fresh terrain: {:?}", t.elapsed());
    assert!(w.edited.is_none() && w.terrain.contains("gentle"));
    let g = w.grid.unwrap();
    assert_eq!(g.cells.len(), g.columns * g.rows);
    let [lo, hi] = w.ground.unwrap();
    assert!(hi > lo, "hills are not level: {lo}..{hi}");
    // The grid agrees with the exact ground query to within the coarse
    // probe's voxel (0.25 m).
    let cell = &g.cells[0];
    let (x, z) = (cell.x + g.cell_m / 6.0, cell.z + g.cell_m / 6.0);
    let exact = s.ground_height(&[[x, z]], &c).unwrap()[0].height.unwrap();
    let [clo, chi] = cell.ground.unwrap();
    assert!(exact >= clo - 0.3 && exact <= chi + 0.3, "{exact} outside {clo}..{chi}");
    assert_eq!(w.problems[0].kind, "no_spawn");
}
