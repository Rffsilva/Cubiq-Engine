//! The quest log a player's client is shown, worked out from the player's
//! saved data and the game's quest files (see `voxel_api::session::quests`
//! for the data keys), and the values the built-in inventory screen shows.

use std::collections::{BTreeMap, HashMap};

use voxel_api::Session;
use voxel_api::session::quests::{self, Quest};

use crate::players::PlayerData;
use crate::proto::QuestView;

/// Item lines the inventory screen has values for.
pub const ITEM_LINES: usize = 12;
/// Quest lines the inventory screen has values for.
pub const QUEST_LINES: usize = 6;
/// The screen players open with the inventory key (I). A project file
/// `assets/ui/inventory.glass` (or `.toml`) replaces the engine's own.
pub const INVENTORY_SCREEN: &str = voxel_ui::INVENTORY;

/// Quest files read so far (None: no such quest, or it has problems).
pub type QuestCache = HashMap<String, Option<Quest>>;

fn number(data: &PlayerData, key: &str) -> u32 {
    data.data.get(key).and_then(|v| v.as_f64()).map_or(0, |n| n.clamp(0.0, 1e9) as u32)
}

/// The quests a player has started: active ones first, then finished
/// ones, each group by name.
pub fn log(session: &Session, data: &PlayerData, cache: &mut QuestCache) -> Vec<QuestView> {
    let mut out = Vec::new();
    for (k, v) in data.data.range(quests::KEY_PREFIX.to_string()..) {
        let Some(name) = k.strip_prefix(quests::KEY_PREFIX) else { break };
        let done = match v.as_str() {
            Some(quests::ACTIVE) => false,
            Some(quests::DONE) => true,
            _ => continue,
        };
        let q = cache
            .entry(name.to_string())
            .or_insert_with(|| session.quest_get(name).ok().filter(|q| q.problems().is_empty()));
        let Some(q) = q else { continue };
        let steps = q.steps.len() as u32;
        let step = if done {
            steps
        } else {
            number(data, &quests::key_step(name)).clamp(1, steps)
        };
        let s = &q.steps[step as usize - 1];
        let need = s.need();
        out.push(QuestView {
            name: name.to_string(),
            title: q.title.clone(),
            description: q.description.clone(),
            done,
            step,
            steps,
            text: if done { String::new() } else { s.line() },
            have: if done {
                need
            } else {
                number(data, &quests::key_count(name)).min(need)
            },
            need,
        });
    }
    out.sort_by(|a, b| (a.done, &a.name).cmp(&(b.done, &b.name)));
    out
}

/// One quest as a line of the log: "Title: step text (1/3)".
pub fn line(q: &QuestView) -> String {
    if q.done {
        return format!("{} (done)", q.title);
    }
    if q.need > 1 {
        format!("{}: {} ({}/{})", q.title, q.text, q.have, q.need)
    } else {
        format!("{}: {}", q.title, q.text)
    }
}

