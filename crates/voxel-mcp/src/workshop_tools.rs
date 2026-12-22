//! Model workshop over MCP: build one prefab in a world of its own.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use tokio_util::sync::CancellationToken;
use voxel_api::prefabs::PrefabInfo;
use voxel_api::session::EditResult;
use voxel_api::session::workshop::{WorkshopInfo, WorkshopMirror, WorkshopOpen, WorkshopSave};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[tool_router(router = workshop_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Open the workshop of a prefab and make it the open world: a world named model-<prefab> with a concrete floor and a build box (box_min..box_max in metres). A new name starts an empty box (size in model voxels, default 32^3); an existing prefab is placed in the box to change. detail 2, 4, 8 or 16 makes a finer model (3.1 cm, 1.6 cm, 8 mm or 4 mm voxels) for props and moving objects: the workshop shows it that many times bigger, so build at that scale. Build with the edit tool inside the box, check with render_view, mirror halves with workshop_mirror, then workshop_save. Go back to a level with world_open."
    )]
    async fn workshop_open(&self, ct: CancellationToken, Parameters(a): Parameters<WorkshopOpen>) -> Result<Json<WorkshopInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| s.workshop_open(author, &a)).await
    }

    #[tool(
        description = "The open model workshop (world_list marks workshop worlds with workshop: true): its prefab, build box, detail and real size.",
        annotations(read_only_hint = true)
    )]
    async fn workshop_info(&self, ct: CancellationToken) -> Result<Json<WorkshopInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| s.workshop_info()).await
    }

    #[tool(
        description = "Copy one half of the workshop box onto the other half, mirrored (axis x = left/right, z = front/back; from low = smaller coordinates). One undoable edit. Build one side of a symmetric model, then mirror it."
    )]
    async fn workshop_mirror(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WorkshopMirror>,
    ) -> Result<Json<EditResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, author| s.workshop_mirror(author, &a, c))
            .await
    }

    #[tool(
        description = "Save everything solid in the workshop box as its prefab (trimmed to the solid voxels), replacing the old version; places that already stamped it keep the old voxels. Fine models (detail 2 or more) also get a copy shrunk to world voxels for stamping. save_as saves a copy under another name."
    )]
    async fn workshop_save(&self, ct: CancellationToken, Parameters(a): Parameters<WorkshopSave>) -> Result<Json<PrefabInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| s.workshop_save(&a, c)).await
    }
}
