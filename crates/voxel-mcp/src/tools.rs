use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::IntoCallToolResult;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{
    CallToolResponse, CallToolResult, ContentBlock, GetPromptRequestParams, GetPromptResponse, Implementation, ListPromptsResult,
    ListResourcesResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::generators::GeneratorInfo;
use voxel_api::materials::MaterialInfo;
use voxel_api::ops::{EditOp, Vec3m};
use voxel_api::query::{RayHit, RegionStats};
use voxel_api::render::{LiveView, WorldRenderer};
use voxel_api::session::*;
use voxel_api::{ApiError, ApiResult, Cancel, Session, SessionConfig, SessionHandle};

const GUIDE: &str = include_str!("guide.md");
/// Default time limit for a command.
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct ServerOptions {
    pub projects_root: Option<PathBuf>,
    /// Name recorded in the journal for this server's edits; undo and redo
    /// apply to this author's edits only.
    pub author: String,
    /// Open this project (relative to `projects_root`) at start.
    pub open: Option<String>,
    /// Renders pictures of the open world (the engine's headless GPU
    /// renderer, or the editor's).
    pub renderer: Option<Arc<dyn WorldRenderer>>,
    /// The editor's viewport, when the server runs inside the editor.
    pub live_view: Option<Arc<dyn LiveView>>,
    /// The engine program (`cubiq`), for benchmark and self-test jobs.
    /// Usually `std::env::current_exe()`. None: those tools are refused.
    pub engine_exe: Option<PathBuf>,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            projects_root: None,
            author: "claude".into(),
            open: None,
            renderer: None,
            live_view: None,
            engine_exe: None,
        }
    }
}