/// An item's name as people read it: "healing_herb" is "Healing herb".
fn spoken(item: &str) -> String {
    let t = item.replace(['_', '-'], " ");
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The values the inventory screen shows, on top of the values the game
/// set for the player's own screen: `items` (one per line) and `quests`
/// (title, then the step on a second line),
/// `item_1`... and `quest_1`... (single lines), `item_count`,
/// `quest_count` (active quests), `quests_done`, and `no_items` /
/// `no_quests` (true when there are none), and `inventory_key` (`key`: what
/// closes the screen). For lists in Glass: `bag` (`icon`, `name`, `count`),
/// `log` (active quests: `title`, `about`, `text`, `have`, `need`, `part`)
/// and `done` (`title`, `about`). `picture` finds an item's picture.
pub fn inventory_values(
    items: &BTreeMap<String, u32>,
    quests: &[QuestView],
    game: &BTreeMap<String, serde_json::Value>,
    key: &str,
    picture: &dyn Fn(&str) -> String,
) -> BTreeMap<String, serde_json::Value> {
    use serde_json::json;
    let mut v = game.clone();
    let item_lines: Vec<String> = items.iter().map(|(k, n)| format!("{k}  x{n}")).collect();
    let active: Vec<&QuestView> = quests.iter().filter(|q| !q.done).collect();
    let quest_lines: Vec<String> = active.iter().map(|q| line(q)).collect();
    let cut = |lines: &[String], max: usize| {
        let mut t = lines.iter().take(max).cloned().collect::<Vec<_>>().join("\n");
        if lines.len() > max {
            t.push_str(&format!("\n... and {} more", lines.len() - max));
        }
        t
    };
    v.insert("items".into(), json!(cut(&item_lines, ITEM_LINES)));
    // In the block each quest takes two lines, so long texts fit.
    let blocks: Vec<String> = active
        .iter()
        .map(|q| match line(q).split_once(": ") {
            Some((title, rest)) => format!("{title}\n   {rest}"),
            None => line(q),
        })
        .collect();
    v.insert("quests".into(), json!(cut(&blocks, QUEST_LINES)));
    for i in 0..ITEM_LINES {
        match item_lines.get(i) {
            Some(l) => v.insert(format!("item_{}", i + 1), json!(l)),
            None => v.remove(&format!("item_{}", i + 1)),
        };
    }
    for i in 0..QUEST_LINES {
        match quest_lines.get(i) {
            Some(l) => v.insert(format!("quest_{}", i + 1), json!(l)),
            None => v.remove(&format!("quest_{}", i + 1)),
        };
    }
    let bag = items
        .iter()
        .map(|(k, n)| json!({"icon": picture(k), "item": k, "name": spoken(k), "count": n}));
    v.insert("bag".into(), bag.collect());
    let log = active.iter().map(|q| {
        json!({"title": q.title, "about": q.description, "text": q.text, "have": q.have, "need": q.need,
               "part": format!("{} of {}", q.have, q.need)})
    });
    v.insert("log".into(), log.collect());
    let done = quests.iter().filter(|q| q.done);
    let done = done.map(|q| json!({"title": q.title, "about": q.description}));
    v.insert("done".into(), done.collect());
    v.insert("inventory_key".into(), json!(key));
    v.insert("item_count".into(), json!(items.len()));
    v.insert("quest_count".into(), json!(active.len()));
    v.insert("quests_done".into(), json!(quests.len() - active.len()));
    v.insert("no_items".into(), json!(items.is_empty()));
    v.insert("no_quests".into(), json!(active.is_empty()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inventory_screen_gets_lines_and_counts() {
        let items = BTreeMap::from([("coin".to_string(), 3), ("sword".to_string(), 1)]);
        let q = |name: &str, done: bool, need: u32| QuestView {
            name: name.into(),
            title: name.to_uppercase(),
            description: String::new(),
            done,
            step: 1,
            steps: 2,
            text: "Find herbs".into(),
            have: 1,
            need,
        };
        let quests = [q("herbs", false, 3), q("talk", false, 1), q("old", true, 1)];
        let game = BTreeMap::from([("score".to_string(), serde_json::json!(7))]);
        let v = inventory_values(&items, &quests, &game, "I", &|n| n.to_uppercase());
        assert_eq!(v["items"], "coin  x3\nsword  x1");
        assert_eq!(v["quests"], "HERBS\n   Find herbs (1/3)\nTALK\n   Find herbs");
        assert_eq!(
            (&v["item_2"], &v["quest_1"]),
            (&serde_json::json!("sword  x1"), &serde_json::json!("HERBS: Find herbs (1/3)"))
        );
        assert_eq!(
            (v["item_count"].as_u64(), v["quest_count"].as_u64(), v["quests_done"].as_u64()),
            (Some(2), Some(2), Some(1))
        );
        assert_eq!(
            (&v["no_items"], &v["no_quests"], &v["score"]),
            (&serde_json::json!(false), &serde_json::json!(false), &serde_json::json!(7))
        );
        assert!(!v.contains_key("item_3"));
        let v = inventory_values(&BTreeMap::new(), &[], &BTreeMap::new(), "I", &|n| n.into());
        assert_eq!(
            (&v["no_items"], &v["no_quests"], &v["items"]),
            (&serde_json::json!(true), &serde_json::json!(true), &serde_json::json!(""))
        );
        // The engine's own screen uses these values only, and says what is
        // missing.
        let v = inventory_values(&items, &quests, &game, "I", &|n| n.to_uppercase());
        assert_eq!(
            v["bag"][0],
            serde_json::json!({"icon": "COIN", "item": "coin", "name": "Coin", "count": 3})
        );
        assert_eq!(
            (&v["log"][0]["part"], &v["done"][0]["title"]),
            (&serde_json::json!("1 of 3"), &serde_json::json!("OLD"))
        );
        let text = voxel_ui::builtin(INVENTORY_SCREEN, "ember").unwrap();
        assert!(text.contains("\nlook ember\n"));
        let l = voxel_ui::glass::read(&text, &|_| None, voxel_ui::glass::fonts(&[])).unwrap();
        for name in l.value_names() {
            assert!(v.contains_key(&name), "{name}");
        }
        let words = |v: &BTreeMap<String, serde_json::Value>| {
            let all = l.place(1920.0, 1080.0, v).into_iter().map(|p| p.text);
            all.collect::<Vec<_>>().join("|")
        };
        assert!(words(&v).contains("Sword") && words(&v).contains("1 of 3"), "{}", words(&v));
        let none = inventory_values(&BTreeMap::new(), &[], &BTreeMap::new(), "I", &|n| n.into());
        assert!(
            words(&none).contains("Nothing yet") && words(&none).contains("No quest right now"),
            "{}",
            words(&none)
        );
    }
}
