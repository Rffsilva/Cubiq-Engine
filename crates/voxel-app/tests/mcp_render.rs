//! `cubiq mcp` end to end with the GPU renderer: a client builds a small
//! scene over stdio and checks the pictures. Needs a GPU (lavapipe is
//! enough), so it only runs when asked:
//! `WGPU_BACKEND=vulkan cargo test -p voxel-app --test mcp_render -- --ignored`

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use base64::Engine as _;
use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(root: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cubiq"))
            .args(["--pool-scale", "0.25", "--workers", "2", "mcp", "--projects-root"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start cubiq mcp");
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

    // Strands stand out from the wall when it gets fur, and go again.
    let edge = json!({"camera": {"position": [0, 19.5, -20], "look_at": [0, 20, -28]}, "width": 128, "height": 96});
    let greens = |c: &mut Client| {
        let (r, _) = c.ok("render_view", edge.clone());
        let bytes = std::fs::read(d.path().join("g").join(r["path"].as_str().unwrap())).unwrap();
        let img = voxel_mcp::image::decode_png(&bytes).unwrap();
        let green = |p: &&[u8; 4]| p[1] as u32 > 2 * p[0].max(p[2]).max(8) as u32;
        img.rgba.as_chunks::<4>().0.iter().filter(green).count()
    };
    let bare = greens(&mut c);
    let fur = json!({"kind": "fur", "length": 1.0, "width": 0.05, "bend": 0, "density": 0.2, "tip_color": "#00ff00"});
    c.ok("material_strands", json!({"material": "signal", "strands": fur}));
    let hairy = greens(&mut c);
    assert!(hairy > bare + 200, "fur above the wall's edge: {bare} green pixels, then {hairy}");
    c.ok("material_strands", json!({"material": "signal"}));
    assert_eq!(greens(&mut c), bare, "gone again");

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

/// Pixel (x, y) of a picture a tool saved, as [r, g, b].
fn pixel(root: &std::path::Path, r: &Value, x: u32, y: u32) -> [u32; 3] {
    let img = picture(root, r);
    let i = ((y * img.width + x) * 4) as usize;
    [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2]].map(u32::from)
}

fn picture(root: &std::path::Path, r: &Value) -> voxel_api::render::Image {
    let bytes = std::fs::read(root.join(r["path"].as_str().unwrap())).unwrap();
    voxel_mcp::image::decode_png(&bytes).unwrap()
}

/// Share of pixels inside the box (x0..x1, y0..y1) that differ by more
/// than a little between two pictures.
fn changed_in(a: &voxel_api::render::Image, b: &voxel_api::render::Image, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> f64 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.width + x) * 4) as usize;
            let d: i32 = (0..3).map(|k| (a.rgba[i + k] as i32 - b.rgba[i + k] as i32).abs()).sum();
            if d > 30 {
                n += 1;
            }
        }
    }
    n as f64 / ((x1 - x0) * (y1 - y0)) as f64
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn figures_and_digging_in_pictures() {
    let t0 = std::time::Instant::now();
    // VOXEL_KEEP_PICTURES=1 keeps the project, to look at the pictures.
    let keep = std::env::var_os("VOXEL_KEEP_PICTURES").is_some();
    let d = tempfile::Builder::new().disable_cleanup(keep).tempdir().unwrap();
    if keep {
        eprintln!("pictures kept in {}", d.path().display());
    }
    let mut c = Client::start(d.path());
    let (info, _) = c.ok("render_info", json!({}));
    assert!(info["headless"]["kind"] == "headless GPU", "no GPU: {info}");
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    let root = d.path().join("g");

    // A magenta crate as a prefab, made far away and removed again.
    c.ok("material_define", json!({"name": "signal", "color": "#ff00ff", "roughness": 1.0}));
    let far = json!({"kind": "box", "min": [40, 0, 40], "max": [41.5, 1.5, 41.5]});
    c.ok("edit", json!({"ops": [{"op": "fill", "shape": far, "material": "signal"}]}));
    c.ok(
        "prefab_from_region",
        json!({"name": "crate", "min": [40, 0, 40], "max": [41.5, 1.5, 41.5]}),
    );
    c.ok("edit", json!({"ops": [{"op": "carve", "shape": far}]}));

    // (a) A prop shows as its model in render_view.
    let view = json!({"camera": {"position": [5, 1.5, 0], "look_at": [0, 0.7, 0]}, "width": 96, "height": 64});
    let (before, _) = c.ok("render_view", view.clone());
    let [r, g, b] = pixel(&root, &before, 48, 32);
    assert!(!(r > 2 * g.max(8) && b > 2 * g.max(8)), "no crate yet, got {r},{g},{b}");
    c.ok("entity_place", json!({"kind": "prop", "pos": [0, 0, 0], "model": "crate"}));
    let (after, _) = c.ok("render_view", view.clone());
    let [r, g, b] = pixel(&root, &after, 48, 32);
    assert!(
        r > 2 * g.max(8) && b > 2 * g.max(8),
        "the crate must show in magenta, got {r},{g},{b}"
    );
    println!("prop: {:?}  {}", t0.elapsed(), after["path"]);

    // (b) A bot in a running game is drawn as its figure.
    c.ok("entity_place", json!({"kind": "spawn", "pos": [-6, 0, 6]}));
    c.ok("play_start", json!({"bots": ["ana"]}));
    c.ok("play_step", json!({"ticks": 10, "inputs": [{"bot": "ana", "yaw": 0}]}));
    let side = json!({"camera": {"position": [-2, 1.0, 6], "look_at": [-6, 1.0, 6]}, "width": 96, "height": 64, "mark_entities": false});
    let (seen, _) = c.ok("play_view", side.clone());
    let (empty, _) = c.ok(
        "render_view",
        json!({"camera": side["camera"], "width": 96, "height": 64, "annotate": false}),
    );
    let (fig, bare) = (picture(&root, &seen), picture(&root, &empty));
    // The bot faces the camera 4 m away: about 9 x 31 pixels.
    let f = changed_in(&fig, &bare, (44, 18, 52, 46));
    assert!(f > 0.6, "the bot's figure must stand in the middle: {f} of the box changed");
    // Away from the bot, the game and the level look the same.
    let edge = changed_in(&fig, &bare, (0, 0, 16, 64));
    assert!(edge < 0.02, "only the figure differs: {edge}");
    // The same game state gives the same picture.
    let (again, _) = c.ok("play_view", side.clone());
    assert_eq!(picture(&root, &again).rgba, fig.rgba, "play_view must be deterministic");
    // Labels are drawn over the figure when asked for.
    let mut marked = side.clone();
    marked["mark_entities"] = json!(true);
    let (_, img) = c.ok("play_view", marked);
    assert!(img);
    // Through the bot's own eyes its figure is left out.
    let (eyes, img) = c.ok("play_view", json!({"bot": "ana", "width": 96, "height": 64}));
    assert!(img, "{eyes}");
    println!("figure: {:?}  {}", t0.elapsed(), seen["path"]);

    // (c) The bot digs a hole in front of it; the picture shows it.
    let above = json!({"camera": {"position": [-4.5, 5, 8.5], "look_at": [-4.5, 0, 6]}, "width": 96, "height": 64, "mark_entities": false});
    let (pre, _) = c.ok("play_view", above.clone());
    let (step, _) = c.ok(
        "play_step",
        json!({"ticks": 2, "inputs": [{"bot": "ana", "action": {"kind": "dig", "at": [-4.5, 0, 6], "radius": 1.0}}]}),
    );
    let (post, _) = c.ok("play_view", above.clone());
    let hole = changed_in(&picture(&root, &pre), &picture(&root, &post), (38, 22, 58, 42));
    assert!(hole > 0.3, "the hole must show: {hole} changed; step {step}");
    println!("dig: {:?}  {}", t0.elapsed(), post["path"]);

    // Filmed: the first frame has no hole, the last has.
    let (rec, img) = c.ok(
        "play_record",
        json!({"ticks": 6, "max_frames": 2, "inputs": [{"bot": "ana", "action": {"kind": "dig", "at": [-4.5, 0, 4.8], "radius": 1.0}}],
               "camera": {"mode": "fixed", "camera": above["camera"]}, "tile_width": 96, "tile_height": 64, "trails": false, "mark_entities": false}),
    );
    assert!(img);
    let frames = rec["frames"].as_array().unwrap();
    assert!(
        frames[1]["changed"].as_f64().unwrap() > 0.01,
        "the second hole must show in the last frame: {rec}"
    );

    // Between two ticks: a whole tick back is the picture of the last tick.
    let walk = json!({"ticks": 9, "inputs": [{"bot": "ana", "move": [0, 1]}]});
    c.ok("play_step", walk.clone());
    let last = picture(&root, &c.ok("play_view", side.clone()).0);
    let mut one = walk;
    one["ticks"] = json!(1);
    c.ok("play_step", one);
    let mut view = |back: f64| {
        let mut v = side.clone();
        v["back"] = json!(back);
        picture(&root, &c.ok("play_view", v).0)
    };
    let (now, half, whole) = (view(0.0), view(0.5), view(1.0));
    let middle = (20, 10, 76, 56);
    let off = |a, b| changed_in(a, b, middle);
    assert!(off(&now, &last) > 0.0, "she walks");
    assert!(off(&whole, &last) < off(&now, &last), "a tick back is where she was");
    assert!(half.rgba != now.rgba && half.rgba != whole.rgba, "half way lies between");
    c.ok("play_stop", json!({}));
    println!("total: {:?}", t0.elapsed());
}

