//! Game templates: whole small games stamped into a project.
//!
//! A template makes (or opens) a world and adds everything a working game
//! needs: spawn points, entities that use the game kit's behaviours
//! (`kit/pickup`, `kit/race`...), a game script named after the template, a
//! game screen, an intro cutscene and a few small prefabs. Everything is
//! placed on the ground as it really is, so templates also work on hills.
//! What a template makes is ordinary project content: change it afterwards
//! with the usual tools.

use glam::IVec3;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use voxel_gen::VoxelModel;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::ops::{EditOp, ShapeSpec};
use crate::session::{Cancel, Session};

/// Author the templates' voxel edits are recorded under.
pub const AUTHOR: &str = "template";

/// One setting of a template.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TemplateOption {
    pub name: String,
    pub description: String,
    /// Used when the option is left out.
    pub default: Value,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TemplateInfo {
    /// The name to pass to template_apply.
    pub name: String,
    pub title: String,
    /// What the game is and how it is played.
    pub description: String,
    /// What it adds to the project and the world.
    pub creates: String,
    /// Kit behaviours it uses (kit_list documents them).
    pub behaviours: Vec<String>,
    pub options: Vec<TemplateOption>,
}

/// What template_apply did.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct TemplateApplied {
    pub template: String,
    pub world: String,
    /// False when the world was there already and the game was added to it.
    pub created_world: bool,
    /// Where players start: [x, y, z] metres.
    pub start: [f64; 3],
    /// Entities placed.
    pub entities: usize,
    /// The entity whose props are the game's settings (entity_update changes them).
    pub settings_entity: String,
    /// How `game_check` knows this game is won, saved for the world as
    /// tests/checks/<world>.json: game_check without a `win`,
    /// game_check_all and `cubiq check` use it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<Value>,
    /// Scripts written (script_read shows them; they are yours to change).
    pub scripts: Vec<String>,
    pub screens: Vec<String>,
    pub cutscenes: Vec<String>,
    /// Dialogues written (dialogue_get shows them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogues: Vec<String>,
    /// Quests written (quest_get shows them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<String>,
    /// Prefabs added (ones the project already had are kept as they were).
    pub prefabs: Vec<String>,
    /// Voxel edits made (platforms, floors); one undo step.
    pub voxel_edits: usize,
    /// What to do next.
    pub next_steps: Vec<String>,
}

const SCRIPTS: &[(&str, &str)] = &[
    ("coin_hunt", include_str!("templates/coin_hunt.luau")),
    ("race", include_str!("templates/race.luau")),
    ("arena_survival", include_str!("templates/arena_survival.luau")),
    ("parkour", include_str!("templates/parkour.luau")),
    ("village", include_str!("templates/village.luau")),
];

#[path = "templates/village.rs"]
mod village;

fn opt(name: &str, description: &str, default: Value) -> TemplateOption {
    TemplateOption {
        name: name.into(),
        description: description.into(),
        default,
    }
}

fn common() -> Vec<TemplateOption> {
    vec![
        opt(
            "center",
            "[x, z] metres: where the game is built (players start here).",
            json!([0, 0]),
        ),
        opt(
            "generator",
            "Generator for a new world (generator_list shows them): \"flat\", \"terrain\"... Ignored when the world exists.",
            json!("flat"),
        ),
        opt("seed", "Seed for a new world and for the random layout.", json!(1)),
        opt(
            "intro",
            "Play a short camera flight over the level to each player who joins.",
            json!(true),
        ),
        opt(
            "overwrite",
            "Replace the project's script of the template's name if it has one that was changed.",
            json!(false),
        ),
    ]
}

/// The templates, in the order to show them.
pub fn list() -> Vec<TemplateInfo> {
    let t = |name: &str, title: &str, description: &str, creates: &str, behaviours: &[&str], own: Vec<TemplateOption>| TemplateInfo {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        creates: creates.into(),
        behaviours: behaviours.iter().map(|b| format!("kit/{b}")).collect(),
        options: own.into_iter().chain(common()).collect(),
    };
    vec![
        t(
            "coin_hunt",
            "Coin hunt",
            "Coins are scattered over the level. Whoever collects the most before the time runs out wins; then a new round starts. For one player or many.",
            "Spawn points, coins (kind \"coin\", script kit/pickup), the rules entity \"coin_hunt\", script coin_hunt, screen coin_hunt_hud, cutscene coin_hunt_intro, prefab kit_coin.",
            &["pickup", "score", "round"],
            vec![
                opt("coins", "How many coins (1 to 300).", json!(20)),
                opt("size", "Metres across the area the coins are spread over (10 to 400).", json!(60)),
                opt("time", "Seconds a round lasts (10 to 3600).", json!(120)),
            ],
        ),
        t(
            "race",
            "Race",
            "Players run from the start line through gates to the finish against the clock. Each player's time and best time show on screen; the fastest run is shown to everyone.",
            "Spawn points, a start line, gates and a finish (triggers with script kit/race) marked by posts, the rules entity \"race\", script race, screen race_hud, cutscene race_intro, prefabs kit_post_blue and kit_post_gold.",
            &["race", "checkpoint"],
            vec![
                opt("length", "Metres from start to finish (20 to 1000).", json!(80)),
                opt(
                    "gates",
                    "Gates between start and finish, set left and right in turn (0 to 30).",
                    json!(4),
                ),
            ],
        ),
        t(
            "arena_survival",
            "Arena survival",
            "Enemies come out of nests in waves, each wave bigger and tougher. They chase players and hurt them on touch; players shoot them with a blaster (or fight with a sword) using the attack button, can still beat them by jumping on their heads, and collect hearts for health. Survive every wave.",
            "Spawn points, enemy nests (kind \"spawner\", script kit/spawner), hearts (script kit/pickup), the rules entities \"arena_survival\", \"arena_health\" and the players' weapon (kit/weapon; named \"blaster\" or \"sword\"), script arena_survival, screen arena_survival_hud, cutscene arena_survival_intro, prefabs kit_spawner, kit_heart and kit_bolt.",
            &["spawner", "enemy", "weapon", "health", "pickup", "score"],
            vec![
                opt("size", "Metres across the arena (16 to 200).", json!(36)),
                opt("spawners", "Enemy nests round the edge (1 to 12).", json!(4)),
                opt("waves", "Waves to survive (1 to 50).", json!(5)),
                opt("hearts", "Hearts that give health back (0 to 20).", json!(3)),
                opt(
                    "weapon",
                    "What every player fights with: \"blaster\" (shoots bolts), \"sword\" (hits what is right in front) or \"none\" (only jumping on heads).",
                    json!("blaster"),
                ),
            ],
        ),
        t(
            "parkour",
            "Parkour",
            "A course of platforms in the air leads up to a golden platform. Players jump from one to the next against the clock; some platforms move. Falling puts a player back at the last flag they reached.",
            "Platforms built from blocks, moving platforms (kind \"platform\", script kit/platform), flags with checkpoints (kit/checkpoint), start and finish (kit/race), the rules entities \"parkour\", \"parkour_fall\" (kit/killzone) and \"parkour_health\", script parkour, screen parkour_hud, cutscene parkour_intro, prefabs kit_platform and kit_flag.",
            &["platform", "checkpoint", "killzone", "race", "health"],
            vec![
                opt(
                    "platforms",
                    "Platforms after the start, the last one the goal (4 to 80).",
                    json!(12),
                ),
                opt(
                    "moving",
                    "How many of the gaps are crossed on a moving platform (0 to 20).",
                    json!(2),
                ),
                opt("checkpoint_every", "A flag on every so many platforms (1 to 20).", json!(4)),
            ],
        ),
        t(
            "village",
            "RPG village",
            "A small role-playing game: a village with a well and three villagers to talk to (E). The elder asks for herbs from the meadow (a fetch quest), the smith hands out a sword and asks you to drive off the wolves east of the village, and a traveller gives hints. Quests pay coins and points; I shows items and quests; progress is saved per player.",
            "A sandy path, three small houses and a well (voxels), spawn points, villagers (kind \"villager\", script kit/talker), herbs (kit/pickup, item \"herb\"), wolves (kind \"wolf\", script kit/npc), the rules entities \"village\" and \"village_health\", script village, dialogues village_elder, village_smith and village_traveller, quests village_herbs and village_wolves, screen village_hud, cutscene village_intro, prefabs village_house, village_hut, village_well and village_herb.",
            &["talker", "quests", "pickup", "npc", "weapon", "health", "score"],
            vec![
                opt("herbs", "Herbs the elder asks for (1 to 10).", json!(3)),
                opt("wolves", "Wolves east of the village (1 to 8).", json!(3)),
            ],
        ),
    ]
}

