//! Looping sounds scripts keep playing (`game.loop`): rain, birds by day,
//! the hum of a cave, a boss fight's music. Each plays in a named slot
//! ("weather", "place", "music"); putting another sound in the slot
//! crossfades to it, putting none fades it out. A slot is for everyone or
//! for one player, and plays everywhere (inside the head), at a place or on
//! an entity. Clients keep them playing; the server only says what plays.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_sim::EntityId;

/// Most slots at once that everyone hears, and most of each player's own
/// (counted apart, so 32 players can each have their own ambience).
pub const MAX_LOOPS: usize = 32;
/// Longest fade, seconds.
pub const MAX_FADE: f32 = 60.0;

/// One slot and what plays in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LoopView {
    /// The slot: "weather", "place", "music"...
    pub slot: String,
    /// The sound (built-in or project); empty: silence (fading out).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// 0 to 1.
    pub volume: f32,
    /// How high and fast it plays: 1 as made, 2 an octave up, 0.5 one down.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub pitch: f32,
    /// Seconds a change to this slot takes (crossfade, fade in or out).
    pub fade: f32,
    /// Played at this place (heard nearby only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    /// Played on this entity, following it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// Only this player hears it; it then stands in for a slot of the same
    /// name that everyone hears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<u32>,
    /// Which volume group it plays in (`game.set_volume`); None: "effects".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

fn one() -> f32 {
    1.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

impl LoopView {
    /// "place: cave_drip (volume 0.3, at [1.0, 2.0, 3.0])", "weather: silent".
    pub fn describe(&self) -> String {
        if self.name.is_empty() {
            return format!("{}: silent", self.slot);
        }
        let mut t = format!("{}: {} (volume {:.2}", self.slot, self.name, self.volume);
        if self.pitch != 1.0 {
            t.push_str(&format!(", pitch {:.2}", self.pitch));
        }
        if let Some(p) = self.pos {
            t.push_str(&format!(", at [{:.1}, {:.1}, {:.1}]", p[0], p[1], p[2]));
        }
        if let Some(e) = self.entity {
            t.push_str(&format!(", on entity {e}"));
        }
        if let Some(g) = &self.group {
            t.push_str(&format!(", group {g}"));
        }
        t.push(')');
        t
    }
}

/// The slots scripts set.
#[derive(Clone, Debug, Default)]
pub struct Loops {
    pub list: Vec<LoopView>,
    /// Counts changes, so clients are sent the list only when it changed.
    pub changes: u64,
}

impl Loops {
    /// Put `l` in its slot (for its player), replacing what was there.
    /// Err when [`MAX_LOOPS`] slots of the same owner (everyone, or that
    /// player) are already in use.
    pub fn set(&mut self, l: LoopView) -> Result<(), String> {
        match self.list.iter_mut().find(|x| x.slot == l.slot && x.player == l.player) {
            Some(x) if *x == l => return Ok(()),
            Some(x) => *x = l,
            None => {
                if self.list.iter().filter(|x| x.player == l.player).count() >= MAX_LOOPS {
                    // A silent slot of the same owner can make way.
                    match self.list.iter().position(|x| x.player == l.player && x.name.is_empty()) {
                        Some(i) => {
                            self.list.remove(i);
                        }
                        None => {
                            return Err(match l.player {
                                Some(_) => format!("this player's {MAX_LOOPS} sound slots are already in use"),
                                None => format!("{MAX_LOOPS} sound slots everyone hears are already in use"),
                            });
                        }
                    }
                }
                self.list.push(l);
            }
        }
        self.changes += 1;
        Ok(())
    }

    /// Forget a slot (for one player, or the slot everyone hears), so a
    /// player hears everyone's slot again. True if it was there.
    pub fn remove(&mut self, slot: &str, player: Option<u32>) -> bool {
        let before = self.list.len();
        self.list.retain(|x| !(x.slot == slot && x.player == player));
        let gone = self.list.len() != before;
        if gone {
            self.changes += 1;
        }
        gone
    }

    /// What one player hears: everyone's slots, with their own standing
    /// in for slots of the same name.
    pub fn for_player(&self, player: EntityId) -> Vec<LoopView> {
        let me = Some(player.0);
        let mut out: Vec<LoopView> = Vec::new();
        for l in &self.list {
            if l.player.is_some() && l.player != me {
                continue;
            }
            match out.iter_mut().find(|x| x.slot == l.slot) {
                // The player's own wins.
                Some(x) if l.player.is_some() => *x = l.clone(),
                Some(_) => {}
                None => out.push(l.clone()),
            }
        }
        out
    }

    /// Slots on an entity that is gone, or of a player who left, are
    /// dropped.
    pub fn forget_entity(&mut self, id: u32) {
        let before = self.list.len();
        self.list.retain(|x| x.entity != Some(id) && x.player != Some(id));
        if self.list.len() != before {
            self.changes += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(slot: &str, name: &str, player: Option<u32>) -> LoopView {
        LoopView {
            slot: slot.into(),
            name: name.into(),
            volume: 0.5,
            pitch: 1.0,
            fade: 1.0,
            pos: None,
            entity: None,
            player,
            group: None,
        }
    }

    #[test]
    fn a_players_slot_stands_in_for_everyones() {
        let mut s = Loops::default();
        s.set(l("place", "birds", None)).unwrap();
        s.set(l("weather", "rain", None)).unwrap();
        s.set(l("place", "cave", Some(7))).unwrap();
        let me = s.for_player(EntityId(7));
        assert_eq!(me.len(), 2);
        assert_eq!(me.iter().find(|x| x.slot == "place").unwrap().name, "cave");
        let other = s.for_player(EntityId(8));
        assert_eq!(other.iter().find(|x| x.slot == "place").unwrap().name, "birds");
        // Back outside: the player's own slot goes, everyone's is heard again.
        let n = s.changes;
        assert!(s.remove("place", Some(7)));
        assert!(s.changes > n);
        assert_eq!(s.for_player(EntityId(7)).iter().find(|x| x.slot == "place").unwrap().name, "birds");
        // The same again changes nothing.
        let n = s.changes;
        s.set(l("weather", "rain", None)).unwrap();
        assert_eq!(s.changes, n);
    }

    #[test]
    fn slots_are_limited_but_silent_ones_make_way() {
        let mut s = Loops::default();
        for i in 0..MAX_LOOPS {
            s.set(l(&format!("s{i}"), "x", None)).unwrap();
        }
        assert!(s.set(l("more", "x", None)).is_err());
        s.set(l("s3", "", None)).unwrap();
        s.set(l("more", "x", None)).unwrap();
        assert_eq!(s.list.len(), MAX_LOOPS);
        assert!(s.list.iter().all(|x| x.slot != "s3"));
        // Each player has slots of their own (dev team issue #119): 32
        // players with two each fit beside everyone's full set.
        for p in 0..32 {
            s.set(l("waves", "x", Some(p))).unwrap();
            s.set(l("wind", "x", Some(p))).unwrap();
        }
        for i in 2..MAX_LOOPS {
            s.set(l(&format!("own{i}"), "x", Some(5))).unwrap();
        }
        let e = s.set(l("one_more", "x", Some(5))).unwrap_err();
        assert!(e.contains("this player's"), "{e}");
        s.set(l("one_more", "x", Some(6))).unwrap();
        // A player who leaves takes their slots along.
        s.forget_entity(5);
        assert!(s.list.iter().all(|x| x.player != Some(5)));
    }
}
