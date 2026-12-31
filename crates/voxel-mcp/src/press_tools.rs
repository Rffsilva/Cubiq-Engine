//! `play_press`: every button of the screens a bot is shown, pressed one
//! after the other at a person's pace.
//!
//! Agents test a screen by clicking at once after it opens. A person reads
//! first, and that is when a clock, a changed price or another script has
//! already moved on: buttons that work for a bot in a hurry can be dead for
//! everyone else.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::{ApiError, ApiResult, Cancel};

use crate::play::{BotInput, PlaySession, StepSpec};
use crate::tools::{ToolError, VoxelServer};

/// Most presses in one call.
const MAX_PRESSES: usize = 200;
/// Ticks after a press in which something should happen.
const ANSWER_TICKS: u64 = 15;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayPressArgs {
    /// The bot that presses (the first when left out).
    #[serde(default)]
    pub bot: Option<String>,
    /// Seconds it reads before each press, 0 to 30.
    #[serde(default = "two")]
    pub wait_s: f64,
    /// What brings the screen back after a press closed it, an input as in
    /// play_step: {"act": "interact"}, {"act": "menu"} or
    /// {"controls": {"shop": true}}. Left out: it stops there.
    #[serde(default)]
    pub open: Option<BotInput>,
    /// Buttons to leave alone, by id ("quit").
    #[serde(default)]
    pub skip: Vec<String>,
    /// Most presses, 1 to 200.
    #[serde(default = "sixty")]
    pub max: usize,
}

fn two() -> f64 {
    2.0
}