/// A thing on the bed of a pond or behind a pane shows in the picture, also
/// with the camera under water; behind a solid wall it does not.
#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn water_and_glass_are_see_through() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    let cube = |min: [f64; 3], max: [f64; 3], material: &str| json!({"op": "fill", "shape": {"kind": "box", "min": min, "max": max}, "material": material});
    c.ok(
        "edit",
        json!({"ops": [
            {"op": "carve", "shape": {"kind": "box", "min": [-4, -2, -4], "max": [4, 0, 4]}},
            {"op": "fill_water", "at": [0, -1, 0], "level": -0.25},
            cube([10.0, 0.0, -3.0], [10.25, 3.0, 0.0], "glass"),
            cube([10.0, 0.0, 0.0], [10.25, 3.0, 3.0], "rock"),
        ]}),
    );
    let views = [
        ("over", json!({"position": [0, 3, -5], "look_at": [0, -2, 0]}), true),
        ("under", json!({"position": [0, -1, -3], "look_at": [0, -1.75, 0]}), true),
        ("glass", json!({"position": [6, 1.5, -1.5], "look_at": [14, 1, -1.5]}), true),
        ("rock", json!({"position": [9, 1.5, 1.5], "look_at": [14, 1, 1.5]}), false),
    ];
    for (name, cam, _) in &views {
        c.ok("golden_check", json!({"name": name, "camera": cam, "width": 128, "height": 96}));
    }
    c.ok(
        "edit",
        json!({"ops": [
            cube([-0.75, -2.0, -0.75], [0.75, -1.5, 0.75], "brick_red"),
            cube([13.0, 0.0, -2.5], [14.0, 2.0, -0.5], "brick_red"),
            cube([13.0, 0.0, 0.5], [14.0, 2.0, 2.5], "brick_red"),
        ]}),
    );
    for (name, _, shows) in &views {
        let (g, _) = c.ok("golden_check", json!({"name": name}));
        assert_eq!(g["outcome"] == "differs", *shows, "{name}: {g}");
    }
}

