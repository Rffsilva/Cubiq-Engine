//! Understanding a world fast over MCP: a digest of everything in it, a
//! text map an agent can read, and what changed since a journal entry.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use tokio_util::sync::CancellationToken;
use voxel_api::digest::{Changes, ChangesArgs, DescribeArgs, TextMap, TextMapArgs, WorldDigest};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[tool_router(router = describe_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Start here: one compact, deterministic summary of the open world (under 8 KB). Area and content box, ground height range, a coarse top-down grid (heights, top material letters, shape: . plain ^ raised R roofed v dug), materials by volume, ops in effect, prefab stamps (name, count, positions), entities by kind (names, positions, sizes, scripts; spawns and triggers first), project assets (prefabs, scripts, cutscenes, effects, rigs, sounds), lighting, journal stats (entries, recent authors, last change) and notes (no spawn, spawn in the air, triggers nothing listens to, missing scripts or prefabs). Then world_text_map, then render_view. Example: {} or {\"area\":{\"min\":[0,0],\"max\":[64,64]},\"detail\":\"high\",\"max_entities\":50}.",
        annotations(read_only_hint = true)
    )]
    async fn world_describe(&self, ct: CancellationToken, Parameters(a): Parameters<DescribeArgs>) -> Result<Json<WorldDigest>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, cancel, _| s.world_describe(&a, cancel))
            .await
    }

    #[tool(
        description = "A text map of an area, one character per cell (at most 120 x 60), with a legend, the coordinates of the top-left cell and the axis directions. mode \"top\" (default): material letters, UPPERCASE where the top is raised 1 m above the terrain; \"height\": digits 0-9 for height bands; \"shape\": . plain ^ raised R roofed v dug - none; \"side\": a vertical slice (axis \"x\" at z = at, or \"z\" at x = at) showing heights, rooms and caves. Entities are drawn on top: S spawn, T trigger, P prop, @ named, * other. Example: {\"min\":[0,0],\"max\":[64,32],\"cell\":1} or {\"mode\":\"side\",\"axis\":\"x\",\"at\":10,\"min\":[0,0],\"max\":[40,20]}.",
        annotations(read_only_hint = true)
    )]
    async fn world_text_map(&self, ct: CancellationToken, Parameters(a): Parameters<TextMapArgs>) -> Result<Json<TextMap>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, cancel, _| s.world_text_map(&a, cancel))
            .await
    }

    #[tool(
        description = "What changed in the open world after journal entry `since` (or in the last `last` entries, default 20): each entry's author, kind (edit, undo, redo, checkpoint, revert), label, op kinds, materials, prefabs and box, newest first, plus a summary per author. Use it to see what a person in the editor or another agent just did; pass next_since back next time. Example: {\"since\":12} or {\"last\":5,\"author\":\"editor\"}.",
        annotations(read_only_hint = true)
    )]
    async fn world_changes(&self, ct: CancellationToken, Parameters(a): Parameters<ChangesArgs>) -> Result<Json<Changes>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.world_changes(&a)).await
    }
}
