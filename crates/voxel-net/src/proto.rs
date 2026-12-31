//! Messages between game clients and the server.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::ops::Record;
use voxel_project::journal::Entry;
use voxel_sim::{CharacterParams, CharacterState, Input};

/// Client to server.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "msg", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello {
        version: u32,
        name: String,
        /// The join key; over a connection the proof of knowing it
        /// instead (see [`crate::quic::proof`]).
        key: String,
    },
    /// This tick's controls (one per client tick, 30 per second).
    Input(Input),
    /// Dig or build; the server checks reach and applies it as an edit.
    Action(Action),
    Chat {
        text: String,
    },
    /// Measuring round-trip time: the server answers with `Pong`.
    Ping {
        t: f64,
    },
    /// The client's world copy went wrong: send a fresh snapshot.
    Resync,
    /// The same, with every file in it: one the last snapshot only named
    /// is not there.
    ResyncAll,
    /// The player clicked a button or slot of the screen they are shown.
    UiClick {
        element: String,
        /// With the right mouse button.
        #[serde(default)]
        right: bool,
        /// With Shift down.
        #[serde(default)]
        shift: bool,
    },
    /// The player finished typing into an input of their screen (Enter,
    /// or they left the field).
    UiInput {
        element: String,
        text: String,
    },
    /// The player pressed an action button: attack or use, the other
    /// mouse button, or interact. Scripts decide what it does; the server
    /// drops presses that come faster than [`crate::ACTIONS_PER_SECOND`].
    Act {
        which: voxel_sim::ActionKind,
        /// Where the player aims: a direction (the server makes it length
        /// 1). All zero: where their character looks.
        #[serde(default)]
        aim: [f32; 3],
        /// Where the aim starts, when not at the character's eyes: the
        /// camera, for a click through a free mouse pointer (games that
        /// take world clicks or move the camera away from the eyes).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<[f64; 3]>,
    },
    /// The free mouse pointer moved, was pressed, dragged or let go
    /// (only for games that ask: `game.set_pointer{events = true}`).
    Pointer(voxel_sim::Pointer),
    /// A control the game made (`game.set_keys{controls = ...}`) went
    /// down or up.
    Control {
        name: String,
        down: bool,
    },
    /// The player took up a controller, or went back to the keyboard.
    Device {
        device: crate::pad::Device,
    },
    /// The player picked an answer in the conversation they are shown.
    DialogueChoose {
        /// The node the answer belongs to (a late click on an earlier
        /// node is ignored).
        #[serde(default)]
        node: String,
        /// Which of the choices shown, counted from 0.
        index: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// Remove a ball of voxels.
    Dig { at: [f64; 3], radius: f64 },
    /// Add a ball of voxels of a material (name or id).
    Build { at: [f64; 3], radius: f64, material: String },
}

/// Server to client.
// `State` is the largest variant and by far the most frequent message, so
// it stays inline instead of costing an allocation each time.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "msg", rename_all = "snake_case")]
pub enum ServerMsg {
    Welcome {
        player: u32,
        entity: u32,
        tick: u64,
        tick_hz: u32,
        params: CharacterParams,
        server_name: String,
        /// Which way the player faces at the start: the facing of the
        /// spawn point they appear at, degrees (0 = +x, 90 = +z).
        #[serde(default)]
        yaw: f64,
    },
    Refused {
        reason: String,
    },
    /// Project files follow in the blob, in order, but for those in `held`.
    Snapshot {
        world: String,
        files: Vec<(String, u64)>,
        /// Files the client has already (see [`crate::fetch`]): their
        /// places in `files`, and their hashes.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        held: Vec<(u32, String)>,
        seq: u64,
    },
    /// A model blob the next entries need.
    Model {
        hash: String,
    },
    /// New journal entries (world edits).
    Entries {
        entries: Vec<Entry<Record>>,
    },
    /// The world's level entities file follows in the blob.
    LevelEntities,
    /// The state of the game around the player after `tick`.
    State(State),
    /// Something to show: chat, joins, script messages.
    Message {
        text: String,
        from: String,
    },
    Pong {
        t: f64,
        server_tick_ms: f64,
    },
}

