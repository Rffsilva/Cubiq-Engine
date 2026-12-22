//! Dialogue: conversations with choices, saved as
//! `assets/dialogue/<name>.toml`. A dialogue is a set of nodes (what
//! someone says) joined by choices (what the player answers). Games start
//! one for a player by name; choices may read and write the player's
//! saved data.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Most dialogues a project may hold.
pub const MAX_DIALOGUES: usize = 500;
/// Most nodes in one dialogue.
pub const MAX_NODES: usize = 200;
/// Most choices of one node (players pick with keys 1 to 9).
pub const MAX_CHOICES: usize = 9;
/// Most characters of what a node says.
pub const MAX_TEXT: usize = 600;
/// Most characters of a choice or a speaker's name.
pub const MAX_LINE: usize = 120;
/// Most characters of a player data key or item name.
pub const MAX_KEY: usize = 64;
/// Most characters of a text value in player data.
pub const MAX_VALUE_TEXT: usize = 300;
/// The `goto` that ends the conversation.
pub const END: &str = "end";

/// A conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dialogue {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Id of the node the conversation opens with (default: the first).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub start: String,
    /// Other nodes scripts open the conversation at
    /// (`game.talk(player, name, node)`): "again", "after_the_quest".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starts: Vec<String>,
    #[serde(default)]
    pub nodes: Vec<Node>,
}

/// One thing someone says, and what the player may answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Its name inside this dialogue: a-z, 0-9, '-', '_' (not "end").
    pub id: String,
    /// Who says it (shown above the text); may be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
    /// What they say. `{key}` shows the player's saved data value or item
    /// count of that name; `{name}` the player's name.
    pub text: String,
    /// The player's answers, at most 9. None: a single "Continue" that
    /// ends the conversation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
}

/// One answer the player may pick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub text: String,
    /// The node this leads to, or "end" (the default) to finish.
    #[serde(default = "end", skip_serializing_if = "is_end")]
    pub goto: String,
    /// Offered only while this is true for the player: a saved data key
    /// that is set and not false, 0 or "", or an item they hold. A leading
    /// "!" turns it around ("!met_guard": only while not set).
    #[serde(default, rename = "if", skip_serializing_if = "Option::is_none")]
    pub r#if: Option<String>,
    /// Saved player data this choice sets when picked: numbers, text or
    /// true/false.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, serde_json::Value>,
}

fn end() -> String {
    END.into()
}

fn is_end(s: &String) -> bool {
    s == END
}

/// Is `key` a usable data key or item name?
pub fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.chars().count() > MAX_KEY || key.chars().any(char::is_control) {
        return Err(format!("names are 1 to {MAX_KEY} printable characters"));
    }
    if key.starts_with('!') || key.contains(['{', '}']) {
        return Err("names may not start with '!' or contain '{' or '}'".into());
    }
    Ok(())
}

/// Is `v` a value player data may hold (a number, text or true/false)?
pub fn check_value(v: &serde_json::Value) -> Result<(), String> {
    match v {
        serde_json::Value::Bool(_) => Ok(()),
        serde_json::Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => Ok(()),
        serde_json::Value::String(s) if s.chars().count() <= MAX_VALUE_TEXT => Ok(()),
        serde_json::Value::String(_) => Err(format!("text values are at most {MAX_VALUE_TEXT} characters")),
        _ => Err("values are numbers, text or true/false".into()),
    }
}

