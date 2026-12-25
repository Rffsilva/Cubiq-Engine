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

/// A hit.
const BOOM: &str = r##"flare boom "a heavy blow lands"
color main #ffb020
at 0 star size=2.2>3:out life=0.14
at 0 ring size=0.4>4.5:out life=0.35 width=0.5>0.08 face=dir
at 0 spark count=24 speed=6..16 size=0.06 life=0.2..0.4
at 0 light size=8 amount=3>0 life=0.25
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn effects_come_from_words() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let words = "a small blue campfire with thick black smoke";
    let d = ok(&mut c, "flare_design", json!({"words": words, "save": "ghost_fire"})).await;
    assert!(
        d["source"].as_str().unwrap().contains("use campfire") && d["saved"] == "ghost_fire",
        "{d}"
    );
    let s = ok(&mut c, "flare_source", json!({"name": "ghost_fire"})).await;
    assert_eq!(s["source"], d["source"]);
    // The project's own effects are known by their name.
    let own = ok(&mut c, "flare_design", json!({"words": "a huge ghost fire"})).await;
    assert!(own["source"].as_str().unwrap().contains("use ghost_fire"), "{own}");
    for args in [json!({"words": "qwerty"}), json!({"words": "fire", "look": "nice"})] {
        let a = c.call("flare_design", args).await.unwrap();
        assert!(!a.ok, "{}", a.text);
    }
}

/// Who hits with it.
const FIGHTER: &str = r##"set fighter "yellow and heavy"
color main #ffb020
on hit: boom
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn effects_are_written_read_and_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let l = ok(&mut c, "flare_language", json!({})).await;
    assert_eq!(l["reference"], voxel_flare::LANGUAGE);
    let w = ok(&mut c, "flare_write", json!({"name": "boom", "source": BOOM})).await;
    assert!(w["report"]["story"].to_string().contains("star"), "{w}");
    assert_eq!(w["report"]["problems"], json!([]), "{w}");
    // One effect inside another, also in a text that is only tried.
    let twice = "flare twice\nat 0 use boom\nat 0.2 use boom scale=2\n";
    ok(&mut c, "flare_write", json!({"name": "twice", "source": twice})).await;
    let bad = c
        .call("flare_write", json!({"name": "bad", "source": "flare bad\nat 0 use bom\n"}))
        .await
        .unwrap();
    assert!(!bad.ok && bad.text.contains("bom"), "{}", bad.text);
    ok(&mut c, "flare_delete", json!({"name": "twice"})).await;
    ok(&mut c, "flare_write", json!({"name": "fighter", "source": FIGHTER, "set": true})).await;
    let list = ok(&mut c, "flare_list", json!({})).await;
    assert_eq!(list["effects"][0]["name"], "boom");
    assert!(list["sets"].to_string().contains("fighter"), "{list}");
    let again = c.call("flare_write", json!({"name": "boom", "source": BOOM})).await.unwrap();
    assert!(!again.ok && again.text.contains("overwrite"), "{}", again.text);
    let s = ok(&mut c, "flare_source", json!({"name": "boom"})).await;
    assert_eq!(s["source"].as_str().unwrap().trim(), BOOM.trim());

    // Without a GPU everything but the picture is checked.
    for (args, says) in [
        (json!({"name": "boom", "part": "tail"}), "no part 'tail'"),
        (json!({"name": "boom", "clip": "nope"}), "no clip 'nope'"),
        (json!({"name": "boom", "colors": {"main": "blue"}}), "#rrggbb"),
        (json!({"name": "boom", "from": "under"}), "above"),
        (json!({"name": "none"}), "none"),
        (json!({}), "name"),
        (json!({"name": "boom", "event": "hit"}), "set: true"),
        (json!({"name": "fighter", "set": true, "event": "kick"}), "its events: hit"),
        (json!({"name": "boom", "part": "hand_r"}), "renderer"),
    ] {
        let a = c.call("flare_look", args.clone()).await.unwrap();
        assert!(!a.ok && a.text.contains(says), "{args}: {}", a.text);
    }
    let used = c.call("flare_delete", json!({"name": "boom"})).await.unwrap();
    assert!(!used.ok && used.text.contains("fighter"), "{}", used.text);
    ok(&mut c, "flare_delete", json!({"name": "fighter", "set": true})).await;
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
    ok(&mut c, "flare_write", json!({"name": "boom", "source": BOOM})).await;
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
