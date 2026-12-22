//! Voxels computed by the agent's own program, over MCP.

use std::time::Duration;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use tokio_util::sync::CancellationToken;
use voxel_api::voxels::{VoxelsImport, VoxelsReport};

use crate::tools::{ToolError, VoxelServer};

#[tool_router(router = voxels_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Put voxels your own program computed into the open world, or save them as a prefab. For terrain, caves, buildings and anything else that formulas make better than shapes: fill a 3D NumPy array [x, y, z] (y up, uint8 or uint16, up to 134 million voxels, one voxel is 0.0625 m) with material numbers, numpy.save it inside the project, and pass what each number means in `materials` (first name = number 0; \"keep\" leaves the world alone, \"air\" empties it, any built-in or project material, water too). `at` is where the array's low corner goes. One undo step. Example: {\"path\":\"assets/import/island.npy\",\"materials\":[\"keep\",\"air\",\"rock\",\"grass\"],\"at\":[-64,-8,-64]}. As a prefab: {\"path\":\"assets/import/cup.npy\",\"materials\":[\"air\",\"gold\"],\"prefab\":\"cup\",\"detail\":4} (detail 2 or 4: voxels of 3.1 or 1.6 cm for props and rig parts). Answers with the voxels placed per material."
    )]
    async fn voxels_import(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<VoxelsImport>,
    ) -> Result<Json<VoxelsReport>, ToolError> {
        self.run(ct, Duration::from_secs(600), move |s, c, author| s.voxels_import(author, &a, c))
            .await
    }
}