/// One entity as a client sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntityView {
    pub id: u32,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub pos: [f64; 3],
    pub yaw: f64,
    #[serde(default)]
    pub pitch: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 3]>,
    /// Drawn this many times its model's size. None: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Drawn bobbing and turning (things to pick up).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hover: bool,
    /// Hidden by a script (`game.hide`): not drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Models carried on its rig's parts (`game.attach`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<voxel_sim::Attachment>,
    /// Colours it is drawn in instead of its model's own, by name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colours: voxel_sim::entity::Colours,
    /// The player controlling it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<u32>,
    /// Full orientation (x, y, z, w) of tumbling things (debris); their
    /// `pos` is the centre of their box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot: Option<[f64; 4]>,
    /// Rig that animates it (drawn from its parts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// Clip a script started on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<voxel_sim::entity::Anim>,
    /// Where its limbs reach, what it looks at, how its feet stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<Box<voxel_sim::acting::Acting>>,
    /// How its figure is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<Box<voxel_sim::drawn::Drawn>>,
    /// Projectiles: how it was launched. `pos` is then where it started
    /// and never changes; clients work out where it is now (see
    /// [`Flight::at`]), so nothing more is sent until it is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flight: Option<Flight>,
    /// A building coming down: clients draw its pieces and dust from this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse: Option<voxel_sim::Collapse>,
}

