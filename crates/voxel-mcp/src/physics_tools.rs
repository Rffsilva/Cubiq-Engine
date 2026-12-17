//! Physics questions over MCP: will this structure hold?

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use voxel_api::session::destruction::{Piece, PieceSearch};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct LoosePieces {
    /// Pieces near the box that nothing holds up. In a game, digging next
    /// to them makes them fall as debris.
    pub pieces: Vec<Piece>,
}

#[tool_router(router = physics_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Find pieces of the open world near a box that are not connected to the ground (floating, or cut loose by an edit). In a game, pieces that lose their support break off and fall as debris, so use this after building bridges, overhangs or towers, or after carving, to see what would fall. The search looks margin_m (default 3 m) around the box; bigger structures count as held up. Changes nothing.",
        annotations(read_only_hint = true)
    )]
    async fn world_loose_pieces(
        &self,
        ct: CancellationToken,
        Parameters(q): Parameters<PieceSearch>,
    ) -> Result<Json<LoosePieces>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(LoosePieces {
                pieces: s.find_pieces(&q)?,
            })
        })
        .await
    }
}
