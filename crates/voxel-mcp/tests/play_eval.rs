//! Looking into a running game's scripts: play_eval sees a script's local
//! variables, changes them and calls its functions.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

const MAIN: &str = r##"
local wave = 1
local gold = 120
local towers = {{kind = "ice", level = 2}}
local LIMIT = 3
local shop = require("shop")
local function start_wave(n)
    wave = n
    game.log("wave", wave, "of", LIMIT)
end
seen = 0
game.on("tick", function()
    seen = seen + 1
    if gold > 1000 and shop.open then start_wave(LIMIT) gold = 0 end
    if #towers > 9 then start_wave(0) end
end)
"##;

const SHOP: &str = r##"
local prices = {sword = 40}
local S = {open = true}
function S.price(what) return prices[what] end
return S
"##;

const GUARD: &str = r##"
local G = {}
function G:init() self.anger = 7 end
function G:tick(dt) self.t = (self.t or 0) + dt end
return G
"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sees_and_changes_a_running_script() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    ok(
        &mut c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    for (n, s) in [("main", MAIN), ("shop", SHOP), ("guard", GUARD)] {
        ok(&mut c, "script_write", json!({"name": n, "source": s})).await;
    }
    let g = ok(
        &mut c,
        "entity_place",
        json!({"kind": "crate", "pos": [4, 0, 0], "script": "guard"}),
    )
    .await;
    let id = g["id"].as_u64().unwrap_or_else(|| panic!("{g}"));
    // Before a game runs it says what to do.
    let e = c.call("play_eval", json!({"code": "wave"})).await.unwrap();
    assert!(!e.ok && e.text.contains("play_start"), "{}", e.text);
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10})).await;

    let all = ok(&mut c, "play_eval", json!({})).await;
    assert_eq!(all["script"], "main", "{all}");
    assert_eq!(all["variables"]["wave"], "1", "{all}");
    assert_eq!(all["variables"]["towers"], "{{kind = \"ice\", level = 2}}", "{all}");
    let r = ok(&mut c, "play_eval", json!({"code": "wave, #towers, seen > 5, #game.players()"})).await;
    assert_eq!(r["values"], json!(["1", "1", "true", "1"]), "{r}");
    // Its own functions run in the game, and what they change stays.
    let r = ok(&mut c, "play_eval", json!({"code": "start_wave(2)"})).await;
    assert!(r["log"].to_string().contains("of"), "{r}");
    let r = ok(&mut c, "play_eval", json!({"code": "wave"})).await;
    assert_eq!(r["values"], json!(["2"]));
    // A local that is set is set for the script's own functions too.
    ok(&mut c, "play_eval", json!({"code": "gold = 5000"})).await;
    ok(&mut c, "play_step", json!({"ticks": 3})).await;
    let r = ok(&mut c, "play_eval", json!({"code": "wave, gold"})).await;
    assert_eq!(r["values"], json!(["3", "0"]));
    // Another script, and an entity's own.
    let r = ok(&mut c, "play_eval", json!({"script": "shop", "code": "prices.sword"})).await;
    assert_eq!(r["values"], json!(["40"]));
    let r = ok(&mut c, "play_eval", json!({"entity": id, "code": "self.anger"})).await;
    assert_eq!(r["values"], json!(["7"]));
    // Mistakes come back, and the game goes on.
    for (code, say) in [("nothing.here", "nil"), ("wave +", "your code"), ("while true do end", "longer")] {
        let e = c.call("play_eval", json!({"code": code})).await.unwrap();
        assert!(!e.ok && e.text.contains(say), "{code}: {}", e.text);
    }
    let e = c.call("play_eval", json!({"script": "nope"})).await.unwrap();
    assert!(!e.ok && e.text.contains("main"), "{}", e.text);
    let r = ok(&mut c, "play_step", json!({"ticks": 5})).await;
    assert!(!r.to_string().contains("ERROR"), "{r}");
}

/// Tables put in place of a script's own while the game makes garbage: the
/// game goes on with them (they were once freed under it).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_tables_stay_alive() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    ok(
        &mut c,
        "world_create",
        json!({"name": "main", "generator": "flat", "params": {"height": 0}, "make_default": true}),
    )
    .await;
    ok(&mut c, "entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]})).await;
    let src = r##"
local foes = {}
local keep = {}
local big = {}
for i = 1, 40000 do big[i] = {i, {i}} end
local AUTO = false
for k = 1, 60 do
    game.on("tick", function() if k < 0 then foes = {} end end)
end
local function count() local n = 0 for _, f in foes do n += f.hp end return n end
game.on("tick", function()
    for i = 1, 300 do keep[i] = {i, tostring(i), {}} end
    if #big == 0 then foes = {} end
    if AUTO then foes = {} end
    if count() < 0 then foes = {} end
end)
"##;
    ok(&mut c, "script_write", json!({"name": "main", "source": src})).await;
    ok(&mut c, "play_start", json!({"bots": ["ana"]})).await;
    for n in 1..150 {
        ok(
            &mut c,
            "play_eval",
            json!({"code": format!("foes = {{{{hp = {n}, more = {{'a', 'b'}}}}}}")}),
        )
        .await;
        let s = ok(&mut c, "play_step", json!({"ticks": 1 + n % 4})).await;
        assert!(!s.to_string().contains("ERROR"), "{s}");
        let r = ok(&mut c, "play_eval", json!({"code": "count(), foes[1].more[2]"})).await;
        assert_eq!(r["values"], json!([n.to_string(), "\"b\""]));
    }
    // A name the code makes up is kept for the next call.
    ok(&mut c, "play_eval", json!({"code": "plan = {step = 3}"})).await;
    let r = ok(&mut c, "play_eval", json!({"code": "plan.step"})).await;
    assert_eq!(r["values"], json!(["3"]));
    // A local that never changes is built into the script: said, not lost.
    for code in ["AUTO = true", "AUTO"] {
        let e = c.call("play_eval", json!({"code": code})).await.unwrap();
        assert!(!e.ok && e.text.contains("AUTO"), "{code}: {}", e.text);
    }
}
