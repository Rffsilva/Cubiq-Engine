//! Level entities over MCP: spawn points, trigger zones, props, and kinds
//! scripts give meaning to.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::session::entities::{EntityPlace, EntityUpdate, LevelEntity};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct EntityList {
    pub entities: Vec<LevelEntity>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EntityIdArgs {
    /// The entity's id. Leave it out and give `entity` instead.
    #[serde(default)]
    pub id: u32,
    /// The entity's name, instead of `id`.
    #[serde(default)]
    pub entity: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Deleted {
    pub deleted: u32,
}

#[tool_router(router = entity_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The open world's level entities: spawn points, trigger zones, props and custom kinds, with id, kind, name, pos (metres, bottom centre), yaw (degrees), model (prefab), size, script and props.",
        annotations(read_only_hint = true)
    )]
    async fn entity_list(&self, ct: CancellationToken) -> Result<Json<EntityList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(EntityList {
                entities: s.entity_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Place an entity in the open world. kind \"spawn\": players appear here (put several for multiplayer). \"trigger\": a box (size, default 2 m cube) that tells scripts when players enter or leave. \"prop\": a prefab drawn as its own object (give model). Any other lowercase kind (coin, door, enemy) is for your scripts. pos is the bottom centre: use ground_height for y. Example: {\"kind\":\"trigger\",\"name\":\"finish\",\"pos\":[20,12.5,4],\"size\":[4,3,4]}."
    )]
    async fn entity_place(&self, ct: CancellationToken, Parameters(a): Parameters<EntityPlace>) -> Result<Json<LevelEntity>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.entity_place(&a)).await
    }

    #[tool(
        description = "Change an entity's fields (only the ones given). Say which entity by `id` or by its current name in `entity`; `name` renames it. model or script \"\" removes it; props replaces all props. Example: {\"entity\": \"coin3\", \"pos\": [4, 2.6, 10]}."
    )]
    async fn entity_update(&self, ct: CancellationToken, Parameters(a): Parameters<EntityUpdate>) -> Result<Json<LevelEntity>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.entity_update(&a)).await
    }

    #[tool(
        description = "Delete an entity (spawn, trigger, prop, ...) from the open world by id or by name. Example: {\"id\": 3} or {\"entity\": \"coin7\"}.",
        annotations(destructive_hint = true)
    )]
    async fn entity_delete(&self, ct: CancellationToken, Parameters(a): Parameters<EntityIdArgs>) -> Result<Json<Deleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.entity_delete_by(a.id, a.entity.as_deref()).map(|id| Deleted { deleted: id })
        })
        .await
    }
}