/// In a closed room no sky light shows along the corners: a light lookup
/// that lands past the edge of a wall uses the light the wall has. With
/// `room_light` 0 the room is black, and the world outside stays as it is.
#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn dark_rooms_have_no_bright_edges() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    c.ok(
        "edit",
        json!({"ops": [
            {"op": "fill", "shape": {"kind": "box", "min": [230, 60, 0], "max": [242, 66, 10]}, "material": "concrete"},
            {"op": "carve", "shape": {"kind": "box", "min": [231, 61, 1], "max": [241, 65, 9]}}
        ]}),
    );
    let root = d.path().join("g");
    let inside = json!({"position": [240, 63.5, 2], "look_at": [232, 62.5, 8.5]});
    let outside = json!({"position": [220, 64, -14], "look_at": [234, 61, 2]});
    let mut look = |light: Value, camera: &Value| {
        c.ok("lighting_set", light);
        let (r, _) = c.ok(
            "render_view",
            json!({"camera": camera, "width": 640, "height": 400, "view": "bounced_light"}),
        );
        picture(&root, &r)
    };
    let img = look(json!({}), &inside);
    let day = look(json!({}), &outside);
    // Both side walls, their corner and their edges at floor and ceiling:
    // the bands were grainy and far brighter than any wall.
    let mut bright = 0;
    for y in 90..300 {
        for x in 60..600 {
            let i = ((y * img.width + x) * 4) as usize;
            bright += (img.rgba[i..i + 3].iter().map(|c| *c as u32).sum::<u32>() > 3 * 118) as u32;
        }
    }
    let share = bright as f32 / (210.0 * 540.0);
    assert!(share < 0.005, "{share} of the walls shines");

    // Mean brightness of the middle of a picture, 0 to 255.
    let mean = |i: &voxel_api::render::Image| {
        let mut sum = 0u64;
        for y in 90..300 {
            for x in 60..600 {
                let at = ((y * i.width + x) * 4) as usize;
                sum += i.rgba[at..at + 3].iter().map(|c| *c as u64).sum::<u64>();
            }
        }
        sum as f64 / (210.0 * 540.0 * 3.0)
    };
    let black = look(json!({"room_light": 0}), &inside);
    let day2 = look(json!({"room_light": 0}), &outside);
    let (lit, dark) = (mean(&img), mean(&black));
    assert!(lit > 40.0 && dark < 8.0, "room {lit}, dark room {dark}");
    let (a, b) = (mean(&day), mean(&day2));
    assert!((a - b).abs() < a * 0.05, "outside {a}, with dark rooms {b}");
}