/// The launch of a projectile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Flight {
    /// Velocity at launch, metres per second.
    pub v: [f64; 3],
    /// Downward pull, m/s².
    #[serde(default, skip_serializing_if = "is_zero")]
    pub g: f64,
    /// Server tick it was launched on.
    pub t: u64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Flight {
    /// Where a projectile launched at `origin` is at server time `time`
    /// (seconds), and which way it flies (yaw, pitch in degrees).
    pub fn at(&self, origin: [f64; 3], time: f64) -> ([f64; 3], f64, f64) {
        let t = (time - self.t as f64 * voxel_sim::DT).max(0.0);
        let pos = voxel_sim::projectile::Projectile::at(origin, self.v, self.g, t);
        let vy = self.v[1] - self.g * t;
        let flat = (self.v[0] * self.v[0] + self.v[2] * self.v[2]).sqrt();
        (pos, self.v[2].atan2(self.v[0]).to_degrees(), vy.atan2(flat).to_degrees())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct State {
    pub tick: u64,
    /// The newest input of this client the server has applied.
    pub ack: u32,
    /// This client's character after that input.
    pub you: Option<CharacterState>,
    /// Entities near the player this client has not seen yet (or whose
    /// kind, name, model, size, rig or clip changed): everything about them.
    pub entities: Vec<EntityView>,
    /// Known entities that moved: [id, x, y, z, yaw, pitch]. Known
    /// entities in neither list are where they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<[f64; 6]>,
    /// Known tumbling entities that turned: [id, x, y, z, w].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<[f64; 5]>,
    /// Entities that left this player's area or the game.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<u32>,
    /// Platforms whose motion changed (started, stopped, turned, new to
    /// this client): [id, x, y, z, step x, step y, step z], the exact
    /// position after this tick and the move per tick. Until the next
    /// one a platform is at `pos + step * ticks since`; clients predict
    /// their player riding it from that (see [`crate::platforms`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<[f64; 7]>,
    /// Sounds to play since the last state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SoundCue>,
    /// Particle effects to start since the last state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectCue>,
    /// Flare effects that started since the last state (`game.flare`); to
    /// who just joined, all that still run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flares: Vec<voxel_api::flare_run::Cue>,
    /// Flare effects that were stopped since the last state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flare_stops: Vec<voxel_api::flare_run::Stop>,
    /// The sets of effects entities' movements start (`game.flare_set`),
    /// all of them, sent when they change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flare_sets: Option<Vec<voxel_api::flare_run::SetOn>>,
    /// HUD text set by scripts for this player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud: Option<String>,
    /// The cutscene this player is watching (sent while it plays).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutscene: Option<CutsceneCue>,
    /// The game screen and its values, sent when they change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiState>,
    /// The conversation this player is in, sent when it changes. An empty
    /// `name` means it closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<DialogueView>,
    /// The items this player holds (name: count), sent when they change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<std::collections::BTreeMap<String, u32>>,
    /// The quests this player has started (their quest log), sent when
    /// they change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quests: Option<Vec<QuestView>>,
    /// The light a script set (time of day, lighting), sent when it
    /// changes. Until one comes the world's own lighting shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<LightCue>,
    /// May this player dig and build with their clicks
    /// (`game.set_digging`), sent when it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digging: Option<bool>,
    /// What this player sees of themselves and points at (`game.hold`,
    /// `game.block_cursor`), sent when it changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_person: Option<FirstPerson>,
    /// How characters move, sent when a script changes it
    /// (`game.set_movement`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<CharacterParams>,
    /// Labels, rising text, beams and rings scripts put over the world,
    /// all of them, sent when they change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<crate::marks::Mark>>,
    /// Long jobs the game is doing (`game.busy`, `game.job`), all of
    /// them, sent when they change; empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<Vec<BusyLine>>,
    /// Looping sounds this player hears (`game.loop`), all of them, sent
    /// when they change; empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loops: Option<Vec<crate::loops::LoopView>>,
    /// Slow motion (`game.time_scale`), all of it, sent when it changes;
    /// empty: time runs as usual everywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Vec<voxel_sim::Slow>>,
    /// Pictures scripts paint for this player (`game.canvas`): what
    /// changed on them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub canvases: Vec<crate::canvas::CanvasNews>,
}

impl State {
    /// A state that says nothing but its tick.
    pub fn at(tick: u64) -> Self {
        Self {
            tick,
            ack: 0,
            you: None,
            entities: Vec::new(),
            moves: Vec::new(),
            turns: Vec::new(),
            gone: Vec::new(),
            platforms: Vec::new(),
            sounds: Vec::new(),
            effects: Vec::new(),
            flares: Vec::new(),
            flare_stops: Vec::new(),
            flare_sets: None,
            hud: None,
            cutscene: None,
            ui: None,
            dialogue: None,
            items: None,
            quests: None,
            light: None,
            digging: None,
            first_person: None,
            params: None,
            marks: None,
            busy: None,
            loops: None,
            time: None,
            canvases: Vec::new(),
        }
    }
}

/// A long job the game's scripts are doing, shown to players so the game
/// does not look frozen (`game.busy`, `game.job`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BusyLine {
    /// What it is doing: "Building the town".
    pub text: String,
    /// How far, 0 to 1; None: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<f32>,
}

impl BusyLine {
    /// "Building the town 40%".
    pub fn describe(&self) -> String {
        match self.done {
            Some(d) => format!("{} {:.0}%", self.text, d * 100.0),
            None => format!("{} ...", self.text),
        }
    }
}

/// The first-person view scripts give a player: the arm and the thing it
/// holds, and the block outline at the crosshair.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FirstPerson {
    /// None: no hand is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<Hand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<BlockCursor>,
    /// How far the block at the crosshair is broken, 0 to 1 (cracks).
    #[serde(default)]
    pub progress: f32,
    /// Counts the swings scripts asked for (`game.swing`); the arm also
    /// swings by itself when the player clicks.
    #[serde(default)]
    pub swings: u32,
    /// How the last swing a script asked for goes; None: as the thing in
    /// the hand swings by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swung: Option<voxel_api::hands::Swing>,
    /// The game shows its own inventory: the I key is an action
    /// (`"inventory"`) instead of opening the engine's screen.
    #[serde(default)]
    pub own_inventory: bool,
    /// Which keys do what (`game.set_keys`): only what the game changed.
    #[serde(default, skip_serializing_if = "crate::keys::Keys::is_default")]
    pub keys: crate::keys::Keys,
    /// What a controller does (`game.set_pad`): only what the game changed.
    #[serde(default, skip_serializing_if = "crate::pad::PadMap::is_default")]
    pub pad: crate::pad::PadMap,
    /// Counts the times a script closed the game for this player
    /// (`game.quit`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub quits: u32,
    /// Where a script sent this player: into another game or back to
    /// their own (`game.join`, `game.leave`).
    #[serde(default, skip_serializing_if = "crate::host::Travel::is_default")]
    pub travel: crate::host::Travel,
    /// The built-in screen for hosting and joining (`game.play_together`).
    #[serde(default, skip_serializing_if = "crate::host::Together::is_default")]
    pub together: crate::host::Together,
    /// Where the player's camera is (`game.set_camera`): only what the
    /// game changed.
    #[serde(default, skip_serializing_if = "CameraView::is_default")]
    pub camera: CameraView,
    /// The last shake of the view (`game.shake`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shake: Option<Shake>,
    /// What the mouse pointer does (`game.set_pointer`): only what the
    /// game changed.
    #[serde(default, skip_serializing_if = "PointerSettings::is_default")]
    pub pointer: PointerSettings,
    /// The game paused the world (`game.pause`): the player stands still
    /// until it goes on; menus and clicks still work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// How loud this player hears the game (`game.set_volume`): only what
    /// the game changed.
    #[serde(default, skip_serializing_if = "Volumes::is_default")]
    pub volume: Volumes,
}

