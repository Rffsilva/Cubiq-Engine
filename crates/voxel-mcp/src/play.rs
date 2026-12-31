//! Play sessions for agents: the real game server and bot players, in
//! memory, stepped tick by tick.
//!
//! A play session copies the open world into a scratch folder, starts a
//! [`ServerCore`] on it and joins bot players as [`ClientCore`]s, the same
//! code real players run, with prediction. No sockets and no clock: each
//! step runs whole 30 Hz ticks as fast as the machine allows, so the same
//! inputs always give the same result. Agents steer bots, read what
//! happened (events, messages, HUD text, positions) and check it with
//! expectations; a saved play test replays a script and its expectations.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use glam::{DVec2, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::flare_run::Alone;
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};
use voxel_net::client::{ClientCore, Controls};
use voxel_net::core::{CoreAccess, GameRules, LogLine, ServerCore};
use voxel_net::proto::{Action, ClientMsg};
use voxel_sim::{DT, SimEvent, TICK_HZ};

pub mod flares;
pub mod intent;
pub mod observe;

/// Most bots in one play session.
pub const MAX_BOTS: usize = 64;
/// Most ticks one step may run (5 minutes of game time).
pub const MAX_STEP_TICKS: u64 = 9000;
/// Most bot-ticks (bots x ticks) one step may run.
pub const MAX_BOT_TICKS: u64 = 300_000;
/// Events and messages kept for `play_events`.
const KEEP_LOG: usize = 5000;
/// A bot walking `toward` a point stops this close to it, metres.
pub const ARRIVE_M: f64 = 0.35;
/// The same at the wheel of a vehicle.
const ARRIVE_DRIVING_M: f64 = 2.5;

// ------------------------------------------------------------------ inputs

/// What one bot does during a step. Everything is held for the whole step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BotInput {
    /// The bot's name.
    #[serde(default)]
    pub bot: String,
    /// Walk in this world direction [x, z] (length up to 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#move: Option<[f64; 2]>,
    /// Walk to this point (metres); the bot stops when it gets there.
    /// Steering is straight-line: walls are not avoided (`go_to` of
    /// play_turn and play_do walks round them). A point in water is swum
    /// to, down to its depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toward: Option<[f64; 3]>,
    /// Facing, degrees (0 = +x, 90 = +z). Default: the walking direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f64>,
    /// Looking up (+) or down (-), degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// Hold jump.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub jump: bool,
    /// Hold run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub run: bool,
    /// Hold the dive button: swim down. Swimming with `move` and a
    /// `pitch` below -30 dives too, and `toward` a point in water swims to
    /// its depth by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dive: bool,
    /// Hold the primary action button (left mouse) down for the whole
    /// step, as a player mining by holding the button; scripts see it with
    /// game.held(player, "primary"). Combine with `act: "primary"` for the
    /// press that starts it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold_primary: bool,
    /// Hold the secondary action button (right mouse) down for the step.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold_secondary: bool,
    /// Dig or build once, at the start of the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// Press an action button once, at the start of the step: "primary"
    /// (attack or use: what the left mouse button or F does), "secondary"
    /// (right mouse), "interact" (E), a number key "key1" to "key9" or
    /// "key0", the mouse wheel "scroll_up" / "scroll_down", "drop",
    /// "inventory" or "menu" (games with their own menu). The game's
    /// scripts decide what it does (kit/weapon attacks on "primary"). The bot aims where it
    /// looks (`yaw`, `pitch`) unless `aim` or `aim_at` is given; a game
    /// accepts at most 10 presses of a button per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub act: Option<voxel_sim::ActionKind>,
    /// The direction to aim or look in, [x, y, z] (any length). Without
    /// `act` the bot only turns to look that way (nothing is pressed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<[f64; 3]>,
    /// A point to aim or look at, metres (an enemy's `pos` from
    /// play_state plus about 1 m of height aims at its chest). The bot
    /// turns to face it; without `act` it only looks (to check what it
    /// sees with play_observe or play_aim, or to look around). Also a
    /// place measured from a thing or the ground, which still holds after
    /// the land changed: `{"entity": "sign", "offset": [0, 1, 0]}` (by
    /// name, or the nearest of a kind), `{"x": 40, "z": 26,
    /// "above_ground": 1}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_at: Option<Place>,
    /// Say this in chat once, at the start of the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    /// Pick this answer (1 = the first shown) in the conversation the bot
    /// is in, once, at the start of the step. play_state shows the
    /// conversation and its answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choose: Option<u32>,
    /// Click this button or slot of the game screen (its id), once, at
    /// the start of the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click: Option<String>,
    /// With `click`: use the right mouse button.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub right: bool,
    /// With `click`: hold Shift.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    /// Type into inputs of the game screen and press Enter, once, at the
    /// start of the step: input id -> text. Scripts get "ui_input".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub type_in: BTreeMap<String, String>,
    /// Test shortcuts, done once at the start of the step, for test games
    /// only (players never can): give or take items, move the bot, set
    /// its saved data or props, set the time of day. Saved play tests and
    /// play_rewind repeat them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cheat: Option<Cheat>,
    /// Press (true) or let go of (false) controls the game made with
    /// game.set_keys{controls = ...}, at the start of the step: they stay
    /// held until let go. Scripts get the "control" event and
    /// game.held(player, name). Example: {"reload": true}.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub controls: BTreeMap<String, bool>,
    /// Hold a game controller for this step, as a player without a
    /// keyboard would: its buttons and sticks go through the game's own
    /// settings (game.set_pad), in menus and conversations too. The bot
    /// then walks, looks and acts by the controller alone (`yaw`, `pitch`,
    /// `aim` and `aim_at` turn it first). play_pad tells what each button
    /// does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<BotPad>,
    /// The bot's free mouse pointer, once at the start of the step, for
    /// games that hear it (game.set_pointer{events = true}: the "pointer"
    /// event and game.pointer). It points from the bot's camera at `at`.
    /// With `act`, the press is aimed through the pointer too (from the
    /// camera at `at`), as a click on the world.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<BotPointer>,
}

/// A controller in a bot's hands (see [`BotInput::pad`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BotPad {
    /// Buttons held for the whole step: A, B, X, Y, LB, RB, LT, RT, LS,
    /// RS (stick clicks), Back, Start, Up, Down, Left, Right (D-pad).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hold: Vec<String>,
    /// Buttons pressed and let go one after the other, 4 ticks each, from
    /// the start of the step: ["Down", "Down", "A"] picks the third button
    /// of a menu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub press: Vec<String>,
    /// The left stick, [x to the right, y up], -1 to 1. Walking goes where
    /// the bot looks: [0, 1] is forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<[f64; 2]>,
    /// The right stick, the same way: [1, 0] turns right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<[f64; 2]>,
    /// "xbox" (default), "playstation" or "switch": what game.device and
    /// game.prompt say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<voxel_net::pad::Device>,
}

/// Ticks one of [`BotPad::press`] takes: half of them down.
const PRESS_TICKS: u64 = 4;

impl BotPad {
    fn check(&self, f: &str, ticks: u64) -> ApiResult<()> {
        for (field, list) in [("hold", &self.hold), ("press", &self.press)] {
            for (i, b) in list.iter().enumerate() {
                if voxel_net::pad::button_name(b).is_none() {
                    let all: Vec<_> = voxel_net::pad::BUTTONS.iter().map(|b| b.0).collect();
                    let what = format!("a controller has no button '{b}'");
                    return Err(ApiError::invalid(format!("{f}.pad.{field}[{i}]"), what).with_hint(all.join(", ")));
                }
            }
        }
        let need = self.press.len() as u64 * PRESS_TICKS;
        if need > ticks {
            let what = format!("{} presses take {need} ticks, the step has {ticks}", self.press.len());
            return Err(ApiError::invalid(format!("{f}.pad.press"), what));
        }
        for (field, v) in [("left", self.left), ("right", self.right)] {
            if v.is_some_and(|v| v.iter().any(|x| !(-1.0..=1.0).contains(x))) {
                return Err(ApiError::invalid(
                    format!("{f}.pad.{field}"),
                    "-1 to 1 each: [x to the right, y up]",
                ));
            }
        }
        if self.kind.is_some_and(|k| !k.is_pad()) {
            return Err(ApiError::invalid(format!("{f}.pad.kind"), "xbox, playstation or switch"));
        }
        Ok(())
    }

    /// How it is held at a tick of the step (from 0).
    fn at(&self, tick: u64) -> voxel_net::pad::PadState {
        let now = self.press.get((tick / PRESS_TICKS) as usize);
        let now = now.filter(|_| tick % PRESS_TICKS < PRESS_TICKS / 2);
        voxel_net::pad::PadState {
            down: self.hold.iter().chain(now).filter_map(|b| voxel_net::pad::button_name(b)).collect(),
            left: self.left.unwrap_or_default(),
            right: self.right.unwrap_or_default(),
            triggers: [0.0; 2],
        }
    }
}

/// A bot's mouse pointer (see [`BotInput::pointer`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BotPointer {
    /// "move" (default), "press", "drag" or "release".
    #[serde(default)]
    pub phase: voxel_sim::PointerPhase,
    /// "left", "right" or "middle" (press, drag, release).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<voxel_sim::PointerButton>,
    /// The point in the world it is on, metres.
    pub at: [f64; 3],
    /// Where on the screen, 0 to 1 from the left and the top (default
    /// the middle).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<[f64; 2]>,
    /// Where a drag started on the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ctrl: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    /// The id of the screen element it is over, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
}

/// A place in the world: three numbers, metres (`[40, 12, 26]`), or one
/// measured from the ground or from a thing, so a test still works after
/// the land changed shape or a thing moved:
/// `{"x": 40, "z": 26, "above_ground": 0}` (the ground there, plus metres),
/// `{"entity": "sign", "offset": [0, 1, 0]}` (an entity by name, or the
/// nearest of that kind, plus an offset).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Place {
    At([f64; 3]),
    From(PlaceFrom),
}

/// See [`Place`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceFrom {
    /// Metres; with `z`, for a place on the ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<f64>,
    /// Metres above the ground at x, z (default 0: on it). The ground is
    /// the top of the land, under trees and above water's floor, as
    /// ground_height says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above_ground: Option<f64>,
    /// A fixed height instead of `above_ground`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    /// An entity's name, or a kind (the nearest of that kind to the bot),
    /// instead of x and z: its feet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// Added to the place found, metres [x, y, z] (with `entity`, or with
    /// x and z).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
}

impl BotInput {
    /// `aim_at` once resolved to a point (see [`PlaySession::place`]).
    fn aim_point(&self) -> Option<[f64; 3]> {
        match &self.aim_at {
            Some(Place::At(p)) => Some(*p),
            _ => None,
        }
    }
}

impl From<[f64; 3]> for Place {
    fn from(p: [f64; 3]) -> Self {
        Place::At(p)
    }
}

/// Test shortcuts for a bot (see [`BotInput::cheat`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cheat {
    /// Items to give: name -> count. Example: {"pickaxe": 1, "torch": 16}.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub give: BTreeMap<String, u32>,
    /// Items to take away: name -> count (all of it when it has fewer).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub take: BTreeMap<String, u32>,
    /// Move the bot's feet here, standing still: metres [x, y, z], or a
    /// place measured from the ground (`{"x": 40, "z": 26,
    /// "above_ground": 0}`) or from a thing (`{"entity": "sign",
    /// "offset": [0, 0, 2]}`), which still holds after the land changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teleport: Option<Place>,
    /// Saved values of the bot's player (as game.set_data): key -> value,
    /// null removes it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, serde_json::Value>,
    /// Props of the bot's character (as game.set_prop), such as "health".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, serde_json::Value>,
    /// The time of day, hours 0 to 24 (6 sunrise, 12 noon, 18 sunset), for
    /// everyone; a running day-night cycle keeps going from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<f64>,
}

/// A bot's game screen: its name, layout and values.
pub type BotScreen = (String, voxel_ui::Layout, BTreeMap<String, serde_json::Value>);

/// A button on a bot's game screen that it can click (`click`).
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ButtonView {
    pub id: String,
    /// Its text, values filled in.
    pub text: String,
}

/// What a controller does in a game (`play_pad`).
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PadView {
    pub bot: String,
    /// "keys" until the bot is given a controller.
    pub device: voxel_net::pad::Device,
    pub controls: Vec<PadLine>,
    /// The sticks and other settings (game.set_pad).
    pub settings: BTreeMap<String, serde_json::Value>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PadLine {
    pub control: String,
    pub buttons: Vec<String>,
    /// Its keys and mouse buttons; none for controls that only a
    /// controller has.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// What game.prompt says to a player with this controller.
    pub prompt: String,
    pub does: String,
}

/// Stop a step early when this happens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Until {
    /// A bot (any, or `bot`) enters the trigger with this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_enter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// Every bot that has a `toward` point has reached it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub arrived: bool,
    /// A message containing this text reaches any bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// One step of a play script.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepSpec {
    /// Ticks to run (30 per second), 1 to 9000.
    pub ticks: u64,
    /// What bots do; bots not listed stand still.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<BotInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Until>,
    /// Move the real clock scripts see (`game.now`) on by this many seconds
    /// before the step, as if that much real time passed: a day (86400), a
    /// week (604800). From then the clock runs with the ticks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<f64>,
}

/// Something that must be true. Checked by `play_expect` and play tests.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "expect", rename_all = "snake_case", deny_unknown_fields)]
pub enum Expect {
    /// An event happened (since the session started).
    Event {
        /// "trigger_enter", "trigger_leave", "player_joined", "player_left",
        /// "broke_off" (a loose piece fell off as debris), "broken" (a blow
        /// broke an object; `trigger` is its name), "collapse" (a building
        /// gave way or landed; `trigger` is its name), "fell_out" (an
        /// entity fell out of the world), "impact" (a falling piece hit
        /// something hard), "arrived" (a walking character got where a
        /// script sent it), "stuck" (it could not get further),
        /// "enter_water" / "leave_water" (a character or loose piece went
        /// into or came out of water) or
        /// "chat" (a player typed a chat line), "track" (a script called
        /// game.track; `trigger` is the name it gave),
        /// "ui_click" (a player clicked a screen button; `trigger` is the
        /// button's id), "ui_input" (a player typed into a screen input;
        /// `trigger` is its id), "dialogue_choice" (a player picked an answer in a
        /// conversation), "control" (a control the game made went down or up;
        /// `trigger` is its name), "device" (a player took up a controller:
        /// `trigger` is "xbox", "playstation", "switch" or "keys") or "dialogue_end" (their conversation ended); for
        /// both, `trigger` is the dialogue's name. "action" (a player
        /// pressed an action button; `trigger` is "primary", "secondary",
        /// "interact", "key1" to "key0", "scroll_up" or "scroll_down") or "projectile_hit" (a projectile hit something;
        /// `bot` is who shot it, and `trigger` the name of the entity it
        /// hit).
        event: String,
        /// Trigger name, for trigger events.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<String>,
        /// Which bot (or named entity), if it matters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        /// It must have happened by this tick.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by_tick: Option<u64>,
    },
    /// The event must not have happened.
    NoEvent {
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
    },
    /// The feet of a bot (or of a named entity, such as a script's
    /// character) are within `within` metres of `at`.
    Near { bot: String, at: [f64; 3], within: f64 },
    /// The feet of a bot (or named entity) are further than `beyond`
    /// metres from `at`.
    Far { bot: String, at: [f64; 3], beyond: f64 },
    /// The bot stands on the ground (not falling or jumping).
    OnGround { bot: String },
    /// The bot's feet are above this height (fell through the world if not).
    Above { bot: String, y: f64 },
    /// The bot's HUD text or a text value of its game screen contains this
    /// (case is ignored).
    Hud { bot: String, contains: String },
    /// A chat or script message containing this reached the bot (any bot
    /// when omitted).
    Message {
        contains: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
    },
    /// No script or server errors were logged.
    NoErrors,
    /// Client prediction matched the server: at most this many corrections
    /// per bot (default 0).
    InSync {
        #[serde(default)]
        max_corrections: u64,
    },
    /// Entities of this kind exist in the running game: exactly `count`.
    EntityCount { kind: String, count: usize },
    /// No entity has this name (or, as "#12", this id) any more: it was
    /// removed, collected or destroyed. With play_find: when it went.
    Gone { entity: String },
    /// An entity (by name) or a bot has this prop value, set by scripts.
    Prop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entity: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        prop: String,
        equals: serde_json::Value,
    },
    /// A bot's client was told to play this sound (any bot when omitted).
    Heard {
        sound: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by_tick: Option<u64>,
    },
    /// A bot's client started showing this cutscene (any bot when omitted).
    Cutscene {
        cutscene: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by_tick: Option<u64>,
    },
    /// A bot's client was told to show this effect, of particles
    /// (`game.effect`) or drawn (`game.flare`, or started by a set of
    /// flares); any bot when omitted.
    Effect {
        effect: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by_tick: Option<u64>,
    },
    /// A script is playing this clip on an entity (by name) or a bot.
    Playing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entity: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        clip: String,
    },
}

