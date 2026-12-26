//! Clay, the 3D model language, over MCP: write a model from words, have
//! its parts counted, copy one from a file, and learn from a picture.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

async fn start(dir: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(dir.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    c
}

const DEMON: &str = "model demon \"six wings, three arms\"
style painted
color ember #ffb02e glow=1
meant wing=6 arm=3 leg=2 head=1
body human height=1.8 muscle=1 eyes=ember
part arm3 on chest at=-0.05,chest_up*0.62,shoulder*0.72 melt=0.04 is=human_arm size=body_unit thick=arm_thick
part wing on chest at=chest_back*0.8,chest_up*0.75,0.07 pair copies=3 step=-0.02,-0.13,0 spin=0,34,0 grow=0.84 turn=0,-8,18 is=wing_bat span=1
pose arm3 swing=120 spread=48
";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_demon_from_words_has_what_was_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let lang = ok(&mut c, "model_language", json!({})).await;
    let text = lang["reference"].as_str().unwrap();
    assert!(text.contains("`wing_bat`") && text.contains("`toon`") && !text.contains("KIT_TABLE"));

    let w = ok(&mut c, "model_write", json!({"name": "demon", "source": DEMON})).await;
    assert_eq!(w["counts_right"], true, "{}", w["report"]);
    assert!(w["report"].as_str().unwrap().contains("6 wing"), "{}", w["report"]);
    assert_eq!(w["saved"]["prefab"]["name"], "demon");
    assert!(tmp.path().join("game/assets/clay/demon.clay").exists());
    assert!(tmp.path().join("game").join(w["picture"].as_str().unwrap()).exists());

    // Its rig has the extra limbs, and stands with its feet on the floor.
    let rig = ok(&mut c, "rig_get", json!({"name": "demon"})).await;
    let parts: Vec<&str> = rig["rig"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    for p in ["arm_l", "arm_r", "arm3", "elbow3", "wing1_l", "wing3_r", "head", "foot_l"] {
        assert!(parts.contains(&p), "{p} is not in {parts:?}");
    }

    // 8 mm voxels, and 4 mm on what people look at closely.
    let mut fine = std::collections::HashMap::new();
    for p in ["demon--head", "demon--hand_r", "demon--chest"] {
        let t = std::fs::read_to_string(tmp.path().join(format!("game/assets/prefabs/{p}.toml"))).unwrap();
        let d: u32 = t.lines().find_map(|l| l.strip_prefix("detail = ")).unwrap().parse().unwrap();
        fine.insert(p, d);
    }
    assert_eq!((fine["demon--head"], fine["demon--hand_r"], fine["demon--chest"]), (16, 16, 8));
    // However fine, the head sits on the neck and the feet on the floor.
    let coarse = ok(&mut c, "model_write", json!({"name": "blocky", "source": DEMON, "detail": 2})).await;
    let notes = coarse["saved"]["notes"].to_string();
    assert!(notes.contains("the rig shows voxels of 31 mm\""), "{notes}");
    let blocky = ok(&mut c, "rig_get", json!({"name": "blocky"})).await;
    let find = |r: &Value, n: &str| {
        r["rig"]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == n)
            .unwrap()
            .clone()
    };
    for n in ["hips", "chest", "head", "hand_r", "foot_l"] {
        let (a, b) = (find(&rig, n), find(&blocky, n));
        assert_eq!(a["parent"], b["parent"]);
        for k in ["pivot", "offset"] {
            for i in 0..3 {
                let d = a[k][i].as_f64().unwrap() - b[k][i].as_f64().unwrap();
                assert!(d.abs() < 0.04, "{n} {k}: {} and {}", a[k], b[k]);
            }
        }
    }
    let a = c
        .call("model_write", json!({"name": "no", "source": DEMON, "close_detail": 5}))
        .await
        .unwrap();
    assert!(!a.ok && a.text.contains("close_detail") && a.text.contains("4 mm"), "{}", a.text);

    // The same name again is refused before the long build.
    let a = c.call("model_write", json!({"name": "demon", "source": DEMON})).await.unwrap();
    assert!(!a.ok && a.text.contains("overwrite"), "{}", a.text);

    let look = ok(
        &mut c,
        "model_look",
        json!({"name": "demon", "part": "head", "yaw": [20], "style": "toon", "letters": false}),
    )
    .await;
    assert!(look["report"].as_str().unwrap().contains("head on neck"));
    let src = ok(&mut c, "model_source", json!({"name": "demon"})).await;
    assert_eq!(src["source"], DEMON);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mistakes_are_named_and_counts_are_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let a = c
        .call("model_write", json!({"name": "x", "source": "model x\nball size=0.5\nbal size=1"}))
        .await
        .unwrap();
    assert!(!a.ok && a.text.contains("line 3"), "{}", a.text);
    assert!(!tmp.path().join("game/assets/clay/x.clay").exists());

    let two = "model table\nmeant leg=4\nbox size=1,0.05,1 at=0,0.7,0 color=#8a5a30\npart leg at=0.4,0,0.4 pair\n  cyl r=0.04 height=0.68 base\npart lamp at=0,1.5,0\n  ball size=0.2 color=#f0d060";
    let l = ok(&mut c, "model_look", json!({"source": two})).await;
    let r = l["report"].as_str().unwrap();
    assert!(r.contains("meant 4 x leg, but there are 2"), "{r}");
    assert!(r.contains("floating") && r.contains("'lamp'"), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copies_a_file_and_reads_a_picture() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let mug = "model mug\nstyle toy\nlathe 0.0,0 0.2,0 0.22,0.5 0.18,0.5 0.17,0.05 0,0.05 color=#c03028\npart handle at=0,0.25,0.2\n  ring r=0.13 thick=0.05 aim=front color=#f0e0c0";
    ok(&mut c, "model_write", json!({"name": "mug", "source": mug})).await;
    let e = ok(&mut c, "model_export", json!({"name": "mug"})).await;
    assert!(e["bytes"].as_u64().unwrap() > 1000);

    // Its own GLB, read back as somebody else's model.
    let m = ok(&mut c, "model_match", json!({"file": e["file"], "save_as": "mug2"})).await;
    assert!(m["score"].as_f64().unwrap() > 90.0, "{m}");
    let k = ok(&mut c, "model_compare", json!({"name": "mug", "file": e["file"]})).await;
    assert!(k["score"].as_f64().unwrap() > 90.0, "{k}");

    // And its own picture.
    let l = ok(&mut c, "model_look", json!({"name": "mug", "yaw": [60]})).await;
    let p = ok(&mut c, "model_picture", json!({"file": l["picture"]})).await;
    assert!(p["reading"].as_str().unwrap().contains("color c1 #"), "{p}");
    let k = ok(&mut c, "model_compare", json!({"name": "mug", "file": l["picture"]})).await;
    assert!(k["score"].as_f64().unwrap() > 70.0, "{k}");
    let t = ok(&mut c, "model_typical", json!({"what": "office chair"})).await;
    assert!(t["text"].as_str().unwrap().contains("real models measured"), "{t}");
    assert!(t["next"].as_str().unwrap().contains("kind=office_chair"), "{t}");
    let t = ok(&mut c, "model_typical", json!({})).await;
    assert!(t["text"].as_str().unwrap().contains("lighthouse"), "{t}");
    let bad = c.call("model_picture", json!({"file": "voxel.toml"})).await.unwrap();
    assert!(!bad.ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_person_is_saved_both_ways() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let words = ok(&mut c, "model_language", json!({"example": "person"})).await;
    let words = words["reference"].as_str().unwrap();
    assert!(words.contains("`nose_width`") && !words.contains("ALL_CHANGES"));

    let text = "model guard\noutput smooth\nperson woman athletic age=30 height=1.68\npart helmet on head at=0,crown_up,0\n  ball at=0,-0.05,0 size=0.22,0.14,0.18 color=#9aa2ad";
    let w = ok(&mut c, "model_write", json!({"name": "guard", "source": text, "detail": 4})).await;
    assert_eq!(w["counts_right"], true, "{}", w["report"]);
    assert_eq!(w["saved"]["smooth"], "assets/clay/guard.glb");
    assert!(w["saved"]["rig"].is_object(), "{}", w["saved"]);
    let glb = tmp.path().join("game/assets/clay/guard.glb");
    assert!(glb.metadata().unwrap().len() > 500_000);

    // The same text as voxels alone takes the smooth one away.
    let text = text.replace("output smooth", "output voxels");
    let a = json!({"name": "guard", "source": text, "detail": 4, "overwrite": true});
    let w = ok(&mut c, "model_write", a).await;
    assert!(w["saved"]["smooth"].is_null() && !glb.exists());

    let bad = json!({"name": "claw", "source": "model claw\nperson man hand_size=1"});
    let bad = c.call("model_write", bad).await.unwrap();
    assert!(!bad.ok && bad.text.contains("line 2") && bad.text.contains("hand"), "{}", bad.text);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drafts_leave_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let count = |root: &std::path::Path| {
        let t = std::fs::read_to_string(root.join("game/materials.toml")).unwrap();
        t.matches("[[material]]").count()
    };
    for colour in ["#c03030", "#30a040", "#3040c0"] {
        let text = format!("model ball\nball size=0.8 color={colour}");
        let a = json!({"name": "ball", "source": text, "overwrite": true});
        ok(&mut c, "model_write", a.clone()).await;
        // As many colours as in a game that never had another one.
        let fresh = tempfile::tempdir().unwrap();
        ok(&mut start(fresh.path()).await, "model_write", a).await;
        assert_eq!(count(tmp.path()), count(fresh.path()), "{colour}");
    }
    ok(&mut c, "material_define", json!({"name": "later", "color": "#112233"})).await;
    let look = ok(&mut c, "project_clean", json!({})).await;
    assert_eq!((&look["applied"], &look["names"]), (&json!(false), &json!(["later"])));
    assert_eq!(look["model_files"], 0);
    let done = ok(&mut c, "project_clean", json!({"apply": true, "keep": ["later"]})).await;
    assert_eq!(done["materials"], 0);
    ok(&mut c, "project_clean", json!({"apply": true})).await;
    let list = ok(&mut c, "material_list", json!({})).await.to_string();
    assert!(!list.contains("\"later\"") && list.contains("\"ball_0\""));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_chooses_voxels_or_smooth() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let cat = "model cat\npart body at=0,0.3,0\n  ball size=0.4\npart head on body at=0.2,0.1,0\n  ball size=0.2";
    let cube = cat.replace("model cat", "model cube\noutput voxels");
    for (name, text) in [("cat", cat), ("cube", &cube), ("cup", "model cup\ncyl r=0.1 height=0.2")] {
        let w = ok(&mut c, "model_write", json!({"name": name, "source": text, "detail": 2})).await;
        assert!(w["saved"]["smooth"].is_null(), "voxels unless asked: {name}");
    }
    let is = ok(&mut c, "project_look", json!({})).await;
    assert_eq!((&is["look"], &is["smooth"]), (&json!("voxels"), &json!([])));

    let is = ok(&mut c, "project_look", json!({"look": "smooth_characters"})).await;
    assert_eq!((&is["smooth"], &is["own"]), (&json!(["cat"]), &json!(["cube"])), "{is}");
    assert!(is["left"].is_null());
    let rig = ok(&mut c, "rig_get", json!({"name": "cat"})).await;
    assert_eq!(rig["rig"]["smooth"], "clay/cat");
    // Models written later follow it, and the game remembers.
    let dog = cat.replace("model cat", "model dog");
    let w = ok(&mut c, "model_write", json!({"name": "dog", "source": dog, "detail": 2})).await;
    assert_eq!(w["saved"]["smooth"], "assets/clay/dog.glb");
    assert_eq!(ok(&mut c, "project_info", json!({})).await["look"], "smooth_characters");

    let is = ok(&mut c, "project_look", json!({"look": "smooth"})).await;
    assert_eq!(is["smooth"], json!(["cat", "cup", "dog"]));
    let is = ok(&mut c, "project_look", json!({"look": "voxels"})).await;
    assert_eq!((&is["smooth"], &is["left"]), (&json!([]), &json!(null)));
    let rig = ok(&mut c, "rig_get", json!({"name": "cat"})).await;
    assert!(rig["rig"]["smooth"].is_null() && !tmp.path().join("game/assets/clay/cat.glb").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_chooses_how_voxel_people_are_drawn() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let one = "model ann\nperson woman height=1.6\nhair bob #803020\nwear dress #208060\npart hat on head\n  ball size=0.2 color=#d0b040";
    let own = one.replace("model ann", "model bea\noutput voxels blocky");
    let detail = async |c: &mut InProcess, name: &str| {
        let rig = ok(c, "rig_get", json!({"name": name})).await;
        let parts = rig["rig"]["parts"].as_array().unwrap().clone();
        assert!(parts.iter().any(|p| p["name"] == "hat"), "{parts:?}");
        let p = ok(c, "prefab_info", json!({"name": format!("{name}--head")})).await;
        p["detail"].clone()
    };
    for (name, text) in [("ann", one), ("bea", &own)] {
        ok(&mut c, "model_write", json!({"name": name, "source": text})).await;
    }
    assert_eq!(detail(&mut c, "bea").await, 4);
    let is = ok(&mut c, "project_look", json!({"look": "blocky"})).await;
    assert!(is["left"].is_null() && is["smooth"] == json!([]), "{is}");
    assert_eq!(detail(&mut c, "ann").await, 4);
    let is = ok(&mut c, "project_look", json!({"look": "lifelike"})).await;
    assert!(is["left"].is_null(), "{is}");
    assert_ne!(detail(&mut c, "ann").await, 4);
    assert_eq!(detail(&mut c, "bea").await, 4, "its own text goes before the game");
}