#[derive(Clone)]
pub struct VoxelServer {
    session: SessionHandle,
    /// Name on this connection's edits; `team_join` changes it. Each HTTP
    /// connection gets its own (see `for_connection`).
    author: Arc<std::sync::RwLock<String>>,
    renderer: Option<Arc<dyn WorldRenderer>>,
    live_view: Option<Arc<dyn LiveView>>,
    jobs: Arc<crate::job_tools::Jobs>,
    play: crate::play_tools::PlaySlot,
    reviews: crate::review_server::ReviewServer,
    call_log: Option<Arc<crate::calllog::CallLog>>,
    /// Numbers the servers of this process (0 for the first), so each
    /// has its own play folder.
    instance: u64,
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

fn next_instance() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A failed command, returned as a tool result the agent can read
/// (`isError: true`) with the error as structured content.
pub struct ToolError(pub ApiError);

impl IntoCallToolResult for ToolError {
    fn into_call_tool_result(self) -> Result<CallToolResponse, ErrorData> {
        let mut r = CallToolResult::error(vec![ContentBlock::text(self.0.to_string())]);
        r.structured_content = serde_json::to_value(&self.0).ok();
        Ok(r.into())
    }
}

pub(crate) type ToolResult<T> = Result<Json<T>, ToolError>;

// ------------------------------------------------------------------ inputs

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectCreateArgs {
    /// Folder for the new project: a name such as "my-game" (created in the
    /// server's projects folder) or an absolute path inside it. Must not
    /// exist or must be empty.
    pub path: String,
    /// Project name (a-z, 0-9, '-', '_'). Defaults to the folder name.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProjectOpenArgs {
    /// Project folder: a name in the projects folder, or an absolute path.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldCreateArgs {
    /// World name (a-z, 0-9, '-', '_'), for example "level-1".
    pub name: String,
    /// Generator id from generator_list: "flat", "empty", "terrain", ...
    pub generator: String,
    /// Generator settings; see the generator's params_schema. Omit for defaults.
    #[serde(default)]
    pub params: serde_json::Value,
    /// Seed for procedural generators. Same seed, same world.
    #[serde(default = "one")]
    pub seed: u32,
    #[serde(default)]
    pub description: String,
    /// Make this the world that opens with the project. The first world
    /// always becomes the default.
    #[serde(default)]
    pub make_default: bool,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NameArgs {
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditArgs {
    /// 1 to 1000 ops, applied in order (later ops win). The batch is
    /// checked whole before anything changes, and undone as one step.
    pub ops: Vec<EditOp>,
    /// Short description shown in the history, such as "house walls".
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HistoryArgs {
    /// Items to return, newest first (1 to 500, default 50).
    #[serde(default = "fifty")]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
}

fn fifty() -> usize {
    50
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RevertArgs {
    /// Checkpoint name to go back to.
    #[serde(default)]
    pub checkpoint: Option<String>,
    /// Or a journal entry number (from an edit result or history_list):
    /// everything after it is turned off.
    #[serde(default)]
    pub seq: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PointsArgs {
    /// 1 to 1000 points, metres.
    pub points: Vec<Vec3m>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RaycastArgs {
    pub origin: Vec3m,
    /// Any non-zero length.
    pub direction: Vec3m,
    /// Metres, up to 4000 (default 500).
    #[serde(default = "five_hundred")]
    pub max_distance: f64,
}

fn five_hundred() -> f64 {
    500.0
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GroundArgs {
    /// 1 to 256 [x, z] pairs, metres.
    pub points: Vec<[f64; 2]>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RegionArgs {
    /// One corner of the box, metres.
    pub min: Vec3m,
    /// The opposite corner.
    pub max: Vec3m,
}

// ----------------------------------------------------------------- outputs

#[derive(Serialize, JsonSchema)]
pub struct Closed {
    pub closed: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct Generators {
    pub generators: Vec<GeneratorInfo>,
}

#[derive(Serialize, JsonSchema)]
pub struct Materials {
    pub materials: Vec<MaterialInfo>,
}

const COMPACT_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CompactArgs {
    /// Bake small shape ops into exact 4 m blocks (default true). false
    /// only squashes the journal into one entry.
    #[serde(default = "default_true")]
    pub bake: bool,
    /// Most blocks to bake (default 1024, at most 8192). Each mixed block
    /// takes 0.5 MB of memory while the world is open.
    #[serde(default)]
    pub max_blocks: Option<usize>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MaterialDefineArgs {
    /// Lowercase name, for example "lava" or "team_red". Defining a name
    /// that exists changes that material (its id stays the same).
    pub name: String,
    /// sRGB colour as "#rrggbb".
    pub color: String,
    /// 0 (mirror) to 1 (matte). Default 0.8.
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    /// 0 (none) to 1 (glows at full colour, also at night). Default 0.
    #[serde(default)]
    pub emission: f32,
    /// Metal: highlights and reflections take the colour (gold, copper,
    /// steel). Left out: unchanged (false for a new material).
    #[serde(default)]
    pub metal: Option<bool>,
    /// Per-voxel brightness speckle, 0 (flat, plastic) to 1 (gravel).
    /// Left out: unchanged (0.2 for a new material).
    #[serde(default)]
    pub variation: Option<f32>,
    /// A liquid (lava, swamp, acid): characters swim in it and collision,
    /// paths, shots and ground queries pass through it. Left out:
    /// unchanged (false for a new material).
    #[serde(default)]
    pub liquid: Option<bool>,
    /// How see-through, 0 (solid) to 1 (clear). A solid (glass, ice,
    /// crystal): the share of light that gets through one pane, tinted by
    /// the colour. A liquid: the share that gets through one metre, so
    /// deep water hides its bed. Not with metal. Left out: unchanged (0
    /// for a new material).
    #[serde(default)]
    pub transparency: Option<f32>,
    /// Texture and rounded light, for example {"texture": "bark",
    /// "round": 1}. Left out: unchanged. See material_texture.
    #[serde(default)]
    pub surface: Option<voxel_api::textures::Surface>,
    /// Grass blades, leaves or fur growing on it, moved by the wind:
    /// {"kind": "fur"}. Left out: unchanged (none for a new material).
    #[serde(default)]
    pub strands: Option<voxel_api::strands::StrandSpec>,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MaterialStrandsArgs {
    /// A material's name or id; built-in ones too ("grass", "leaves").
    pub material: voxel_api::materials::MaterialRef,
    /// What grows on it. {"kind": "none"} takes it away. Left out: back to
    /// how the material comes (built-in grass has blades, leaves have
    /// leaves; a project's own material has nothing).
    #[serde(default)]
    pub strands: Option<voxel_api::strands::StrandSpec>,
}

fn default_roughness() -> f32 {
    0.8
}

#[derive(Serialize, JsonSchema)]
pub struct Worlds {
    pub worlds: Vec<WorldSummary>,
    /// Deleted worlds (newest first): world_restore brings one back by id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trash: Vec<voxel_api::session::worlds::TrashEntry>,
}

#[derive(Serialize, JsonSchema)]
pub struct Voxels {
    pub voxels: Vec<VoxelSample>,
}

#[derive(Serialize, JsonSchema)]
pub struct Raycast {
    /// Null when nothing solid is within max_distance.
    pub hit: Option<RayHit>,
}

#[derive(Serialize, JsonSchema)]
pub struct Ground {
    pub samples: Vec<GroundSample>,
}

impl VoxelServer {
    pub fn new(opts: ServerOptions) -> (Self, voxel_api::handle::SessionThread) {
        let thread = SessionHandle::spawn(Session::new(SessionConfig {
            projects_root: opts.projects_root.clone(),
        }));
        if let Some(p) = &opts.open {
            let p = p.clone();
            if let Err(e) = thread.handle.call(move |s| s.project_open(&p)) {
                log::warn!("could not open the start-up project: {e}");
            }
        }
        let server = Self::with_handle(thread.handle.clone(), &opts);
        (server, thread)
    }

    /// Serve a session that already exists, such as the editor's, so the
    /// agent and the person edit one world in one process. Uses `author`,
    /// `renderer` and `live_view` from `opts`.
    pub fn with_handle(session: SessionHandle, opts: &ServerOptions) -> Self {
        if let Some(r) = &opts.renderer {
            // Forward session events (edits) to the renderer, in order.
            let (tx, rx) = crossbeam_channel::unbounded();
            let _ = session.call(move |s| {
                s.subscribe(tx);
                Ok(())
            });
            let r = r.clone();
            std::thread::Builder::new()
                .name("voxel-mcp-events".into())
                .spawn(move || {
                    for e in rx {
                        r.on_event(&e);
                    }
                })
                .expect("spawn event thread");
        }
        Self {
            session,
            author: Arc::new(std::sync::RwLock::new(opts.author.clone())),
            renderer: opts.renderer.clone(),
            live_view: opts.live_view.clone(),
            jobs: crate::job_tools::Jobs::new(
                opts.engine_exe.clone(),
                opts.projects_root
                    .clone()
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("bench-results"),
            ),
            play: crate::play_tools::PlaySlot::default(),
            reviews: Default::default(),
            call_log: crate::calllog::CallLog::from_env().map(Arc::new),
            instance: next_instance(),
            tool_router: Self::tool_router()
                + Self::render_router()
                + Self::test_router()
                + Self::perf_router()
                + Self::prefab_router()
                + Self::library_router()
                + Self::pack_router()
                + Self::import_router()
                + Self::workshop_router()
                + Self::entity_router()
                + Self::script_router()
                + Self::physics_router()
                + Self::rig_router()
                + Self::sound_router()
                + Self::look_router()
                + Self::graph_router()
                + Self::spline_router()
                + Self::water_router()
                + Self::places_router()
                + Self::voxels_router()
                + Self::fx_router()
                + Self::nav_router()
                + Self::cutscene_router()
                + Self::film_router()
                + Self::job_router()
                + Self::play_router()
                + Self::describe_router()
                + Self::record_router()
                + Self::gamecheck_router()
                + Self::world_router()
                + Self::onboard_router()
                + Self::screen_router()
                + Self::dialogue_router()
                + Self::quest_router()
                + Self::pin_router()
                + Self::kit_router()
                + Self::scene_router()
                + Self::dist_router()
                + Self::combat_router()
                + Self::report_router()
                + Self::agentbench_router()
                + Self::playtest_router()
                + Self::design_router()
                + Self::timetravel_router()
                + Self::gym_router()
                + Self::assetgen_router()
                + Self::npc_router()
                + Self::telemetry_router()
                + Self::team_router()
                + Self::worldsave_router()
                + Self::press_router()
                + Self::load_router()
                + Self::soundcheck_router()
                + Self::hum_router()
                + Self::clay_router()
                + Self::texture_router()
                + Self::flare_router()
                + Self::flare_compare_router()
                + Self::glass_router()
                + Self::people_router()
                + Self::motion_router()
                + Self::review_router(),
        }
    }

    /// A copy of this server for one more client connection: the same
    /// project, but its own author name (set with `team_join`) and its own
    /// play session, so several agents can share one server.
    pub fn for_connection(&self) -> Self {
        let mut s = self.clone();
        s.author = Arc::new(std::sync::RwLock::new(self.author_name()));
        s.play = crate::play_tools::PlaySlot::default();
        s.instance = next_instance();
        s
    }

    /// Change this connection's author name (`team_join`).
    pub(crate) fn set_author(&self, name: &str) {
        let mut a = self.author.write().unwrap_or_else(|e| e.into_inner());
        a.clear();
        a.push_str(name);
    }

    /// Every tool this server offers, as clients see them.
    pub(crate) fn tool_list(&self) -> Vec<rmcp::model::Tool> {
        self.tool_router.list_all()
    }

    pub(crate) fn play_slot(&self) -> &crate::play_tools::PlaySlot {
        &self.play
    }

    pub(crate) fn reviews(&self) -> &crate::review_server::ReviewServer {
        &self.reviews
    }

    pub(crate) fn jobs(&self) -> &Arc<crate::job_tools::Jobs> {
        &self.jobs
    }

    /// Name written on this server's edits, pins and replies.
    pub(crate) fn author_name(&self) -> String {
        self.author.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn renderer_opt(&self) -> Option<Arc<dyn WorldRenderer>> {
        self.renderer.clone()
    }

    pub(crate) fn live_view(&self) -> ApiResult<Arc<dyn LiveView>> {
        self.live_view.clone().ok_or_else(|| {
            ApiError::new(
                voxel_api::ErrorCode::FailedPrecondition,
                "no editor window is attached to this server",
            )
            .with_hint("open the project in the editor and connect to its MCP address, or use render_view for a headless picture")
        })
    }

    /// Run a quick command on the session thread (no time limit needed).
    pub(crate) async fn session_call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Session) -> ApiResult<R> + Send + 'static,
    ) -> ApiResult<R> {
        let author = self.author_name();
        let ticket = self.session.submit(move |s| {
            s.set_actor(&author);
            let r = f(s);
            s.set_actor("");
            r
        });
        tokio::task::spawn_blocking(move || ticket.wait())
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
    }

    /// Run a command on the session thread with a time limit, stopping it
    /// early if the client cancels the request.
    pub(crate) async fn run<R, F>(&self, ct: CancellationToken, timeout: Duration, f: F) -> ToolResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Session, &Cancel, &str) -> ApiResult<R> + Send + 'static,
    {
        let cancel = Cancel::new(Some(timeout));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let author = self.author_name();
        // Queued before the first await, so requests keep arrival order.
        // The actor is set for the call only, so entity and script changes
        // are checked against other agents' claims (voxel_api team.rs).
        let ticket = self.session.submit(move |s| {
            s.set_actor(&author);
            let r = f(s, &cancel, &author);
            s.set_actor("");
            r
        });
        let r = tokio::task::spawn_blocking(move || ticket.wait()).await;
        watcher.abort();
        match r {
            Ok(Ok(v)) => Ok(Json(v)),
            Ok(Err(e)) => Err(ToolError(e)),
            Err(e) => Err(ToolError(ApiError::internal(format!("command task failed: {e}")))),
        }
    }
}

#[tool_router]
impl VoxelServer {
    #[tool(
        description = "Engine version, file formats, limits (sizes, counts), coordinate conventions, and what is open. Call first in a new session.",
        annotations(read_only_hint = true)
    )]
    async fn engine_info(&self, ct: CancellationToken) -> Result<Json<EngineInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(s.engine_info())).await
    }

    #[tool(
        description = "Create a new game project folder and open it. Example: {\"path\": \"space-miners\", \"description\": \"co-op mining game\"}. Then call world_create.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn project_create(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ProjectCreateArgs>,
    ) -> Result<Json<ProjectInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.project_create(&a.path, a.name.as_deref(), &a.description)
        })
        .await
    }

    #[tool(
        description = "Open an existing project and its default world. If another process is writing it, it opens read-only and says so in notes.",
        annotations(idempotent_hint = true)
    )]
    async fn project_open(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ProjectOpenArgs>,
    ) -> Result<Json<ProjectInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.project_open(&a.path)).await
    }

    #[tool(
        description = "The open project: name, folder, worlds, default and open world, whether it is writable.",
        annotations(read_only_hint = true)
    )]
    async fn project_info(&self, ct: CancellationToken) -> Result<Json<ProjectInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| s.project_info()).await
    }

    #[tool(
        description = "Check every file of the open project parses and every reference resolves; lists problems with their file.",
        annotations(read_only_hint = true)
    )]
    async fn project_validate(&self, ct: CancellationToken) -> Result<Json<ValidationReport>, ToolError> {
        self.run(ct, Duration::from_secs(300), |s, _, _| s.project_validate()).await
    }

    #[tool(
        description = "Close the open project and release its lock so another program (the viewer, another agent) can write it. Everything is already saved.",
        annotations(idempotent_hint = true)
    )]
    async fn project_close(&self, ct: CancellationToken) -> Result<Json<Closed>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            s.close();
            Ok(Closed { closed: true })
        })
        .await
    }

    #[tool(
        description = "World generators and the JSON schema of each one's params.",
        annotations(read_only_hint = true)
    )]
    async fn generator_list(&self) -> Result<Json<Generators>, ToolError> {
        Ok(Json(Generators {
            generators: voxel_api::generators::list(),
        }))
    }

    #[tool(
        description = "Materials you can build with: the built-ins plus the open project's own materials (project=true), with name, id, colour, roughness.",
        annotations(read_only_hint = true)
    )]
    async fn material_list(&self) -> Result<Json<Materials>, ToolError> {
        self.session_call(|s| {
            Ok(Materials {
                materials: s.materials().list(),
            })
        })
        .await
        .map(Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Create a project material with an exact colour, or change one. Example: {\"name\": \"lava\", \"color\": \"#ff5a1f\", \"emission\": 0.8}. Roughness under 0.5 shines (highlights, sky reflections); metal tints them; emission glows; variation is per-voxel speckle; liquid true makes it a liquid like the built-in \"water\" (characters swim in it, nothing collides with it; pour it with the edit tool's fill_water op); transparency makes glass, ice or clear liquid, e.g. {\"name\": \"green_glass\", \"color\": \"#7fd08a\", \"roughness\": 0.05, \"variation\": 0, \"transparency\": 0.7} (clear \"glass\" is built in). strands grows grass blades, leaves or fur on it (see material_strands). Use its name anywhere a material is asked for. Changing a material recolours every voxel that uses it, in every world of the project. `surface` gives it a texture and rounded light (see material_texture). Check the look with material_preview.",
        annotations(idempotent_hint = true)
    )]
    async fn material_define(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MaterialDefineArgs>,
    ) -> Result<Json<MaterialInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            if a.metal.is_none()
                && a.variation.is_none()
                && a.liquid.is_none()
                && a.transparency.is_none()
                && a.surface.is_none()
                && a.strands.is_none()
            {
                return s.material_define(&a.name, &a.color, a.roughness, a.emission, &a.description);
            }
            let old = s.materials().project().iter().find(|m| m.name == a.name).cloned();
            s.material_define_full(&voxel_api::materials::MaterialSpec {
                surface: a.surface,
                name: a.name,
                color: a.color,
                roughness: a.roughness,
                emission: a.emission,
                metal: a.metal.unwrap_or(old.as_ref().is_some_and(|m| m.metal)),
                variation: a
                    .variation
                    .unwrap_or_else(|| old.as_ref().map_or_else(voxel_api::materials::default_variation, |m| m.variation)),
                liquid: a.liquid.unwrap_or(old.as_ref().is_some_and(|m| m.liquid)),
                transparency: a.transparency.unwrap_or(old.as_ref().map_or(0.0, |m| m.transparency)),
                strands: a.strands.or_else(|| old.as_ref().and_then(|m| m.strands.clone())),
                description: a.description,
            })
        })
        .await
    }

    #[tool(
        description = "Grow real grass blades, leaves or fur on a material, change them, or take them away; works on built-in materials too. They move in the wind (lighting_set: wind, wind_heading), bend under characters, take the material's colour, and are only a look: nothing collides with them. Examples: a wheat field {\"material\": \"wheat\", \"strands\": {\"kind\": \"grass\", \"length\": 0.7, \"density\": 0.6, \"tip_color\": \"#e8cf7a\"}}; a shaggy bear {\"material\": \"bear_brown\", \"strands\": {\"kind\": \"fur\", \"length\": 0.09, \"bend\": 0.8}}; a mown lawn {\"material\": \"grass\", \"strands\": {\"kind\": \"grass\", \"length\": 0.05}}; plain voxels {\"material\": \"leaves\", \"strands\": {\"kind\": \"none\"}}. kind: grass stands on top faces, leaves and fur grow on every open face. Drawn up to 14 m away (32 m on fast computers). Changes every world of the project. Look with render_view close up or material_preview.",
        annotations(idempotent_hint = true)
    )]
    async fn material_strands(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MaterialStrandsArgs>,
    ) -> Result<Json<MaterialInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.material_strands(&a.material, a.strands.as_ref())
        })
        .await
    }

    #[tool(
        description = "Create a world in the open project and open it. Example: {\"name\": \"level-1\", \"generator\": \"flat\", \"params\": {\"height\": 0, \"top\": \"grass\"}}.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn world_create(&self, ct: CancellationToken, Parameters(a): Parameters<WorldCreateArgs>) -> Result<Json<WorldInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.world_create(&a.name, &a.generator, &a.params, a.seed, &a.description, a.make_default)
        })
        .await
    }

    #[tool(
        description = "Worlds in the open project, with which one is open and the default, and deleted worlds in the trash (`trash`, each with deleted_world: true and an id for world_restore). project_overview gives per-world stats.",
        annotations(read_only_hint = true)
    )]
    async fn world_list(&self, ct: CancellationToken) -> Result<Json<Worlds>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(Worlds {
                worlds: s.world_list()?,
                trash: s.world_trash_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Open a world of the project for editing and queries.",
        annotations(idempotent_hint = true)
    )]
    async fn world_open(&self, ct: CancellationToken, Parameters(a): Parameters<NameArgs>) -> Result<Json<WorldInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.world_open(&a.name)).await
    }

    #[tool(
        description = "The open world: generator, seed, spawn point, edit count, checkpoints, and whether you can undo or redo.",
        annotations(read_only_hint = true)
    )]
    async fn world_info(&self, ct: CancellationToken) -> Result<Json<WorldInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, author| s.world_info(author)).await
    }

    #[tool(
        description = "Change the open world with a batch of ops, saved at once and undone as one step. Ops: fill, carve, paint (recolour solid only), replace (one material with another), stamp (place a prefab), sculpt (terrain stroke), texture (paint a pattern of several materials: patches, random, layers, height, slope), scatter (place many prefabs over the ground of an area: trees, rocks), graph (run a procedural graph saved with graph_save over an area), spline (lay a road, path, wall, fence, trench or river along a smooth curve through points, following the ground: {\"op\":\"spline\",\"kind\":\"road\",\"points\":[[0,0,0],[20,0,5],[40,0,30]],\"width\":6}; optional height for walls and fences, depth for trenches and rivers, material, edge_material, closed for a loop, post_spacing, follow_ground false to use the points' own heights for bridges and ramps; up to 256 m long; check it first with spline_preview), fill_water (pour water into a hollow: floods from a point over it up to a level and stops at solid ground, {\"op\":\"fill_water\",\"at\":[10,-1,10],\"level\":-0.25}; refused if the water would run out of its box, default 32 x 32 m around `at` and 8 m deep; check it first with water_preview). The schema lists every field. Shapes: box {min,max}, sphere {center,radius}, cylinder {base,height,radius} (upright), capsule {a,b,radius}. Materials by name (\"rock\") or id. Example: {\"label\":\"hut\",\"ops\":[{\"op\":\"fill\",\"shape\":{\"kind\":\"box\",\"min\":[0,0,0],\"max\":[4,3,4]},\"material\":\"bark\"},{\"op\":\"carve\",\"shape\":{\"kind\":\"box\",\"min\":[0.25,0,0.25],\"max\":[3.75,2.75,3.75]}},{\"op\":\"carve\",\"shape\":{\"kind\":\"box\",\"min\":[1.5,0,-0.1],\"max\":[2.5,2.1,0.5]}}]}",
        annotations(destructive_hint = true, idempotent_hint = false)
    )]
    async fn edit(&self, ct: CancellationToken, Parameters(a): Parameters<EditArgs>) -> Result<Json<EditResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| s.edit(author, &a.ops, a.label.as_deref()))
            .await
    }

    #[tool(description = "Undo your most recent edit batch that is still in effect (other authors' edits are not touched).")]
    async fn undo(&self, ct: CancellationToken) -> Result<Json<UndoResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, author| s.undo(author)).await
    }

    #[tool(description = "Redo the edit batch you most recently undid.")]
    async fn redo(&self, ct: CancellationToken) -> Result<Json<UndoResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, author| s.redo(author)).await
    }

    #[tool(
        description = "Edit batches in the open world, newest first, with author, label and whether each is in effect.",
        annotations(read_only_hint = true)
    )]
    async fn history_list(&self, ct: CancellationToken, Parameters(a): Parameters<HistoryArgs>) -> Result<Json<HistoryPage>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.history(a.limit, a.offset)).await
    }

    #[tool(
        description = "Name the current state of the open world so revert can return to it. Name: a-z, 0-9, '-', '_'. checkpoint_save does the same with a note."
    )]
    async fn history_checkpoint(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<NameArgs>,
    ) -> Result<Json<CheckpointInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| s.checkpoint(author, &a.name))
            .await
    }

    #[tool(
        description = "Same as revert: go back to a checkpoint (or journal entry); every edit batch after it, by anyone, is turned off. Your next undo takes the revert back.",
        annotations(destructive_hint = true)
    )]
    async fn history_revert_to(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<RevertArgs>,
    ) -> Result<Json<RevertResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            s.revert_to(author, a.checkpoint.as_deref(), a.seq)
        })
        .await
    }

    #[tool(
        description = "Make a world with a long edit history fast again without changing any voxel: the journal becomes one entry, and small shape ops are baked into exact 4 m blocks (checked voxel by voxel against the old world before anything is replaced). Undo history and checkpoints before this point are dropped; the old journal is kept under worlds/<name>/history/. Use when world_info suggests it, or after thousands of edits.",
        annotations(destructive_hint = true)
    )]
    async fn world_compact(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<CompactArgs>,
    ) -> Result<Json<voxel_api::compact::CompactReport>, ToolError> {
        self.run(ct, COMPACT_TIMEOUT, move |s, c, author| {
            s.world_compact(author, a.bake, a.max_blocks, c)
        })
        .await
    }

    #[tool(
        description = "Material of the voxel at each point (edits included). No GPU needed.",
        annotations(read_only_hint = true)
    )]
    async fn voxel_get(&self, ct: CancellationToken, Parameters(a): Parameters<PointsArgs>) -> Result<Json<Voxels>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.voxel_get(&a.points).map(|voxels| Voxels { voxels })
        })
        .await
    }

    #[tool(
        description = "Cast a ray and return the first solid voxel: point, face normal, distance, material. Use it to find surfaces, line of sight, or where to place things. Example: {\"origin\": [0, 20, 0], \"direction\": [0, -1, 0]}.",
        annotations(read_only_hint = true)
    )]
    async fn raycast(&self, ct: CancellationToken, Parameters(a): Parameters<RaycastArgs>) -> Result<Json<Raycast>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| {
            s.raycast(a.origin, a.direction, a.max_distance, c).map(|hit| Raycast { hit })
        })
        .await
    }

    #[tool(
        description = "Exact height of the top solid surface at each [x, z], edits included, and its material. Use before placing buildings or props. Example: {\"points\": [[0, 0], [12, -4]]}.",
        annotations(read_only_hint = true)
    )]
    async fn ground_height(&self, ct: CancellationToken, Parameters(a): Parameters<GroundArgs>) -> Result<Json<Ground>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| {
            s.ground_height(&a.points, c).map(|samples| Ground { samples })
        })
        .await
    }

    #[tool(
        description = "Material counts, solid fraction and solid height range inside a box. Large boxes are sampled at a coarser level (reported).",
        annotations(read_only_hint = true)
    )]
    async fn region_stats(&self, ct: CancellationToken, Parameters(a): Parameters<RegionArgs>) -> Result<Json<RegionStats>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| s.region_stats(a.min, a.max, c)).await
    }
}

