//! Entities: anything in a game that is not voxels: players, spawn points,
//! trigger zones, props, coins, doors.

use std::collections::BTreeMap;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collide::Aabb;
use crate::controller::CharacterState;
use crate::sim::PlayerId;

/// Entity kinds the engine itself understands. Any other kind is fine too:
/// scripts give it meaning ("coin", "door", "enemy").
pub mod kinds {
    /// Where players appear when they join.
    pub const SPAWN: &str = "spawn";
    /// A box that reports characters entering and leaving it.
    pub const TRIGGER: &str = "trigger";
    /// A prefab drawn as a separate object (not stamped into the voxels).
    pub const PROP: &str = "prop";
    /// A solid box (its `size`) characters can stand on. Scripts move it
    /// and what stands on it rides along.
    pub const PLATFORM: &str = "platform";
    /// A player's character (made by the game, never placed in a level).
    pub const PLAYER: &str = "player";
    /// Something shot: an arrow, a bullet, a rocket (made by scripts with
    /// `game.shoot`, never placed in a level).
    pub const PROJECTILE: &str = "projectile";
}

/// The rig players get (built into the engine; a project's
/// assets/rigs/player.toml replaces it).
pub const PLAYER_RIG: &str = "player";

/// Level entity ids are below this; entities made while the game runs
/// (players, script spawns) get ids from here up.
pub const RUNTIME_IDS: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct EntityId(pub u32);

/// An entity placed in a level with the editor or an agent. Saved in the
/// world's `entities.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LevelEntity {
    pub id: u32,
    /// "spawn", "trigger", "prop", or any name your scripts use.
    pub kind: String,
    /// Optional name scripts can find it by ("exit_door").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Metres: the bottom centre for props and spawns, the centre of the
    /// bottom face for triggers.
    pub pos: [f64; 3],
    /// Facing, degrees about the vertical axis (0 = +x, 90 = +z).
    #[serde(default)]
    pub yaw: f64,
    /// Prefab drawn for it (props and custom kinds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Box size in metres (triggers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 3]>,
    /// Script that runs for it (scripts/<name>.luau).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Rig that animates it (assets/rigs/<name>.toml, or the built-in
    /// "player"). It is drawn from the rig's parts instead of `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// Anything else, for scripts: {"points": 10}.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, serde_json::Value>,
}

/// A clip playing on an entity, started by a script.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Anim {
    pub clip: String,
    /// Game tick it started on (the same moment on every machine).
    pub start: u64,
    /// Only on this part of its rig and all that hangs from it, over the
    /// clips it plays by itself; "*" is the parts the clip has keys for.
    /// None: the whole body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    /// Seconds it takes to come in and to go (none: the usual).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade: Option<f64>,
    /// Game tick it ends on by itself (none while it is held).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// The second of the clip it ends at by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// Seconds of clip per second of game (none: 1; 0: held).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// Second of the clip shown at the tick `since`, from which `speed`
    /// counts (none: its beginning).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    /// None: `start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// While time runs slower for its entity (`game.time_scale`): the
    /// speed the script gave and the time scale `speed` was made with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slowed: Option<[f64; 2]>,
    /// The clip over part of the body that this one replaced while it still
    /// showed: it stays under this one until this one is all there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Anim>>,
}

impl Anim {
    /// The second of the clip shown at `tick` (a looping clip counts on).
    pub fn time(&self, tick: u64) -> f64 {
        let ticks = tick.saturating_sub(self.since());
        self.at.unwrap_or(0.0) + ticks as f64 * crate::DT * self.speed()
    }

    pub fn speed(&self) -> f64 {
        self.speed.unwrap_or(1.0)
    }

    /// The tick its speed counts from.
    pub fn since(&self) -> u64 {
        self.since.unwrap_or(self.start)
    }

    /// The speed a script gave it, before slow motion.
    pub fn own_speed(&self) -> f64 {
        self.slowed.map_or(self.speed(), |s| s[0])
    }

    /// Go on as time runs `scale` times as fast for its entity, from
    /// what shows at `tick`. Nothing changes when it already does.
    pub fn slow(&mut self, scale: f64, tick: u64) {
        let had = self.slowed.map_or(1.0, |s| s[1]);
        if had == scale {
            return;
        }
        let own = self.own_speed();
        self.set_speed(own * scale, tick);
        self.slowed = (scale != 1.0).then_some([own, scale]);
    }

    /// Go on at `speed` from what shows at `tick`; 0 holds it.
    pub fn set_speed(&mut self, speed: f64, tick: u64) {
        let at = self.time(tick);
        (self.at, self.since) = (Some(at), Some(tick));
        self.speed = (speed != 1.0).then_some(speed);
        self.until = self.end.filter(|_| speed > 0.0).map(|end| {
            // A hair less, so that sums of ticks do not add one.
            let ticks = ((end - at) / speed / crate::DT - 1e-6).ceil();
            tick + ticks.max(1.0) as u64
        });
    }
}

