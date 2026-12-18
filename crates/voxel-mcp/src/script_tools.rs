//! Game scripts over MCP: write, read and check the Luau scripts that make
//! a level into a game. The scripting reference explains the `game` API.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::scripts::ScriptInfo;
use voxel_script::{Problem, Script};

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
    /// Problems found in it (empty when it looks right). It is saved either
    /// way; a running game reloads it.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScriptCheck {
    pub scripts: usize,
    pub problems: Vec<Problem>,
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
/// and the problems (shared by script_check and world_describe).
pub(crate) fn script_problems(s: &voxel_api::Session) -> voxel_api::ApiResult<(usize, Vec<Problem>)> {
    let root = s.project_root()?;
    let scripts = voxel_script::load_dir(&root).map_err(voxel_api::ApiError::internal)?;
    let mut problems = voxel_script::check(&scripts);
    if let Ok(entities) = s.entity_list() {
        for e in entities {
            if let Some(name) = e.script.filter(|n| !n.is_empty())
                && !scripts.iter().any(|x| x.name == name)
                && !(name.starts_with(voxel_script::kit::PREFIX) && voxel_script::kit::source(&name).is_some())
            {
                problems.push(Problem {
                    script: name.clone(),
                    line: None,
                    severity: "error".into(),
                    message: format!(
                        "entity {} ({} '{}') uses script '{name}', which does not exist",
                        e.id, e.kind, e.name
                    ),
                });
            }
        }
    }
    // A `-- world:` line naming a world the project does not have means
    // the script never starts by itself.
    if let Ok(worlds) = s.world_list() {
        for sc in &scripts {
            for w in voxel_script::worlds(&sc.source).unwrap_or_default() {
                if !worlds.iter().any(|x| x.name == w) {
                    let have: Vec<&str> = worlds.iter().map(|x| x.name.as_str()).collect();
                    problems.push(Problem {
                        script: sc.name.clone(),
                        line: None,
                        severity: "warning".into(),
                        message: format!(
                            "its `-- world: {w}` line names a world the project does not have (worlds: {}); fix the name, or remove the line to start the script in every world",
                            have.join(", ")
                        ),
                    });
                }
            }
        }
    }
    Ok((scripts.len(), problems))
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

    #[tool(description = "Read a game script's source.", annotations(read_only_hint = true))]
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
        description = "Create or replace a game script (scripts/<name>.luau) and check it. A script that returns a table of methods is a behaviour: entities use it by naming it in their script field (entity_update). Others register handlers with game.on. Every script starts in every world of the project unless its first comment lines say `-- world: <world>` (several: `-- world: a, b`; `-- world: none`: only where an entity uses it or a script requires it): put that line on scripts written for one world. Returns problems found (syntax errors, unknown game.* functions or events); fix and write again until there are none. A running game reloads scripts when they change."
    )]
    async fn script_write(&self, ct: CancellationToken, Parameters(a): Parameters<ScriptWrite>) -> Result<Json<ScriptWritten>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let info = s.script_write(&a.name, &a.source)?;
            let problems = voxel_script::check(&[Script {
                name: a.name,
                source: a.source,
            }]);
            Ok(ScriptWritten { script: info, problems })
        })
        .await
    }

    #[tool(description = "Delete a game script.", annotations(destructive_hint = true))]
    async fn script_delete(&self, ct: CancellationToken, Parameters(a): Parameters<ScriptName>) -> Result<Json<ScriptDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.script_delete(&a.name)?;
            Ok(ScriptDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Check every game script without running it: syntax errors, unknown game.* functions, unknown events. Also reports entities whose script field names a script that does not exist, and scripts whose `-- world:` line names a world the project does not have.",
        annotations(read_only_hint = true)
    )]
    async fn script_check(&self, ct: CancellationToken) -> Result<Json<ScriptCheck>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            let (scripts, problems) = script_problems(s)?;
            Ok(ScriptCheck { scripts, problems })
        })
        .await
    }
}
