//! Getting started over MCP: project_overview, tool_help, recipes and
//! prompts, and the quality bar every tool's description must meet.

use rmcp::model::{CallToolRequestParams, CallToolResult, GetPromptRequestParams};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use voxel_mcp::{ServerOptions, VoxelServer};

async fn connect(root: &std::path::Path) -> RunningService<RoleClient, ()> {
    let (server, thread) = VoxelServer::new(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    });
    let (a, b) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        let s = server.serve(a).await.unwrap();
        let _ = s.waiting().await;
        drop(thread);
    });
    ().serve(b).await.unwrap()
}

async fn call(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> CallToolResult {
    let mut p = CallToolRequestParams::new(name);
    if let Value::Object(m) = args {
        p = p.with_arguments(m);
    }
    c.call_tool(p).await.unwrap()
}

async fn ok(c: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> Value {
    let r = call(c, name, args).await;
    assert_ne!(r.is_error, Some(true), "{name} failed: {r:?}");
    r.structured_content.unwrap_or(Value::Null)
}

/// Group ids tool_help knows, read from its index.
async fn group_ids(c: &RunningService<RoleClient, ()>) -> Vec<(String, Vec<String>)> {
    let idx = ok(c, "tool_help", json!({})).await;
    idx["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["id"].as_str().unwrap().to_string(),
                g["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| t.as_str().unwrap().to_string())
                    .collect(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_tool_is_described_and_grouped() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let tools = c.list_all_tools().await.unwrap();
    let groups = group_ids(&c).await;
    let mut bad = Vec::new();
    for t in &tools {
        let desc = t.description.as_deref().unwrap_or("");
        if desc.len() < 40 {
            bad.push(format!("{}: description is {} chars (needs 40+)", t.name, desc.len()));
        }
        match groups.iter().find(|(_, names)| names.iter().any(|n| n == t.name.as_ref())) {
            None => bad.push(format!("{}: missing from the tool_help index", t.name)),
            Some((g, _)) if g == "other" => bad.push(format!("{}: in no tool_help group (add it to GROUPS in onboard_tools.rs)", t.name)),
            _ => {}
        }
    }
    assert!(bad.is_empty(), "tools below the bar:\n{}", bad.join("\n"));
    // The index lists each tool once.
    let listed: usize = groups.iter().map(|(_, n)| n.len()).sum();
    assert_eq!(listed, tools.len());
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_help_index_task_and_detail() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;

    let idx = ok(&c, "tool_help", json!({})).await;
    assert_eq!(idx["mode"], "index");
    assert!(idx["total_tools"].as_u64().unwrap() > 100);
    let text = serde_json::to_string(&idx).unwrap();
    assert!(text.len() < 8000, "index is {} bytes", text.len());

    let t = ok(&c, "tool_help", json!({"task": "pin a comment"})).await;
    assert_eq!(t["mode"], "task");
    let names: Vec<&str> = t["tools"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"pin_add"), "{names:?}");
    assert!(
        t["guide"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["title"].as_str().unwrap().starts_with("Pins")),
        "{t}"
    );

    let t = ok(&c, "tool_help", json!({"task": "film a bot walking through the level"})).await;
    let names: Vec<&str> = t["tools"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"play_record"), "{names:?}");

    let t = ok(&c, "tool_help", json!({"task": "make a door that opens"})).await;
    let names: Vec<&str> = t["tools"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert!(
        names.iter().any(|n| n.starts_with("entity_") || n.starts_with("script_")),
        "{names:?}"
    );

    let g = ok(&c, "tool_help", json!({"group": "pins"})).await;
    let tools = g["tools"].as_array().unwrap();
    assert!(tools.iter().all(|x| x["name"].as_str().unwrap().starts_with("pin_")));
    assert_eq!(tools.len(), 9, "{g}");

    let detail = ok(&c, "tool_help", json!({"tool": "pin_add"})).await;
    let tool = &detail["tool"];
    assert_eq!(tool["group"], "pins");
    assert!(
        tool["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["name"] == "text" && i["required"] == true)
    );
    assert_eq!(tool["example"]["text"], "I made the door 1 m wide. Wide enough?");
    assert!(tool["related"].as_array().unwrap().iter().any(|r| r == "pin_list"));

    // No example in the description: one is made from the required inputs.
    let detail = ok(&c, "tool_help", json!({"tool": "world_open"})).await;
    assert_eq!(detail["tool"]["example"]["name"], "<name>");

    let r = call(&c, "tool_help", json!({"tool": "pin_ad"})).await;
    assert_eq!(r.is_error, Some(true));
    let e = r.structured_content.unwrap();
    assert_eq!(e["code"], "not_found");
    assert!(e["hint"].as_str().unwrap().contains("pin_add"), "{e}");
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn project_overview_sums_up_a_project() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;

    // Nothing open yet.
    let o = ok(&c, "project_overview", json!({})).await;
    assert!(o["project"].is_null());
    assert!(o["next"][0].as_str().unwrap().starts_with("project_create"));

    ok(&c, "project_create", json!({"path": "g", "description": "overview test"})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "a", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(
        &c,
        "edit",
        json!({"label": "cube", "ops": [{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [2, 2, 2]}, "material": "rock"}]}),
    )
    .await;
    ok(&c, "history_checkpoint", json!({"name": "first"})).await;
    ok(&c, "entity_place", json!({"kind": "spawn", "pos": [0, 2, 0]})).await;
    ok(
        &c,
        "entity_place",
        json!({"kind": "prop", "name": "box", "pos": [4, 0, 0], "script": "ghost"}),
    )
    .await;
    ok(
        &c,
        "test_save",
        json!({"name": "cube", "world": "a", "checks": [{"check": "voxel", "at": [1, 1, 1], "expect": "rock"}]}),
    )
    .await;
    ok(
        &c,
        "script_write",
        json!({"name": "bad", "source": "game.on(\"join\", function(\n"}),
    )
    .await;
    ok(&c, "pin_add", json!({"text": "make the cube bigger", "pos": [1, 2, 1]})).await;
    ok(
        &c,
        "world_create",
        json!({"name": "b", "generator": "flat", "params": {"height": 0}}),
    )
    .await;
    ok(&c, "material_define", json!({"name": "lava", "color": "#ff5a1f"})).await;

    let o = ok(&c, "project_overview", json!({})).await;
    let text = serde_json::to_string(&o).unwrap();
    assert!(text.len() < 6144, "overview is {} bytes: {text}", text.len());
    let p = &o["project"];
    assert_eq!(p["name"], "g");
    assert_eq!(p["open_world"], "b");
    let a = p["worlds"].as_array().unwrap().iter().find(|w| w["name"] == "a").unwrap();
    assert_eq!(a["ops"], 1);
    assert_eq!(a["entities"], 2);
    assert_eq!(a["checkpoints"], json!(["first"]));
    assert_eq!(a["size_m"], json!([2.0, 2.0, 2.0]));
    assert!(a["last_change"].as_str().unwrap().contains("checkpoint"), "{a}");
    assert_eq!(p["assets"]["scripts"], 1);
    assert_eq!(p["assets"]["materials"], 1);
    assert_eq!(p["tests"][0]["name"], "cube");
    assert_eq!(p["pins"]["open"], 1);
    assert_eq!(p["pins"]["newest"][0]["text"], "make the cube bigger");
    assert_eq!(p["pins"]["newest"][0]["world"], "a");
    assert_eq!(o["scripts"]["scripts"], 1);
    assert!(o["scripts"]["errors"].as_u64().unwrap() >= 1, "{o}");
    let warnings = serde_json::to_string(&o["warnings"]).unwrap();
    assert!(warnings.contains("script 'ghost'"), "{warnings}");
    assert!(warnings.contains("script 'bad'"), "{warnings}");
    assert!(
        o["next"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().starts_with("pin_list"))
    );

    // Deterministic: the same project gives the same answer.
    let again = ok(&c, "project_overview", json!({})).await;
    assert_eq!(o, again);
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn recipes_and_prompts() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let info = c.peer_info().unwrap();
    assert!(info.capabilities.prompts.is_some());
    assert!(info.instructions.as_deref().unwrap().contains("project_overview"));

    let prompts = c.list_all_prompts().await.unwrap();
    let names: Vec<&str> = prompts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["build_level", "fix_pins", "playtest", "make_game"]);
    let mk = prompts.iter().find(|p| p.name == "make_game").unwrap();
    assert_eq!(mk.arguments.as_ref().unwrap().len(), 2);

    let mut args = serde_json::Map::new();
    args.insert("genre".into(), json!("platformer"));
    args.insert("idea".into(), json!("a cat collecting fish on rooftops"));
    let r = c
        .get_prompt(GetPromptRequestParams::new("make_game").with_arguments(args))
        .await
        .unwrap();
    let text = serde_json::to_string(&r.messages).unwrap();
    assert!(
        text.contains("platformer") && text.contains("rooftops") && text.contains("script_write"),
        "{text}"
    );
    // Every tool a recipe names exists.
    let tools: Vec<String> = c.list_all_tools().await.unwrap().iter().map(|t| t.name.to_string()).collect();
    for p in &names {
        let rr = ok(&c, "recipe", json!({"name": p, "args": {"idea": "x", "genre": "y", "world": "w"}})).await;
        let steps = rr["steps"].as_str().unwrap();
        for word in steps.split('`').skip(1).step_by(2) {
            let first = word.split([' ', '{']).next().unwrap();
            if first.chars().all(|c| c.is_ascii_lowercase() || c == '_') && first.contains('_') && !first.starts_with("game") {
                assert!(tools.iter().any(|t| t == first), "recipe {p} names unknown tool {first}");
            }
        }
    }
    // A missing required argument is refused.
    assert!(c.get_prompt(GetPromptRequestParams::new("playtest")).await.is_err());

    let l = ok(&c, "recipe", json!({})).await;
    assert_eq!(l["recipes"].as_array().unwrap().len(), 4);
    let r = call(&c, "recipe", json!({"name": "playtest"})).await;
    assert_eq!(r.is_error, Some(true));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn start_here_sets_for_each_kind_of_game() {
    let d = tempfile::tempdir().unwrap();
    let c = connect(d.path()).await;
    let names: Vec<String> = c.list_all_tools().await.unwrap().iter().map(|t| t.name.to_string()).collect();
    for (kind, _, _, tools, guide) in voxel_mcp::STARTER_SETS {
        for t in *tools {
            assert!(names.iter().any(|n| n == t), "{kind}: no tool {t}");
        }
        let r = ok(&c, "tool_help", json!({"game": kind})).await;
        assert_eq!(r["mode"], "game");
        assert_eq!(r["tools"].as_array().unwrap().len(), tools.len(), "{kind}: {r}");
        assert_eq!(
            r["guide"].as_array().unwrap().len(),
            guide.len(),
            "{kind}: every guide section exists: {r}"
        );
    }
    // Other words find the set too.
    let r = ok(&c, "tool_help", json!({"game": "a mining game"})).await;
    assert!(r["tools"].to_string().contains("world_settings"), "{r}");
    let e = call(&c, "tool_help", json!({"game": "chess"})).await;
    assert_eq!(e.is_error, Some(true));
    assert!(format!("{e:?}").contains("kinds: platformer"), "{e:?}");
    c.cancel().await.unwrap();
}