/// Does a data value count as "yes" for a choice's `if`?
pub fn truthy(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        serde_json::Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// A value as text for `{key}` in dialogue text: whole numbers without a
/// decimal point.
pub fn value_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => match n.as_f64() {
            Some(x) if n.is_f64() && x.fract() == 0.0 && x.abs() < 1e15 => format!("{x:.0}"),
            _ => n.to_string(),
        },
        serde_json::Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// Replace each `{key}` with what `lookup` gives (nothing when it gives
/// None). Braces that hold no key stay as written.
pub fn fill(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('}') {
            Some(b) if b > 0 && !after[..b].contains('{') && !after[..b].contains('\n') => {
                out.push_str(&lookup(after[..b].trim()).unwrap_or_default());
                rest = &after[b + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The `{key}` names in a text.
pub fn placeholders(text: &str) -> Vec<String> {
    let found = std::cell::RefCell::new(Vec::new());
    fill(text, |k| {
        found.borrow_mut().push(k.to_string());
        None
    });
    found.into_inner()
}

fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_KEY
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

impl Dialogue {
    /// The id of the opening node.
    pub fn start_id(&self) -> &str {
        if self.start.is_empty() {
            self.nodes.first().map(|n| n.id.as_str()).unwrap_or("")
        } else {
            &self.start
        }
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Ids of the nodes a conversation can get to from the start.
    pub fn reachable(&self) -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![self.start_id()];
        todo.extend(self.starts.iter().map(String::as_str));
        while let Some(id) = todo.pop() {
            let Some(n) = self.node(id) else { continue };
            if seen.insert(n.id.as_str()) {
                todo.extend(n.choices.iter().map(|c| c.goto.as_str()));
            }
        }
        seen
    }

    /// Every data key and item name the dialogue reads or writes.
    pub fn data_keys(&self) -> Vec<String> {
        let mut keys = BTreeSet::new();
        for n in &self.nodes {
            keys.extend(placeholders(&n.text).into_iter().filter(|k| k != "name"));
            for c in &n.choices {
                keys.extend(c.set.keys().cloned());
                if let Some(k) = &c.r#if {
                    keys.insert(k.trim_start_matches('!').to_string());
                }
            }
        }
        keys.into_iter().collect()
    }

    /// What is wrong, as (field, message); empty when it can be played.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut p = |f: String, m: String| out.push((f, m));
        if self.nodes.is_empty() {
            p("nodes".into(), "give at least one node (something someone says)".into());
            return out;
        }
        if self.nodes.len() > MAX_NODES {
            p("nodes".into(), format!("at most {MAX_NODES} nodes"));
        }
        if self.description.chars().count() > 500 {
            p("description".into(), "at most 500 characters".into());
        }
        let ids: Vec<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        if !self.start.is_empty() && !ids.contains(&self.start.as_str()) {
            p(
                "start".into(),
                format!("there is no node '{}' (nodes: {})", self.start, ids.join(", ")),
            );
        }
        for (i, n) in self.nodes.iter().enumerate() {
            let f = format!("nodes[{i}]");
            if !id_ok(&n.id) {
                p(
                    format!("{f}.id"),
                    format!("'{}': node ids are 1 to {MAX_KEY} characters of a-z, 0-9, '-' or '_'", n.id),
                );
            } else if n.id == END {
                p(
                    format!("{f}.id"),
                    "\"end\" is taken: it is the goto that ends the conversation".into(),
                );
            } else if ids[..i].contains(&n.id.as_str()) {
                p(format!("{f}.id"), format!("two nodes are called '{}'", n.id));
            }
            if n.text.trim().is_empty() {
                p(format!("{f}.text"), format!("node '{}' says nothing: give it text", n.id));
            }
            if n.text.chars().count() > MAX_TEXT {
                p(format!("{f}.text"), format!("at most {MAX_TEXT} characters"));
            }
            if n.speaker.chars().count() > MAX_LINE {
                p(format!("{f}.speaker"), format!("at most {MAX_LINE} characters"));
            }
            if n.choices.len() > MAX_CHOICES {
                p(
                    format!("{f}.choices"),
                    format!("at most {MAX_CHOICES} choices per node (players pick with keys 1 to 9)"),
                );
            }
            for (j, c) in n.choices.iter().enumerate() {
                let f = format!("{f}.choices[{j}]");
                if c.text.trim().is_empty() {
                    p(format!("{f}.text"), format!("a choice of node '{}' has no text", n.id));
                }
                if c.text.chars().count() > MAX_LINE {
                    p(format!("{f}.text"), format!("at most {MAX_LINE} characters"));
                }
                if c.goto != END && !ids.contains(&c.goto.as_str()) {
                    p(
                        format!("{f}.goto"),
                        format!(
                            "node '{}' leads to '{}', which does not exist (use a node id or \"end\")",
                            n.id, c.goto
                        ),
                    );
                }
                if let Some(k) = &c.r#if
                    && let Err(e) = check_key(k.strip_prefix('!').unwrap_or(k))
                {
                    p(format!("{f}.if"), e);
                }
                if c.set.len() > 16 {
                    p(format!("{f}.set"), "at most 16 values per choice".into());
                }
                for (k, v) in &c.set {
                    if let Err(e) = check_key(k).and_then(|_| check_value(v)) {
                        p(format!("{f}.set.{k}"), e);
                    }
                }
            }
        }
        for (i, s) in self.starts.iter().enumerate() {
            if !ids.contains(&s.as_str()) {
                p(format!("starts[{i}]"), format!("there is no node '{s}'"));
            }
        }
        let reach = self.reachable();
        for (i, n) in self.nodes.iter().enumerate() {
            if id_ok(&n.id) && !reach.contains(n.id.as_str()) {
                p(
                    format!("nodes[{i}]"),
                    format!(
                        "node '{}' can never be reached from the start ('{}'): point a choice's goto at it, name it in `starts` if a script opens the conversation there, or remove it",
                        n.id,
                        self.start_id()
                    ),
                );
            }
        }
        out
    }

    /// Every path through the conversation as an indented text tree, to
    /// read it through without playing. A node is written out once; later
    /// visits point back to it.
    pub fn tree(&self) -> String {
        let mut out = String::new();
        let mut done = BTreeSet::new();
        self.tree_node(self.start_id(), 0, &mut done, &mut out);
        for s in &self.starts {
            if !done.contains(s.as_str()) {
                out.push_str(&format!("opened by a script at '{s}':\n"));
                self.tree_node(s, 0, &mut done, &mut out);
            }
        }
        out
    }

    fn tree_node<'a>(&'a self, id: &'a str, depth: usize, done: &mut BTreeSet<&'a str>, out: &mut String) {
        let pad = "    ".repeat(depth);
        let Some(n) = self.node(id) else {
            out.push_str(&format!("{pad}(missing node '{id}')\n"));
            return;
        };
        done.insert(id);
        let who = if n.speaker.is_empty() { "-" } else { &n.speaker };
        out.push_str(&format!("{pad}[{id}] {who}: {}\n", n.text.replace('\n', " / ")));
        if n.choices.is_empty() {
            out.push_str(&format!("{pad}  1. Continue -> end\n"));
        }
        for (i, c) in n.choices.iter().enumerate() {
            let mut notes = String::new();
            if let Some(k) = &c.r#if {
                notes.push_str(&format!(" (if {k})"));
            }
            if !c.set.is_empty() {
                let s: Vec<String> = c.set.iter().map(|(k, v)| format!("{k} = {v}")).collect();
                notes.push_str(&format!(" (set {})", s.join(", ")));
            }
            let head = format!("{pad}  {}. \"{}\"{notes} -> ", i + 1, c.text);
            if c.goto == END {
                out.push_str(&format!("{head}end\n"));
            } else if done.contains(c.goto.as_str()) {
                out.push_str(&format!("{head}[{}] (shown above)\n", c.goto));
            } else {
                out.push_str(&format!("{}\n", head.trim_end()));
                self.tree_node(&c.goto, depth + 1, done, out);
            }
        }
    }
}

pub fn parse(text: &str) -> Result<Dialogue, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

pub fn to_text(d: &Dialogue) -> Result<String, String> {
    toml::to_string(d).map_err(|e| e.to_string())
}

/// A starting point: a greeting with two answers, one of which is
/// remembered.
pub fn example() -> Dialogue {
    let choice = |text: &str, goto: &str| Choice {
        text: text.into(),
        goto: goto.into(),
        ..Default::default()
    };
    Dialogue {
        description: "a short greeting that remembers the player".into(),
        start: "hello".into(),
        starts: Vec::new(),
        nodes: vec![
            Node {
                id: "hello".into(),
                speaker: "Guide".into(),
                text: "Hello, {name}! Do you need directions?".into(),
                choices: vec![
                    Choice {
                        r#if: Some("!met_guide".into()),
                        set: [("met_guide".to_string(), serde_json::Value::Bool(true))].into(),
                        ..choice("Yes, please.", "directions")
                    },
                    Choice {
                        r#if: Some("met_guide".into()),
                        ..choice("Tell me again.", "directions")
                    },
                    choice("No, thanks.", END),
                ],
            },
            Node {
                id: "directions".into(),
                speaker: "Guide".into(),
                text: "Follow the path north to the bridge.".into(),
                choices: vec![choice("Thanks!", END)],
            },
        ],
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DialogueInfo {
    pub name: String,
    pub description: String,
    pub nodes: usize,
    /// The node it opens with.
    pub start: String,
    /// Everyone who speaks in it.
    pub speakers: Vec<String>,
    /// Saved player data keys and item names it reads or sets.
    pub data: Vec<String>,
}

impl DialogueInfo {
    fn of(name: &str, d: &Dialogue) -> Self {
        let speakers: BTreeSet<String> = d
            .nodes
            .iter()
            .filter(|n| !n.speaker.is_empty())
            .map(|n| n.speaker.clone())
            .collect();
        Self {
            name: name.into(),
            description: d.description.clone(),
            nodes: d.nodes.len(),
            start: d.start_id().to_string(),
            speakers: speakers.into_iter().collect(),
            data: d.data_keys(),
        }
    }
}

impl Session {
    fn dialogue_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("dialogue"))
    }

    /// The project's dialogues, by name.
    pub fn dialogue_list(&self) -> ApiResult<Vec<DialogueInfo>> {
        let mut all = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(self.dialogue_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".toml")) else {
                    continue;
                };
                if let Ok(d) = self.dialogue_get(name) {
                    all.insert(name.to_string(), DialogueInfo::of(name, &d));
                }
            }
        }
        Ok(all.into_values().collect())
    }

    pub fn dialogue_get(&self, name: &str) -> ApiResult<Dialogue> {
        voxel_project::validate_name("dialogue", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.dialogue_dir()?.join(format!("{name}.toml"));
        match std::fs::read_to_string(&p) {
            Ok(t) => parse(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(_) => Err(ApiError::new(ErrorCode::NotFound, format!("no dialogue '{name}'")).with_hint("dialogue_list shows them")),
        }
    }

    /// Check and save a dialogue.
    pub fn dialogue_save(&self, name: &str, d: &Dialogue) -> ApiResult<DialogueInfo> {
        self.writable_root()?;
        voxel_project::validate_name("dialogue", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if let Some((f, m)) = d.problems().into_iter().next() {
            return Err(ApiError::invalid(format!("dialogue.{f}"), m));
        }
        let dir = self.dialogue_dir()?;
        let p = dir.join(format!("{name}.toml"));
        if !p.exists() && self.dialogue_list()?.len() >= MAX_DIALOGUES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_DIALOGUES} dialogues"),
            ));
        }
        let text = to_text(d).map_err(ApiError::internal)?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(DialogueInfo::of(name, d))
    }

    pub fn dialogue_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("dialogue", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.dialogue_dir()?.join(format!("{name}.toml"));
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no dialogue '{name}'"))
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_can_open_it_at_other_nodes() {
        let mut d = parse("[[nodes]]\nid = \"a\"\ntext = \"Hello.\"\n[[nodes]]\nid = \"later\"\ntext = \"You again.\"\n").unwrap();
        assert!(!d.problems().is_empty(), "nothing leads to `later`");
        d.starts = vec!["later".into()];
        assert_eq!(d.problems(), Vec::new());
        assert_eq!(parse(&to_text(&d).unwrap()).unwrap(), d);
        d.starts = vec!["nowhere".into()];
        assert!(!d.problems().is_empty());
    }

    #[test]
    fn the_example_is_sound_and_survives_its_file() {
        let d = example();
        assert_eq!(d.problems(), Vec::new());
        let text = to_text(&d).unwrap();
        assert_eq!(parse(&text).unwrap(), d, "{text}");
        assert_eq!(d.data_keys(), ["met_guide"]);
    }

    #[test]
    fn written_by_hand() {
        let d = parse(
            r#"
start = "a"
[[nodes]]
id = "a"
speaker = "Ann"
text = "Hi"
[[nodes.choices]]
text = "Bye"
[[nodes.choices]]
text = "Key?"
goto = "b"
if = "key"
set = { asked = true, times = 2, word = "please" }
[[nodes]]
id = "b"
text = "Here."
"#,
        )
        .unwrap();
        assert_eq!(d.problems(), Vec::new());
        assert_eq!(d.nodes[0].choices[0].goto, "end");
        assert_eq!(d.nodes[0].choices[1].set["times"], serde_json::json!(2));
        assert!(parse("start = 1").is_err());
        assert!(
            parse("[[nodes]]\nid = \"a\"\ntext = \"x\"\ncolour = 1").is_err(),
            "unknown fields are mistakes"
        );
    }

    #[test]
    fn graph_problems_are_found() {
        let node = |id: &str, text: &str, gotos: &[&str]| Node {
            id: id.into(),
            speaker: String::new(),
            text: text.into(),
            choices: gotos
                .iter()
                .map(|g| Choice {
                    text: "go".into(),
                    goto: g.to_string(),
                    ..Default::default()
                })
                .collect(),
        };
        let has = |d: &Dialogue, field: &str, part: &str| {
            let p = d.problems();
            assert!(p.iter().any(|(f, m)| f == field && m.contains(part)), "{field} / {part}: {p:?}");
        };
        assert!(!Dialogue::default().problems().is_empty());
        let mut d = Dialogue {
            start: "a".into(),
            starts: Vec::new(),
            nodes: vec![
                node("a", "hi", &["b", "nowhere"]),
                node("b", " ", &["a"]),
                node("lost", "x", &["end"]),
            ],
            ..Default::default()
        };
        has(&d, "nodes[0].choices[1].goto", "'nowhere', which does not exist");
        has(&d, "nodes[1].text", "says nothing");
        has(&d, "nodes[2]", "never be reached");
        assert_eq!(d.problems().len(), 3);
        d.start = "zz".into();
        has(&d, "start", "no node 'zz'");
        d.start.clear();
        d.nodes = vec![
            node("a", "hi", &["a"]),
            node("a", "again", &[]),
            node("end", "x", &[]),
            node("B!", "x", &[]),
        ];
        has(&d, "nodes[1].id", "two nodes");
        has(&d, "nodes[2].id", "taken");
        has(&d, "nodes[3].id", "node ids are");
        d.nodes = vec![node("a", "hi", &["end"; 10])];
        has(&d, "nodes[0].choices", "at most 9");
        d.nodes[0].choices.truncate(1);
        d.nodes[0].choices[0].text.clear();
        d.nodes[0].choices[0].set.insert("list".into(), serde_json::json!([1]));
        d.nodes[0].choices[0].r#if = Some("!".into());
        has(&d, "nodes[0].choices[0].text", "no text");
        has(&d, "nodes[0].choices[0].set.list", "numbers, text or true/false");
        has(&d, "nodes[0].choices[0].if", "names are");
        // Loops are fine.
        d.nodes = vec![node("a", "hi", &["b"]), node("b", "yo", &["a", "end"])];
        assert_eq!(d.problems(), Vec::new());
    }

    #[test]
    fn the_tree_shows_every_path_once() {
        let t = example().tree();
        let want = "\
[hello] Guide: Hello, {name}! Do you need directions?
  1. \"Yes, please.\" (if !met_guide) (set met_guide = true) ->
    [directions] Guide: Follow the path north to the bridge.
      1. \"Thanks!\" -> end
  2. \"Tell me again.\" (if met_guide) -> [directions] (shown above)
  3. \"No, thanks.\" -> end
";
        assert_eq!(t, want);
        // A loop ends where it comes back.
        let mut d = example();
        d.nodes[1].choices[0].goto = "hello".into();
        assert!(d.tree().contains("\"Thanks!\" -> [hello] (shown above)"));
        d.nodes[1].choices.clear();
        assert!(d.tree().contains("1. Continue -> end"));
    }

    #[test]
    fn text_fills_in_values() {
        let look = |k: &str| match k {
            "name" => Some("Ann".to_string()),
            "coins" => Some("3".to_string()),
            _ => None,
        };
        assert_eq!(fill("Hi {name}, {coins} coins{x}.", look), "Hi Ann, 3 coins.");
        assert_eq!(fill("a { b {name} } {", look), "a { b Ann } {");
        assert_eq!(fill("{}", look), "{}");
        assert_eq!(placeholders("{a} and { b }"), ["a", "b"]);
        assert_eq!(value_text(&serde_json::json!(3.0)), "3");
        assert_eq!(value_text(&serde_json::json!(2.5)), "2.5");
        assert_eq!(value_text(&serde_json::json!(true)), "true");
        assert!(truthy(&serde_json::json!("x")) && !truthy(&serde_json::json!(0)) && !truthy(&serde_json::json!("")));
    }
}
