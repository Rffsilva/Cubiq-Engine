//! Scenes: a level written down as one readable document.
//!
//! A scene is a list of steps applied in order. A step is an object with
//! an `op`: any op of the `edit` command (fill, carve, stamp, scatter,
//! spline, ...) exactly as that command takes it, or one of the scene's
//! own ops (`entity`, `spawn`, `trigger`, `lighting`, `material`,
//! `require`). Nothing here edits a world by itself: steps go through the
//! same commands an agent would call one at a time (`edit`,
//! `entity_place`, `lighting_set`, `material_define`), so voxel steps are
//! journaled and undoable like any other edit.
//!
//! Scenes live in the project as `assets/scenes/<name>.json` (a `.toml`
//! file with the same fields is read too).

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::entities::{EntityPlace, LevelEntity};
use super::lighting::Lighting;
use super::{Cancel, Session};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::graph::GraphSource;
use crate::limits::{MAX_OPS_PER_BATCH, VOXEL};
use crate::materials::{MaterialRef, MaterialSpec, Materials};
use crate::ops::{Anchor, EditOp, StoredOp};

/// The scene format this engine writes.
pub const SCENE_FORMAT: u32 = 1;
/// Most steps in one scene.
pub const MAX_SCENE_STEPS: usize = 5000;
/// Most scenes a project may hold.
pub const MAX_SCENES: usize = 500;
/// Largest scene file.
pub const MAX_SCENE_BYTES: usize = 4 * 1024 * 1024;
/// Most problems or step results listed in one answer.
const MAX_LISTED: usize = 100;

/// Ops a scene shares with the `edit` command.
pub const EDIT_OPS: [&str; 10] = [
    "fill", "carve", "paint", "replace", "sculpt", "texture", "scatter", "graph", "spline", "stamp",
];
/// Ops only scenes have.
pub const SCENE_OPS: [&str; 6] = ["entity", "spawn", "trigger", "lighting", "material", "require"];

/// A level as a document: optional world settings, then steps in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// Format version; leave out (1).
    #[serde(default = "format_now")]
    pub scene: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Settings for the world, used only when scene_apply has to create
    /// it. Left out: flat ground at y = 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<SceneWorld>,
    /// Steps, applied in order. Each is an object with "op" and that op's
    /// fields, plus an optional "id" (a-z, 0-9, '_', '-') to name it in
    /// errors, results and scene_apply's `only`. All positions and sizes
    /// are metres, y up. Edit ops, exactly as the edit tool takes them:
    /// fill, carve, paint, replace, sculpt, texture, scatter, graph,
    /// spline, stamp. Scene ops: entity ({kind, name, pos, yaw, model,
    /// size, script, rig, props} as entity_place), spawn and trigger
    /// (entity with that kind), lighting (the fields of lighting_set;
    /// replaces the world's light), material (the fields of
    /// material_define), require ({scripts, screens, dialogues,
    /// cutscenes, effects, prefabs, graphs, materials}: lists of names
    /// that must exist). stamp, entity, spawn and trigger take
    /// "on_ground": true: the y of at / pos is then a height above the
    /// ground found there when the step runs.
    pub steps: Vec<Value>,
}

fn format_now() -> u32 {
    SCENE_FORMAT
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            scene: SCENE_FORMAT,
            description: String::new(),
            world: None,
            steps: Vec::new(),
        }
    }
}

/// How to create the scene's world when it does not exist yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneWorld {
    /// Generator id (generator_list): "flat" (default), "terrain", ...
    #[serde(default = "flat")]
    pub generator: String,
    /// The generator's settings, as world_create takes them.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    #[serde(default = "one")]
    pub seed: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

fn flat() -> String {
    "flat".into()
}
fn one() -> u32 {
    1
}

/// Names that must exist in the project before the scene makes sense.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Require {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogues: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutscenes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefabs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<String>,
}

/// Something wrong with a scene, and where.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SceneProblem {
    /// "error" (scene_apply refuses the scene) or "warning".
    pub severity: String,
    /// Index of the step in `steps` (null: the scene itself).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    /// The step's id, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The field at fault, such as "steps[3].shape.radius".
    pub field: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// What scene_check found.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SceneCheck {
    /// No errors: scene_apply will accept it.
    pub ok: bool,
    pub steps: usize,
    /// Steps per op.
    pub ops: BTreeMap<String, usize>,
    pub errors: usize,
    pub warnings: usize,
    pub problems: Vec<SceneProblem>,
    /// Problems not listed.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneApplyOptions {
    /// World to build in. It is opened, or created from the scene's
    /// `world` settings when the project has none of that name. Left out:
    /// the open world.
    #[serde(default)]
    pub world: Option<String>,
    /// Apply only these steps: ids ("house") or indices (3). They still
    /// run in the scene's order. Left out or empty: every step.
    #[serde(default)]
    pub only: Vec<Value>,
}

/// What one step made.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SceneStepResult {
    pub step: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub op: String,
    /// Voxel steps: the journal entry it is part of (consecutive voxel
    /// steps share one entry and undo together).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// Entity steps: the new entity's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// Where it ended up, metres (entities, and stamps with on_ground).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SceneApplied {
    pub scene: String,
    pub world: String,
    pub created_world: bool,
    pub steps_applied: usize,
    /// Per step, in order (the first 100).
    pub steps: Vec<SceneStepResult>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
    /// Journal entries written: this many `undo` calls take the voxels
    /// back (or history_revert_to the entry before the first).
    pub journal_entries: Vec<u64>,
    /// Entities placed (entity_delete removes one; undo does not).
    pub entity_ids: Vec<u32>,
    /// Box (metres) of every voxel the scene may have changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_min: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_max: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneExportOptions {
    /// Write the world's voxel edits as steps too (default true). False:
    /// only world settings, lighting and entities.
    #[serde(default = "yes")]
    pub edits: bool,
    /// Most edit ops to write (default 5000, the most a scene holds).
    #[serde(default = "max_steps")]
    pub max_ops: usize,
}

fn yes() -> bool {
    true
}
fn max_steps() -> usize {
    MAX_SCENE_STEPS
}

