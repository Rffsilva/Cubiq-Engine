//! Seeing the world: renders, contact sheets, maps, image comparison,
//! golden images and the live editor viewport.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::{
    CameraPose, CameraSpec, DebugView, Image, RendererInfo, ViewRequest, WorldRef, WorldRenderer, look_angles, project_point,
};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode};

use crate::image as im;
use crate::tools::{ToolError, VoxelServer};

pub(crate) const RENDER_TIMEOUT: Duration = Duration::from_secs(300);
/// Longest side of an image returned inline (vision models downscale
/// anything larger). The saved file keeps full size.
/// Highest a map camera goes above the ground, metres. The renderer keeps
/// the world in boxes round the camera; the biggest reaches about 3 km
/// each way, so a camera higher than this would see nothing below it
/// (large maps came back blank).
const MAP_MAX_HEIGHT_M: f64 = 1500.0;

/// Field of view of a top-down map `size` metres across: narrow (close to
/// a flat plan) while the camera stays below [`MAP_MAX_HEIGHT_M`], wider
/// for big areas so it need not go higher.
fn map_fov(size: f64) -> f64 {
    let narrow = 20.0f64;
    let needed = 2.0 * (size * 0.5 / MAP_MAX_HEIGHT_M).atan().to_degrees();
    narrow.max(needed)
}

/// A map is put together from square pictures this wide, metres, so that
/// each is taken from near enough to show roads and paths, which the
/// coarse far-away world leaves out...
const MAP_TILE_M: f64 = 100.0;
/// ...but at most this many a side.
const MAP_TILES: u32 = 4;

/// Pictures a side of a map `size` metres across and `res` pixels wide.
fn map_tiles(size: f64, res: u32) -> u32 {
    ((size / MAP_TILE_M).ceil() as u32).clamp(1, MAP_TILES.min((res / MIN_SIZE).max(1)))
}

const INLINE_MAX: u32 = 1536;
const MAX_SIZE: u32 = 2048;
const MIN_SIZE: u32 = 64;

pub(crate) fn size(field: &str, v: u32) -> ApiResult<u32> {
    if !(MIN_SIZE..=MAX_SIZE).contains(&v) {
        return Err(ApiError::invalid(field, format!("must be {MIN_SIZE} to {MAX_SIZE} pixels")));
    }
    Ok(v)
}

fn default_w() -> u32 {
    1024
}
fn default_h() -> u32 {
    640
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderViewArgs {
    pub camera: CameraSpec,
    #[serde(default = "default_w")]
    pub width: u32,
    #[serde(default = "default_h")]
    pub height: u32,
    #[serde(default)]
    pub view: DebugView,
    /// Draw the camera position, heading and a compass on the picture.
    #[serde(default = "default_true")]
    pub annotate: bool,
    /// World points to mark and label on the picture, such as
    /// [{"at": [0, 2, 0], "label": "door"}]. Up to 32.
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Also mark the open world's open pins, labelled #id (see pin_list).
    #[serde(default)]
    pub show_pins: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Marker {
    pub at: [f64; 3],
    #[serde(default)]
    pub label: String,
}

/// Cross and label at each marker; markers off-picture are listed in notes.
pub(crate) fn draw_markers(img: &mut Image, c: &CameraPose, markers: &[Marker], notes: &mut Vec<String>) {
    let s = if img.width >= 900 { 2 } else { 1 };
    for (i, m) in markers.iter().enumerate() {
        let name = if m.label.is_empty() {
            format!("{}", i + 1)
        } else {
            m.label.clone()
        };
        match project_point(c, img.width, img.height, DVec3::from_array(m.at)) {
            Some((x, y)) if x >= 0.0 && y >= 0.0 && x < img.width as f64 && y < img.height as f64 => {
                let (x, y) = (x as i32, y as i32);
                let a = 5 * s;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1)] {
                    im::line(img, (x - a + dx, y - a + dy), (x + a + dx, y + a + dy), [255, 40, 200], 1.0);
                    im::line(img, (x - a + dx, y + a + dy), (x + a + dx, y - a + dy), [255, 40, 200], 1.0);
                }
                let tx = (x + a + 3 * s).min(img.width as i32 - im::text_width(&name, s) - 3 * s);
                im::label(img, tx, y - a - 8 * s, &name, s, [255, 140, 230]);
            }
            Some(_) => notes.push(format!("marker '{name}' is outside the picture")),
            None => notes.push(format!("marker '{name}' is behind the camera")),
        }
    }
}

