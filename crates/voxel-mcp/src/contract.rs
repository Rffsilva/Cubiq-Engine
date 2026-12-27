//! What games rely on, written down so that taking any of it away shows.
//!
//! A game made with one version of the engine has to keep working on the
//! next. [`Contract::now`] lists what a game's files, scripts and saves,
//! and the agents that make it, count on:
//!
//! - the files of a project and of players' saves: every field, what it
//!   takes, whether it is needed and what it is when left out;
//! - scripts: every `game.*` function and its arguments, the events, the
//!   methods of behaviours, and what the kit offers;
//! - built-in things games name: materials, sounds, effects, library
//!   items, movements, looks, screens, textures, world generators;
//! - the MCP tools and their arguments.
//!
//! `compat/contract.json` holds the list as of the last release, and
//! [`Contract::broken_by`] says what a newer engine took away. Adding is
//! always fine. It cannot see what a thing *does*: that is what playing
//! older games is for (`scripts/old-games.sh`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tools::{ServerOptions, VoxelServer};

/// One place in a file or in a tool's arguments, and what may stand there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    /// JSON types it takes; empty: anything.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub takes: BTreeSet<String>,
    /// The words or numbers it takes, when only certain ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_of: Option<BTreeSet<String>>,
    /// It cannot be left out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// What it is when left out (files only: a changed default changes
    /// every game that left it out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

/// Field by path: `.shape<kind=box>.min[]`.
pub type Fields = BTreeMap<String, Field>;

/// Everything games rely on, for one version of the engine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    /// The engine version it was written for.
    pub engine: String,
    /// Format numbers of files, by file. A file of an older format must
    /// still open, so the number may only grow.
    pub formats: BTreeMap<String, u32>,
    pub files: BTreeMap<String, Fields>,
    /// `game.*` functions and their arguments ("pos: position", a `?`
    /// after the name when it may be left out); null: any number of them.
    pub script_functions: BTreeMap<String, Option<Vec<String>>>,
    /// Built-in names by kind. The number is the id saved in worlds, for
    /// things that have one.
    pub names: BTreeMap<String, BTreeMap<String, Option<u32>>>,
    pub tools: BTreeMap<String, Fields>,
}

/// A break someone decided to make, and why (`compat/allowed.toml`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allowed {
    /// The line the check prints, word for word.
    pub change: String,
    /// Why, and what games should do instead.
    pub why: String,
}

/// `compat/allowed.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedFile {
    #[serde(default)]
    pub allow: Vec<Allowed>,
}

impl AllowedFile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let f: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        match f.allow.iter().find(|a| a.why.trim().is_empty()) {
            Some(a) => Err(format!("'{}' has no reason: write in `why` what games should do instead", a.change)),
            None => Ok(f),
        }
    }
}

// ------------------------------------------------------------ reading schemas

/// The fields a JSON Schema describes. `defaults`: note them too.
fn fields(schema: &Value, defaults: bool) -> Fields {
    let mut out = Fields::new();
    Walk { root: schema, defaults }.at(schema, "", &mut Vec::new(), &mut out);
    out
}

struct Walk<'a> {
    root: &'a Value,
    defaults: bool,
}

