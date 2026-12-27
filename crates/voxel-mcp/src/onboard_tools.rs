//! Getting started fast: `project_overview` (the whole project in one
//! call), `tool_help` (a map of the tools, built from the live router so it
//! never goes stale, with search by task) and `recipe` (step-by-step
//! workflows, also served as MCP prompts).

use std::collections::{BTreeMap, BTreeSet};

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::Tool;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;
use voxel_api::overview::ProjectFacts;
use voxel_api::{ApiError, ErrorCode};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

const GUIDE: &str = include_str!("guide.md");

// ------------------------------------------------------------- tool groups

/// Tool groups: id, title, one line, members. A member ending in `_` is a
/// name prefix; others are exact names. Exact names win, then the longest
/// prefix. Every tool must land in a group (a test checks it), so a new
/// tool family needs a line here.
pub(crate) const GROUPS: &[(&str, &str, &str, &[&str])] = &[
    (
        "start",
        "Start here and projects",
        "Orientation and project files: what exists, how to find tools, open or create a project.",
        &[
            "project_overview",
            "tool_help",
            "design_",
            "recipe",
            "engine_info",
            "project_",
            "generator_list",
            "game_package",
        ],
    ),
    (
        "inspect",
        "Inspect a world",
        "Understand a world without pictures: digest, text map, recent changes, queries.",
        &[
            "world_describe",
            "world_summary",
            "world_text_map",
            "world_changes",
            "world_info",
            "world_list",
            "voxel_get",
            "raycast",
            "ground_height",
            "region_stats",
            "world_loose_pieces",
            "world_diff",
            "pixel_pick",
        ],
    ),
    (
        "author",
        "Build worlds",
        "Create and change worlds: edit batches, undo/redo, history, checkpoints, entities, model workshop.",
        &[
            "world_",
            "edit",
            "undo",
            "redo",
            "revert",
            "history_",
            "checkpoint_",
            "snapshot_",
            "entity_",
            "workshop_",
            "scene_",
            "spline_",
            "water_",
            "places_",
            "voxels_",
            "breaking_",
            "break_test",
            "collapse_test",
            "physics_test",
        ],
    ),
    (
        "assets",
        "Assets",
        "Reusable assets: starter library, art packs and credits, prefabs (model_design makes one from words), materials and textures (texture_write makes one from text), rigs, clips, graphs.",
        &[
            "prefab_",
            "model_",
            "person_",
            "material_",
            "texture_",
            "rig_",
            "clip_",
            "motion_",
            "graph_",
            "library_",
            "pack_",
            "credits_",
        ],
    ),
    (
        "render",
        "Pictures and capture",
        "See the world: renders, maps, viewport, camera bookmarks, before/after, fly-through films, HTML reports for the person.",
        &[
            "render_",
            "viewport_",
            "camera_",
            "image_compare",
            "edit_preview",
            "material_preview",
            "report_",
        ],
    ),
    (
        "test",
        "Tests and checks",
        "Prove a level works and keeps working: fact checks, saved tests, golden images, play tests, playtest reports, telemetry.",
        &[
            "world_check",
            "test_",
            "golden_check",
            "play_test_",
            "game_check",
            "game_",
            "playtest_",
            "telemetry_",
        ],
    ),
    (
        "play",
        "Play the game",
        "Run the real game with bot players, step it, watch, check expectations, film it.",
        &["play_", "gym_"],
    ),
    (
        "script",
        "Game scripts",
        "Luau game rules: reference, read, write, check; talking characters that answer in their own words on a budget (npc_ai_).",
        &["script_", "npc_"],
    ),
    (
        "nav",
        "AI and navigation",
        "Paths, walkable maps and line of sight for AI characters.",
        &["nav_"],
    ),
    (
        "audio",
        "Sound",
        "Sounds and how places sound: make sound effects and looping music from words, list, import, preview, probe, mix a scene.",
        &["sound_", "audio_", "music_"],
    ),
    (
        "review",
        "People judge it",
        "Put sounds and animations up for a person to rate, and read their answers and taste.",
        &["review_"],
    ),
    (
        "effects",
        "Effects",
        "Drawn effects written as text (hits, auras, trails, beams, flashes) and particles (fire, smoke, sparks): make, preview.",
        &["flare_", "effect_"],
    ),
    (
        "cutscenes",
        "Cutscenes",
        "Camera moves with captions and events: define and preview.",
        &["cutscene_", "film_"],
    ),
    (
        "lighting",
        "Lighting",
        "Time of day, sun, fog, exposure and named looks.",
        &["lighting_", "look_"],
    ),
    (
        "pins",
        "Pins",
        "Notes stuck to places, between the owner (editor Pins tab) and agents: list, add, reply, resolve, see on a picture.",
        &["pin_"],
    ),
    (
        "team",
        "Several agents on one game",
        "Agents sharing one server: names, a task board, region and script claims, messages.",
        &["team_", "task_", "region_claim", "region_release"],
    ),
    (
        "kit",
        "Game kit and templates",
        "Ready-made behaviours (health, pickups, doors, rounds...) and whole starter games to build from.",
        &["kit_", "template_"],
    ),
    (
        "ui",
        "Screens, dialogue and quests",
        "Game UI (HUD, menus, inventories; write them in Glass: glass_language), branching conversations with characters, and quests.",
        &["glass_", "screen_", "dialogue_", "quest_"],
    ),
    (
        "jobs",
        "Benchmarks and jobs",
        "Engine benchmark, steady-speed check and self test (background jobs), frame-time probes, the agent benchmark (scored game-making tasks).",
        &["bench_", "selftest_", "steady_", "job_", "perf_", "agent_bench_"],
    ),
];

/// The group id of a tool, or "other" when no group claims it.
pub(crate) fn group_of(name: &str) -> &'static str {
    let mut best: Option<(&'static str, usize, bool)> = None;
    for (id, _, _, members) in GROUPS {
        for m in *members {
            let (hit, exact) = if let Some(p) = m.strip_suffix('_') {
                (name.starts_with(&format!("{p}_")), false)
            } else {
                (name == *m, true)
            };
            if !hit {
                continue;
            }
            let better = match best {
                None => true,
                Some((_, len, ex)) => (exact && !ex) || (exact == ex && m.len() > len),
            };
            if better {
                best = Some((id, m.len(), exact));
            }
        }
    }
    best.map(|b| b.0).unwrap_or("other")
}

// ------------------------------------------------------------------ text

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(|w| stem(&w.to_ascii_lowercase()))
        .collect()
}

fn stem(w: &str) -> String {
    let mut s = w;
    if s.len() > 5 && s.ends_with("ing") {
        s = &s[..s.len() - 3];
    } else if s.len() > 4 && s.ends_with("ed") {
        s = &s[..s.len() - 2];
    } else if s.len() > 3 && s.ends_with('s') && !s.ends_with("ss") {
        s = &s[..s.len() - 1];
    }
    if s.len() > 4 && s.ends_with('e') {
        s = &s[..s.len() - 1];
    }
    s.to_string()
}

