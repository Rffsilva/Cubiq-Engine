//! The game kit: ready-made behaviours built into the engine.
//!
//! Each is a Luau script (`src/kit/<name>.luau`) that any project can use
//! as `require("kit/<name>")` or as an entity's `script = "kit/<name>"`.
//! A project file `scripts/kit/<name>.luau` replaces the built-in one.
//! Every script starts with a comment that documents it; [`list`] reads
//! that comment so tools can show props, functions and events.

use schemars::JsonSchema;
use serde::Serialize;

use crate::Script;

/// Name prefix of kit scripts.
pub const PREFIX: &str = "kit/";

/// (name without the prefix, source).
const SOURCES: &[(&str, &str)] = &[
    ("core", include_str!("kit/core.luau")),
    ("health", include_str!("kit/health.luau")),
    ("score", include_str!("kit/score.luau")),
    ("pickup", include_str!("kit/pickup.luau")),
    ("door", include_str!("kit/door.luau")),
    ("checkpoint", include_str!("kit/checkpoint.luau")),
    ("killzone", include_str!("kit/killzone.luau")),
    ("platform", include_str!("kit/platform.luau")),
    ("spawner", include_str!("kit/spawner.luau")),
    ("enemy", include_str!("kit/enemy.luau")),
    ("weapon", include_str!("kit/weapon.luau")),
    ("npc", include_str!("kit/npc.luau")),
    ("talker", include_str!("kit/talker.luau")),
    ("quests", include_str!("kit/quests.luau")),
    ("race", include_str!("kit/race.luau")),
    ("round", include_str!("kit/round.luau")),
];

/// One documented thing of a behaviour: a prop, a function or an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct KitItem {
    /// `value` for a prop, `health.damage(id, amount, by)` for a function,
    /// `"death" (id, by)` for an event.
    pub name: String,
    /// What it is for, with type and default for props.
    pub text: String,
}

/// A kit behaviour and what its header comment says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct KitInfo {
    /// The script name to use: `kit/pickup`.
    pub name: String,
    /// One line: what it does.
    pub summary: String,
    /// How to use it (which entity to put it on, or how to require it).
    #[serde(rename = "use")]
    pub usage: String,
    /// Entity props that configure it.
    pub props: Vec<KitItem>,
    /// Functions of the table `require` returns.
    pub functions: Vec<KitItem>,
    /// Events it reports through `kit.on` (see kit/core).
    pub events: Vec<KitItem>,
    /// Values it shows on game screens.
    pub screen_values: String,
}

/// Is `name` a valid kit script name (`kit/` and a plain script name)?
pub fn is_kit_name(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|n| crate::check_name(n).is_ok())
}

/// Names of the built-in kit scripts (`kit/core`...), in reading order.
pub fn names() -> Vec<String> {
    SOURCES.iter().map(|s| format!("{PREFIX}{}", s.0)).collect()
}

/// The built-in source of `kit/<name>`; the `kit/` prefix is optional.
pub fn source(name: &str) -> Option<&'static str> {
    let short = name.strip_prefix(PREFIX).unwrap_or(name);
    SOURCES.iter().find(|s| s.0 == short).map(|s| s.1)
}

/// Every built-in kit script, as scripts named `kit/<name>`.
pub fn scripts() -> Vec<Script> {
    SOURCES
        .iter()
        .map(|s| Script {
            name: format!("{PREFIX}{}", s.0),
            source: s.1.to_string(),
        })
        .collect()
}

/// The behaviours with their documentation.
pub fn list() -> Vec<KitInfo> {
    SOURCES.iter().map(|s| describe(s.0, s.1)).collect()
}

/// One behaviour's documentation; the `kit/` prefix is optional.
pub fn info(name: &str) -> Option<KitInfo> {
    let short = name.strip_prefix(PREFIX).unwrap_or(name);
    SOURCES.iter().find(|s| s.0 == short).map(|s| describe(s.0, s.1))
}

/// A markdown list of the behaviours, for the scripting reference.
pub fn summary_markdown() -> String {
    let mut out = String::new();
    for k in list() {
        out.push_str(&format!("- `{}`: {}\n", k.name, k.summary));
    }
    out
}

