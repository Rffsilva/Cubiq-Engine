//! NPCs that answer in their own words, on a budget.
//!
//! A game describes its talking characters in `npc_ai.toml` (personas:
//! who they are, what they know, quick rule replies and fallback lines)
//! and how much it may spend (calls a minute, per player, per game). A
//! script asks with `game.ask(persona, player, text, fn(reply, info))`.
//!
//! The answer comes from, in order: a matching rule (free, instant); a
//! language model through the live [`Brain`] the game server installed,
//! while the budget allows; otherwise a fallback line. The callback
//! always runs, so a game never waits forever, and `info.source` says
//! which it was. Tests, playtests and bots never install a live brain, so
//! they stay deterministic and free.
//!
//! The live brain runs outside the simulation (see the voxel-brain crate):
//! [`Brain::send`] hands it a question and [`Brain::take`] collects
//! answers on later ticks.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The settings file, in the project folder.
pub const FILE: &str = "npc_ai.toml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// Rules and fallback lines only: no model, no cost.
    #[default]
    Rules,
    /// Claude through the Anthropic API, on the game server (its
    /// ANTHROPIC_API_KEY; players never see it).
    Claude,
}

/// A talking character.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Persona {
    /// Who they are and how they talk, in a few sentences.
    pub who: String,
    /// What they know about the game (where things are, what to do).
    pub facts: Vec<String>,
    /// Replies without a model: the first rule with a word in the
    /// player's text answers.
    pub rules: Vec<Rule>,
    /// Lines used when no model answers (rules provider, over budget, an
    /// error); taken in turn.
    pub fallback: Vec<String>,
    /// Exchanges remembered per player and sent with the next question.
    pub memory: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Words (lower case) that trigger it.
    pub when: Vec<String>,
    pub say: String,
}

/// `npc_ai.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct NpcAi {
    pub provider: Provider,
    /// Model id for the claude provider.
    pub model: String,
    /// How hard the model thinks: low (fast, cheap; good for chat),
    /// medium or high.
    pub effort: String,
    /// Longest reply, characters (cut there).
    pub max_reply_chars: u32,
    /// Most tokens the model may write per reply.
    pub max_output_tokens: u32,
    /// Longest player text sent, characters.
    pub max_input_chars: u32,
    /// Model calls a minute for the whole game.
    pub calls_per_minute: u32,
    /// Model calls a minute for one player.
    pub calls_per_player_per_minute: u32,
    /// Model calls in one game session (server run).
    pub max_calls: u32,
    /// Seconds to wait for the model before using a fallback line.
    pub timeout_s: f32,
    pub persona: BTreeMap<String, Persona>,
}

impl Default for NpcAi {
    fn default() -> Self {
        Self {
            provider: Provider::Rules,
            model: "claude-opus-5-5".into(),
            effort: "low".into(),
            max_reply_chars: 280,
            max_output_tokens: 400,
            max_input_chars: 400,
            calls_per_minute: 20,
            calls_per_player_per_minute: 4,
            max_calls: 300,
            timeout_s: 15.0,
            persona: BTreeMap::new(),
        }
    }
}

impl NpcAi {
    /// An example to start from.
    pub fn example() -> Self {
        let mut p = BTreeMap::new();
        p.insert(
            "baker".into(),
            Persona {
                who: "Mira, the village baker: warm, a little nosy, talks about bread a lot.".into(),
                facts: vec![
                    "The well is in the middle of the village.".into(),
                    "Three coins are hidden in the cave north of the village.".into(),
                ],
                rules: vec![Rule {
                    when: vec!["hello".into(), "hi".into(), "hey".into()],
                    say: "Hello, dear! Fresh bread today.".into(),
                }],
                fallback: vec!["Mm? Sorry, the oven needs me.".into(), "Ask me again later, dear.".into()],
                memory: 4,
            },
        );
        Self {
            persona: p,
            ..Self::default()
        }
    }