const STOP: &[&str] = &[
    "a", "an", "the", "to", "of", "in", "on", "at", "for", "and", "or", "with", "my", "me", "is", "it", "that", "this", "how", "do", "can",
    "what", "from", "into", "some", "be", "want", "need", "make", "get", "use", "should", "would", "there", "them", "its", "so", "when",
    "which", "where", "who", "all", "one", "by", "up", "out", "about", "like", "please", "you", "your", "we",
];

/// Name parts so common that matching one says little.
const WEAK: &[&str] = &[
    "open", "list", "get", "save", "delete", "set", "run", "info", "show", "update", "add", "preview", "create", "close",
];

/// Everyday words -> words that appear in tool names and descriptions.
const SYNONYMS: &[(&str, &[&str])] = &[
    ("comment", &["pin"]),
    ("note", &["pin"]),
    ("notes", &["pin"]),
    ("annotation", &["pin"]),
    ("feedback", &["pin"]),
    ("todo", &["pin"]),
    ("marked", &["pin"]),
    ("door", &["entity", "trigger", "script"]),
    ("gate", &["entity", "trigger", "script"]),
    ("button", &["entity", "trigger", "script"]),
    ("lever", &["entity", "trigger", "script"]),
    ("switch", &["entity", "trigger", "script"]),
    ("coin", &["entity", "script"]),
    ("pickup", &["entity", "script"]),
    ("item", &["entity", "prop"]),
    ("spawn", &["entity"]),
    ("picture", &["render", "view"]),
    ("screenshot", &["render", "viewport", "capture"]),
    ("image", &["render", "image"]),
    ("photo", &["render"]),
    ("look", &["render", "view"]),
    ("see", &["render", "view", "describe"]),
    ("video", &["record", "path"]),
    ("gif", &["record"]),
    ("film", &["film", "record", "path"]),
    ("npc", &["nav", "rig", "script"]),
    ("enemy", &["nav", "rig", "script"]),
    ("guard", &["nav", "script"]),
    ("monster", &["nav", "rig"]),
    ("character", &["rig", "nav"]),
    ("animation", &["motion", "rig", "clip"]),
    ("animate", &["motion", "rig", "clip"]),
    ("move", &["motion", "nav"]),
    ("dance", &["motion"]),
    ("kick", &["motion"]),
    ("punch", &["motion"]),
    ("attack", &["motion", "combat"]),
    ("gesture", &["motion"]),
    ("mocap", &["motion"]),
    ("bvh", &["motion"]),
    ("walk", &["nav", "path"]),
    ("pathfind", &["nav", "path"]),
    ("ai", &["nav"]),
    ("music", &["sound"]),
    ("sfx", &["sound"]),
    ("noise", &["sound"]),
    ("hear", &["sound", "audio"]),
    ("echo", &["audio"]),
    ("light", &["lighting"]),
    ("sun", &["lighting"]),
    ("night", &["lighting"]),
    ("day", &["lighting"]),
    ("fog", &["lighting"]),
    ("dark", &["lighting"]),
    ("toon", &["lighting"]),
    ("particle", &["effect"]),
    ("fire", &["effect"]),
    ("smoke", &["effect"]),
    ("explosion", &["effect", "break"]),
    ("destroy", &["break"]),
    ("destruction", &["break"]),
    ("destructible", &["break"]),
    ("smash", &["break"]),
    ("shatter", &["break"]),
    ("unbreakable", &["break"]),
    ("spark", &["effect"]),
    ("rain", &["effect"]),
    ("cinematic", &["cutscene", "film"]),
    ("intro", &["cutscene"]),
    ("slow", &["perf", "bench"]),
    ("fps", &["perf", "bench"]),
    ("performance", &["perf", "bench"]),
    ("lag", &["perf", "bench"]),
    ("verify", &["check", "test"]),
    ("regression", &["golden", "test"]),
    ("house", &["edit", "prefab"]),
    ("building", &["edit", "prefab"]),
    ("build", &["edit", "prefab"]),
    ("wall", &["edit"]),
    ("tower", &["edit", "prefab"]),
    ("castle", &["edit", "prefab"]),
    ("dig", &["edit", "carve"]),
    ("hole", &["edit", "carve"]),
    ("terrain", &["world", "generator", "graph"]),
    ("copy", &["prefab", "stamp"]),
    ("reuse", &["prefab", "stamp"]),
    ("template", &["prefab"]),
    ("color", &["material"]),
    ("colour", &["material"]),
    ("texture", &["material"]),
    ("mistake", &["undo", "history"]),
    ("revert", &["history", "undo"]),
    ("playtest", &["play", "test"]),
    ("bot", &["play"]),
    ("multiplayer", &["play"]),
    ("procedural", &["graph"]),
    ("forest", &["graph", "scatter"]),
    ("tree", &["graph", "scatter"]),
    ("rule", &["graph", "script"]),
    ("logic", &["script"]),
    ("code", &["script"]),
    ("lua", &["script"]),
    ("luau", &["script"]),
    ("overview", &["overview", "describe"]),
    ("start", &["overview", "help"]),
    ("level", &["world"]),
    ("map", &["world", "map"]),
];

struct Query {
    /// (word, weight): 2 for the person's own words, 1 for synonyms.
    terms: Vec<(String, u32)>,
}

impl Query {
    fn new(text: &str) -> Self {
        let mut seen = BTreeSet::new();
        let mut terms = Vec::new();
        let own: Vec<String> = words(text).into_iter().filter(|w| !STOP.contains(&w.as_str())).collect();
        for w in &own {
            if seen.insert(w.clone()) {
                terms.push((w.clone(), 2));
            }
        }
        for w in &own {
            for (k, extra) in SYNONYMS {
                if stem(k) == *w {
                    for e in *extra {
                        let e = stem(e);
                        if seen.insert(e.clone()) {
                            terms.push((e, 1));
                        }
                    }
                }
            }
        }
        Query { terms }
    }

    fn score_tool(&self, name: &str, description: &str) -> u32 {
        let parts: Vec<String> = name.split('_').map(stem).collect();
        let desc: BTreeSet<String> = words(description).into_iter().collect();
        let mut score = 0;
        for (t, w) in &self.terms {
            if parts.iter().any(|p| p == t) {
                score += if WEAK.iter().any(|x| stem(x) == *t) { *w } else { 3 * w };
            } else if t.len() >= 4 && name.contains(t.as_str()) {
                score += *w;
            }
            if desc.contains(t) {
                score += *w;
            }
        }
        score
    }

    fn score_text(&self, title: &str, body: &str) -> u32 {
        let title: BTreeSet<String> = words(title).into_iter().collect();
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        for w in words(body) {
            *counts.entry(w).or_default() += 1;
        }
        let mut score = 0;
        for (t, w) in &self.terms {
            if title.contains(t) {
                score += 4 * w;
            }
            score += counts.get(t).copied().unwrap_or(0).min(3) * w;
        }
        score
    }
}

/// The first sentence of a description, at most `n` characters.
fn first_sentence(d: &str, n: usize) -> String {
    let end = d.find(". ").map(|i| i + 1).unwrap_or(d.len());
    cut(&d[..end], n)
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(3)).collect();
        t.push_str("...");
        t
    }
}

/// Guide sections: (title, body).
fn guide_sections() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for part in GUIDE.split("\n## ").skip(1) {
        let (title, body) = part.split_once('\n').unwrap_or((part, ""));
        out.push((title.trim(), body.trim()));
    }
    out
}