impl Default for SceneExportOptions {
    fn default() -> Self {
        Self {
            edits: true,
            max_ops: MAX_SCENE_STEPS,
        }
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SceneExport {
    pub scene: Scene,
    pub steps: usize,
    /// Voxel ops written as steps.
    pub edit_ops: usize,
    pub entities: usize,
    /// Voxel ops in effect that could not be written as steps.
    pub skipped_ops: usize,
    /// What was left out and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SceneInfo {
    pub name: String,
    pub description: String,
    pub steps: usize,
    /// Steps per op.
    pub ops: BTreeMap<String, usize>,
    /// Generator of the world it creates, when it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    /// "json" or "toml".
    pub file: String,
}

impl SceneInfo {
    fn of(name: &str, s: &Scene, file: &str) -> Self {
        Self {
            name: name.into(),
            description: s.description.clone(),
            steps: s.steps.len(),
            ops: op_counts(s),
            generator: s.world.as_ref().map(|w| w.generator.clone()),
            file: file.into(),
        }
    }
}

fn op_counts(s: &Scene) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for st in &s.steps {
        let op = st.get("op").and_then(Value::as_str).unwrap_or("?");
        *m.entry(op.to_string()).or_insert(0) += 1;
    }
    m
}

// ------------------------------------------------------------------ steps

#[derive(Clone, Debug)]
enum StepKind {
    Edit(EditOp),
    Entity(EntityPlace),
    Lighting(Box<Lighting>),
    Material(MaterialSpec),
    Require(Require),
}

#[derive(Clone, Debug)]
struct Step {
    id: Option<String>,
    op: String,
    on_ground: bool,
    kind: StepKind,
}

fn problem(step: usize, id: &Option<String>, field: String, message: impl Into<String>) -> SceneProblem {
    SceneProblem {
        severity: "error".into(),
        step: Some(step),
        id: id.clone(),
        field,
        message: message.into(),
        hint: None,
    }
}

impl SceneProblem {
    fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }

    fn warning(mut self) -> Self {
        self.severity = "warning".into();
        self
    }

    fn top(field: &str, message: impl Into<String>) -> Self {
        Self {
            severity: "error".into(),
            step: None,
            id: None,
            field: field.into(),
            message: message.into(),
            hint: None,
        }
    }

    /// One line for an error message: "step 3 (id 'house'), steps[3].x: ...".
    fn line(&self) -> String {
        let at = match (&self.step, &self.id) {
            (Some(i), Some(id)) => format!("step {i} (id '{id}'): "),
            (Some(i), None) => format!("step {i}: "),
            _ => String::new(),
        };
        format!("{at}{}", self.message)
    }
}

/// An error of a command run for step `i`, as a scene problem. The
/// command's field path is put under `steps[i]`.
fn from_api(i: usize, id: &Option<String>, e: ApiError) -> SceneProblem {
    let at = format!("steps[{i}]");
    let field = match e.field {
        Some(f) if f.starts_with(&at) => f,
        Some(f) => format!("{at}.{f}"),
        None => at,
    };
    SceneProblem {
        severity: "error".into(),
        step: Some(i),
        id: id.clone(),
        field,
        message: e.message,
        hint: e.hint,
    }
}

fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Where a serde message points, when it names a key of the step itself.
fn serde_field(at: &str, obj: &Map<String, Value>, msg: &str) -> String {
    if let Some(rest) = msg.strip_prefix("unknown field `")
        && let Some(name) = rest.split('`').next()
        && obj.contains_key(name)
    {
        return format!("{at}.{name}");
    }
    if let Some(rest) = msg.strip_prefix("missing field `")
        && let Some(name) = rest.split('`').next()
        && !obj.values().any(|v| v.is_object())
    {
        return format!("{at}.{name}");
    }
    at.to_string()
}

// A problem is a handful of strings; it is built once per bad step.
#[allow(clippy::result_large_err)]
fn parse_step(i: usize, v: &Value) -> Result<Step, SceneProblem> {
    let at = format!("steps[{i}]");
    let Some(obj) = v.as_object() else {
        return Err(problem(i, &None, at, "a step must be an object")
            .hint("for example {\"op\": \"fill\", \"shape\": {...}, \"material\": \"rock\"}"));
    };
    let mut m = obj.clone();
    let id = match m.remove("id") {
        None => None,
        Some(Value::String(s)) if id_ok(&s) => Some(s),
        Some(other) => {
            return Err(problem(
                i,
                &None,
                format!("{at}.id"),
                format!("id {other} is not allowed: use 1 to 64 characters of a-z, 0-9, '_' or '-'"),
            ));
        }
    };
    let on_ground = match m.remove("on_ground") {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(_) => return Err(problem(i, &id, format!("{at}.on_ground"), "on_ground must be true or false")),
    };
    let all_ops = || format!("ops: {}, {}", EDIT_OPS.join(", "), SCENE_OPS.join(", "));
    let op = match m.get("op") {
        Some(Value::String(s)) => s.clone(),
        _ => return Err(problem(i, &id, format!("{at}.op"), "the step has no \"op\"").hint(all_ops())),
    };
    let bad = |e: serde_json::Error, hint: &str| {
        let msg = e.to_string();
        problem(i, &id, serde_field(&at, obj, &msg), msg).hint(hint)
    };
    const ENTITY_HINT: &str =
        "fields: kind, name, pos [x, y, z], yaw, model, size [x, y, z], script, rig, props (as entity_place), plus id and on_ground";
    let kind = match op.as_str() {
        "entity" | "spawn" | "trigger" => {
            m.remove("op");
            if op != "entity" {
                match m.get("kind") {
                    None => {
                        m.insert("kind".into(), Value::String(op.clone()));
                    }
                    Some(Value::String(k)) if *k == op => {}
                    Some(_) => {
                        return Err(
                            problem(i, &id, format!("{at}.kind"), format!("a \"{op}\" step is always of kind \"{op}\""))
                                .hint("leave kind out, or use op \"entity\" for other kinds"),
                        );
                    }
                }
            }
            StepKind::Entity(serde_json::from_value(Value::Object(m)).map_err(|e| bad(e, ENTITY_HINT))?)
        }
        "lighting" => {
            m.remove("op");
            StepKind::Lighting(Box::new(
                serde_json::from_value(Value::Object(m)).map_err(|e| bad(e, "the fields of lighting_set, such as time, fog_m, ambient"))?,
            ))
        }
        "material" => {
            m.remove("op");
            StepKind::Material(serde_json::from_value(Value::Object(m)).map_err(|e| {
                bad(
                    e,
                    "fields: name, color \"#rrggbb\", roughness, emission, metal, variation, description",
                )
            })?)
        }
        "require" => {
            m.remove("op");
            StepKind::Require(serde_json::from_value(Value::Object(m)).map_err(|e| {
                bad(
                    e,
                    "fields: scripts, screens, dialogues, cutscenes, effects, prefabs, graphs, materials (lists of names)",
                )
            })?)
        }
        o if EDIT_OPS.contains(&o) => StepKind::Edit(
            serde_json::from_value(Value::Object(m)).map_err(|e| bad(e, "edit steps take exactly the fields of the edit tool's ops"))?,
        ),
        other => {
            return Err(problem(i, &id, format!("{at}.op"), format!("unknown op \"{other}\"")).hint(all_ops()));
        }
    };
    if on_ground && !matches!(kind, StepKind::Entity(_) | StepKind::Edit(EditOp::Stamp { .. })) {
        return Err(
            problem(i, &id, format!("{at}.on_ground"), format!("on_ground does not apply to \"{op}\""))
                .hint("only stamp, entity, spawn and trigger take on_ground; scatter and spline follow the ground by themselves"),
        );
    }
    Ok(Step { id, op, on_ground, kind })
}