/// What a client shows the model when it connects: where to start.
const INSTRUCTIONS: &str = "Builds, tests and plays voxel games. Start here:\n\
0. In a project that already exists, pin_list {} first: the owner's pins (notes stuck to places in the editor) say what to work on; pin_show {} draws them on one picture.\n\
1. project_overview {}: the whole project in one call (worlds, assets, tests, open pins, warnings, next steps).\n\
2. world_describe {}: the open world in one call; world_text_map for coordinates; render_view to look.\n\
3. tool_help {\"task\": \"what you want to do\"}: the right tools out of ~150 (tool_help {} is the index; {\"tool\": name} gives inputs and an example).\n\
4. recipe {} (also served as prompts): step-by-step workflows: build_level, fix_pins, playtest, make_game.\n\
5. Read the resource voxel://guide once before building.\n\
6. Check work with world_check / test_save / play_test_save; leave the person a pin with pin_add (capture: true), answer theirs with pin_resolve.\n\
Units are metres, y is up, one voxel is 0.0625 m. Every change is saved at once and can be undone. \
Errors carry a code, the field at fault and a hint: fix the call rather than retrying it unchanged.";

const RESOURCES: [(&str, &str, &str); 4] = [
    (
        "voxel://guide",
        "guide",
        "How to build with this engine: scale, coordinates, workflow, good practice",
    ),
    ("voxel://project", "project", "The open project (same as project_info)"),
    ("voxel://materials", "materials", "Materials you can build with"),
    ("voxel://generators", "generators", "World generators and their settings"),
];