fn sixty() -> usize {
    60
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Press {
    pub screen: String,
    pub button: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// "answered", "only a sound" (it clicked and nothing on the screen
    /// changed: often a dead button), "nothing" (nothing the player could
    /// see or hear) or "error".
    pub result: String,
    /// What happened: values, buttons and screen that changed, messages,
    /// sounds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub happened: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayPressed {
    pub summary: String,
    /// Script errors while it read, before any press was made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors_while_reading: Vec<String>,
    /// Errors first, then the buttons that did nothing, then those that
    /// only made a sound, then the rest.
    pub presses: Vec<Press>,
    /// Buttons seen and never pressed ("screen: button").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_pressed: Vec<String>,
}

/// Whether a button reads like the way out: pressed last, so that the rest
/// of the screen is tried before it goes away.
fn leaves(id: &str, text: &str) -> bool {
    const OUT: [&str; 10] = [
        "close", "leave", "quit", "exit", "back", "cancel", "done", "resume", "continue", "x",
    ];
    let word = |s: &str| OUT.contains(&s.trim().to_lowercase().as_str());
    word(id) || word(text)
}

/// What a player sees of the screens.
#[derive(Clone, PartialEq)]
struct Seen {
    screen: Option<String>,
    values: BTreeMap<String, serde_json::Value>,
    buttons: Vec<(String, String)>,
    talk: Option<String>,
    items: String,
}

impl PlaySession {
    fn seen(&self, bot: usize) -> Seen {
        let b = self.bot_states().swap_remove(bot);
        Seen {
            screen: b.screen,
            values: b.screen_values,
            buttons: b.buttons.into_iter().map(|x| (x.id, x.text)).collect(),
            talk: b.dialogue.map(|d| d.node),
            items: serde_json::to_string(&b.items).unwrap_or_default(),
        }
    }

    pub(crate) fn press_all(&mut self, a: &PlayPressArgs, cancel: &Cancel) -> ApiResult<PlayPressed> {
        if !(a.wait_s.is_finite() && (0.0..=30.0).contains(&a.wait_s)) {
            return Err(ApiError::invalid("wait_s", "0 to 30 seconds"));
        }
        if a.max == 0 || a.max > MAX_PRESSES {
            return Err(ApiError::invalid("max", format!("1 to {MAX_PRESSES}")));
        }
        let states = self.bot_states();
        let name = a
            .bot
            .clone()
            .unwrap_or_else(|| states.first().map(|b| b.name.clone()).unwrap_or_default());
        let bot = self.bot_index(&name, "bot")?;
        let step = |s: &mut Self, ticks: u64, mut input: BotInput| {
            input.bot = name.clone();
            s.step(
                &StepSpec {
                    ticks,
                    inputs: vec![input],
                    until: None,
                    clock: None,
                },
                cancel,
            )
        };
        let errors = |log: Vec<String>| -> Vec<String> { log.into_iter().filter(|l| l.starts_with("ERROR")).collect() };
        let wait = (a.wait_s * 30.0).round() as u64;
        let mut done: HashSet<(String, String)> = HashSet::new();
        let mut known: BTreeSet<(String, String)> = BTreeSet::new();
        let mut presses: Vec<Press> = Vec::new();
        let mut reading = Vec::new();
        let mut why = "every button it was shown is pressed".to_string();
        // Buttons pressed that may be tabs (they changed the buttons, or did
        // nothing because their page was already open), and those tried since
        // the last new button to get hidden buttons back.
        let mut tabs: Vec<(String, String)> = Vec::new();
        let mut retried: HashSet<(String, String)> = HashSet::new();
        // Screens opened again without a new button: enough is enough.
        let mut reopened = 0;
        loop {
            if presses.len() >= a.max {
                why = format!("stopped after {} presses (max)", a.max);
                break;
            }
            let before_wait = self.seen(bot);
            if wait > 0 {
                reading.extend(errors(step(self, wait, BotInput::default())?.log));
            }
            let before = self.seen(bot);
            // What changes by itself (a clock, a price) says nothing about
            // the press.
            let restless: HashSet<&String> = before
                .values
                .iter()
                .filter(|(k, v)| before_wait.values.get(*k) != Some(v))
                .map(|(k, _)| k)
                .collect();
            let screen = before.screen.clone().unwrap_or_default();
            for (id, _) in &before.buttons {
                known.insert((screen.clone(), id.clone()));
            }
            let next = before
                .buttons
                .iter()
                .filter(|(id, _)| !a.skip.contains(id) && !done.contains(&(screen.clone(), id.clone())))
                .min_by_key(|(id, text)| leaves(id, text));
            // Buttons of this screen on another of its pages: turn back to it
            // before the way out is pressed.
            let hidden = known
                .iter()
                .any(|k| k.0 == screen && !done.contains(k) && !a.skip.contains(&k.1) && !before.buttons.iter().any(|b| b.0 == k.1));
            if hidden && next.is_none_or(|(id, text)| leaves(id, text)) {
                let back = tabs
                    .iter()
                    .find(|t| t.0 == screen && !retried.contains(*t) && before.buttons.iter().any(|b| b.0 == t.1));
                if let Some(t) = back.cloned() {
                    let input = BotInput {
                        click: Some(t.1.clone()),
                        ..Default::default()
                    };
                    retried.insert(t);
                    reading.extend(errors(step(self, ANSWER_TICKS, input)?.log));
                    continue;
                }
            }
            let Some((id, text)) = next else {
                let left = known.iter().any(|k| !done.contains(k) && !a.skip.contains(&k.1));
                match &a.open {
                    Some(open) if (left || presses.is_empty()) && reopened < 4 => {
                        reopened += 1;
                        reading.extend(errors(step(self, ANSWER_TICKS, open.clone())?.log));
                        continue;
                    }
                    _ if presses.is_empty() => {
                        return Err(ApiError::precondition(match reading.last() {
                            Some(e) => format!("bot '{name}' is shown no button to press; the scripts said: {e}"),
                            None => format!("bot '{name}' is shown no button to press"),
                        })
                        .with_hint(
                            "open a screen first (play_step), or give `open`, the input that opens it: {\"open\": {\"act\": \"interact\"}}",
                        ));
                    }
                    _ => {
                        if left {
                            why =
                                "the screen went away with buttons left (give `open`, or bring it back and call again with `skip`)".into();
                        }
                        break;
                    }
                }
            };
            reopened = 0;
            retried.clear();
            done.insert((screen.clone(), id.clone()));
            let r = step(
                self,
                ANSWER_TICKS,
                BotInput {
                    click: Some(id.clone()),
                    ..Default::default()
                },
            )?;
            let after = self.seen(bot);
            let mut happened = Vec::new();
            if after.screen != before.screen {
                happened.push(match &after.screen {
                    Some(s) => format!("screen '{s}'"),
                    None => "the screen closed".into(),
                });
            }
            let changed: Vec<&str> = after
                .values
                .iter()
                .filter(|(k, v)| before.values.get(*k) != Some(v) && !restless.contains(k))
                .map(|(k, _)| k.as_str())
                .collect();
            if !changed.is_empty() {
                happened.push(format!("changed: {}", changed.join(", ")));
            }
            if after.screen == before.screen && after.buttons.iter().map(|b| &b.0).ne(before.buttons.iter().map(|b| &b.0)) {
                happened.push("other buttons".into());
            }
            if after.items != before.items {
                happened.push("items".into());
            }
            if after.talk != before.talk {
                happened.push("conversation".into());
            }
            happened.extend(
                r.messages
                    .iter()
                    .filter(|m| m.to == name)
                    .take(3)
                    .map(|m| format!("message \"{}\"", m.text)),
            );
            let seen_something = !happened.is_empty();
            let mut heard: Vec<&str> = r.sounds.iter().map(|s| s.name.as_str()).collect();
            heard.dedup();
            if !heard.is_empty() {
                heard.truncate(3);
                happened.push(format!("sound {}", heard.join(", ")));
            }
            let turned = happened.iter().any(|h| h == "other buttons");
            if after.screen == before.screen && (turned || !seen_something) {
                tabs.push((screen.clone(), id.clone()));
            }
            let errors = errors(r.log);
            presses.push(Press {
                screen,
                button: id.clone(),
                text: text.clone(),
                result: match (errors.is_empty(), happened.is_empty(), seen_something) {
                    (false, ..) => "error",
                    (true, true, _) => "nothing",
                    (true, false, false) => "only a sound",
                    (true, false, true) => "answered",
                }
                .into(),
                happened,
                errors,
            });
        }
        let count = |what: &str| presses.iter().filter(|p| p.result == what).count();
        let (bad, idle, clicks) = (count("error"), count("nothing"), count("only a sound"));
        let summary = format!(
            "{} buttons pressed, {} s of reading before each: {bad} with script errors, {idle} with no answer a player could see or hear, {clicks} with only a sound; {why}",
            presses.len(),
            a.wait_s
        );
        presses.sort_by_key(|p| match p.result.as_str() {
            "error" => 0,
            "nothing" => 1,
            "only a sound" => 2,
            _ => 3,
        });
        reading.dedup();
        reading.truncate(10);
        Ok(PlayPressed {
            summary,
            errors_while_reading: reading,
            not_pressed: known
                .iter()
                .filter(|k| !done.contains(k))
                .map(|(s, b)| format!("{s}: {b}"))
                .collect(),
            presses,
        })
    }
}

#[tool_router(router = press_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Press every button of the screens a bot is shown in the running test game, one after the other at a person's pace (it reads `wait_s` seconds before each, 2 by default), following them from screen to screen, and say what each did: script errors, no answer at all, only a sound (the screen looks the same: often a dead button), or what changed. The way out (close, leave, back) comes last, and pages behind tabs are visited. Do this once for every screen of a game: a bot that clicks at once misses what breaks a second later (a clock that overwrites a variable, a button that goes dead), and a person never does. `open` brings the screen back when a press closes it; `skip` leaves buttons alone. It really buys, sells and starts things, so give the player money first (play_eval), and test the real way through separately. Examples: {} on the screen open now; {\"open\": {\"act\": \"interact\"}} at a shop; {\"open\": {\"act\": \"menu\"}, \"skip\": [\"quit\"]}."
    )]
    async fn play_press(&self, ct: CancellationToken, Parameters(a): Parameters<PlayPressArgs>) -> Result<Json<PlayPressed>, ToolError> {
        self.with_play(ct, move |p, c| p.press_all(&a, c))
            .await
            .map(Json)
            .map_err(ToolError)
    }
}
