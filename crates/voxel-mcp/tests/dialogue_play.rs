//! A bot talks its way through a dialogue in a play session, the way an
//! agent tests one.

use serde_json::json;
use voxel_api::session::dialogue;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{BotInput, Expect, PlaySession, StepSpec};

#[test]
fn a_bot_answers_a_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    s.dialogue_save("guide", &dialogue::example()).unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(
        root.join("scripts/main.luau"),
        "game.on('join', function(p) game.give(p, 'coin', 2) game.talk(p, 'guide') end)\n",
    )
    .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    let cancel = Default::default();
    let step = |choose: Option<u32>| StepSpec {
        ticks: 6,
        inputs: vec![BotInput {
            bot: "ana".into(),
            choose,
            ..Default::default()
        }],
        until: None,
        clock: None,
    };
    let r = play.step(&step(None), &cancel).unwrap();
    assert!(r.log.iter().all(|l| !l.starts_with("ERROR")), "{:?}", r.log);
    let d = r.bots[0].dialogue.clone().expect("the bot is in the conversation");
    assert_eq!(d.text, "Hello, ana! Do you need directions?");
    assert_eq!(d.choices, ["Yes, please.", "No, thanks."]);
    assert_eq!(r.bots[0].items["coin"], 2);

    let e = play.step(&step(Some(3)), &cancel).unwrap_err();
    assert_eq!(e.field.as_deref(), Some("inputs[0].choose"));
    assert!(e.message.contains("answers 1 to 2"), "{}", e.message);

    let r = play.step(&step(Some(1)), &cancel).unwrap();
    assert_eq!(r.bots[0].dialogue.as_ref().unwrap().node, "directions");
    let r = play.step(&step(Some(1)), &cancel).unwrap();
    assert!(r.bots[0].dialogue.is_none(), "the conversation closed");
    let e = play.step(&step(Some(1)), &cancel).unwrap_err();
    assert!(e.message.contains("not in a conversation"), "{}", e.message);

    let event = |event: &str| Expect::Event {
        event: event.into(),
        trigger: Some("guide".into()),
        bot: Some("ana".into()),
        by_tick: None,
    };
    let checks = play.check(&[event("dialogue_choice"), event("dialogue_end")]).unwrap();
    assert!(checks.iter().all(|c| c.passed), "{checks:?}");
}