/// The options given, checked against the template's list.
struct Opts {
    given: serde_json::Map<String, Value>,
    info: TemplateInfo,
}

impl Opts {
    fn new(info: TemplateInfo, options: &Value) -> ApiResult<Self> {
        let given = match options {
            Value::Null => serde_json::Map::new(),
            Value::Object(m) => m.clone(),
            _ => {
                return Err(ApiError::invalid("options", "must be an object like {\"coins\": 30}, or left out"));
            }
        };
        for key in given.keys() {
            if !info.options.iter().any(|o| o.name == *key) {
                let names: Vec<&str> = info.options.iter().map(|o| o.name.as_str()).collect();
                return Err(
                    ApiError::invalid(format!("options.{key}"), format!("template '{}' has no option '{key}'", info.name))
                        .with_hint(format!("its options: {}", names.join(", "))),
                );
            }
        }
        Ok(Self { given, info })
    }

    fn value(&self, name: &str) -> Value {
        match self.given.get(name) {
            Some(v) if !v.is_null() => v.clone(),
            _ => self
                .info
                .options
                .iter()
                .find(|o| o.name == name)
                .map(|o| o.default.clone())
                .unwrap_or(Value::Null),
        }
    }

    fn num(&self, name: &str, lo: f64, hi: f64) -> ApiResult<f64> {
        match self.value(name).as_f64() {
            Some(v) if v.is_finite() && (lo..=hi).contains(&v) => Ok(v),
            _ => Err(ApiError::invalid(
                format!("options.{name}"),
                format!("must be a number from {lo} to {hi}"),
            )),
        }
    }

    /// One of a few words.
    fn choice(&self, name: &str, allowed: &[&str]) -> ApiResult<String> {
        match self.value(name).as_str() {
            Some(v) if allowed.contains(&v) => Ok(v.to_string()),
            _ => Err(ApiError::invalid(
                format!("options.{name}"),
                format!("must be one of \"{}\"", allowed.join("\", \"")),
            )),
        }
    }

    fn int(&self, name: &str, lo: i64, hi: i64) -> ApiResult<i64> {
        Ok(self.num(name, lo as f64, hi as f64)?.round() as i64)
    }

    fn flag(&self, name: &str) -> ApiResult<bool> {
        self.value(name)
            .as_bool()
            .ok_or_else(|| ApiError::invalid(format!("options.{name}"), "must be true or false"))
    }

    fn text(&self, name: &str) -> ApiResult<String> {
        self.value(name)
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| ApiError::invalid(format!("options.{name}"), "must be text"))
    }

    fn center(&self) -> ApiResult<[f64; 2]> {
        let bad = || ApiError::invalid("options.center", "must be [x, z] in metres, within 50000 of the origin");
        let v = self.value("center");
        let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(bad)?;
        let x = a[0].as_f64().ok_or_else(bad)?;
        let z = a[1].as_f64().ok_or_else(bad)?;
        if !(x.is_finite() && z.is_finite() && x.abs() <= 50_000.0 && z.abs() <= 50_000.0) {
            return Err(bad());
        }
        Ok([x, z])
    }
}

/// A small repeatable random source (the same options give the same level).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// A model from a function of the voxel position (None = air).
fn model(size: [i32; 3], f: impl Fn(i32, i32, i32) -> Option<u16>) -> VoxelModel {
    let mut v = Vec::with_capacity((size[0] * size[1] * size[2]) as usize);
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                v.push(f(x, y, z).unwrap_or(0));
            }
        }
    }
    VoxelModel::new(IVec3::from_array(size), v).expect("template models are small and well formed")
}

/// Round to the voxel grid, so blocks have clean edges.
fn snap(v: f64) -> f64 {
    (v / 0.25).round() * 0.25
}

/// Collects what a template makes while it is applied.
struct Build<'a> {
    s: &'a mut Session,
    out: TemplateApplied,
    ops: Vec<EditOp>,
}

