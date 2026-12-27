//! Villages, roads, rivers and dungeons over MCP: rules in, places found,
//! checked and mapped, used by a game script, and not one edit spent.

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
    assert!(!a.ok, "{tool} should have been refused: {}", a.text);
    a.text
}

async fn start(root: &std::path::Path) -> InProcess {
    let mut c = InProcess::start(ServerOptions {
        projects_root: Some(root.to_path_buf()),
        ..Default::default()
    })
    .await
    .unwrap();
    ok(&mut c, "project_create", json!({"path": "game"})).await;
    let add = json!({"names": ["cottage", "well", "market_stall", "barrel", "crate", "chest", "lamp_post", "tree_oak"]});
    ok(&mut c, "library_add", add).await;
    c
}

/// A trading land: villages with trades by biome, harbours, a dungeon now
/// and then.
fn trading_land() -> Value {
    json!({
        "rivers": {"spacing_m": 420, "gather": 1},
        "roads": {"material": "dirt", "width_m": 3},
        "sites": [
            {"kind": "village", "spacing_m": 220, "radius_m": 26, "square": "lib_stone", "square_m": 7, "path": "dirt",
             "names": [["Ash", "Oak", "Mill"], ["ford", "ton", "wick"]],
             "pieces": [
                {"prefabs": ["well"], "area": "centre"},
                {"prefabs": ["market_stall"], "area": "square", "tag": "stall"},
                {"prefabs": ["cottage"], "count": [3, 5], "tag": "home"}
             ],
             "styles": [
                {"name": "farming village", "biomes": ["meadow"], "pieces": [{"prefabs": ["barrel"], "count": 3, "area": "square"}]},
                {"name": "mining village", "biomes": ["snow"], "pieces": [{"prefabs": ["crate"], "count": 3, "area": "square"}]}
             ]},
            {"kind": "dungeon", "spacing_m": 500, "radius_m": 8,
             "dungeon": {"rooms": [5, 8], "floors": 2,
                         "pieces": [{"prefabs": ["chest"], "rooms": "last", "tag": "treasure"}]}}
        ]
    })
}

fn land(places: Value) -> Value {
    json!({
        "base_height_m": 10, "biome_size_m": 600, "climate_spread": 2.2,
        "layers": [{"kind": "hills", "amplitude_m": 7, "wavelength_m": 420, "octaves": 1}],
        "biomes": [
            {"name": "meadow", "climate": [0.1, 0.1], "surface": "grass", "surface_depth_m": 0.25, "soil": "dirt", "rock": "rock"},
            {"name": "snow", "climate": [-0.8, 0.0], "surface": "snow", "surface_depth_m": 0.25, "soil": "dirt", "rock": "rock"}
        ],
        "scatter": [],
        "places": places
    })
}