/// How loud one player hears the game (`game.set_volume`), applied on
/// their own machine to everything they hear, the engine's own sounds
/// too. Each level is 0 (silent) to 1 (as made), up to 4.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Volumes {
    /// Everything.
    #[serde(default = "one_f32", skip_serializing_if = "is_one_f32")]
    pub master: f32,
    /// Each group's level: "effects" (every sound that names no group,
    /// and the engine's digs, breaks and falls), "music", "steps" (the
    /// engine's own footsteps, jumps and landings, also under
    /// "effects"), and any group a game's sounds name. A group not
    /// listed plays at 1.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, f32>,
}

impl Default for Volumes {
    fn default() -> Self {
        Self {
            master: 1.0,
            groups: BTreeMap::new(),
        }
    }
}

impl Volumes {
    /// Groups a sound plays in when it names none.
    pub const EFFECTS: &'static str = "effects";
    /// The engine's own footsteps, jumps and landings (also in "effects").
    pub const STEPS: &'static str = "steps";
    /// The loudest a level can be.
    pub const MAX: f32 = 4.0;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// One group's level (1 if the game never set it), not counting master.
    pub fn group(&self, name: &str) -> f32 {
        self.groups.get(name).copied().unwrap_or(1.0)
    }

    /// How loud a sound in `group` (None: "effects") plays, master included.
    pub fn of(&self, group: Option<&str>) -> f32 {
        self.master * self.group(group.unwrap_or(Self::EFFECTS))
    }

    /// The engine's own footsteps, jumps and landings: "steps" and
    /// "effects", master included.
    pub fn steps(&self) -> f32 {
        self.of(None) * self.group(Self::STEPS)
    }
}

fn one_f32() -> f32 {
    1.0
}

fn is_one_f32(v: &f32) -> bool {
    *v == 1.0
}

impl FirstPerson {
    /// What the swings of the hand go by.
    pub fn swing_rules(&self) -> voxel_api::hands::SwingRules<'_> {
        voxel_api::hands::SwingRules {
            asked: self.swings,
            how: self.swung.as_ref(),
            usual: self.hand.as_ref().and_then(|h| h.swing.as_ref()),
            still: self.hand.as_ref().is_some_and(|h| h.still),
        }
    }

    /// Did the game make a control with this name, for keys or for a
    /// controller?
    pub fn made_control(&self, name: &str) -> bool {
        self.keys.own.contains_key(name) || self.pad.own.contains_key(name)
    }
}

/// A shake of the player's view (`game.shake`), drawn by the window at its
/// own frame rate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Shake {
    /// Game tick it began on.
    pub tick: u64,
    /// 1: a hard hit; the view moves up to 10 cm and tilts up to 1.5
    /// degrees. 0 ends all shakes.
    pub strength: f64,
    /// Seconds until it has died down.
    pub seconds: f64,
    /// Shakes a second.
    pub rate: f64,
}

impl Shake {
    /// Shakes a second when the game does not say.
    pub const RATE: f64 = 14.0;