/// Cut text to about `n` bytes at a line end.
fn cut_lines(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut end = 0;
    for (i, _) in s.match_indices('\n') {
        if i > n {
            break;
        }
        end = i;
    }
    if end == 0 {
        return cut(s, n);
    }
    format!("{}\n...", &s[..end])
}

/// The JSON object after "Example" in a description, if it parses.
fn example_in(d: &str) -> Option<Value> {
    let at = d.find("Example")?;
    let start = at + d[at..].find('{')?;
    let bytes = d.as_bytes();
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            match b {
                _ if esc => esc = false,
                b'\\' => esc = true,
                b'"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&d[start..=i]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

fn type_of(schema: &Value) -> String {
    if let Some(t) = schema.get("type") {
        return match t {
            Value::String(s) if s == "array" => match schema.get("items") {
                Some(i) if i.is_object() => format!("{}[]", type_of(i)),
                _ => "array".into(),
            },
            Value::String(s) => s.clone(),
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| *s != "null")
                .collect::<Vec<_>>()
                .join("|"),
            _ => "any".into(),
        };
    }
    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        return r.rsplit('/').next().unwrap_or(r).to_string();
    }
    for k in ["anyOf", "oneOf", "allOf"] {
        if let Some(a) = schema.get(k).and_then(Value::as_array) {
            let ts: Vec<String> = a
                .iter()
                .filter(|s| s.get("type").and_then(Value::as_str) != Some("null"))
                .map(type_of)
                .collect();
            return ts.join("|");
        }
    }
    if schema.get("enum").is_some() {
        return "enum".into();
    }
    "any".into()
}

/// Lines of types a tool's help shows at most.
const TYPE_LINES: usize = 90;

/// The types a tool's inputs name, nearest first until the help is long
/// enough: their settings in words, so nobody has to guess what goes in.
fn types_in(schema: &Value) -> BTreeMap<String, Vec<String>> {
    fn refs(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    match (k.as_str(), x) {
                        ("$ref", Value::String(r)) => out.extend(r.strip_prefix("#/$defs/").map(str::to_string)),
                        ("$defs", _) => {}
                        _ => refs(x, out),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| refs(x, out)),
            _ => {}
        }
    }
    let mut out = BTreeMap::new();
    let mut lines = 0;
    let mut next = Vec::new();
    refs(schema, &mut next);
    let mut queue: std::collections::VecDeque<String> = next.into();
    while let Some(name) = queue.pop_front() {
        let Some(def) = schema.pointer(&format!("/$defs/{name}")) else {
            continue;
        };
        if out.contains_key(&name) {
            continue;
        }
        let says = type_lines(def);
        if says.is_empty() || lines + says.len() > TYPE_LINES {
            continue;
        }
        lines += says.len();
        out.insert(name, says);
        let mut inner = Vec::new();
        refs(def, &mut inner);
        queue.extend(inner);
    }
    out
}

fn type_lines(def: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = def.get("properties").and_then(Value::as_object) {
        for (k, v) in p {
            let about = first_sentence(v.get("description").and_then(Value::as_str).unwrap_or(""), 110);
            let sep = if about.is_empty() { "" } else { ": " };
            out.push(format!("{k} ({}){sep}{about}", type_of(v)));
        }
    }
    if let Some(e) = def.get("enum").and_then(Value::as_array) {
        out.push(format!(
            "one of {}",
            e.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
        ));
    }
    for key in ["oneOf", "anyOf"] {
        for way in def.get(key).and_then(Value::as_array).into_iter().flatten() {
            if let Some(c) = way.get("const").and_then(Value::as_str) {
                out.push(format!("\"{c}\""));
            } else if let Some(p) = way.get("properties").and_then(Value::as_object) {
                let tag: Vec<String> = p
                    .iter()
                    .filter_map(|(k, v)| Some(format!("{k} = {}", v.get("const")?.as_str()?)))
                    .collect();
                let rest: Vec<&str> = p
                    .iter()
                    .filter(|(_, v)| v.get("const").is_none())
                    .map(|(k, _)| k.as_str())
                    .collect();
                out.push(match (tag.is_empty(), rest.is_empty()) {
                    (true, _) => rest.join(", "),
                    (false, true) => tag.join(", "),
                    _ => format!("{}: {}", tag.join(", "), rest.join(", ")),
                });
            }
        }
    }
    out
}

/// A value of the right shape for an input with no example: required
/// fields of objects filled in (following `$ref`s into `root`), fixed-size
/// number arrays as zeros (`[0, 0, 0]` for a point), one item in a list.
fn placeholder(name: &str, schema: &Value, root: &Value) -> Value {
    placeholder_at(name, schema, root, 0)
}

fn placeholder_at(name: &str, schema: &Value, root: &Value, depth: u32) -> Value {
    if depth > 6 {
        return json!({});
    }
    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        let def = r.strip_prefix("#/$defs/").and_then(|d| root.get("$defs").and_then(|x| x.get(d)));
        return match def {
            Some(d) => placeholder_at(name, d, root, depth + 1),
            None => json!({}),
        };
    }
    for k in ["anyOf", "oneOf", "allOf"] {
        if let Some(first) = schema
            .get(k)
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|s| s.get("type").and_then(Value::as_str) != Some("null")))
        {
            return placeholder_at(name, first, root, depth + 1);
        }
    }
    if let Some(c) = schema.get("const") {
        return c.clone();
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array).and_then(|a| a.first()) {
        return e.clone();
    }
    match type_of(schema).split('|').next().unwrap_or("") {
        "string" => Value::String(format!("<{name}>")),
        "integer" | "number" => json!(0),
        "boolean" => json!(false),
        t if t.ends_with("[]") || t == "array" => {
            let item = schema.get("items").cloned().unwrap_or(Value::Null);
            let fixed = schema.get("minItems").and_then(Value::as_u64).filter(|n| *n > 0 && *n <= 4);
            match fixed {
                Some(n) => Value::Array((0..n).map(|_| placeholder_at(name, &item, root, depth + 1)).collect()),
                None if item.is_object() => json!([placeholder_at(name, &item, root, depth + 1)]),
                None => json!([]),
            }
        }
        _ => {
            let mut m = Map::new();
            let required: BTreeSet<&str> = schema
                .get("required")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if let Some(props) = schema.get("properties").and_then(Value::as_object) {
                for (k, v) in props.iter().filter(|(k, _)| required.contains(k.as_str())) {
                    m.insert(k.clone(), placeholder_at(k, v, root, depth + 1));
                }
            }
            Value::Object(m)
        }
    }
}

// ----------------------------------------------------------------- recipes

/// Workflow recipes: name, one line, arguments (name, about, required),
/// steps with `{arg}` placeholders. Served as MCP prompts and by `recipe`.
/// A recipe argument: name, about, required.
type RecipeArg = (&'static str, &'static str, bool);