impl Build<'_> {
    /// Ground height at (x, z), or None over nothing.
    fn ground(&self, x: f64, z: f64) -> ApiResult<Option<f64>> {
        Ok(self.s.ground_height(&[[x, z]], &Cancel::new(None))?[0].height)
    }

    /// The ground at the centre. Worlds with no ground there (the "empty"
    /// generator) get a concrete floor of `half` metres each way first.
    fn base(&mut self, c: [f64; 2], half: f64, half_z: f64) -> ApiResult<f64> {
        if let Some(h) = self.ground(c[0], c[1])? {
            return Ok(h);
        }
        let op = EditOp::Fill {
            shape: ShapeSpec::Box {
                min: [c[0] - half, -1.0, c[1] - half_z],
                max: [c[0] + half, 0.0, c[1] + half_z],
            },
            material: "concrete".into(),
        };
        self.s.edit(AUTHOR, &[op], Some("template floor"))?;
        self.out.voxel_edits += 1;
        Ok(0.0)
    }

    fn fill(&mut self, min: [f64; 3], max: [f64; 3], material: &str) {
        self.ops.push(EditOp::Fill {
            shape: ShapeSpec::Box { min, max },
            material: material.into(),
        });
    }

    fn place(&mut self, e: Value) -> ApiResult<()> {
        let req = serde_json::from_value(e).map_err(|e| ApiError::internal(format!("template entity: {e}")))?;
        self.s.entity_place(&req)?;
        self.out.entities += 1;
        Ok(())
    }

    /// Save a prefab unless the project has one of that name already.
    fn prefab(&mut self, name: &str, description: &str, m: VoxelModel) -> ApiResult<()> {
        if self.s.prefab_info(name).is_ok() {
            return Ok(());
        }
        self.s.save_prefab(name, m, description, "game template".into(), false)?;
        self.out.prefabs.push(name.into());
        Ok(())
    }

    fn material(&self, name: &str) -> ApiResult<u16> {
        self.s.materials().resolve("material", &name.into())
    }

    /// Spawn points side by side across z, facing +x.
    fn spawns(&mut self, at: [f64; 3], count: usize) -> ApiResult<()> {
        for i in 0..count {
            let dz = (i as f64 - (count as f64 - 1.0) / 2.0) * 1.2;
            let (x, z) = (at[0], at[2] + dz);
            let y = if count == 1 { at[1] } else { self.ground(x, z)?.unwrap_or(at[1]) };
            self.place(json!({"kind": "spawn", "pos": [x, y.max(at[1]), z], "yaw": 0}))?;
        }
        self.out.start = at;
        Ok(())
    }

    /// The screen `<template>_hud` with the named parts.
    fn hud(&mut self, name: &str, description: &str, parts: &[&str]) -> ApiResult<()> {
        use voxel_ui::{Anchor, Element, Kind, Layout};
        let el = |id: &str, kind: Kind, anchor: Anchor, offset: [f64; 2], size: [f64; 2], text: &str, font: f64| Element {
            id: id.into(),
            kind,
            anchor,
            offset,
            size,
            text: text.into(),
            font,
            align: Default::default(),
            color: "#FFFFFF".into(),
            background: None,
            value: String::new(),
            max: "100".into(),
            show_if: String::new(),
            click: false,
            follow: false,
            catch_clicks: None,
            hint: String::new(),
            frame: true,
        };
        let mut l = Layout {
            description: description.into(),
            ..Default::default()
        };
        let mut right = 30.0;
        for part in parts {
            match *part {
                "health" => {
                    let mut e = el(
                        "health",
                        Kind::Bar,
                        Anchor::BottomLeft,
                        [40.0, -40.0],
                        [420.0, 40.0],
                        "{health} / {max_health}",
                        26.0,
                    );
                    e.value = "health".into();
                    e.max = "max_health".into();
                    e.color = "#D83A3A".into();
                    e.background = Some("#000000A0".into());
                    l.elements.push(e);
                    l.preview.insert("health".into(), json!(72));
                    l.preview.insert("max_health".into(), json!(100));
                }
                "score" => {
                    l.elements.push(el(
                        "score",
                        Kind::Text,
                        Anchor::TopRight,
                        [-40.0, right],
                        [500.0, 56.0],
                        "Score: {score}",
                        40.0,
                    ));
                    right += 56.0;
                    l.preview.insert("score".into(), json!(7));
                }
                "top" | "fastest" | "best" | "falls" => {
                    let (id, text, sample) = match *part {
                        "top" => ("top", "Best: {top}", json!("ann 12")),
                        "fastest" => ("top", "Fastest: {top}", json!("ann 0:41.2")),
                        "best" => ("best", "Your best: {best}", json!("0:42.5")),
                        _ => ("falls", "Falls: {falls}", json!(3)),
                    };
                    let mut e = el(id, Kind::Text, Anchor::TopRight, [-40.0, right], [500.0, 44.0], text, 28.0);
                    e.show_if = id.into();
                    e.color = "#D8D8D8".into();
                    l.elements.push(e);
                    right += 44.0;
                    l.preview.insert(id.into(), sample);
                }
                "time" => {
                    let mut e = el("time", Kind::Text, Anchor::Top, [0.0, 30.0], [400.0, 64.0], "{time}", 48.0);
                    e.show_if = "time".into();
                    l.elements.push(e);
                    l.preview.insert("time".into(), json!("1:05.0"));
                }
                "info" => {
                    let mut e = el("info", Kind::Text, Anchor::TopLeft, [40.0, 30.0], [700.0, 50.0], "{info}", 32.0);
                    e.show_if = "info".into();
                    l.elements.push(e);
                    l.preview.insert("info".into(), json!("Wave 2 of 5"));
                }
                "quest" => {
                    let mut e = el("quest", Kind::Text, Anchor::TopLeft, [40.0, 84.0], [900.0, 44.0], "{quest}", 28.0);
                    e.show_if = "quest".into();
                    e.color = "#FFE27A".into();
                    l.elements.push(e);
                    l.preview.insert("quest".into(), json!("Herbs for the healer: Pick 3 herbs (1/3)"));
                }
                "restart" => {
                    let mut e = el(
                        "kit_restart",
                        Kind::Button,
                        Anchor::Center,
                        [0.0, 140.0],
                        [360.0, 80.0],
                        "Play again",
                        36.0,
                    );
                    e.background = Some("#2A6FD6".into());
                    e.show_if = "ended".into();
                    l.elements.push(e);
                }
                _ => {}
            }
        }
        let mut m = el(
            "message",
            Kind::Text,
            Anchor::Center,
            [0.0, -250.0],
            [1400.0, 90.0],
            "{message}",
            52.0,
        );
        m.color = "#FFE27A".into();
        m.show_if = "message".into();
        l.elements.push(m);
        l.preview.insert("message".into(), json!("Go!"));
        self.s.ui_save(name, &l)?;
        self.out.screens.push(name.into());
        Ok(())
    }

    /// A camera flight from behind the start over to `target`.
    fn intro(&mut self, name: &str, caption: &str, start: [f64; 3], target: [f64; 3], reach: f64) -> ApiResult<()> {
        use voxel_cutscene::{Caption, Cutscene, Key};
        let key = |t: f64, pos: [f64; 3], look_at: [f64; 3], fov: f64| Key {
            t,
            pos,
            look_at,
            fov,
            cut: false,
            hold: false,
        };
        let r = reach.clamp(8.0, 80.0);
        let c = Cutscene {
            description: format!("intro of the {} template", name.trim_end_matches("_intro")),
            bars: true,
            ease: true,
            keys: vec![
                key(
                    0.0,
                    [start[0] - r * 0.6, start[1] + r * 0.5 + 3.0, start[2] - r * 0.7],
                    target,
                    60.0,
                ),
                key(
                    2.5,
                    [start[0] + r * 0.2, start[1] + r * 0.35 + 3.0, start[2] - r * 0.8],
                    target,
                    55.0,
                ),
                key(4.0, [start[0] - 5.0, start[1] + 3.5, start[2]], target, 60.0),
            ],
            captions: vec![Caption {
                t: 0.4,
                seconds: 3.2,
                text: caption.into(),
            }],
        };
        self.s.cutscene_save(name, &c)?;
        self.out.cutscenes.push(name.into());
        Ok(())
    }

    fn post(&mut self, name: &str, material: &str) -> ApiResult<()> {
        let m = self.material(material)?;
        self.prefab(name, "a marker post, 2.5 m tall", model([3, 40, 3], |_, _, _| Some(m)))
    }

    fn flag(&mut self) -> ApiResult<()> {
        let (pole, cloth) = (self.material("bark")?, self.material("lattice_a")?);
        self.prefab(
            "kit_flag",
            "a flag on a pole, 2 m tall (checkpoints)",
            model([10, 32, 2], |x, y, _| {
                if x < 2 {
                    Some(pole)
                } else if (22..30).contains(&y) {
                    Some(cloth)
                } else {
                    None
                }
            }),
        )
    }
}

