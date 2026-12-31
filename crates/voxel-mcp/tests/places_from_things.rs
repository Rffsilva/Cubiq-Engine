//! Dev team issue #308: a play test's `teleport` and `aim_at` measured
//! from the ground or from a thing still work after the land is raised.

use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_mcp::play::{PlaySession, StepSpec};

const SCRIPT: &str = r#"
game.on("action", function(p, which, aim, eye)
    if which ~= "interact" then return end
    local s = game.entity(game.find("sign")).pos
    local v = {x = s.x - eye.x, y = s.y + 1 - eye.y, z = s.z - eye.z}
    local d = math.sqrt(v.x * v.x + v.y * v.y + v.z * v.z)
    local dot = (aim.x * v.x + aim.y * v.y + aim.z * v.z) / d
    if d < 4 and dot > 0.97 then
        game.log("READ the sign")
    else
        game.log(string.format("MISSED the sign: %.1f m away, aim off by %.0f degrees", d, math.deg(math.acos(math.min(1, dot)))))
    end
end)
"#;

fn run(height: f64, input: Value) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": height}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, height, 0]})).unwrap())
        .unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "sign", "name": "sign", "pos": [20, height, 12]})).unwrap())
        .unwrap();
    let root = dir.path().join("g");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/main.luau"), SCRIPT).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut play = PlaySession::start(&dir.path().join("play"), &world, files, &["ana".to_string()], Some(&root)).unwrap();
    let mut out = String::new();
    let steps = [
        json!({"ticks": 5, "inputs": [{"bot": "ana", "cheat": {"teleport": input["teleport"]}}]}),
        json!({"ticks": 20}),
        json!({"ticks": 5, "inputs": [{"bot": "ana", "act": "interact", "aim_at": input["aim_at"]}]}),
    ];
    for st in steps {
        let spec: StepSpec = match serde_json::from_value(st) {
            Ok(s) => s,
            Err(e) => return format!("the test does not load: {e}"),
        };
        if let Err(e) = play.step(&spec, &Default::default()) {
            return format!("error: {}", e.message);
        }
    }
    let st = play.state();
    let me = serde_json::to_value(&st).unwrap();
    let feet = &me["bots"][0]["pos"];
    out.push_str(&format!("bot feet {feet}; "));
    for l in play.log_tail(30) {
        if l.contains("the sign") {
            out.push_str(&l);
        }
    }
    out
}

#[test]
fn places_from_a_thing_or_the_ground_hold_when_the_land_moves() {
    let fixed = json!({"teleport": [18, 0, 12], "aim_at": [20, 1, 12]});
    let measured = json!({"teleport": {"entity": "sign", "offset": [-2, 0, 0]}, "aim_at": {"entity": "sign", "offset": [0, 1, 0]}});
    let ground = json!({"teleport": {"x": 18, "z": 12, "above_ground": 0}, "aim_at": {"x": 20, "z": 12, "above_ground": 1}});
    for (name, input) in [
        ("fixed numbers", &fixed),
        ("from the sign", &measured),
        ("from the ground", &ground),
    ] {
        for h in [0.0, 10.0] {
            let r = run(h, input.clone());
            let should = name != "fixed numbers" || h == 0.0;
            assert_eq!(r.contains("READ the sign"), should, "{name}, land at {h} m: {r}");
        }
    }
}