#[tool_handler(router = self.tool_router)]
impl ServerHandler for VoxelServer {
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: rmcp::service::RequestContext<RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        let timing = self
            .call_log
            .as_ref()
            .map(|_| crate::calllog::start(&name, request.arguments.as_ref()));
        // A setting the tool does not have is refused before anything
        // happens: ignored, the call would do something else than asked.
        let unknown = self
            .tool_router
            .get(&name)
            .zip(request.arguments.as_ref())
            .and_then(|(t, a)| crate::argcheck::unknown_setting(&t.input_schema, a));
        if let Some(what) = unknown {
            let text = self.bad_arguments_text(&name, &format!("{what}. Nothing was done"));
            let r = rmcp::model::CallToolResult::error(vec![rmcp::model::ContentBlock::text(text)]).into();
            if let (Some(log), Some(t)) = (&self.call_log, timing) {
                log.write(&t.finish(&r));
            }
            return Ok(r);
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        let mut r = self.tool_router.call(tcc).await?;
        // Arguments that do not fit the tool: say so in plain words, with
        // the inputs and a call to copy, instead of the parser's message.
        if let rmcp::model::CallToolResponse::Complete(res) = &mut r
            && res.is_error == Some(true)
            && let Some(first) = res.content.first()
            && let Some(t) = first.as_text()
            && t.text.starts_with("failed to deserialize parameters:")
        {
            let text = self.bad_arguments_text(&name, &t.text);
            res.content = vec![rmcp::model::ContentBlock::text(text)];
        }
        if let (Some(log), Some(t)) = (&self.call_log, timing) {
            log.write(&t.finish(&r));
        }
        Ok(r)
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new("cubiq", env!("CARGO_PKG_VERSION")).with_title("Cubiq"))
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_prompts(
        &self,
        _r: Option<PaginatedRequestParams>,
        _c: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(ListPromptsResult::with_all_items(crate::onboard_tools::prompt_list()))
    }

