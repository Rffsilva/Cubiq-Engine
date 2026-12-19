//! Several agents on one server: names per connection, the task board,
//! region and script claims enforced on edits, entities and scripts, and
//! messages between agents.

use serde_json::{Value, json};
use voxel_mcp::ServerOptions;
use voxel_mcp::client::InProcess;

async fn ok(c: &mut InProcess, tool: &str, args: Value) -> Value {
    let a = c.call(tool, args).await.unwrap();
    assert!(a.ok, "{tool}: {}", a.text);
    a.structured
}

async fn refused(c: &mut InProcess, tool: &str, args: Value) -> String {
    let a = c.call(tool, args).await.unwrap();
    assert!(!a.ok, "{tool} should be refused: {}", a.text);
    a.text
}

fn fill(min: [i32; 3], max: [i32; 3]) -> Value {
    json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": min, "max": max}, "material": "rock"}]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_agents_share_a_board_and_respect_claims() {
    let tmp = tempfile::tempdir().unwrap();
    let mut lead = InProcess::start(ServerOptions {
        projects_root: Some(tmp.path().to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut lead, "project_create", json!({"path": "game"})).await;
    ok(
        &mut lead,
        "world_create",
        json!({"name": "main", "generator": "flat", "make_default": true}),
    )
    .await;
    let mut builder = lead.another().await.unwrap();

    // Each connection has its own name.
    let j = ok(&mut lead, "team_join", json!({"name": "lead", "role": "lead"})).await;
    assert_eq!(j["me"]["name"], "lead");
    assert!(j["board"]["next"].as_str().unwrap().contains("task_add"), "{j}");
    ok(&mut builder, "team_join", json!({"name": "builder-1", "role": "builder"})).await;

    // The lead splits the work: a castle area, then a door script after it.
    let castle = ok(
        &mut lead,
        "task_add",
        json!({"title": "Build the castle", "min": [0, 0, 0], "max": [20, 10, 20]}),
    )
    .await;
    let door = ok(
        &mut lead,
        "task_add",
        json!({"title": "Door script", "files": ["scripts/door.luau"], "depends_on": [castle["id"]]}),
    )
    .await;
    assert_eq!(door["files"], json!(["door"]));

    // The builder takes the next free task: the castle, with its area claimed.
    let t = ok(&mut builder, "task_claim", json!({})).await;
    assert_eq!(t["task"]["id"], castle["id"]);
    assert_eq!(t["task"]["owner"], "builder-1");
    let claim = t["claim"]["id"].as_u64().unwrap();

    // The door waits for the castle.
    let why = refused(&mut lead, "task_claim", json!({"id": door["id"]})).await;
    assert!(why.contains("waits for"), "{why}");

    // Edits by the lead inside the castle are refused, outside are fine;
    // the builder edits there freely.
    let why = refused(&mut lead, "edit", fill([5, 0, 5], [6, 1, 6])).await;
    assert!(why.contains("builder-1") && why.contains("Build the castle"), "{why}");
    ok(&mut lead, "edit", fill([30, 0, 30], [31, 1, 31])).await;
    ok(&mut builder, "edit", fill([5, 0, 5], [6, 1, 6])).await;

    // Entities too.
    let why = refused(&mut lead, "entity_place", json!({"kind": "prop", "pos": [3, 1, 3]})).await;
    assert!(why.contains("builder-1"), "{why}");
    ok(&mut lead, "entity_place", json!({"kind": "prop", "pos": [40, 1, 40]})).await;

    // The edit's author is the connection's name.
    let ch = ok(&mut lead, "world_changes", json!({"last": 5})).await;
    assert!(ch.to_string().contains("builder-1") && ch.to_string().contains("\"lead\""), "{ch}");

    // A claim overlapping another is refused; one beside it is fine.
    let why = refused(
        &mut lead,
        "region_claim",
        json!({"min": [15, 0, 15], "max": [25, 5, 25], "purpose": "moat"}),
    )
    .await;
    assert!(why.contains("overlaps"), "{why}");
    let moat = ok(
        &mut lead,
        "region_claim",
        json!({"min": [20, 0, 0], "max": [30, 5, 20], "purpose": "moat", "minutes": 5}),
    )
    .await;
    // Releasing another's claim needs force.
    refused(&mut builder, "region_release", json!({"id": moat["id"]})).await;

    // Messages: the builder sees the lead's note once.
    ok(
        &mut lead,
        "team_post",
        json!({"text": "put the gate on the south side", "to": "builder-1"}),
    )
    .await;
    let b = ok(&mut builder, "team_board", json!({})).await;
    assert_eq!(b["unread"].as_array().unwrap().len(), 1, "{b}");
    assert!(b["lines"].to_string().contains("south side"), "{b}");
    assert!(b["next"].as_str().unwrap().contains("carry on with task"), "{b}");
    let b = ok(&mut builder, "team_board", json!({})).await;
    assert!(b["unread"].as_array().unwrap().is_empty(), "{b}");

    // Done ends the claim; the door is ready, its script claimed by its taker.
    ok(
        &mut builder,
        "task_update",
        json!({"id": castle["id"], "status": "done", "note": "gate trigger is castle_gate"}),
    )
    .await;
    ok(&mut lead, "edit", fill([5, 0, 5], [6, 1, 6])).await;
    let t = ok(&mut builder, "task_claim", json!({})).await;
    assert_eq!(t["task"]["id"], door["id"]);
    let why = refused(&mut lead, "script_write", json!({"name": "door", "source": "-- mine\n"})).await;
    assert!(why.contains("door") && why.contains("builder-1"), "{why}");
    ok(&mut builder, "script_write", json!({"name": "door", "source": "-- door\n"})).await;

    // A lead can clear a claim left by an agent that stopped.
    let b = ok(&mut lead, "team_board", json!({})).await;
    let door_claim = b["claims"].as_array().unwrap().iter().find(|c| c["owner"] == "builder-1").unwrap()["id"].clone();
    assert_ne!(door_claim.as_u64().unwrap(), claim);
    ok(&mut lead, "region_release", json!({"id": door_claim, "force": true})).await;
    ok(&mut lead, "script_write", json!({"name": "door", "source": "-- lead\n"})).await;

    // The board is a file in the project, so a later session sees it.
    assert!(tmp.path().join("game/team/board.json").exists());
    let h = ok(&mut lead, "tool_help", json!({"group": "team"})).await;
    assert!(h.to_string().contains("region_claim"), "{h}");
}
