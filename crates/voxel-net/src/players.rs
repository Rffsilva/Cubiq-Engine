//! What a game remembers about each player between sessions: named values
//! (progress, choices made) and items (an inventory of counts). The server
//! keeps one small file per player name in its game folder,
//! `saves/players/<name>.json`, read when they join and written when they
//! leave and every few seconds while something changed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use voxel_api::session::dialogue::{check_key, check_value, truthy};

/// Most named values one player may hold, unless the game says otherwise
/// (`game.set_limits{saved_values = n}`).
pub const MAX_KEYS: usize = 4096;
/// The most a game may let a player hold.
pub const MAX_KEYS_CEILING: usize = 65536;
/// Most different items one player may hold.
pub const MAX_ITEM_KINDS: usize = 64;
/// Most of one item.
pub const MAX_ITEM_COUNT: u32 = 1_000_000_000;
/// Ticks between saves of changed player data (10 seconds).
pub const SAVE_EVERY: u64 = 300;

/// One player's saved values and items.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlayerData {
    #[serde(default)]
    pub data: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub items: BTreeMap<String, u32>,
    /// Most named values (0: [`MAX_KEYS`]); the game's setting, not saved.
    #[serde(skip)]
    pub max_values: usize,
    /// When this file was last written, seconds since 1970 (the computer's
    /// clock). Only the engine reads it: scripts see [`Self::away`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<u64>,
    /// Real seconds between the last write of this player's file and their
    /// joining now (`game.away`); None: a new player. Never negative, also
    /// when the computer's clock was set back. Not saved.
    #[serde(skip)]
    pub away: Option<f64>,
}

/// Seconds since 1970 by the computer's clock.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl PlayerData {
    /// Set a value (None removes it). Returns whether anything changed.
    pub fn set(&mut self, key: &str, value: Option<serde_json::Value>) -> Result<bool, String> {
        check_key(key)?;
        match value {
            None => Ok(self.data.remove(key).is_some()),
            Some(v) => {
                check_value(&v)?;
                if self.data.get(key) == Some(&v) {
                    return Ok(false);
                }
                let max = if self.max_values == 0 { MAX_KEYS } else { self.max_values };
                if !self.data.contains_key(key) && self.data.len() >= max {
                    return Err(format!(
                        "a player holds at most {max} values (game.set_limits{{saved_values = n}} allows up to {MAX_KEYS_CEILING})"
                    ));
                }
                self.data.insert(key.to_string(), v);
                Ok(true)
            }
        }
    }

    pub fn count(&self, item: &str) -> u32 {
        self.items.get(item).copied().unwrap_or(0)
    }

    /// Add `n` of an item; returns how many the player has now.
    pub fn give(&mut self, item: &str, n: u32) -> Result<u32, String> {
        check_key(item)?;
        if n == 0 {
            return Ok(self.count(item));
        }
        if !self.items.contains_key(item) && self.items.len() >= MAX_ITEM_KINDS {
            return Err(format!("a player holds at most {MAX_ITEM_KINDS} different items"));
        }
        let c = self.items.entry(item.to_string()).or_insert(0);
        *c = c.saturating_add(n).min(MAX_ITEM_COUNT);
        Ok(*c)
    }

    /// Take `n` of an item, or nothing (false) when the player has fewer.
    pub fn take(&mut self, item: &str, n: u32) -> bool {
        let have = self.count(item);
        if have < n {
            return false;
        }
        if have == n {
            self.items.remove(item);
        } else if let Some(c) = self.items.get_mut(item) {
            *c = have - n;
        }
        true
    }

    /// A dialogue choice's `if`: a value that is set and not false, 0 or
    /// "", or an item the player holds; "!name" is the opposite.
    pub fn allows(&self, cond: &str) -> bool {
        let (key, want) = match cond.strip_prefix('!') {
            Some(k) => (k, false),
            None => (cond, true),
        };
        let yes = self.data.get(key).is_some_and(truthy) || self.count(key) > 0;
        yes == want
    }

    /// What `{key}` shows in dialogue text: the value, else the item count.
    pub fn text_of(&self, key: &str) -> Option<String> {
        match self.data.get(key) {
            Some(v) => Some(voxel_api::session::dialogue::value_text(v)),
            None => self.items.get(key).map(u32::to_string),
        }
    }
}

/// The folder of player files inside a server's game folder.
pub fn dir(game_dir: &Path) -> PathBuf {
    game_dir.join("saves").join("players")
}

/// A file name for a player name: anything but a-z, 0-9, '-' and '_' is
/// written as %XX, so names can neither leave the folder nor collide on
/// file systems that ignore case.
pub fn file_name(player: &str) -> String {
    let mut s = String::new();
    for b in player.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s.push_str(".json");
    s
}