pub(crate) const RECIPES: &[(&str, &str, &[RecipeArg], &str)] = &[
    (
        "build_level",
        "Build a playable level from an idea, step by step, and show it to the person.",
        &[("idea", "What the level is, e.g. \"a small harbour town with a lighthouse\"", true)],
        r#"Build a level: {idea}

1. `project_overview {}`: see what exists. No project open: `project_create {"path": "<short-name>"}`.
2. `world_create {"name": "<level-name>", "generator": "flat"}` ("terrain" for landscapes; `generator_list` shows all), or `world_open` an existing world.
3. `world_describe {}` then `world_text_map {"min": [x, z], "max": [x, z]}` to plan coordinates. Metres, y up, 1 voxel = 0.0625 m; a person is 1.8 m, a door 1 x 2.1 m. `ground_height` before placing anything.
4. Tell the person the plan: `pin_add {"text": "plan: ...", "pos": [x, y, z], "tags": ["plan"]}`.
5. Build in labelled batches with `edit` (one batch per feature: fill, then carve rooms, doors and windows, then paint paths). Repeated parts: build once, `prefab_from_region` (or `model_design` from words: trees, rocks, houses), then `stamp` ops. Rules (forests, terraces): `graph_save` + a graph op.
6. Make it playable: `entity_place` spawn(s) on the ground, triggers at goals, props. `lighting_set` for the mood.
7. Look and fix: `render_views` around the main areas, `world_loose_pieces` for floating bits.
8. Prove it: `world_check` the key facts (door openings empty, spawn standable), then `test_save` them.
9. `history_checkpoint {"name": "<level-name>-v1"}`, then `pin_add {"text": "Built: ...", "pos": [x, y, z], "capture": true}` so the person sees the result."#,
    ),
    (
        "fix_pins",
        "The owner left pins in the editor: see each one, fix it, reply and resolve.",
        &[("world", "World to work on (default: the open world)", false)],
        r#"Fix the open pins on {world}.

1. `world_open {"name": "{world}"}` if it is not open, then `pin_list {}` (open pins with what is around each; `{"all_worlds": true}` lists every world's).
2. `pin_show {}`: one picture with every open pin marked, to see them in place.
3. For each pin, oldest first: `pin_view {"id": N}` (the owner's own view plus a close-up); read its reply thread.
4. Make the change (`edit`, `entity_update`, `script_write`, `lighting_set`, ...). Check it: `world_check` or `edit_preview` for a before/after picture.
5. `pin_resolve {"id": N, "reply": "what you changed"}`. Not sure what the owner meant? `pin_reply {"id": N, "text": "your question"}` and leave it open.
6. When done: `world_changes {}` to summarise what changed, and `test_run {}` so nothing broke."#,
    ),
    (
        "playtest",
        "Playtest a world with bot players, find what breaks, and save it as a repeatable test.",
        &[("world", "World to play", true)],
        r#"Playtest {world}.

1. `world_open {"name": "{world}"}`, then `world_describe {}`: fix its notes first (no spawn, spawn in the air, triggers nothing listens to).
2. `script_check {}`: fix script problems before playing.
3. `play_start {"world": "{world}", "bots": ["ana"]}`.
4. `play_step {"ticks": 300, "inputs": [{"bot": "ana", "toward": [x, y, z]}], "until": {...}}` toward each goal; 30 ticks per second.
5. Watch: `play_events {}` (triggers, script log, errors), `play_state {}`, `play_view {"bot": "ana"}`; film a moment with `play_record`.
6. Check: `play_expect {"expect": [...]}` (events, positions, no script errors, HUD, messages).
7. Works? Save the run: `play_test_save {...}`; `play_test_run {}` reruns every play test. Then `play_stop {}`.
8. Broken? `pin_add {"text": "what went wrong", "pos": [...], "tags": ["bug"], "capture": true}` where it happened, fix, play again."#,
    ),
    (
        "make_game",
        "Make a whole small game from a genre and an idea: design, levels, rules, juice, tests.",
        &[
            ("genre", "Genre, e.g. \"platformer\", \"co-op puzzle\", \"arena shooter\"", true),
            ("idea", "The idea in a sentence", true),
        ],
        r#"Make a {genre} game: {idea}

1. Orient: `project_overview {}`; new game: `project_create {"path": "<short-name>", "description": "{idea}"}`. Read the resource voxel://guide once, and `script_reference {}`.
2. Design first, as data: `design_get {}` for an example, then `design_save {"design": {...}}` with the core loop, win and lose, each level's contents and pacing targets. Tell the person in a pin: `pin_add {"text": "Design: ...", "pos": [0, 0, 0], "tags": ["design"]}`. Keep the first version tiny: one level, one goal.
3. Level: follow `recipe {"name": "build_level"}` (spawn, goal trigger, a few obstacles).
4. Rules: `script_write` behaviours (a script that returns a table; name it in an entity's `script` field), `script_check {}` until clean. Score, timers, win/lose via game.* calls.
5. Screens: `glass_language {}`, then a HUD and a menu from the nearest ready ones (`glass_save {"name": "hud", "from": "adventure_hud", "look": "ember"}`), one look for the whole game; put right what its notes call `bad` and see them with `glass_preview`.
6. Characters: `rig_get {"name": "player"}` as a start, `rig_save`, `clip_save`; enemies walk with nav (`nav_path`, `nav_map`) and scripts.
7. Juice: `flare_write` (impacts, auras, sword trails, beams; `flare_language` first), `effect_save` (sparks, smoke), sounds (`sound_list`, `game.sound`; make missing ones with `sound_design`), music (`music_compose`), `lighting_set`, a `cutscene_save` intro. Preview each (`effect_preview`, `cutscene_preview`, `sound_preview`).
8. Test: play it once from the first screen to the ending in one go, without cheats, and `play_press {}` on every screen; `game_check {"remember": true, ...}` until it passes, then `playtest_report {"pin": true}` and fix its problems (slow start, dull stretches, too hard for novices) until the overall score is 80 or more; follow `recipe {"name": "playtest"}` for hands-on play; keep `test_save` and `play_test_save` tests and run `test_run` + `play_test_run` after each change.
9. Done when `design_check {}` says complete: fix its `next` line until then, and go through the guide's "Before you call a game finished".
10. Show: `render_views`, `play_record`, and `pin_add {"capture": true, ...}` with what to try. Then add the next level or mechanic (design_save it first)."#,
    ),
];

fn recipe_text(name: &str, args: &Map<String, Value>) -> Result<(String, String), ApiError> {
    let Some((_, about, params, steps)) = RECIPES.iter().find(|r| r.0 == name) else {
        return Err(ApiError::new(ErrorCode::NotFound, format!("no recipe '{name}'"))
            .with_field("name")
            .with_hint(format!("recipes: {}", RECIPES.iter().map(|r| r.0).collect::<Vec<_>>().join(", "))));
    };
    let mut text = steps.to_string();
    for (p, _, required) in *params {
        let v = match args.get(*p) {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(v) if !v.is_null() && !v.is_string() => v.to_string(),
            _ if *required => {
                return Err(ApiError::invalid(*p, format!("recipe '{name}' needs '{p}'")));
            }
            _ => "the open world".to_string(),
        };
        text = text.replace(&format!("{{{p}}}"), &v);
    }
    // An optional world left out: drop the world_open call's name.
    text = text.replace("{\"name\": \"the open world\"}", "{\"name\": \"<world>\"}");
    Ok((about.to_string(), text))
}

/// MCP prompts made from the recipes.
pub(crate) fn prompt_list() -> Vec<rmcp::model::Prompt> {
    use rmcp::model::{Prompt, PromptArgument};
    RECIPES
        .iter()
        .map(|(name, about, params, _)| {
            Prompt::new(
                *name,
                Some(*about),
                Some(
                    params
                        .iter()
                        .map(|(p, d, req)| PromptArgument::new(*p).with_description(*d).with_required(*req))
                        .collect(),
                ),
            )
        })
        .collect()
}

pub(crate) fn prompt_get(name: &str, args: Option<&Map<String, Value>>) -> Result<rmcp::model::GetPromptResult, rmcp::ErrorData> {
    use rmcp::model::{GetPromptResult, PromptMessage, Role};
    let empty = Map::new();
    let (about, text) = recipe_text(name, args.unwrap_or(&empty)).map_err(|e| rmcp::ErrorData::invalid_params(e.to_string(), None))?;
    Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]).with_description(about))
}