/// Read a scene from the text of a file.
pub fn parse_text(text: &str, toml_file: bool) -> Result<Scene, String> {
    if toml_file {
        toml::from_str(text).map_err(|e| e.to_string())
    } else {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }
}

/// What a scene has defined so far while it is being checked.
struct Known {
    materials: Materials,
    entity_names: BTreeSet<String>,
    lists: BTreeMap<&'static str, BTreeSet<String>>,
}

/// What an apply has done so far, so a failure can take it back.
#[derive(Default)]
struct Done {
    seqs: Vec<u64>,
    entities: Vec<u32>,
    lighting_before: Option<Lighting>,
    bounds: Option<(DVec3, DVec3)>,
}

impl Session {
    fn scene_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("scenes"))
    }

    /// The scene's file: `<name>.json`, else `<name>.toml`.
    fn scene_file(&self, name: &str) -> ApiResult<Option<(std::path::PathBuf, bool)>> {
        voxel_project::validate_name("scene", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let dir = self.scene_dir()?;
        let json = dir.join(format!("{name}.json"));
        if json.exists() {
            return Ok(Some((json, false)));
        }
        let toml = dir.join(format!("{name}.toml"));
        Ok(toml.exists().then_some((toml, true)))
    }

    /// The project's scenes, by name.
    pub fn scene_list(&self) -> ApiResult<Vec<SceneInfo>> {
        let mut all = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(self.scene_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(file) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let (name, kind) = match (file.strip_suffix(".json"), file.strip_suffix(".toml")) {
                    (Some(n), _) => (n, "json"),
                    (_, Some(n)) => (n, "toml"),
                    _ => continue,
                };
                if kind == "toml" && all.contains_key(name) {
                    continue;
                }
                if let Ok(s) = self.scene_get(name) {
                    all.insert(name.to_string(), SceneInfo::of(name, &s, kind));
                }
            }
        }
        Ok(all.into_values().collect())
    }

    pub fn scene_get(&self, name: &str) -> ApiResult<Scene> {
        let Some((p, toml_file)) = self.scene_file(name)? else {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no scene '{name}'"))
                .with_field("name")
                .with_hint("scene_list shows them"));
        };
        let text = std::fs::read_to_string(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
        parse_text(&text, toml_file).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))
    }

    /// Save a scene as `assets/scenes/<name>.json`. Its steps must be well
    /// formed; names it refers to may not exist yet (scene_check says).
    pub fn scene_save(&self, name: &str, scene: &Scene) -> ApiResult<SceneInfo> {
        self.writable_root()?;
        voxel_project::validate_name("scene", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        scene_shape(scene)?;
        for (i, v) in scene.steps.iter().enumerate() {
            parse_step(i, v).map_err(problem_error)?;
        }
        let dir = self.scene_dir()?;
        let p = dir.join(format!("{name}.json"));
        if !p.exists() && self.scene_list()?.len() >= MAX_SCENES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SCENES} scenes"),
            ));
        }
        let text = serde_json::to_string_pretty(scene).map_err(|e| ApiError::internal(e.to_string()))?;
        if text.len() > MAX_SCENE_BYTES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("the scene is {} bytes; the limit is {MAX_SCENE_BYTES}", text.len()),
            )
            .with_hint("split it into several scenes"));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        // A hand-written .toml of the same name would now be shadowed.
        let _ = std::fs::remove_file(dir.join(format!("{name}.toml")));
        Ok(SceneInfo::of(name, scene, "json"))
    }

    pub fn scene_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        let Some((p, _)) = self.scene_file(name)? else {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no scene '{name}'")).with_field("name"));
        };
        std::fs::remove_file(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))
    }

    /// Check a scene without changing anything: every step's fields, and
    /// every material, prefab, script and other name it uses. Entity names
    /// are compared with the open world's, if one is open.
    pub fn scene_check(&self, scene: &Scene) -> ApiResult<SceneCheck> {
        self.project_root()?;
        let names = self
            .entity_list()
            .map(|l| l.into_iter().map(|e| e.name).collect())
            .unwrap_or_default();
        let (_, problems) = self.scene_problems(scene, None, names, true);
        Ok(check_report(scene, problems))
    }

    /// Parse and check the steps in `only` (None: all). Returns the parsed
    /// steps (None where a step does not parse) and every problem.
    fn scene_problems(
        &self,
        scene: &Scene,
        only: Option<&BTreeSet<usize>>,
        entity_names: BTreeSet<String>,
        check_world: bool,
    ) -> (Vec<Option<Step>>, Vec<SceneProblem>) {
        let mut problems = Vec::new();
        if let Err(e) = scene_shape(scene) {
            problems.push(SceneProblem {
                hint: e.hint.clone(),
                ..SceneProblem::top(e.field.as_deref().unwrap_or("scene"), e.message)
            });
        }
        if check_world
            && let Some(w) = &scene.world
            && let Err(e) = crate::generators::build(&w.generator, &w.params, self.materials())
        {
            let e = e.in_field("world");
            problems.push(SceneProblem {
                hint: e.hint.clone(),
                ..SceneProblem::top(e.field.as_deref().unwrap_or("world"), e.message)
            });
        }
        let mut known = Known {
            materials: self.materials().clone(),
            entity_names,
            lists: BTreeMap::new(),
        };
        let mut ids: BTreeMap<String, usize> = BTreeMap::new();
        let mut steps = Vec::with_capacity(scene.steps.len());
        for (i, v) in scene.steps.iter().enumerate().take(MAX_SCENE_STEPS) {
            match parse_step(i, v) {
                Ok(st) => {
                    if let Some(id) = &st.id
                        && let Some(first) = ids.insert(id.clone(), i)
                    {
                        problems.push(
                            problem(
                                i,
                                &st.id,
                                format!("steps[{i}].id"),
                                format!("step {first} already has the id '{id}'"),
                            )
                            .hint("ids must be unique in a scene"),
                        );
                    }
                    if only.is_none_or(|o| o.contains(&i)) {
                        self.scene_step_check(i, &st, &mut known, &mut problems);
                    }
                    steps.push(Some(st));
                }
                Err(p) => {
                    problems.push(p);
                    steps.push(None);
                }
            }
        }
        (steps, problems)
    }

    /// Names of one kind of asset, read once per check.
    fn scene_names<'a>(&self, known: &'a mut Known, what: &'static str) -> &'a BTreeSet<String> {
        known.lists.entry(what).or_insert_with(|| {
            let v: Vec<String> = match what {
                "scripts" => self.script_list().map(|l| l.into_iter().map(|s| s.name).collect()),
                "screens" => self.ui_list().map(|l| l.into_iter().map(|s| s.name).collect()),
                "dialogues" => self.dialogue_list().map(|l| l.into_iter().map(|s| s.name).collect()),
                "cutscenes" => self.cutscene_list().map(|l| l.into_iter().map(|s| s.name).collect()),
                "effects" => self.effect_list().map(|l| l.into_iter().map(|s| s.name).collect()),
                "graphs" => self.graph_list().map(|l| l.into_iter().map(|s| s.name).collect()),
                _ => self.models.prefab_names(),
            }
            .unwrap_or_default();
            v.into_iter().collect()
        })
    }

    fn scene_step_check(&self, i: usize, st: &Step, known: &mut Known, out: &mut Vec<SceneProblem>) {
        let at = format!("steps[{i}]");
        let mut fail = |e: ApiError| out.push(from_api(i, &st.id, e));
        match &st.kind {
            StepKind::Edit(op) => match op {
                EditOp::Sculpt(s) => {
                    if let Err(e) = s.plan_points(&at) {
                        fail(e);
                    }
                    if let Some(m) = &s.material
                        && let Err(e) = known.materials.resolve(&format!("{at}.material"), m)
                    {
                        fail(e);
                    }
                }
                EditOp::Texture(t) => {
                    if let Err(e) = t.shape.to_shape(&format!("{at}.shape")) {
                        fail(e);
                    }
                    if t.materials.is_empty() {
                        fail(ApiError::invalid(format!("{at}.materials"), "needs at least one material"));
                    }
                    for (k, mix) in t.materials.iter().enumerate() {
                        if let Err(e) = known.materials.resolve(&format!("{at}.materials[{k}].material"), &mix.material) {
                            fail(e);
                        }
                    }
                    for (k, m) in t.only.iter().enumerate() {
                        if let Err(e) = known.materials.resolve(&format!("{at}.only[{k}]"), m) {
                            fail(e);
                        }
                    }
                }
                EditOp::Scatter(sc) => {
                    if sc.prefabs.is_empty() {
                        fail(ApiError::invalid(format!("{at}.prefabs"), "needs at least one prefab"));
                    }
                    for (k, p) in sc.prefabs.iter().enumerate() {
                        if let Err(e) = self.models.prefab(&p.prefab) {
                            fail(e.with_field(format!("{at}.prefabs[{k}].prefab")));
                        }
                    }
                    for (k, m) in sc.on.iter().enumerate() {
                        if let Err(e) = known.materials.resolve(&format!("{at}.on[{k}]"), m) {
                            fail(e);
                        }
                    }
                }
                EditOp::Graph(g) => {
                    if let GraphSource::Name(n) = &g.graph
                        && let Err(e) = self.graph_get(n)
                    {
                        fail(
                            e.with_field(format!("{at}.graph"))
                                .with_hint("graph_save it first (graph_list shows what exists)"),
                        );
                    }
                }
                EditOp::Spline(sp) => {
                    if !(2..=64).contains(&sp.points.len()) {
                        fail(ApiError::invalid(format!("{at}.points"), "a spline needs 2 to 64 points"));
                    }
                    for (f, m) in [("material", &sp.material), ("edge_material", &sp.edge_material)] {
                        if let Some(m) = m
                            && let Err(e) = known.materials.resolve(&format!("{at}.{f}"), m)
                        {
                            fail(e);
                        }
                    }
                }
                EditOp::FillWater(f) => {
                    if let Some(m) = &f.material
                        && let Err(e) = known.materials.resolve(&format!("{at}.material"), m)
                    {
                        fail(e);
                    }
                }
                _ => {
                    if let Err(e) = op.resolve(&at, &self.models, &known.materials) {
                        fail(e);
                    }
                }
            },
            StepKind::Entity(req) => {
                let e = entity_of(req, 1);
                if let Err(err) = self.check_entity(&e) {
                    fail(err);
                }
                if !e.name.is_empty() && !known.entity_names.insert(e.name.clone()) {
                    fail(
                        ApiError::new(ErrorCode::AlreadyExists, format!("an entity is already named '{}'", e.name))
                            .with_field("name")
                            .with_hint("entity names are unique in a world: rename it, or entity_delete the old one (was this scene applied before?)"),
                    );
                }
                if let Some(s) = &e.script
                    && !s.starts_with("kit/")
                    && !self.scene_names(known, "scripts").contains(s)
                {
                    out.push(
                        problem(i, &st.id, format!("{at}.script"), format!("the project has no script '{s}' yet"))
                            .hint("script_write it before playing; built-in behaviours are named \"kit/...\" (kit_list)")
                            .warning(),
                    );
                }
            }
            StepKind::Lighting(l) => {
                if let Err(e) = l.params() {
                    fail(e);
                }
            }
            StepKind::Material(spec) => {
                if let Err(e) = known.materials.define_full(spec) {
                    fail(e);
                }
            }
            StepKind::Require(r) => {
                let lists: [(&'static str, &str, &Vec<String>, &str); 7] = [
                    ("scripts", "script", &r.scripts, "script_write"),
                    ("screens", "screen", &r.screens, "screen_save"),
                    ("dialogues", "dialogue", &r.dialogues, "dialogue_save"),
                    ("cutscenes", "cutscene", &r.cutscenes, "cutscene_save"),
                    ("effects", "effect", &r.effects, "effect_save"),
                    (
                        "prefabs",
                        "prefab",
                        &r.prefabs,
                        "prefab_from_region, a prefab import or the workshop",
                    ),
                    ("graphs", "graph", &r.graphs, "graph_save"),
                ];
                for (list, what, names, tool) in lists {
                    for (k, n) in names.iter().enumerate() {
                        if (list == "scripts" && n.starts_with("kit/")) || self.scene_names(known, list).contains(n) {
                            continue;
                        }
                        out.push(
                            problem(i, &st.id, format!("{at}.{list}[{k}]"), format!("the project has no {what} '{n}'"))
                                .hint(format!("make it first with {tool}, then apply the scene")),
                        );
                    }
                }
                for (k, n) in r.materials.iter().enumerate() {
                    if let Err(e) = known
                        .materials
                        .resolve(&format!("{at}.materials[{k}]"), &MaterialRef::Name(n.clone()))
                    {
                        out.push(from_api(i, &st.id, e));
                    }
                }
            }
        }
    }

    /// Build a scene in a world: every selected step, in order. Voxel
    /// steps go through `edit` (consecutive ones as one undoable batch),
    /// the rest through `entity_place`, `lighting_set` and
    /// `material_define`. The scene is checked whole first; if a step
    /// still fails while running, what was already made is taken back.
    pub fn scene_apply(
        &mut self,
        author: &str,
        name: &str,
        scene: &Scene,
        opts: &SceneApplyOptions,
        cancel: &Cancel,
    ) -> ApiResult<SceneApplied> {
        self.writable_root()?;
        scene_shape(scene)?;
        let only = selection(scene, &opts.only)?;
        let mut warnings = Vec::new();

        // The world: the open one, a named one, or a new one.
        let target_exists = match &opts.world {
            Some(w) => {
                voxel_project::validate_name("world", w).map_err(|e| ApiError::from(e).with_field("world"))?;
                self.world_list()?.iter().any(|x| x.name == *w)
            }
            None => {
                self.world_name()
                    .map_err(|e| e.with_hint("pass `world` (it is created if new), or world_open one first"))?;
                true
            }
        };
        if let Some(w) = &opts.world
            && target_exists
            && self.world_name().ok().as_deref() != Some(w)
        {
            self.world_open(w)?;
        }
        let names: BTreeSet<String> = if target_exists {
            self.entity_list()?.into_iter().map(|e| e.name).collect()
        } else {
            BTreeSet::new()
        };
        let (steps, problems) = self.scene_problems(scene, only.as_ref(), names, !target_exists);
        let errors: Vec<&SceneProblem> = problems.iter().filter(|p| p.severity == "error").collect();
        if let Some(first) = errors.first() {
            let mut e = ApiError::invalid(
                first.field.clone(),
                format!(
                    "the scene has {} error{}; nothing was changed. First: {}",
                    errors.len(),
                    if errors.len() == 1 { "" } else { "s" },
                    first.line()
                ),
            );
            e.hint = Some(match &first.hint {
                Some(h) => format!("{h}. scene_check lists every problem"),
                None => "scene_check lists every problem".into(),
            });
            return Err(e);
        }
        warnings.extend(problems.iter().map(SceneProblem::line));
        if !target_exists {
            let w = opts.world.as_deref().expect("a missing world was named");
            let cfg = scene.world.clone().unwrap_or(SceneWorld {
                generator: flat(),
                params: Value::Null,
                seed: 1,
                description: String::new(),
            });
            let description = if cfg.description.is_empty() {
                scene.description.clone()
            } else {
                cfg.description
            };
            let description: String = description.chars().take(crate::limits::MAX_DESCRIPTION).collect();
            self.world_create(w, &cfg.generator, &cfg.params, cfg.seed, &description, false)
                .map_err(|e| e.in_field("world"))?;
        } else if scene.world.is_some() && opts.world.is_some() {
            warnings.push("the world already exists: the scene's `world` settings were not used".into());
        }
        let world = self.world_name()?;

        let label: String = format!("scene {name}").chars().take(crate::limits::MAX_LABEL).collect();
        let mut results: Vec<SceneStepResult> = Vec::new();
        let mut done = Done::default();
        let mut pending: Vec<(usize, usize, EditOp)> = Vec::new();
        let mut run = |s: &mut Session| -> ApiResult<()> {
            for (i, st) in steps.iter().enumerate() {
                let Some(st) = st else { continue };
                if only.as_ref().is_some_and(|o| !o.contains(&i)) {
                    continue;
                }
                cancel.check()?;
                let slot = results.len();
                results.push(SceneStepResult {
                    step: i,
                    id: st.id.clone(),
                    op: st.op.clone(),
                    seq: None,
                    entity: None,
                    pos: None,
                });
                let step_err = |e: ApiError| step_error(i, &st.id, e);
                match &st.kind {
                    StepKind::Edit(op) => {
                        let mut op = op.clone();
                        if st.on_ground
                            && let EditOp::Stamp { at, .. } = &mut op
                        {
                            s.scene_flush(author, &label, &mut pending, &mut results, &mut done)?;
                            at[1] += s.scene_ground(at[0], at[2], cancel).map_err(|e| step_err(e.with_field("at")))?;
                            results[slot].pos = Some(*at);
                        }
                        pending.push((i, slot, op));
                        if pending.len() == MAX_OPS_PER_BATCH {
                            s.scene_flush(author, &label, &mut pending, &mut results, &mut done)?;
                        }
                    }
                    StepKind::Entity(req) => {
                        let mut req = req.clone();
                        if st.on_ground {
                            s.scene_flush(author, &label, &mut pending, &mut results, &mut done)?;
                            req.pos[1] += s
                                .scene_ground(req.pos[0], req.pos[2], cancel)
                                .map_err(|e| step_err(e.with_field("pos")))?;
                        }
                        let e = s.entity_place(&req).map_err(step_err)?;
                        done.entities.push(e.id);
                        results[slot].entity = Some(e.id);
                        results[slot].pos = Some(e.pos);
                    }
                    StepKind::Lighting(l) => {
                        let before = s.lighting()?;
                        s.lighting_set(l).map_err(step_err)?;
                        done.lighting_before.get_or_insert(before);
                    }
                    StepKind::Material(spec) => {
                        s.material_define_full(spec).map_err(step_err)?;
                    }
                    StepKind::Require(_) => {}
                }
            }
            s.scene_flush(author, &label, &mut pending, &mut results, &mut done)
        };
        if let Err(mut e) = run(self) {
            let undone = self.scene_rollback(author, &done);
            e.message = format!("{} ({undone})", e.message);
            return Err(e);
        }
        let more = results.len().saturating_sub(MAX_LISTED);
        let steps_applied = results.len();
        results.truncate(MAX_LISTED);
        Ok(SceneApplied {
            scene: name.into(),
            world,
            created_world: !target_exists,
            steps_applied,
            steps: results,
            more,
            journal_entries: done.seqs,
            entity_ids: done.entities,
            changed_min: done.bounds.map(|b| b.0.to_array()),
            changed_max: done.bounds.map(|b| b.1.to_array()),
            warnings,
        })
    }

    /// Exact ground height at (x, z) for an `on_ground` step.
    fn scene_ground(&self, x: f64, z: f64, cancel: &Cancel) -> ApiResult<f64> {
        self.ground_height(&[[x, z]], cancel)?[0].height.ok_or_else(|| {
            ApiError::precondition(format!("on_ground: there is no ground under [{x}, {z}]"))
                .with_hint("build the ground in an earlier step, or leave on_ground out and give the height yourself")
        })
    }

    /// Commit the voxel steps collected so far as one edit batch.
    fn scene_flush(
        &mut self,
        author: &str,
        label: &str,
        pending: &mut Vec<(usize, usize, EditOp)>,
        results: &mut [SceneStepResult],
        done: &mut Done,
    ) -> ApiResult<()> {
        if pending.is_empty() {
            return Ok(());
        }
        let ops: Vec<EditOp> = pending.iter().map(|p| p.2.clone()).collect();
        match self.edit(author, &ops, Some(label)) {
            Ok(r) => {
                for (_, slot, _) in pending.drain(..) {
                    results[slot].seq = Some(r.seq);
                }
                done.seqs.push(r.seq);
                let b = (DVec3::from_array(r.changed_min), DVec3::from_array(r.changed_max));
                done.bounds = Some(match done.bounds {
                    Some((lo, hi)) => (lo.min(b.0), hi.max(b.1)),
                    None => b,
                });
                Ok(())
            }
            Err(mut e) => {
                // "ops[2].shape.radius" is about the third pending step.
                let hit = e.field.as_deref().and_then(|f| {
                    let rest = f.strip_prefix("ops[")?;
                    let (k, tail) = rest.split_once(']')?;
                    Some((k.parse::<usize>().ok()?, tail.trim_start_matches('.').to_string()))
                });
                let ids = |i: usize| results.iter().find(|r| r.step == i).and_then(|r| r.id.clone());
                let out = match hit {
                    Some((k, tail)) if k < pending.len() => {
                        let i = pending[k].0;
                        e.field = (!tail.is_empty()).then_some(tail);
                        step_error(i, &ids(i), e)
                    }
                    _ => {
                        let (a, b) = (pending[0].0, pending[pending.len() - 1].0);
                        e.message = format!("steps {a} to {b}: {}", e.message);
                        e.field = Some(format!("steps[{a}]"));
                        e
                    }
                };
                pending.clear();
                Err(out)
            }
        }
    }

    /// Take back what a failed apply made. Returns what was done, for the
    /// error message.
    fn scene_rollback(&mut self, author: &str, done: &Done) -> String {
        let mut left = Vec::new();
        for seq in done.seqs.iter().rev() {
            if self.undo(author).is_err() {
                left.push(format!("journal entry {seq}"));
            }
        }
        for id in &done.entities {
            if self.entity_delete(*id).is_err() {
                left.push(format!("entity {id}"));
            }
        }
        if let Some(l) = &done.lighting_before
            && self.lighting_set(l).is_err()
        {
            left.push("the lighting".into());
        }
        if left.is_empty() {
            "the steps before it were undone; the world is as it was".into()
        } else {
            format!("could not take back: {}", left.join(", "))
        }
    }

    /// Write the open world as a scene: its settings, the project
    /// materials its edits use, every voxel edit in effect that can be
    /// written as an op (shapes, and stamps of prefabs the project still
    /// has), the lighting and the entities.
    pub fn scene_export(&self, opts: &SceneExportOptions) -> ApiResult<SceneExport> {
        let w = self.world()?;
        let mut notes = Vec::new();
        let mut steps: Vec<Value> = Vec::new();

        // Prefabs by the hash of their voxels, to name stamps again.
        let mut by_hash: BTreeMap<String, String> = BTreeMap::new();
        for n in self.models.prefab_names()? {
            if let Ok(p) = self.models.prefab(&n) {
                by_hash.entry(p.model).or_insert(n);
            }
        }
        let name_of = |id: u16| match self.materials().name_of(id) {
            Some(n) => MaterialRef::Name(n),
            None => MaterialRef::Id(id),
        };
        let mut used_materials: BTreeSet<u16> = BTreeSet::new();
        let mut used_prefabs: BTreeSet<String> = BTreeSet::new();
        let mut edit_steps = Vec::new();
        let (mut blocks, mut over) = (0usize, 0usize);
        if opts.edits {
            let limit = opts.max_ops.min(MAX_SCENE_STEPS);
            for op in w.history.active_ops() {
                let e = match op {
                    StoredOp::Carve { shape } => EditOp::Carve { shape: shape.clone() },
                    StoredOp::Fill { shape, material } => {
                        used_materials.insert(*material);
                        EditOp::Fill {
                            shape: shape.clone(),
                            material: name_of(*material),
                        }
                    }
                    StoredOp::Paint { shape, material } => {
                        used_materials.insert(*material);
                        EditOp::Paint {
                            shape: shape.clone(),
                            material: name_of(*material),
                        }
                    }
                    StoredOp::Replace { shape, from, to } => {
                        used_materials.extend([*from, *to]);
                        EditOp::Replace {
                            shape: shape.clone(),
                            from: name_of(*from),
                            to: name_of(*to),
                        }
                    }
                    StoredOp::Stamp {
                        model,
                        origin,
                        turns,
                        mirror,
                        carve_air,
                    } => {
                        let Some(prefab) = by_hash.get(model) else {
                            blocks += 1;
                            continue;
                        };
                        used_prefabs.insert(prefab.clone());
                        EditOp::Stamp {
                            prefab: prefab.clone(),
                            at: origin.map(|c| c as f64 * VOXEL),
                            rotation: *turns as u16 * 90,
                            mirror: *mirror,
                            carve_air: *carve_air,
                            anchor: Anchor::MinCorner,
                        }
                    }
                };
                if edit_steps.len() >= limit {
                    over += 1;
                    continue;
                }
                edit_steps.push(to_value(&e));
            }
        }
        if blocks > 0 {
            notes.push(format!(
                "{blocks} voxel blocks were left out: sculpted, textured, graph and spline ground, compacted worlds and copies of prefabs that were since changed or deleted are stored as raw voxels, which a scene cannot say. Applied elsewhere, this scene gives the same props and shapes on plainer ground"
            ));
        }
        if over > 0 {
            notes.push(format!(
                "{over} more edit ops did not fit ({} is the most written); the scene is incomplete",
                opts.max_ops.min(MAX_SCENE_STEPS)
            ));
        }
        if !opts.edits && w.history.active_op_count() > 0 {
            notes.push(format!(
                "{} voxel edit ops were not written (edits: false)",
                w.history.active_op_count()
            ));
        }

        for m in self.materials().project() {
            if used_materials.contains(&m.id) {
                let spec = MaterialSpec {
                    surface: m.surface.clone(),
                    name: m.name.clone(),
                    color: m.color.clone(),
                    roughness: m.roughness,
                    emission: m.emission,
                    metal: m.metal,
                    variation: m.variation,
                    liquid: m.liquid,
                    transparency: m.transparency,
                    strands: m.strands.clone(),
                    description: m.description.clone(),
                };
                steps.push(with_op("material", to_value(&spec)));
            }
        }
        let entities = self.entity_list()?;
        let mut req = Require {
            prefabs: used_prefabs.into_iter().collect(),
            ..Default::default()
        };
        let have_scripts: BTreeSet<String> = self.script_list()?.into_iter().map(|s| s.name).collect();
        for e in &entities {
            if let Some(m) = &e.model
                && !req.prefabs.contains(m)
            {
                req.prefabs.push(m.clone());
            }
            // A script that is missing here stays a warning on its entity.
            if let Some(s) = &e.script
                && !s.starts_with("kit/")
                && !req.scripts.contains(s)
                && have_scripts.contains(s)
            {
                req.scripts.push(s.clone());
            }
        }
        req.prefabs.sort();
        req.scripts.sort();
        if req != Require::default() {
            steps.push(with_op("require", to_value(&req)));
        }
        let edit_ops = edit_steps.len();
        steps.extend(edit_steps);
        let light = self.lighting()?;
        if light != Lighting::default() {
            steps.push(with_op("lighting", to_value(&light)));
        }
        for e in &entities {
            let mut v = to_value(e);
            let m = v.as_object_mut().expect("an entity is an object");
            m.remove("id");
            let op = if e.kind == "spawn" || e.kind == "trigger" {
                m.remove("kind");
                e.kind.as_str()
            } else {
                "entity"
            };
            steps.push(with_op(op, v));
        }
        let scene = Scene {
            scene: SCENE_FORMAT,
            description: format!("exported from world '{}'", w.name),
            world: Some(SceneWorld {
                generator: w.config.generator.clone(),
                params: serde_json::to_value(&w.config.params).unwrap_or_default(),
                seed: w.config.seed,
                description: w.config.description.clone(),
            }),
            steps,
        };
        Ok(SceneExport {
            steps: scene.steps.len(),
            edit_ops,
            entities: entities.len(),
            skipped_ops: blocks + over,
            notes,
            scene,
        })
    }
}

