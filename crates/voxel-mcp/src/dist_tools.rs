//! Giving a game to players over MCP: `game_package` makes a folder with
//! the engine program, the project and a start script.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::session::dist::{GamePackage, PackageOs};

use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GamePackageArgs {
    /// Folder to make, inside the projects folder. Must be new, empty or
    /// an earlier package (which is updated). Default:
    /// "packages/<project name>".
    #[serde(default)]
    pub out: Option<String>,
    /// World players start in. Default: the project's default world.
    #[serde(default)]
    pub world: Option<String>,
}

#[tool_router(router = dist_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Make the open project into a folder players can run without the editor, Rust or an AI agent: the engine program, a copy of the project, a start script (play.command on macOS, play.sh on Linux, play.bat on Windows) and a README.txt with the controls. The package runs on the operating system and processor type of this machine only. Run script_check and a play test first; packaging does not check the game. Packaging again to the same folder updates it. The owner can also play straight from the project with the command line `cubiq play <project folder>`."
    )]
    async fn game_package(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<GamePackageArgs>,
    ) -> Result<Json<GamePackage>, ToolError> {
        let exe = self.jobs().engine_exe().ok_or_else(|| {
            ToolError(
                ApiError::precondition("this server does not know where the engine program is")
                    .with_hint("use the `cubiq mcp` server, or run `cubiq package <project> --out <folder>` in a terminal"),
            )
        })?;
        let os =
            PackageOs::host().ok_or_else(|| ToolError(ApiError::precondition("packages can be made on macOS, Linux and Windows only")))?;
        // Copying a large project takes a while.
        let timeout = std::time::Duration::from_secs(600);
        self.run(ct, timeout, move |s, _, _| {
            let out = s.package_dir(a.out.as_deref())?;
            s.game_package(&out, &exe, a.world.as_deref(), os)
        })
        .await
    }
}