    /// Check it, naming the first field that is wrong.
    pub fn validate(&self) -> Result<(), (String, String)> {
        let bad = |f: &str, m: &str| Err((f.to_string(), m.to_string()));
        if self.model.trim().is_empty() {
            return bad("model", "give a model id");
        }
        if !["low", "medium", "high"].contains(&self.effort.as_str()) {
            return bad("effort", "low, medium or high");
        }
        if !(20..=2000).contains(&self.max_reply_chars) {
            return bad("max_reply_chars", "20 to 2000");
        }
        if !(16..=4000).contains(&self.max_output_tokens) {
            return bad("max_output_tokens", "16 to 4000");
        }
        if !(10..=4000).contains(&self.max_input_chars) {
            return bad("max_input_chars", "10 to 4000");
        }
        if self.calls_per_minute > 600 || self.calls_per_player_per_minute > 120 {
            return bad("calls_per_minute", "at most 600 a minute (120 per player)");
        }
        if !(self.timeout_s.is_finite() && (1.0..=120.0).contains(&self.timeout_s)) {
            return bad("timeout_s", "1 to 120 seconds");
        }
        if self.persona.len() > 64 {
            return bad("persona", "at most 64 personas");
        }
        for (name, p) in &self.persona {
            let f = format!("persona.{name}");
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
            {
                return Err((f, "names are a-z, 0-9, '-', '_'".into()));
            }
            if p.who.trim().is_empty() {
                return Err((format!("{f}.who"), "say who they are".into()));
            }
            if p.who.len() + p.facts.iter().map(String::len).sum::<usize>() > 8000 {
                return Err((format!("{f}.facts"), "who and facts together at most 8000 characters".into()));
            }
            if p.memory > 20 {
                return Err((format!("{f}.memory"), "at most 20 exchanges".into()));
            }
            for (i, r) in p.rules.iter().enumerate() {
                if r.when.is_empty() || r.say.trim().is_empty() {
                    return Err((format!("{f}.rules[{i}]"), "give `when` words and a `say` line".into()));
                }
            }
        }
        Ok(())
    }

    /// The settings of the project at `root`, or None without a file.
    pub fn load(root: &Path) -> Result<Option<Self>, String> {
        let p = root.join(FILE);
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{FILE}: {e}")),
        };
        let ai: Self = toml::from_str(&text).map_err(|e| format!("{FILE}: {e}"))?;
        ai.validate().map_err(|(f, m)| format!("{FILE}: {f}: {m}"))?;
        Ok(Some(ai))
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// The system prompt for a persona.
    pub fn system(&self, persona: &Persona) -> String {
        let mut s = format!(
            "You are a character in a video game. Stay in character and answer the player in plain speech, \
             at most {} characters, with no stage directions, lists or markup. If they ask about things you \
             do not know, say so in character. Never claim to be an AI.\n\nWho you are: {}",
            self.max_reply_chars, persona.who
        );
        if !persona.facts.is_empty() {
            s.push_str("\n\nWhat you know:");
            for f in &persona.facts {
                s.push_str("\n- ");
                s.push_str(f);
            }
        }
        s
    }
}

impl Persona {
    /// The first rule with a word in `text`.
    pub fn rule_reply(&self, text: &str) -> Option<&str> {
        let t = text.to_lowercase();
        let words: Vec<&str> = t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        self.rules
            .iter()
            .find(|r| r.when.iter().any(|w| words.contains(&w.as_str())))
            .map(|r| r.say.as_str())
    }
}

/// One question for the live brain.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AskRequest {
    pub id: u64,
    pub model: String,
    pub effort: String,
    pub max_output_tokens: u32,
    pub system: String,
    /// Earlier exchanges with this player: (player, character).
    pub history: Vec<(String, String)>,
    pub text: String,
}

/// The live brain's answer.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct AskReply {
    pub id: u64,
    /// None when it failed (see `error`).
    pub text: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub error: Option<String>,
}

/// A language model the game server can ask, outside the simulation.
pub trait Brain: Send + Sync {
    /// Start answering; must not block.
    fn send(&self, req: AskRequest);
    /// Answers that arrived since the last call.
    fn take(&self) -> Vec<AskReply>;
}

static LIVE: Mutex<Option<Arc<dyn Brain>>> = Mutex::new(None);

/// Install (or remove) the live brain for this process. Game servers do
/// this; tools, tests and bots do not, so they stay free and repeatable.
pub fn set_live_brain(b: Option<Arc<dyn Brain>>) {
    *LIVE.lock().unwrap_or_else(|e| e.into_inner()) = b;
}