fn to_value<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or_default()
}

fn with_op(op: &str, mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.insert("op".into(), Value::String(op.into()));
    }
    v
}

/// The entity a step would place (as entity_place builds it).
fn entity_of(req: &EntityPlace, id: u32) -> LevelEntity {
    LevelEntity {
        id,
        kind: req.kind.clone(),
        name: req.name.clone(),
        pos: req.pos,
        yaw: req.yaw,
        model: req.model.clone().filter(|m| !m.is_empty()),
        size: req
            .size
            .or(matches!(req.kind.as_str(), "trigger" | "platform").then_some([2.0, 2.0, 2.0])),
        script: req.script.clone().filter(|s| !s.is_empty()),
        rig: req.rig.clone().filter(|s| !s.is_empty()),
        props: req.props.clone(),
    }
}

/// Limits on the scene as a whole.
fn scene_shape(scene: &Scene) -> ApiResult<()> {
    if scene.scene == 0 || scene.scene > SCENE_FORMAT {
        return Err(
            ApiError::invalid("scene", format!("scene format {} is not known to this engine", scene.scene))
                .with_hint(format!("leave `scene` out, or use {SCENE_FORMAT}")),
        );
    }
    if scene.steps.is_empty() {
        return Err(
            ApiError::invalid("steps", "the scene has no steps").with_hint("add steps such as {\"op\": \"spawn\", \"pos\": [0, 0, 0]}")
        );
    }
    if scene.steps.len() > MAX_SCENE_STEPS {
        return Err(ApiError::new(
            ErrorCode::LimitExceeded,
            format!("{} steps; a scene holds at most {MAX_SCENE_STEPS}", scene.steps.len()),
        )
        .with_field("steps")
        .with_hint("split the level into several scenes and apply them one after another"));
    }
    Ok(())
}