/// A drawn effect looked at alone: its sheet shows it, by day and night,
/// and each event of a set has its row.
#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn a_drawn_effect_shows_in_its_sheet() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    let boom = "flare boom\ncolor main #ff2020\nat 0 star size=2>3 life=0.4\n";
    c.ok("flare_write", json!({"name": "boom", "source": boom}));
    let set = "set fighter\non hit: boom\non block: boom\n";
    c.ok("flare_write", json!({"name": "fighter", "source": set, "set": true}));
    let mut reds = |args: Value| {
        let r = c.request("tools/call", json!({"name": "flare_look", "arguments": args}));
        assert_ne!(r["isError"], true, "{r}");
        let picture = r["content"].as_array().unwrap().iter().find(|c| c["type"] == "image").unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(picture["data"].as_str().unwrap())
            .unwrap();
        let img = voxel_mcp::image::decode_png(&bytes).unwrap();
        let red = |p: &&[u8]| p[0] > 150 && p[1] < 90 && p[2] < 90;
        (img.rgba.chunks(4).filter(red).count(), img.height)
    };
    let (shown, _) = reds(json!({"name": "boom", "times": [0.1]}));
    assert!(shown > 300, "{shown}");
    assert_eq!(reds(json!({"name": "boom", "times": [0.6]})).0, 0, "it is over");
    assert!(reds(json!({"name": "boom", "times": [0.1], "night": true})).0 > 300);
    let (all, tall) = reds(json!({"name": "fighter", "set": true}));
    let (one, low) = reds(json!({"name": "fighter", "set": true, "event": "hit"}));
    assert!(all > one && one > 300 && tall > low, "{all} {one}, {tall} {low}");
}