/// Read a player's data; a player without a file starts empty. A file that
/// cannot be read is kept aside as `<file>.bad` and the player starts
/// empty (the error says so).
pub fn load(game_dir: &Path, player: &str) -> (PlayerData, Option<String>) {
    let p = dir(game_dir).join(file_name(player));
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (PlayerData::default(), None),
        Err(e) => return (PlayerData::default(), Some(format!("{}: {e}", p.display()))),
    };
    match serde_json::from_str::<PlayerData>(&text) {
        Ok(mut d) => {
            d.away = d.saved_at.map(|t| unix_now().saturating_sub(t) as f64);
            // Files edited by hand stay inside the limits.
            d.data.retain(|k, v| check_key(k).is_ok() && check_value(v).is_ok());
            d.items.retain(|k, n| check_key(k).is_ok() && *n > 0);
            while d.data.len() > MAX_KEYS_CEILING {
                d.data.pop_last();
            }
            while d.items.len() > MAX_ITEM_KINDS {
                d.items.pop_last();
            }
            for n in d.items.values_mut() {
                *n = (*n).min(MAX_ITEM_COUNT);
            }
            (d, None)
        }
        Err(e) => {
            let bad = p.with_extension("json.bad");
            let _ = std::fs::rename(&p, &bad);
            (
                PlayerData::default(),
                Some(format!(
                    "saved data of {player} could not be read ({e}); it was moved to {} and they start fresh",
                    bad.display()
                )),
            )
        }
    }
}

/// Write a player's data (the whole file is replaced in one step), with
/// the time it was written ([`PlayerData::saved_at`]).
pub fn save(game_dir: &Path, player: &str, data: &mut PlayerData) -> Result<(), String> {
    let d = dir(game_dir);
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let p = d.join(file_name(player));
    data.saved_at = Some(unix_now());
    let text = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_and_items_keep_their_limits() {
        let mut d = PlayerData::default();
        assert_eq!(d.set("level", Some(json!(3))), Ok(true));
        assert_eq!(d.set("level", Some(json!(3))), Ok(false));
        assert!(d.set("", Some(json!(1))).is_err());
        assert!(d.set("list", Some(json!([1]))).is_err());
        assert!(d.set("long", Some(json!("x".repeat(301)))).is_err());
        assert_eq!(d.set("level", None), Ok(true));
        for i in 0..MAX_KEYS {
            d.set(&format!("k{i}"), Some(json!(true))).unwrap();
        }
        assert!(d.set("one_more", Some(json!(1))).unwrap_err().contains("at most 4096"));
        assert_eq!(d.set("k0", Some(json!(false))), Ok(true), "changing a value is always fine");

        assert_eq!(d.give("coin", 5), Ok(5));
        assert_eq!(d.give("coin", u32::MAX), Ok(MAX_ITEM_COUNT));
        assert!(!d.take("key", 1));
        assert!(d.take("coin", MAX_ITEM_COUNT - 2));
        assert_eq!(d.count("coin"), 2);
        assert!(!d.take("coin", 3), "never takes part of what was asked");
        assert!(d.take("coin", 2));
        assert!(d.items.is_empty());
        for i in 0..MAX_ITEM_KINDS {
            d.give(&format!("i{i}"), 1).unwrap();
        }
        assert!(d.give("more", 1).is_err());
    }

    #[test]
    fn conditions_read_values_and_items() {
        let mut d = PlayerData::default();
        assert!(!d.allows("met") && d.allows("!met"));
        d.set("met", Some(json!(true))).unwrap();
        d.set("zero", Some(json!(0))).unwrap();
        d.give("key", 1).unwrap();
        assert!(d.allows("met") && !d.allows("!met") && !d.allows("zero") && d.allows("key"));
        assert_eq!(d.text_of("key").as_deref(), Some("1"));
        assert_eq!(d.text_of("nope"), None);
    }

    #[test]
    fn files_survive_odd_names_and_damage() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(file_name("Ann/../x y"), "%41nn%2F%2E%2E%2Fx%20y.json");
        let mut d = PlayerData::default();
        d.set("level", Some(json!(2))).unwrap();
        d.give("coin", 3).unwrap();
        save(dir.path(), "Ann/../x", &mut d).unwrap();
        let (mut back, problem) = load(dir.path(), "Ann/../x");
        assert!(back.away.is_some_and(|a| (0.0..5.0).contains(&a)), "{:?}", back.away);
        back.away = None;
        assert_eq!((back, problem), (d, None));
        assert_eq!(load(dir.path(), "ann"), (PlayerData::default(), None));
        let p = super::dir(dir.path()).join(file_name("bob"));
        std::fs::write(&p, "{ not json").unwrap();
        let (got, err) = load(dir.path(), "bob");
        assert_eq!(got, PlayerData::default());
        assert!(err.unwrap().contains("start fresh"));
        assert!(p.with_extension("json.bad").exists() && !p.exists());
    }
}