pub fn live_brain() -> Option<Arc<dyn Brain>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A brain that answers from a fixed list in order, for tests.
#[derive(Default)]
pub struct CannedBrain {
    pub replies: Mutex<std::collections::VecDeque<String>>,
    pub sent: Mutex<Vec<AskRequest>>,
    ready: Mutex<Vec<AskReply>>,
}

impl CannedBrain {
    pub fn new(replies: &[&str]) -> Self {
        Self {
            replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()),
            ..Self::default()
        }
    }
}

impl Brain for CannedBrain {
    fn send(&self, req: AskRequest) {
        let text = self.replies.lock().unwrap().pop_front();
        let r = AskReply {
            id: req.id,
            error: text.is_none().then(|| "no more canned replies".to_string()),
            input_tokens: (req.system.len() + req.text.len()) as u64 / 4,
            output_tokens: text.as_ref().map_or(0, |t| t.len() as u64 / 4),
            text,
        };
        self.sent.lock().unwrap().push(req);
        self.ready.lock().unwrap().push(r);
    }
    fn take(&self) -> Vec<AskReply> {
        std::mem::take(&mut *self.ready.lock().unwrap())
    }
}

/// Counts model calls against the budget, by tick (deterministic).
#[derive(Debug, Default)]
pub(crate) struct Budget {
    /// Ticks of calls in the last minute, all players.
    recent: std::collections::VecDeque<u64>,
    per_player: std::collections::HashMap<u32, std::collections::VecDeque<u64>>,
    pub(crate) total: u32,
}

impl Budget {
    /// Spend one call at `tick` if the settings allow; else why not.
    pub(crate) fn try_spend(&mut self, ai: &NpcAi, tick: u64, player: Option<u32>, tick_hz: u64) -> Result<(), String> {
        let minute = 60 * tick_hz;
        let cut = tick.saturating_sub(minute);
        while self.recent.front().is_some_and(|t| *t <= cut && tick >= minute) {
            self.recent.pop_front();
        }
        if self.total >= ai.max_calls {
            return Err(format!("budget: {} model calls this game", ai.max_calls));
        }
        if self.recent.len() as u32 >= ai.calls_per_minute {
            return Err(format!("budget: {} model calls a minute", ai.calls_per_minute));
        }
        if let Some(p) = player {
            let q = self.per_player.entry(p).or_default();
            while q.front().is_some_and(|t| *t <= cut && tick >= minute) {
                q.pop_front();
            }
            if q.len() as u32 >= ai.calls_per_player_per_minute {
                return Err(format!(
                    "budget: {} model calls a minute per player",
                    ai.calls_per_player_per_minute
                ));
            }
            q.push_back(tick);
        }
        self.recent.push_back(tick);
        self.total += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_round_trips_and_validates() {
        let ex = NpcAi::example();
        ex.validate().unwrap();
        let back: NpcAi = toml::from_str(&ex.to_toml()).unwrap();
        assert_eq!(back, ex);
        assert_eq!(ex.persona["baker"].rule_reply("Hi there!"), Some("Hello, dear! Fresh bread today."));
        assert_eq!(ex.persona["baker"].rule_reply("where is the cave"), None);
        let mut bad = ex.clone();
        bad.persona.get_mut("baker").unwrap().who.clear();
        assert_eq!(bad.validate().unwrap_err().0, "persona.baker.who");
    }

    #[test]
    fn budget_limits_per_minute_player_and_game() {
        let ai = NpcAi {
            calls_per_minute: 3,
            calls_per_player_per_minute: 2,
            max_calls: 5,
            ..NpcAi::default()
        };
        let mut b = Budget::default();
        assert!(b.try_spend(&ai, 10, Some(1), 30).is_ok());
        assert!(b.try_spend(&ai, 11, Some(1), 30).is_ok());
        assert!(b.try_spend(&ai, 12, Some(1), 30).unwrap_err().contains("per player"));
        assert!(b.try_spend(&ai, 13, Some(2), 30).is_ok());
        assert!(b.try_spend(&ai, 14, Some(3), 30).unwrap_err().contains("a minute"));
        // A minute later there is room again, until the game total.
        assert!(b.try_spend(&ai, 10 + 1800, Some(3), 30).is_ok());
        assert!(b.try_spend(&ai, 11 + 1800, Some(4), 30).is_ok());
        assert!(b.try_spend(&ai, 12 + 1800, Some(5), 30).unwrap_err().contains("this game"));
    }
}