    /// How far the view is off `t` seconds after it began: metres to the
    /// right and up, and degrees of tilt.
    pub fn offset(&self, t: f64) -> [f64; 3] {
        if !(0.0..self.seconds).contains(&t) {
            return [0.0; 3];
        }
        let left = 1.0 - t / self.seconds;
        let k = self.strength * left * left;
        // Two waves that do not repeat together; a hit is felt at once,
        // so the tilt starts at its height.
        let w = |f: f64, p: f64| {
            let a = std::f64::consts::TAU * self.rate * f * t + p;
            0.7 * a.sin() + 0.3 * (a * 1.73 + p).sin()
        };
        [0.1 * k * w(1.0, 0.9), 0.1 * k * w(0.83, 2.1), 1.5 * k * w(0.71, 1.3)]
    }
}

/// How a game uses the player's mouse pointer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PointerSettings {
    /// The pointer stays free (shown, not captured): the mouse points
    /// instead of turning the view (strategy and building games).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
    /// The game hears the free pointer: moves, presses, drags and
    /// releases, with Shift, Ctrl, Alt and the controls held.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub events: bool,
    /// Clicks on the world reach the game as actions (aimed through the
    /// pointer) even while a screen with buttons is open; clicks on the
    /// screen's panels and buttons stay on the screen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub world_clicks: bool,
}

impl PointerSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// How a player's camera looks at the world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct CameraView {
    /// Behind the character (it sees its own figure) instead of its eyes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub third_person: bool,
    /// Third person: metres behind the eyes (pulled in before walls); None: 4.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<f64>,
    /// Third person: metres above the eyes; None: 0.4.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Third person: metres to the right (over the shoulder); None: 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<f64>,
    /// Third person: when walls pull the camera nearer to the eyes than
    /// this, metres, the character's own figure is not drawn, so the
    /// view is never from inside its head; 0: always drawn; None: four
    /// tenths of the eye height (about 0.65).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_within: Option<f64>,
    /// Field of view across the screen, degrees; None: the player's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fov: Option<f64>,
    /// Tilt round the view direction, degrees (positive leans right).
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub tilt: f64,
    /// The camera looks this far up (positive) or down (negative),
    /// degrees, whatever the mouse does; None: where the player looks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
    /// The camera faces this way, degrees (0 = +x, 90 = +z), whatever the
    /// mouse does; None: where the player looks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f64>,
    /// The camera stays at this place, metres, instead of going with the
    /// character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// The camera looks at this point, metres (instead of pitch and yaw).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_at: Option<[f64; 3]>,
    /// Seconds the window takes to move the camera from where it was to
    /// these settings (place, look, field of view, tilt); None: one tick,
    /// so changes never jump.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease: Option<f64>,
    /// Third person: what a wall between the eyes and the camera does.
    /// False (the default): it pulls the camera in front of it, as a
    /// shooter's camera wants. True: the camera stays where it is (a view
    /// from above, where roofs and tree crowns must not pull it down onto
    /// the player's head).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub through_walls: bool,
    /// First person: the player's own body is drawn, as others see it but
    /// for the head; None: only what `game.hold` puts in the hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<voxel_anim::own::OwnBody>,
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

impl CameraView {
    /// The view is through the character's eyes.
    pub fn eyes(&self) -> bool {
        !self.third_person && self.at.is_none()
    }

