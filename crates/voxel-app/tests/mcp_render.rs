//! `voxel mcp` end to end with the GPU renderer: a client builds a small
//! scene over stdio and checks the pictures. Needs a GPU (lavapipe is
//! enough), so it only runs when asked:
//! `WGPU_BACKEND=vulkan cargo test -p voxel-app --test mcp_render -- --ignored`

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(root: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_voxel"))
            .args(["--pool-scale", "0.25", "--workers", "2", "mcp", "--projects-root"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start voxel mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut c = Self {
            child,
            stdin,
            stdout,
            id: 0,
        };
        c.request(
            "initialize",
            json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        );
        c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }

    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(self.stdout.read_line(&mut line).unwrap() > 0, "server closed");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == id {
                assert!(v.get("error").is_none(), "{method}: {v}");
                return v["result"].clone();
            }
        }
    }

    /// Call a tool that must succeed; returns (structured result, has image).
    fn ok(&mut self, name: &str, args: Value) -> (Value, bool) {
        let r = self.request("tools/call", json!({"name": name, "arguments": args}));
        assert_ne!(r["isError"], true, "{name}: {r}");
        let image = r["content"].as_array().unwrap().iter().any(|c| c["type"] == "image");
        (r["structuredContent"].clone(), image)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn render_tools_see_edits() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    let (info, _) = c.ok("render_info", json!({}));
    assert!(info["headless"]["kind"] == "headless GPU", "no GPU: {info}");

    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    c.ok(
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [-2, 0, -2], "max": [2, 6, 2]}, "material": "rock"}]}),
    );
    let cam = json!({"position": [14, 6, 10], "look_at": [0, 2, 0]});
    let (r, img) = c.ok(
        "render_view",
        json!({"camera": cam, "width": 256, "height": 160, "markers": [{"at": [0, 6, 0], "label": "top"}]}),
    );
    assert!(img);
    assert!(d.path().join("g").join(r["path"].as_str().unwrap()).exists());

    // The tower is in the middle of the picture.
    let (p, _) = c.ok(
        "pixel_pick",
        json!({"camera": cam, "width": 256, "height": 160, "pixels": [[128, 80], [128, 2]]}),
    );
    assert_eq!(p["picks"][0]["hit"]["material_name"], "rock", "{p}");
    assert!(p["picks"][1]["hit"].is_null(), "{p}");

    // Same scene, same picture; an edit in view changes it.
    let golden = json!({"name": "front", "camera": cam, "width": 256, "height": 160});
    assert_eq!(c.ok("golden_check", golden.clone()).0["outcome"], "created");
    let (g, _) = c.ok("golden_check", json!({"name": "front"}));
    assert_eq!(g["outcome"], "matched", "{g}");
    assert_eq!(g["stats"]["changed_fraction"], 0.0, "renders must be deterministic: {g}");
    c.ok(
        "edit",
        json!({"ops": [{"op": "carve", "shape": {"kind": "sphere", "center": [2, 3, 0], "radius": 1.2}}]}),
    );
    let (g, _) = c.ok("golden_check", json!({"name": "front"}));
    assert_eq!(g["outcome"], "differs", "the carve must show: {g}");

    let (m, img) = c.ok("render_map", json!({"center": [0, 0], "size": 32, "resolution": 256}));
    assert!(img, "{m}");
    let (v, img) = c.ok(
        "render_views",
        json!({"target": [0, 2, 0], "distance": 16, "tile_width": 128, "tile_height": 96}),
    );
    assert!(img);
    assert_eq!(v["cameras"].as_array().unwrap().len(), 4);

    // A prefab copied from the tower, previewed and stamped back in view.
    c.ok("prefab_from_region", json!({"name": "tower", "min": [-3, 0, -3], "max": [3, 7, 3]}));
    let (pv, img) = c.ok("prefab_preview", json!({"name": "tower", "tile_width": 128, "tile_height": 96}));
    assert!(img && pv["cameras"].as_array().unwrap().len() == 4, "{pv}");
    c.ok(
        "edit",
        json!({"ops": [{"op": "stamp", "prefab": "tower", "at": [8, 0, -4], "rotation": 90}]}),
    );
    let (p, _) = c.ok(
        "pixel_pick",
        json!({"camera": {"position": [8, 3, 6], "look_at": [8, 3, -4]}, "width": 64, "height": 64, "pixels": [[32, 32]]}),
    );
    assert_eq!(p["picks"][0]["hit"]["material_name"], "rock", "the stamp must be there: {p}");

    // A project material shows in its exact colour, and recolours on change.
    c.ok("material_define", json!({"name": "signal", "color": "#ff00ff", "roughness": 1.0}));
    c.ok(
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [-20, 0, -30], "max": [20, 20, -28]}, "material": "signal"}]}),
    );
    let wall = json!({"camera": {"position": [0, 8, -24], "look_at": [0, 8, -28]}, "width": 64, "height": 64});
    let centre = |c: &mut Client| {
        let (r, _) = c.ok("render_view", wall.clone());
        let bytes = std::fs::read(d.path().join("g").join(r["path"].as_str().unwrap())).unwrap();
        let img = voxel_mcp::image::decode_png(&bytes).unwrap();
        let i = ((32 * img.width + 32) * 4) as usize;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]]
    };
    let [r, g, b] = centre(&mut c);
    assert!(r > 2 * g.max(8) && b > 2 * g.max(8), "magenta wall, got {r},{g},{b}");
    c.ok("material_define", json!({"name": "signal", "color": "#00ff00", "roughness": 1.0}));
    let [r, g, b] = centre(&mut c);
    assert!(g > 2 * r.max(8) && g > 2 * b.max(8), "recoloured green, got {r},{g},{b}");

    let (perf, _) = c.ok(
        "perf_probe",
        json!({"camera": cam, "width": 256, "height": 160, "frames": 10, "baseline": "front"}),
    );
    assert_eq!(perf["baseline"], "created");
    assert!(perf["profile"]["frame_ms_median"].as_f64().unwrap() > 0.0, "{perf}");

    // A bot's view in a running game, with the other bot marked.
    c.ok("entity_place", json!({"kind": "spawn", "pos": [-6, 0, 6]}));
    c.ok("entity_place", json!({"kind": "spawn", "pos": [-6, 0, 2]}));
    c.ok("play_start", json!({"bots": ["ana", "ben"]}));
    c.ok("play_step", json!({"ticks": 15, "inputs": [{"bot": "ana", "yaw": -90}]}));
    let (v, img) = c.ok("play_view", json!({"bot": "ana", "width": 160, "height": 100}));
    assert!(img, "{v}");
    c.ok("play_stop", json!({}));

    // Long runs as jobs: the GPU self test, then a short headless bench.
    let (j, _) = c.ok("selftest_run", json!({}));
    let id = j["id"].clone();
    let mut st = Value::Null;
    for _ in 0..10 {
        st = c.ok("job_status", json!({"id": id, "wait_s": 60})).0;
        if st["state"] != "running" {
            break;
        }
    }
    assert_eq!(st["state"], "passed", "{st}");
    let (j, _) = c.ok(
        "bench_run",
        json!({"headless": true, "quick": true, "scenes": ["terrain"], "size": [320, 200], "pool_scale": 0.5, "no_calibration": true}),
    );
    let id = j["id"].clone();
    for _ in 0..15 {
        st = c.ok("job_status", json!({"id": id, "wait_s": 60})).0;
        if st["state"] != "running" {
            break;
        }
    }
    assert_ne!(st["state"], "running", "{st}");
    assert!(st["result"]["segments"].as_array().is_some_and(|a| !a.is_empty()), "{st}");
    let (list, _) = c.ok("bench_results", json!({}));
    assert_eq!(list["results"].as_array().unwrap().len(), 1, "{list}");
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn pins_with_pictures() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    c.ok(
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [-2, 0, -2], "max": [2, 6, 2]}, "material": "rock"}]}),
    );
    // A pin with a picture from the automatic camera looking at it.
    let (a, img) = c.ok(
        "pin_add",
        json!({"text": "tower too plain?", "pos": [0, 6, 0], "tags": ["question"], "capture": true, "width": 256, "height": 160}),
    );
    assert!(img, "{a}");
    assert_eq!(a["image"], "worlds/w/pins/1.png");
    assert_eq!(a["picture"]["path"], "worlds/w/pins/1.png");
    let png = std::fs::read(d.path().join("g/worlds/w/pins/1.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG"));

    // One with a box and its own camera, then every open pin at once.
    c.ok(
        "pin_add",
        json!({"text": "wall here", "pos": [5, 0, 0], "selection": [[4, 0, -1], [6, 3, 1]],
               "camera": {"position": [16, 8, 12], "look_at": [3, 2, 0]}, "capture": true, "width": 256, "height": 160}),
    );
    let (s, img) = c.ok("pin_show", json!({"width": 640, "height": 400}));
    assert!(img, "{s}");
    assert_eq!(s["pins"].as_array().unwrap().len(), 2, "{s}");
    let shown = d.path().join("g").join(s["path"].as_str().unwrap());
    assert!(shown.exists());
    if let Ok(out) = std::env::var("PIN_SHOW_OUT") {
        std::fs::copy(&shown, out).unwrap();
    }
    assert!(
        s["notes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| !n.as_str().unwrap().contains("behind") && !n.as_str().unwrap().contains("outside")),
        "{s}"
    );
    let (one, _) = c.ok("pin_show", json!({"ids": [2], "width": 256, "height": 160}));
    assert_eq!(
        one["cameras"][0]["position"],
        json!([16.0, 8.0, 12.0]),
        "a single pin uses its camera"
    );

    // render_view marks open pins when asked.
    let (r, img) = c.ok(
        "render_view",
        json!({"camera": {"position": [14, 6, 10], "look_at": [0, 2, 0]}, "width": 256, "height": 160, "show_pins": true}),
    );
    assert!(img, "{r}");
    c.ok("pin_delete", json!({"id": 1}));
    assert!(!d.path().join("g/worlds/w/pins/1.png").exists());
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn record_tools_film_motion_and_change() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    let (info, _) = c.ok("render_info", json!({}));
    assert!(info["headless"]["kind"] == "headless GPU", "no GPU: {info}");
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    c.ok(
        "edit",
        json!({"ops": [{"op": "fill", "shape": {"kind": "box", "min": [-2, 0, -2], "max": [2, 6, 2]}, "material": "rock"}]}),
    );
    let root = d.path().join("g");
    let file = |v: &Value| std::fs::read(root.join(v.as_str().unwrap())).unwrap();
    let solid = |c: &mut Client| c.ok("voxel_get", json!({"points": [[1.5, 3, 0]]})).0["voxels"][0]["solid"].clone();
    let carve = json!([{"op": "carve", "shape": {"kind": "sphere", "center": [2, 3, 0], "radius": 1.2}}]);

    assert_eq!(solid(&mut c), true);

    // Before and after, then undone: the world is as it was.
    let cam = json!({"position": [14, 6, 10], "look_at": [0, 2, 0]});
    let (p, img) = c.ok("edit_preview", json!({"ops": carve, "camera": cam, "width": 160, "height": 100}));
    assert!(img);
    let f = p["stats"]["changed_fraction"].as_f64().unwrap();
    assert!(f > 0.001 && f < 0.5, "the carve must show: {p}");
    assert_eq!(p["kept"], false);
    assert_eq!(p["undo"]["target"], p["edit"]["seq"], "{p}");
    assert_eq!(solid(&mut c), true, "a preview leaves the world alone");
    assert!(file(&p["sheet_path"]).starts_with(b"\x89PNG"));
    // No camera: it frames the change itself; kept this time.
    let (p, _) = c.ok("edit_preview", json!({"ops": carve, "keep": true, "width": 128, "height": 80}));
    assert!(p["stats"]["changed_fraction"].as_f64().unwrap() > 0.01, "{p}");
    assert_eq!(p["kept"], true);
    assert_eq!(solid(&mut c), false, "kept edits stay");

    // A camera path: an orbit and keys, each a sheet plus a GIF.
    let (r, img) = c.ok(
        "render_path",
        json!({"orbit": {"target": [0, 3, 0], "distance": 16}, "frames": 4, "tile_width": 128, "tile_height": 80}),
    );
    assert!(img);
    assert_eq!(r["frames"].as_array().unwrap().len(), 4);
    assert!(r["frames"][1]["changed"].as_f64().unwrap() > 0.05, "an orbit moves: {r}");
    assert!(file(&r["gif_path"]).starts_with(b"GIF89a"));
    let (r, _) = c.ok(
        "render_path",
        json!({"keys": [{"t": 0, "pos": [14, 6, 10], "look_at": [0, 2, 0]}, {"t": 2, "pos": [10, 3, -8], "look_at": [0, 2, 0]}],
               "frames": 3, "tile_width": 96, "tile_height": 64, "gif": false}),
    );
    assert!(r.get("gif_path").is_none() && r["frames"][2]["time_s"] == 2.0, "{r}");

    // A game filmed from a fixed camera: the bot moves, the frames show it.
    c.ok("entity_place", json!({"kind": "spawn", "pos": [-6, 0, 6]}));
    let (started, _) = c.ok("play_start", json!({"bots": ["ana"]}));
    let (r, img) = c.ok(
        "play_record",
        json!({"ticks": 60, "inputs": [{"bot": "ana", "toward": [-6, 0, -2]}], "max_frames": 4,
               "camera": {"mode": "fixed", "camera": {"position": [-6, 14, 2.1], "look_at": [-6, 0, 2]}},
               "tile_width": 128, "tile_height": 80}),
    );
    assert!(img);
    let frames = r["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 4, "{r}");
    assert_eq!(frames[0]["tick"], started["tick"]);
    assert_eq!(frames[3]["tick"], r["report"]["tick"]);
    assert!(
        frames[1..].iter().any(|f| f["changed"].as_f64().unwrap() > 0.0),
        "the bot's mark must move: {r}"
    );
    assert!(file(&r["gif_path"]).starts_with(b"GIF89a"));
    // Through its eyes, default frame count.
    let (r, _) = c.ok(
        "play_record",
        json!({"ticks": 20, "camera": {"mode": "bot", "bot": "ana"}, "tile_width": 96, "tile_height": 64, "max_frames": 3}),
    );
    assert_eq!(r["frames"].as_array().unwrap().len(), 3, "{r}");
    c.ok("play_stop", json!({}));

    // No editor attached: viewport_record says so.
    let e = c.request("tools/call", json!({"name": "viewport_record", "arguments": {}}));
    assert_eq!(e["isError"], true, "{e}");
}
