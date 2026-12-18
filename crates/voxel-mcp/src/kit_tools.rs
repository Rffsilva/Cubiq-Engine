//! The game kit over MCP: the built-in behaviours (what they do, their
//! props, functions and events, and their source) and the game templates
//! that stamp a whole small game into a project.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::session::templates::{TemplateApplied, TemplateInfo};
use voxel_script::kit::{self, KitInfo};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct KitList {
    /// How to use any of them.
    pub how: String,
    pub behaviours: Vec<KitInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct KitName {
    /// A behaviour's name: "kit/pickup" or just "pickup".
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct KitSource {
    pub name: String,
    /// True when the open project has its own scripts/kit/<name>.luau,
    /// which is used instead of the built-in one (and is what `source` is).
    pub replaced_in_project: bool,
    #[serde(flatten)]
    pub info: KitInfo,
    /// The Luau source.
    pub source: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TemplateList {
    pub templates: Vec<TemplateInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TemplateApply {
    /// A template from template_list: "coin_hunt", "race",
    /// "arena_survival", "parkour" or "village".
    pub template: String,
    /// World to build it in. A new world is made if the project has none
    /// of this name; otherwise the game is added to that world.
    pub world: String,
    /// The template's options (template_list shows them with defaults),
    /// like {"coins": 30, "size": 80}. Leave out for the defaults.
    #[serde(default)]
    pub options: Option<serde_json::Map<String, serde_json::Value>>,
}

const HOW: &str = "Put a behaviour on an entity with its script field (entity_place or entity_update with script \"kit/pickup\") and tune it with the entity's props. In your own scripts, local pickup = require(\"kit/pickup\") gives its functions, and local kit = require(\"kit/core\"); kit.on(\"pickup\", function(player, id, info) ... end) listens to its events. Behaviours are built into the engine: nothing to copy. To change one for a project, kit_get its source and script_write it under the same name (\"kit/pickup\").";

#[tool_router(router = kit_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The game kit: ready-made, tested behaviours built into the engine (health, pickups, doors, checkpoints, spawners, enemies, weapons, npcs that patrol and fight, races, scores and teams, kill zones, moving platforms, rounds). For each: what it does, how to use it, the entity props that configure it, its functions and the events it reports. Use these before writing game scripts from scratch.",
        annotations(read_only_hint = true)
    )]
    async fn kit_list(&self) -> Result<Json<KitList>, ToolError> {
        Ok(Json(KitList {
            how: HOW.into(),
            behaviours: kit::list(),
        }))
    }

    #[tool(
        description = "One kit behaviour's documentation and Luau source, to read how it works or as a start for your own version.",
        annotations(read_only_hint = true)
    )]
    async fn kit_get(&self, ct: CancellationToken, Parameters(a): Parameters<KitName>) -> Result<Json<KitSource>, ToolError> {
        let short = a.name.strip_prefix(kit::PREFIX).unwrap_or(&a.name).to_string();
        let name = format!("{}{short}", kit::PREFIX);
        let (Some(info), Some(source)) = (kit::info(&name), kit::source(&name)) else {
            return Err(ToolError(
                ApiError::new(voxel_api::ErrorCode::NotFound, format!("the kit has no behaviour '{}'", a.name))
                    .with_field("name")
                    .with_hint(format!("behaviours: {}", kit::names().join(", "))),
            ));
        };
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            // A project's own copy wins, as it does in the game.
            let own = s.script_read(&name).ok();
            Ok(KitSource {
                replaced_in_project: own.is_some(),
                source: own.unwrap_or_else(|| source.to_string()),
                name,
                info,
            })
        })
        .await
    }

    #[tool(
        description = "Game templates: whole small games that template_apply builds in one call (coin hunt, race, arena survival with waves of enemies, parkour, an RPG village with villagers to talk to, quests and wolves). For each: how it plays, what it adds, and its options with defaults.",
        annotations(read_only_hint = true)
    )]
    async fn template_list(&self) -> Result<Json<TemplateList>, ToolError> {
        Ok(Json(TemplateList {
            templates: voxel_api::session::templates::list(),
        }))
    }

    #[tool(
        description = "Build a whole working game from a template into a world of the open project: spawn points, entities using kit behaviours, the game's script, a game screen, an intro cutscene and small prefabs (the village also dialogues, quests and houses), all standing on the real ground. Makes the world if the project has none of that name (flat by default; options.generator picks another), otherwise adds the game to it at options.center. Example: {\"template\":\"coin_hunt\",\"world\":\"level-1\",\"options\":{\"coins\":30}}. The result lists what was made and what to do next; play it with play_start, then change entities, props and the script to make it your own game."
    )]
    async fn template_apply(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<TemplateApply>,
    ) -> Result<Json<TemplateApplied>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let options = a.options.map(serde_json::Value::Object).unwrap_or(serde_json::Value::Null);
            s.template_apply(&a.template, &a.world, &options)
        })
        .await
    }
}