// ------------------------------------------------------------------ inputs

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ToolHelpArgs {
    /// What you want to do, in plain words ("make a door that opens",
    /// "pin a comment"): the most relevant tools, guide sections and recipe.
    #[serde(default)]
    pub task: Option<String>,
    /// A tool name: its full description, inputs and an example call.
    #[serde(default)]
    pub tool: Option<String>,
    /// A group id from the index ("pins", "render", ...): its tools, one
    /// line each.
    #[serde(default)]
    pub group: Option<String>,
    /// A kind of game ("platformer", "arena", "rpg", "sandbox",
    /// "collect"): the dozen or so tools to start with for it, in the
    /// order you will need them, and the guide sections to read.
    #[serde(default)]
    pub game: Option<String>,
}

/// Start-here sets: a kind of game, other words for it, what it is, its
/// tools in the order they are needed, and the guide sections to read.
pub type StarterSet = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

pub const STARTER_SETS: &[StarterSet] = &[
    (
        "platformer",
        &["parkour", "obstacle", "jump", "course", "race"],
        "Jump and run to a goal: platforms, gaps, moving platforms, a finish line.",
        &[
            "template_list",
            "template_apply",
            "world_describe",
            "edit",
            "entity_place",
            "kit_list",
            "script_write",
            "script_check",
            "play_start",
            "play_step",
            "play_observe",
            "game_check",
            "playtest_report",
        ],
        &[
            "Game kit: ready-made behaviours and templates",
            "Making it a game",
            "Is the game OK? game_check",
        ],
    ),
    (
        "arena",
        &["shooter", "combat", "fight", "waves", "enemies"],
        "Fight enemies or waves with weapons: health, damage, projectiles, a win when all are beaten.",
        &[
            "template_apply",
            "kit_list",
            "kit_get",
            "entity_place",
            "script_write",
            "script_check",
            "nav_map",
            "play_start",
            "play_step",
            "play_aim",
            "play_intent",
            "game_check",
            "playtest_report",
        ],
        &[
            "Combat and NPCs",
            "Game kit: ready-made behaviours and templates",
            "Playing a game as an AI (no graphics)",
        ],
    ),
    (
        "rpg",
        &["quest", "story", "adventure", "village", "npc", "dialogue"],
        "Talk to characters and do quests: dialogue, quests, items, saved progress.",
        &[
            "template_apply",
            "entity_place",
            "dialogue_save",
            "dialogue_check",
            "quest_save",
            "quest_check",
            "npc_ai_save",
            "glass_save",
            "script_write",
            "play_start",
            "play_step",
            "play_restart",
            "game_check",
        ],
        &[
            "Dialogue and player data",
            "Quests and inventory",
            "Characters that answer in their own words (on a budget)",
        ],
    ),
    (
        "sandbox",
        &["mining", "building", "survival", "craft", "dig", "minecraft", "voxel"],
        "Players dig, build and change the world, and the world is kept between sessions.",
        &[
            "world_create",
            "world_settings",
            "material_list",
            "prefab_list",
            "script_reference",
            "script_write",
            "script_check",
            "glass_language",
            "glass_save",
            "glass_preview",
            "play_start",
            "play_step",
            "play_restart",
            "play_observe",
            "game_check",
        ],
        &[
            "Games that change their world (mining, building)",
            "Game screens written in Glass",
            "Playtesting with bots",
        ],
    ),
    (
        "collect",
        &["coins", "hunt", "pickup", "treasure", "explore"],
        "Find and pick up things around a level against the clock.",
        &[
            "template_apply",
            "world_describe",
            "world_text_map",
            "entity_place",
            "kit_list",
            "script_write",
            "play_start",
            "play_intent",
            "game_check",
            "playtest_report",
        ],
        &[
            "Game kit: ready-made behaviours and templates",
            "Making it a game",
            "Is it fun? playtest_report",
        ],
    ),
];

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RecipeArgs {
    /// Recipe name; leave out to list them.
    #[serde(default)]
    pub name: Option<String>,
    /// The recipe's arguments, e.g. {"idea": "a harbour town"}.
    #[serde(default)]
    pub args: Map<String, Value>,
}

// ----------------------------------------------------------------- outputs

