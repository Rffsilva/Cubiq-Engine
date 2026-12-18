//! Orienting and whole levels over MCP: `world_summary` (the open world
//! as one JSON summary) and scenes (a level as a document of steps that
//! is checked, applied, exported and saved in the project).

use std::time::Duration;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use voxel_api::session::describe::{DescribeArgs, Problem, WorldDescription};
use voxel_api::session::scene::{
    Scene, SceneApplied, SceneApplyOptions, SceneCheck, SceneExport, SceneExportOptions, SceneInfo, SceneProblem,
};
use voxel_api::{ApiError, ApiResult, Session};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Describing probes the ground and applying bakes brushes: both can take
/// a while on big areas.
const SCENE_TIMEOUT: Duration = Duration::from_secs(300);
/// Most problems world_summary lists (as the session's own cap).
const MAX_PROBLEMS: usize = 30;

#[derive(Debug, Serialize, JsonSchema)]
pub struct SceneList {
    pub scenes: Vec<SceneInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SceneFile {
    pub name: String,
    pub scene: Scene,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneSaveArgs {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    pub scene: Scene,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SceneSaved {
    pub scene: SceneInfo,
    /// What scene_check says about it (it is saved either way, as long as
    /// every step is well formed).
    pub check: SceneCheck,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SceneDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneCheckArgs {
    /// A saved scene's name...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a scene to check without saving.
    #[serde(default)]
    pub scene: Option<Scene>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneApplyArgs {
    /// A saved scene's name...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or the scene itself.
    #[serde(default)]
    pub scene: Option<Scene>,
    /// World to build in: opened, or created from the scene's `world`
    /// settings when the project has none of that name. Left out: the
    /// open world.
    #[serde(default)]
    pub world: Option<String>,
    /// Apply only these steps: ids ("house") or indices (3), still in the
    /// scene's order. Left out: every step.
    #[serde(default)]
    pub only: Vec<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SceneExportArgs {
    /// Also save the scene in the project under this name.
    #[serde(default)]
    pub save_as: Option<String>,
    /// Write the world's voxel edits as steps too (default true). False:
    /// only world settings, lighting and entities.
    #[serde(default = "yes")]
    pub edits: bool,
    /// Most edit ops to write (default and most: 5000).
    #[serde(default)]
    pub max_ops: Option<usize>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SceneExported {
    #[serde(flatten)]
    pub export: SceneExport,
    /// The file it was saved to, with save_as.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<String>,
}

fn pick(s: &Session, name: Option<String>, scene: Option<Scene>) -> ApiResult<(String, Scene)> {
    match (name, scene) {
        (Some(n), None) => Ok((n.clone(), s.scene_get(&n)?)),
        (name, Some(sc)) => Ok((name.unwrap_or_else(|| "inline".into()), sc)),
        (None, None) => {
            Err(ApiError::invalid("name", "give a saved scene's name, or a scene object").with_hint("scene_list shows the saved scenes"))
        }
    }
}

/// What only this crate knows: which built-in kit behaviours exist.
fn kit_problems(s: &Session, scene: &Scene) -> Vec<SceneProblem> {
    let mut out = Vec::new();
    for (i, st) in scene.steps.iter().enumerate() {
        if let Some(name) = st.get("script").and_then(Value::as_str)
            && name.starts_with(voxel_script::kit::PREFIX)
            && voxel_script::kit::source(name).is_none()
            && s.script_read(name).is_err()
        {
            out.push(SceneProblem {
                severity: "error".into(),
                step: Some(i),
                id: st.get("id").and_then(Value::as_str).map(str::to_string),
                field: format!("steps[{i}].script"),
                message: format!("there is no built-in behaviour '{name}'"),
                hint: Some("kit_list shows the built-in behaviours".into()),
            });
        }
    }
    out
}

/// The session's check plus the kit's.
fn check(s: &Session, scene: &Scene) -> ApiResult<SceneCheck> {
    let mut c = s.scene_check(scene)?;
    let kit = kit_problems(s, scene);
    c.errors += kit.len();
    c.ok = c.errors == 0;
    // Errors are listed before warnings.
    let at = c.problems.iter().position(|p| p.severity != "error").unwrap_or(c.problems.len());
    c.problems.splice(at..at, kit);
    Ok(c)
}

#[tool_router(router = scene_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The open world as a grid summary that goes with scenes (world_describe is the usual first look). Gives the natural ground (generator, in words), the box around everything edited, the ground's height range, a coarse grid of the area (per cell: ground min/max, most common surface material, how many edit ops, prefab copies and entities are in it), the prefabs placed (name, count, first positions), entities by kind (spawns and triggers first; id, name, pos, model, script, props), the project's scripts, screens, dialogues, cutscenes, effects, scenes, prefabs, graphs and materials by name, the lighting, open owner pins, journal size, and `problems`: script errors (as script_check), entities inside the ground or hanging in the air, spawns players would drop from, prefabs that no longer exist, a world without a spawn. Lists are capped and say how many they left out (`more`). detail 0: totals only; 1 (default): up to 100 grid cells of 32 m and 6 entities per kind; 2: up to 400 cells of 16 m and 25 per kind. `box` {\"min\": [x, z], \"max\": [x, z]} describes one part closer. Cells grow (64, 128 m...) when the area is large. Roads, rivers and sculpting are plain voxels once applied: they show in the grid, not as objects. Follow up with render_map for a picture and entity_list, region_stats or ground_height for exact values.",
        annotations(read_only_hint = true)
    )]
    async fn world_summary(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<DescribeArgs>,
    ) -> Result<Json<WorldDescription>, ToolError> {
        self.run(ct, SCENE_TIMEOUT, move |s, cancel, _| {
            let mut d = s.world_summary(&a, cancel)?;
            if let Ok((_, problems)) = crate::script_tools::script_problems(s) {
                for p in problems {
                    if d.problems.len() >= MAX_PROBLEMS {
                        d.problems_more += 1;
                        continue;
                    }
                    let line = p.line.map(|l| format!(" line {l}")).unwrap_or_default();
                    d.problems.push(Problem {
                        kind: "script".into(),
                        message: format!("script '{}'{line} ({}): {}", p.script, p.severity, p.message),
                        entity: None,
                        pos: None,
                    });
                }
            }
            Ok(d)
        })
        .await
    }

    #[tool(
        description = "The project's saved scenes (assets/scenes/<name>.json; hand-written .toml files with the same fields are read too): name, description, number of steps per op.",
        annotations(read_only_hint = true)
    )]
    async fn scene_list(&self, ct: CancellationToken) -> Result<Json<SceneList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(SceneList { scenes: s.scene_list()? }))
            .await
    }