// ----------------------------------------------------------------- outputs

impl BotState {
    /// What the bot reads on its screen: the HUD line, then the text
    /// values of its game screen (a kit message, "Wave 2 of 5"...), one
    /// per line. Win checks and `hud` expectations look in all of it.
    pub fn screen_text(&self) -> String {
        let mut parts: Vec<String> = self.hud.iter().cloned().collect();
        parts.extend(
            self.screen_values
                .values()
                .filter_map(|v| v.as_str())
                .filter(|t| !t.is_empty())
                .map(str::to_string),
        );
        parts.join("\n")
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BotState {
    pub name: String,
    pub entity: u32,
    /// Feet, metres (the server's view).
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub on_ground: bool,
    /// In water (at least knee deep): it swims, and holding jump swims up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_water: bool,
    /// Its eyes are under water too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub under_water: bool,
    /// Where the bot's own client predicted it.
    pub predicted: [f64; 3],
    /// Times the server corrected the bot's prediction.
    pub corrections: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hud: Option<String>,
    /// The conversation the bot is in: who speaks, the text, and the
    /// answers it can pick with `choose` (1 = the first).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<voxel_net::proto::DialogueView>,
    /// The items the bot holds (name: count).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, u32>,
    /// The bot's quest log: every quest it started, active ones first,
    /// with the step it is at and how far that step is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<voxel_net::proto::QuestView>,
    /// The game screen the bot is shown (game.ui), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    /// The values its screen shows (game.ui_set): score, health, message...
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub screen_values: BTreeMap<String, serde_json::Value>,
    /// The buttons its screen shows now (hidden ones left out): click one
    /// with play_step's `click`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<ButtonView>,
    /// The inputs its screen shows now, with their starting text: type
    /// into one with play_step's `type_in`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<ButtonView>,
    /// With a controller in its hands: where it stands on the menu or in
    /// the conversation shown, `button <id>` or `answer <n>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad_focus: Option<String>,
    /// Arrived at its `toward` point during the last step.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub arrived: bool,
    /// The cutscene its client is showing, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watching: Option<Watching>,
    /// Labels, rising text (damage numbers), beams and rings its client
    /// shows (game.label, game.float_text, game.beam, game.ring), one
    /// line each: `text "-12" on 5`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
    /// Drawn effects (`game.flare`) running that it sees.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flares: Vec<String>,
    /// Looping sounds it hears (`game.loop`), one line each: `weather:
    /// rain (volume 0.40)`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub loops: Vec<String>,
    /// How loud the game made this player's sound (`game.set_volume`):
    /// master and each group's level; left out while all are 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<voxel_net::proto::Volumes>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EventLine {
    pub tick: u64,
    #[serde(flatten)]
    pub event: SimEvent,
    /// Name of the entity involved, for reading.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub who: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MessageLine {
    pub tick: u64,
    pub to: String,
    pub from: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SoundLine {
    pub tick: u64,
    /// The bot whose client received it.
    pub heard_by: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    pub volume: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Who caused it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// A looping sound (`game.loop`) started in this slot (or crossfaded
    /// to `name`); an empty `name`: the slot went silent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

/// A cutscene a bot's client started showing.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CutsceneLine {
    pub tick: u64,
    pub seen_by: String,
    pub name: String,
    /// Server tick it started on.
    pub start: u64,
    pub seconds: f64,
}

/// The cutscene a bot is watching now.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Watching {
    pub name: String,
    /// Seconds into it.
    pub t: f64,
    pub seconds: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EffectLine {
    pub tick: u64,
    /// The bot whose client was told to show it.
    pub seen_by: String,
    pub name: String,
    pub pos: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Which way it points (None: up); kept to draw it in pictures.
    #[serde(skip)]
    #[schemars(skip)]
    pub dir: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct StepReport {
    pub tick: u64,
    pub ticks_run: u64,
    /// Game seconds since the session started.
    pub game_time_s: f64,
    /// Why the step ended before its ticks ran out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_because: Option<String>,
    pub bots: Vec<BotState>,
    /// Events during this step.
    pub events: Vec<EventLine>,
    /// Messages bots received during this step.
    pub messages: Vec<MessageLine>,
    /// Sounds bots' clients were told to play during this step (a bot's
    /// own actions play locally and are not sent back to it).
    pub sounds: Vec<SoundLine>,
    /// Effects (particles) bots' clients were told to show.
    pub effects: Vec<EffectLine>,
    /// Drawn effects (`game.flare`, or from a character's set of effects)
    /// that started or stopped.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flares: Vec<flares::FlareLine>,
    /// Server and script log lines during this step; errors start "ERROR".
    pub log: Vec<String>,
    /// Milliseconds of real time the step took.
    pub real_ms: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EntityLine {
    pub id: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub pos: [f64; 3],
    pub yaw: f64,
    /// Box size, metres (for characters, the body as it is now).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 3]>,
    /// Drawn this many times its usual size (game.spawn scale,
    /// game.set_movement scale).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Characters: body size, speeds and movement effects now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<BodyLine>,
    /// What physics does with it: "1400 kg", "vehicle, 4 of 4 wheels on the
    /// ground", "hinge 'lid' to box at 45 degrees", "lies limp".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub physics: Vec<String>,
    /// Hidden by a script (`game.hide`): players do not see it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Attacks pass through it while hidden (`game.hide` untouchable).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub untouchable: bool,
    /// Models carried on its parts (`game.attach`): part -> model.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attached: BTreeMap<String, String>,
    /// Colours it is drawn in instead of its model's own, by name
    /// (`game.set_model` `colors`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub colours: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The bot controlling it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// Animation rig.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// Clip a script is playing (characters otherwise pick idle, walk,
    /// run, jump or fall from how they move).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// Where a script sent it walking (game.walk_to / game.follow).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub walking: Option<WalkLine>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, serde_json::Value>,
}

/// A walking character's goal.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WalkLine {
    pub goal: [f64; 3],
    /// Entity id it follows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub following: Option<u32>,
    pub arrived: bool,
    /// Path points left.
    pub points_left: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayState {
    pub world: String,
    pub tick: u64,
    pub game_time_s: f64,
    pub tick_hz: u32,
    pub bots: Vec<BotState>,
    pub entities: Vec<EntityLine>,
    /// Milliseconds the server's last tick took.
    pub server_tick_ms: f64,
    pub errors_logged: usize,
    /// The game's scripts paused it (`game.pause`): ticks run but the
    /// clock, the world and timers stand still.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// The hour of the day (0 to 24) when the game's scripts set one
    /// (`game.set_time_of_day`) or the world's lighting has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<f64>,
    /// Long jobs the game's scripts say they are doing (`game.busy`,
    /// `game.job`): "Building the town 40%". While one runs, the game is
    /// working, not frozen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub busy: Vec<String>,
    /// Slow motion now (`game.time_scale`): "main: x0.25, except 12".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slow_motion: Vec<String>,
}

/// A character's body as it is now (a script may have made it bigger,
/// smaller, slower or hidden).
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BodyLine {
    /// Metres.
    pub height: f64,
    pub width: f64,
    pub eye_height: f64,
    /// Drawn this many times the usual size.
    pub scale: f64,
    /// Speeds now, m/s, with every slow or haste on it.
    pub walk: f64,
    pub run: f64,
    /// Jump height now, metres.
    pub jump: f64,
    /// Movement effects on it that add up (`game.movement_effect`):
    /// `slow: speed x0.5, 2.0 s left`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
    /// How fast time runs for it, when not as usual (`game.time_scale`):
    /// 0.25 is four times slower, 0 stands still. Its speeds above are
    /// slowed with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_scale: Option<f64>,
}

impl BodyLine {
    pub fn of(sim: &voxel_sim::Sim, e: &voxel_sim::Entity) -> Option<Self> {
        e.character?;
        let p = sim.params_of(e.id);
        Some(Self {
            height: r3(p.height),
            width: r3(p.half_width * 2.0),
            eye_height: r3(p.eye_height),
            scale: e.scale.unwrap_or(1.0),
            walk: r3(p.walk_speed),
            run: r3(p.run_speed),
            jump: if p.gravity > 0.0 {
                r3(p.jump_speed * p.jump_speed / (2.0 * p.gravity))
            } else {
                0.0
            },
            effects: e.effects.iter().map(|m| describe_effect(m, sim.tick)).collect(),
            time_scale: e.slow.map(r3),
        })
    }
}

fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// One line for a movement effect: `slow: speed x0.5, jump x1, 2.0 s left`.
pub fn describe_effect(m: &voxel_sim::MoveEffect, tick: u64) -> String {
    let mut s = format!("{}: speed x{}, jump x{}", m.name, r3(m.speed), r3(m.jump));
    match m.until {
        Some(u) => s.push_str(&format!(", {:.1} s left", u.saturating_sub(tick) as f64 / TICK_HZ as f64)),
        None => s.push_str(", until ended"),
    }
    s
}

/// What an attack from a bot's eyes would meet.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AimHit {
    /// "entity" or "voxels" (a wall, the ground).
    pub what: String,
    /// The entity hit, with its props (hp, state...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<EntityLine>,
    pub point: [f64; 3],
    /// Metres from the bot's eyes.
    pub distance: f64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AimReport {
    /// The bot's eyes, metres.
    pub eye: [f64; 3],
    /// The direction aimed in (length 1).
    pub aim: [f64; 3],
    /// The first thing on the line, as game.hit_scan finds it for a shot;
    /// absent: nothing within `range`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit: Option<AimHit>,
    /// What a melee swing of `reach` metres would touch, nearest first
    /// (as kit/weapon swings: game.hit_sphere in front of the eyes).
    pub in_reach: Vec<EntityLine>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ExpectResult {
    pub passed: bool,
    pub expect: Expect,
    /// What was found, in words.
    pub detail: String,
}

// ------------------------------------------------------------------ session

/// Records events for the agent, then hands them to the game's own rules.
struct Recorder {
    log: Arc<Mutex<Vec<(u64, SimEvent)>>>,
    inner: Option<Box<dyn GameRules>>,
}

impl GameRules for Recorder {
    fn on_tick(&mut self, core: &mut CoreAccess<'_>, events: &[SimEvent]) {
        if !events.is_empty() {
            let tick = core.sim.tick;
            let mut l = self.log.lock().unwrap();
            l.extend(events.iter().map(|e| (tick, e.clone())));
            let n = l.len();
            if n > KEEP_LOG {
                l.drain(..n - KEEP_LOG);
            }
        }
        if let Some(r) = self.inner.as_mut() {
            r.on_tick(core, events);
        }
    }

    fn profile(&self) -> voxel_net::core::Profile {
        self.inner.as_ref().map(|r| r.profile()).unwrap_or_default()
    }

    fn profile_reset(&mut self) {
        if let Some(r) = self.inner.as_mut() {
            r.profile_reset();
        }
    }

    fn eval(&mut self, core: &mut CoreAccess<'_>, ask: &voxel_net::core::EvalAsk) -> Result<voxel_net::core::Eval, String> {
        match self.inner.as_mut() {
            Some(r) => r.eval(core, ask),
            None => Err("this game has no scripts".into()),
        }
    }
}

struct Bot {
    name: String,
    id: u64,
    client: ClientCore,
    /// Writes what it is sent as the network would, to count the bytes.
    line: voxel_net::fast::Meter,
    arrived: bool,
    seen_messages: usize,
    /// The looping sounds its client had last time: slot, name, place,
    /// volume.
    heard_loops: Vec<(String, String, Option<[f64; 3]>, f32)>,
    /// The way it was walking when its last turn ended.
    route: Option<Route>,
    /// Its first-person arm, as the game window would move it.
    arm: ArmState,
    /// How it holds a controller.
    pad: voxel_net::pad::Reader,
    /// The primary button was down last tick.
    holds_primary: bool,
}

impl Bot {
    fn pad_focus(&self) -> Option<String> {
        let (c, at) = (&self.client, &self.client.pad_at);
        if !c.device.is_pad() {
            return None;
        }
        if c.dialogue.is_some() {
            let n = if at.node == c.dialogue.as_ref().map(|d| d.node.clone()) {
                at.answer
            } else {
                0
            };
            return Some(format!("answer {}", n + 1));
        }
        let shown = at.screen.is_some() && at.screen == c.ui.screen;
        at.focus.as_ref().filter(|_| shown).map(|f| format!("button {f}"))
    }

    /// One tick with a controller: what it does on a screen is told to the
    /// game, the rest is the answer. `first`: the step begins.
    fn play_pad(&mut self, state: &voxel_net::pad::PadState, p: Option<&BotInput>, first: bool) -> Controls {
        let (map, keys) = (self.client.first_person.pad.clone(), self.client.first_person.keys.clone());
        let menu = self.client.in_menu();
        let f = self.pad.read(state, &map, &keys, menu, DT);
        let (mut yaw, mut pitch) = self.client.look();
        if first && let Some(p) = p {
            (yaw, pitch) = (p.yaw.unwrap_or(yaw), p.pitch.unwrap_or(pitch));
        }
        let mut out = Controls {
            yaw_deg: yaw + f.turn[0],
            pitch_deg: (pitch + f.turn[1]).clamp(-89.0, 89.0),
            ..Default::default()
        };
        let aim = look_dir(out.yaw_deg, out.pitch_deg);
        if f.pressed("menu") && keys.own_menu {
            self.client.press(voxel_sim::ActionKind::Menu, Some(aim));
        }
        if menu {
            self.client.pad_menu(&f);
            self.client.hold_controls(&Default::default());
            return out;
        }
        for which in f.actions() {
            use voxel_sim::ActionKind as A;
            // The engine's own inventory and pause screen are the window's.
            if which != A::Menu && (which != A::Inventory || self.client.first_person.own_inventory) {
                self.client.press(which, Some(aim));
            }
        }
        let own = f.held.iter().filter(|n| self.client.first_person.made_control(n)).cloned();
        self.client.hold_controls(&own.collect());
        out.dir_xz = f.dir_xz(out.yaw_deg);
        (out.jump, out.run, out.dive) = (f.held("jump"), f.held("run"), f.held("dive"));
        (out.primary, out.secondary) = (f.held("primary"), f.held("secondary"));
        out
    }
}

/// How a bot's own arm moves, followed tick by tick so a picture through
/// its eyes shows a swing as the game window would (`game.swing`, a
/// primary press, the button held).
#[derive(Debug, Default)]
struct ArmState {
    /// What it held last tick, and the tick it came into the hand.
    shown: Option<voxel_net::proto::Hand>,
    since: u64,
    /// The swing that runs, in seconds of game time.
    swing: voxel_api::hands::Swinging,
}

impl ArmState {
    /// Move on to `tick`: `pressed` the primary button this tick, `held`
    /// it down.
    fn follow(&mut self, view: &voxel_net::proto::FirstPerson, tick: u64, pressed: bool, held: bool) {
        let now = tick as f64 * voxel_sim::DT;
        let rules = view.swing_rules();
        self.swing.follow(rules, held, now);
        if pressed {
            self.swing.click(rules, now);
        }
        if self.shown != view.hand {
            self.shown = view.hand.clone();
            self.since = tick;
        }
    }

    /// How the arm that holds `h` moves at `t` seconds of game time.
    fn motion(&self, h: &voxel_net::proto::Hand, t: f64) -> voxel_api::hands::HandMotion<'_> {
        voxel_api::hands::HandMotion {
            swing: self.swing.since.map(|s| t - s).filter(|s| *s >= 0.0),
            how: self.swing.how.as_ref(),
            // A hand given before the bot's first step is long in view.
            shown: if self.shown.as_ref() == Some(h) {
                (t - self.since as f64 * voxel_sim::DT).max(0.0)
            } else {
                10.0
            },
            ..voxel_api::hands::HandMotion::REST
        }
    }
}

/// A way found for a bot, kept from turn to turn: many short turns to the
/// same goal look for it once.
struct Route {
    goal: DVec3,
    path: Vec<voxel_sim::nav::Waypoint>,
    next: usize,
    /// It only leads near the goal.
    short: bool,
    nudges: u32,
    /// In the air on a leap of the path.
    leaping: bool,
    /// Tick it was found on.
    found: u64,
}

/// Feet, facing (degrees) and turn of an entity.
type Stood = (DVec3, f64, Option<[f64; 4]>);

pub struct PlaySession {
    pub world: String,
    dir: PathBuf,
    core: ServerCore,
    bots: Vec<Bot>,
    /// Rigged entities that neither walk nor are characters (a script
    /// moves them with game.move): where each was last tick, and how fast
    /// it went then (along the ground, up), so pictures pose them walking
    /// as the game window does (dev team issue #150).
    moved: std::collections::HashMap<u32, (DVec3, f64, f64)>,
    /// Where every entity with a figure stood a tick ago, for pictures
    /// between two ticks: feet, facing, turn.
    before: std::collections::HashMap<u32, Stood>,
    events: Arc<Mutex<Vec<(u64, SimEvent)>>>,
    messages: Vec<MessageLine>,
    sounds: Vec<SoundLine>,
    effects: Vec<EffectLine>,
    /// Effects written in Flare: what runs, and what was seen of it.
    flares: flares::Watch,
    cutscenes: Vec<CutsceneLine>,
    log: Vec<String>,
    errors: usize,
    now: f64,
    /// Count the bytes of every message between bots and server (as the
    /// wire would carry them), for bandwidth measurements.
    count_bytes: bool,
    bytes_down: u64,
    bytes_up: u64,
    /// What each bot saw when it last observed (play_observe), by name.
    observed: BTreeMap<String, observe::Memory>,
    /// What each bot's player remembers for the whole game: things seen,
    /// ground walked, its own notes, how its intents went (intent.rs).
    minds: BTreeMap<String, intent::Mind>,
    /// How this game started, to play it again from the start.
    /// Without the models: see `start_models`.
    start: StartInfo,
    /// Model files the game started with. They can be large and never
    /// change, so they stay in the game's folder instead of in memory.
    start_models: Vec<String>,
    /// Every step run so far (with the ticks it really ran and no
    /// `until`), so the game can be replayed tick for tick.
    history: Vec<StepSpec>,
    /// Log lines ever collected (the log itself keeps the last few).
    log_total: u64,
    /// Telemetry being written for this game (play_start telemetry: true).
    telemetry: Option<voxel_net::telemetry::Recorder>,
    /// Keep the game folder when the session ends (it is being reopened).
    keep_dir: bool,
    /// The game folder is this process's for now ([`voxel_net::files::claim_dir`]):
    /// kept after the game for the next one, which then writes only the
    /// files that changed.
    dir_lock: Option<voxel_net::files::DirLock>,
}

fn is_model(file: &str) -> bool {
    file.starts_with("assets/models/")
}

/// What a game was started from.
#[derive(Clone)]
pub struct StartInfo {
    pub world: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub bots: Vec<String>,
    pub project_root: Option<PathBuf>,
    /// Seconds every bot was away when it joined (`game.away`); None: what
    /// the saved files say. See [`voxel_net::ServerCore::away`].
    pub away: Option<f64>,
    /// The real time scripts see when the game starts (`game.now`), UTC
    /// seconds; None: the computer's clock.
    pub now: Option<f64>,
}

impl Drop for PlaySession {
    fn drop(&mut self) {
        if let Some(t) = &self.telemetry {
            t.flush();
        }
        if !self.keep_dir && self.dir_lock.is_none() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn bot_name(n: &str) -> ApiResult<()> {
    let ok = !n.is_empty() && n.len() <= 32 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !ok {
        return Err(ApiError::invalid(
            "bots",
            format!("bot name '{n}': 1 to 32 letters, digits, '-' or '_'"),
        ));
    }
    Ok(())
}

fn err(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

impl PlaySession {
    /// Start a game of `world` (with its project files) in `dir`, with
    /// bots joined and spawned.
    /// `project_root` is where the game's scripts are read from (Luau, in
    /// scripts/); a script that fails to load is logged as an error.
    pub fn start(dir: &Path, world: &str, files: Vec<(String, Vec<u8>)>, bots: &[String], project_root: Option<&Path>) -> ApiResult<Self> {
        Self::open(dir, world, files, bots, project_root, None, true)
    }

    /// Start in a game folder kept from game to game (claimed with
    /// [`voxel_net::files::claim_dir`]): the project's files already
    /// there unchanged are not written again; what the last game saved
    /// is cleared.
    pub fn start_in(
        claimed: (PathBuf, voxel_net::files::DirLock),
        world: &str,
        files: Vec<(String, Vec<u8>)>,
        bots: &[String],
        project_root: Option<&Path>,
        away: Option<f64>,
    ) -> ApiResult<Self> {
        let (dir, lock) = claimed;
        // Only the copies stay: the server's and these bots'.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let keep = name == "server" || bots.iter().any(|b| name == format!("bot-{b}"));
                if !keep {
                    let p = e.path();
                    let _ = if p.is_dir() {
                        std::fs::remove_dir_all(&p)
                    } else {
                        std::fs::remove_file(&p)
                    };
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir.join("server").join("saves"));
        let mut s = Self::open(&dir, world, files, bots, project_root, away, false)?;
        s.dir_lock = Some(lock);
        Ok(s)
    }

    /// Close the game as a player closing it would (everything the game
    /// saves is written) and open it again in the same folder, with the
    /// same bots joining: saved player data and, for a world with
    /// `save_world` on, the world's changes are kept; everything else
    /// starts over.
    /// `away`: seconds every bot was away (`game.away`); None: 0, so a
    /// test plays the same every time.
    pub fn reopen(mut self, away: Option<f64>) -> ApiResult<Self> {
        let mut start = self.start.clone();
        start.away = Some(away.unwrap_or(0.0));
        // A set clock goes on from where it was, plus the time away.
        let now = self.core.clock_is_set().then(|| self.core.now_utc() + start.away.unwrap_or(0.0));
        let dir = self.dir.clone();
        for f in &self.start_models {
            let p = dir.join("server").join(f);
            let b = std::fs::read(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
            start.files.push((f.clone(), b));
        }
        self.keep_dir = true;
        drop(self);
        let mut s = Self::open(
            &dir,
            &start.world,
            start.files,
            &start.bots,
            start.project_root.as_deref(),
            start.away,
            false,
        )?;
        if let Some(t) = now {
            s.set_clock(t);
        }
        Ok(s)
    }

    /// The real time scripts see this tick (`game.now`), UTC seconds.
    pub fn now_utc(&self) -> f64 {
        self.core.now_utc()
    }

    /// From now on scripts see this real time (`game.now`), UTC seconds,
    /// running on with the ticks, so the game plays the same every time.
    /// Kept for replays (play_rewind) and play_restart.
    pub fn set_clock(&mut self, utc: f64) {
        self.core.set_clock(utc);
        self.start.now = Some(utc);
    }

    fn open(
        dir: &Path,
        world: &str,
        files: Vec<(String, Vec<u8>)>,
        bots: &[String],
        project_root: Option<&Path>,
        away: Option<f64>,
        fresh: bool,
    ) -> ApiResult<Self> {
        if bots.is_empty() || bots.len() > MAX_BOTS {
            return Err(ApiError::invalid("bots", format!("1 to {MAX_BOTS} bots")));
        }
        for (i, b) in bots.iter().enumerate() {
            bot_name(b)?;
            if bots[..i].contains(b) {
                return Err(ApiError::invalid("bots", format!("bot name '{b}' appears twice")));
            }
        }
        if fresh {
            let _ = std::fs::remove_dir_all(dir);
        }
        std::fs::create_dir_all(dir).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display())))?;
        let start = StartInfo {
            world: world.into(),
            files: files.iter().filter(|f| !is_model(&f.0)).cloned().collect(),
            bots: bots.to_vec(),
            project_root: project_root.map(Path::to_path_buf),
            away,
            now: None,
        };
        let start_models = files.iter().filter(|f| is_model(&f.0)).map(|f| f.0.clone()).collect();
        let mut core = ServerCore::new(&dir.join("server"), world, files, "play").map_err(|e| {
            if fresh {
                let _ = std::fs::remove_dir_all(dir);
            }
            ApiError::new(ErrorCode::FailedPrecondition, format!("could not start the game: {e}"))
        })?;
        core.host = Some(Box::new(voxel_net::host::Practice::default()));
        core.away = away;
        if let Some(root) = project_root {
            match voxel_script::ScriptRules::from_project(root) {
                Ok(r) => core.rules = Some(Box::new(r)),
                Err(e) => core.log.push(LogLine::Error(format!("scripts did not load: {e}"))),
            }
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let inner = core.rules.take();
        core.rules = Some(Box::new(Recorder {
            log: events.clone(),
            inner,
        }));
        let mut s = Self {
            world: world.into(),
            dir: dir.to_path_buf(),
            core,
            bots: Vec::new(),
            events,
            messages: Vec::new(),
            sounds: Vec::new(),
            effects: Vec::new(),
            flares: Default::default(),
            cutscenes: Vec::new(),
            log: Vec::new(),
            moved: Default::default(),
            before: Default::default(),
            errors: 0,
            now: 0.0,
            count_bytes: false,
            bytes_down: 0,
            bytes_up: 0,
            observed: BTreeMap::new(),
            minds: BTreeMap::new(),
            start,
            start_models,
            history: Vec::new(),
            log_total: 0,
            telemetry: None,
            keep_dir: false,
            dir_lock: None,
        };
        for (i, name) in bots.iter().enumerate() {
            let mut client = ClientCore::new(&dir.join(format!("bot-{name}")), name);
            client.hello("");
            s.bots.push(Bot {
                name: name.clone(),
                id: i as u64 + 1,
                client,
                line: Default::default(),
                arrived: false,
                seen_messages: 0,
                heard_loops: Vec::new(),
                route: None,
                arm: ArmState::default(),
                pad: Default::default(),
                holds_primary: false,
            });
        }
        s.pump()?;
        if let Some(b) = s.bots.iter().find(|b| !b.client.ready) {
            return Err(ApiError::new(
                ErrorCode::Internal,
                format!("bot '{}' did not get into the game", b.name),
            ));
        }
        // One tick so joins are simulated and reported.
        s.core.tick();
        s.pump()?;
        s.collect_log();
        s.follow_flares();
        Ok(s)
    }

    /// Deliver queued messages both ways until quiet.
    fn pump(&mut self) -> ApiResult<()> {
        for _ in 0..4 {
            let mut any = false;
            for b in self.bots.iter_mut() {
                for m in b.client.take_out() {
                    any = true;
                    if self.count_bytes {
                        self.bytes_up += b.line.up(&m).map_or(0, |n| n as u64);
                    }
                    match m {
                        ClientMsg::Hello { version, name, .. } => {
                            self.core
                                .connect(b.id, version, &name, true)
                                .map_err(|e| ApiError::new(ErrorCode::FailedPrecondition, format!("bot '{name}' refused: {e}")))?;
                        }
                        m => self.core.handle(b.id, m),
                    }
                }
            }
            for o in self.core.take_outgoing() {
                any = true;
                if self.count_bytes {
                    // Counted as sent to a client over the network.
                    if let Some(b) = self.bots.iter_mut().find(|b| b.id == o.to) {
                        self.bytes_down += b.line.down(o.msg.clone(), &o.blob).map_or(0, |n| n as u64);
                    }
                }
                if let Some(b) = self.bots.iter_mut().find(|b| b.id == o.to) {
                    b.client.receive(o.msg, o.blob, self.now).map_err(err)?;
                }
            }
            if !any {
                break;
            }
        }
        Ok(())
    }

    fn collect_log(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for l in self.core.log.drain(..) {
            out.push(match l {
                LogLine::Info(t) => t,
                LogLine::Error(t) => {
                    self.errors += 1;
                    format!("ERROR {t}")
                }
            });
        }
        self.log_total += out.len() as u64;
        self.log.extend(out.iter().cloned());
        let n = self.log.len();
        if n > KEEP_LOG {
            self.log.drain(..n - KEEP_LOG);
        }
        out
    }

    fn collect_messages(&mut self) -> Vec<MessageLine> {
        let tick = self.core.sim.tick;
        let mut out = Vec::new();
        for b in self.bots.iter_mut() {
            // The client keeps only the latest messages.
            let fresh = (b.client.messages_got - b.seen_messages).min(b.client.messages.len());
            for (from, text) in &b.client.messages[b.client.messages.len() - fresh..] {
                out.push(MessageLine {
                    tick,
                    to: b.name.clone(),
                    from: from.clone(),
                    text: text.clone(),
                });
            }
            b.seen_messages = b.client.messages_got;
        }
        self.messages.extend(out.iter().cloned());
        let n = self.messages.len();
        if n > KEEP_LOG {
            self.messages.drain(..n - KEEP_LOG);
        }
        out
    }

    fn collect_sounds(&mut self) {
        let tick = self.core.sim.tick;
        let mut out = Vec::new();
        for b in self.bots.iter_mut() {
            for c in b.client.sounds.drain(..) {
                out.push((b.name.clone(), c));
            }
        }
        for (heard_by, c) in out {
            let by = c.by.map(|id| self.entity_name(id));
            self.sounds.push(SoundLine {
                tick,
                heard_by,
                name: c.name,
                pos: c.pos,
                volume: c.volume,
                material: c.material,
                by,
                slot: None,
            });
        }
        // Looping sounds that changed for each bot.
        for b in self.bots.iter_mut() {
            let now: Vec<(String, String, Option<[f64; 3]>, f32)> = b
                .client
                .loops
                .iter()
                .map(|l| (l.slot.clone(), l.name.clone(), l.pos, l.volume))
                .collect();
            for (slot, name, pos, volume) in &now {
                let before = b.heard_loops.iter().find(|x| &x.0 == slot).map(|x| x.1.as_str());
                if before.unwrap_or("") != name.as_str() {
                    self.sounds.push(SoundLine {
                        tick,
                        heard_by: b.name.clone(),
                        name: name.clone(),
                        pos: *pos,
                        volume: *volume,
                        material: None,
                        by: None,
                        slot: Some(slot.clone()),
                    });
                }
            }
            for (slot, name, ..) in &b.heard_loops {
                if !name.is_empty() && !now.iter().any(|x| &x.0 == slot) {
                    self.sounds.push(SoundLine {
                        tick,
                        heard_by: b.name.clone(),
                        name: String::new(),
                        pos: None,
                        volume: 0.0,
                        material: None,
                        by: None,
                        slot: Some(slot.clone()),
                    });
                }
            }
            b.heard_loops = now;
        }
        let n = self.sounds.len();
        if n > KEEP_LOG {
            self.sounds.drain(..n - KEEP_LOG);
        }
        for b in self.bots.iter_mut() {
            for c in b.client.effects.drain(..) {
                self.effects.push(EffectLine {
                    tick,
                    seen_by: b.name.clone(),
                    name: c.name,
                    pos: c.pos,
                    material: c.material,
                    dir: c.dir,
                });
            }
        }
        let n = self.effects.len();
        if n > KEEP_LOG {
            self.effects.drain(..n - KEEP_LOG);
        }
        for b in &self.bots {
            let Some(c) = &b.client.cutscene else { continue };
            let seen = self
                .cutscenes
                .iter()
                .rev()
                .any(|x| x.seen_by == b.name && x.name == c.name && x.start == c.start);
            if !seen {
                self.cutscenes.push(CutsceneLine {
                    tick,
                    seen_by: b.name.clone(),
                    name: c.name.clone(),
                    start: c.start,
                    seconds: c.seconds,
                });
            }
        }
        let n = self.cutscenes.len();
        if n > KEEP_LOG {
            self.cutscenes.drain(..n - KEEP_LOG);
        }
    }

    pub fn cutscenes_since(&self, tick: u64) -> Vec<CutsceneLine> {
        self.cutscenes.iter().filter(|x| x.tick >= tick).cloned().collect()
    }

    pub fn effects_since(&self, tick: u64) -> Vec<EffectLine> {
        self.effects.iter().filter(|x| x.tick >= tick).cloned().collect()
    }

    pub fn sounds_since(&self, tick: u64) -> Vec<SoundLine> {
        self.sounds.iter().filter(|x| x.tick >= tick).cloned().collect()
    }

    pub(crate) fn bot_index(&self, name: &str, field: &str) -> ApiResult<usize> {
        self.bots.iter().position(|b| b.name == name).ok_or_else(|| {
            ApiError::invalid(field, format!("no bot named '{name}'")).with_hint(format!(
                "bots: {}",
                self.bots.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ")
            ))
        })
    }

    pub fn tick(&self) -> u64 {
        self.core.sim.tick
    }

    /// Milliseconds the server's last tick took, measured on this machine.
    /// Whether the game keeps its world's changes between sessions.
    pub fn saves_world(&self) -> bool {
        self.core.saves_world()
    }

    pub(crate) fn server_tick_ms(&self) -> f64 {
        self.core.tick_ms
    }

    /// The running simulation (entities, players), read-only.
    pub(crate) fn sim(&self) -> &voxel_sim::Sim {
        &self.core.sim
    }

    /// Start counting message bytes between bots and server from zero.
    pub(crate) fn count_bytes(&mut self) {
        self.count_bytes = true;
        self.bytes_down = 0;
        self.bytes_up = 0;
    }

    /// Bytes counted since [`Self::count_bytes`]: (server to bots, bots
    /// to server).
    pub(crate) fn bytes(&self) -> (u64, u64) {
        (self.bytes_down, self.bytes_up)
    }

    /// Events recorded so far (index into the event log).
    pub(crate) fn event_count(&self) -> usize {
        self.events.lock().unwrap().len()
    }

    /// Events from index `from` of the event log, with names.
    pub(crate) fn events_from(&self, from: usize) -> Vec<EventLine> {
        self.event_lines(from)
    }

    /// Path a character would walk in the game's world as it is now
    /// (scripts may have opened or closed ways).
    /// The project as the game server sees it (dialogues, quests).
    pub(crate) fn session(&self) -> &voxel_api::Session {
        &self.core.session
    }

    /// The highest `below` of the game's kit/killzone entities: players
    /// under it are killed, so paths keep above it.
    pub(crate) fn kill_below(&self) -> Option<f64> {
        self.core
            .sim
            .entities
            .values()
            .filter(|e| e.script.as_deref() == Some("kit/killzone"))
            .filter_map(|e| e.props.get("below").and_then(|v| v.as_f64()))
            .reduce(f64::max)
    }

    /// Places a character can stand, firmly (not on a rim), within
    /// `radius` metres of `at` (flat) and `dy` metres of its height, every
    /// half metre, nearest to `at` first.
    pub(crate) fn stand_spots(&self, at: DVec3, radius: f64, dy: f64) -> Vec<DVec3> {
        let Ok(mut w) = self.core.session.sim_world() else {
            return Vec::new();
        };
        let p = self.core.sim.nav;
        let n = (radius / 0.5).ceil() as i32;
        let mut out = Vec::new();
        for ix in -n..=n {
            for iz in -n..=n {
                let q = DVec3::new(at.x + ix as f64 * 0.5, at.y, at.z + iz as f64 * 0.5);
                if (q - at).length() > radius {
                    continue;
                }
                if let Some(f) = voxel_sim::nav::floor_near(&mut w, &p, q, dy, dy)
                    && voxel_sim::nav::over_ground(&mut w, &p, f)
                {
                    out.push(f);
                }
            }
        }
        out.sort_by(|a, b| (*a - at).length().total_cmp(&(*b - at).length()));
        out
    }

    /// The way from `from` to `to`, in the world the game itself collides
    /// with, which remembers what it looked at: finding the way again and
    /// again in a big world costs little after the first time.
    pub(crate) fn nav_path(&mut self, from: DVec3, to: DVec3, max_nodes: usize) -> Result<voxel_sim::nav::NavPath, String> {
        let mut p = self.core.sim.nav;
        p.max_nodes = max_nodes;
        p.lowest = p.lowest.or(self.kill_below());
        voxel_sim::nav::find_path(self.core.world_mut(), &p, from, to).map_err(|e| e.to_string())
    }

    /// Every log line kept (errors start "ERROR") and the number of errors
    /// logged in all.
    pub(crate) fn log_all(&self) -> (&[String], usize) {
        (&self.log, self.errors)
    }

    /// Run a step: bots follow their inputs for up to `spec.ticks` ticks.
    pub fn step(&mut self, spec: &StepSpec, cancel: &Cancel) -> ApiResult<StepReport> {
        self.step_observed(spec, cancel, &mut |_, _| Ok(()))
    }

    /// [`Self::step`], calling `on_tick(self, ticks_run)` after every tick
    /// (before `until` is checked), for recordings.
    pub(crate) fn step_observed(
        &mut self,
        spec: &StepSpec,
        cancel: &Cancel,
        on_tick: &mut dyn FnMut(&mut Self, u64) -> ApiResult<()>,
    ) -> ApiResult<StepReport> {
        let t0 = std::time::Instant::now();
        if spec.ticks == 0 || spec.ticks > MAX_STEP_TICKS {
            return Err(ApiError::invalid("ticks", format!("1 to {MAX_STEP_TICKS} (30 per second)")));
        }
        if spec.ticks * self.bots.len() as u64 > MAX_BOT_TICKS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("{} ticks x {} bots is over {MAX_BOT_TICKS}", spec.ticks, self.bots.len()),
            )
            .with_field("ticks")
            .with_hint("run fewer ticks per step"));
        }
        // Check every input before anything runs.
        let mut plan: Vec<Option<BotInput>> = vec![None; self.bots.len()];
        for (i, inp) in spec.inputs.iter().enumerate() {
            let f = format!("inputs[{i}]");
            let b = self.bot_index(&inp.bot, &format!("{f}.bot"))?;
            if plan[b].is_some() {
                return Err(ApiError::invalid(format!("{f}.bot"), format!("bot '{}' is listed twice", inp.bot)));
            }
            if inp.r#move.is_some() && inp.toward.is_some() {
                return Err(ApiError::invalid(f, "give move or toward, not both"));
            }
            for (name, v) in [("move", inp.r#move.map(|m| m.to_vec())), ("toward", inp.toward.map(|m| m.to_vec()))] {
                if let Some(v) = v
                    && v.iter().any(|x| !x.is_finite() || x.abs() > 1e6)
                {
                    return Err(ApiError::invalid(format!("{f}.{name}"), "must be finite numbers"));
                }
            }
            let mut inp = inp.clone();
            if let Some(p) = &inp.aim_at {
                inp.aim_at = Some(Place::At(self.place(b, p, &format!("{f}.aim_at"))?));
            }
            if let Some(c) = inp.cheat.as_mut()
                && let Some(p) = &c.teleport
            {
                c.teleport = Some(Place::At(self.place(b, p, &format!("{f}.cheat.teleport"))?));
            }
            let inp = &inp;
            let aim = self.aim_dir(b, inp.aim, inp.aim_point(), &f)?;
            if let Some(p) = &inp.pad {
                p.check(&f, spec.ticks)?;
                if inp.r#move.is_some() || inp.toward.is_some() || inp.jump || inp.run || inp.dive || inp.hold_primary || inp.hold_secondary
                {
                    let what = "a bot with a controller moves by it alone: leave out move, toward, jump, run, dive and hold_*";
                    return Err(ApiError::invalid(format!("{f}.pad"), what)
                        .with_hint("{\"left\": [0, 1]} walks forward, {\"hold\": [\"A\"]} jumps"));
                }
            }
            if let Some(c) = &inp.chat
                && (c.is_empty() || c.chars().count() > 200)
            {
                return Err(ApiError::invalid(format!("{f}.chat"), "1 to 200 characters"));
            }
            if let Some(n) = inp.choose {
                let shown = self.bots[b].client.dialogue.as_ref().map(|d| d.choices.len());
                match shown {
                    None => {
                        return Err(
                            ApiError::invalid(format!("{f}.choose"), format!("bot '{}' is not in a conversation", inp.bot))
                                .with_hint("play_state shows each bot's dialogue; a script starts one with game.talk"),
                        );
                    }
                    Some(c) if n == 0 || n as usize > c => {
                        return Err(ApiError::invalid(
                            format!("{f}.choose"),
                            format!("the conversation offers answers 1 to {c}"),
                        ));
                    }
                    Some(_) => {}
                }
            }
            if let Some(c) = &inp.cheat {
                if let Some(Place::At(t)) = c.teleport
                    && t.iter().any(|x| !x.is_finite() || x.abs() > 1e6)
                {
                    return Err(ApiError::invalid(format!("{f}.cheat.teleport"), "must be finite numbers"));
                }
                if let Some(h) = c.time_of_day
                    && !(h.is_finite() && (0.0..=24.0).contains(&h))
                {
                    return Err(ApiError::invalid(format!("{f}.cheat.time_of_day"), "hours 0 to 24"));
                }
            }
            if let Some(bp) = &inp.pointer
                && (!bp.at.iter().all(|x| x.is_finite() && x.abs() < 1e6)
                    || !bp.screen.into_iter().chain(bp.start).flatten().all(|x| x.is_finite()))
            {
                return Err(ApiError::invalid(
                    format!("{f}.pointer"),
                    "at, screen and start must be finite numbers",
                ));
            }
            if let Some(id) = &inp.click {
                let shown = self.buttons(&self.bots[b].client);
                if !shown.iter().any(|x| &x.id == id) {
                    let what = match (&self.bots[b].client.ui.screen, shown.is_empty()) {
                        (None, _) => format!("bot '{}' is shown no game screen", inp.bot),
                        (Some(sc), true) => format!("screen '{sc}' shows no buttons now"),
                        (Some(sc), false) => format!(
                            "screen '{sc}' shows no button '{id}'; it shows {}",
                            shown.iter().map(|x| format!("'{}'", x.id)).collect::<Vec<_>>().join(", ")
                        ),
                    };
                    let what = match self.busy_note() {
                        Some(b) => format!("{what}; {b}"),
                        None => what,
                    };
                    return Err(ApiError::invalid(format!("{f}.click"), what)
                        .with_hint("play_state lists each bot's screen and buttons; a script shows a screen with game.ui"));
                }
            }
            if !inp.type_in.is_empty() {
                let shown = self.inputs(&self.bots[b].client);
                for (id, text) in &inp.type_in {
                    if !shown.iter().any(|x| &x.id == id) {
                        let list = shown.iter().map(|x| format!("'{}'", x.id)).collect::<Vec<_>>().join(", ");
                        let what = if shown.is_empty() {
                            format!("bot '{}' is shown no input now", inp.bot)
                        } else {
                            format!("no input '{id}' shows now; it shows {list}")
                        };
                        return Err(ApiError::invalid(format!("{f}.type_in"), what)
                            .with_hint("play_state lists each bot's inputs; a screen element of kind \"input\" is one"));
                    }
                    if text.chars().count() > voxel_ui::MAX_INPUT {
                        return Err(ApiError::invalid(
                            format!("{f}.type_in"),
                            format!("at most {} letters", voxel_ui::MAX_INPUT),
                        ));
                    }
                }
            }
            let mut inp = inp.clone();
            // Aiming somewhere turns the bot to face it, unless told
            // otherwise; without `act` it only looks there.
            if let Some(d) = aim {
                inp.aim = Some(d.to_array());
                inp.yaw.get_or_insert(d.z.atan2(d.x).to_degrees());
                inp.pitch.get_or_insert(d.y.clamp(-1.0, 1.0).asin().to_degrees());
            }
            plan[b] = Some(inp);
        }
        for b in self.bots.iter_mut() {
            b.arrived = false;
        }
        // Test shortcuts first, then one-shot actions and chat.
        for (i, p) in plan.iter().enumerate() {
            if let Some(c) = p.as_ref().and_then(|p| p.cheat.as_ref()) {
                let entity = voxel_sim::EntityId(self.bots[i].client.entity);
                let problems = self.cheat(entity, c);
                if !problems.is_empty() {
                    return Err(ApiError::invalid(format!("inputs[{i}].cheat"), problems.join("; ")));
                }
            }
        }
        for (b, p) in self.bots.iter_mut().zip(&plan) {
            if let Some(p) = p {
                if let Some(a) = &p.action {
                    b.client.act(a.clone());
                }
                if let Some(bp) = &p.pointer {
                    let from = b.client.camera_pos();
                    let dir = (DVec3::from_array(bp.at) - from).try_normalize().unwrap_or(DVec3::NEG_Y);
                    let buttons = match bp.phase {
                        voxel_sim::PointerPhase::Press | voxel_sim::PointerPhase::Drag => bp.button.into_iter().collect(),
                        _ => Vec::new(),
                    };
                    b.client.pointer(voxel_sim::Pointer {
                        phase: bp.phase,
                        button: bp.button,
                        screen: bp.screen.unwrap_or([0.5, 0.5]),
                        start: bp.start,
                        from: from.to_array(),
                        dir: dir.to_array(),
                        buttons,
                        shift: bp.shift,
                        ctrl: bp.ctrl,
                        alt: bp.alt,
                        held: Vec::new(),
                        over: bp.over.clone(),
                        on_screen: false,
                    });
                }
                if let Some(which) = p.act {
                    match &p.pointer {
                        // A click on the world through the pointer: from
                        // the camera.
                        Some(bp) => {
                            let from = b.client.camera_pos();
                            b.client.press_from(which, Some(DVec3::from_array(bp.at) - from), Some(from));
                        }
                        None => {
                            // No aim given: where the bot looks during this step.
                            let d = p.aim.map(DVec3::from_array).unwrap_or_else(|| {
                                let (yaw, pitch) = b.client.look();
                                look_dir(p.yaw.unwrap_or(yaw), p.pitch.unwrap_or(pitch))
                            });
                            b.client.press(which, Some(d));
                        }
                    }
                }
                if let Some(c) = &p.chat {
                    b.client.chat(c);
                }
                for (name, down) in &p.controls {
                    b.client.control(name, *down);
                }
                if let Some(n) = p.choose {
                    b.client.dialogue_choose(n.saturating_sub(1));
                }
                if let Some(id) = &p.click {
                    b.client.ui_press(id, p.right, p.shift);
                }
                for (id, text) in &p.type_in {
                    b.client.ui_type(id, text);
                }
            }
        }
        // Bots sent to a point in water swim to its depth.
        let wet_goal: Vec<bool> = plan
            .iter()
            .map(|p| p.as_ref().and_then(|p| p.toward).is_some_and(|t| self.liquid_at(t)))
            .collect();
        let first_event = self.events.lock().unwrap().len();
        let first_message = self.messages.len();
        let first_sound = self.sounds.len();
        let first_effect = self.effects.len();
        let first_flare = self.flares.total;
        let mut log = Vec::new();
        let mut stopped = None;
        let mut ran = 0;
        // Kept up to date tick by tick, so a step stopped part way (an
        // error, a cancel) is still recorded as far as it ran.
        if let Some(c) = spec.clock {
            if !c.is_finite() || !(0.0..=1e10).contains(&c) {
                return Err(ApiError::invalid("clock", "seconds to move the clock on, 0 or more"));
            }
            let now = self.core.now_utc();
            self.core.set_clock(now + c);
        }
        self.history.push(StepSpec {
            ticks: 0,
            inputs: spec.inputs.clone(),
            until: None,
            clock: spec.clock,
        });
        while ran < spec.ticks {
            cancel.check()?;
            self.now += DT;
            for (i, (b, p)) in self.bots.iter_mut().zip(&plan).enumerate() {
                let pad = p.as_ref().and_then(|p| p.pad.as_ref());
                let c = if let Some(pad) = pad {
                    b.client.plays_with(pad.kind.unwrap_or(voxel_net::pad::Device::Xbox));
                    b.play_pad(&pad.at(ran), p.as_ref(), ran == 0)
                } else {
                    // It was put down: what it held is let go.
                    if ran == 0 && b.pad.holds() {
                        b.play_pad(&Default::default(), None, false);
                    }
                    let swims = wet_goal[i] && self.core.sim.in_water(voxel_sim::EntityId(b.client.entity));
                    controls(&b.client, p.as_ref(), &mut b.arrived, swims)
                };
                b.holds_primary = c.primary;
                b.client.update(DT, c);
            }
            self.pump()?;
            self.note_places();
            self.core.tick();
            self.pump()?;
            ran += 1;
            if let Some(h) = self.history.last_mut() {
                h.ticks = ran;
            }
            self.track_moved();
            let tick = self.core.sim.tick;
            for (b, p) in self.bots.iter_mut().zip(&plan) {
                let pressed = ran == 1 && p.as_ref().is_some_and(|p| p.act == Some(voxel_sim::ActionKind::Primary));
                let held = b.holds_primary;
                b.arm.follow(&b.client.first_person, tick, pressed, held);
            }
            log.extend(self.collect_log());
            self.collect_messages();
            self.collect_sounds();
            self.follow_flares();
            on_tick(self, ran)?;
            if let Some(u) = &spec.until
                && let Some(why) = self.until_met(u, first_event, first_message, &plan)
            {
                stopped = Some(why);
                break;
            }
        }
        let events = self.event_lines(first_event);
        Ok(StepReport {
            tick: self.tick(),
            ticks_run: ran,
            game_time_s: self.tick() as f64 / TICK_HZ as f64,
            stopped_because: stopped,
            bots: self.bot_states(),
            events,
            messages: self.messages[first_message.min(self.messages.len())..].to_vec(),
            sounds: self.sounds[first_sound.min(self.sounds.len())..].to_vec(),
            effects: self.effects[first_effect.min(self.effects.len())..].to_vec(),
            flares: self.flares_after(first_flare).to_vec(),
            log,
            real_ms: t0.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn until_met(&self, u: &Until, first_event: usize, first_message: usize, plan: &[Option<BotInput>]) -> Option<String> {
        if let Some(t) = &u.trigger_enter {
            let ev = self.events.lock().unwrap();
            for (_, e) in &ev[first_event.min(ev.len())..] {
                if let SimEvent::TriggerEnter { trigger_name, entity, .. } = e
                    && trigger_name == t
                    && u.bot.as_ref().is_none_or(|b| self.bot_entity(b) == Some(entity.0))
                {
                    return Some(format!("trigger_enter {t}"));
                }
            }
        }
        if u.arrived {
            let walkers: Vec<_> = self
                .bots
                .iter()
                .zip(plan)
                .filter(|(_, p)| p.as_ref().is_some_and(|p| p.toward.is_some()))
                .collect();
            if !walkers.is_empty() && walkers.iter().all(|(b, _)| b.arrived) {
                return Some("arrived".into());
            }
        }
        if let Some(m) = &u.message
            && self.messages[first_message.min(self.messages.len())..]
                .iter()
                .any(|l| l.text.contains(m.as_str()))
        {
            return Some(format!("message \"{m}\""));
        }
        None
    }

    /// The direction a bot aims in: `aim` as given, or towards `aim_at`
    /// from its eyes. None when neither is given. `f` names the input
    /// for errors.
    fn aim_dir(&self, bot: usize, aim: Option<[f64; 3]>, aim_at: Option<[f64; 3]>, f: &str) -> ApiResult<Option<DVec3>> {
        let (name, v) = match (aim, aim_at) {
            (None, None) => return Ok(None),
            (Some(_), Some(_)) => {
                return Err(ApiError::invalid(
                    f.to_string(),
                    "give aim (a direction) or aim_at (a point), not both",
                ));
            }
            (Some(a), None) => ("aim", a),
            (None, Some(a)) => ("aim_at", a),
        };
        if v.iter().any(|x| !x.is_finite() || x.abs() > 1e6) {
            return Err(ApiError::invalid(format!("{f}.{name}"), "must be finite numbers"));
        }
        let v = DVec3::from_array(v);
        let d = if name == "aim" { v } else { v - self.eye_of(bot) };
        d.try_normalize().map(Some).ok_or_else(|| {
            if name == "aim" {
                ApiError::invalid(format!("{f}.aim"), "a direction cannot be [0, 0, 0]").with_hint("for example [1, 0, 0] aims along +x")
            } else {
                ApiError::invalid(format!("{f}.aim_at"), "that point is the bot's own eyes")
                    .with_hint("aim at the target's position, about 1 m above its feet")
            }
        })
    }

    /// The point a [`Place`] names now, for bot `bot` (the nearest of a
    /// kind is nearest to it). `f` names the field for errors.
    pub(crate) fn place(&self, bot: usize, p: &Place, f: &str) -> ApiResult<[f64; 3]> {
        let finite = |v: &[f64], what: &str| -> ApiResult<()> {
            if v.iter().all(|x| x.is_finite() && x.abs() <= 1e6) {
                Ok(())
            } else {
                Err(ApiError::invalid(format!("{f}{what}"), "must be finite numbers"))
            }
        };
        let s = match p {
            Place::At(a) => {
                finite(a, "")?;
                return Ok(*a);
            }
            Place::From(s) => s,
        };
        let offset = DVec3::from_array(s.offset.unwrap_or_default());
        finite(&offset.to_array(), ".offset")?;
        let base = if let Some(name) = &s.entity {
            if s.x.is_some() || s.z.is_some() || s.y.is_some() || s.above_ground.is_some() {
                return Err(ApiError::invalid(
                    f.to_string(),
                    "give entity (and offset), or x and z (with above_ground or y), not both",
                ));
            }
            let me = voxel_sim::EntityId(self.bots[bot].client.entity);
            let from = self.eye_of(bot);
            let ents = &self.core.sim.entities;
            let found = ents.values().find(|e| &e.name == name && e.id != me).or_else(|| {
                ents.values().filter(|e| &e.kind == name && e.id != me).min_by(|a, b| {
                    let da = a.pos().distance_squared(from);
                    let db = b.pos().distance_squared(from);
                    da.total_cmp(&db)
                })
            });
            let Some(e) = found else {
                let mut kinds: Vec<&str> = ents.values().map(|e| e.kind.as_str()).collect();
                kinds.sort_unstable();
                kinds.dedup();
                kinds.truncate(20);
                return Err(ApiError::invalid(
                    format!("{f}.entity"),
                    format!("no entity named '{name}' and none of that kind; kinds here: {}", kinds.join(", ")),
                )
                .with_hint("play_state lists the entities with their names and kinds"));
            };
            e.pos()
        } else {
            let (Some(x), Some(z)) = (s.x, s.z) else {
                return Err(ApiError::invalid(f.to_string(), "give x and z (a place on the ground), or entity")
                    .with_hint("{\"x\": 40, \"z\": 26, \"above_ground\": 0} or {\"entity\": \"sign\", \"offset\": [0, 1, 0]}"));
            };
            finite(&[x, z], "")?;
            let y = match (s.y, s.above_ground) {
                (Some(_), Some(_)) => {
                    return Err(ApiError::invalid(
                        f.to_string(),
                        "give y (a fixed height) or above_ground, not both",
                    ));
                }
                (Some(y), None) => {
                    finite(&[y], ".y")?;
                    y
                }
                (None, h) => {
                    let h = h.unwrap_or(0.0);
                    finite(&[h], ".above_ground")?;
                    let g = self.core.session.ground_height(&[[x, z]], &Cancel::new(None))?;
                    let Some(ground) = g.first().and_then(|g| g.height) else {
                        return Err(ApiError::invalid(f.to_string(), format!("there is no ground at x {x}, z {z}")));
                    };
                    ground + h
                }
            };
            DVec3::new(x, y, z)
        };
        Ok((base + offset).to_array())
    }

    /// Where a bot's eyes are, as the server sees it.
    pub(crate) fn eye_of(&self, bot: usize) -> DVec3 {
        let id = voxel_sim::EntityId(self.bots[bot].client.entity);
        let feet = self
            .core
            .sim
            .entities
            .get(&id)
            .map(|e| e.pos())
            .unwrap_or_else(|| self.bots[bot].client.feet());
        feet + DVec3::Y * self.core.sim.eye_height_of(id)
    }

    /// What a bot would hit if it attacked now: the first entity or voxel
    /// on a line from its eyes (see [`AimReport`]).
    pub fn aim(&mut self, bot: &str, aim: Option<[f64; 3]>, aim_at: Option<Place>, range: f64, reach: f64) -> ApiResult<AimReport> {
        let b = self.bot_index(bot, "bot")?;
        let aim_at = aim_at.map(|p| self.place(b, &p, "aim_at")).transpose()?;
        if !(range.is_finite() && range > 0.0 && range <= voxel_sim::hit::MAX_RANGE) {
            return Err(ApiError::invalid(
                "range",
                format!("more than 0 and at most {} m", voxel_sim::hit::MAX_RANGE),
            ));
        }
        if !(reach.is_finite() && (0.0..=64.0).contains(&reach)) {
            return Err(ApiError::invalid("reach", "0 to 64 m"));
        }
        let eye = self.eye_of(b);
        let dir = match self.aim_dir(b, aim, aim_at, "")? {
            Some(d) => d,
            None => {
                let (yaw, pitch) = self.bots[b].client.look();
                look_dir(yaw, pitch)
            }
        };
        let me = voxel_sim::EntityId(self.bots[b].client.entity);
        let hit = self.core.hit_scan(eye, dir, range, &[me]);
        let near = if reach > 0.0 {
            self.core.hit_sphere(eye + dir * (reach * 0.5), reach * 0.5 + 0.2, &[me])
        } else {
            Vec::new()
        };
        let state = self.state();
        let line = |id: voxel_sim::EntityId| state.entities.iter().find(|e| e.id == id.0).cloned();
        Ok(AimReport {
            eye: eye.to_array(),
            aim: dir.to_array(),
            hit: hit.map(|h| AimHit {
                what: if h.entity.is_some() { "entity" } else { "voxels" }.into(),
                entity: h.entity.and_then(line),
                point: h.point.to_array(),
                distance: h.distance,
            }),
            in_reach: near.into_iter().filter_map(|(id, _)| line(id)).collect(),
        })
    }

    pub(crate) fn bot_entity(&self, name: &str) -> Option<u32> {
        self.bots.iter().find(|b| b.name == name).map(|b| b.client.entity)
    }

    fn entity_name(&self, id: u32) -> String {
        if let Some(b) = self.bots.iter().find(|b| b.client.entity == id) {
            return b.name.clone();
        }
        self.core
            .sim
            .entities
            .get(&voxel_sim::EntityId(id))
            .map(|e| {
                if e.name.is_empty() {
                    format!("{} {}", e.kind, id)
                } else {
                    e.name.clone()
                }
            })
            .unwrap_or_default()
    }

    /// Write telemetry for this game to `<project>/telemetry/` (source
    /// "bots"), as a real server does for players.
    /// Games that `game.nearby` lists in this test, as if they were open
    /// on the network (a test game has no network).
    pub fn pretend_nearby(&mut self, games: Vec<voxel_net::lan::Nearby>) {
        let game = self.core.game_id.clone();
        let nearby = games
            .into_iter()
            .map(|n| voxel_net::lan::Nearby { game: game.clone(), ..n })
            .collect();
        self.core.host = Some(Box::new(voxel_net::host::Practice {
            nearby,
            ..Default::default()
        }));
    }

    pub fn record_telemetry(&mut self, project_root: &Path) -> ApiResult<()> {
        let r = voxel_net::telemetry::Recorder::start(project_root, &self.world, "bots").map_err(|e| ApiError::new(ErrorCode::Io, e))?;
        self.core.rules = Some(r.wrap(self.core.rules.take()));
        self.telemetry = Some(r);
        Ok(())
    }

    fn event_lines(&self, from: usize) -> Vec<EventLine> {
        let ev = self.events.lock().unwrap();
        ev[from.min(ev.len())..]
            .iter()
            .map(|(tick, e)| {
                let who = match e {
                    SimEvent::PlayerJoined { name, .. } | SimEvent::PlayerLeft { name, .. } => name.clone(),
                    SimEvent::TriggerEnter { entity, .. } | SimEvent::TriggerLeave { entity, .. } => self.entity_name(entity.0),
                    SimEvent::Broken { name, .. } | SimEvent::Collapse { name, .. } if !name.is_empty() => name.clone(),
                    SimEvent::Broken { entity, .. }
                    | SimEvent::Collapse { entity, .. }
                    | SimEvent::JointBroke { a: entity, .. }
                    | SimEvent::BrokeOff { entity, .. }
                    | SimEvent::FellOut { entity }
                    | SimEvent::RunInto { entity, .. }
                    | SimEvent::GotUp { entity }
                    | SimEvent::Impact { entity, .. } => {
                        format!("#{}", entity.0)
                    }
                    SimEvent::Arrived { entity }
                    | SimEvent::Stuck { entity }
                    | SimEvent::NoWay { entity }
                    | SimEvent::EnterWater { entity }
                    | SimEvent::LeaveWater { entity }
                    | SimEvent::UiClick { entity, .. }
                    | SimEvent::UiInput { entity, .. }
                    | SimEvent::Chat { entity, .. }
                    | SimEvent::DialogueChoice { entity, .. }
                    | SimEvent::Action { entity, .. }
                    | SimEvent::Control { entity, .. }
                    | SimEvent::Device { entity, .. }
                    | SimEvent::JoinFailed { entity, .. }
                    | SimEvent::Pointer { entity, .. }
                    | SimEvent::DialogueEnd { entity, .. } => self.entity_name(entity.0),
                    SimEvent::ProjectileHit { owner, .. } => owner.map(|o| self.entity_name(o.0)).unwrap_or_default(),
                    SimEvent::Track { entity, .. } => entity.map(|o| self.entity_name(o.0)).unwrap_or_default(),
                };
                EventLine {
                    tick: *tick,
                    event: e.clone(),
                    who,
                }
            })
            .collect()
    }

    pub fn events_since(&self, tick: u64) -> Vec<EventLine> {
        self.event_lines(0).into_iter().filter(|e| e.tick >= tick).collect()
    }

    pub fn messages_since(&self, tick: u64) -> Vec<MessageLine> {
        self.messages.iter().filter(|m| m.tick >= tick).cloned().collect()
    }

    /// Do a bot's test shortcuts; returns what could not be done.
    fn cheat(&mut self, entity: voxel_sim::EntityId, c: &Cheat) -> Vec<String> {
        let mut problems = Vec::new();
        self.core.access(|a| {
            for (item, n) in &c.give {
                if let Err(e) = a.give(entity, item, *n) {
                    problems.push(format!("give {item}: {e}"));
                }
            }
            for (item, n) in &c.take {
                let have = a.player_data(entity).map_or(0, |d| d.count(item));
                if let Err(e) = a.take(entity, item, (*n).min(have)) {
                    problems.push(format!("take {item}: {e}"));
                }
            }
            for (k, v) in &c.data {
                let v = (!v.is_null()).then(|| v.clone());
                if let Err(e) = a.data_set(entity, k, v) {
                    problems.push(format!("data {k}: {e}"));
                }
            }
            if let Some(e) = a.sim.entities.get_mut(&entity) {
                for (k, v) in &c.props {
                    e.props.insert(k.clone(), v.clone());
                }
                if let Some(Place::At(t)) = c.teleport {
                    e.pos = t;
                    if let Some(ch) = e.character.as_mut() {
                        ch.pos = t;
                        ch.vel = [0.0; 3];
                    }
                }
            }
            if let Some(h) = c.time_of_day {
                let now = a.sim.tick as f64 * voxel_sim::DT;
                let (mut l, day_secs) = match &a.light.cue {
                    Some(cue) => (cue.at(now), cue.day_secs),
                    None => match a.session.lighting() {
                        Ok(l) => (l, 0.0),
                        Err(e) => {
                            problems.push(format!("time_of_day: {}", e.message));
                            return;
                        }
                    },
                };
                l.time = Some(h % 24.0);
                let tick = a.sim.tick;
                a.light.set(voxel_net::proto::LightCue {
                    lighting: l,
                    tick,
                    day_secs,
                    fade: 0.0,
                    from: None,
                    look: None,
                });
            }
        });
        problems
    }

    /// The buttons and clickable slots a client's game screen shows now (a
    /// slot by the first line of its tip, "" when empty).
    fn buttons(&self, client: &voxel_net::client::ClientCore) -> Vec<ButtonView> {
        let Some(screen) = &client.ui.screen else { return Vec::new() };
        let Ok(layout) = self.core.session.ui_get(screen) else {
            return Vec::new();
        };
        layout
            .place(1920.0, 1080.0, &client.ui_values())
            .into_iter()
            .filter(|p| p.click)
            .map(|p| ButtonView {
                id: p.id,
                text: p.item.map_or(p.text, |i| i.tip.lines().next().unwrap_or(&i.icon).into()),
            })
            .collect()
    }

    /// The screens a bot is shown now, with their values, the lowest first:
    /// the game's (game.ui) and the conversation it is in.
    pub fn bot_screens(&self, bot: &str) -> ApiResult<Vec<BotScreen>> {
        let b = self.bot_index(bot, "bot")?;
        let client = &self.bots[b].client;
        let mut out = Vec::new();
        if let Some(screen) = &client.ui.screen {
            out.push((screen.clone(), self.core.session.ui_get(screen)?, client.ui_values()));
        }
        // The conversation lies over it, as in the window.
        if let Some(v) = client.dialogue_values() {
            let name = voxel_ui::DIALOGUE;
            out.push((name.to_string(), self.core.session.engine_screen(name), v));
        }
        Ok(out)
    }

    /// The pictures scripts painted for a bot (`game.canvas`), by name.
    pub fn bot_canvases(&self, bot: &str) -> ApiResult<BTreeMap<String, voxel_net::canvas::Shown>> {
        let b = self.bot_index(bot, "bot")?;
        Ok(self.bots[b].client.canvases.clone())
    }

    /// The inputs a client's game screen shows now, with their starting
    /// text.
    fn inputs(&self, client: &voxel_net::client::ClientCore) -> Vec<ButtonView> {
        let Some(screen) = &client.ui.screen else { return Vec::new() };
        let Ok(layout) = self.core.session.ui_get(screen) else {
            return Vec::new();
        };
        layout
            .place(1920.0, 1080.0, &client.ui_values())
            .into_iter()
            .filter(|p| p.letters > 0)
            .map(|p| ButtonView { id: p.id, text: p.text })
            .collect()
    }

    /// Where script time went (see [`voxel_net::core::GameRules::profile`]),
    /// then optionally start counting again.
    pub fn profile(&mut self, reset: bool) -> voxel_net::core::Profile {
        let p = self.core.rules.as_ref().map(|r| r.profile()).unwrap_or_default();
        if reset && let Some(r) = self.core.rules.as_mut() {
            r.profile_reset();
        }
        p
    }

    /// Run code in the game's scripts (see [`voxel_net::core::GameRules::eval`]):
    /// what it returned and the lines it logged.
    pub fn eval(&mut self, ask: &voxel_net::core::EvalAsk) -> ApiResult<(voxel_net::core::Eval, Vec<String>)> {
        self.collect_log();
        let done = self.core.eval(ask);
        let logged = self.collect_log();
        let done = done.map_err(|e| ApiError::invalid("code", e).with_hint("without code it lists the script's variables"))?;
        Ok((done, logged))
    }

    pub fn log_tail(&self, n: usize) -> Vec<String> {
        self.log[self.log.len().saturating_sub(n)..].to_vec()
    }

    /// What a controller does for a bot (the first when none is named).
    pub fn pad_view(&self, bot: Option<&str>) -> ApiResult<PadView> {
        let b = &self.bots[bot.map_or(Ok(0), |n| self.bot_index(n, "bot"))?];
        let (pad, keys) = (&b.client.first_person.pad, &b.client.first_person.keys);
        let device = b.client.device;
        let shown = if device.is_pad() { device } else { voxel_net::pad::Device::Xbox };
        let controls = pad.all(keys).into_iter().map(|(control, buttons)| {
            let known = voxel_net::pad::CONTROLS.iter().find(|c| c.0 == control);
            PadLine {
                buttons,
                keys: keys.keys(&control),
                prompt: voxel_net::pad::prompt(&control, shown, keys, pad),
                does: known
                    .map_or("made by the game: the \"control\" event and game.held", |c| c.2)
                    .into(),
                control,
            }
        });
        let mut settings: BTreeMap<_, _> = match serde_json::to_value(pad) {
            Ok(serde_json::Value::Object(m)) => m.into_iter().collect(),
            _ => BTreeMap::new(),
        };
        settings.retain(|k, _| k != "bind" && k != "own");
        Ok(PadView {
            bot: b.name.clone(),
            device,
            controls: controls.collect(),
            settings,
            problems: pad.problems(keys),
        })
    }

    /// Is this point in water or another liquid?
    fn liquid_at(&self, p: [f64; 3]) -> bool {
        use voxel_sim::VoxelWorld;
        self.core.session.sim_world().is_ok_and(|mut w| {
            let v = DVec3::from_array(p) / w.voxel_size();
            w.liquid(v.floor().as_ivec3())
        })
    }

    pub fn bot_states(&self) -> Vec<BotState> {
        self.bots
            .iter()
            .map(|b| {
                let e = self.core.sim.entities.get(&voxel_sim::EntityId(b.client.entity));
                let ch = e.and_then(|e| e.character).unwrap_or_default();
                BotState {
                    name: b.name.clone(),
                    entity: b.client.entity,
                    pos: e.map(|e| e.pos).unwrap_or(ch.pos),
                    vel: ch.vel,
                    on_ground: ch.on_ground,
                    in_water: self.core.sim.in_water(voxel_sim::EntityId(b.client.entity)),
                    under_water: self.core.sim.under_water(voxel_sim::EntityId(b.client.entity)),
                    predicted: b.client.predicted.pos,
                    corrections: b.client.stats.corrections,
                    hud: b.client.hud.clone(),
                    dialogue: b.client.dialogue.clone(),
                    items: b.client.items.clone(),
                    quests: b.client.quests.clone(),
                    screen: b.client.ui.screen.clone(),
                    screen_values: b.client.ui.values.clone(),
                    buttons: self.buttons(&b.client),
                    inputs: self.inputs(&b.client),
                    pad_focus: b.pad_focus(),
                    arrived: b.arrived,
                    watching: b.client.cutscene.as_ref().map(|c| Watching {
                        name: c.name.clone(),
                        t: self.core.sim.tick.saturating_sub(c.start) as f64 / voxel_sim::TICK_HZ as f64,
                        seconds: c.seconds,
                    }),
                    flares: self.flares_now(b.client.entity),
                    marks: b.client.marks.iter().map(|m| m.describe()).collect(),
                    loops: b.client.loops.iter().filter(|l| !l.name.is_empty()).map(|l| l.describe()).collect(),
                    volume: Some(b.client.first_person.volume.clone()).filter(|v| !v.is_default()),
                }
            })
            .collect()
    }

    pub fn state(&self) -> PlayState {
        let bot_of: BTreeMap<u32, String> = self.bots.iter().map(|b| (b.client.entity, b.name.clone())).collect();
        PlayState {
            world: self.world.clone(),
            tick: self.tick(),
            game_time_s: self.tick() as f64 / TICK_HZ as f64,
            tick_hz: TICK_HZ,
            bots: self.bot_states(),
            entities: self
                .core
                .sim
                .entities
                .values()
                .map(|e| EntityLine {
                    id: e.id.0,
                    kind: e.kind.clone(),
                    name: e.name.clone(),
                    pos: e.pos,
                    yaw: e.yaw,
                    size: if e.character.is_some() {
                        Some(self.core.sim.body_size_of(e.id))
                    } else {
                        e.size
                    },
                    scale: e.scale,
                    body: BodyLine::of(&self.core.sim, e),
                    physics: crate::contraption::notes(&self.core.sim, e),
                    hidden: e.hidden(),
                    untouchable: e.hidden() && e.untouchable,
                    attached: e.attached.iter().map(|a| (a.part.clone(), a.model.clone())).collect(),
                    colours: e.colours.clone(),
                    model: e.model.clone(),
                    bot: bot_of.get(&e.id.0).cloned(),
                    rig: e.rig.clone(),
                    clip: e.anim.as_ref().map(|a| a.clip.clone()),
                    walking: e.walk.as_ref().map(|w| WalkLine {
                        goal: w.goal.to_array(),
                        following: w.follow.map(|(id, _)| id.0),
                        arrived: w.arrived,
                        points_left: w.path.len().saturating_sub(w.next),
                    }),
                    props: e.props.clone(),
                })
                .collect(),
            server_tick_ms: self.core.tick_ms,
            errors_logged: self.errors,
            paused: self.core.paused,
            time_of_day: match &self.core.light.cue {
                Some(c) => c.hour_at(self.core.sim.tick as f64 * voxel_sim::DT),
                None => self.core.session.lighting().ok().and_then(|l| l.time),
            },
            busy: self.core.busy.list.iter().map(|b| b.describe()).collect(),
            slow_motion: self.core.sim.slows.list.iter().map(|s| s.describe(self.core.sim.tick)).collect(),
        }
    }

    /// The server's world as it is now, for pictures: its voxels, and its
    /// entities as objects (props and debris as their models, characters
    /// posed by their clip at this tick), except `skip` (the bot whose
    /// eyes the camera is; drawn when the game puts its camera outside).
    /// `back`: that share of a tick earlier (0 now, 0.5 half way back to
    /// the last tick).
    pub fn world_ref(&mut self, skip: Option<u32>, back: f64) -> ApiResult<voxel_api::render::WorldRef> {
        let mut w = self.core.session.world_terrain_ref()?;
        // A camera behind the player shows the player's own figure too.
        let outside = self.camera_outside(skip);
        let alone = self.alone(skip, back);
        // Through its own eyes a bot sees its body only if the game says so.
        let eyes = skip.filter(|_| !outside);
        let own = eyes.and_then(|id| Some((id, self.inside(id)?)));
        let (objects, people) = self.scene(eyes.filter(|_| own.is_none()), own, back, alone.as_ref());
        (w.objects, w.people) = (std::sync::Arc::new(objects), std::sync::Arc::new(people));
        let time = (self.core.sim.tick as f64 - back) * voxel_sim::DT;
        // The time of day and lighting the game's scripts set (for this
        // player only, or for everyone).
        let own = skip.and_then(|id| self.core.clients.values().find(|c| c.entity.0 == id)?.own_light.as_ref());
        if let Some(c) = own.or(self.core.light.cue.as_ref()) {
            w.light = c.params_at(time)?;
        }
        // Its lights (`game.light`).
        let sim = &self.core.sim;
        let pos = |id: u32| sim.entities.get(&voxel_sim::EntityId(id)).map(|e| (e.pos(), e.yaw));
        w.lamps = std::sync::Arc::new(
            self.core
                .marks
                .list
                .iter()
                .filter(|m| m.only.is_none_or(|o| skip.is_none_or(|me| me == o)))
                .filter_map(|m| m.lamp(time, pos))
                .map(|l| voxel_api::render::Lamp {
                    at: l.at,
                    radius: l.radius,
                    colour: l.colour,
                })
                .collect(),
        );
        Ok(w)
    }

    /// The bot `me` is seen from outside (a camera behind the player).
    pub fn camera_outside(&mut self, me: Option<u32>) -> bool {
        me.is_some_and(|id| self.bots.iter_mut().any(|b| b.client.entity == id && b.client.own_figure_shown()))
    }

    /// Before a tick: where everything that is drawn stands.
    fn note_places(&mut self) {
        self.before.clear();
        for e in self.core.sim.entities.values() {
            if e.rig.is_some() || e.model.is_some() || e.character.is_some() {
                self.before.insert(e.id.0, (e.pos(), e.yaw, e.rot));
            }
        }
    }

    /// Where an entity was the share `back` of a tick before this one.
    fn stood(&self, e: &voxel_sim::Entity, back: f64) -> Stood {
        let now = (e.pos(), e.yaw, e.rot);
        let Some(&(pos, yaw, rot)) = self.before.get(&e.id.0).filter(|_| back > 0.0) else {
            return now;
        };
        // Teleports have nothing between.
        if pos.distance(now.0) > 6.0 {
            return now;
        }
        let turn = (yaw - now.1 + 180.0).rem_euclid(360.0) - 180.0;
        let rot = match (now.2, rot) {
            (Some(a), Some(b)) => Some(glam::DQuat::from_array(a).slerp(glam::DQuat::from_array(b), back).to_array()),
            (a, _) => a,
        };
        (now.0.lerp(pos, back), now.1 + turn * back, rot)
    }

    /// After a tick: how far each rigged entity a script moves went.
    fn track_moved(&mut self) {
        let mut now = std::collections::HashMap::new();
        for e in self.core.sim.entities.values() {
            if e.rig.is_none() || e.character.is_some() || e.walk.as_ref().is_some_and(|w| !w.arrived) {
                continue;
            }
            let pos = e.pos();
            let (speed, rise) = match self.moved.get(&e.id.0) {
                Some((p, ..)) => {
                    let v = (pos - *p) / voxel_sim::DT;
                    let flat = DVec3::new(v.x, 0.0, v.z).length();
                    // Teleports are not running.
                    if flat > 40.0 || v.y.abs() > 60.0 { (0.0, 0.0) } else { (flat, v.y) }
                }
                None => (0.0, 0.0),
            };
            now.insert(e.id.0, (pos, speed, rise));
        }
        self.moved = now;
    }

    /// How an entity moves, for picking its clip.
    fn motion_of(&self, e: &voxel_sim::Entity) -> voxel_anim::Motion {
        use voxel_api::session::figures::STILL;
        match (&e.character, &e.walk) {
            (Some(c), _) => voxel_anim::Motion {
                speed: DVec3::new(c.vel[0], 0.0, c.vel[2]).length(),
                on_ground: c.on_ground,
                rise: c.vel[1],
                water: voxel_anim::Water::of(self.core.sim.swims(e.id), self.core.sim.under_water(e.id)),
            },
            (None, Some(w)) if !w.arrived => voxel_anim::Motion {
                speed: if w.run { 6.0 } else { 2.0 },
                ..STILL
            },
            // Moved by a script: the way it went last tick.
            _ => match self.moved.get(&e.id.0) {
                Some(&(_, speed, rise)) => voxel_anim::Motion {
                    speed,
                    on_ground: rise.abs() < 1.0,
                    rise,
                    ..STILL
                },
                None => STILL,
            },
        }
    }

    /// The game's entities to draw at this tick (see [`Self::world_ref`]).
    fn scene(
        &self,
        skip: Option<u32>,
        own: Option<(u32, voxel_api::session::figures::Own<'_>)>,
        back: f64,
        alone: Option<&Alone>,
    ) -> (Vec<voxel_api::render::SceneObject>, Vec<voxel_api::people::ScenePerson>) {
        use voxel_api::session::figures::{Figure, playing};
        let dt = voxel_sim::DT;
        // A backdrop in the world's place leaves few in the picture.
        let figure = |e: &voxel_sim::Entity| e.rig.is_some() || e.character.is_some();
        let figs: Vec<Figure<'_>> = self
            .core
            .sim
            .entities
            .values()
            .filter(|e| alone.is_none_or(|a| a.keeps(e.id.0, figure(e))))
            .filter(|e| Some(e.id.0) != skip && !e.hidden() && (e.rig.is_some() || e.model.is_some() || e.character.is_some()))
            .map(|e| {
                let motion = self.motion_of(e);
                let (pos, yaw, rot) = self.stood(e, back);
                Figure {
                    id: e.id.0,
                    acting: e.acting.as_deref(),
                    drawn: e.drawn.as_deref(),
                    colours: Some(&e.colours),
                    scale: e.scale.unwrap_or(1.0),
                    pos,
                    yaw,
                    rot,
                    model: e.model.as_deref(),
                    // Characters without a rig are drawn as the game
                    // window draws them: the built-in player figure.
                    rig: e.rig.as_deref().or(e.character.map(|_| voxel_sim::entity::PLAYER_RIG)),
                    clip: e.anim.as_ref().map(playing),
                    motion,
                    attached: &e.attached,
                    collapse: e.collapse.as_ref(),
                    own: own.filter(|o| o.0 == e.id.0).map(|o| o.1),
                }
            })
            .collect();
        let t = (self.core.sim.tick as f64 - back) * dt;
        let (mut out, people) = self.core.session.scene(&figs, t);
        if alone.is_none() {
            out.extend(self.effect_objects(skip, t));
        }
        (out, people)
    }

    /// Particles of the effects bots were told to show (each once, however
    /// many bots saw it), as the game window draws them, nearest to the
    /// bot `skip` (the camera) first.
    fn effect_objects(&self, skip: Option<u32>, t: f64) -> Vec<voxel_api::render::SceneObject> {
        use voxel_api::session::effects::EffectShot;
        let dt = voxel_sim::DT;
        let mut shots: Vec<EffectShot> = Vec::new();
        // Effects last seconds; older lines are long finished.
        let oldest = self.core.sim.tick.saturating_sub(voxel_sim::TICK_HZ as u64 * 60);
        for x in self.effects.iter().filter(|x| x.tick >= oldest) {
            let shot = EffectShot {
                name: x.name.clone(),
                pos: DVec3::from_array(x.pos),
                dir: x.dir.map(DVec3::from_array),
                material: x.material.clone(),
                start: x.tick as f64 * dt,
            };
            if !shots.contains(&shot) {
                shots.push(shot);
            }
        }
        if shots.is_empty() {
            return Vec::new();
        }
        let eye = skip
            .and_then(|id| self.core.sim.entities.get(&voxel_sim::EntityId(id)))
            .map_or(DVec3::ZERO, |e| e.pos());
        self.core.session.effect_objects(&shots, t, eye)
    }

    /// Marks a player sees now (all of them when `me` is None), placed,
    /// and what the bot holds: for drawing over a picture.
    pub fn overlay(&self, me: Option<u32>) -> (Vec<crate::render_tools::OverlayMark>, Option<String>) {
        use voxel_net::marks::MarkKind;
        let sim = &self.core.sim;
        let time = sim.tick as f64 * voxel_sim::DT;
        let pos = |id: u32| sim.entities.get(&voxel_sim::EntityId(id)).map(|e| (e.pos(), e.yaw));
        let list = match me {
            Some(id) => self.core.marks.for_player(voxel_sim::EntityId(id)),
            None => self.core.marks.list.clone(),
        };
        let marks = list
            .iter()
            .filter(|m| m.kind != MarkKind::Light)
            .filter_map(|m| {
                let age = m.age(time);
                let mut at = m.at.resolve(pos)?;
                let to = match &m.to {
                    Some(t) => Some(t.resolve(pos)?),
                    None => None,
                };
                if m.kind == MarkKind::Text {
                    at.y += m.rise * age * m.seconds;
                }
                let radius = m.to_radius.map_or(m.radius, |r| m.radius + (r - m.radius) * age);
                let c = voxel_net::marks::parse_color(&m.color).unwrap_or([255; 4]);
                Some(crate::render_tools::OverlayMark {
                    kind: m.kind,
                    at: at.to_array(),
                    to: to.map(|t| t.to_array()),
                    text: m.text.clone(),
                    rgb: [c[0], c[1], c[2]],
                    radius,
                    width: m.size,
                })
            })
            .collect();
        let holding = me.and_then(|id| {
            let slot = self.core.clients.values().find(|c| c.entity == voxel_sim::EntityId(id))?;
            let h = slot.first_person.hand.as_ref()?;
            Some(match (&h.model, &h.arm) {
                (Some(m), _) => m.clone(),
                (None, Some(a)) => format!("arm {a}"),
                (None, None) => "bare arm".into(),
            })
        });
        (marks, holding)
    }

    /// The bot's own arm, or what it holds (`game.hold`), in front of a
    /// camera at `eye` looking `yaw`, `pitch` (degrees), as the game
    /// window draws it in first person: swinging while it swings. Nothing
    /// in third person.
    pub fn hand_scene(
        &self,
        bot: &str,
        eye: DVec3,
        yaw: f64,
        pitch: f64,
    ) -> (Vec<voxel_api::render::SceneObject>, Vec<voxel_api::people::ScenePerson>) {
        let Ok(i) = self.bot_index(bot, "bot") else {
            return Default::default();
        };
        let b = &self.bots[i];
        let view = &b.client.first_person;
        // Its own body carries what it carries.
        if view.camera.third_person || view.camera.own_body().is_some() {
            return Default::default();
        }
        let Some(h) = &view.hand else { return Default::default() };
        let t = self.core.sim.tick as f64 * voxel_sim::DT;
        self.core.session.hand_scene(&h.held(), b.arm.motion(h, t), eye, yaw, pitch, t)
    }

    /// The own body bot `id` sees in first person (`game.set_camera{body}`):
    /// how, and the camera's height and pitch.
    fn inside(&self, id: u32) -> Option<voxel_api::session::figures::Own<'_>> {
        let c = &self.bots.iter().find(|b| b.client.entity == id)?.client;
        Some(voxel_api::session::figures::Own {
            body: c.first_person.camera.own_body()?,
            eye: c.eye().y - c.feet().y,
            pitch: c.look().1,
        })
    }

    /// A bot's eye: position and facing.
    pub fn eye(&self, bot: &str) -> ApiResult<(DVec3, f64, f64)> {
        let b = &self.bots[self.bot_index(bot, "bot")?];
        let (yaw, pitch) = b.client.look();
        Ok((b.client.eye(), yaw, pitch))
    }

    /// A bot's view: where its camera is (its eyes, unless the game moved
    /// the camera with game.set_camera) and which way it looks.
    pub fn view(&mut self, bot: &str) -> ApiResult<(DVec3, f64, f64)> {
        let i = self.bot_index(bot, "bot")?;
        let c = &mut self.bots[i].client;
        let pos = c.camera_pos();
        let (yaw, pitch) = c.camera_look().unwrap_or(c.look());
        Ok((pos, yaw, pitch))
    }

    /// The field of view the game gives a bot's camera, degrees, if any.
    pub fn fov(&self, bot: &str) -> Option<f64> {
        let i = self.bot_index(bot, "bot").ok()?;
        self.bots[i].client.first_person.camera.fov
    }

    /// "the game is busy: ..." while its scripts say they are doing a long
    /// job (`game.busy`, `game.job`).
    fn busy_note(&self) -> Option<String> {
        let list = &self.core.busy.list;
        (!list.is_empty()).then(|| {
            format!(
                "the game is busy: {} (a script's long job may be why)",
                list.iter().map(|b| b.describe()).collect::<Vec<_>>().join("; ")
            )
        })
    }

    /// Check expectations against everything so far.
    pub fn check(&self, expects: &[Expect]) -> ApiResult<Vec<ExpectResult>> {
        let mut out = Vec::new();
        for (i, x) in expects.iter().enumerate() {
            let (passed, mut detail) = self.check_one(x, &format!("expect[{i}]"))?;
            // A game still busy with a long job (game.busy, game.job) is
            // often why something did not happen yet.
            if !passed && let Some(b) = self.busy_note() {
                detail.push_str("; ");
                detail.push_str(&b);
            }
            out.push(ExpectResult {
                passed,
                expect: x.clone(),
                detail,
            });
        }
        Ok(out)
    }

    fn matches(&self, e: &SimEvent, event: &str, trigger: Option<&str>, bot: Option<u32>) -> bool {
        // The entity a projectile hit may be gone by now: its name was
        // noted when it happened.
        let hit_name;
        let (kind, tname, ent) = match e {
            SimEvent::Action { entity, which, .. } => ("action", Some(which.name()), *entity),
            SimEvent::Control { entity, name, .. } => ("control", Some(name.as_str()), *entity),
            SimEvent::Device { entity, device } => ("device", Some(device.as_str()), *entity),
            SimEvent::JoinFailed { entity, trouble, .. } => ("join_failed", Some(trouble.as_str()), *entity),
            SimEvent::Pointer { entity, pointer } => ("pointer", Some(pointer.phase.name()), *entity),
            SimEvent::ProjectileHit { owner, target, .. } => {
                hit_name = target.map(|t| self.entity_name(t.0)).unwrap_or_default();
                ("projectile_hit", Some(hit_name.as_str()), owner.unwrap_or(voxel_sim::EntityId(0)))
            }
            SimEvent::PlayerJoined { entity, .. } => ("player_joined", None, *entity),
            SimEvent::PlayerLeft { entity, .. } => ("player_left", None, *entity),
            SimEvent::TriggerEnter { trigger_name, entity, .. } => ("trigger_enter", Some(trigger_name.as_str()), *entity),
            SimEvent::TriggerLeave { trigger_name, entity, .. } => ("trigger_leave", Some(trigger_name.as_str()), *entity),
            SimEvent::BrokeOff { entity, .. } => ("broke_off", None, *entity),
            SimEvent::Broken { entity, name, .. } => ("broken", Some(name.as_str()), *entity),
            SimEvent::JointBroke { a, name, .. } => ("joint_broke", Some(name.as_str()), *a),
            SimEvent::Collapse { entity, name, .. } => ("collapse", Some(name.as_str()), *entity),
            SimEvent::FellOut { entity } => ("fell_out", None, *entity),
            SimEvent::Impact { entity, .. } => ("impact", None, *entity),
            SimEvent::GotUp { entity } => ("got_up", None, *entity),
            SimEvent::RunInto { entity, .. } => ("run_into", None, *entity),
            SimEvent::Arrived { entity } => ("arrived", None, *entity),
            SimEvent::Stuck { entity } => ("stuck", None, *entity),
            SimEvent::NoWay { entity } => ("no_way", None, *entity),
            SimEvent::EnterWater { entity } => ("enter_water", None, *entity),
            SimEvent::LeaveWater { entity } => ("leave_water", None, *entity),
            SimEvent::UiClick { element, entity, .. } => ("ui_click", Some(element.as_str()), *entity),
            SimEvent::UiInput { element, entity, .. } => ("ui_input", Some(element.as_str()), *entity),
            SimEvent::Chat { entity, .. } => ("chat", None, *entity),
            SimEvent::Track { entity, name, .. } => ("track", Some(name.as_str()), entity.unwrap_or(voxel_sim::EntityId(0))),
            SimEvent::DialogueChoice { dialogue, entity, .. } => ("dialogue_choice", Some(dialogue.as_str()), *entity),
            SimEvent::DialogueEnd { dialogue, entity } => ("dialogue_end", Some(dialogue.as_str()), *entity),
        };
        kind == event && trigger.is_none_or(|t| tname == Some(t)) && bot.is_none_or(|b| ent.0 == b)
    }

    /// An entity by name, or a bot's character.
    fn find_entity(&self, name: Option<&str>, bot: Option<&str>, f: &str) -> ApiResult<&voxel_sim::Entity> {
        let found = match (name, bot) {
            (Some(n), None) => self.core.sim.entities.values().find(|e| e.name == n),
            (None, Some(b)) => {
                let id = self.bots[self.bot_index(b, &format!("{f}.bot"))?].client.entity;
                self.core.sim.entities.get(&voxel_sim::EntityId(id))
            }
            _ => return Err(ApiError::invalid(f.to_string(), "give entity (a name) or bot, not both")),
        };
        found.ok_or_else(|| ApiError::invalid(format!("{f}.entity"), format!("no entity named '{}'", name.unwrap_or_default())))
    }

    fn check_one(&self, x: &Expect, f: &str) -> ApiResult<(bool, String)> {
        const EVENTS: [&str; 26] = [
            "action",
            "chat",
            "track",
            "projectile_hit",
            "trigger_enter",
            "trigger_leave",
            "player_joined",
            "player_left",
            "broke_off",
            "broken",
            "joint_broke",
            "collapse",
            "fell_out",
            "impact",
            "run_into",
            "got_up",
            "arrived",
            "stuck",
            "enter_water",
            "leave_water",
            "ui_click",
            "ui_input",
            "control",
            "device",
            "dialogue_choice",
            "dialogue_end",
        ];
        let states = self.bot_states();
        let bot = |name: &str| -> ApiResult<BotState> {
            self.bot_index(name, &format!("{f}.bot"))?;
            Ok(states.iter().find(|b| b.name == name).cloned().expect("bot exists"))
        };
        // A bot, or else a named entity (a script's character): (id, feet).
        let who_pos = |name: &str| -> ApiResult<(u32, DVec3)> {
            if let Some(b) = states.iter().find(|b| b.name == name) {
                return Ok((b.entity, DVec3::from_array(b.pos)));
            }
            match self.core.sim.entities.values().find(|e| e.name == name) {
                Some(e) => Ok((e.id.0, DVec3::from_array(e.pos))),
                None => bot(name).map(|b| (b.entity, DVec3::from_array(b.pos))),
            }
        };
        Ok(match x {
            Expect::Event { event, .. } | Expect::NoEvent { event, .. } if !EVENTS.contains(&event.as_str()) => {
                return Err(ApiError::invalid(format!("{f}.event"), format!("unknown event '{event}'")).with_hint(EVENTS.join(", ")));
            }
            Expect::Event {
                event,
                trigger,
                bot: who,
                by_tick,
            } => {
                let ent = match who {
                    Some(n) => Some(who_pos(n)?.0),
                    None => None,
                };
                let ev = self.events.lock().unwrap();
                let hit = ev.iter().find(|(_, e)| self.matches(e, event, trigger.as_deref(), ent));
                match (hit, by_tick) {
                    (Some((t, _)), Some(by)) if t > by => (false, format!("happened at tick {t}, after tick {by}")),
                    (Some((t, _)), _) => (true, format!("at tick {t}")),
                    (None, _) => (false, format!("no {event} so far (tick {})", self.tick())),
                }
            }
            Expect::NoEvent { event, trigger, bot: who } => {
                let ent = match who {
                    Some(n) => Some(who_pos(n)?.0),
                    None => None,
                };
                let ev = self.events.lock().unwrap();
                match ev.iter().find(|(_, e)| self.matches(e, event, trigger.as_deref(), ent)) {
                    Some((t, _)) => (false, format!("{event} happened at tick {t}")),
                    None => (true, "did not happen".into()),
                }
            }
            Expect::Near { bot: n, at, within } => {
                let d = who_pos(n)?.1.distance(DVec3::from_array(*at));
                (d <= *within, format!("{n} is {d:.2} m away"))
            }
            Expect::Far { bot: n, at, beyond } => {
                let d = who_pos(n)?.1.distance(DVec3::from_array(*at));
                (d > *beyond, format!("{n} is {d:.2} m away"))
            }
            Expect::OnGround { bot: n } => {
                let b = bot(n)?;
                (b.on_ground, format!("on_ground = {}", b.on_ground))
            }
            Expect::Above { bot: n, y } => {
                let b = bot(n)?;
                (b.pos[1] > *y, format!("feet at y = {:.2}", b.pos[1]))
            }
            Expect::Hud { bot: n, contains } => {
                let b = bot(n)?;
                let h = b.screen_text();
                (h.to_lowercase().contains(&contains.to_lowercase()), format!("HUD is \"{h}\""))
            }
            Expect::Message { contains, bot: who } => {
                if let Some(n) = who {
                    bot(n)?;
                }
                let want = contains.to_lowercase();
                let hit = self
                    .messages
                    .iter()
                    .find(|m| m.text.to_lowercase().contains(&want) && who.as_ref().is_none_or(|w| &m.to == w));
                match hit {
                    Some(m) => (true, format!("\"{}\" from {} at tick {}", m.text, m.from, m.tick)),
                    None => (false, format!("no such message among {}", self.messages.len())),
                }
            }
            Expect::NoErrors => {
                let errs: Vec<_> = self.log.iter().filter(|l| l.starts_with("ERROR")).collect();
                (
                    self.errors == 0,
                    errs.first().map(|e| e.to_string()).unwrap_or_else(|| "no errors".into()),
                )
            }
            Expect::InSync { max_corrections } => {
                let worst = states.iter().max_by_key(|b| b.corrections);
                match worst {
                    Some(b) => (
                        b.corrections <= *max_corrections,
                        format!("most corrections: {} ({})", b.corrections, b.name),
                    ),
                    None => (true, "no bots".into()),
                }
            }
            Expect::Heard { sound, bot: who, by_tick } => {
                if let Some(n) = who {
                    bot(n)?;
                }
                let hit = self
                    .sounds
                    .iter()
                    .find(|x| &x.name == sound && who.as_ref().is_none_or(|w| &x.heard_by == w));
                match (hit, by_tick) {
                    (Some(x), Some(t)) if x.tick > *t => (false, format!("heard at tick {}, after tick {t}", x.tick)),
                    (Some(x), _) => (true, format!("{} heard it at tick {}", x.heard_by, x.tick)),
                    (None, _) => {
                        let mut names: Vec<&str> = self.sounds.iter().map(|x| x.name.as_str()).collect();
                        names.sort();
                        names.dedup();
                        (
                            false,
                            format!(
                                "not heard; sounds heard: {}",
                                if names.is_empty() { "none".into() } else { names.join(", ") }
                            ),
                        )
                    }
                }
            }
            Expect::Cutscene {
                cutscene,
                bot: who,
                by_tick,
            } => {
                if let Some(n) = who {
                    bot(n)?;
                }
                let hit = self
                    .cutscenes
                    .iter()
                    .find(|x| &x.name == cutscene && who.as_ref().is_none_or(|w| &x.seen_by == w));
                match (hit, by_tick) {
                    (Some(x), Some(t)) if x.tick > *t => (false, format!("shown at tick {}, after tick {t}", x.tick)),
                    (Some(x), _) => (true, format!("{} saw it at tick {}", x.seen_by, x.tick)),
                    (None, _) => {
                        let mut names: Vec<&str> = self.cutscenes.iter().map(|x| x.name.as_str()).collect();
                        names.dedup();
                        (
                            false,
                            format!(
                                "not shown; cutscenes shown: {}",
                                if names.is_empty() { "none".into() } else { names.join(", ") }
                            ),
                        )
                    }
                }
            }
            Expect::Effect { effect, bot: who, by_tick } => {
                if let Some(n) = who {
                    bot(n)?;
                }
                let hit = self
                    .effects
                    .iter()
                    .find(|x| &x.name == effect && who.as_ref().is_none_or(|w| &x.seen_by == w))
                    .map(|x| (x.tick, x.seen_by.clone()));
                let drawn = |x: &&flares::FlareLine| {
                    x.change == flares::FlareChange::Started
                        && &x.name == effect
                        && !x.seen_by.is_empty()
                        && who.as_ref().is_none_or(|w| x.seen_by.contains(w))
                };
                let drawn = self.flares.lines.iter().find(drawn).map(|x| (x.tick, x.seen_by.join(", ")));
                let hit = [hit, drawn].into_iter().flatten().min_by_key(|x| x.0);
                match (hit, by_tick) {
                    (Some((tick, _)), Some(t)) if tick > *t => (false, format!("shown at tick {tick}, after tick {t}")),
                    (Some((tick, by)), _) => (true, format!("{by} saw it at tick {tick}")),
                    (None, _) => {
                        let mut names: Vec<&str> = self.effects.iter().map(|x| x.name.as_str()).collect();
                        names.extend(self.flares.lines.iter().map(|x| x.name.as_str()));
                        names.sort();
                        names.dedup();
                        (
                            false,
                            format!(
                                "not shown; effects shown: {}",
                                if names.is_empty() { "none".into() } else { names.join(", ") }
                            ),
                        )
                    }
                }
            }
            Expect::Prop {
                entity,
                bot: who,
                prop,
                equals,
            } => {
                let e = self.find_entity(entity.as_deref(), who.as_deref(), f)?;
                let got = e.props.get(prop).cloned().unwrap_or(serde_json::Value::Null);
                (&got == equals, format!("{prop} = {got}"))
            }
            Expect::Playing { entity, bot: who, clip } => {
                let e = self.find_entity(entity.as_deref(), who.as_deref(), f)?;
                let got = e.anim.as_ref().map(|a| a.clip.clone());
                (
                    got.as_deref() == Some(clip.as_str()),
                    format!("clip {}", got.unwrap_or_else(|| "(automatic)".into())),
                )
            }
            Expect::EntityCount { kind, count } => {
                let n = self.core.sim.entities.values().filter(|e| &e.kind == kind).count();
                (n == *count, format!("{n} entities of kind '{kind}'"))
            }
            Expect::Gone { entity } => {
                let id = entity.strip_prefix('#').and_then(|n| n.parse::<u32>().ok());
                let found = self
                    .core
                    .sim
                    .entities
                    .values()
                    .find(|e| e.name == *entity || id.is_some_and(|i| e.id.0 == i));
                match found {
                    Some(e) => (false, format!("{entity} is still there (id {}, kind {})", e.id.0, e.kind)),
                    None => (true, format!("no entity {entity}")),
                }
            }
        })
    }
}

/// The direction of a facing (degrees), length 1.
fn look_dir(yaw: f64, pitch: f64) -> DVec3 {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    DVec3::new(y.cos() * p.cos(), p.sin(), y.sin() * p.cos())
}

/// A bot at the wheel: `toward` drives there and stops, `move` drives that
/// way of the world.
fn pedals(c: &ClientCore, p: Option<&BotInput>, arrived: &mut bool, yaw: f64, speed: f64) -> Controls {
    use voxel_sim::vehicle::Controls as Pedals;
    let mut out = Controls {
        yaw_deg: yaw,
        ..Default::default()
    };
    let Some(p) = p else { return out };
    let mut to = Pedals::default();
    if let Some(m) = p.r#move {
        to = Pedals::toward(DVec3::new(m[0], 0.0, m[1]), yaw, speed);
    }
    if let Some(t) = p.toward {
        match Pedals::to_place(DVec3::from_array(t) - c.feet(), yaw, speed, ARRIVE_DRIVING_M) {
            Some(d) if !*arrived => to = d,
            _ => *arrived = true,
        }
    }
    out.yaw_deg = p.yaw.unwrap_or(yaw);
    out.pitch_deg = p.pitch.unwrap_or(0.0);
    out.dir_xz = to.as_walk(out.yaw_deg);
    (out.jump, out.run, out.dive) = (p.jump, p.run, p.dive);
    (out.primary, out.secondary) = (p.hold_primary, p.hold_secondary);
    out
}

/// The controls for one bot this tick. `swims`: it is in water and so is
/// the point it goes `toward`, which it then reaches in depth too.
fn controls(c: &ClientCore, p: Option<&BotInput>, arrived: &mut bool, swims: bool) -> Controls {
    if let Some((yaw, speed)) = c.driving() {
        return pedals(c, p, arrived, yaw, speed);
    }
    let Some(p) = p else {
        let (yaw, pitch) = c.look();
        return Controls {
            yaw_deg: yaw,
            pitch_deg: pitch,
            ..Default::default()
        };
    };
    let mut dir = DVec2::ZERO;
    let (mut up, mut down, mut slope) = (false, false, 0.0);
    if let Some(m) = p.r#move {
        dir = DVec2::from_array(m);
        if dir.length() > 1.0 {
            dir = dir.normalize();
        }
    }
    if let Some(t) = p.toward {
        let here = c.feet();
        let d = DVec2::new(t[0] - here.x, t[2] - here.z);
        // How far the point is above or below the body.
        let depth = if swims && c.params.dive_speed > 0.0 {
            t[1] - t[1].clamp(here.y, here.y + c.params.height)
        } else {
            0.0
        };
        let there = d.length() <= ARRIVE_M;
        if *arrived || there && depth.abs() <= ARRIVE_M {
            *arrived = true;
        } else if there {
            (up, down) = (depth > 0.0, depth < 0.0);
        } else {
            dir = d.normalize();
            if depth != 0.0 {
                slope = depth.atan2(d.length()).to_degrees();
            }
        }
    }
    let walk_yaw = if dir.length() > 1e-6 {
        dir.y.atan2(dir.x).to_degrees()
    } else {
        c.look().0
    };
    Controls {
        dir_xz: dir.to_array(),
        yaw_deg: p.yaw.unwrap_or(walk_yaw),
        pitch_deg: p.pitch.unwrap_or(slope),
        jump: p.jump || up,
        run: p.run,
        dive: p.dive || down,
        primary: p.hold_primary,
        secondary: p.hold_secondary,
    }
}

// --------------------------------------------------------------- play tests

/// A saved play test: bots, a script and expectations. Saved in the
/// project's tests/play/<name>.json.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayTest {
    #[serde(default)]
    pub description: String,
    /// World to play.
    pub world: String,
    /// Bot names, joined in this order (spawn points in turn).
    pub bots: Vec<String>,
    pub steps: Vec<StepSpec>,
    /// Checked after the last step.
    pub expect: Vec<Expect>,
    /// The real time scripts see when it starts (`game.now`): UTC seconds
    /// or text like "2026-12-27T23:59:00Z". Default: the computer's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<serde_json::Value>,
}

/// Steps a saved play test may hold (a game_check run that fought through
/// waves of enemies takes a few hundred).
pub const MAX_SCRIPT_STEPS: usize = 2000;

impl PlayTest {
    pub fn validate(&self) -> ApiResult<()> {
        if self.steps.len() > MAX_SCRIPT_STEPS {
            return Err(ApiError::invalid("steps", format!("at most {MAX_SCRIPT_STEPS} steps")));
        }
        if self.expect.is_empty() {
            return Err(ApiError::invalid("expect", "a test needs at least one expectation"));
        }
        if self.bots.is_empty() || self.bots.len() > MAX_BOTS {
            return Err(ApiError::invalid("bots", format!("1 to {MAX_BOTS} bots")));
        }
        for b in &self.bots {
            bot_name(b)?;
        }
        let total: u64 = self.steps.iter().map(|s| s.ticks).sum();
        if total * self.bots.len() as u64 > MAX_BOT_TICKS * 4 {
            return Err(ApiError::new(ErrorCode::LimitExceeded, "the script is too long for one test").with_field("steps"));
        }
        Ok(())
    }
}

pub fn play_test_path(root: &Path, name: &str) -> ApiResult<PathBuf> {
    voxel_project::validate_name("test", name).map_err(|e| ApiError::from(e).with_field("name"))?;
    Ok(root.join("tests").join("play").join(format!("{name}.json")))
}

pub fn play_test_names(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root.join("tests").join("play"))
        .map(|r| {
            r.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension()? != "json" {
                        return None;
                    }
                    Some(p.file_stem()?.to_string_lossy().into_owned())
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

// ------------------------------------------------------------ time travel

/// One entity as play_find compares it from tick to tick.
#[derive(Clone, PartialEq)]
struct Seen {
    kind: String,
    name: String,
    script: Option<String>,
    props: String,
    pos: [f64; 3],
}

/// Something that changed about an entity in one tick.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EntityChange {
    pub id: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// "appeared", "gone", "props" or "script".
    pub change: String,
    /// The entity's script (who usually made the change, or reacted to it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    pub detail: String,
}

/// The entities of a running game, for [`changes`].
pub(crate) struct Snapshot(BTreeMap<u32, Seen>);

/// What changed between two snapshots (moves are left out: things move
/// all the time).
pub(crate) fn changes(before: &Snapshot, after: &Snapshot) -> Vec<EntityChange> {
    let mut out = Vec::new();
    for (id, b) in &before.0 {
        match after.0.get(id) {
            None => out.push(EntityChange {
                id: *id,
                kind: b.kind.clone(),
                name: b.name.clone(),
                change: "gone".into(),
                script: b.script.clone(),
                detail: format!("removed at [{:.1}, {:.1}, {:.1}]", b.pos[0], b.pos[1], b.pos[2]),
            }),
            Some(a) if a.props != b.props => out.push(EntityChange {
                id: *id,
                kind: a.kind.clone(),
                name: a.name.clone(),
                change: "props".into(),
                script: a.script.clone(),
                detail: format!("props {} -> {}", b.props, a.props),
            }),
            Some(a) if a.script != b.script => out.push(EntityChange {
                id: *id,
                kind: a.kind.clone(),
                name: a.name.clone(),
                change: "script".into(),
                script: a.script.clone(),
                detail: format!("script {:?} -> {:?}", b.script, a.script),
            }),
            _ => {}
        }
    }
    for (id, a) in &after.0 {
        if !before.0.contains_key(id) {
            out.push(EntityChange {
                id: *id,
                kind: a.kind.clone(),
                name: a.name.clone(),
                change: "appeared".into(),
                script: a.script.clone(),
                detail: format!("at [{:.1}, {:.1}, {:.1}]", a.pos[0], a.pos[1], a.pos[2]),
            });
        }
    }
    out
}

const FOUND: &str = "\u{0}play-find: found";

impl PlaySession {
    /// Every step run so far, as it really ran.
    pub(crate) fn history(&self) -> &[StepSpec] {
        &self.history
    }

    pub(crate) fn start_info(&self) -> &StartInfo {
        &self.start
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Log lines ever collected; the newest `n` of them.
    pub(crate) fn log_total(&self) -> u64 {
        self.log_total
    }

    pub(crate) fn log_newest(&self, n: usize) -> Vec<String> {
        self.log[self.log.len().saturating_sub(n)..].to_vec()
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot(
            self.core
                .sim
                .entities
                .values()
                .filter(|e| e.character.is_none() && e.kind != "debris")
                .map(|e| {
                    (
                        e.id.0,
                        Seen {
                            kind: e.kind.clone(),
                            name: e.name.clone(),
                            script: e.script.clone(),
                            props: serde_json::to_string(&e.props).unwrap_or_default(),
                            pos: e.pos,
                        },
                    )
                })
                .collect(),
        )
    }

    /// Play a game again from `start` in `dir`: the same world and bots,
    /// then `history`'s steps, up to absolute tick `to_tick` (all of them
    /// when None). `stop` is asked after every tick; when it says yes the
    /// replay stops there and the second value is true. The game logic is
    /// deterministic, so the replay matches the original tick for tick as
    /// long as the scripts on disk did not change in between.
    pub(crate) fn replay(
        start: &StartInfo,
        dir: &Path,
        history: &[StepSpec],
        to_tick: Option<u64>,
        cancel: &Cancel,
        stop: &mut dyn FnMut(&PlaySession) -> bool,
    ) -> ApiResult<(PlaySession, bool)> {
        let mut s = PlaySession::open(
            dir,
            &start.world,
            start.files.clone(),
            &start.bots,
            start.project_root.as_deref(),
            start.away,
            true,
        )?;
        if let Some(t) = start.now {
            s.set_clock(t);
        }
        if stop(&s) {
            return Ok((s, true));
        }
        for h in history {
            if h.ticks == 0 {
                continue;
            }
            let mut spec = h.clone();
            if let Some(t) = to_tick {
                let left = t.saturating_sub(s.tick());
                if left == 0 {
                    break;
                }
                spec.ticks = spec.ticks.min(left);
            }
            let r = s.step_observed(&spec, cancel, &mut |p, _| {
                if stop(p) {
                    Err(ApiError::new(ErrorCode::Cancelled, FOUND))
                } else {
                    Ok(())
                }
            });
            match r {
                Ok(_) => {}
                Err(e) if e.message == FOUND => return Ok((s, true)),
                Err(e) => return Err(e),
            }
        }
        Ok((s, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxel_net::proto::{FirstPerson, Hand};

    #[test]
    fn a_bots_arm_swings_as_the_window_would() {
        let mut a = ArmState::default();
        let mut v = FirstPerson {
            hand: Some(Hand {
                model: Some("sword".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        a.follow(&v, 10, false, false);
        assert_eq!((a.since, a.swing.since), (10, None));
        // A primary press swings once.
        a.follow(&v, 20, true, false);
        assert_eq!(a.swing.since, Some(20.0 * voxel_sim::DT));
        for t in 21..40 {
            a.follow(&v, t, false, false);
        }
        assert_eq!(a.swing.since, None);
        // So does a script's game.swing.
        v.swings = 1;
        a.follow(&v, 50, false, false);
        assert_eq!(a.swing.since, Some(50.0 * voxel_sim::DT));
        // Held down it keeps going.
        for t in 51..80 {
            a.follow(&v, t, false, true);
        }
        assert!(a.swing.since.is_some());
    }
}