    /// How the player's own body is drawn in this view, if it is.
    pub fn own_body(&self) -> Option<&voxel_anim::own::OwnBody> {
        self.body.as_ref().filter(|_| self.eyes())
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The camera's direction when the game fixes it, degrees (yaw,
    /// pitch), from the player's own `look` for what it leaves free.
    /// None: the player's own look. `camera` is where the camera is.
    pub fn fixed_look(&self, look: (f64, f64), camera: glam::DVec3) -> Option<(f64, f64)> {
        if let Some(t) = self.look_at {
            let d = glam::DVec3::from_array(t) - camera;
            let flat = (d.x * d.x + d.z * d.z).sqrt();
            if d.length() > 1e-6 {
                return Some((d.z.atan2(d.x).to_degrees(), d.y.atan2(flat).to_degrees()));
            }
        }
        if self.yaw.is_none() && self.pitch.is_none() {
            return None;
        }
        Some((self.yaw.unwrap_or(look.0), self.pitch.unwrap_or(look.1)))
    }

    /// Where the camera wants to be for eyes at `eye` looking along `fwd`
    /// (length 1), before walls pull it in.
    pub fn wanted(&self, eye: glam::DVec3, fwd: glam::DVec3) -> glam::DVec3 {
        if !self.third_person {
            return eye;
        }
        let right = fwd.cross(glam::DVec3::Y).try_normalize().unwrap_or(glam::DVec3::X);
        eye + glam::DVec3::Y * self.height.unwrap_or(0.4) + right * self.side.unwrap_or(0.0) - fwd * self.distance.unwrap_or(4.0)
    }
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// The player's own arm and what it holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hand {
    /// Prefab held; None: the bare arm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Prefab of the arm, its long side along z; None: a plain one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<String>,
    /// Drawn this many times its usual size (1: as the engine places it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Moved from its usual place, metres: right, up, forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
    /// Turned from its usual pose, degrees: yaw, pitch, roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<[f64; 3]>,
    /// How it swings when the player clicks; None: the usual chop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swing: Option<voxel_api::hands::Swing>,
    /// It does not swing by itself, only when a script asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// A rig drawn in front of the eyes (arms, a gun) that holds the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// The clip the rig plays at rest; None: "idle".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// The part of the rig that holds the model; None: "hand_r".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
}

impl Hand {
    /// As the placing rules take it.
    pub fn held(&self) -> voxel_api::hands::Held<'_> {
        voxel_api::hands::Held {
            model: self.model.as_deref(),
            arm: self.arm.as_deref(),
            scale: self.scale,
            offset: self.offset,
            turn: self.turn,
            rig: self.rig.as_deref(),
            clip: self.clip.as_deref(),
            part: self.part.as_deref(),
        }
    }
}

/// An outline round the block at the crosshair.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BlockCursor {
    /// Edge of a block, metres; blocks sit on whole multiples of it.
    pub size: f64,
    /// How far from the eyes it shows, metres.
    pub reach: f64,
}

/// The light scripts set: the world's lighting with their changes, and a
/// clock that moves the time of day on by itself (a day-night cycle).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LightCue {
    /// The lighting at server tick `tick`.
    pub lighting: voxel_api::lighting::Lighting,
    pub tick: u64,
    /// Real seconds a whole day of 24 hours takes; 0: the time of day
    /// stands still.
    #[serde(default)]
    pub day_secs: f64,
    /// Seconds the change takes from `from` (0: at once, on its tick).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade: f64,
    /// The lighting it fades from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Box<voxel_api::lighting::Lighting>>,
    /// The named look it is (`game.set_look`), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
}

impl LightCue {
    /// The hour of the day at server time `time` (seconds), when the
    /// lighting has a time of day.
    pub fn hour_at(&self, time: f64) -> Option<f64> {
        let h = self.lighting.time?;
        if self.day_secs <= 0.0 {
            return Some(h);
        }
        let since = (time - self.tick as f64 * voxel_sim::DT).max(0.0);
        Some((h + since / self.day_secs * 24.0).rem_euclid(24.0))
    }

    /// The lighting at server time `time` (seconds).
    pub fn at(&self, time: f64) -> voxel_api::lighting::Lighting {
        let mut l = self.lighting.clone();
        l.time = self.hour_at(time);
        l
    }

    /// What the renderer draws at server time `time`: the lighting, part
    /// of the way from `from` while it fades.
    pub fn params_at(&self, time: f64) -> voxel_api::ApiResult<voxel_api::lighting::LightParams> {
        let to = self.at(time).params()?;
        let since = time - self.tick as f64 * voxel_sim::DT;
        match &self.from {
            Some(from) if self.fade > 0.0 && since < self.fade => {
                let mut f = (**from).clone();
                f.time = self.hour_at(time);
                Ok(f.params()?.mix(&to, (since.max(0.0) / self.fade) as f32))
            }
            _ => Ok(to),
        }
    }
}

/// One quest in a player's quest log.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QuestView {
    /// assets/quests/<name>.toml
    pub name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Finished (its rewards were given).
    #[serde(default)]
    pub done: bool,
    /// The step the player is at, counted from 1.
    pub step: u32,
    /// How many steps the quest has.
    pub steps: u32,
    /// What the current step asks ("Find 3 herbs"); empty when done.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// How far the current step is...
    pub have: u32,
    /// ...out of this (1 for steps that do not count).
    pub need: u32,
}

