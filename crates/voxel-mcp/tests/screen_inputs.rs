//! Dev team issue #148: screens have fields players type into; scripts
//! hear "ui_input" and bots type with play_step's `type_in`.

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{BotInput, PlaySession, StepSpec};

#[test]
fn bots_type_into_a_screen_field() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let layout: voxel_ui::Layout = serde_json::from_value(json!({
        "elements": [
            {"id": "name", "kind": "input", "size": [400, 60], "text": "{start}", "hint": "Your name", "max": 5},
            {"id": "ok", "kind": "button", "size": [200, 60], "offset": [0, 100], "text": "OK"}
        ]
    }))
    .unwrap();
    assert!(layout.problems().is_empty(), "{:?}", layout.problems());
    s.ui_save("naming", &layout).unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(
        root.join("scripts/main.luau"),
        r#"
game.on("join", function(p)
    game.ui(p, "naming")
    game.ui_set(p, "start", "Ana")
end)
game.on("ui_input", function(p, id, text, screen)
    game.log("typed " .. id .. " = " .. text .. " on " .. screen)
end)
"#,
    )
    .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    let cancel = Default::default();
    play.step(
        &StepSpec {
            ticks: 5,
            inputs: vec![],
            until: None,
            clock: None,
        },
        &cancel,
    )
    .unwrap();
    let st = play.bot_states();
    let inputs = &st[0].inputs;
    assert_eq!(inputs.len(), 1, "{inputs:?}");
    assert_eq!((inputs[0].id.as_str(), inputs[0].text.as_str()), ("name", "Ana"));

    let mut typing: BotInput = serde_json::from_value(json!({"bot": "ana", "type_in": {"name": "Ricardo\nX"}})).unwrap();
    let r = play
        .step(
            &StepSpec {
                ticks: 3,
                inputs: vec![typing.clone()],
                until: None,
                clock: None,
            },
            &cancel,
        )
        .unwrap();
    let typed: Vec<&String> = r.log.iter().filter(|l| l.contains("typed")).collect();
    // Once, cut to the field's 5 letters, no line break.
    assert_eq!(typed.len(), 1, "{:?}", r.log);
    assert!(typed[0].ends_with("typed name = Ricar on naming"), "{typed:?}");
    assert!(
        r.events.iter().any(|e| matches!(e.event, voxel_sim::SimEvent::UiInput { .. })),
        "{:?}",
        r.events
    );

    typing.type_in = [("nope".to_string(), "x".to_string())].into();
    let e = play
        .step(
            &StepSpec {
                ticks: 1,
                inputs: vec![typing],
                until: None,
                clock: None,
            },
            &cancel,
        )
        .unwrap_err();
    assert!(
        e.message.contains("no input 'nope'") && e.message.contains("'name'"),
        "{}",
        e.message
    );
}