fn word(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

/// The one value a property can have (a tag like `"op": "fill"`).
fn only_value(schema: &Value) -> Option<String> {
    if let Some(c) = schema.get("const") {
        return Some(word(c));
    }
    match schema.get("enum")?.as_array()?.as_slice() {
        [one] => Some(word(one)),
        _ => None,
    }
}

impl<'a> Walk<'a> {
    fn resolve(&self, name: &str) -> Option<&'a Value> {
        self.root.pointer(name.strip_prefix('#')?)
    }

    fn at(&self, s: &'a Value, path: &str, inside: &mut Vec<&'a str>, out: &mut Fields) {
        let mut here = Field::default();
        let mut limited = false;
        if let Some(t) = s.get("type") {
            limited = true;
            match t {
                Value::Array(a) => here.takes.extend(a.iter().map(word)),
                t => {
                    here.takes.insert(word(t));
                }
            }
        }
        if let Some(c) = s.get("const") {
            here.one_of = Some(BTreeSet::from([word(c)]));
        } else if let Some(e) = s.get("enum").and_then(Value::as_array) {
            here.one_of = Some(e.iter().map(word).collect());
        }
        if here.one_of.is_some() && !limited {
            limited = true;
            here.takes.insert("string".into());
        }
        here.min = s.get("minimum").and_then(Value::as_f64);
        here.max = s.get("maximum").and_then(Value::as_f64);
        if self.defaults {
            here.default = s.get("default").filter(|d| !d.is_null()).cloned();
        }

        // What it refers to, and what it combines, all at this same place.
        let mut same: Vec<Fields> = Vec::new();
        if let Some(r) = s.get("$ref").and_then(Value::as_str) {
            limited = true;
            if inside.contains(&r) {
                // A tree (a node holding nodes): described once, above.
                here.takes.insert("object".into());
            } else if let Some(to) = self.resolve(r) {
                inside.push(r);
                let mut f = Fields::new();
                self.at(to, path, inside, &mut f);
                inside.pop();
                same.push(f);
            }
        }
        for part in s.get("allOf").and_then(Value::as_array).into_iter().flatten() {
            limited = true;
            let mut f = Fields::new();
            self.at(part, path, inside, &mut f);
            same.push(f);
        }
        let choices: Vec<&'a Value> = ["anyOf", "oneOf"]
            .iter()
            .filter_map(|k| s.get(k).and_then(Value::as_array))
            .flatten()
            .collect();
        if !choices.is_empty() {
            limited = true;
            same.push(self.choices(&choices, path, inside));
        }

        for (k, p) in s.get("properties").and_then(Value::as_object).into_iter().flatten() {
            self.at(p, &format!("{path}.{k}"), inside, out);
        }
        for k in s.get("required").and_then(Value::as_array).into_iter().flatten() {
            if let Some(f) = out.get_mut(&format!("{path}.{}", word(k))) {
                f.needed = true;
            }
        }
        if let Some(i) = s.get("items").filter(|i| i.is_object()) {
            self.at(i, &format!("{path}[]"), inside, out);
        }
        for (n, i) in s.get("prefixItems").and_then(Value::as_array).into_iter().flatten().enumerate() {
            self.at(i, &format!("{path}[{n}]"), inside, out);
        }
        if let Some(i) = s.get("additionalProperties").filter(|i| i.is_object()) {
            self.at(i, &format!("{path}{{}}"), inside, out);
        }
        for (_, i) in s.get("patternProperties").and_then(Value::as_object).into_iter().flatten() {
            self.at(i, &format!("{path}{{}}"), inside, out);
        }

        // All of `same` holds together with what stands here.
        let mut any_here = !limited;
        for f in same {
            for (p, x) in f {
                if p == path {
                    any_here = x.takes.is_empty();
                    here.takes.extend(x.takes);
                    here.one_of = here.one_of.or(x.one_of);
                    here.min = here.min.or(x.min);
                    here.max = here.max.or(x.max);
                    here.default = here.default.or(x.default);
                } else {
                    out.entry(p).or_insert(x);
                }
            }
        }
        if any_here {
            here.takes.clear();
        }
        out.insert(path.to_string(), here);
    }

    /// Any one of several shapes. Shapes told apart by a tag get a path
    /// each (`<op=fill>`); the others are laid over one another.
    fn choices(&self, choices: &[&'a Value], path: &str, inside: &mut Vec<&'a str>) -> Fields {
        let mut out = Fields::new();
        // How many of the untagged shapes are objects, and how many of
        // those need each field.
        let (mut objects, mut need): (usize, BTreeMap<String, usize>) = (0, BTreeMap::new());
        for c in choices {
            let mut seen: &'a Value = c;
            while let Some(to) = seen.get("$ref").and_then(Value::as_str).and_then(|r| self.resolve(r)) {
                seen = to;
            }
            let props = seen.get("properties").and_then(Value::as_object);
            let required = |k: &str| {
                seen.get("required")
                    .and_then(Value::as_array)
                    .is_some_and(|r| r.iter().any(|x| x.as_str() == Some(k)))
            };
            let tag = props.and_then(|p| {
                p.iter()
                    .find_map(|(k, v)| required(k).then(|| only_value(v).map(|v| (k, v))).flatten())
            });
            let mut f = Fields::new();
            if let Some((k, v)) = tag {
                let own = format!("{path}<{k}={v}>");
                self.at(c, &own, inside, &mut f);
                f.remove(&format!("{own}.{k}"));
                out.entry(path.to_string())
                    .or_insert_with(|| Field {
                        takes: BTreeSet::from(["object".to_string()]),
                        ..Field::default()
                    })
                    .takes
                    .insert("object".into());
                out.extend(f);
                continue;
            }
            self.at(c, path, inside, &mut f);
            if props.is_some() {
                objects += 1;
            }
            for (p, x) in f {
                if x.needed && p != path {
                    *need.entry(p.clone()).or_default() += 1;
                }
                match out.get_mut(&p) {
                    None => {
                        out.insert(p, x);
                    }
                    Some(o) => either(o, x),
                }
            }
        }
        for (p, n) in need {
            // Below another field, what that field says holds.
            let direct = !p[path.len()..].trim_start_matches('.').contains(['.', '[', '{', '<']);
            if direct && let Some(f) = out.get_mut(&p) {
                f.needed = n == objects;
            }
        }
        out
    }
}

/// `a` or `b` may stand here.
fn either(a: &mut Field, b: Field) {
    let any = a.takes.is_empty() || b.takes.is_empty();
    // A list of words limits only the shapes that have one; null beside
    // one is the usual "may be left out".
    let null = |f: &Field| f.takes.len() == 1 && f.takes.contains("null");
    a.one_of = match (a.one_of.take(), b.one_of.clone()) {
        (Some(mut x), Some(y)) => {
            x.extend(y);
            Some(x)
        }
        (Some(x), None) if null(&b) => Some(x),
        (None, Some(y)) if null(a) => Some(y),
        _ => None,
    };
    let wider = |x: Option<f64>, y: Option<f64>, f: fn(f64, f64) -> f64| match (x, y) {
        (Some(x), Some(y)) => Some(f(x, y)),
        (Some(x), None) if null(&b) => Some(x),
        (None, Some(y)) if null(a) => Some(y),
        _ => None,
    };
    (a.min, a.max) = (wider(a.min, b.min, f64::min), wider(a.max, b.max, f64::max));
    a.needed &= b.needed;
    if a.default.is_none() {
        a.default = b.default;
    }
    if any {
        a.takes.clear();
    } else {
        a.takes.extend(b.takes);
    }
}

// ------------------------------------------------------------ this engine

fn plain<'a>(names: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, Option<u32>> {
    names.into_iter().map(|n| (n.to_string(), None)).collect()
}