impl Session {
    /// The game templates template_apply can stamp into a project.
    pub fn template_list(&self) -> Vec<TemplateInfo> {
        list()
    }

    /// Stamp a whole small game into the world `world_name` (made if the
    /// project has no world of that name; otherwise the game is added to
    /// it). `options` is an object of the template's options, or null.
    pub fn template_apply(&mut self, name: &str, world_name: &str, options: &Value) -> ApiResult<TemplateApplied> {
        let info = list().into_iter().find(|t| t.name == name).ok_or_else(|| {
            let names: Vec<String> = list().into_iter().map(|t| t.name).collect();
            ApiError::new(ErrorCode::NotFound, format!("there is no template '{name}'"))
                .with_hint(format!("templates: {}", names.join(", ")))
        })?;
        let o = Opts::new(info, options)?;
        self.writable_root()?;
        let center = o.center()?;
        let seed = o.int("seed", 0, u32::MAX as i64)? as u32;
        let intro = o.flag("intro")?;
        let generator = o.text("generator")?;
        let source = SCRIPTS.iter().find(|s| s.0 == name).expect("every template has a script").1;
        if let Ok(have) = self.script_read(name)
            && have != source
            && !o.flag("overwrite")?
        {
            return Err(ApiError::new(
                ErrorCode::AlreadyExists,
                format!("the project already has a script '{name}' that differs from the template's"),
            )
            .with_field("options.overwrite")
            .with_hint("pass options {\"overwrite\": true} to replace it, or rename your script first"));
        }
        // Check every option before anything is made.
        let plan = Plan::read(name, &o)?;
        let plan_check = PlanCheck::of(&plan);

        let exists = self.world_list()?.iter().any(|w| w.name == world_name);
        if exists {
            if self.world_name().ok().as_deref() != Some(world_name) {
                self.world_open(world_name)?;
            }
            if self.entity_list()?.iter().any(|e| e.name == name) {
                return Err(ApiError::precondition(format!(
                    "world '{world_name}' already has the '{name}' game (an entity named '{name}')"
                ))
                .with_hint("use another world name, or remove that game's entities first"));
            }
        } else {
            let params = if generator == "flat" { json!({"height": 0}) } else { Value::Null };
            let description = format!("made by the {name} game template");
            self.world_create(world_name, &generator, &params, seed, &description, false)?;
        }
        let mut b = Build {
            s: self,
            out: TemplateApplied {
                template: name.into(),
                world: world_name.into(),
                created_world: !exists,
                settings_entity: name.into(),
                ..Default::default()
            },
            ops: Vec::new(),
        };
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ ((seed as u64 + 1) << 20));
        match plan {
            Plan::CoinHunt { coins, size, time } => coin_hunt(&mut b, &mut rng, center, coins, size, time, intro)?,
            Plan::Race { length, gates } => race(&mut b, center, length, gates, intro)?,
            Plan::Arena {
                size,
                spawners,
                waves,
                hearts,
                weapon,
            } => arena(&mut b, center, size, spawners, waves, hearts, &weapon, intro)?,
            Plan::Parkour {
                platforms,
                moving,
                checkpoint_every,
            } => parkour(&mut b, &mut rng, center, platforms, moving, checkpoint_every, intro)?,
            Plan::Village { herbs, wolves } => village::village(&mut b, &mut rng, center, herbs, wolves, intro)?,
        }
        if !b.ops.is_empty() {
            let ops = std::mem::take(&mut b.ops);
            for chunk in ops.chunks(crate::limits::MAX_OPS_PER_BATCH) {
                b.s.edit(AUTHOR, chunk, Some(&format!("template {name}")))?;
            }
            b.out.voxel_edits += ops.len();
        }
        b.s.script_write(name, source)?;
        b.out.scripts.push(name.into());
        let check = check_settings(&plan_check);
        b.s.write_check_settings(world_name, &check)?;
        b.out.check = Some(check);
        let mut out = b.out;
        out.next_steps = vec![
            "play_start with a bot (or Play in the editor) to try it; play_state shows script errors".into(),
            format!("entity_list shows what was placed; the props of entity '{name}' are the game's settings"),
            format!("script_read \"{name}\" is the game's script: change the rules there"),
            "kit_list documents the behaviours the entities use and the props that tune them".into(),
        ];
        Ok(out)
    }
}

/// What a check of a template's game needs to know: which one, and how
/// long its rounds or waves last.
enum PlanCheck {
    CoinHunt { time: f64 },
    Race,
    Arena { waves: i64 },
    Parkour,
    Village,
}

impl PlanCheck {
    fn of(p: &Plan) -> Self {
        match p {
            Plan::CoinHunt { time, .. } => PlanCheck::CoinHunt { time: *time },
            Plan::Race { .. } => PlanCheck::Race,
            Plan::Arena { waves, .. } => PlanCheck::Arena { waves: *waves },
            Plan::Parkour { .. } => PlanCheck::Parkour,
            Plan::Village { .. } => PlanCheck::Village,
        }
    }
}

