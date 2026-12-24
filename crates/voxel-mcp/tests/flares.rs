//! Effects written in Flare over MCP: written, listed, looked at, and seen
//! in a game that is played.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

async fn start(root: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    c
}

fn effect() -> &'static str {
    voxel_flare::BUILTIN.first().map_or("flare boom", |b| b.1)
}

fn set() -> &'static str {
    voxel_flare::SETS.first().map_or("set fighter", |b| b.1)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn effects_are_written_read_and_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let l = ok(&mut c, "flare_language", json!({})).await;
    assert_eq!(l["reference"], voxel_flare::LANGUAGE);
    let w = ok(&mut c, "flare_write", json!({"name": "boom", "source": effect()})).await;
    assert!(w["report"].is_object(), "{w}");
    ok(&mut c, "flare_write", json!({"name": "fighter", "source": set(), "set": true})).await;
    let list = ok(&mut c, "flare_list", json!({})).await;
    assert_eq!(list["effects"][0]["name"], "boom");
    assert!(list["sets"].to_string().contains("fighter"), "{list}");
    let again = c.call("flare_write", json!({"name": "boom", "source": effect()})).await.unwrap();
    assert!(!again.ok && again.text.contains("overwrite"), "{}", again.text);
    let s = ok(&mut c, "flare_source", json!({"name": "boom"})).await;
    assert_eq!(s["source"].as_str().unwrap().trim(), effect().trim());

    // Without a GPU everything but the picture is checked.
    for (args, says) in [
        (json!({"name": "boom", "part": "tail"}), "no part 'tail'"),
        (json!({"name": "boom", "clip": "nope"}), "no clip 'nope'"),
        (json!({"name": "boom", "colors": {"main": "blue"}}), "#rrggbb"),
        (json!({"name": "boom", "from": "under"}), "above"),
        (json!({"name": "none"}), "none"),
        (json!({}), "name"),
        (json!({"name": "boom", "part": "hand_r"}), "render"),
    ] {
        let a = c.call("flare_look", args.clone()).await.unwrap();
        assert!(!a.ok && a.text.contains(says), "{args}: {}", a.text);
    }
    ok(&mut c, "flare_delete", json!({"name": "boom"})).await;
    assert!(!c.call("flare_source", json!({"name": "boom"})).await.unwrap().ok);
}

const GAME: &str = r##"
game.on("join", function(p)
    foe = foe or game.spawn{kind = "npc", name = "goblin", pos = {x = 3, y = 0, z = 0}, rig = "player"}
end)
game.on("chat", function(p, text)
    if text == "go" then
        aura = game.flare("boom", p, {part = "hand_r", target = foe})
        game.flare("boom", {x = 1, y = 2, z = 3}, {player = p})
    end
end)
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_played_game_says_which_effects_were_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    ok(&mut c, "flare_write", json!({"name": "boom", "source": effect()})).await;
    ok(
        &mut c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    ok(&mut c, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana", "bo"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10})).await;
    ok(&mut c, "play_observe", json!({"bot": "ana"})).await;
    let s = ok(&mut c, "play_step", json!({"ticks": 5, "inputs": [{"bot": "ana", "chat": "go"}]})).await;
    let seen = s["flares"].as_array().unwrap();
    assert_eq!(seen.len(), 2, "{s}");
    assert_eq!(
        (&seen[0]["change"], &seen[0]["what"]),
        (&json!("started"), &json!("boom on ana (hand_r) to goblin"))
    );
    assert_eq!(seen[0]["seen_by"], json!(["ana", "bo"]));
    assert_eq!(seen[1]["what"], "boom at [1.0, 2.0, 3.0]");
    assert_eq!(seen[1]["seen_by"], json!(["ana"]), "hers alone");
    let o = c.call("play_observe", json!({"bot": "ana"})).await.unwrap();
    assert!(o.ok && o.text.contains("saw boom on ana"), "{}", o.text);
    let e = |effect: &str, bot: &str| json!({"expect": [{"expect": "effect", "effect": effect, "bot": bot}]});
    assert_eq!(ok(&mut c, "play_expect", e("boom", "bo")).await["passed"], true);
    let no = ok(&mut c, "play_expect", e("beam", "bo")).await;
    assert!(no["passed"] == false && no.to_string().contains("boom"), "{no}");
}
