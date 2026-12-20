//! Which keys do what in a game. Every control has a default (WASD, Space,
//! E, F, Q, I, Esc, the number keys...) and a game changes any of them
//! with `game.set_keys`, for every player or one: nothing is reserved.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The controls, their default keys and what they do.
pub const CONTROLS: &[(&str, &[&str], &str)] = &[
    ("forward", &["W"], "walk forward"),
    ("back", &["S"], "walk back"),
    ("left", &["A"], "walk left"),
    ("right", &["D"], "walk right"),
    ("jump", &["Space"], "jump (held)"),
    ("run", &["Shift"], "run (held)"),
    (
        "primary",
        &["F", "MouseLeft"],
        "attack, use or mine (\"primary\" action, held for mining)",
    ),
    ("secondary", &["MouseRight"], "the other button (\"secondary\" action, held too)"),
    ("interact", &["E"], "talk, open, pick up (\"interact\" action)"),
    ("drop", &["Q"], "\"drop\" action"),
    (
        "inventory",
        &["I"],
        "open the engine's inventory, or the \"inventory\" action with game.set_inventory(p, false)",
    ),
    (
        "menu",
        &["Escape"],
        "pause (the mouse is freed; again quits), or the \"menu\" action with own_menu",
    ),
    ("key1", &["1"], "\"key1\" action (hotbar, abilities)"),
    ("key2", &["2"], "\"key2\" action"),
    ("key3", &["3"], "\"key3\" action"),
    ("key4", &["4"], "\"key4\" action"),
    ("key5", &["5"], "\"key5\" action"),
    ("key6", &["6"], "\"key6\" action"),
    ("key7", &["7"], "\"key7\" action"),
    ("key8", &["8"], "\"key8\" action"),
    ("key9", &["9"], "\"key9\" action"),
    ("key0", &["0"], "\"key0\" action"),
];

/// Names of keys a control may use: letters, digits, F1 to F12, these
/// named keys, and the mouse buttons.
const NAMED: &[&str] = &[
    "Space",
    "Enter",
    "Tab",
    "Escape",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "Up",
    "Down",
    "Left",
    "Right",
    "Comma",
    "Period",
    "Minus",
    "Plus",
    "Equals",
    "Semicolon",
    "Slash",
    "Backslash",
    "OpenBracket",
    "CloseBracket",
    "Backtick",
    "Quote",
    "Shift",
    "Ctrl",
    "Alt",
    "MouseLeft",
    "MouseRight",
    "MouseMiddle",
];

/// A key's name as the engine writes it ("w" is "W", "esc" "Escape",
/// "arrowup" "Up"), or None for a key it does not know.
pub fn key_name(name: &str) -> Option<String> {
    let n = name.trim();
    if n.chars().count() == 1 {
        let c = n.chars().next()?.to_ascii_uppercase();
        return (c.is_ascii_alphanumeric()).then(|| c.to_string());
    }
    let l = n.to_ascii_lowercase();
    let alias = match l.as_str() {
        "esc" => "escape",
        "arrowup" => "up",
        "arrowdown" => "down",
        "arrowleft" => "left",
        "arrowright" => "right",
        "control" => "ctrl",
        "return" => "enter",
        "lmb" | "mouse1" => "mouseleft",
        "rmb" | "mouse2" => "mouseright",
        "mmb" | "mouse3" => "mousemiddle",
        other => other,
    };
    if let Some(f) = alias.strip_prefix('f')
        && let Ok(k) = f.parse::<u8>()
        && (1..=12).contains(&k)
    {
        return Some(format!("F{k}"));
    }
    NAMED.iter().find(|k| k.eq_ignore_ascii_case(alias)).map(|k| k.to_string())
}

/// The keys a game set. Only the controls it changed are kept; the rest
/// use their defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Keys {
    /// Control name (see [`CONTROLS`]) -> its keys; empty: no key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bind: BTreeMap<String, Vec<String>>,
    /// The menu key no longer pauses or quits: it reaches scripts as the
    /// `"menu"` action, for the game's own pause screen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_menu: bool,
}

impl Keys {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The keys of a control now.
    pub fn keys(&self, control: &str) -> Vec<String> {
        match self.bind.get(control) {
            Some(k) => k.clone(),
            None => CONTROLS
                .iter()
                .find(|c| c.0 == control)
                .map(|c| c.1.iter().map(|k| k.to_string()).collect())
                .unwrap_or_default(),
        }
    }

    /// Set a control's keys (names checked). An empty list unbinds it.
    pub fn set(&mut self, control: &str, keys: &[String]) -> Result<(), String> {
        let Some(c) = CONTROLS.iter().find(|c| c.0 == control) else {
            return Err(format!(
                "there is no control '{control}' (controls: {})",
                CONTROLS.iter().map(|c| c.0).collect::<Vec<_>>().join(", ")
            ));
        };
        let mut out = Vec::new();
        for k in keys {
            let n = key_name(k).ok_or_else(|| {
                format!(
                    "'{k}' is not a key the engine knows (letters, digits, F1 to F12, {})",
                    NAMED.join(", ")
                )
            })?;
            if !out.contains(&n) {
                out.push(n);
            }
        }
        if out.iter().map(String::as_str).eq(c.1.iter().copied()) {
            self.bind.remove(control);
        } else {
            self.bind.insert(control.to_string(), out);
        }
        Ok(())
    }

    /// Every control with its keys now, for scripts and tools.
    pub fn all(&self) -> Vec<(&'static str, Vec<String>)> {
        CONTROLS.iter().map(|c| (c.0, self.keys(c.0))).collect()
    }

    /// The control a key starts, for hints ("E" -> "interact").
    pub fn first_key(&self, control: &str) -> String {
        self.keys(control).into_iter().next().unwrap_or_else(|| "(none)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_changes() {
        assert_eq!(key_name("w").as_deref(), Some("W"));
        assert_eq!(key_name("esc").as_deref(), Some("Escape"));
        assert_eq!(key_name("ArrowUp").as_deref(), Some("Up"));
        assert_eq!(key_name("f5").as_deref(), Some("F5"));
        assert_eq!(key_name("f13"), None);
        assert_eq!(key_name("banana"), None);
        let mut k = Keys::default();
        assert_eq!(k.keys("interact"), ["E"]);
        k.set("interact", &["r".into(), "Enter".into()]).unwrap();
        assert_eq!(k.keys("interact"), ["R", "Enter"]);
        k.set("drop", &[]).unwrap();
        assert!(k.keys("drop").is_empty());
        k.set("interact", &["E".into()]).unwrap();
        assert!(!k.bind.contains_key("interact"), "back to the default");
        assert!(k.set("fly", &[]).is_err());
        assert!(k.set("jump", &["Hyper".into()]).is_err());
        assert_eq!(k.all().len(), CONTROLS.len());
    }
}