/// The steps `only` names, as indices. None: all of them.
fn selection(scene: &Scene, only: &[Value]) -> ApiResult<Option<BTreeSet<usize>>> {
    if only.is_empty() {
        return Ok(None);
    }
    let mut set = BTreeSet::new();
    for (k, v) in only.iter().enumerate() {
        let field = format!("only[{k}]");
        let i = match v {
            Value::String(id) => scene
                .steps
                .iter()
                .position(|s| s.get("id").and_then(Value::as_str) == Some(id))
                .ok_or_else(|| {
                    let ids: Vec<&str> = scene
                        .steps
                        .iter()
                        .filter_map(|s| s.get("id").and_then(Value::as_str))
                        .take(40)
                        .collect();
                    ApiError::new(ErrorCode::NotFound, format!("the scene has no step with id '{id}'"))
                        .with_field(field.clone())
                        .with_hint(format!("ids: {}", ids.join(", ")))
                })?,
            Value::Number(n) => n
                .as_u64()
                .map(|n| n as usize)
                .filter(|n| *n < scene.steps.len())
                .ok_or_else(|| ApiError::invalid(field.clone(), format!("{n} is not a step index (0 to {})", scene.steps.len() - 1)))?,
            _ => return Err(ApiError::invalid(field, "give a step id (text) or index (number)")),
        };
        set.insert(i);
    }
    Ok(Some(set))
}