#[derive(Debug, Serialize, JsonSchema)]
pub struct GroupLine {
    pub id: String,
    pub title: String,
    pub about: String,
    pub tools: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ToolLine {
    pub name: String,
    pub group: String,
    /// First sentence of its description.
    pub about: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GuideSection {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct InputLine {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ToolDetail {
    pub name: String,
    pub group: String,
    pub description: String,
    pub read_only: bool,
    pub destructive: bool,
    pub inputs: Vec<InputLine>,
    /// What the types named in `inputs` hold, by name: one line per
    /// setting, or per way to fill it in ("op = stamp: prefab, at, ...").
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, Vec<String>>,
    /// A call to start from (from the description's example when it has
    /// one, otherwise the required inputs with placeholders).
    pub example: Value,
    /// Other tools in the same group.
    pub related: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ToolHelp {
    /// "index", "group", "task" or "tool".
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tools: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupLine>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolDetail>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guide: Vec<GuideSection>,
    /// Recipes that fit the task (see the recipe tool).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recipes: Vec<String>,
    pub next: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RecipeLine {
    pub name: String,
    pub about: String,
    /// Arguments; a trailing `?` marks an optional one.
    pub args: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Recipe {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recipes: Vec<RecipeLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayTestBrief {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BenchBrief {
    pub file: String,
    pub created_utc: String,
    pub preset: String,
    pub machine: String,
    pub cpu_frame_p95_ms: Option<f64>,
    pub fails: usize,
    pub warns: usize,
    /// Saved results in all.
    pub results: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptHealth {
    pub scripts: usize,
    pub errors: usize,
    pub warnings: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectOverview {
    /// The open project; null when none is open (see `projects`).
    pub project: Option<ProjectFacts>,
    /// Projects in the server's projects folder (when none is open).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    /// Saved play tests (tests/play/). Results are not stored: run
    /// play_test_run (and test_run for level tests) to get them.
    pub play_tests: Vec<PlayTestBrief>,
    pub scripts: Option<ScriptHealth>,
    /// The newest engine benchmark result on this machine.
    pub bench: Option<BenchBrief>,
    /// Problems worth fixing: broken references and files, script errors.
    pub warnings: Vec<String>,
    /// Calls to make next.
    pub next: Vec<String>,
}

const MAX_WORLDS: usize = 24;
const MAX_TESTS: usize = 20;
const MAX_WARNINGS: usize = 14;

impl VoxelServer {
    fn help_index(&self, tools: &[Tool]) -> ToolHelp {
        let mut by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for t in tools {
            by.entry(group_of(&t.name)).or_default().push(t.name.to_string());
        }
        let mut groups: Vec<GroupLine> = GROUPS
            .iter()
            .map(|(id, title, about, _)| GroupLine {
                id: id.to_string(),
                title: title.to_string(),
                about: about.to_string(),
                tools: by.remove(id).unwrap_or_default(),
            })
            .collect();
        if let Some(rest) = by.remove("other") {
            groups.push(GroupLine {
                id: "other".into(),
                title: "Other".into(),
                about: "Tools not in a group yet.".into(),
                tools: rest,
            });
        }
        ToolHelp {
            mode: "index".into(),
            total_tools: Some(tools.len()),
            groups,
            tools: vec![],
            tool: None,
            guide: vec![],
            recipes: vec![],
            next: vec![
                "tool_help {\"task\": \"what you want to do\"}".into(),
                "tool_help {\"tool\": \"<name>\"} for inputs and an example".into(),
                "tool_help {\"group\": \"<id>\"} for one line per tool".into(),
                format!(
                    "tool_help {{\"game\": \"<kind>\"}}: the tools to start with for a kind of game ({})",
                    STARTER_SETS.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
                ),
                "recipe {} for step-by-step workflows".into(),
            ],
        }
    }

    /// The start-here set of a kind of game (or of a word for it).
    fn help_game(&self, tools: &[Tool], g: &str) -> Result<ToolHelp, ApiError> {
        let low = g.to_lowercase();
        let set = STARTER_SETS
            .iter()
            .find(|s| s.0 == low)
            .or_else(|| {
                STARTER_SETS
                    .iter()
                    .find(|s| s.1.iter().any(|w| low.split(|c: char| !c.is_alphanumeric()).any(|x| x == *w)))
            })
            .ok_or_else(|| {
                ApiError::invalid("game", format!("no start-here set for '{g}'")).with_hint(format!(
                    "kinds: {}; or tool_help {{\"task\": \"...\"}} in your own words",
                    STARTER_SETS.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
                ))
            })?;
        let lines = set
            .3
            .iter()
            .filter_map(|n| tools.iter().find(|t| t.name == *n))
            .map(|t| ToolLine {
                name: t.name.to_string(),
                group: group_of(&t.name).into(),
                about: first_sentence(t.description.as_deref().unwrap_or(""), 160),
            })
            .collect();
        let secs = guide_sections();
        let guide = set
            .4
            .iter()
            .filter_map(|title| secs.iter().find(|(t, _)| t == title))
            .map(|(t, b)| GuideSection {
                title: t.to_string(),
                text: cut_lines(b, 1400),
            })
            .collect();
        Ok(ToolHelp {
            mode: "game".into(),
            total_tools: None,
            groups: vec![],
            tools: lines,
            tool: None,
            guide,
            recipes: vec!["make_game".into()],
            next: vec![
                format!("{}: {}", set.0, set.2),
                "recipe {\"name\": \"make_game\", \"args\": {...}} for the steps".into(),
                "tool_help {\"tool\": \"<name>\"} for inputs and an example".into(),
            ],
        })
    }

    fn help_group(&self, tools: &[Tool], g: &str) -> Result<ToolHelp, ApiError> {
        if g != "other" && !GROUPS.iter().any(|x| x.0 == g) {
            return Err(ApiError::invalid("group", format!("no group '{g}'"))
                .with_hint(format!("groups: {}", GROUPS.iter().map(|x| x.0).collect::<Vec<_>>().join(", "))));
        }
        let lines = tools
            .iter()
            .filter(|t| group_of(&t.name) == g)
            .map(|t| ToolLine {
                name: t.name.to_string(),
                group: g.into(),
                about: first_sentence(t.description.as_deref().unwrap_or(""), 160),
            })
            .collect();
        Ok(ToolHelp {
            mode: "group".into(),
            total_tools: None,
            groups: vec![],
            tools: lines,
            tool: None,
            guide: vec![],
            recipes: vec![],
            next: vec!["tool_help {\"tool\": \"<name>\"} for inputs and an example".into()],
        })
    }

    fn help_task(&self, tools: &[Tool], task: &str) -> Result<ToolHelp, ApiError> {
        let q = Query::new(task);
        if q.terms.is_empty() {
            return Err(ApiError::invalid("task", "say what you want to do in a few words").with_hint("e.g. {\"task\": \"pin a comment\"}"));
        }
        let mut scored: Vec<(u32, &Tool)> = tools
            .iter()
            .map(|t| (q.score_tool(&t.name, t.description.as_deref().unwrap_or("")), t))
            .filter(|(s, _)| *s > 0)
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        let lines: Vec<ToolLine> = scored
            .iter()
            .take(8)
            .map(|(_, t)| ToolLine {
                name: t.name.to_string(),
                group: group_of(&t.name).into(),
                about: first_sentence(t.description.as_deref().unwrap_or(""), 160),
            })
            .collect();
        let mut secs: Vec<(u32, &str, &str)> = guide_sections()
            .into_iter()
            .map(|(t, b)| (q.score_text(t, b), t, b))
            .filter(|(s, _, _)| *s >= 4)
            .collect();
        secs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        let guide = secs
            .iter()
            .take(2)
            .map(|(_, t, b)| GuideSection {
                title: t.to_string(),
                text: cut_lines(b, 1400),
            })
            .collect();
        let mut recipes: Vec<(u32, &str)> = RECIPES
            .iter()
            .map(|(n, about, _, _)| (q.score_text(&n.replace('_', " "), about), *n))
            .filter(|(s, _)| *s >= 4)
            .collect();
        recipes.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        let mut next: Vec<String> = lines
            .first()
            .map(|l| format!("tool_help {{\"tool\": \"{}\"}}", l.name))
            .into_iter()
            .collect();
        if lines.is_empty() {
            next.push("tool_help {} for the index of tool groups".into());
        }
        Ok(ToolHelp {
            mode: "task".into(),
            total_tools: None,
            groups: vec![],
            tools: lines,
            tool: None,
            guide,
            recipes: recipes.into_iter().take(2).map(|r| r.1.to_string()).collect(),
            next,
        })
    }

    /// The message for a call whose arguments do not fit the tool's inputs
    /// (`raw` is the parser's own words, like "missing field `points`"):
    /// what is wrong in plain words, the inputs it needs and a call to copy.
    pub(crate) fn bad_arguments_text(&self, name: &str, raw: &str) -> String {
        let what = raw.trim_start_matches("failed to deserialize parameters:").trim();
        let mut text = format!("The arguments for {name} do not fit its inputs: {what}.");
        if let Ok(help) = self.help_tool(&self.tool_list(), name)
            && let Some(t) = help.tool
        {
            let required: Vec<&str> = t.inputs.iter().filter(|i| i.required).map(|i| i.name.as_str()).collect();
            if !required.is_empty() {
                text.push_str(&format!(" Required: {}.", required.join(", ")));
            }
            text.push_str(&format!(" A call to start from: {name} {}.", t.example));
        }
        text.push_str(&format!(" tool_help {{\"tool\": \"{name}\"}} explains every input."));
        text
    }

    fn help_tool(&self, tools: &[Tool], name: &str) -> Result<ToolHelp, ApiError> {
        let Some(t) = tools.iter().find(|t| t.name == name) else {
            let q = Query::new(&name.replace('_', " "));
            let mut near: Vec<(u32, &str)> = tools
                .iter()
                .map(|t| (q.score_tool(&t.name, ""), t.name.as_ref()))
                .filter(|x| x.0 > 0)
                .collect();
            near.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
            let near: Vec<&str> = near.into_iter().take(6).map(|x| x.1).collect();
            return Err(ApiError::new(ErrorCode::NotFound, format!("no tool '{name}'"))
                .with_field("tool")
                .with_hint(if near.is_empty() {
                    "tool_help {} lists every tool by group".to_string()
                } else {
                    format!("did you mean: {}", near.join(", "))
                }));
        };
        let schema = Value::Object((*t.input_schema).clone());
        let required: BTreeSet<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut inputs = Vec::new();
        let mut synth = Map::new();
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (k, v) in props {
                let req = required.contains(k.as_str());
                inputs.push(InputLine {
                    name: k.clone(),
                    kind: type_of(v),
                    required: req,
                    about: first_sentence(v.get("description").and_then(Value::as_str).unwrap_or(""), 200),
                });
                if req {
                    synth.insert(k.clone(), placeholder(k, v, &schema));
                }
            }
        }
        inputs.sort_by(|a, b| b.required.cmp(&a.required).then_with(|| a.name.cmp(&b.name)));
        let description = t.description.as_deref().unwrap_or("").to_string();
        let group = group_of(&t.name);
        let related = tools
            .iter()
            .filter(|x| x.name != t.name && group_of(&x.name) == group)
            .map(|x| x.name.to_string())
            .collect();
        let ann = t.annotations.as_ref();
        Ok(ToolHelp {
            mode: "tool".into(),
            total_tools: None,
            groups: vec![],
            tools: vec![],
            tool: Some(ToolDetail {
                name: t.name.to_string(),
                group: group.into(),
                example: example_in(&description).unwrap_or(Value::Object(synth)),
                description,
                read_only: ann.and_then(|a| a.read_only_hint).unwrap_or(false),
                destructive: ann.and_then(|a| a.destructive_hint).unwrap_or(false) && !ann.and_then(|a| a.read_only_hint).unwrap_or(false),
                inputs,
                types: types_in(&schema),
                related,
            }),
            guide: vec![],
            recipes: vec![],
            next: vec![],
        })
    }
}

fn overview_next(o: &ProjectOverview) -> Vec<String> {
    let mut next = Vec::new();
    let Some(p) = &o.project else {
        if o.projects.is_empty() {
            next.push("project_create {\"path\": \"my-game\", \"description\": \"...\"}".into());
        } else {
            next.push(format!("project_open {{\"path\": \"{}\"}}", o.projects[0]));
        }
        next.push("tool_help {} to see what the tools do".into());
        return next;
    };
    match (&p.open_world, p.worlds.iter().find(|w| !w.workshop)) {
        (Some(_), _) => next.push("world_describe {} for the open world".into()),
        (None, Some(w)) => next.push(format!("world_open {{\"name\": \"{}\"}}", w.name)),
        (None, None) => next.push("world_create {\"name\": \"level-1\", \"generator\": \"flat\"}".into()),
    }
    if p.pins.open > 0 {
        next.push(format!(
            "pin_list {{\"all_worlds\": true}} ({} open pins: the owner's notes say what to work on)",
            p.pins.open
        ));
    }
    if !o.warnings.is_empty() {
        if o.scripts.as_ref().is_some_and(|s| s.errors > 0) {
            next.push("script_check {} to see every script problem".into());
        } else {
            next.push("fix the warnings above (project_validate checks files)".into());
        }
    }
    if !p.tests.is_empty() || !o.play_tests.is_empty() {
        next.push("test_run {} and play_test_run {} for current results".into());
    }
    next.push("tool_help {\"task\": \"...\"} to find tools; recipe {} for workflows".into());
    next
}

#[tool_router(router = onboard_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Start here: the whole project in one call (under 6 KB, deterministic). Worlds (generator, ops, content size in metres, entity count, journal entries, last change, checkpoints), asset counts by kind (prefabs, materials, scripts, cutscenes, effects, rigs, sounds, graphs), saved level tests and play tests, open pins across worlds (count and 5 newest), script health, the newest benchmark, warnings (script errors, references to missing scripts, prefabs, rigs or worlds, broken files) and `next` calls. With no project open it lists the projects. Then world_describe for one world. Example: {}.",
        annotations(read_only_hint = true)
    )]
    async fn project_overview(&self, ct: CancellationToken) -> Result<Json<ProjectOverview>, ToolError> {
        let bench = {
            let (count, newest) = self.jobs().newest_summary();
            newest.map(|s| BenchBrief {
                file: s.file,
                created_utc: s.created_utc,
                preset: s.preset,
                machine: s.machine,
                cpu_frame_p95_ms: s.cpu_frame_p95_ms,
                fails: s.fails,
                warns: s.warns,
                results: count,
            })
        };
        let Json(mut o) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                let Ok(root) = s.project_root() else {
                    let mut projects = Vec::new();
                    if let Some(r) = s.projects_root()
                        && let Ok(rd) = std::fs::read_dir(&r)
                    {
                        for e in rd.flatten() {
                            if e.path().join("voxel.project.toml").exists() {
                                projects.push(e.file_name().to_string_lossy().into_owned());
                            }
                        }
                    }
                    projects.sort();
                    projects.truncate(40);
                    return Ok(ProjectOverview {
                        project: None,
                        projects,
                        play_tests: vec![],
                        scripts: None,
                        bench: None,
                        warnings: vec![],
                        next: vec![],
                    });
                };
                let mut facts = s.project_facts()?;
                let mut warnings = std::mem::take(&mut facts.warnings);
                let world_names: BTreeSet<String> = facts.worlds.iter().map(|w| w.name.clone()).collect();
                // Play tests: their world, read from the file.
                let mut play_tests = Vec::new();
                for n in crate::play::play_test_names(&root) {
                    let world = crate::play::play_test_path(&root, &n)
                        .ok()
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                        .and_then(|v| v.get("world").and_then(Value::as_str).map(str::to_string));
                    if let Some(w) = &world
                        && !world_names.contains(w)
                    {
                        warnings.push(format!("play test '{n}' runs on world '{w}', which does not exist"));
                    }
                    play_tests.push(PlayTestBrief { name: n, world });
                }
                // Scripts.
                let scripts = match voxel_script::load_dir(&root) {
                    Ok(list) => {
                        let problems = voxel_script::check(&list);
                        let errors = problems.iter().filter(|p| p.severity == "error").count();
                        let mut seen = BTreeSet::new();
                        for p in &problems {
                            if p.severity == "error" && seen.insert(p.script.clone()) {
                                let line = p.line.map(|l| format!(" line {l}")).unwrap_or_default();
                                warnings.push(format!("script '{}'{line}: {}", p.script, cut(&p.message, 120)));
                            }
                        }
                        Some(ScriptHealth {
                            scripts: list.len(),
                            errors,
                            warnings: problems.len() - errors,
                        })
                    }
                    Err(e) => {
                        warnings.push(format!("scripts do not load: {}", cut(&e.to_string(), 160)));
                        None
                    }
                };
                // Keep the answer small.
                if facts.worlds.len() > MAX_WORLDS {
                    let more = facts.worlds.len() - MAX_WORLDS;
                    facts
                        .worlds
                        .sort_by_key(|w| (!w.open, !w.default, std::cmp::Reverse(w.journal_entries)));
                    facts.worlds.truncate(MAX_WORLDS);
                    facts.worlds.sort_by(|a, b| a.name.cmp(&b.name));
                    warnings.push(format!("{more} more worlds not listed (world_list shows all)"));
                }
                if facts.tests.len() > MAX_TESTS {
                    let more = facts.tests.len() - MAX_TESTS;
                    facts.tests.truncate(MAX_TESTS);
                    warnings.push(format!("{more} more level tests not listed (test_list shows all)"));
                }
                if play_tests.len() > MAX_TESTS {
                    let more = play_tests.len() - MAX_TESTS;
                    play_tests.truncate(MAX_TESTS);
                    warnings.push(format!("{more} more play tests not listed (play_test_list shows all)"));
                }
                if warnings.len() > MAX_WARNINGS {
                    let more = warnings.len() - MAX_WARNINGS + 1;
                    warnings.truncate(MAX_WARNINGS - 1);
                    warnings.push(format!("{more} more warnings (script_check, project_validate show them)"));
                }
                Ok(ProjectOverview {
                    project: Some(facts),
                    projects: vec![],
                    play_tests,
                    scripts,
                    bench: None,
                    warnings,
                    next: vec![],
                })
            })
            .await?;
        o.bench = bench;
        o.next = overview_next(&o);
        Ok(Json(o))
    }

    #[tool(
        description = "Find the right tool. No arguments: the index of tool groups (start, inspect, author, assets, render, test, play, script, nav, audio, effects, cutscenes, lighting, pins, team, jobs), one line each with their tool names. `task`: plain words for what you want (\"make a door that opens\", \"pin a comment\") -> the most relevant tools, guide sections and recipes. `tool`: one tool's full description, inputs (type, required, meaning) and an example call. `group`: one line per tool in that group. `game`: a kind of game (platformer, arena, rpg, sandbox, collect) -> the dozen tools to start with, in order, and the guide sections to read. Built from the live tool list, so it is always current. Example: {\"task\": \"film a bot walking through the level\"}.",
        annotations(read_only_hint = true)
    )]
    async fn tool_help(&self, Parameters(a): Parameters<ToolHelpArgs>) -> Result<Json<ToolHelp>, ToolError> {
        let tools = self.tool_list();
        let r = if let Some(t) = a.tool.as_deref().filter(|s| !s.trim().is_empty()) {
            self.help_tool(&tools, t.trim())
        } else if let Some(task) = a.task.as_deref().filter(|s| !s.trim().is_empty()) {
            self.help_task(&tools, task)
        } else if let Some(g) = a.group.as_deref().filter(|s| !s.trim().is_empty()) {
            self.help_group(&tools, g.trim())
        } else if let Some(g) = a.game.as_deref().filter(|s| !s.trim().is_empty()) {
            self.help_game(&tools, g.trim())
        } else {
            Ok(self.help_index(&tools))
        };
        r.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "Step-by-step workflows using the real tool names (the same text the server offers as MCP prompts). No name: the list of recipes (build_level, fix_pins, playtest, make_game) with their arguments. With name and args: the steps to follow. Example: {\"name\": \"build_level\", \"args\": {\"idea\": \"a harbour town with a lighthouse\"}}.",
        annotations(read_only_hint = true)
    )]
    async fn recipe(&self, Parameters(a): Parameters<RecipeArgs>) -> Result<Json<Recipe>, ToolError> {
        match a.name.as_deref().filter(|s| !s.trim().is_empty()) {
            None => Ok(Json(Recipe {
                recipes: RECIPES
                    .iter()
                    .map(|(n, about, params, _)| RecipeLine {
                        name: n.to_string(),
                        about: about.to_string(),
                        args: params
                            .iter()
                            .map(|(p, _, req)| if *req { p.to_string() } else { format!("{p}?") })
                            .collect(),
                    })
                    .collect(),
                name: None,
                steps: None,
            })),
            Some(n) => {
                let (_, steps) = recipe_text(n.trim(), &a.args).map_err(ToolError)?;
                Ok(Json(Recipe {
                    recipes: vec![],
                    name: Some(n.trim().to_string()),
                    steps: Some(steps),
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_resolve_exact_before_prefix() {
        assert_eq!(group_of("world_describe"), "inspect");
        assert_eq!(group_of("world_check"), "test");
        assert_eq!(group_of("world_create"), "author");
        assert_eq!(group_of("play_test_run"), "test");
        assert_eq!(group_of("play_step"), "play");
        assert_eq!(group_of("material_preview"), "render");
        assert_eq!(group_of("material_define"), "assets");
        assert_eq!(group_of("zzz"), "other");
        // Families other branches add.
        assert_eq!(group_of("game_check_all"), "test");
        assert_eq!(group_of("world_diff"), "inspect");
        assert_eq!(group_of("world_restore"), "author");
        assert_eq!(group_of("checkpoint_list"), "author");
        assert_eq!(group_of("revert"), "author");
        assert_eq!(group_of("project_snapshot_save"), "start");
        assert_eq!(group_of("script_lint"), "script");
    }

    #[test]
    fn placeholders_have_the_right_shape() {
        let schema = json!({
            "$defs": {"Cam": {"type": "object", "properties": {"position": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}, "fov": {"type": ["number", "null"]}}, "required": ["position"]}},
            "properties": {
                "camera": {"$ref": "#/$defs/Cam"},
                "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}}
            }
        });
        let p = &schema["properties"];
        assert_eq!(placeholder("camera", &p["camera"], &schema), json!({"position": [0, 0, 0]}));
        assert_eq!(placeholder("points", &p["points"], &schema), json!([[0, 0]]));
    }

    #[test]
    fn examples_are_found_in_descriptions() {
        let d = r#"Do a thing. Example: {"a":{"b":"}"},"c":[1]} or {"x":1}."#;
        assert_eq!(example_in(d), Some(json!({"a":{"b":"}"},"c":[1]})));
        assert_eq!(example_in("no example"), None);
    }

    #[test]
    fn recipes_fill_their_arguments() {
        let mut m = Map::new();
        m.insert("world".into(), json!("arena"));
        let (_, t) = recipe_text("playtest", &m).unwrap();
        assert!(t.contains("\"arena\"") && !t.contains("{world}"));
        assert!(recipe_text("playtest", &Map::new()).is_err());
        let (_, t) = recipe_text("fix_pins", &Map::new()).unwrap();
        assert!(!t.contains("{world}"));
        assert!(recipe_text("nope", &Map::new()).is_err());
    }
}