/// The game_check settings for a template's game: the words its script
/// shows when the game is won, and game time enough to get there.
fn check_settings(p: &PlanCheck) -> Value {
    match p {
        // The round ends early when every coin is found, else at the time.
        PlanCheck::CoinHunt { time } => json!({"win": {"hud_contains": "wins with"}, "time_limit_s": (time + 30.0).clamp(60.0, 600.0)}),
        PlanCheck::Race => json!({"win": {"message_contains": "finished in"}}),
        // Each wave lasts 25 s with 6 s of rest (the script's defaults).
        PlanCheck::Arena { waves } => {
            json!({"win": {"hud_contains": "you survived"}, "time_limit_s": (*waves as f64 * 31.0 + 30.0).clamp(60.0, 600.0)})
        }
        PlanCheck::Parkour => json!({"win": {"message_contains": "reached the top"}}),
        PlanCheck::Village => json!({"win": {"message_contains": "drove off the wolves"}, "time_limit_s": 120.0}),
    }
}

impl Session {
    /// Save a world's check settings (tests/checks/<world>.json, read by
    /// the MCP server's game_check).
    pub fn write_check_settings(&self, world: &str, settings: &Value) -> ApiResult<()> {
        let path = self.project_root()?.join("tests").join("checks").join(format!("{world}.json"));
        let bytes = serde_json::to_vec_pretty(settings).map_err(|e| ApiError::internal(e.to_string()))?;
        std::fs::create_dir_all(path.parent().expect("tests/checks"))
            .and_then(|_| std::fs::write(&path, bytes))
            .map_err(|e| ApiError::internal(format!("{}: {e}", path.display())))
    }
}

/// A template's own options, read and range-checked.
enum Plan {
    CoinHunt {
        coins: usize,
        size: f64,
        time: f64,
    },
    Race {
        length: f64,
        gates: usize,
    },
    Arena {
        size: f64,
        spawners: usize,
        waves: i64,
        hearts: usize,
        weapon: String,
    },
    Parkour {
        platforms: usize,
        moving: usize,
        checkpoint_every: usize,
    },
    Village {
        herbs: usize,
        wolves: usize,
    },
}

impl Plan {
    fn read(name: &str, o: &Opts) -> ApiResult<Self> {
        Ok(match name {
            "coin_hunt" => Plan::CoinHunt {
                coins: o.int("coins", 1, 300)? as usize,
                size: o.num("size", 10.0, 400.0)?,
                time: o.num("time", 10.0, 3600.0)?,
            },
            "race" => Plan::Race {
                length: o.num("length", 20.0, 1000.0)?,
                gates: o.int("gates", 0, 30)? as usize,
            },
            "arena_survival" => Plan::Arena {
                size: o.num("size", 16.0, 200.0)?,
                spawners: o.int("spawners", 1, 12)? as usize,
                waves: o.int("waves", 1, 50)?,
                hearts: o.int("hearts", 0, 20)? as usize,
                weapon: o.choice("weapon", &["blaster", "sword", "none"])?,
            },
            "village" => Plan::Village {
                herbs: o.int("herbs", 1, 10)? as usize,
                wolves: o.int("wolves", 1, 8)? as usize,
            },
            _ => Plan::Parkour {
                platforms: o.int("platforms", 4, 80)? as usize,
                moving: o.int("moving", 0, 20)? as usize,
                checkpoint_every: o.int("checkpoint_every", 1, 20)? as usize,
            },
        })
    }
}

fn coin_hunt(b: &mut Build, rng: &mut Rng, c: [f64; 2], coins: usize, size: f64, time: f64, intro: bool) -> ApiResult<()> {
    let half = size / 2.0;
    let y = b.base(c, half + 4.0, half + 4.0)?;
    let gold = b.material("placed")?;
    b.prefab(
        "kit_coin",
        "a coin, half a metre across",
        model([8, 8, 2], |x, y, _| {
            let (dx, dy) = (x as f64 - 3.5, y as f64 - 3.5);
            (dx * dx + dy * dy <= 16.5).then_some(gold)
        }),
    )?;
    b.spawns([c[0], y, c[1]], 4)?;
    let mut placed = 0;
    let mut tries = 0;
    while placed < coins && tries < coins * 20 {
        tries += 1;
        let (x, z) = (c[0] + rng.range(-half, half), c[1] + rng.range(-half, half));
        if (x - c[0]).hypot(z - c[1]) < 3.0 {
            continue;
        }
        let Some(h) = b.ground(x, z)? else { continue };
        placed += 1;
        b.place(json!({
            "kind": "coin", "pos": [x, h + 0.5, z], "yaw": rng.range(0.0, 360.0).round(),
            "model": "kit_coin", "script": "kit/pickup", "props": {"value": 1},
        }))?;
    }
    b.place(json!({
        "kind": "rules", "name": "coin_hunt", "pos": [c[0], y, c[1]], "script": "coin_hunt",
        "props": {"time": time, "countdown": 3, "intermission": 8, "intro": intro},
    }))?;
    b.hud(
        "coin_hunt_hud",
        "coin hunt: score, the leader, time left and messages",
        &["score", "top", "time", "info", "restart"],
    )?;
    b.intro(
        "coin_hunt_intro",
        "Collect the most coins before the time runs out!",
        [c[0], y, c[1]],
        [c[0], y + 1.0, c[1]],
        half,
    )
}

fn race(b: &mut Build, c: [f64; 2], length: f64, gates: usize, intro: bool) -> ApiResult<()> {
    let y = b.base([c[0] + length / 2.0, c[1]], length / 2.0 + 12.0, 16.0)?;
    b.post("kit_post_blue", "lattice_b")?;
    b.post("kit_post_gold", "placed")?;
    let y0 = b.ground(c[0], c[1])?.unwrap_or(y);
    b.spawns([c[0], y0, c[1]], 4)?;
    let width = 8.0;
    // (x, z, role, order): the start, the gates left and right in turn, the finish.
    let mut marks = vec![(c[0] + 4.0, c[1], "start", 0)];
    for i in 0..gates {
        let x = c[0] + 4.0 + length * (i as f64 + 1.0) / (gates as f64 + 1.0);
        let z = c[1] + if i % 2 == 0 { 5.0 } else { -5.0 };
        marks.push((x, z, "gate", i + 1));
    }
    marks.push((c[0] + 4.0 + length, c[1], "finish", 0));
    for (x, z, role, order) in marks {
        let h = b.ground(x, z)?.unwrap_or(y);
        let mut props = json!({"role": role});
        if role == "gate" {
            props["order"] = json!(order);
        }
        let name = if role == "gate" {
            format!("gate_{order}")
        } else {
            role.to_string()
        };
        b.place(json!({
            "kind": "trigger", "name": name, "pos": [x, h - 0.5, z], "size": [1.5, 4.5, width],
            "script": "kit/race", "props": props,
        }))?;
        let post = if role == "gate" { "kit_post_blue" } else { "kit_post_gold" };
        for side in [-1.0, 1.0] {
            let pz = z + side * (width / 2.0 + 0.2);
            let ph = b.ground(x, pz)?.unwrap_or(h);
            b.place(json!({"kind": "prop", "pos": [x, ph, pz], "model": post}))?;
        }
    }
    b.place(json!({
        "kind": "rules", "name": "race", "pos": [c[0], y0, c[1]], "script": "race",
        "props": {"back_after": 4, "intro": intro},
    }))?;
    b.hud(
        "race_hud",
        "race: the clock, your best time, the fastest run and messages",
        &["time", "best", "fastest", "info"],
    )?;
    b.intro(
        "race_intro",
        "Race through every gate to the finish!",
        [c[0], y0, c[1]],
        [c[0] + (length / 2.0).min(40.0), y0 + 1.0, c[1]],
        length / 3.0,
    )
}