/// An effect held against pictures of itself scores high, against another
/// lower, and the answer says what differs.
#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn an_effect_is_compared_with_a_clip() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    // A red disc that grows for 0.3 s and is gone after 0.5 s.
    let dir = d.path().join("g/refs/red");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..24 {
        let t = (i - 5) as f32 / 24.0;
        let r = 14.0 + 40.0 * (t / 0.3).min(1.0);
        let mut img = voxel_mcp::image::blank(240, 160, [40, 44, 50]);
        for y in 0..160 {
            for x in 0..240 {
                if (0.0..0.5).contains(&t) && ((x - 110) as f32).hypot((y - 80) as f32) < r {
                    voxel_mcp::image::fill_rect(&mut img, x, y, 1, 1, [255, 32, 32], 1.0);
                }
            }
        }
        std::fs::write(dir.join(format!("{i:03}.png")), voxel_mcp::image::encode_png(&img).unwrap()).unwrap();
    }
    let mut score = |source: &str| c.ok("flare_compare", json!({"file": "refs/red", "source": source})).0;
    let near = score("flare near\nat 0 disc size=0.5>2@0.6>2 life=0.5 color=#ff2020 core=#ff2020 edge=#ff2020");
    let far = score("flare far\nat 0 star size=1>3:out life=1.4 color=#2040ff points=5");
    let v = |r: &Value, k: &str| r["parts"][k].as_f64().unwrap();
    assert!(
        near["score"].as_f64().unwrap() > far["score"].as_f64().unwrap() + 30.0,
        "{near}\n{far}"
    );
    assert!(v(&near, "colour") > 60.0 && v(&far, "colour") < 30.0, "{near}\n{far}");
    assert!(
        v(&far, "timing") < 50.0 && far["differences"].to_string().contains("too long"),
        "{far}"
    );
}