/// Read a script's header comment: a summary line, then sections "Use:",
/// "Props:", "Functions:", "Events:" and "Screen values:". In the list
/// sections an item is a line indented by two spaces, `name: text`; lines
/// indented further continue it.
fn describe(short: &str, source: &str) -> KitInfo {
    let mut k = KitInfo {
        name: format!("{PREFIX}{short}"),
        summary: String::new(),
        usage: String::new(),
        props: Vec::new(),
        functions: Vec::new(),
        events: Vec::new(),
        screen_values: String::new(),
    };
    let mut section = "";
    let join = |to: &mut String, more: &str| {
        if !to.is_empty() && !more.is_empty() {
            to.push(' ');
        }
        to.push_str(more);
    };
    for (i, line) in source.lines().enumerate() {
        let Some(line) = line.strip_prefix("--") else {
            break;
        };
        let line = line.strip_prefix(' ').unwrap_or(line);
        if i == 0 {
            let text = line.split_once(": ").map_or(line, |x| x.1);
            k.summary = text.trim().to_string();
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let text = line.trim();
        if indent == 0 {
            let head = ["Use:", "Props:", "Functions:", "Events:", "Screen values:"]
                .into_iter()
                .find(|h| text.starts_with(h));
            if let Some(h) = head {
                section = h;
                let rest = text[h.len()..].trim();
                match h {
                    "Use:" => join(&mut k.usage, rest),
                    "Screen values:" => join(&mut k.screen_values, rest),
                    _ => {}
                }
            } else if text.is_empty() {
                section = "";
            }
            continue;
        }
        let list = match section {
            "Use:" => {
                join(&mut k.usage, text);
                continue;
            }
            "Screen values:" => {
                join(&mut k.screen_values, text);
                continue;
            }
            "Props:" => &mut k.props,
            "Functions:" => &mut k.functions,
            "Events:" => &mut k.events,
            _ => continue,
        };
        // "name: text" starts an item; the name may hold "(...)" with colons
        // inside only for events and functions, so split at the first ": "
        // outside brackets.
        let split = (indent == 2).then(|| split_item(text)).flatten().map(|(name, rest)| {
            // Props: "value (number, default 1): text" is named "value".
            match (section, name.split_once(" (")) {
                ("Props:", Some((word, _))) => (word, text[word.len()..].trim()),
                _ => (name, rest),
            }
        });
        match (split, list.last_mut()) {
            (Some((name, text)), _) => list.push(KitItem {
                name: name.to_string(),
                text: text.to_string(),
            }),
            (None, Some(last)) => join(&mut last.text, text),
            (None, None) => {}
        }
    }
    k
}

fn split_item(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0i32;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth -= 1,
            ':' if depth <= 0 => {
                let rest = &text[i + 1..];
                if rest.is_empty() || rest.starts_with(' ') {
                    return Some((text[..i].trim(), rest.trim()));
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_layer_knows_every_behaviour() {
        assert_eq!(
            names(),
            voxel_api::session::scripts::KIT_SCRIPTS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_behaviour_is_documented_and_passes_the_checker() {
        let all = list();
        assert_eq!(all.len(), SOURCES.len());
        for k in &all {
            assert!(is_kit_name(&k.name), "{}", k.name);
            assert!(
                k.summary.len() > 20 && k.summary.ends_with('.'),
                "{}: summary '{}'",
                k.name,
                k.summary
            );
            assert!(!k.usage.is_empty(), "{}: no Use section", k.name);
            assert!(!k.functions.is_empty() || !k.props.is_empty(), "{}: nothing documented", k.name);
            for item in k.props.iter().chain(&k.functions).chain(&k.events) {
                assert!(!item.name.is_empty() && !item.text.is_empty(), "{}: {:?}", k.name, item);
            }
        }
        let pickup = info("pickup").unwrap();
        assert_eq!(pickup.props[0].name, "value");
        assert!(
            pickup.props[0].text.starts_with("(number, default 1): points"),
            "{:?}",
            pickup.props[0]
        );
        assert_eq!(pickup.events[0].name, "\"pickup\" (player, id, info)");
        assert!(
            info("kit/health")
                .unwrap()
                .functions
                .iter()
                .any(|f| f.name.starts_with("health.damage"))
        );
        assert!(info("nope").is_none());
        let problems = crate::check(&scripts());
        assert!(problems.is_empty(), "{problems:?}");
        assert!(summary_markdown().contains("- `kit/door`:"));
        for name in names() {
            assert!(
                crate::API_DOC.contains(&format!("`{name}`")),
                "the scripting reference does not list {name}"
            );
        }
    }
}