    async fn get_prompt(&self, r: GetPromptRequestParams, _c: RequestContext<RoleServer>) -> Result<GetPromptResponse, ErrorData> {
        crate::onboard_tools::prompt_get(&r.name, r.arguments.as_ref()).map(GetPromptResponse::Complete)
    }

    async fn list_resources(
        &self,
        _r: Option<PaginatedRequestParams>,
        _c: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(
            RESOURCES
                .iter()
                .map(|(uri, name, d)| {
                    Resource::new(*uri, *name)
                        .with_description(*d)
                        .with_mime_type(if *uri == "voxel://guide" {
                            "text/markdown"
                        } else {
                            "application/json"
                        })
                })
                .collect(),
        ))
    }

    async fn read_resource(&self, r: ReadResourceRequestParams, _c: RequestContext<RoleServer>) -> Result<ReadResourceResponse, ErrorData> {
        let json = |v: serde_json::Value| serde_json::to_string_pretty(&v).unwrap_or_default();
        let text = match r.uri.as_str() {
            "voxel://guide" => GUIDE.to_string(),
            "voxel://materials" => {
                let h = self.session.clone();
                let list = tokio::task::spawn_blocking(move || h.call(|s| Ok(s.materials().list())))
                    .await
                    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
                match list {
                    Ok(l) => json(serde_json::to_value(l).unwrap_or_default()),
                    Err(e) => json(serde_json::to_value(e).unwrap_or_default()),
                }
            }
            "voxel://generators" => json(serde_json::to_value(voxel_api::generators::list()).unwrap_or_default()),
            "voxel://project" => {
                let h = self.session.clone();
                let info = tokio::task::spawn_blocking(move || h.call(|s| s.project_info()))
                    .await
                    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
                match info {
                    Ok(i) => json(serde_json::to_value(i).unwrap_or_default()),
                    Err(e) => json(serde_json::to_value(e).unwrap_or_default()),
                }
            }
            other => return Err(ErrorData::resource_not_found(format!("no resource {other}"), None)),
        };
        Ok(ReadResourceResponse::Complete(ReadResourceResult::new(vec![
            ResourceContents::text(text, r.uri),
        ])))
    }
}
