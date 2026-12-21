//! Dev team issues #43, #51 and #53: what players carry is seen by
//! everyone, a hidden boss can let attacks pass, and a failed check says
//! when the game was busy.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const GAME: &str = r##"
game.on("chat", function(p, text)
    if text == "arm" then
        game.attach(p, "arm_r", "sword", {offset = {0, -0.3, 0}, turn = {0, -90, 0}, scale = 1.5})
        game.attach(p, "head", "sword")
        game.attach(p, "head", "helmet")
        local t = game.attached(p)
        game.log("carries", t.arm_r, t.head)
    end
    if text == "bad" then
        local ok, err = pcall(game.attach, p, "tail", "sword")
        game.log("bad", tostring(err))
    end
    if text == "drop" then game.log("dropped", tostring(game.detach(p, "head"))) end
    if text == "burrow" then game.hide(p, nil, {untouchable = true}) end
    if text == "peek" then game.hide(p) end
    if text == "out" then game.show(p) end
    if text == "strike" then
        local e = game.entity(p)
        local n = 0
        for _, h in ipairs(game.hit_sphere(e.pos, 30, {p})) do n = n + 1 end
        game.log("struck", n)
    end
    if text == "build" then
        game.job("Digging lairs", 2000, function(i)
            local t = game.clock()
            while game.clock() - t < 1 do end
        end)
    end
end)
"##;

fn entity(state: &Value, bot: &str) -> Value {
    state["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["bot"] == bot)
        .cloned()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn carried_models_hidden_bosses_and_busy_checks() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    for (name, h) in [("sword", 1.0), ("helmet", 0.3)] {
        ok(
            &mut c,
            "prefab_from_shapes",
            json!({"name": name, "parts": [{"shape": {"kind": "box", "min": [0, 0, 0], "max": [0.25, h, 0.25]}, "material": "rock"}]}),
        )
        .await;
    }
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
    let say = |text: &str| json!({"ticks": 3, "inputs": [{"bot": "ana", "chat": text}]});

    // A sword in the hand and a helmet (replacing a sword) on the head.
    let s = ok(&mut c, "play_step", say("arm")).await;
    assert!(s.to_string().contains("carries sword helmet"), "{s}");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(entity(&st, "ana")["attached"], json!({"arm_r": "sword", "head": "helmet"}));
    let o = ok(&mut c, "play_observe", json!({"bot": "bo", "format": "json"})).await;
    assert!(o.to_string().contains("carries sword on arm_r, helmet on head"), "{o}");
    // A part the rig does not have is named in the error with the ones it has.
    let s = ok(&mut c, "play_step", say("bad")).await;
    assert!(
        s.to_string().contains("has no part 'tail'") && s.to_string().contains("arm_r"),
        "{s}"
    );
    let s = ok(&mut c, "play_step", say("drop")).await;
    assert!(s.to_string().contains("dropped true"), "{s}");
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(entity(&st, "ana")["attached"], json!({"arm_r": "sword"}));

    // Bo's attacks reach Ana; hidden as untouchable they pass through her,
    // hidden plainly they still hit.
    let strike = json!({"ticks": 3, "inputs": [{"bot": "bo", "chat": "strike"}]});
    let s = ok(&mut c, "play_step", strike.clone()).await;
    assert!(s.to_string().contains("struck 1"), "{s}");
    ok(&mut c, "play_step", say("burrow")).await;
    let st = ok(&mut c, "play_state", json!({})).await;
    assert_eq!(entity(&st, "ana")["untouchable"], true);
    let s = ok(&mut c, "play_step", strike.clone()).await;
    assert!(s.to_string().contains("struck 0"), "{s}");
    ok(&mut c, "play_step", say("out")).await;
    ok(&mut c, "play_step", say("peek")).await;
    let s = ok(&mut c, "play_step", strike.clone()).await;
    assert!(s.to_string().contains("struck 1"), "{s}");
    ok(&mut c, "play_step", say("out")).await;

    // While a long job runs, a failed check says the game is busy.
    ok(&mut c, "play_step", say("build")).await;
    let r = ok(
        &mut c,
        "play_expect",
        json!({"expect": [{"expect": "message", "contains": "never sent"}]}),
    )
    .await;
    assert_eq!(r["passed"], false);
    assert!(r.to_string().contains("the game is busy: Digging lairs"), "{r}");
}
