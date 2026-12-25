//! Kata, the animation language, over MCP: write a movement as text, see
//! it as words, copy a recording and compare the two.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const KICK: &str = "meant kick
lag 0.02
pose guard: hips turn=25; foot_l at=0.18,0,-0.14; foot_r at=-0.28,0,0.16; arms swing=35 spread=8; elbows bend=105
pose chamber: hips turn=8 bend=-6; foot_l at=0,0,-0.1; leg_r swing=100; knee_r bend=118; spine bend=12; arms swing=30 spread=14; elbows bend=100
pose strike = chamber: hips turn=-14 bend=-20; leg_r swing=112; knee_r bend=4; arm_r swing=-20; elbow_r bend=50
at 0 guard
at 0.38 chamber: hips fwd=0.18
at 0.50 strike snap: hips fwd=0.20
at 0.57 same
at 0.76 chamber
at 1.2 guard stop: hips fwd=0
plant foot_l 0-1.2
event 0.50 hit
";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_and_see_movement_in_kata() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    let lang = ok(&mut c, "motion_language", json!({})).await;
    assert!(lang["reference"].as_str().unwrap().contains("## Beats"));
    assert!(lang["movements"].as_array().unwrap().iter().any(|m| m["name"] == "backflip"));

    // Written from nothing, it is seen as what it is and plays as a clip.
    let kick = ok(&mut c, "motion_write", json!({"name": "my-kick", "source": KICK})).await;
    assert_eq!(kick["seen"]["looks_like"][0]["what"], json!("kick"), "{kick}");
    assert!(
        kick["seen"]["scores"]["overall"].as_f64().unwrap() >= 8.0,
        "{}",
        kick["seen"]["verdict"]
    );
    assert_eq!(kick["clip"]["rig"], json!("human"));
    assert!(
        kick["play_it"]
            .as_str()
            .unwrap()
            .contains("game.play(id, \"my-kick\", {once = true})")
    );
    assert!(tmp.path().join("game/assets/motions/human/my-kick.kata").exists());
    let rig = ok(&mut c, "rig_get", json!({"name": "human"})).await;
    let clip = &rig["rig"]["clips"]["my-kick"];
    assert_eq!(clip["events"][0]["name"], json!("hit"), "{clip}");
    for auto in ["idle", "walk", "run", "jump", "fall"] {
        assert!(rig["rig"]["clips"][auto].is_object(), "{auto}");
    }

    // The clip on the rig is the movement that was written.
    let same = ok(
        &mut c,
        "motion_compare",
        json!({"a": {"name": "my-kick"}, "b": {"rig": "human", "clip": "my-kick"}}),
    )
    .await;
    assert!(same["similarity"].as_f64().unwrap() > 90.0, "{same}");

    // The example in the tool's own description is a good movement.
    let tools = c.request("tools/list", json!({})).await.unwrap();
    let tools = tools["tools"].as_array().unwrap();
    let write = tools.iter().find(|t| t["name"] == "motion_write").unwrap();
    let about = write["description"].as_str().unwrap();
    let example = &about[about.find("Example: ").unwrap() + 9..about.len() - 1];
    let example: Value = serde_json::from_str(example).unwrap();
    let r = ok(&mut c, "motion_write", example).await;
    assert!(
        r["seen"]["verdict"].as_str().unwrap().starts_with("Good"),
        "{}",
        r["seen"]["verdict"]
    );

    // Not written over unasked; its source comes back as it was.
    assert!(!c.call("motion_write", json!({"name": "my-kick", "source": KICK})).await.unwrap().ok);
    assert_eq!(ok(&mut c, "motion_source", json!({"name": "my-kick"})).await["source"], json!(KICK));
    // One movement starts from another of the project.
    let fast = ok(
        &mut c,
        "motion_write",
        json!({"name": "fast-kick", "source": "base my-kick\nspeed 1.1\nmirror"}),
    )
    .await;
    let what = fast["seen"]["facts"]["fastest_foot"]["what"].as_str().unwrap();
    assert_eq!(what, "left foot", "{fast}");

    // A sword in the hand: where it points, and the line that puts a model there.
    let cut = ok(&mut c, "motion_write", json!({"name": "cut", "source": "base sword_cut"})).await;
    assert_eq!(cut["seen"]["held"][0]["what"], json!("sword"), "{cut}");
    let line = "game.attach(id, \"hand_r\", \"sword\", {offset = {";
    assert!(cut["play_it"].as_str().unwrap().contains(line), "{}", cut["play_it"]);

    // A project's own version of a ready movement can start from it, twice.
    for _ in 0..2 {
        let own = json!({"name": "bow", "source": "base bow\nspeed 1.1", "overwrite": true});
        ok(&mut c, "motion_write", own).await;
    }

    // Mistakes come all together, with their lines, and nothing is saved.
    let bad = c
        .call("motion_write", json!({"name": "bad", "source": "pose a: kne_l bend=9\nat 0 b"}))
        .await
        .unwrap();
    assert!(
        !bad.ok && bad.text.contains("line 1") && bad.text.contains("line 2"),
        "{}",
        bad.text
    );
    assert!(!tmp.path().join("game/assets/motions/human/bad.kata").exists());

    // The blocky player takes a movement too: its legs have no knees.
    let p = ok(
        &mut c,
        "motion_write",
        json!({"name": "wave", "source": "base wave", "rig": "player"}),
    )
    .await;
    assert_eq!(p["clip"]["rig"], json!("player"), "{p}");
    ok(&mut c, "motion_look", json!({"rig": "player", "clip": "walk"})).await;

    ok(&mut c, "motion_delete", json!({"name": "fast-kick"})).await;
    assert!(!c.call("motion_source", json!({"name": "fast-kick"})).await.unwrap().ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copy_a_recording() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    // Four seconds of a walk, as a motion capture file.
    let mut m = voxel_kata::parse(voxel_kata::moves::source("walk").unwrap()).unwrap().motion(60.0);
    let (n, step) = (m.frames(), m.root[m.frames() - 1] - m.root[0]);
    let bones = m.body.bones.len();
    m.looped = false;
    for k in 1..4 {
        for f in 0..n {
            let p = m.root[f] + glam::DVec3::new(step.x, 0.0, step.z) * k as f64 * n as f64 / (n - 1) as f64;
            m.root.push(p);
            let t = m.turns[f * bones..(f + 1) * bones].to_vec();
            m.turns.extend(t);
        }
    }
    std::fs::create_dir_all(tmp.path().join("game/refs")).unwrap();
    std::fs::write(tmp.path().join("game/refs/walk.bvh"), voxel_kata::bvh::write(&m)).unwrap();

    let seen = ok(&mut c, "motion_look", json!({"file": "refs/walk.bvh", "meant": "walk"})).await;
    assert_eq!(seen["looks_like"][0]["what"], json!("walk"), "{}", seen["verdict"]);

    let r = ok(
        &mut c,
        "motion_match",
        json!({"file": "refs/walk.bvh", "loop_seconds": [0.8, 1.5], "onto_height": 1.75, "save_as": "stroll"}),
    )
    .await;
    assert!(r["comparison"]["similarity"].as_f64().unwrap() > 90.0, "{}", r["comparison"]);
    assert_eq!(r["clip"]["looping"], json!(true), "{r}");
    assert_eq!(r["clip"]["travel"], json!([0.0, 0.0]), "a loop stays in place");
    assert_eq!(r["comparison"]["measures"].as_array().unwrap().len(), 12);

    // Taken from its middle it starts at the origin, or stays where it was.
    let take = json!({"file": "refs/walk.bvh", "from": 2.0, "to": 3.0});
    let r = ok(&mut c, "motion_match", take.clone()).await;
    assert!(r["begins"][0].as_f64().unwrap().abs() < 0.02, "{}", r["begins"]);
    let mut there = take;
    there["keep_place"] = json!(true);
    let r = ok(&mut c, "motion_match", there).await;
    let was = m.root[120].x;
    assert!((r["begins"][0].as_f64().unwrap() - was).abs() < 0.05, "{} {was}", r["begins"]);
    assert!(r["comparison"]["similarity"].as_f64().unwrap() > 90.0, "{}", r["comparison"]);

    let far = ok(
        &mut c,
        "motion_compare",
        json!({"a": {"file": "refs/walk.bvh", "to": 1.2}, "b": {"name": "punch"}}),
    )
    .await;
    assert!(far["similarity"].as_f64().unwrap() < 50.0, "{far}");
    let e = c.call("motion_match", json!({"file": "refs/none.bvh"})).await.unwrap();
    assert!(!e.ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flat_video_becomes_a_clip() {
    use voxel_kata::flat;
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    let m = voxel_kata::parse(voxel_kata::moves::source("wave").unwrap()).unwrap().motion(15.0);
    let m = m.cut(0, 20);
    let eye = flat::Eye {
        t: 0.0,
        at: glam::DVec3::new(4.5, 1.3, 0.5),
        yaw: 180.0,
        pitch: -4.0,
        roll: 0.0,
    };
    let names = [
        "left_shoulder",
        "right_shoulder",
        "left_elbow",
        "right_elbow",
        "left_wrist",
        "right_wrist",
        "left_hip",
        "right_hip",
        "left_knee",
        "right_knee",
        "left_ankle",
        "right_ankle",
        "tail_tip",
    ];
    let mut v = flat::filmed(&m, &eye, glam::DVec2::new(1920.0, 1080.0), 45.0, &names);
    v["frames"][3]["tail_tip"] = json!([5, 5]);
    std::fs::create_dir_all(tmp.path().join("game/refs")).unwrap();
    std::fs::write(tmp.path().join("game/refs/wave.json"), v.to_string()).unwrap();
    let r = ok(
        &mut c,
        "motion_from_video",
        json!({"file": "refs/wave.json", "onto_height": 1.75, "save_as": "hello",
            "hints": [{"t": 0.5, "joint": "hand_r", "nearer_than": "head", "by": 0.0}]}),
    )
    .await;
    assert!(r["off_the_picture_cm"].as_f64().unwrap() < 4.0, "{r}");
    assert_eq!(r["unknown_joints"], json!(["tail_tip"]));
    assert_eq!(r["camera"]["given"], json!(false));
    assert_eq!(r["movement"]["clip"]["clip"], json!("hello"));
    assert!(tmp.path().join("game/assets/motions/human/hello.kata").exists());
    let e = c.call("motion_from_video", json!({"file": "refs/none.json"})).await.unwrap();
    assert!(!e.ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_rig_keeps_its_own_movements() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    let walk = json!({"name": "walk", "source": "base walk\nat 0: arms spread=20", "overwrite": true});
    ok(&mut c, "motion_write", walk).await;
    let other = "base walk\nat 0: arms spread=50";
    ok(
        &mut c,
        "motion_write",
        json!({"name": "walk", "rig": "player", "source": other, "overwrite": true}),
    )
    .await;
    for rig in ["human", "player"] {
        assert!(tmp.path().join(format!("game/assets/motions/{rig}/walk.kata")).exists(), "{rig}");
    }
    let text = |v: serde_json::Value| v["source"].as_str().unwrap().to_string();
    assert_eq!(text(ok(&mut c, "motion_source", json!({"name": "player/walk"})).await), other);
    assert_eq!(
        text(ok(&mut c, "motion_source", json!({"name": "walk", "rig": "player"})).await),
        other
    );
    assert_ne!(text(ok(&mut c, "motion_source", json!({"name": "walk"})).await), other);
    // A cut on the run plays once, though a run goes round.
    let cut = "base run\nonce\nin_place\nat 0: arm_r swing=90\nat 0.3: arm_r swing=20\nlength 0.6";
    let r = ok(&mut c, "motion_write", json!({"name": "run-cut", "rig": "player", "source": cut})).await;
    assert_eq!(r["clip"]["looping"], json!(false), "{r}");
    assert!((r["clip"]["seconds"].as_f64().unwrap() - 0.6).abs() < 0.02);
    // The only rig with it is found without naming it.
    assert_eq!(text(ok(&mut c, "motion_source", json!({"name": "run-cut"})).await), cut);
    ok(&mut c, "motion_delete", json!({"name": "walk", "rig": "player"})).await;
    assert!(tmp.path().join("game/assets/motions/human/walk.kata").exists());
    assert!(!tmp.path().join("game/assets/motions/player/walk.kata").exists());
}

/// Two built-in moves on one clock, saved as two clips.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_fighters_meet() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    let t = ok(
        &mut c,
        "motion_together",
        json!({"fighters": [
            {"name": "a", "motion": "heavy_punch"},
            {"name": "b", "source": "base guard_block", "at": [1.6, 0], "face": 180}
        ], "shared": "freeze 0.42 0.1", "save_as": "clash"}),
    )
    .await;
    assert_eq!(t["blows"][0]["who"], json!("a"), "{t}");
    assert!(t["blows"][0]["nearest"].as_str().unwrap().starts_with("b."), "{t}");
    assert_eq!(t["saved"].as_array().unwrap().len(), 2, "{t}");
    let rig = ok(&mut c, "rig_get", json!({"name": "human"})).await;
    assert!(rig["rig"]["clips"]["clash-b"].is_object());
    let a = c
        .call("motion_together", json!({"fighters": [{"name": "a", "motion": "heavy_punch"}]}))
        .await
        .unwrap();
    assert!(!a.ok && a.text.contains("two to six"), "{}", a.text);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_movement_from_plain_words() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;

    let r = ok(
        &mut c,
        "motion_design",
        json!({"words": "digs a hole with a shovel", "to": 4.0, "save_as": "dig"}),
    )
    .await;
    assert!(r["used"].as_str().unwrap().starts_with("cmu/"), "{}", r["used"]);
    assert!(r["found"][0]["words"].as_str().unwrap().contains("digging"), "{}", r["found"]);
    assert!(r["seen"]["real"]["score"].as_f64().is_some(), "{}", r["seen"]);
    let source = r["source"].as_str().unwrap();
    assert!(source.contains("\nbase cmu/") && source.contains(" to=4"), "{source}");
    assert_eq!(r["clip"]["seconds"].as_f64().unwrap().round(), 4.0, "{r}");
    assert!(tmp.path().join("game/assets/motions/human/dig.kata").exists());

    // Another candidate by its id, and the recording itself to look at.
    let other = r["found"][1]["id"].as_str().unwrap().to_string();
    let o = ok(&mut c, "motion_design", json!({"words": "digs", "take": other, "to": 2.0})).await;
    assert_eq!(o["used"], json!(other));
    ok(&mut c, "motion_look", json!({"take": r["used"], "to": 3.0})).await;

    // The recording with other hands on it.
    let up = format!("{source}pose up: arm_r to=up\nat 0 up\n");
    let w = ok(&mut c, "motion_write", json!({"name": "dig-up", "source": up})).await;
    assert!((w["clip"]["seconds"].as_f64().unwrap() - 4.0).abs() < 0.1, "{w}");

    // A loop is written out.
    let l = ok(
        &mut c,
        "motion_design",
        json!({"words": "sneaks", "loop_seconds": [0.8, 2.5], "save_as": "sneak"}),
    )
    .await;
    assert_eq!(l["clip"]["looping"], json!(true), "{l}");

    let r = ok(&mut c, "motion_design", json!({"words": "shears a sheep"})).await;
    assert_eq!(r["used"], json!("move/shear_sheep"));
    // Better nothing than something else that is made.
    let e = c.call("motion_design", json!({"words": "makes cheese"})).await.unwrap();
    assert!(!e.ok && e.text.contains("motion_write"), "{}", e.text);
}