/// Names a kit header lists: `max_hp (number, default 100)` is `max_hp`,
/// `health.get(id), health.max(id)` are both functions, `"death" (id, by)`
/// is the event `death`. Prose between them is left out.
fn kit_names(item: &str) -> Vec<String> {
    let (mut out, mut depth, mut word) = (Vec::new(), 0, String::new());
    for c in item.chars().chain([',']) {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            ',' if depth == 0 => out.push(std::mem::take(&mut word)),
            _ if depth == 0 => word.push(c),
            _ => {}
        }
    }
    out.iter()
        .map(|w| w.trim().trim_matches('"').to_string())
        .filter(|w| !w.is_empty() && !w.contains(' '))
        .collect()
}

impl Contract {
    /// What games can rely on in this engine.
    pub fn now() -> Self {
        use voxel_api::session;
        let mut files: BTreeMap<String, Fields> = BTreeMap::new();
        macro_rules! file {
            ($name:literal, $t:ty) => {
                files.insert($name.to_string(), fields(&schemars::schema_for!($t).to_value(), true));
            };
        }
        file!("voxel.project.toml", voxel_project::Manifest);
        file!("cameras.toml", voxel_project::Cameras);
        file!("materials.toml", voxel_api::materials::MaterialsFile);
        file!("npc_ai.toml", voxel_script::brain::NpcAi);
        file!("worlds/*/world.toml", voxel_project::WorldConfig);
        file!("worlds/*/journal.jsonl", voxel_api::ops::Record);
        file!("worlds/*/entities.toml", session::entities::EntitiesFile);
        file!("worlds/*/lighting.toml", session::lighting::Lighting);
        file!("worlds/*/breaking.toml", session::breaking::Breaking);
        file!("assets/prefabs/*.toml", voxel_api::models::Prefab);
        file!("assets/rigs/*.toml", voxel_anim::Rig);
        file!("assets/effects/*.toml", voxel_fx::Effect);
        file!("assets/ui/*.toml", voxel_ui::Layout);
        file!("assets/cutscenes/*.toml", voxel_cutscene::Cutscene);
        file!("assets/dialogue/*.toml", session::dialogue::Dialogue);
        file!("assets/quests/*.toml", session::quests::Quest);
        file!("assets/people/*.json", voxel_api::people::Person);
        file!("assets/graphs/*.json", voxel_api::graph::Graph);
        file!("scenes/*", session::scene::Scene);
        file!("tests/play/*.json", voxel_api::checks::TestSpec);
        file!("tests/checks/*.json", crate::gamecheck_tools::SavedCheck);
        file!("saves/players/*.json", voxel_net::players::PlayerData);
        file!("saves/worlds/*.json", voxel_net::worldsave::File);
        for g in voxel_api::generators::list() {
            files.insert(format!("world.toml params of '{}'", g.id), fields(&g.params_schema, true));
        }

        let formats = [
            ("voxel.project.toml", voxel_project::project::MANIFEST_FORMAT),
            ("worlds/*/world.toml", voxel_project::project::WORLD_FORMAT),
            ("cameras.toml", voxel_project::project::CAMERAS_FORMAT),
            ("materials.toml", voxel_api::materials::FILE_FORMAT),
            ("scenes/*", session::scene::SCENE_FORMAT),
            ("saves/worlds/*.json", voxel_net::worldsave::FORMAT),
        ];

        let mut names: BTreeMap<String, BTreeMap<String, Option<u32>>> = BTreeMap::new();
        names.insert(
            "material".into(),
            voxel_api::materials::list()
                .into_iter()
                .map(|m| (m.name, Some(m.id.into())))
                .collect(),
        );
        names.insert("sound".into(), plain(session::sounds::BUILTIN_NAMES));
        let effects = voxel_fx::builtin();
        names.insert("effect".into(), plain(effects.keys().map(String::as_str)));
        names.insert("drawn effect".into(), plain(voxel_flare::BUILTIN.iter().map(|x| x.0)));
        names.insert("set of drawn effects".into(), plain(voxel_flare::SETS.iter().map(|x| x.0)));
        names.insert("library item".into(), plain(voxel_library::catalog().iter().map(|x| x.name)));
        names.insert("rig".into(), plain(voxel_anim::builtin_rig_names()));
        for rig in voxel_anim::builtin_rig_names() {
            if let Some(r) = voxel_anim::builtin_rig(rig) {
                names.insert(format!("part of the rig '{rig}'"), plain(r.parts.iter().map(|p| p.name.as_str())));
                names.insert(format!("clip of the rig '{rig}'"), plain(r.clips.keys().map(String::as_str)));
            }
        }
        names.insert("ready movement".into(), plain(voxel_kata::moves::MOVES.iter().map(|x| x.0)));
        names.insert("texture".into(), plain(voxel_grain::BUILTIN.iter().map(|x| x.0)));
        names.insert("screen look".into(), plain(voxel_glass::LOOKS.iter().map(|x| x.0)));
        names.insert("ready screen".into(), plain(voxel_glass::SCREENS.iter().map(|x| x.0)));
        let generators = voxel_api::generators::list();
        names.insert("world generator".into(), plain(generators.iter().map(|g| g.id.as_str())));
        names.insert("script event".into(), plain(voxel_script::EVENTS.iter().copied()));
        names.insert("behaviour method".into(), plain(voxel_script::METHODS.iter().copied()));
        let kit = voxel_script::kit::list();
        names.insert("kit script".into(), plain(kit.iter().map(|k| k.name.as_str())));
        for k in &kit {
            let mut add = |what: &str, items: &[voxel_script::kit::KitItem]| {
                let list: Vec<String> = items.iter().flat_map(|i| kit_names(&i.name)).collect();
                if !list.is_empty() {
                    names.insert(format!("{what} of {}", k.name), plain(list.iter().map(String::as_str)));
                }
            };
            add("prop", &k.props);
            add("function", &k.functions);
            add("event", &k.events);
        }

        let script_functions = voxel_script::GAME_FUNCTIONS
            .iter()
            .map(|f| {
                let args = voxel_script::function_args(f).map(|a| {
                    a.iter()
                        .map(|a| format!("{}{}: {}", a.name, if a.optional { "?" } else { "" }, a.takes))
                        .collect()
                });
                (f.to_string(), args)
            })
            .collect();

        let (server, thread) = VoxelServer::new(ServerOptions::default());
        let tools = server
            .tool_list()
            .iter()
            .map(|t| {
                let schema = Value::Object(t.input_schema.as_ref().clone());
                (t.name.to_string(), fields(&schema, false))
            })
            .collect();
        drop(server);
        drop(thread);

        Self {
            engine: session::ENGINE_VERSION.to_string(),
            formats: formats.into_iter().map(|(f, n)| (f.to_string(), n)).collect(),
            files,
            script_functions,
            names,
            tools,
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// The contract as text, a line for each field and name, so that a
    /// change to it reads well.
    pub fn text(&self) -> String {
        fn write(v: &Value, depth: usize, out: &mut String) {
            match v {
                Value::Object(m) if depth < 3 && !m.is_empty() => {
                    out.push_str("{\n");
                    for (i, (k, v)) in m.iter().enumerate() {
                        out.push_str(&" ".repeat(depth + 1));
                        out.push_str(&format!("{}: ", Value::from(k.as_str())));
                        write(v, depth + 1, out);
                        out.push_str(if i + 1 < m.len() { ",\n" } else { "\n" });
                    }
                    out.push_str(&" ".repeat(depth));
                    out.push('}');
                }
                v => out.push_str(&v.to_string()),
            }
        }
        let mut out = String::new();
        write(&serde_json::to_value(self).expect("plain data"), 0, &mut out);
        out.push('\n');
        out
    }

    /// What this contract holds that `new` no longer keeps, a line each.
    /// Empty: every game that worked still finds what it needs.
    pub fn broken_by(&self, new: &Self) -> Vec<String> {
        let mut out = Vec::new();
        for (f, n) in &self.formats {
            match new.formats.get(f) {
                None => out.push(format!("file {f}: its format number is gone")),
                Some(m) if m < n => out.push(format!("file {f}: format {n} is refused as too new (this engine stops at {m})")),
                Some(_) => {}
            }
        }
        for (what, old, new) in [("file", &self.files, &new.files), ("tool", &self.tools, &new.tools)] {
            for (name, fields) in old {
                match new.get(name) {
                    None => out.push(format!("{what} {name}: gone")),
                    Some(n) => broken_fields(&format!("{what} {name}"), fields, n, &mut out),
                }
            }
        }
        for (f, args) in &self.script_functions {
            match new.script_functions.get(f) {
                None => out.push(format!("script function game.{f}: gone")),
                Some(n) => broken_args(f, args.as_deref(), n.as_deref(), &mut out),
            }
        }
        for (kind, list) in &self.names {
            let now = new.names.get(kind);
            for (name, id) in list {
                match now.and_then(|n| n.get(name)) {
                    None => out.push(format!("{kind} '{name}': gone")),
                    Some(n) if n != id => {
                        let n = |x: &Option<u32>| x.map_or("none".to_string(), |x| x.to_string());
                        out.push(format!(
                            "{kind} '{name}': its number was {} and is {}, so saved worlds show something else",
                            n(id),
                            n(&now.and_then(|x| x.get(name)).copied().flatten())
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
        out
    }
}

fn broken_args(f: &str, old: Option<&[String]>, new: Option<&[String]>, out: &mut Vec<String>) {
    let (Some(old), Some(new)) = (old, new) else {
        // Writing down what a function took all along changes nothing.
        return;
    };
    let part = |a: &str| {
        let (name, takes) = a.split_once(": ").unwrap_or((a, "any"));
        (name.trim_end_matches('?').to_string(), name.ends_with('?'), takes.to_string())
    };
    for (i, a) in old.iter().enumerate() {
        let (name, optional, takes) = part(a);
        let Some((_, now_optional, now_takes)) = new.get(i).map(|b| part(b)) else {
            out.push(format!("script function game.{f}: its argument '{name}' is gone"));
            continue;
        };
        if takes != now_takes && now_takes != "any" {
            out.push(format!(
                "script function game.{f}: its argument '{name}' took a {takes} and now takes a {now_takes}"
            ));
        }
        if optional && !now_optional {
            out.push(format!(
                "script function game.{f}: its argument '{name}' could be left out and is now needed"
            ));
        }
    }
    for b in new.iter().skip(old.len()) {
        let (name, optional, _) = part(b);
        if !optional {
            out.push(format!("script function game.{f}: it needs a new argument '{name}'"));
        }
    }
}

/// The place a path stands in: `.a.b[]` stands in `.a.b`, that in `.a`.
fn parent(path: &str) -> Option<&str> {
    if path.is_empty() {
        return None;
    }
    if path.ends_with('>') {
        return path.rfind('<').map(|i| &path[..i]);
    }
    if path.ends_with(']') {
        return path.rfind('[').map(|i| &path[..i]);
    }
    if let Some(p) = path.strip_suffix("{}") {
        return Some(p);
    }
    path.rfind('.').map(|i| &path[..i])
}

fn broken_fields(what: &str, old: &Fields, new: &Fields, out: &mut Vec<String>) {
    let place = |p: &str| {
        if p.is_empty() {
            what.to_string()
        } else {
            format!("{what}: {}", p.trim_start_matches('.'))
        }
    };
    let words = |s: &BTreeSet<String>| s.iter().cloned().collect::<Vec<_>>().join(", ");
    for (path, o) in old {
        let Some(n) = new.get(path) else {
            // Said once, for the outermost thing that is gone, and not at
            // all below something that now takes anything.
            let up = parent(path).unwrap_or("");
            if new.get(up).is_some_and(|u| !u.takes.is_empty()) {
                out.push(format!("{} is gone", place(path)));
            }
            continue;
        };
        let (at, takes_any) = (place(path), n.takes.is_empty());
        let lost: BTreeSet<String> = o
            .takes
            .iter()
            .filter(|t| !n.takes.contains(*t) && !(*t == "integer" && n.takes.contains("number")))
            .cloned()
            .collect();
        if !takes_any && o.takes.is_empty() {
            out.push(format!("{at} took anything and now takes only {}", words(&n.takes)));
        } else if !takes_any && !lost.is_empty() {
            out.push(format!("{at} no longer takes {}", words(&lost)));
        }
        match (&o.one_of, &n.one_of) {
            (None, Some(n)) => out.push(format!("{at} now takes only {}", words(n))),
            (Some(o), Some(n)) => {
                let lost: BTreeSet<String> = o.difference(n).cloned().collect();
                if !lost.is_empty() {
                    out.push(format!("{at} no longer takes {}", words(&lost)));
                }
            }
            _ => {}
        }
        if let Some(m) = n.min.filter(|m| o.min.is_none_or(|x| x < *m)) {
            out.push(format!("{at} now has to be at least {m}"));
        }
        if let Some(m) = n.max.filter(|m| o.max.is_none_or(|x| x > *m)) {
            out.push(format!("{at} now has to be at most {m}"));
        }
        if n.needed && !o.needed {
            out.push(format!("{at} could be left out and is now needed"));
        }
        if let Some(d) = &o.default
            && n.default.as_ref() != Some(d)
        {
            let now = n.default.as_ref().map_or("nothing".to_string(), Value::to_string);
            out.push(format!("{at} was {d} when left out and is now {now}"));
        }
    }
    for (path, n) in new {
        if n.needed && !old.contains_key(path) && parent(path).is_some_and(|p| old.contains_key(p)) {
            out.push(format!("{} is new and needed", place(path)));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn broken(old: Value, new: Value) -> Vec<String> {
        let mut out = Vec::new();
        broken_fields("file x", &fields(&old, true), &fields(&new, true), &mut out);
        out
    }

    fn object(props: Value, required: &[&str]) -> Value {
        json!({"type": "object", "properties": props, "required": required})
    }

    #[test]
    fn adding_and_widening_break_nothing() {
        let old = object(
            json!({"n": {"type": "integer", "minimum": 0}, "look": {"enum": ["a", "b"], "type": "string"}}),
            &["n"],
        );
        let new = object(
            json!({
                "n": {"type": ["number", "null"]},
                "look": {"enum": ["a", "b", "c"], "type": "string"},
                "more": object(json!({"z": {"type": "string"}}), &["z"]),
            }),
            &[],
        );
        assert_eq!(broken(old.clone(), old.clone()), Vec::<String>::new());
        assert_eq!(broken(old, new), Vec::<String>::new());
    }

    #[test]
    fn taking_away_is_named() {
        let old = object(
            json!({
                "speed": {"type": "number", "default": 4.0},
                "look": {"enum": ["a", "b"], "type": "string"},
                "gone": object(json!({"deep": {"type": "string"}}), &[]),
                "wind": {"type": "number"},
                "free": true,
            }),
            &[],
        );
        let new = object(
            json!({
                "speed": {"type": "number", "default": 5.0},
                "look": {"enum": ["a"], "type": "string"},
                "wind": {"type": "string"},
                "free": {"type": "string"},
                "must": {"type": "string"},
            }),
            &["must", "look"],
        );
        assert_eq!(
            broken(old, new),
            [
                "file x: free took anything and now takes only string",
                "file x: gone is gone",
                "file x: look no longer takes b",
                "file x: look could be left out and is now needed",
                "file x: speed was 4.0 when left out and is now 5.0",
                "file x: wind no longer takes number",
                "file x: must is new and needed",
            ]
        );
    }

    #[test]
    fn a_new_kind_with_its_own_needs_is_no_break_but_a_new_need_of_an_old_kind_is() {
        let kind = |k: &str, need: &[&str]| {
            let mut props = json!({"op": {"const": k, "type": "string"}});
            for n in need {
                props[*n] = json!({"type": "number"});
            }
            let mut required = vec!["op"];
            required.extend(need);
            object(props, &required)
        };
        let old = json!({"oneOf": [kind("fill", &["a"])]});
        let more = json!({"oneOf": [kind("fill", &["a"]), kind("melt", &["heat"])]});
        assert_eq!(broken(old.clone(), more), Vec::<String>::new());
        let needy = json!({"oneOf": [kind("fill", &["a", "b"])]});
        assert_eq!(
            broken(old.clone(), needy),
            ["file x<op=fill>.b is new and needed".replace("x<", "x: <")]
        );
        let other = json!({"oneOf": [kind("melt", &["a"])]});
        assert_eq!(broken(old, other), ["file x: <op=fill> is gone"]);
    }

    #[test]
    fn trees_and_optional_references_are_read() {
        let tree = json!({
            "$ref": "#/$defs/Node",
            "$defs": {
                "Node": {"type": "object", "properties": {
                    "kids": {"type": "array", "items": {"$ref": "#/$defs/Node"}},
                    "look": {"anyOf": [{"$ref": "#/$defs/Look"}, {"type": "null"}]},
                }},
                "Look": {"oneOf": [{"const": "red", "type": "string"}, {"const": "blue", "type": "string"}]},
            },
        });
        let f = fields(&tree, true);
        assert_eq!(f[".kids[]"].takes, BTreeSet::from(["object".to_string()]));
        assert_eq!(f[".look"].one_of, Some(BTreeSet::from(["red".to_string(), "blue".to_string()])));
        assert_eq!(f[".look"].takes, BTreeSet::from(["null".to_string(), "string".to_string()]));
    }

    #[test]
    fn script_functions_and_names_are_compared() {
        let mut old = Contract::default();
        old.script_functions
            .insert("sound".into(), Some(vec!["name: string".into(), "pos?: position".into()]));
        old.script_functions.insert("dig".into(), None);
        old.names.insert("material".into(), BTreeMap::from([("rock".into(), Some(3))]));
        old.formats.insert("saves".into(), 2);
        let mut new = old.clone();
        assert_eq!(old.broken_by(&new), Vec::<String>::new());
        new.script_functions.insert(
            "sound".into(),
            Some(vec!["name: number".into(), "pos: position".into(), "loud: number".into()]),
        );
        new.script_functions.remove("dig");
        new.names.insert("material".into(), BTreeMap::from([("rock".into(), Some(4))]));
        new.formats.insert("saves".into(), 1);
        assert_eq!(
            old.broken_by(&new),
            [
                "file saves: format 2 is refused as too new (this engine stops at 1)",
                "script function game.dig: gone",
                "script function game.sound: its argument 'name' took a string and now takes a number",
                "script function game.sound: its argument 'pos' could be left out and is now needed",
                "script function game.sound: it needs a new argument 'loud'",
                "material 'rock': its number was 3 and is 4, so saved worlds show something else",
            ]
        );
    }

    #[test]
    fn this_engine_describes_itself_the_same_way_twice() {
        let a = Contract::now();
        let b = Contract::parse(&a.text()).unwrap();
        assert_eq!(a.broken_by(&b), Vec::<String>::new());
        assert_eq!(b.broken_by(&a), Vec::<String>::new());
        // It reaches into the files and tools, not only their names.
        assert!(a.files["worlds/*/journal.jsonl"].contains_key("<type=edit>.ops[]<op=fill>.shape<kind=box>.min"));
        assert!(a.names["material"]["rock"].is_some());
        assert!(a.names["prop of kit/health"].contains_key("max_hp"));
        assert!(a.tools["edit"].len() > 20);
    }

    #[test]
    fn a_decided_break_needs_a_reason() {
        assert!(AllowedFile::parse("[[allow]]\nchange = \"tool a: gone\"\nwhy = \"use b\"\n").is_ok());
        assert!(
            AllowedFile::parse("[[allow]]\nchange = \"tool a: gone\"\nwhy = \" \"\n")
                .unwrap_err()
                .contains("no reason")
        );
    }
}