/// What a player in a conversation sees: who speaks, what they say, and
/// the answers on offer. Text arrives filled in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DialogueView {
    /// assets/dialogue/<name>.toml; empty: the conversation closed.
    pub name: String,
    /// The node being shown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub speaker: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The answers the player may pick, in order (keys 1 to 9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// The game screen a player is shown (crate voxel-ui) and the values it
/// fills in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UiState {
    /// assets/ui/<name>.toml; None: no screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
}

/// A sound for clients to play.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundCue {
    /// A built-in sound ("step", "dig", "break", "coin"...) or a project
    /// sound (assets/sounds/<name>.wav).
    pub name: String,
    /// Where it happens; None: heard everywhere at full volume (interface
    /// sounds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    pub volume: f32,
    /// Material it comes from (sets how built-in sounds sound).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// The entity that caused it (its own client already played it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<u32>,
    /// Which volume group it plays in (`game.set_volume`); None: "effects".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// A cutscene a player is watching (crate voxel-cutscene).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CutsceneCue {
    /// assets/cutscenes/<name>.toml
    pub name: String,
    /// Server tick it started on.
    pub start: u64,
    /// How long it lasts.
    pub seconds: f64,
}

/// A particle effect for clients to show (crate voxel-fx).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectCue {
    /// A built-in effect ("dust", "debris", "sparks", "smoke", "splash")
    /// or a project effect (assets/effects/<name>.toml).
    pub name: String,
    pub pos: [f64; 3],
    /// Which way it points (the effect's up); None: straight up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
    /// What "surface" means in the effect (dust of this material).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
}

impl EntityView {
    /// The parts that rarely change, to know when to send them again.
    pub fn signature(&self) -> String {
        format!(
            "{}|{}|{:?}|{:?}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.kind,
            self.name,
            self.model,
            self.size,
            self.scale,
            self.hover,
            self.hidden,
            self.player,
            self.rig,
            self.anim,
            self.acting,
            self.drawn,
            self.flight,
            self.collapse,
            self.attached,
            self.colours
        )
    }

    pub fn moved(&self) -> [f64; 6] {
        [self.id as f64, self.pos[0], self.pos[1], self.pos[2], self.yaw, self.pitch]
    }

    /// Millimetres and tenths of a degree are plenty to draw others, and
    /// keep the messages short. (A player's own state is sent exact.)
    pub fn rounded(mut self) -> Self {
        for c in &mut self.pos {
            *c = (*c * 1000.0).round() / 1000.0;
        }
        self.yaw = (self.yaw * 10.0).round() / 10.0;
        self.pitch = (self.pitch * 10.0).round() / 10.0;
        if let Some(r) = &mut self.rot {
            for c in r.iter_mut() {
                *c = (*c * 10000.0).round() / 10000.0;
            }
        }
        if let Some(d) = &mut self.drawn {
            d.round();
        }
        if let Some(f) = &mut self.flight {
            for c in f.v.iter_mut() {
                *c = (*c * 100.0).round() / 100.0;
            }
            f.g = (f.g * 100.0).round() / 100.0;
        }
        self
    }

    pub fn turned(&self) -> Option<[f64; 5]> {
        let r = self.rot?;
        Some([self.id as f64, r[0], r[1], r[2], r[3]])
    }

    pub fn of(e: &voxel_sim::Entity) -> Self {
        // A projectile is sent as its launch, which never changes.
        let flight = e.projectile.as_ref().map(|p| Flight {
            v: p.v0,
            g: p.drawn_gravity(),
            t: p.born,
        });
        Self {
            id: e.id.0,
            kind: e.kind.clone(),
            name: e.name.clone(),
            pos: e.projectile.as_ref().map_or(e.pos, |p| p.origin),
            yaw: e.yaw,
            pitch: e.pitch,
            model: e.model.clone(),
            size: e.size,
            scale: e.scale,
            hover: e.hover,
            hidden: e.hidden(),
            attached: e.attached.clone(),
            colours: e.colours.clone(),
            player: e.player.map(|p| p.0),
            rot: e.rot,
            rig: e.rig.clone(),
            anim: e.anim.clone(),
            acting: e.acting.clone(),
            drawn: e.drawn.clone(),
            flight,
            collapse: e.collapse.clone(),
        }
    }
}