/// An entity while the game runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Entity {
    pub id: EntityId,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    /// Metres (feet for characters).
    pub pos: [f64; 3],
    /// Degrees.
    pub yaw: f64,
    #[serde(default)]
    pub pitch: f64,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub size: Option<[f64; 3]>,
    /// Drawn this many times its model's size. None: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Drawn bobbing and turning (things to pick up).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hover: bool,
    /// Present on characters (players).
    #[serde(default)]
    pub character: Option<CharacterState>,
    /// The player controlling it.
    #[serde(default)]
    pub player: Option<PlayerId>,
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub props: BTreeMap<String, serde_json::Value>,
    /// Full orientation (x, y, z, w) for things that tumble, such as
    /// debris; their `pos` is the centre of their box. None: upright,
    /// facing `yaw`, `pos` at the bottom centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot: Option<[f64; 4]>,
    /// Rig that animates it; drawn from the rig's parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// A clip a script asked for. None: characters pick idle, walk, run,
    /// jump or fall from how they move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<Anim>,
    /// Where its limbs reach, what its head looks at and how its feet
    /// stand (`game.reach`, `game.look_at`, `game.feet`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acting: Option<Box<crate::acting::Acting>>,
    /// How its figure is drawn (`game.set_model`, `game.bend`,
    /// `game.smear`, `game.drawn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<Box<crate::drawn::Drawn>>,
    /// Physics, for entities that fall and collide.
    #[serde(skip)]
    #[schemars(skip)]
    pub body: Option<Box<crate::body::Body>>,
    /// A path it is walking (server only; others see it move).
    #[serde(skip)]
    #[schemars(skip)]
    pub walk: Option<Box<crate::nav::Walk>>,
    /// How this one moves where it differs from everyone else (server
    /// only; a player is told their own settings).
    #[serde(skip)]
    #[schemars(skip)]
    pub moves: Option<crate::controller::Moves>,
    /// Changes to how it moves that add up with each other (a slow, a
    /// stun, a haste), by name (server only; a player is told the result).
    #[serde(skip)]
    #[schemars(skip)]
    pub effects: Vec<crate::controller::MoveEffect>,
    /// How fast time runs for it this tick (`game.time_scale`; none: 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slow: Option<f64>,
    /// Not drawn, for players or in pictures, until this server tick
    /// (`game.hide`); `u64::MAX`: until a script shows it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_until: Option<u64>,
    /// While hidden, attacks pass through it too (`game.hide` with
    /// `{untouchable = true}`): a boss under the ground.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untouchable: bool,
    /// Models carried on its rig's parts (a sword in the hand, a helmet),
    /// seen by everyone (`game.attach`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<Attachment>,
    /// Colours it is drawn in instead of its model's own, by the names the
    /// model gives them: "skin" = "#8d5a3b" (`game.set_model` `colors`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colours: Colours,
    /// What it sits on (server only; it moves with that).
    #[serde(skip)]
    #[schemars(skip)]
    pub seat: Option<Box<crate::riding::Seat>>,
    /// Its limbs, while it is limp (server only; others see them drawn).
    #[serde(skip)]
    #[schemars(skip)]
    pub limp: Option<Box<crate::limp::Limp>>,
    /// How it flies, for projectiles (server only; clients get the launch).
    #[serde(skip)]
    #[schemars(skip)]
    pub projectile: Option<Box<crate::projectile::Projectile>>,
    /// A building coming down (`game.collapse`): whoever draws it works out
    /// its pieces and dust from this alone, so nothing more is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse: Option<Collapse>,
}

/// How a building, or a part of a big one, comes down. Its entity stands at
/// the bottom centre of `model`, the building as it stood.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Collapse {
    /// Server tick it gives way in.
    pub start: u64,
    /// Picks the pieces and how they fly.
    pub seed: u32,
    /// Pieces it falls into seen from near; from far there are fewer.
    pub pieces: u16,
    /// Metres from the ground of the building to the bottom of this part.
    #[serde(default, skip_serializing_if = "no_metres")]
    pub up: f64,
    /// Size of the whole building, metres.
    pub whole: [f64; 3],
    /// How high the rubble lies that its pieces land on, metres.
    pub rubble: f64,
    /// Which way it topples (x, z), length up to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toward: Option<[f64; 2]>,
    /// How much dust, 0 to 3 (1: usual).
    pub dust: f64,
    /// What the dust is made of.
    pub dust_material: String,
}

fn no_metres(v: &f64) -> bool {
    *v == 0.0
}