fn problem_error(p: SceneProblem) -> ApiError {
    let mut e = ApiError::invalid(p.field.clone(), p.line());
    e.hint = p.hint;
    e
}

/// A command's error while running step `i`, with the step named.
fn step_error(i: usize, id: &Option<String>, e: ApiError) -> ApiError {
    let code = e.code;
    let p = from_api(i, id, e);
    let mut out = ApiError::new(code, p.line()).with_field(p.field.clone());
    out.hint = p.hint;
    out
}

fn check_report(scene: &Scene, mut problems: Vec<SceneProblem>) -> SceneCheck {
    let errors = problems.iter().filter(|p| p.severity == "error").count();
    let warnings = problems.len() - errors;
    // Errors first, each group in step order.
    problems.sort_by_key(|p| p.severity != "error");
    let more = problems.len().saturating_sub(MAX_LISTED);
    problems.truncate(MAX_LISTED);
    SceneCheck {
        ok: errors == 0,
        steps: scene.steps.len(),
        ops: op_counts(scene),
        errors,
        warnings,
        problems,
        more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn steps_parse_with_field_paths() {
        let ok = |v| parse_step(0, &v).unwrap();
        let st = ok(json!({"id": "wall", "op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "rock"}));
        assert!(matches!(st.kind, StepKind::Edit(EditOp::Fill { .. })) && st.id.as_deref() == Some("wall"));
        let st = ok(json!({"op": "spawn", "pos": [0, 0, 0], "on_ground": true}));
        assert!(st.on_ground && matches!(&st.kind, StepKind::Entity(e) if e.kind == "spawn"));
        assert!(matches!(ok(json!({"op": "lighting", "time": 18})).kind, StepKind::Lighting(_)));
        assert!(matches!(
            ok(json!({"op": "require", "scripts": ["door"]})).kind,
            StepKind::Require(_)
        ));

        let bad = |v| parse_step(4, &v).unwrap_err();
        let p = bad(json!({"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "colour": "red"}));
        assert_eq!(p.field, "steps[4].colour");
        assert_eq!((p.step, p.severity.as_str()), (Some(4), "error"));
        let p = bad(json!({"op": "entity", "pos": [0, 0, 0]}));
        assert_eq!(p.field, "steps[4].kind", "{p:?}");
        let p = bad(json!({"op": "teleport"}));
        assert!(p.field == "steps[4].op" && p.hint.unwrap().contains("spawn"));
        assert_eq!(bad(json!({"shape": 1})).field, "steps[4].op");
        assert_eq!(bad(json!("fill")).field, "steps[4]");
        assert_eq!(bad(json!({"op": "spawn", "kind": "coin", "pos": [0, 0, 0]})).field, "steps[4].kind");
        assert_eq!(bad(json!({"op": "spawn", "id": "Bad Id", "pos": [0, 0, 0]})).field, "steps[4].id");
        let p = bad(json!({"op": "fill", "on_ground": true, "shape": {"kind": "sphere", "center": [0, 0, 0], "radius": 1}, "material": 3}));
        assert_eq!(p.field, "steps[4].on_ground");
    }

    #[test]
    fn a_scene_reads_from_json_and_toml() {
        let j = parse_text(r#"{"steps": [{"op": "spawn", "pos": [1, 0, 2]}]}"#, false).unwrap();
        let t = parse_text(
            r#"
description = "by hand"
[world]
generator = "terrain"
[[steps]]
op = "spawn"
pos = [1, 0, 2]
[[steps]]
op = "entity"
kind = "coin"
pos = [3.5, 1, 2]
props = { value = 5 }
"#,
            true,
        )
        .unwrap();
        assert_eq!(j.scene, SCENE_FORMAT);
        assert_eq!(t.steps[0], j.steps[0]);
        assert_eq!(t.world.as_ref().unwrap().generator, "terrain");
        assert!(parse_step(1, &t.steps[1]).is_ok());
        assert!(parse_text(r#"{"steps": [], "stesp": []}"#, false).is_err());
        assert!(scene_shape(&parse_text(r#"{"steps": []}"#, false).unwrap()).is_err());
    }

    #[test]
    fn only_picks_steps_by_id_or_index() {
        let s = parse_text(
            r#"{"steps": [{"op": "spawn", "pos": [0,0,0]}, {"id": "b", "op": "spawn", "pos": [1,0,0]}]}"#,
            false,
        )
        .unwrap();
        assert_eq!(selection(&s, &[]).unwrap(), None);
        assert_eq!(selection(&s, &[json!("b"), json!(0)]).unwrap(), Some([0, 1].into()));
        assert_eq!(selection(&s, &[json!("zz")]).unwrap_err().field.as_deref(), Some("only[0]"));
        assert!(selection(&s, &[json!(2)]).is_err());
    }
}
