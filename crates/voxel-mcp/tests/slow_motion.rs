//! Issue #184, item 7: slow everything except one. At 0.25 a falling ball
//! takes four times as long, and the cat still runs at its normal speed.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

// A ball dropped from 10 m logs the tick it lands on.
const GAME: &str = r#"
local cat
local dropped = 0
game.on("join", function(p) cat = p end)
game.on("chat", function(p, t)
    if t == "focus" then
        game.time_scale(0.25, {except = {cat}})
        game.log("scale", game.time_scale(), game.time_scale_of(cat))
    elseif t == "normal" then
        game.time_scale(1)
    end
    dropped = game.tick()
    game.shoot{from = {x = 20, y = 10, z = 20}, dir = {x = 0, y = -1, z = 0}, speed = 0.5, gravity = 9.8, life = 30}
end)
game.on("projectile_hit", function(h)
    game.log("landed", game.tick() - dropped)
end)
"#;

fn landed(log: &Value) -> Option<f64> {
    let s = log.to_string();
    let at = s.find("landed ")? + 7;
    s[at..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn focus_mode_slows_the_ball_not_the_cat() {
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
    ok(&mut c, "script_write", json!({"name": "game", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["cat"]})).await;
    ok(&mut c, "play_step", json!({"ticks": 10})).await;

    let drop = async |c: &mut InProcess, word: &str| -> (f64, f64, String) {
        let at = async |c: &mut InProcess| {
            let st = ok(c, "play_state", json!({})).await;
            let p = &st["bots"][0]["pos"];
            (p[0].as_f64().unwrap(), p[2].as_f64().unwrap())
        };
        let a = at(c).await;
        let step = |chat: Option<&str>| {
            let mut i = json!({"bot": "cat", "move": [1, 0], "run": true});
            if let Some(t) = chat {
                i["chat"] = json!(t);
            }
            json!({"ticks": 1, "inputs": [i]})
        };
        let first = ok(c, "play_step", step(Some(word))).await;
        let mut log = format!("{first}");
        for _ in 0..400 {
            if landed(&Value::String(log.clone())).is_some() {
                break;
            }
            log.push_str(&ok(c, "play_step", step(None)).await["log"].to_string());
        }
        let b = at(c).await;
        let ran = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let n = landed(&Value::String(log.clone())).unwrap_or_else(|| panic!("the ball never landed: {log}"));
        (n, ran, log)
    };
    let (normal, ran_normal, _) = drop(&mut c, "normal").await;
    let (slow, ran_slow, log) = drop(&mut c, "focus").await;
    assert!(log.contains("scale 0.25 1"), "{log}");
    let k = slow / normal;
    assert!((3.5..4.5).contains(&k), "the ball took {normal} ticks, then {slow} in focus mode");
    // The cat ran on at full speed all the while: about four times as far.
    let per_tick = |ran: f64, ticks: f64| ran / ticks;
    let (a, b) = (per_tick(ran_normal, normal), per_tick(ran_slow, slow));
    assert!((b / a - 1.0).abs() < 0.15, "the cat ran {a} m a tick, then {b} in focus mode");
    // play_state tells an AI what is slowed.
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(st["slow_motion"].to_string().contains("main: x0.25"), "{st}");
}