/// A model carried on one part of an entity's rig (`game.attach`): a
/// weapon in the hand, a helmet on the head, armour on the chest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Attachment {
    /// The rig part it hangs from ("arm_r", "head"); "body" on an entity
    /// without a rig (its feet, facing its way).
    pub part: String,
    /// Prefab (or `#<hash>` model) drawn there.
    pub model: String,
    /// Metres from the part's centre, in the part's own turn: x forward,
    /// y up, z to the side. Grows with the figure's scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 3]>,
    /// Turn on top of the part's: yaw, pitch, roll in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<[f64; 3]>,
    /// Size on top of the figure's (1: the model's own size).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Colours it is drawn in instead of its model's own, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colours: Colours,
}

/// Colours by the names a model gives them, as "#rrggbb".
pub type Colours = BTreeMap<String, String>;

/// The name an entity without a rig attaches to.
pub const BODY_PART: &str = "body";

impl Attachment {
    /// Where to draw it: the centre of its model and its turn, and how many
    /// times its model's voxel size, for a part placed at `centre` turned
    /// `rot` on a figure whose feet are at `feet`, drawn `figure_scale`
    /// times its size (growing from its feet).
    pub fn place(&self, centre: DVec3, rot: glam::DQuat, feet: DVec3, figure_scale: f64) -> (DVec3, glam::DQuat, f64) {
        let offset = DVec3::from_array(self.offset.unwrap_or([0.0; 3]));
        let at = centre + rot * offset;
        let [yaw, pitch, roll] = self.turn.unwrap_or([0.0; 3]);
        let turn = glam::DQuat::from_euler(glam::EulerRot::YZX, -yaw.to_radians(), pitch.to_radians(), roll.to_radians());
        (
            feet + (at - feet) * figure_scale,
            rot * turn,
            figure_scale * self.scale.unwrap_or(1.0),
        )
    }
}

impl Entity {
    /// A plain entity of `kind` at `pos` (everything else empty).
    pub fn new(kind: &str, pos: [f64; 3]) -> Self {
        Self {
            id: EntityId(0),
            kind: kind.into(),
            name: String::new(),
            pos,
            yaw: 0.0,
            pitch: 0.0,
            model: None,
            size: None,
            scale: None,
            hover: false,
            character: None,
            player: None,
            script: None,
            props: BTreeMap::new(),
            rot: None,
            rig: None,
            anim: None,
            acting: None,
            drawn: None,
            body: None,
            walk: None,
            projectile: None,
            collapse: None,
            moves: None,
            effects: Vec::new(),
            slow: None,
            hidden_until: None,
            untouchable: false,
            attached: Vec::new(),
            colours: Default::default(),
            seat: None,
            limp: None,
        }
    }

    pub fn from_level(e: &LevelEntity) -> Self {
        Self {
            id: EntityId(e.id),
            kind: e.kind.clone(),
            name: e.name.clone(),
            pos: e.pos,
            yaw: e.yaw,
            pitch: 0.0,
            model: e.model.clone(),
            size: e.size,
            scale: None,
            hover: false,
            character: None,
            player: None,
            script: e.script.clone(),
            props: e.props.clone(),
            rot: None,
            rig: e.rig.clone(),
            anim: None,
            acting: None,
            drawn: None,
            body: None,
            walk: None,
            projectile: None,
            collapse: None,
            moves: None,
            effects: Vec::new(),
            slow: None,
            hidden_until: None,
            untouchable: false,
            attached: Vec::new(),
            colours: Default::default(),
            seat: None,
            limp: None,
        }
    }

    pub fn pos(&self) -> DVec3 {
        DVec3::from_array(self.pos)
    }

    /// Puts a script's clip on, or takes it off.
    pub fn set_anim(&mut self, mut anim: Option<Anim>, tick: u64) {
        let shows = |a: &Anim| a.over.is_some() && a.end.is_none_or(|e| a.time(tick) < e);
        if let Some(new) = anim.as_mut().filter(|a| a.over.is_some())
            && let Some(old) = self.anim.take().filter(shows)
        {
            new.before = Some(Box::new(Anim { before: None, ..old }));
        }
        self.anim = anim;
        if let Some(a) = &mut self.acting {
            a.clip_ended(tick);
        }
    }

    /// Hidden from view now (`game.hide`).
    pub fn hidden(&self) -> bool {
        self.hidden_until.is_some()
    }

    /// The trigger box (size centred on pos in x and z, rising from pos.y).
    pub fn zone(&self) -> Option<Aabb> {
        let s = DVec3::from_array(self.size?);
        let p = self.pos();
        Some(Aabb::new(
            p - DVec3::new(s.x / 2.0, 0.0, s.z / 2.0),
            p + DVec3::new(s.x / 2.0, s.y, s.z / 2.0),
        ))
    }
}
