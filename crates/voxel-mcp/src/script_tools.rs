//! Game scripts over MCP: write, read and check the Luau scripts that make
//! a level into a game. The scripting reference explains the `game` API.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::Session;
use voxel_api::session::scripts::ScriptInfo;
use voxel_script::{Known, Problem, Script};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptList {
    pub scripts: Vec<ScriptInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScriptName {
    /// `coin` for scripts/coin.luau.
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptSource {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScriptWrite {
    /// `coin` for scripts/coin.luau: letters, digits, '_' or '-'.
    pub name: String,
    /// The whole Luau source.
    pub source: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptWritten {
    pub script: ScriptInfo,
    /// The check of this script (the same as script_check with its name).
    /// It is saved either way; a running game reloads it.
    #[serde(flatten)]
    pub check: ScriptCheck,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ScriptCheckArgs {
    /// Check only this script (default: all of them).
    #[serde(default)]
    pub name: Option<String>,
    /// Check this source as script `name` (default name "draft") instead of
    /// the saved file, without saving it: try a fix before writing it.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct ScriptCheck {
    /// Scripts checked.
    pub scripts: usize,
    pub errors: usize,
    pub warnings: usize,
    /// One line per problem: `scripts/main.luau:3:5: error[unknown-function]
    /// game.hdu does not exist; did you mean game.hud? (hint: ...)`.
    pub lines: Vec<String>,
    /// The same problems with fields: script, line, col, severity, code
    /// (stable id), message, hint and snippet (the line with a caret).
    pub problems: Vec<Problem>,
}

impl ScriptCheck {
    fn of(scripts: usize, problems: Vec<Problem>) -> Self {
        Self {
            scripts,
            errors: problems.iter().filter(|p| p.severity == "error").count(),
            warnings: problems.iter().filter(|p| p.severity != "error").count(),
            lines: problems.iter().map(Problem::text).collect(),
            problems,
        }
    }
}

/// What the project and the open world have, to check names against.
fn known(s: &Session, scripts: &[Script]) -> Known {
    let names = |v: Vec<String>| Some(v);
    Known {
        world: s.world_name().ok(),
        entities: s.entity_list().ok().map(|v| v.into_iter().map(|e| (e.name, e.kind)).collect()),
        scripts: names(scripts.iter().map(|s| s.name.clone()).collect()),
        cutscenes: s.cutscene_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
        effects: s.effect_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
        flares: s.flare_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
        flare_sets: s.flare_set_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
        sounds: s.sound_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
        rigs: s.rig_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
        prefabs: s.prefab_list().ok().and_then(|v| names(v.into_iter().map(|c| c.name).collect())),
    }
}

/// Check the project's scripts (with `name` replaced by `source` when
/// given) and keep the problems of `name` (all when `None`). Entities
/// naming a script that does not exist are problems too.
fn check_project(s: &Session, name: Option<&str>, source: Option<String>) -> voxel_api::ApiResult<ScriptCheck> {
    let root = s.project_root()?;
    let only = name.map(str::to_string).or_else(|| source.as_ref().map(|_| "draft".to_string()));
    let mut scripts = voxel_script::load_dir(&root).map_err(voxel_api::ApiError::internal)?;
    if let Some(src) = source {
        let n = name.unwrap_or("draft").to_string();
        scripts.retain(|x| x.name != n);
        scripts.push(Script { name: n, source: src });
    }
    if let Some(n) = &only
        && !scripts.iter().any(|x| &x.name == n)
    {
        return Err(voxel_api::ApiError::invalid(
            "name",
            format!("there is no script '{n}' (scripts/{n}.luau)"),
        ));
    }
    let k = known(s, &scripts);
    let mut problems = voxel_script::check_with(&scripts, &k);
    if let Ok(entities) = s.entity_list() {
        for e in entities {
            if let Some(sn) = e.script.filter(|n| !n.is_empty())
                && !scripts.iter().any(|x| x.name == sn)
                && !(sn.starts_with(voxel_script::kit::PREFIX) && voxel_script::kit::source(&sn).is_some())
            {
                let sugg = voxel_script::suggest(&sn, scripts.iter().map(|x| x.name.as_str()));
                let mut p = Problem::new(
                    &sn,
                    "error",
                    "missing-script",
                    format!("entity {} ({} '{}') uses script '{sn}', which does not exist", e.id, e.kind, e.name),
                );
                p.hint = Some(match sugg.first() {
                    Some(s) => format!("did you mean '{s}'? fix the entity's script field with entity_update, or write scripts/{sn}.luau"),
                    None => format!("write scripts/{sn}.luau with script_write, or fix the entity's script field with entity_update"),
                });
                problems.push(p);
            }
        }
    }
    problems.extend(world_line_problems(s, &scripts));
    let count = match &only {
        Some(n) => {
            problems.retain(|p| &p.script == n);
            1
        }
        None => scripts.len(),
    };
    Ok(ScriptCheck::of(count, problems))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptReference {
    /// Markdown: rules, events, every game.* function, examples.
    pub reference: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptDeleted {
    pub deleted: String,
}

/// Check every script of the open project, and that every entity of the
/// open world names a script that exists. Returns the number of scripts
/// and the problems (shared by script_check and world_summary).
pub(crate) fn script_problems(s: &voxel_api::Session) -> voxel_api::ApiResult<(usize, Vec<Problem>)> {
    let c = check_project(s, None, None)?;
    Ok((c.scripts, c.problems))
}

/// Scripts whose `-- world:` line names a world the project does not have:
/// they never start by themselves.
fn world_line_problems(s: &Session, scripts: &[Script]) -> Vec<Problem> {
    let mut problems = Vec::new();
    if let Ok(worlds) = s.world_list() {
        for sc in scripts {
            for w in voxel_script::worlds(&sc.source).unwrap_or_default() {
                if !worlds.iter().any(|x| x.name == w) {
                    let have: Vec<&str> = worlds.iter().map(|x| x.name.as_str()).collect();
                    let mut p = Problem::new(
                        &sc.name,
                        "warning",
                        "unknown-world",
                        format!(
                            "its `-- world: {w}` line names a world the project does not have (worlds: {})",
                            have.join(", ")
                        ),
                    );
                    p.hint = Some("fix the name, or remove the line to start the script in every world".into());
                    problems.push(p);
                }
            }
        }
    }
    problems
}

#[tool_router(router = script_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The scripting reference for game scripts (Luau): rules, events, every game.* function and examples. Read it before writing scripts.",
        annotations(read_only_hint = true)
    )]
    async fn script_reference(&self) -> Result<Json<ScriptReference>, ToolError> {
        Ok(Json(ScriptReference {
            reference: voxel_script::API_DOC.to_string(),
        }))
    }

    #[tool(
        description = "The project's game scripts (scripts/<name>.luau) with size and line count.",
        annotations(read_only_hint = true)
    )]
    async fn script_list(&self, ct: CancellationToken) -> Result<Json<ScriptList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(ScriptList { scripts: s.script_list()? }))
            .await
    }

    #[tool(
        description = "Read a game script's Luau source by name. Example: {\"name\": \"door\"}.",
        annotations(read_only_hint = true)
    )]
    async fn script_read(&self, ct: CancellationToken, Parameters(a): Parameters<ScriptName>) -> Result<Json<ScriptSource>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(ScriptSource {
                source: s.script_read(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Create or replace a game script (scripts/<name>.luau) and check it. A script that returns a table of methods is a behaviour: entities use it by naming it in their script field (entity_update). Others register handlers with game.on. Every script starts in every world of the project unless its first comment lines say `-- world: <world>` (several: `-- world: a, b`; `-- world: none`: only where an entity uses it or a script requires it): put that line on scripts written for one world. Returns the check of this script, as script_check gives it (lines, and problems with line, column, code, did-you-mean, hint and the source line with a caret); fix and write again until there are none. A running game reloads scripts when they change."
    )]
    async fn script_write(&self, ct: CancellationToken, Parameters(a): Parameters<ScriptWrite>) -> Result<Json<ScriptWritten>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let info = s.script_write(&a.name, &a.source)?;
            let check = check_project(s, Some(&a.name), None)?;
            Ok(ScriptWritten { script: info, check })
        })
        .await
    }

    #[tool(
        description = "Delete a game script (Luau) from the project; entities naming it stop running it.",
        annotations(destructive_hint = true)
    )]
    async fn script_delete(&self, ct: CancellationToken, Parameters(a): Parameters<ScriptName>) -> Result<Json<ScriptDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.script_delete(&a.name)?;
            Ok(ScriptDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Check game scripts without running them. Each problem has script, line, col, severity, a stable code (syntax, unknown-function, unknown-event, arg-count, arg-type, colon-call, missing-field, global-in-function, unknown-entity, unknown-trigger, unknown-cutscene, unknown-effect, unknown-sound, unknown-rig, unknown-prefab, unknown-script, missing-script), a plain message with did-you-mean, a hint and the source line with a caret; `lines` has one line per problem. Names in string literals (game.find, trigger names compared in enter/exit handlers, cutscenes, effects, sounds, rigs, require) are checked against the open world and the project. `name` checks one script; `source` checks that text as script `name` without saving it (try a fix first). Example: {\"name\": \"main\", \"source\": \"game.on(\\\"join\\\", function(p) game.hud(p, \\\"hi\\\") end)\"}.",
        annotations(read_only_hint = true)
    )]
    async fn script_check(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ScriptCheckArgs>,
    ) -> Result<Json<ScriptCheck>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| check_project(s, a.name.as_deref(), a.source))
            .await
    }
}