/// Issues #179 and #184: `figure_light = "toon"` draws smooth figures, and
/// the voxel world beside them, in two flat tones with a line round them.
#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn toon_figures_have_a_drawn_line() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat", "make_default": true}));
    let root = d.path().join("g");
    let src = "model hero \"a girl\"\nstyle anime\noutput smooth\nmeant arm=2 leg=2\nperson woman age=20 height=1.6\nskin #f2d0b8\nhair bob #2a2a40\nwear trousers #303050\nwear top #c03040 arms=0.5\n";
    let (w, _) = c.ok("model_write", json!({"name": "hero", "source": src}));
    assert!(w["report"].as_str().is_some_and(|r| !r.contains("WRONG")), "{w}");
    c.ok("entity_place", json!({"kind": "spawn", "pos": [0, 0, -6]}));
    c.ok("entity_place", json!({"kind": "npc", "pos": [0, 0, 0], "rig": "hero", "yaw": 90}));
    // A voxel block on the left, in front of the sky.
    c.ok("material_define", json!({"name": "oak", "color": "#a0703a", "roughness": 0.8}));
    let block = json!({"kind": "box", "min": [-1.0, 0, -1.5], "max": [-0.5, 2.6, -1.0]});
    c.ok("edit", json!({"ops": [{"op": "fill", "shape": block, "material": "oak"}]}));
    let view = json!({"camera": {"position": [0, 1.15, 1.5], "look_at": [0, 1.0, 0]}, "width": 120, "height": 160, "mark_entities": false});
    let shot = |c: &mut Client, light: Value| {
        c.ok("lighting_set", light);
        c.ok("play_start", json!({}));
        c.ok("play_step", json!({"ticks": 3}));
        let p = picture(&root, &c.ok("play_view", view.clone()).0);
        c.ok("play_stop", json!({}));
        p
    };
    let real = shot(&mut c, json!({}));
    let toon = shot(
        &mut c,
        json!({"figure_light": "toon", "outline_colour": "#0000ff", "outline_width": 6}),
    );
    let blue = |p: &voxel_api::render::Image| p.rgba.chunks(4).filter(|q| q[2] > 120 && q[0] < 40 && q[1] < 40).count();
    assert!(blue(&real) < 5, "no line in real light: {}", blue(&real));
    assert!(blue(&toon) > 150, "a blue line round the figure: {}", blue(&toon));
    // The block has its line too, where it stands against the sky.
    let left = |p: &voxel_api::render::Image| {
        (0..80u32)
            .flat_map(|y| (0..50u32).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = ((y * p.width + x) * 4) as usize;
                p.rgba[i + 2] > 120 && p.rgba[i] < 40 && p.rgba[i + 1] < 40
            })
            .count()
    };
    assert!(left(&toon) > 10, "a blue line round the block: {}", left(&toon));
    assert!(left(&real) == 0);
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn play_film_films_the_game_with_its_sound() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    let root = d.path().join("g");
    c.ok("entity_place", json!({"kind": "spawn", "pos": [0, 0, 0]}));
    c.ok(
        "script_write",
        json!({"name": "game", "source": "game.every(0.25, function() game.sound(\"coin\", {x = 0, y = 1, z = 0}, 1) end)"}),
    );
    c.ok("play_start", json!({"bots": ["ana"]}));
    let (f, image) = c.ok(
        "play_film",
        json!({"seconds": 1, "fps": 6, "width": 96, "height": 64, "frames": 1,
               "keys": [{"t": 0, "pos": [4, 2, 4], "look_at": [0, 1, 0]}, {"t": 1, "pos": [-4, 2, 4], "look_at": [0, 1, 0]}],
               "name": "clip"}),
    );
    assert!(image, "the middle picture comes back");
    assert_eq!(f["pictures"], 6, "{f}");
    assert_eq!(f["to_tick"].as_u64().unwrap() - f["from_tick"].as_u64().unwrap(), 30, "{f}");
    assert!(f["sounds"].as_u64().unwrap() >= 3, "the coins are heard: {f}");
    let dir = root.join(f["dir"].as_str().unwrap());
    for k in 1..=6 {
        assert!(dir.join(format!("frame_{k:05}.png")).exists(), "picture {k}");
    }
    assert!(dir.join("sound.wav").exists());
    // The camera flies, so the first and last pictures differ.
    let read = |k: u32| voxel_mcp::image::decode_png(&std::fs::read(dir.join(format!("frame_{k:05}.png"))).unwrap()).unwrap();
    assert_ne!(read(1).rgba, read(6).rgba);
    // Nothing is left in renders: films keep their own pictures.
    let kept = std::fs::read_dir(root.join(".voxel/renders"))
        .map(|mut d| d.any(|e| e.unwrap().file_name().to_string_lossy().starts_with("play-")))
        .unwrap_or(false);
    assert!(!kept, "play_film keeps no pictures in renders");
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn toon_light_has_no_pale_ring_round_a_figure_on_another() {
    // Issue #208: a smooth table must not be lit as the cat standing on it.
    // (Here in open sun the two light alike, so this guards the ring
    // rather than showing it; indoors in Housecat it showed.)
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat", "make_default": true}));
    let root = d.path().join("g");
    let table = "model table\noutput smooth\ncolor a #c08040\nbox size=4,0.1,4 at=0,0.05,0 color=a\n";
    let cat = "model cat\noutput smooth\ncolor b #2040ff\nball size=1,2,1 at=0,1,0 color=b\n";
    c.ok("model_write", json!({"name": "table", "source": table}));
    c.ok("model_write", json!({"name": "cat", "source": cat}));
    c.ok("entity_place", json!({"kind": "spawn", "pos": [0, 0, -9]}));
    c.ok("entity_place", json!({"kind": "prop", "pos": [0, 0, 0], "model": "table"}));
    let (placed, _) = c.ok("entity_place", json!({"kind": "prop", "pos": [0, 0.1, 0], "model": "cat"}));
    c.ok("lighting_set", json!({"figure_light": "toon", "contact_shadow": 0, "time": 16}));
    let view = json!({"camera": {"position": [0, 5.0, 4.5], "look_at": [0, 0, 0]}, "width": 160, "height": 120, "mark_entities": false});
    let shot = |c: &mut Client| {
        c.ok("play_start", json!({}));
        c.ok("play_step", json!({"ticks": 3}));
        let p = picture(&root, &c.ok("play_view", view.clone()).0);
        c.ok("play_stop", json!({}));
        p
    };
    let with = shot(&mut c);
    c.ok("entity_delete", json!({"id": placed["id"]}));
    let without = shot(&mut c);
    // Table pixels (orange in both) that the cat made lighter.
    let orange = |q: &[u8]| q[0] as i32 > q[2] as i32 + 30 && q[0] > 60;
    let lighter = with
        .rgba
        .chunks(4)
        .zip(without.rgba.chunks(4))
        .filter(|(a, b)| orange(a) && orange(b) && (a[0] as i32 + a[1] as i32) > (b[0] as i32 + b[1] as i32) + 16)
        .count();
    let cat_seen = with.rgba.chunks(4).filter(|q| q[2] as i32 > q[0] as i32 + 60).count();
    assert!(cat_seen > 200, "the cat shows: {cat_seen}");
    assert!(lighter < 20, "table pixels made lighter round the cat: {lighter}");
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn one_model_drawn_in_other_colours() {
    let d = tempfile::tempdir().unwrap();
    let mut c = Client::start(d.path());
    c.ok("project_create", json!({"path": "g"}));
    c.ok("world_create", json!({"name": "w", "generator": "flat"}));
    let root = d.path().join("g");
    let dummy = "model dummy\nstyle painted\ncolor skin #e0b090\ncolor shirt #406030\nbox base size=0.3,0.8,0.4 color=shirt\nball at=0,1.05,0 size=0.4 color=skin";
    c.ok("model_write", json!({"name": "dummy", "source": dummy}));
    let count = |c: &mut Client| c.ok("material_list", json!({})).0["materials"].as_array().map_or(0, |a| a.len());
    let before = count(&mut c);
    c.ok("entity_place", json!({"kind": "spawn", "pos": [-8, 0, 0]}));
    let script = r##"
game.after(0.05, function()
    game.spawn{kind = "prop", pos = {x = 0, y = 0, z = -0.5}, model = "dummy"}
    local b = game.spawn{kind = "prop", pos = {x = 0, y = 0, z = 0.5}, model = "dummy"}
    game.set_model(b, "dummy", {colors = {skin = "#3050ff", shirt = "#c02020"}})
    print("colors", game.colors(b).skin, game.colors(b).shirt)
    print("bad", pcall(game.set_colors, b, {cape = "#ffffff"}))
end)"##;
    c.ok("script_write", json!({"name": "game", "source": script}));
    c.ok("play_start", json!({"bots": ["ana"]}));
    let (st, _) = c.ok("play_step", json!({"ticks": 5}));
    let log = st["log"].to_string();
    assert!(log.contains("colors #3050ff #c02020"), "{log}");
    assert!(log.contains("the model names no colour 'cape' (it names: shirt, skin)"), "{log}");
    let view = json!({"camera": {"position": [3.2, 1.3, 0], "look_at": [0, 0.8, 0]}, "width": 240, "height": 150, "mark_entities": false});
    let (v, _) = c.ok("play_view", view);
    // The camera looks along -x: +z is on the left.
    let [r, _, b] = pixel(&root, &v, 93, 61);
    assert!(b > r * 3 / 2, "the recoloured head is blue: {r} {b}");
    let [r, g, _] = pixel(&root, &v, 93, 95);
    assert!(r > g * 2, "its shirt is red: {r} {g}");
    let [r, _, b] = pixel(&root, &v, 146, 61);
    assert!(r > b, "the other keeps its skin: {r} {b}");
    let [r, g, _] = pixel(&root, &v, 146, 95);
    assert!(g > r, "and its green shirt: {r} {g}");
    assert_eq!(count(&mut c), before, "no materials are added");
}