/// A beam, ring, label or rising text placed in the world, to draw over a
/// picture.
#[derive(Clone, Debug)]
pub struct OverlayMark {
    pub kind: voxel_net::marks::MarkKind,
    pub at: [f64; 3],
    pub to: Option<[f64; 3]>,
    pub text: String,
    pub rgb: [u8; 3],
    pub radius: f64,
    /// Line width or text height, pixels at 1080 lines.
    pub width: f32,
}

/// Draw marks scripts put over the world (`game.beam`, `game.ring`,
/// `game.label`, `game.float_text`) as the game window shows them, and
/// what the player holds in the lower right.
pub(crate) fn draw_overlay(img: &mut Image, c: &CameraPose, marks: &[OverlayMark], holding: Option<&str>) {
    use voxel_net::marks::MarkKind;
    let s = if img.width >= 900 { 2 } else { 1 };
    let (w, h) = (img.width, img.height);
    let px = |p: DVec3| project_point(c, w, h, p).map(|(x, y)| (x as i32, y as i32));
    let thick = |img: &mut Image, a: (i32, i32), b: (i32, i32), rgb: [u8; 3], width: f32| {
        let n = ((width * h as f32 / 1080.0).round() as i32).clamp(1, 8);
        for d in 0..n {
            let o = d - n / 2;
            im::line(img, (a.0 + o, a.1), (b.0 + o, b.1), rgb, 1.0);
            im::line(img, (a.0, a.1 + o), (b.0, b.1 + o), rgb, 1.0);
        }
    };
    for m in marks {
        let at = DVec3::from_array(m.at);
        match m.kind {
            MarkKind::Beam => {
                let Some(to) = m.to.map(DVec3::from_array) else { continue };
                // Cut into pieces so a beam partly behind the camera still shows.
                let n = 24;
                let mut last = None;
                for i in 0..=n {
                    let p = px(at + (to - at) * (i as f64 / n as f64));
                    if let (Some(a), Some(b)) = (last, p) {
                        thick(img, a, b, m.rgb, m.width.max(2.0));
                    }
                    last = p;
                }
            }
            MarkKind::Ring => {
                let n = 48;
                let mut last = None;
                for i in 0..=n {
                    let a = i as f64 / n as f64 * std::f64::consts::TAU;
                    let p = px(at + DVec3::new(a.cos(), 0.0, a.sin()) * m.radius);
                    if let (Some(a), Some(b)) = (last, p) {
                        thick(img, a, b, m.rgb, m.width.max(2.0));
                    }
                    last = p;
                }
            }
            // Shines in the picture itself.
            MarkKind::Light => {}
            MarkKind::Label | MarkKind::Text => {
                if let Some((x, y)) = px(at) {
                    let tw = im::text_width(&m.text, s);
                    im::label(img, x - tw / 2 + s, y + s, &m.text, s, [0, 0, 0]);
                    im::label(img, x - tw / 2, y, &m.text, s, m.rgb);
                }
            }
        }
    }
    if let Some(hold) = holding {
        let text = format!("holding: {hold}");
        let tw = im::text_width(&text, s);
        im::label(img, w as i32 - tw - 10 * s, h as i32 - 14 * s, &text, s, [255, 255, 255]);
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ViewSet {
    /// Four views around the target, 90 degrees apart.
    #[default]
    Turntable4,
    /// Eight views around the target, 45 degrees apart.
    Turntable8,
    /// Front, right, back, left at eye level plus one from straight above.
    SidesAndTop,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderViewsArgs {
    /// Point to look at, metres (for example the middle of a building).
    pub target: [f64; 3],
    /// Camera distance from the target, metres.
    pub distance: f64,
    /// Camera height above the target, metres (default: a quarter of the distance).
    #[serde(default)]
    pub elevation: Option<f64>,
    #[serde(default)]
    pub set: ViewSet,
    #[serde(default)]
    pub view: DebugView,
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    #[serde(default = "tile_h")]
    pub tile_height: u32,
}

fn tile_w() -> u32 {
    512
}
fn tile_h() -> u32 {
    320
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderMapArgs {
    /// Centre of the map, [x, z] metres.
    pub center: [f64; 2],
    /// Width and depth covered, metres (8 to 2000).
    pub size: f64,
    /// Image width and height, pixels.
    #[serde(default = "map_res")]
    pub resolution: u32,
    /// shaded (default), albedo (pure material colours) or normals.
    #[serde(default)]
    pub view: DebugView,
    /// Grid lines with coordinates, and a scale bar.
    #[serde(default = "default_true")]
    pub grid: bool,
}

fn map_res() -> u32 {
    1024
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CompareArgs {
    /// First image, a path inside the project (for example from a render result).
    pub a: String,
    /// Second image, same size.
    pub b: String,
    /// Channel difference (0 to 255) below which a pixel counts as unchanged.
    #[serde(default = "eight")]
    pub threshold: u8,
}

fn eight() -> u8 {
    8
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GoldenArgs {
    /// Golden name (a-z, 0-9, '-', '_'); stored in tests/goldens/ in the
    /// project so it is versioned with the game.
    pub name: String,
    /// Camera for a new golden. Omit to reuse the golden's saved camera.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    #[serde(default = "default_w")]
    pub width: u32,
    #[serde(default = "default_h")]
    pub height: u32,
    #[serde(default)]
    pub view: DebugView,
    /// Replace the stored golden with this render.
    #[serde(default)]
    pub update: bool,
    /// Largest share of changed pixels that still passes (default 0.001).
    /// Renders are deterministic on one machine, so the same scene gives the
    /// same picture; a different GPU or driver can shift a few pixels.
    #[serde(default = "one_permille")]
    pub max_changed_fraction: f64,
}

fn one_permille() -> f64 {
    0.001
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CaptureArgs {
    #[serde(default = "default_w")]
    pub max_width: u32,
    #[serde(default = "default_h")]
    pub max_height: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CameraArgs {
    pub camera: CameraSpec,
}

#[derive(Serialize, JsonSchema)]
pub struct Rendered {
    /// Saved PNG, relative to the project folder (full size).
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// Cameras used, in tile order (left to right, top to bottom).
    pub cameras: Vec<CameraPose>,
    pub renderer: RendererInfo,
    /// What the picture shows and how to read it.
    pub notes: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct Compared {
    pub stats: im::DiffStats,
    /// Picture of the difference: changed pixels magenta.
    pub diff_path: String,
}

#[derive(Serialize, JsonSchema)]
pub struct GoldenResult {
    pub name: String,
    pub passed: bool,
    /// "created", "updated", "matched" or "differs".
    pub outcome: String,
    pub golden_path: String,
    pub render_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<im::DiffStats>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct GoldenMeta {
    camera: CameraPose,
    width: u32,
    height: u32,
    view: DebugView,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BookmarkSaveArgs {
    /// Bookmark name (a-z, 0-9, '-', '_').
    pub name: String,
    pub camera: CameraSpec,
}

#[derive(Serialize, JsonSchema)]
pub struct BookmarkEntry {
    pub name: String,
    pub camera: CameraSpec,
}

#[derive(Serialize, JsonSchema)]
pub struct BookmarkList {
    pub world: String,
    pub bookmarks: Vec<BookmarkEntry>,
}

fn bookmark_list(s: &mut voxel_api::Session) -> ApiResult<BookmarkList> {
    Ok(BookmarkList {
        world: s.world_name()?,
        bookmarks: s
            .bookmark_list()?
            .into_iter()
            .map(|(name, p)| BookmarkEntry {
                name,
                camera: CameraSpec {
                    position: p.position,
                    look_at: None,
                    yaw: Some(p.yaw_deg),
                    pitch: Some(p.pitch_deg),
                    fov: Some(p.fov_deg),
                },
            })
            .collect(),
    })
}

#[derive(Serialize, JsonSchema)]
pub struct CameraState {
    pub camera: CameraPose,
}

#[derive(Serialize, JsonSchema)]
pub struct RenderInfo {
    pub headless: Option<RendererInfo>,
    /// True when an editor window is attached and viewport_capture works.
    pub live_view: bool,
}

/// A path inside the project as the tools give it: relative, with `/`
/// on every system (Windows takes `/` too); other paths as they are.
pub(crate) fn rel(root: &Path, p: &Path) -> String {
    match p.strip_prefix(root) {
        Ok(r) => r
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => p.display().to_string(),
    }
}

fn stamp() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{ms}")
}

/// An image result: the picture inline (scaled to fit) plus structured data.
pub(crate) fn image_result<T: Serialize>(img: &Image, data: &T) -> Result<CallToolResult, ToolError> {
    let small = im::fit(img, INLINE_MAX, INLINE_MAX);
    let png = im::encode_png(&small).map_err(ToolError)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
    let json = serde_json::to_value(data).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    let mut r = CallToolResult::success(vec![ContentBlock::image(b64, "image/png"), ContentBlock::text(json.to_string())]);
    r.structured_content = Some(json);
    Ok(r)
}

/// [`image_result`] without the picture: only the structured data.
pub(crate) fn data_result<T: Serialize>(data: &T) -> Result<CallToolResult, ToolError> {
    let json = serde_json::to_value(data).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    let mut r = CallToolResult::success(vec![ContentBlock::text(json.to_string())]);
    r.structured_content = Some(json);
    Ok(r)
}

pub(crate) fn save(dir: &Path, name: &str, img: &Image) -> ApiResult<PathBuf> {
    let p = dir.join(format!("{}-{name}.png", stamp()));
    std::fs::write(&p, im::encode_png(img)?).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
    Ok(p)
}

/// Compass and camera text in the corners.
fn annotate(img: &mut Image, c: &CameraPose, view: DebugView) {
    let s = if img.width >= 900 { 2 } else { 1 };
    let text = format!(
        "POS {:.1} {:.1} {:.1}  YAW {:.0}  PITCH {:.0}  FOV {:.0}",
        c.position[0], c.position[1], c.position[2], c.yaw_deg, c.pitch_deg, c.fov_deg
    );
    im::label(img, 6 * s, img.height as i32 - 12 * s, &text, s, [255, 255, 255]);
    if view != DebugView::Shaded {
        im::label(img, 6 * s, 6 * s, &format!("{view:?}"), s, [255, 220, 120]);
    }
    // Compass: which way the camera faces. Yaw 0 = +x, 90 = +z.
    let dir = match ((c.yaw_deg.rem_euclid(360.0) + 22.5) / 45.0) as i32 % 8 {
        0 => "+X",
        1 => "+X+Z",
        2 => "+Z",
        3 => "-X+Z",
        4 => "-X",
        5 => "-X-Z",
        6 => "-Z",
        _ => "+X-Z",
    };
    let t = format!("FACING {dir}");
    im::label(img, img.width as i32 - im::text_width(&t, s) - 6 * s, 6 * s, &t, s, [180, 220, 255]);
}

impl VoxelServer {
    pub(crate) fn renderer(&self) -> ApiResult<Arc<dyn WorldRenderer>> {
        self.renderer_opt().ok_or_else(|| {
            ApiError::new(ErrorCode::GpuUnavailable, "this server has no renderer")
                .with_hint("start it with `cubiq mcp` from the engine, or connect to the editor")
        })
    }

    /// Render views of the open world off the session thread. Returns the
    /// images plus the project folder and renders folder.
    async fn render_views_inner(
        &self,
        ct: CancellationToken,
        views: Vec<ViewRequest>,
    ) -> ApiResult<(Vec<Image>, PathBuf, PathBuf, RendererInfo)> {
        self.render_world_views(ct, None, views).await
    }

    /// A picture's background for screens: the open world from `view`, or
    /// one colour, for which nothing is drawn and no graphics are needed.
    pub(crate) async fn backdrop(
        &self,
        ct: CancellationToken,
        view: ViewRequest,
        plain: Option<[u8; 3]>,
    ) -> ApiResult<(Image, PathBuf, PathBuf, RendererInfo)> {
        if let Some(rgb) = plain {
            let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("renders")?))).await?;
            let info = RendererInfo {
                kind: "none (plain background)".into(),
                gpu: String::new(),
                backend: String::new(),
                software: false,
            };
            return Ok((crate::image::blank(view.width, view.height, rgb), root, dir, info));
        }
        let (mut images, root, dir, info) = self.render_world_views(ct, None, vec![view]).await?;
        Ok((images.remove(0), root, dir, info))
    }

    /// Render views of `world`, or of the open world when None.
    pub(crate) async fn render_world_views(
        &self,
        ct: CancellationToken,
        world: Option<WorldRef>,
        views: Vec<ViewRequest>,
    ) -> ApiResult<(Vec<Image>, PathBuf, PathBuf, RendererInfo)> {
        let r = self.renderer()?;
        let (world, root, dir): (WorldRef, PathBuf, PathBuf) = self
            .session_call(move |s| {
                let w = match world {
                    Some(w) => w,
                    None => s.world_ref()?,
                };
                Ok((w, s.project_root()?, s.output_dir("renders")?))
            })
            .await?;
        let cancel = Cancel::new(Some(RENDER_TIMEOUT));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let info = r.info();
        let res = tokio::task::spawn_blocking(move || r.render(&world, &views, &cancel)).await;
        watcher.abort();
        let images = res.map_err(|e| ApiError::internal(e.to_string()))??;
        Ok((images, root, dir, info))
    }

    /// Render a golden view and compare (or store) it.
    pub(crate) async fn golden_inner(&self, ct: CancellationToken, a: GoldenArgs) -> ApiResult<(Image, GoldenResult)> {
        voxel_project::validate_name("golden", &a.name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let root = self.session_call(|s| s.project_root()).await?;
        let gdir = root.join("tests").join("goldens");
        std::fs::create_dir_all(&gdir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        let (gpng, gmeta) = (gdir.join(format!("{}.png", a.name)), gdir.join(format!("{}.json", a.name)));
        let exists = gpng.exists() && gmeta.exists();
        let meta = match (&a.camera, exists) {
            (Some(c), _) => GoldenMeta {
                camera: c.resolve("camera")?,
                width: size("width", a.width)?,
                height: size("height", a.height)?,
                view: a.view,
            },
            (None, true) => serde_json::from_slice(&std::fs::read(&gmeta).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?)
                .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", gmeta.display())))?,
            (None, false) => {
                return Err(
                    ApiError::new(ErrorCode::NotFound, format!("golden '{}' does not exist yet", a.name))
                        .with_field("camera")
                        .with_hint("call golden_check with a camera to create it"),
                );
            }
        };
        let req = ViewRequest {
            camera: meta.camera,
            width: meta.width,
            height: meta.height,
            view: meta.view,
            frames: None,
        };
        let (mut imgs, root, dir, _) = self.render_views_inner(ct, vec![req]).await?;
        let img = imgs.remove(0);
        let render_path = save(&dir, &format!("golden-{}", a.name), &img)?;
        let write_golden = || -> ApiResult<()> {
            voxel_project::fsutil::atomic_write(&gpng, &im::encode_png(&img)?)?;
            voxel_project::fsutil::atomic_write(&gmeta, serde_json::to_string_pretty(&meta).unwrap().as_bytes())?;
            Ok(())
        };
        if !exists || a.update {
            write_golden()?;
            return Ok((
                img.clone(),
                GoldenResult {
                    name: a.name.clone(),
                    passed: true,
                    outcome: if exists { "updated" } else { "created" }.into(),
                    golden_path: rel(&root, &gpng),
                    render_path: rel(&root, &render_path),
                    diff_path: None,
                    stats: None,
                },
            ));
        }
        let golden = im::decode_png(&std::fs::read(&gpng).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?)?;
        let (stats, pic) = im::diff(&golden, &img, 16)?;
        let diff_path = save(&dir, &format!("golden-{}-diff", a.name), &pic)?;
        let passed = stats.changed_fraction <= a.max_changed_fraction;
        Ok((
            pic,
            GoldenResult {
                name: a.name.clone(),
                passed,
                outcome: if passed { "matched" } else { "differs" }.into(),
                golden_path: rel(&root, &gpng),
                render_path: rel(&root, &render_path),
                diff_path: Some(rel(&root, &diff_path)),
                stats: Some(stats),
            },
        ))
    }
}

#[tool_router(router = render_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Render a picture of the open world from a camera and return it. Camera: {position, look_at} or {position, yaw, pitch}; yaw 0 faces +x, 90 faces +z; negative pitch looks down. Views: shaded (default), albedo (material colours), normals, ambient_occlusion, shadow, bounced_light (light from the sky and other surfaces only), distance, levels, step_heat_map, fallback. The full-size PNG is saved in the project's .voxel/renders. Add markers [{at, label}] to label world points on the picture, and show_pins=true to mark the open pins; use pixel_pick to go from a pixel back to the world. Example: {\"camera\": {\"position\": [-14, 9, -18], \"look_at\": [0, 2, 12]}, \"width\": 960, \"height\": 600}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn render_view(&self, ct: CancellationToken, Parameters(a): Parameters<RenderViewArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let camera = a.camera.resolve("camera")?;
            let req = ViewRequest {
                camera,
                width: size("width", a.width)?,
                height: size("height", a.height)?,
                view: a.view,
                frames: None,
            };
            if a.markers.len() > 32 {
                return Err(ApiError::invalid("markers", "at most 32 markers"));
            }
            let mut markers = a.markers.clone();
            if a.show_pins {
                markers.extend(self.open_pin_markers().await?);
            }
            let (mut imgs, root, dir, info) = self.render_views_inner(ct, vec![req]).await?;
            let mut img = imgs.remove(0);
            let mut marker_notes = Vec::new();
            draw_markers(&mut img, &camera, &markers, &mut marker_notes);
            if a.annotate {
                annotate(&mut img, &camera, a.view);
            }
            let path = save(&dir, "view", &img)?;
            Ok::<_, ApiError>((
                img,
                Rendered {
                    path: rel(&root, &path),
                    width: a.width,
                    height: a.height,
                    cameras: vec![camera],
                    notes: {
                        let mut n = marker_notes;
                        if info.software {
                            n.push("rendered on a software GPU: correct but slow".into());
                        }
                        n
                    },
                    renderer: info,
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Several views of one place in a single labelled contact sheet: a turntable around a target (4 or 8 views) or the four sides plus top. Best way to check a building or object from all sides in one call.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn render_views(&self, ct: CancellationToken, Parameters(a): Parameters<RenderViewsArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let t = voxel_api::ops::finite3_pub("target", a.target)?;
            if !(a.distance.is_finite() && (0.5..=2000.0).contains(&a.distance)) {
                return Err(ApiError::invalid("distance", "must be 0.5 to 2000 m"));
            }
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            let elev = a.elevation.unwrap_or(a.distance * 0.25);
            let ring = |n: usize| -> Vec<(DVec3, String)> {
                (0..n)
                    .map(|i| {
                        let ang = (i as f64) * std::f64::consts::TAU / n as f64;
                        let p = t + DVec3::new(ang.cos() * a.distance, elev, ang.sin() * a.distance);
                        (p, format!("FROM {:.0} DEG", ang.to_degrees()))
                    })
                    .collect()
            };
            let mut eyes = match a.set {
                ViewSet::Turntable4 => ring(4),
                ViewSet::Turntable8 => ring(8),
                ViewSet::SidesAndTop => {
                    let mut v = ring(4);
                    for (e, name) in v.iter_mut().zip(["FROM +X", "FROM +Z", "FROM -X", "FROM -Z"]) {
                        e.1 = name.into();
                    }
                    v.push((t + DVec3::new(0.0, a.distance, 0.0001), "TOP (UP = -Z)".into()));
                    v
                }
            };
            let views: Vec<ViewRequest> = eyes
                .iter()
                .map(|(p, _)| {
                    let (yaw, pitch) = if (p - t).length() < 1e-6 {
                        (0.0, -89.0)
                    } else {
                        look_angles(t - *p)
                    };
                    let (yaw, pitch) = if pitch < -88.0 { (-90.0, -89.0) } else { (yaw, pitch) };
                    ViewRequest {
                        camera: CameraPose {
                            position: p.to_array(),
                            yaw_deg: yaw,
                            pitch_deg: pitch,
                            fov_deg: 60.0,
                        },
                        width: tw,
                        height: th,
                        view: a.view,
                        frames: None,
                    }
                })
                .collect();
            let cams: Vec<CameraPose> = views.iter().map(|v| v.camera).collect();
            let (imgs, root, dir, info) = self.render_views_inner(ct, views).await?;
            let tiles: Vec<(Image, String)> = imgs.into_iter().zip(eyes.drain(..).map(|e| e.1)).collect();
            let cols = if tiles.len() > 4 { 4 } else { 2 };
            let sheet = im::contact_sheet(&tiles, cols);
            let path = save(&dir, "views", &sheet)?;
            Ok((
                sheet.clone(),
                Rendered {
                    path: rel(&root, &path),
                    width: sheet.width,
                    height: sheet.height,
                    cameras: cams,
                    renderer: info,
                    notes: vec![format!(
                        "tiles left to right, top to bottom, {cols} per row; each is labelled with where the camera stands"
                    )],
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Top-down map of an area with a coordinate grid and scale bar: up is -z, right is +x. Use albedo to see materials (roads, water, buildings) without shading. Good for layouts, paths and placement.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    pub(crate) async fn render_map(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<RenderMapArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let go = async {
            voxel_api::ops::finite3_pub("center", [a.center[0], 0.0, a.center[1]])?;
            if !(a.size.is_finite() && (8.0..=2000.0).contains(&a.size)) {
                return Err(ApiError::invalid("size", "must be 8 to 2000 m"));
            }
            let res = size("resolution", a.resolution)?;
            // Every tile shows whole pixels of the same size as the map's.
            let n = map_tiles(a.size, res);
            let px = res.div_ceil(n);
            let metre = a.size / res as f64;
            let across = px as f64 * metre;
            let fov = map_fov(across);
            let ground: f64 = {
                let pts = vec![[a.center[0], a.center[1]]];
                let g = self
                    .session_call(move |s| s.ground_height(&pts, &Cancel::new(Some(Duration::from_secs(30)))))
                    .await?;
                g[0].height.unwrap_or(0.0)
            };
            let h = (across * 0.5) / (fov.to_radians() * 0.5).tan();
            let first = [0, 1].map(|i| a.center[i] - a.size * 0.5 + across * 0.5);
            let views: Vec<ViewRequest> = (0..n * n)
                .map(|i| ViewRequest {
                    camera: CameraPose {
                        position: [
                            first[0] + (i % n) as f64 * across,
                            ground + h,
                            first[1] + (i / n) as f64 * across + 0.001,
                        ],
                        yaw_deg: -90.0,
                        pitch_deg: -89.9,
                        fov_deg: fov as f32,
                    },
                    width: px,
                    height: px,
                    view: a.view,
                    frames: None,
                })
                .collect();
            let cameras = views.iter().map(|v| v.camera).collect();
            // From so high up fog would hide the ground.
            let mut world = self.session_call(|s| s.world_ref()).await?;
            world.light.fog_m = 1.0e6;
            world.light.fog_height = 0.0;
            world.light.fog_sun = 0.0;
            let (tiles, root, dir, info) = self.render_world_views(ct, Some(world), views).await?;
            let mut img = im::blank(res, res, [0, 0, 0]);
            for (i, t) in tiles.iter().enumerate() {
                let (x0, y0) = (i as u32 % n * px, i as u32 / n * px);
                let wide = (res.saturating_sub(x0)).min(px) as usize * 4;
                for y in 0..px.min(res.saturating_sub(y0)) {
                    let (from, to) = ((y * px * 4) as usize, (((y0 + y) * res + x0) * 4) as usize);
                    img.rgba[to..to + wide].copy_from_slice(&t.rgba[from..from + wide]);
                }
            }
            if a.grid {
                draw_grid(&mut img, a.center, a.size);
            }
            let path = save(&dir, "map", &img)?;
            Ok((
                img,
                Rendered {
                    path: rel(&root, &path),
                    width: res,
                    height: res,
                    cameras,
                    renderer: info,
                    notes: vec![
                        format!(
                            "covers x {:.1} to {:.1}, z {:.1} to {:.1} at ground level {ground:.1} m",
                            a.center[0] - a.size / 2.0,
                            a.center[0] + a.size / 2.0,
                            a.center[1] - a.size / 2.0,
                            a.center[1] + a.size / 2.0
                        ),
                        format!(
                            "up is -z, right is +x; {n} x {n} pictures from {h:.0} m above the ground, field of view {fov:.0} degrees: tall things look slightly larger than their footprint and lean out from the middle of their picture (perspective)"
                        ),
                        format!(
                            "one pixel is {metre:.2} m, fog is left out; paths narrower than about two pixels may not show: use a smaller size for them"
                        ),
                    ],
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Compare two images (paths inside the project, e.g. two renders before and after an edit). Returns how much changed, where, and a picture with changed pixels in magenta.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Compared>()
    )]
    async fn image_compare(&self, Parameters(a): Parameters<CompareArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("renders")?))).await?;
            let load = |field: &str, p: &str| -> ApiResult<Image> {
                let full = voxel_project::fsutil::resolve_inside(&root, p).map_err(|e| ApiError::from(e).with_field(field))?;
                let bytes = std::fs::read(&full).map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{p}: {e}")).with_field(field))?;
                im::decode_png(&bytes).map_err(|e| e.with_field(field))
            };
            let (x, y) = (load("a", &a.a)?, load("b", &a.b)?);
            let (stats, pic) = im::diff(&x, &y, a.threshold)?;
            let path = save(&dir, "diff", &pic)?;
            Ok((
                pic,
                Compared {
                    stats,
                    diff_path: rel(&root, &path),
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Visual regression test: render a named view and compare it with the stored golden image in tests/goldens/ (create it the first time, or with update=true). Pass/fail plus a difference picture. Use after changes to confirm nothing else moved.",
        output_schema = schema_for_output::<GoldenResult>()
    )]
    async fn golden_check(&self, ct: CancellationToken, Parameters(a): Parameters<GoldenArgs>) -> Result<CallToolResult, ToolError> {
        let go = self.golden_inner(ct, a);
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Screenshot of the editor window's viewport exactly as the person sees it (only when connected to the editor). Use to see what they are looking at or to check their view after your edits.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn viewport_capture(&self, Parameters(a): Parameters<CaptureArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let live = self.live_view()?;
            let (w, h) = (size("max_width", a.max_width)?, size("max_height", a.max_height)?);
            let l2 = live.clone();
            let (img, cam) = tokio::task::spawn_blocking(move || Ok::<_, ApiError>((l2.capture(w, h)?, l2.camera()?)))
                .await
                .map_err(|e| ApiError::internal(e.to_string()))??;
            let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("captures")?))).await?;
            let path = save(&dir, "viewport", &img)?;
            Ok((
                img.clone(),
                Rendered {
                    path: rel(&root, &path),
                    width: img.width,
                    height: img.height,
                    cameras: vec![cam],
                    renderer: RendererInfo {
                        kind: "editor viewport".into(),
                        gpu: String::new(),
                        backend: String::new(),
                        software: false,
                    },
                    notes: vec![],
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Move the editor viewport's camera (only when connected to the editor), for example to show the person what you built."
    )]
    async fn viewport_camera_set(&self, Parameters(a): Parameters<CameraArgs>) -> Result<rmcp::Json<CameraState>, ToolError> {
        let pose = a.camera.resolve("camera").map_err(ToolError)?;
        let live = self.live_view().map_err(ToolError)?;
        tokio::task::spawn_blocking(move || live.set_camera(pose))
            .await
            .map_err(|e| ToolError(ApiError::internal(e.to_string())))?
            .map_err(ToolError)?;
        Ok(rmcp::Json(CameraState { camera: pose }))
    }

    #[tool(
        description = "The editor viewport's current camera (only when connected to the editor).",
        annotations(read_only_hint = true)
    )]
    async fn viewport_camera_get(&self) -> Result<rmcp::Json<CameraState>, ToolError> {
        let live = self.live_view().map_err(ToolError)?;
        let camera = tokio::task::spawn_blocking(move || live.camera())
            .await
            .map_err(|e| ToolError(ApiError::internal(e.to_string())))?
            .map_err(ToolError)?;
        Ok(rmcp::Json(CameraState { camera }))
    }

    #[tool(
        description = "Save a named camera for the open world (in the project's cameras.toml, shared with the editor), replacing one of the same name. Use for views you check often: the level entrance, a building's front."
    )]
    async fn camera_bookmark_save(&self, Parameters(a): Parameters<BookmarkSaveArgs>) -> Result<rmcp::Json<BookmarkList>, ToolError> {
        self.session_call(move |s| {
            let pose = a.camera.resolve("camera")?;
            s.bookmark_save(&a.name, &pose)?;
            bookmark_list(s)
        })
        .await
        .map(rmcp::Json)
        .map_err(ToolError)
    }

    #[tool(
        description = "Saved cameras for the open world. Each `camera` can be passed as is to render_view, golden_check, perf_probe or viewport_camera_set.",
        annotations(read_only_hint = true)
    )]
    async fn camera_bookmark_list(&self) -> Result<rmcp::Json<BookmarkList>, ToolError> {
        self.session_call(bookmark_list).await.map(rmcp::Json).map_err(ToolError)
    }

    #[tool(
        description = "Which renderer this server has (GPU name, software or not) and whether an editor viewport is attached.",
        annotations(read_only_hint = true)
    )]
    async fn render_info(&self) -> Result<rmcp::Json<RenderInfo>, ToolError> {
        Ok(rmcp::Json(RenderInfo {
            headless: self.renderer_opt().map(|r| r.info()),
            live_view: self.live_view().is_ok(),
        }))
    }
}

/// Grid lines at a round spacing with coordinate labels, plus a scale bar.
fn draw_grid(img: &mut Image, center: [f64; 2], size: f64) {
    let (w, h) = (img.width as f64, img.height as f64);
    let raw = size / 6.0;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag);
    let x0 = center[0] - size / 2.0;
    let z0 = center[1] - size / 2.0;
    let to_px = |x: f64| (x - x0) / size * w;
    let to_py = |z: f64| (z - z0) / size * h;
    let s = if img.width >= 900 { 2 } else { 1 };
    let mut gx = (x0 / step).ceil() * step;
    while gx <= x0 + size {
        let px = to_px(gx) as i32;
        im::line(img, (px, 0), (px, h as i32 - 1), [255, 255, 255], 0.35);
        im::label(img, px + 3 * s, 4 * s, &format!("X {gx:.0}"), s, [255, 255, 255]);
        gx += step;
    }
    let mut gz = (z0 / step).ceil() * step;
    while gz <= z0 + size {
        let py = to_py(gz) as i32;
        im::line(img, (0, py), (w as i32 - 1, py), [255, 255, 255], 0.35);
        im::label(img, 4 * s, py + 3 * s, &format!("Z {gz:.0}"), s, [255, 255, 255]);
        gz += step;
    }
    // Scale bar, bottom right.
    let bar = (step / size * w) as i32;
    let (bx, by) = (w as i32 - bar - 20 * s, h as i32 - 20 * s);
    im::fill_rect(img, bx, by, bar, 3 * s, [255, 255, 255], 1.0);
    let t = format!("{step:.0} M");
    im::label(img, bx + bar / 2 - im::text_width(&t, s) / 2, by - 12 * s, &t, s, [255, 255, 255]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_maps_keep_the_camera_low() {
        for size in [8.0, 100.0, 500.0, 1000.0, 2000.0] {
            let fov = map_fov(size);
            let h = (size * 0.5) / (fov.to_radians() * 0.5).tan();
            assert!(h <= MAP_MAX_HEIGHT_M + 1e-6, "size {size}: {h} m up");
            assert!((20.0..90.0).contains(&fov), "size {size}: fov {fov}");
        }
        // Small maps stay nearly flat, as before.
        assert_eq!(map_fov(400.0), 20.0);
    }
}
