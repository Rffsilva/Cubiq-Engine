//! Mesh import over MCP: turn a glTF, GLB or OBJ model into a prefab.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use tokio_util::sync::CancellationToken;
use voxel_api::mesh_import::MeshImport;
use voxel_api::prefabs::ImportReport;

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[tool_router(router = import_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Import a 3D model (.gltf, .glb or .obj, placed inside the project, e.g. assets/import/) as a prefab: it is scaled so its longest side is size_m metres (or kept at its own size in metres), voxelized at 6.25 cm (or finer with detail 2 to 16, for entities: 4 is 1.6 cm, 8 is 8 mm) with its vertex colours, material colours and base-colour textures, and filled inside unless solid is false. Colours are reduced to at most max_colours (default 16) exact project materials named after the prefab (exact_colours: false snaps to the nearest built-ins instead); the result lists the mapping. Check it with prefab_preview, then place it with the edit tool's stamp op."
    )]
    async fn prefab_import_mesh(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MeshImport>,
    ) -> Result<Json<ImportReport>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.prefab_import_mesh(&a)).await
    }
}
