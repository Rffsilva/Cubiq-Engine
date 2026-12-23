//! Water over MCP: the dry run of the `edit` tool's `fill_water` op. It
//! says how much water a fill would place and whether it would stay in
//! its box, without changing the world.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use voxel_api::water::{FillWater, WaterPlan};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaterPreviewArgs {
    /// The fill, with the same fields as the edit tool's `fill_water` op
    /// (without "op"): at, level, size, depth, material.
    pub fill: FillWater,
}

#[tool_router(router = water_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Dry run of a water fill: nothing in the world changes. Floods from `at` (a point over the hollow) through air, sideways and down, up to `level`, stopping at solid voxels, and reports how many voxels and cubic metres of water it would place, the surface area, the deepest point and the corners of the water. The flood must stay inside a box (`size` [x, z] metres around `at`, default 32 x 32, at most 64 x 64; `depth` below the level, default 8, at most 32): if the water would run out, `fits` is false and `leak` gives the point, the side and what to change (lower the level, raise the bank, or widen the box). Example: {\"fill\":{\"at\":[10,-1,10],\"level\":-0.25}}. Find `level` with ground_height: above the bed, a little below the lowest bank. When `fits` is true, build it with the edit tool: the same object with \"op\":\"fill_water\" added. Water is the built-in material \"water\": characters swim in it and nothing collides with it; one sees into it, less with depth, and it does not flow.",
        annotations(read_only_hint = true)
    )]
    async fn water_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WaterPreviewArgs>,
    ) -> Result<Json<WaterPlan>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| s.water_plan("fill", &a.fill, c)).await
    }
}