const GAME: &str = r#"
game.on("chat", function(p, text)
    if text == "near" then
        local v = game.places(0, 0, {kind = "village"})[1]
        game.log("near", v.id, v.name, v.style, #v.roads)
        local all = game.place(v.id)
        for _, q in all.pieces do
            if q.tag == "stall" then
                game.spawn({kind = "npc", name = "trader of " .. v.name, pos = q.door, yaw = q.yaw})
            end
        end
        local r = game.roads(v.pos.x, v.pos.z, 60)[1]
        game.log("road", r.from, r.to, #r.points)
    elseif text == "far" then
        local v = game.places(12000, -9000, {kind = "village", within = 1500, limit = 3})
        game.log("far", #v, v[1].name, game.ground(v[1].pos.x, v[1].pos.z) ~= nil)
    elseif text == "loot" then
        local d = game.places(0, 0, {kind = "dungeon", detail = true})[1]
        for _, q in d.pieces do if q.tag == "treasure" then game.log("loot", q.prefab, q.pos.y < d.pos.y) end end
        for _, r in d.rooms do if r.role == "last" then game.log("last", r.steps) end end
    elseif text == "bad" then
        game.log("bad", tostring(select(2, pcall(game.places, 0, 0, {kind = "castle"}))))
    end
end)
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trading_land_from_rules_costs_no_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;
    let params = land(trading_land());
    let w = json!({"name": "trade", "generator": "layered", "params": params, "seed": 7});
    ok(&mut c, "world_create", w).await;

    // Where players start and 15 km away: the rules hold.
    let near = ok(&mut c, "places_check", json!({})).await;
    // Nine names for some hundred villages: it says that they repeat.
    assert!(near["notes"].to_string().contains("share a name"), "{near:#}");
    let far = ok(&mut c, "places_check", json!({"at": [12000, -9000], "radius_m": 1000})).await;
    for k in [&near, &far] {
        assert_eq!(k["world_edits"], 0, "{k}");
        assert!(k["sites"]["village"]["count"].as_u64().unwrap() >= 10, "{k}");
        assert!(k["sites"]["dungeon"]["count"].as_u64().unwrap() >= 1, "{k}");
        assert!(k["road_km"].as_f64().unwrap() > 1.0, "{k}");
        assert!(k["river_km"].as_f64().unwrap() > 0.5, "{k}");
        assert!(k["looked_at"].as_u64().unwrap() > 20, "{k}");
        assert_eq!(k["problems"], json!([]), "{k:#}");
    }

    let f = ok(
        &mut c,
        "places_find",
        json!({"at": [0, 0], "kind": "village", "detail": true, "limit": 3}),
    )
    .await;
    let v = &f["found"][0];
    assert_eq!(f["found"].as_array().unwrap().len(), 3);
    assert!(v["distance_m"].as_f64() <= f["found"][1]["distance_m"].as_f64());
    assert!(v["pieces"].to_string().contains("cottage"), "{v}");
    assert!(!v["roads"].as_array().unwrap().is_empty(), "{v}");
    for kind in ["river", "road"] {
        let f = ok(&mut c, "places_find", json!({"at": [0, 0], "kind": kind, "limit": 1})).await;
        assert_eq!(f["found"][0]["kind"], kind, "{f}");
    }
    let m = ok(&mut c, "places_map", json!({"width_m": 1500, "columns": 60})).await;
    let map = m["map"].as_str().unwrap();
    assert_eq!(map.lines().count(), 30);
    assert!(map.contains('V') && map.contains('+') && map.contains('~'), "{map}");
    assert_eq!(m["legend"]["V"], "village");

    let bad = refused(&mut c, "places_find", json!({"at": [0, 0], "kind": "castle"})).await;
    assert!(bad.contains("village, dungeon"), "{bad}");

    // A game puts people where the places are.
    ok(&mut c, "script_write", json!({"name": "main", "source": GAME})).await;
    ok(&mut c, "play_start", json!({"bots": ["bo"]})).await;
    let mut said = String::new();
    for t in ["near", "far", "loot", "bad"] {
        let s = json!({"ticks": 5, "inputs": [{"bot": "bo", "chat": t}]});
        said += &ok(&mut c, "play_step", s).await.to_string();
    }
    let id = v["id"].as_str().unwrap();
    assert!(said.contains(&format!("near {id} ")), "{said}");
    for want in ["far 3 ", "loot chest true", "last ", "road village:", "no places of kind 'castle'"] {
        assert!(said.contains(want), "{want}: {said}");
    }
    let st = ok(&mut c, "play_state", json!({})).await;
    assert!(st.to_string().contains("trader of "), "{st}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_can_change_and_the_edits_stay() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = start(tmp.path()).await;

    // A flat world by hand first, then places.
    let w = json!({"name": "flat", "generator": "flat", "params": {"height": 4}});
    ok(&mut c, "world_create", w).await;
    let none = refused(&mut c, "places_find", json!({"at": [0, 0]})).await;
    assert!(none.contains("places_set"), "{none}");
    let hut = json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [300, 4, 300], "max": [302, 6, 302]}, "material": "rock"}]});
    ok(&mut c, "edit", hut).await;
    let places = json!({
        "sites": [{"kind": "camp", "chance": 0, "at": [[20, 30], [200, -40]], "radius_m": 14, "pieces": [{"prefabs": ["cottage"], "count": 2}]}],
        "roads": {"material": "lib_stone"}
    });
    let s = ok(&mut c, "places_set", json!({"places": places})).await;
    assert_eq!(s["check"]["sites"]["camp"]["count"], 2, "{s:#}");
    assert_eq!(s["check"]["roads"], 1, "{s:#}");
    assert_eq!(s["check"]["ok"], true, "{s:#}");
    let f = ok(&mut c, "places_find", json!({"at": [20, 30], "kind": "camp"})).await;
    assert_eq!(f["found"][0]["pos"], json!([20.0, 4.0, 30.0]));
    let g = ok(&mut c, "ground_height", json!({"points": [[301, 301], [500, 500]]}))
        .await
        .to_string();
    assert!(g.contains("6.0") && g.contains("4.0"), "the hut and the ground stay: {g}");

    // What is wrong is named, and nothing changes.
    let bad = json!({"places": {"sites": [{"kind": "camp", "pieces": [{"prefabs": ["cotage"]}]}]}});
    let e = refused(&mut c, "places_set", bad).await;
    assert!(
        e.contains("params.places.sites[0].pieces[0]") && e.contains("cotage") && e.contains("library_add"),
        "{e}"
    );
    let e = refused(
        &mut c,
        "places_set",
        json!({"places": {"sites": [{"kind": "camp", "ground": "gras"}]}}),
    )
    .await;
    assert!(e.contains("params.places.sites[0].ground"), "{e}");
    let bad = json!({"places": {"sites": [{"kind": "camp", "pieces": [{"prefabs": ["well"], "count": "many"}]}]}});
    let e = refused(&mut c, "places_set", bad).await;
    assert!(
        e.contains("params.places.sites[0].pieces[0].count") && e.contains("[least, most]"),
        "{e}"
    );
    let e = refused(&mut c, "places_set", json!({})).await;
    assert!(e.contains("remove"), "{e}");
    ok(&mut c, "places_check", json!({})).await;

    // Closed and opened again, they are still there; taken away, gone.
    ok(&mut c, "world_open", json!({"name": "flat"})).await;
    ok(&mut c, "places_check", json!({})).await;
    ok(&mut c, "places_set", json!({"remove": true})).await;
    refused(&mut c, "places_check", json!({})).await;

    // Whole blocks: rules under `land`.
    ok(&mut c, "world_create", json!({"name": "blocks", "generator": "blocks", "seed": 3})).await;
    let s = ok(&mut c, "places_set", json!({"places": trading_blocks()})).await;
    assert!(s["check"]["sites"]["village"]["count"].as_u64().unwrap() >= 5, "{s:#}");
    assert_eq!(s["check"]["ok"], true, "{s:#}");

    // A generator without places says so.
    ok(&mut c, "world_create", json!({"name": "hills", "generator": "terrain"})).await;
    let e = refused(&mut c, "places_set", json!({"places": {}})).await;
    assert!(e.contains("layered, flat or blocks"), "{e}");
}

fn trading_blocks() -> Value {
    json!({
        "rivers": {"spacing_m": 200, "gather": 1, "width_m": [5, 9]},
        "roads": {"width_m": 3},
        "sites": [{"kind": "village", "spacing_m": 300, "radius_m": 24, "max_slope": 0.4,
                   "pieces": [{"prefabs": ["cottage"], "count": [2, 4]}]}]
    })
}