#[allow(clippy::too_many_arguments)]
fn arena(b: &mut Build, c: [f64; 2], size: f64, spawners: usize, waves: i64, hearts: usize, weapon: &str, intro: bool) -> ApiResult<()> {
    let half = size / 2.0;
    let y = b.base(c, half + 6.0, half + 6.0)?;
    let (dark, red) = (b.material("asphalt")?, b.material("brick_red")?);
    b.prefab(
        "kit_spawner",
        "a dark pad that marks an enemy nest, 1 m across",
        model([16, 3, 16], |x, _, z| {
            let (dx, dz) = (x as f64 - 7.5, z as f64 - 7.5);
            (dx * dx + dz * dz <= 64.0).then_some(dark)
        }),
    )?;
    const HEART: [&str; 8] = [
        ".##..##.", "########", "########", "########", ".######.", "..####..", "...##...", "........",
    ];
    b.prefab(
        "kit_heart",
        "a heart, half a metre across (health pickups)",
        model([8, 8, 2], |x, y, _| {
            (HEART[7 - y as usize].as_bytes()[x as usize] == b'#').then_some(red)
        }),
    )?;
    b.spawns([c[0], y, c[1]], 4)?;
    for i in 0..spawners {
        let a = std::f64::consts::TAU * i as f64 / spawners as f64 + 0.4;
        let (x, z) = (c[0] + a.cos() * half, c[1] + a.sin() * half);
        let h = b.ground(x, z)?.unwrap_or(y);
        b.place(json!({
            "kind": "spawner", "name": format!("nest_{}", i + 1), "pos": [x, h, z], "model": "kit_spawner",
            "script": "kit/spawner",
            "props": {"active": false, "every": 2, "first": 1, "max": 1, "radius": 2, "spawn_kind": "enemy"},
        }))?;
    }
    for i in 0..hearts {
        let a = std::f64::consts::TAU * i as f64 / hearts as f64 + 1.2;
        let (x, z) = (c[0] + a.cos() * half * 0.55, c[1] + a.sin() * half * 0.55);
        let h = b.ground(x, z)?.unwrap_or(y);
        b.place(json!({
            "kind": "heart", "pos": [x, h + 0.6, z], "model": "kit_heart", "script": "kit/pickup",
            "props": {"value": 0, "heal": 25, "respawn": 20, "sound": "beep", "message": "+25 health"},
        }))?;
    }
    b.place(json!({
        "kind": "rules", "name": "arena_health", "pos": [c[0], y, c[1]], "script": "kit/health",
        "props": {"max_hp": 100, "respawn_time": 3},
    }))?;
    // The players' weapon: a rules entity, so everyone starts with it.
    match weapon {
        "blaster" => {
            let glow = b.material("placed")?;
            b.prefab(
                "kit_bolt",
                "a bright bolt, 25 cm long (what the blaster shoots)",
                model([4, 2, 2], |_, _, _| Some(glow)),
            )?;
            b.place(json!({
                "kind": "rules", "name": "blaster", "pos": [c[0], y, c[1]], "script": "kit/weapon",
                "props": {"mode": "ranged", "damage": 15, "range": 40, "speed": 45, "cooldown": 0.35, "model": "kit_bolt"},
            }))?;
        }
        "sword" => b.place(json!({
            "kind": "rules", "name": "sword", "pos": [c[0], y, c[1]], "script": "kit/weapon",
            "props": {"mode": "melee", "damage": 15, "range": 2.4, "cooldown": 0.4},
        }))?,
        _ => {}
    }
    b.place(json!({
        "kind": "rules", "name": "arena_survival", "pos": [c[0], y, c[1]], "script": "arena_survival",
        "props": {"waves": waves, "wave_time": 25, "rest": 6, "enemies": 3, "more_each_wave": 2, "enemy_damage": 10, "intro": intro},
    }))?;
    b.hud(
        "arena_survival_hud",
        "arena survival: health, score, the wave and messages",
        &["health", "score", "top", "info"],
    )?;
    b.intro(
        "arena_survival_intro",
        if weapon == "none" {
            "Survive the waves! Jump on enemies to beat them."
        } else {
            "Survive the waves! Attack the enemies to beat them."
        },
        [c[0], y, c[1]],
        [c[0], y + 1.0, c[1]],
        half,
    )
}