    #[tool(
        description = "One saved scene (assets/scenes/<name>.json), to read or change.",
        annotations(read_only_hint = true)
    )]
    async fn scene_get(&self, ct: CancellationToken, Parameters(a): Parameters<SceneName>) -> Result<Json<SceneFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(SceneFile {
                scene: s.scene_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a scene: a whole level written as one document of steps, applied in order by scene_apply. {\"description\": \"...\", \"world\": {\"generator\": \"flat\", \"params\": {\"height\": 0}, \"seed\": 1} (optional; used only when scene_apply creates the world), \"steps\": [...]}. Every step is a flat object with \"op\" and that op's fields, plus an optional \"id\" (a-z, 0-9, '_', '-') that names it in errors, results and scene_apply's `only`. Metres everywhere, y up. Voxel steps are exactly the ops of the edit tool: fill, carve, paint, replace (with \"shape\": box {min, max}, sphere {center, radius}, cylinder {base, height, radius}, capsule {a, b, radius}), texture, scatter, sculpt, graph, spline, stamp. Scene steps: \"entity\" {kind, name, pos, yaw, model, size, script, rig, props} (as entity_place), \"spawn\" and \"trigger\" (the same, with that kind), \"lighting\" (the fields of lighting_set; replaces the world's light), \"material\" (the fields of material_define; define a material before the steps that use it), \"require\" {scripts, screens, dialogues, cutscenes, effects, prefabs, graphs, materials}: names the level needs, checked before anything is built. On hills, give stamp, entity, spawn and trigger steps \"on_ground\": true: the y of `at` / `pos` is then a height above the ground found there when the step runs (0 = standing on it). Defaults are the ops' own (rotation 0, yaw 0, trigger size [2, 2, 2]). Example: {\"name\": \"hut\", \"scene\": {\"description\": \"a hut with a path\", \"world\": {\"generator\": \"flat\"}, \"steps\": [{\"id\": \"walls\", \"op\": \"fill\", \"shape\": {\"kind\": \"box\", \"min\": [-3, 0, 8], \"max\": [3, 3, 14]}, \"material\": \"brick_red\"}, {\"id\": \"room\", \"op\": \"carve\", \"shape\": {\"kind\": \"box\", \"min\": [-2.5, 0, 8.5], \"max\": [2.5, 2.5, 13.5]}}, {\"id\": \"door\", \"op\": \"carve\", \"shape\": {\"kind\": \"box\", \"min\": [-0.5, 0, 7.9], \"max\": [0.5, 2.1, 8.6]}}, {\"id\": \"path\", \"op\": \"spline\", \"kind\": \"path\", \"points\": [[0, 0, -12], [2, 0, -2], [0, 0, 7]]}, {\"op\": \"lighting\", \"time\": 18}, {\"id\": \"start\", \"op\": \"spawn\", \"pos\": [0, 0, -12], \"yaw\": 90, \"on_ground\": true}, {\"id\": \"home\", \"op\": \"trigger\", \"name\": \"home\", \"pos\": [0, 0, 11], \"size\": [5, 2.5, 5]}, {\"op\": \"entity\", \"kind\": \"coin\", \"pos\": [2, 0.5, -2], \"on_ground\": true, \"script\": \"kit/pickup\", \"props\": {\"value\": 5}}]}}. Saved when every step is well formed; the answer includes scene_check's report (missing prefabs, materials and so on).",
        annotations(idempotent_hint = true)
    )]
    async fn scene_save(&self, ct: CancellationToken, Parameters(a): Parameters<SceneSaveArgs>) -> Result<Json<SceneSaved>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let scene = s.scene_save(&a.name, &a.scene)?;
            Ok(SceneSaved {
                scene,
                check: check(s, &a.scene)?,
            })
        })
        .await
    }

    #[tool(
        description = "Delete a saved scene (worlds built from it are not touched).",
        annotations(destructive_hint = true)
    )]
    async fn scene_delete(&self, ct: CancellationToken, Parameters(a): Parameters<SceneName>) -> Result<Json<SceneDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.scene_delete(&a.name)?;
            Ok(SceneDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Check a scene (a saved name, or a scene object; see scene_save for the format) without changing anything. Lists every problem at once, each with the step's index and id, the field at fault (\"steps[3].shape.radius\") and a hint: malformed steps, unknown ops or fields, sizes out of range, materials, prefabs, graphs and required assets that do not exist, entity names used twice or already in the open world, duplicate ids. Errors stop scene_apply; warnings (a script not written yet) do not. Ground-dependent steps (scatter, spline, sculpt, on_ground) are fully checked only when applied.",
        annotations(read_only_hint = true)
    )]
    async fn scene_check(&self, ct: CancellationToken, Parameters(a): Parameters<SceneCheckArgs>) -> Result<Json<SceneCheck>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let (_, scene) = pick(s, a.name, a.scene)?;
            check(s, &scene)
        })
        .await
    }

    #[tool(
        description = "Build a scene (a saved name, or a scene object; see scene_save for the format) in a world, step by step in order. `world`: opened if it exists, created from the scene's `world` settings if not (default flat ground at y = 0); left out: the open world. `only`: apply just these steps (ids or indices). The whole scene is checked first and nothing changes if it has errors. Steps run through the normal commands: consecutive voxel steps are one `edit` batch (one journal entry, labelled \"scene <name>\"), entities are placed with entity_place, light with lighting_set. Returns per step what it made (journal entry, entity id, final position). To take a scene back: `undo` once per entry in journal_entries, and entity_delete the entity_ids. If a step fails while running (no ground under an on_ground step, say), the steps before it are undone and the error names the step. Applying the same scene twice repeats its edits and is refused when its named entities already exist.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn scene_apply(&self, ct: CancellationToken, Parameters(a): Parameters<SceneApplyArgs>) -> Result<Json<SceneApplied>, ToolError> {
        self.run(ct, SCENE_TIMEOUT, move |s, cancel, author| {
            let (name, scene) = pick(s, a.name, a.scene)?;
            if let Some(p) = kit_problems(s, &scene).into_iter().next() {
                let step = p.step.unwrap_or(0);
                return Err(
                    ApiError::invalid(p.field, format!("step {step}: {}; nothing was changed", p.message))
                        .with_hint("kit_list shows the built-in behaviours"),
                );
            }
            s.scene_apply(
                author,
                &name,
                &scene,
                &SceneApplyOptions {
                    world: a.world,
                    only: a.only,
                },
                cancel,
            )
        })
        .await
    }

    #[tool(
        description = "Write the open world as a scene document: its generator settings, the project materials its edits use, every voxel edit in effect that can be said as an op (fill, carve, paint, replace, and stamps of prefabs the project still has, scattered ones included), the lighting and every entity. scene_apply of the result into a new world rebuilds the same level, so a world can be read, changed as JSON and built again. Not written (counted in skipped_ops, explained in notes): sculpted, textured, graph and spline ground and compacted worlds, which are stored as raw voxels. `save_as` also saves it in the project; `edits: false` leaves the voxels out.",
        annotations(read_only_hint = false, idempotent_hint = true)
    )]
    async fn scene_export(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SceneExportArgs>,
    ) -> Result<Json<SceneExported>, ToolError> {
        self.run(ct, SCENE_TIMEOUT, move |s, _, _| {
            let mut opts = SceneExportOptions {
                edits: a.edits,
                ..Default::default()
            };
            if let Some(n) = a.max_ops {
                opts.max_ops = n;
            }
            let export = s.scene_export(&opts)?;
            let saved = match &a.save_as {
                Some(name) => {
                    s.scene_save(name, &export.scene).map_err(|e| e.in_field("save_as"))?;
                    Some(format!("assets/scenes/{name}.json"))
                }
                None => None,
            };
            Ok(SceneExported { export, saved })
        })
        .await
    }
}