fn parkour(
    b: &mut Build,
    rng: &mut Rng,
    c: [f64; 2],
    platforms: usize,
    moving: usize,
    checkpoint_every: usize,
    intro: bool,
) -> ApiResult<()> {
    const SIDE: f64 = 2.5; // a platform's width
    const GAP: f64 = 1.5; // the jump between two platforms
    const RIDE: f64 = 6.0; // how far a moving platform travels
    b.flag()?;
    let blue = b.material("lattice_b")?;
    b.prefab(
        "kit_platform",
        "a moving platform, 2 x 0.5 x 2 m",
        model([32, 8, 32], |_, _, _| Some(blue)),
    )?;
    // Lay the course out flat first: (x, z, rise from the one before, how
    // the gap before it is crossed).
    struct Step {
        x: f64,
        z: f64,
        rise: f64,
        ride_from: Option<[f64; 2]>,
        dir: [f64; 2],
    }
    let c = [snap(c[0]), snap(c[1])];
    // Moving platforms are spread evenly along the course, never right at
    // the start: the gap before each of these platforms is a ride.
    let ride_at: std::collections::BTreeSet<usize> = (1..=moving)
        .map(|k| 1 + k * (platforms - 1) / (moving + 1))
        .filter(|i| *i >= 2)
        .collect();
    let mut steps = Vec::new();
    let (mut x, mut z, mut heading) = (c[0], c[1], 0.0f64);
    for i in 1..=platforms {
        let ride = ride_at.contains(&i);
        if i > 1 {
            heading = (heading + rng.range(-0.6, 0.6)).clamp(-1.0, 1.0);
        }
        let dir = [heading.cos(), heading.sin()];
        let from_edge = if i == 1 { 2.5 } else { SIDE / 2.0 };
        if ride {
            // previous edge, 1 m gap, the 2 m platform, its ride, 1 m gap.
            let first = from_edge + 1.0 + 1.0;
            let start = [snap(x + dir[0] * first), snap(z + dir[1] * first)];
            let total = first + RIDE + 1.0 + 1.0 + SIDE / 2.0;
            x = snap(x + dir[0] * total);
            z = snap(z + dir[1] * total);
            steps.push(Step {
                x,
                z,
                rise: 0.0,
                ride_from: Some(start),
                dir,
            });
        } else {
            let d = from_edge + GAP + SIDE / 2.0;
            x = snap(x + dir[0] * d);
            z = snap(z + dir[1] * d);
            let rise = if rng.next() < 0.7 { 0.5 } else { 0.25 };
            steps.push(Step {
                x,
                z,
                rise,
                ride_from: None,
                dir,
            });
        }
    }
    // The course starts 3 m above the highest ground under it.
    let mut base = b.ground(c[0], c[1])?.unwrap_or(0.0);
    for s in &steps {
        if let Some(h) = b.ground(s.x, s.z)? {
            base = base.max(h);
        }
    }
    let top0 = snap(base) + 3.0;
    // The start: a 5 m platform with the spawn at its back and the clock's
    // start line at its front.
    b.fill([c[0] - 2.5, top0 - 0.5, c[1] - 2.5], [c[0] + 2.5, top0, c[1] + 2.5], "brick_red");
    b.spawns([c[0] - 1.5, top0, c[1]], 1)?;
    b.place(json!({
        "kind": "trigger", "name": "start", "pos": [c[0] + 1.75, top0, c[1]], "size": [1.5, 3, 5],
        "script": "kit/race", "props": {"role": "start"},
    }))?;
    let mut top = top0;
    let last = steps.len();
    let mut goal = [c[0], top0, c[1]];
    for (i, s) in steps.iter().enumerate() {
        let n = i + 1;
        top += s.rise;
        if let Some(from) = s.ride_from {
            b.place(json!({
                "kind": "platform", "name": format!("mover_{n}"), "pos": [from[0], top - 0.5, from[1]], "size": [2, 0.5, 2],
                "model": "kit_platform", "script": "kit/platform",
                "props": {"move": [s.dir[0] * RIDE, 0, s.dir[1] * RIDE], "speed": 2, "wait": 1.5},
            }))?;
        }
        if n == last {
            // The goal: bigger and golden, with the finish line on it.
            b.fill([s.x - 2.0, top - 0.5, s.z - 2.0], [s.x + 2.0, top, s.z + 2.0], "placed");
            b.place(json!({
                "kind": "trigger", "name": "finish", "pos": [s.x, top, s.z], "size": [3.5, 3, 3.5],
                "script": "kit/race", "props": {"role": "finish"},
            }))?;
            b.place(json!({"kind": "prop", "pos": [s.x + 1.5, top, s.z + 1.5], "model": "kit_flag"}))?;
            goal = [s.x, top, s.z];
            continue;
        }
        let flagged = n % checkpoint_every == 0;
        let h = SIDE / 2.0;
        b.fill(
            [s.x - h, top - 0.5, s.z - h],
            [s.x + h, top, s.z + h],
            if flagged { "lattice_a" } else { "concrete" },
        );
        if flagged {
            b.place(json!({
                "kind": "trigger", "name": format!("checkpoint_{n}"), "pos": [s.x, top, s.z], "size": [SIDE, 2.5, SIDE],
                "script": "kit/checkpoint", "props": {"order": n},
            }))?;
            b.place(json!({"kind": "prop", "pos": [s.x + 0.9, top, s.z + 0.9], "model": "kit_flag"}))?;
        }
    }
    b.place(json!({
        "kind": "rules", "name": "parkour_fall", "pos": [c[0], top0, c[1]], "script": "kit/killzone",
        "props": {"below": top0 - 1.5, "message": "Try again!"},
    }))?;
    b.place(json!({
        "kind": "rules", "name": "parkour_health", "pos": [c[0], top0, c[1]], "script": "kit/health",
        "props": {"respawn_time": 0.6, "safe_time": 0.5},
    }))?;
    b.place(json!({
        "kind": "rules", "name": "parkour", "pos": [c[0], top0, c[1]], "script": "parkour",
        "props": {"back_after": 5, "intro": intro},
    }))?;
    b.hud(
        "parkour_hud",
        "parkour: the clock, your best time, falls, the fastest run and messages",
        &["time", "best", "falls", "fastest", "info"],
    )?;
    let reach = (goal[0] - c[0]).hypot(goal[2] - c[1]);
    b.intro(
        "parkour_intro",
        "Jump your way up to the golden platform!",
        [c[0], top0, c[1]],
        [(c[0] + goal[0]) / 2.0, (top0 + goal[1]) / 2.0, (c[1] + goal[2]) / 2.0],
        reach * 0.6,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionConfig;

    fn session(dir: &std::path::Path) -> Session {
        let mut s = Session::new(SessionConfig {
            projects_root: Some(dir.to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        s
    }

    #[test]
    fn every_template_applies_and_reports_what_it_made() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        for t in s.template_list() {
            let world = format!("w-{}", t.name.replace('_', "-"));
            let r = s
                .template_apply(&t.name, &world, &Value::Null)
                .unwrap_or_else(|e| panic!("{}: {e:?}", t.name));
            assert!(r.created_world && r.entities >= 8, "{}: {r:?}", t.name);
            assert_eq!(r.scripts, std::slice::from_ref(&t.name));
            assert_eq!(r.screens, [format!("{}_hud", t.name)]);
            assert_eq!(r.cutscenes, [format!("{}_intro", t.name)]);
            assert!(!r.prefabs.is_empty(), "{}", t.name);
            let list = s.entity_list().unwrap();
            assert_eq!(list.len(), r.entities);
            let rules = list.iter().find(|e| e.name == r.settings_entity).expect("the settings entity");
            assert_eq!(rules.script.as_deref(), Some(t.name.as_str()));
            assert!(list.iter().any(|e| e.kind == "spawn"));
            // Everything it names exists.
            for e in &list {
                if let Some(m) = &e.model {
                    s.prefab_info(m).unwrap();
                }
            }
            s.ui_get(&r.screens[0]).unwrap();
            assert!(s.cutscene_get(&r.cutscenes[0]).unwrap().length() > 3.0);
            assert!(s.script_read(&t.name).unwrap().contains("kit/core"));
            // Options are documented with defaults of the right kind.
            assert!(t.options.iter().any(|o| o.name == "center") && t.behaviours.iter().all(|b| b.starts_with("kit/")));
            // The same game twice in one world is refused, before anything is added.
            let again = s.template_apply(&t.name, &world, &Value::Null).unwrap_err();
            assert_eq!(again.code, ErrorCode::FailedPrecondition, "{again:?}");
            assert_eq!(s.entity_list().unwrap().len(), r.entities);
        }
        assert_eq!(s.world_list().unwrap().len(), 5);
        let parkour = s
            .template_apply("parkour", "second", &json!({"platforms": 20, "moving": 3}))
            .unwrap();
        assert!(parkour.prefabs.is_empty(), "prefabs are made once: {parkour:?}");
        assert_eq!(s.entity_list().unwrap().iter().filter(|e| e.kind == "platform").count(), 3);
        assert!(parkour.voxel_edits >= 20);
    }

    #[test]
    fn the_village_stands_on_flat_ground_hills_and_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        for (world, opts) in [
            ("flat", json!({"herbs": 4, "wolves": 2})),
            ("hills", json!({"generator": "terrain", "center": [300, -200], "seed": 7})),
            ("space", json!({"generator": "empty"})),
        ] {
            let r = s
                .template_apply("village", world, &opts)
                .unwrap_or_else(|e| panic!("{world}: {e:?}"));
            assert_eq!(r.dialogues, ["village_elder", "village_smith", "village_traveller"]);
            assert_eq!(r.quests, ["village_herbs", "village_wolves"]);
            let list = s.entity_list().unwrap();
            let count = |kind: &str| list.iter().filter(|e| e.kind == kind).count();
            let (herbs, wolves) = if world == "flat" { (4, 2) } else { (3, 3) };
            assert_eq!((count("villager"), count("herb"), count("wolf")), (3, herbs, wolves), "{world}");
            // Everyone stands on the ground as it is after the houses and the path.
            for e in list.iter().filter(|e| ["villager", "wolf", "spawn"].contains(&e.kind.as_str())) {
                let g = s.ground_height(&[[e.pos[0], e.pos[2]]], &Cancel::new(None)).unwrap()[0]
                    .height
                    .unwrap_or_else(|| panic!("{world}: no ground under {} at {:?}", e.kind, e.pos));
                assert!((e.pos[1] - g).abs() < 0.3, "{world}: {} at {:?}, ground {g}", e.kind, e.pos);
            }
            // The houses are real voxels: a wall, and air inside.
            let c = if world == "hills" { [300.0, -200.0] } else { [0.0, 0.0] };
            let house = [c[0] + 10.0, c[1] - 9.0];
            let h = s.ground_height(&[house], &Cancel::new(None)).unwrap()[0].height.unwrap();
            assert!(h > r.start[1] + 2.0, "{world}: the roof is the ground height over a house ({h})");
            // The quests fit the options and pass their own check.
            let q = s.quest_get("village_herbs").unwrap();
            assert_eq!(q.steps[0].count as usize, herbs);
            for name in &r.quests {
                let q = s.quest_get(name).unwrap();
                let check = s.quest_check(name, &q).unwrap();
                assert!(check.ok && check.warnings.is_empty(), "{world} {name}: {check:?}");
            }
            for name in &r.dialogues {
                assert_eq!(s.dialogue_get(name).unwrap().problems(), Vec::new(), "{name}");
            }
        }
        let e = s.template_apply("village", "x", &json!({"wolves": 0})).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("options.wolves"));
    }

    #[test]
    fn games_stand_on_the_real_ground_and_bad_options_are_explained() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = session(dir.path());
        let opts = json!({"generator": "terrain", "center": [300, -200], "coins": 12, "size": 40, "seed": 7});
        let r = s.template_apply("coin_hunt", "hills", &opts).unwrap();
        let coins: Vec<_> = s.entity_list().unwrap().into_iter().filter(|e| e.kind == "coin").collect();
        assert_eq!(coins.len(), 12);
        let mut heights = Vec::new();
        for c in &coins {
            assert!((c.pos[0] - 300.0).abs() <= 20.0 && (c.pos[2] + 200.0).abs() <= 20.0, "{:?}", c.pos);
            let g = s.ground_height(&[[c.pos[0], c.pos[2]]], &Cancel::new(None)).unwrap()[0]
                .height
                .unwrap();
            assert!((c.pos[1] - g - 0.5).abs() < 1e-6, "coin at {:?}, ground {g}", c.pos);
            heights.push(g);
        }
        assert!(
            heights.iter().any(|h| (h - heights[0]).abs() > 0.05),
            "hills, not one flat height: {heights:?}"
        );
        let g = s.ground_height(&[[300.0, -200.0]], &Cancel::new(None)).unwrap()[0].height.unwrap();
        assert!((r.start[1] - g).abs() < 1e-6);
        // Adding a second game to the same world keeps the world.
        let race = s
            .template_apply("race", "hills", &json!({"center": [300, -100], "length": 40, "gates": 2}))
            .unwrap();
        assert!(!race.created_world);
        assert_eq!(
            s.entity_list()
                .unwrap()
                .iter()
                .filter(|e| e.script.as_deref() == Some("kit/race"))
                .count(),
            4
        );
        // A world with no ground gets a floor.
        let arena = s.template_apply("arena_survival", "space", &json!({"generator": "empty"})).unwrap();
        assert_eq!((arena.voxel_edits, arena.start[1]), (1, 0.0));
        assert!(s.voxel_get(&[[10.0, -0.5, 10.0]]).unwrap()[0].solid);

        let e = s.template_apply("coin_hunt", "x", &json!({"coinz": 3})).unwrap_err();
        assert!(e.hint.unwrap().contains("coins"), "{}", e.message);
        let e = s.template_apply("coin_hunt", "x", &json!({"coins": 100000})).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("options.coins"));
        let e = s.template_apply("chess", "x", &Value::Null).unwrap_err();
        assert!(e.hint.unwrap().contains("parkour"));
        assert!(
            !s.world_list().unwrap().iter().any(|w| w.name == "x"),
            "nothing is made when options are wrong"
        );
        // A changed script is kept unless overwrite is given.
        s.script_write("race", "-- mine").unwrap();
        let e = s.template_apply("race", "r2", &Value::Null).unwrap_err();
        assert_eq!(e.code, ErrorCode::AlreadyExists);
        s.template_apply("race", "r2", &json!({"overwrite": true})).unwrap();
        assert!(s.script_read("race").unwrap().contains("kit/race"));
    }
}
