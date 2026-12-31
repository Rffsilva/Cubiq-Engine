//! Seeing motion and change. Recordings of a running game, of a camera
//! path and of the editor viewport come back as one labelled contact sheet
//! (every frame in a grid, so an agent sees the whole sequence in one
//! image) plus an animated GIF for the person. `edit_preview` shows an edit
//! before and after, side by side, with what changed highlighted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ops::EditOp;
use voxel_api::render::{CameraPose, CameraSpec, DebugView, Image, RendererInfo, ViewRequest, WorldRef, look_angles, project_point};
use voxel_api::session::{EditResult, UndoResult};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode, Event};
use voxel_cutscene::Cutscene;

use crate::image as im;
use crate::play::{BotInput, EventLine, StepReport, StepSpec, Until};
use crate::play_tools::entity_markers;
use crate::render_tools::{Marker, RENDER_TIMEOUT, draw_markers, image_result, rel, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Most frames in one recording.
pub const MAX_FRAMES: usize = 48;

fn tile_w() -> u32 {
    320
}
fn tile_h() -> u32 {
    200
}
fn yes() -> bool {
    true
}
fn frames_24() -> usize {
    24
}
fn frames_16() -> usize {
    16
}
fn frames_12() -> usize {
    12
}
fn ms_500() -> u64 {
    500
}
fn one() -> f64 {
    1.0
}
fn follow_distance() -> f64 {
    6.0
}
fn follow_height() -> f64 {
    3.0
}
fn eight() -> u8 {
    8
}
fn panel_w() -> u32 {
    480
}
fn panel_h() -> u32 {
    300
}

/// Frame size and the animation for the person.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FrameOptions {
    /// Width of each frame, pixels (64 to 2048, default 320).
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    /// Height of each frame, pixels (64 to 2048, default 200).
    #[serde(default = "tile_h")]
    pub tile_height: u32,
    /// Also save an animated GIF (default true): the file to show a person.
    #[serde(default = "yes")]
    pub gif: bool,
    /// Milliseconds each GIF frame shows (20 to 5000). Default: real time
    /// between frames, kept between 80 and 1000.
    #[serde(default)]
    pub gif_frame_ms: Option<u32>,
}

impl FrameOptions {
    fn validate(&self) -> ApiResult<(u32, u32)> {
        if let Some(ms) = self.gif_frame_ms
            && !(20..=5000).contains(&ms)
        {
            return Err(ApiError::invalid("gif_frame_ms", "20 to 5000"));
        }
        Ok((size("tile_width", self.tile_width)?, size("tile_height", self.tile_height)?))
    }
}

/// A camera circling a point.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct OrbitSpec {
    /// Point to circle and look at, metres.
    pub target: [f64; 3],
    /// Distance from the target, metres (0.5 to 2000).
    pub distance: f64,
    /// Height above the target, metres (default: a third of the distance).
    #[serde(default)]
    pub elevation: Option<f64>,
    /// Turns over the whole recording (default 1; negative turns the
    /// other way).
    #[serde(default = "one")]
    pub turns: f64,
    /// Where it starts, degrees around the target: 0 is on the +x side,
    /// 90 on the +z side.
    #[serde(default)]
    pub start_deg: f64,
    /// Horizontal field of view, degrees (default 60).
    #[serde(default)]
    pub fov: Option<f64>,
}

impl OrbitSpec {
    fn validate(&self, field: &str) -> ApiResult<()> {
        voxel_api::ops::finite3_pub(&format!("{field}.target"), self.target)?;
        if !(self.distance.is_finite() && (0.5..=2000.0).contains(&self.distance)) {
            return Err(ApiError::invalid(format!("{field}.distance"), "0.5 to 2000 m"));
        }
        for (f, v) in [
            ("elevation", self.elevation.unwrap_or(0.0)),
            ("turns", self.turns),
            ("start_deg", self.start_deg),
        ] {
            if !v.is_finite() || v.abs() > 1e5 {
                return Err(ApiError::invalid(format!("{field}.{f}"), "must be a finite number"));
            }
        }
        if let Some(f) = self.fov
            && !(10.0..=150.0).contains(&f)
        {
            return Err(ApiError::invalid(format!("{field}.fov"), "10 to 150 degrees"));
        }
        Ok(())
    }

    /// The camera at `u` (0 at the start, 1 after `turns` turns).
    fn pose(&self, u: f64) -> CameraPose {
        let t = DVec3::from_array(self.target);
        let a = (self.start_deg + 360.0 * self.turns * u).to_radians();
        let e = self.elevation.unwrap_or(self.distance / 3.0);
        let p = t + DVec3::new(a.cos() * self.distance, e, a.sin() * self.distance);
        look_from(p, t, self.fov.unwrap_or(60.0))
    }
}

fn look_from(p: DVec3, t: DVec3, fov: f64) -> CameraPose {
    let (yaw, pitch) = if (t - p).length() < 1e-6 {
        (0.0, -89.0)
    } else {
        look_angles(t - p)
    };
    CameraPose {
        position: p.to_array(),
        yaw_deg: yaw,
        pitch_deg: pitch.clamp(-89.0, 89.0),
        fov_deg: fov as f32,
    }
}

/// Where a game recording looks from.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RecordCamera {
    /// Through a bot's eyes, as that player sees the game.
    Bot { bot: String },
    /// Third person: behind and above a bot, looking at it.
    Follow {
        bot: String,
        /// Metres behind (default 6).
        #[serde(default = "follow_distance")]
        distance: f64,
        /// Metres above the bot's eyes (default 3).
        #[serde(default = "follow_height")]
        height: f64,
    },
    /// A camera that stays put.
    Fixed { camera: CameraSpec },
    /// Circling a point while the game runs.
    Orbit(OrbitSpec),
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FrameInfo {
    pub index: usize,
    /// Game tick of the frame (game recordings).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// Seconds from the first frame (game time, path time or real time).
    pub time_s: f64,
    pub camera: CameraPose,
    /// Share of pixels that differ from the previous frame (0 for the
    /// first): 0 everywhere means nothing visible moved.
    pub changed: f64,
    /// What happened since the previous frame (game events).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Recording {
    /// Contact sheet PNG, relative to the project folder: every frame,
    /// left to right then top to bottom, each captioned with its time.
    pub sheet_path: String,
    /// Animated GIF to show a person, relative to the project folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gif_path: Option<String>,
    pub columns: u32,
    pub frames: Vec<FrameInfo>,
    pub renderer: RendererInfo,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlayRecording {
    #[serde(flatten)]
    pub recording: Recording,
    /// The step, as play_step reports it.
    pub report: StepReport,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayRecordArgs {
    /// Ticks to run (30 per second), 1 to 9000, as in play_step.
    pub ticks: u64,
    /// What bots do, as in play_step; bots not listed stand still.
    #[serde(default)]
    pub inputs: Vec<BotInput>,
    /// End early, as in play_step.
    #[serde(default)]
    pub until: Option<Until>,
    /// Ticks between frames. Default: spread `max_frames` over `ticks`.
    #[serde(default)]
    pub every: Option<u64>,
    /// Most frames (2 to 48, default 24), counting the first (before the
    /// step) and the last (when it ends).
    #[serde(default = "frames_24")]
    pub max_frames: usize,
    /// Where to look from. Default: follow the first bot that has an input
    /// (or the first bot). {"mode": "bot", "bot": "ana"} sees through its
    /// eyes; {"mode": "follow", "bot": "ana"} from behind it; {"mode":
    /// "fixed", "camera": {...}}; {"mode": "orbit", "target": [...],
    /// "distance": 20}.
    #[serde(default)]
    pub camera: Option<RecordCamera>,
    /// Label the game's entities (players, triggers, props) over each
    /// frame (default true). Characters, props and debris are drawn as
    /// their 3D models either way; the labels name them.
    #[serde(default = "yes")]
    pub mark_entities: bool,
    /// Draw each bot's path so far as a coloured line (default true).
    #[serde(default = "yes")]
    pub trails: bool,
    #[serde(default)]
    pub view: DebugView,
    #[serde(flatten)]
    pub out: FrameOptions,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderPathArgs {
    /// Camera keys, as cutscenes take them: [{"t": 0, "pos": [...],
    /// "look_at": [...]}, {"t": 4, ...}] (fov, cut, hold optional), flown
    /// smoothly. Give one of keys, orbit or cutscene.
    #[serde(default)]
    pub keys: Option<Vec<voxel_cutscene::Key>>,
    /// Circle a point instead.
    #[serde(default)]
    pub orbit: Option<OrbitSpec>,
    /// Or fly the camera of a saved cutscene, by name.
    #[serde(default)]
    pub cutscene: Option<String>,
    /// Frames (2 to 48, default 16).
    #[serde(default = "frames_16")]
    pub frames: usize,
    /// Seconds an orbit takes, for the animation's timing (default 8).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Start slowly and come to rest at the end (keys only; default true).
    #[serde(default)]
    pub ease: Option<bool>,
    /// World points to mark and label in every frame. Up to 32.
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub view: DebugView,
    #[serde(flatten)]
    pub out: FrameOptions,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ViewportRecordArgs {
    /// Frames to take (2 to 48, default 12).
    #[serde(default = "frames_12")]
    pub frames: usize,
    /// Milliseconds between frames (50 to 10000, default 500).
    #[serde(default = "ms_500")]
    pub interval_ms: u64,
    #[serde(flatten)]
    pub out: FrameOptions,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditPreviewArgs {
    /// Edit ops, exactly as `edit` takes them (1 to 1000).
    pub ops: Vec<EditOp>,
    /// Label for the history.
    #[serde(default)]
    pub label: Option<String>,
    /// Where to look from. Default: a three-quarter view framing what the
    /// edit changes.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Size of each panel (default 480 x 300).
    #[serde(default = "panel_w")]
    pub width: u32,
    #[serde(default = "panel_h")]
    pub height: u32,
    #[serde(default)]
    pub view: DebugView,
    /// Keep the edit (default false: it is undone after the pictures, so
    /// the world is as it was; the journal records both).
    #[serde(default)]
    pub keep: bool,
    /// Channel difference (0 to 255) below which a pixel counts as
    /// unchanged (default 8).
    #[serde(default = "eight")]
    pub threshold: u8,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EditPreview {
    /// Before, after (change boxed) and difference (changed pixels
    /// magenta), side by side; relative to the project folder.
    pub sheet_path: String,
    pub before_path: String,
    pub after_path: String,
    pub stats: im::DiffStats,
    /// The edit as applied.
    pub edit: EditResult,
    /// True when the edit stays in the world.
    pub kept: bool,
    /// The undo that took it back out, when not kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<UndoResult>,
    pub camera: CameraPose,
    pub notes: Vec<String>,
}

/// One frame before captions: the picture, its caption and its facts.
struct Frame {
    img: Image,
    caption: String,
    info: FrameInfo,
}

pub(crate) fn stamp() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{ms}")
}

fn write(path: &Path, bytes: &[u8]) -> ApiResult<()> {
    std::fs::write(path, bytes).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))
}

/// Same size as (`w`, `h`): scaled to fit and centred on black.
fn pad_to(img: &Image, w: u32, h: u32) -> Image {
    if (img.width, img.height) == (w, h) {
        return img.clone();
    }
    let f = im::fit(img, w, h);
    let mut out = im::blank(w, h, [0, 0, 0]);
    let (ox, oy) = ((w - f.width) / 2, (h - f.height) / 2);
    for y in 0..f.height {
        let s = (y * f.width * 4) as usize;
        let d = (((oy + y) * w + ox) * 4) as usize;
        out.rgba[d..d + (f.width * 4) as usize].copy_from_slice(&f.rgba[s..s + (f.width * 4) as usize]);
    }
    out
}

/// Turn frames into the contact sheet and GIF, save both in `dir`, and
/// say what was made.
#[allow(clippy::too_many_arguments)]
fn finish(
    mut frames: Vec<Frame>,
    title: &str,
    name: &str,
    out: &FrameOptions,
    default_frame_ms: f64,
    root: &Path,
    dir: &Path,
    renderer: RendererInfo,
    mut notes: Vec<String>,
) -> ApiResult<(Image, Recording)> {
    let (w, h) = (frames[0].img.width, frames[0].img.height);
    for f in frames.iter_mut() {
        f.img = pad_to(&f.img, w, h);
    }
    for i in 1..frames.len() {
        let (s, _) = im::diff(&frames[i - 1].img, &frames[i].img, 8)?;
        frames[i].info.changed = s.changed_fraction;
    }
    if frames.len() > 1 && frames[1..].iter().all(|f| f.info.changed == 0.0) {
        notes.push("no frame differs from the one before: nothing visible moved".into());
    }
    let tiles: Vec<(Image, String)> = frames.iter().map(|f| (f.img.clone(), f.caption.clone())).collect();
    let columns = im::sheet_columns(tiles.len());
    let sheet = im::with_title(&im::contact_sheet(&tiles, columns), title);
    let base = format!("{}-{name}", stamp());
    let sheet_path = dir.join(format!("{base}.png"));
    write(&sheet_path, &im::encode_png(&sheet)?)?;
    let gif_path = if out.gif {
        let ms = out.gif_frame_ms.map(f64::from).unwrap_or(default_frame_ms.clamp(80.0, 1000.0));
        let delay_cs = (ms / 10.0).round().clamp(2.0, 500.0) as u16;
        let captioned: Vec<Image> = frames
            .iter()
            .map(|f| {
                let mut img = f.img.clone();
                let s = if img.width >= 300 { 2 } else { 1 };
                im::label(&mut img, 4 * s, 4 * s, &f.caption, s, [255, 255, 255]);
                img
            })
            .collect();
        let mut gf: Vec<im::GifFrame> = captioned.iter().map(|image| im::GifFrame { image, delay_cs }).collect();
        // Rest on the last frame so the loop's end is visible.
        if let Some(l) = gf.last_mut() {
            l.delay_cs = l.delay_cs.saturating_mul(3).min(500);
        }
        let p = dir.join(format!("{base}.gif"));
        write(&p, &im::encode_gif(&gf)?)?;
        Some(rel(root, &p))
    } else {
        None
    };
    if renderer.software {
        notes.push("rendered on a software GPU: correct but slow".into());
    }
    notes.push(format!(
        "{} frames, {columns} per row, left to right then top to bottom; the inline picture may be scaled down, the saved sheet is full size",
        frames.len()
    ));
    Ok((
        sheet,
        Recording {
            sheet_path: rel(root, &sheet_path),
            gif_path,
            columns,
            frames: frames.into_iter().map(|f| f.info).collect(),
            renderer,
            notes,
        },
    ))
}

fn frame_count(field: &str, n: usize) -> ApiResult<usize> {
    if !(2..=MAX_FRAMES).contains(&n) {
        return Err(ApiError::invalid(field, format!("2 to {MAX_FRAMES} frames")));
    }
    Ok(n)
}

/// One captured moment of a game recording.
struct Snap {
    tick: u64,
    camera: CameraPose,
    markers: Vec<Marker>,
    img: Image,
}

/// Identifies what a picture shows: the camera, the world's voxels (by
/// its edit list's version) and every object's
/// and smooth figure's shape and placement.
fn scene_key(world: &WorldRef, camera: &CameraPose) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    world.name.hash(&mut h);
    (std::sync::Arc::as_ptr(&world.source) as *const () as usize).hash(&mut h);
    world.edits.version().hash(&mut h);
    camera.position.map(f64::to_bits).hash(&mut h);
    [camera.yaw_deg, camera.pitch_deg, camera.fov_deg].map(f32::to_bits).hash(&mut h);
    for o in world.objects.iter() {
        o.key.hash(&mut h);
        o.position.to_array().map(f64::to_bits).hash(&mut h);
        o.rotation.to_array().map(f64::to_bits).hash(&mut h);
        o.voxel_size.to_bits().hash(&mut h);
    }
    for p in world.people.iter() {
        p.meshes.iter().for_each(|m| m.key.hash(&mut h));
        p.place.to_cols_array().map(f64::to_bits).hash(&mut h);
        p.joints.iter().for_each(|j| j.to_cols_array().map(f32::to_bits).hash(&mut h));
    }
    // Drawn effects change with every moment.
    bytemuck::cast_slice::<_, u8>(&world.flares.quads).hash(&mut h);
    format!("{:?}{:?}", world.flares.screen, world.flares.lamps).hash(&mut h);
    h.finish()
}

/// Bot paths: (tick, [(bot, feet)]) samples.
type Trails = Vec<(u64, Vec<(String, DVec3)>)>;

const TRAIL_COLOURS: [[u8; 3]; 6] = [
    [255, 210, 60],
    [80, 220, 255],
    [140, 255, 120],
    [255, 120, 80],
    [200, 140, 255],
    [255, 255, 255],
];

/// Each bot's path up to `tick`, projected onto the picture.
fn draw_trails(img: &mut Image, cam: &CameraPose, trails: &Trails, tick: u64, order: &[String]) {
    let mut paths: HashMap<&str, Vec<DVec3>> = HashMap::new();
    for (t, bots) in trails.iter().take_while(|(t, _)| *t <= tick) {
        let _ = t;
        for (name, p) in bots {
            paths.entry(name.as_str()).or_default().push(*p + DVec3::new(0.0, 0.1, 0.0));
        }
    }
    for (i, name) in order.iter().enumerate() {
        let Some(path) = paths.get(name.as_str()) else { continue };
        let rgb = TRAIL_COLOURS[i % TRAIL_COLOURS.len()];
        let pts: Vec<Option<(i32, i32)>> = path
            .iter()
            .map(|p| project_point(cam, img.width, img.height, *p).map(|(x, y)| (x as i32, y as i32)))
            .collect();
        for w in pts.windows(2) {
            if let (Some(a), Some(b)) = (w[0], w[1]) {
                // Skip segments that jump far off the picture.
                let lim = 4 * (img.width + img.height) as i32;
                if a.0.abs().max(a.1.abs()).max(b.0.abs()).max(b.1.abs()) > lim {
                    continue;
                }
                for (dx, dy) in [(0, 0), (1, 0), (0, 1)] {
                    im::line(img, (a.0 + dx, a.1 + dy), (b.0 + dx, b.1 + dy), rgb, 0.9);
                }
            }
        }
        if let Some(Some((x, y))) = pts.last() {
            im::fill_rect(img, x - 2, y - 2, 5, 5, rgb, 1.0);
        }
    }
}

/// Short words for an event, such as "TRIGGER_ENTER GOAL ANA".
fn event_words(e: &EventLine) -> String {
    let v = serde_json::to_value(&e.event).unwrap_or_default();
    let mut s = v["event"].as_str().unwrap_or("event").to_string();
    if let Some(t) = v.get("trigger_name").and_then(|t| t.as_str()) {
        s.push(' ');
        s.push_str(t);
    }
    if !e.who.is_empty() {
        s.push(' ');
        s.push_str(&e.who);
    }
    s
}

impl VoxelServer {
    /// Render `poses` of `world` (or the open world), each distinct pose once.
    async fn render_poses(
        &self,
        ct: CancellationToken,
        world: Option<WorldRef>,
        poses: &[CameraPose],
        (w, h): (u32, u32),
        view: DebugView,
    ) -> ApiResult<(Vec<Image>, RendererInfo)> {
        let key = |c: &CameraPose| {
            (
                c.position.map(f64::to_bits),
                c.yaw_deg.to_bits(),
                c.pitch_deg.to_bits(),
                c.fov_deg.to_bits(),
            )
        };
        let mut unique: Vec<ViewRequest> = Vec::new();
        let mut seen = HashMap::new();
        let mut which = Vec::with_capacity(poses.len());
        for c in poses {
            let i = *seen.entry(key(c)).or_insert_with(|| {
                unique.push(ViewRequest {
                    camera: *c,
                    width: w,
                    height: h,
                    view,
                    frames: None,
                });
                unique.len() - 1
            });
            which.push(i);
        }
        let (imgs, _, _, info) = self.render_world_views(ct, world, unique).await?;
        Ok((which.into_iter().map(|i| imgs[i].clone()).collect(), info))
    }

    async fn captures_dir(&self) -> ApiResult<(PathBuf, PathBuf)> {
        self.session_call(|s| Ok((s.project_root()?, s.output_dir("captures")?))).await
    }

    /// Run the step, taking a snapshot every `every` ticks.
    async fn play_record_inner(&self, ct: CancellationToken, a: PlayRecordArgs) -> ApiResult<(Image, PlayRecording)> {
        let (tw, th) = a.out.validate()?;
        let max = frame_count("max_frames", a.max_frames)?;
        let step = StepSpec {
            ticks: a.ticks,
            inputs: a.inputs.clone(),
            until: a.until.clone(),
            clock: None,
        };
        if step.ticks == 0 || step.ticks > crate::play::MAX_STEP_TICKS {
            return Err(ApiError::invalid(
                "ticks",
                format!("1 to {} (30 per second)", crate::play::MAX_STEP_TICKS),
            ));
        }
        let every = match a.every {
            Some(0) => return Err(ApiError::invalid("every", "at least 1 tick")),
            Some(e) => e,
            None => step.ticks.div_ceil(max as u64 - 1).max(1),
        };
        if let Some(RecordCamera::Orbit(o)) = &a.camera {
            o.validate("camera")?;
        }
        let fixed = match &a.camera {
            Some(RecordCamera::Fixed { camera }) => Some(camera.resolve("camera.camera")?),
            _ => None,
        };
        if let Some(RecordCamera::Follow { distance, height, .. }) = &a.camera
            && !(distance.is_finite() && height.is_finite() && (0.5..=500.0).contains(distance) && height.abs() <= 500.0)
        {
            return Err(ApiError::invalid("camera.distance", "0.5 to 500 m behind, height within 500 m"));
        }
        // Check the renderer before running the game: a recording without
        // pictures would waste the step.
        let renderer = self.renderer()?;
        let info = renderer.info();
        let cam_spec = a.camera.clone();
        let ticks = step.ticks;
        let mark = a.mark_entities;
        let (out_w, out_h, view) = (tw, th, a.view);
        // Frames are rendered while the game runs, so each shows the world
        // (dug holes, built walls) and the figures as they were at its tick.
        let (snaps, trails, report, bot_order) = self
            .with_play_for(ct.clone(), crate::play_tools::PLAY_TIMEOUT + RENDER_TIMEOUT, move |p, cancel| {
                let st = p.state();
                let bot_order: Vec<String> = st.bots.iter().map(|b| b.name.clone()).collect();
                let cam = cam_spec.unwrap_or_else(|| RecordCamera::Follow {
                    bot: step
                        .inputs
                        .first()
                        .map(|i| i.bot.clone())
                        .unwrap_or_else(|| bot_order.first().cloned().unwrap_or_default()),
                    distance: follow_distance(),
                    height: follow_height(),
                });
                if let RecordCamera::Bot { bot } | RecordCamera::Follow { bot, .. } = &cam {
                    p.eye(bot).map_err(|e| e.with_field("camera.bot"))?;
                }
                // The last picture and what it showed: a frame showing the
                // same thing from the same camera is not rendered again.
                let mut last: Option<(u64, Image)> = None;
                let mut snap = |p: &mut crate::play::PlaySession, ran: u64, cancel: &Cancel| -> ApiResult<Snap> {
                    let st = p.state();
                    let (camera, skip) = match &cam {
                        RecordCamera::Bot { bot } => {
                            let (eye, yaw, pitch) = p.eye(bot)?;
                            (
                                CameraPose {
                                    position: eye.to_array(),
                                    yaw_deg: yaw as f32,
                                    pitch_deg: pitch as f32,
                                    fov_deg: 75.0,
                                },
                                p.bot_entity(bot),
                            )
                        }
                        RecordCamera::Follow { bot, distance, height } => {
                            let (eye, yaw, _) = p.eye(bot)?;
                            let y = yaw.to_radians();
                            let back = DVec3::new(-y.cos(), 0.0, -y.sin()) * *distance;
                            (
                                look_from(eye + back + DVec3::new(0.0, *height, 0.0), eye - DVec3::new(0.0, 0.4, 0.0), 70.0),
                                None,
                            )
                        }
                        RecordCamera::Fixed { .. } => (fixed.expect("resolved above"), None),
                        RecordCamera::Orbit(o) => (o.pose(ran as f64 / ticks as f64), None),
                    };
                    p.seen_from(&camera, (out_w, out_h));
                    let mut world = p.world_ref(skip, 0.0)?;
                    if let RecordCamera::Bot { bot } = &cam {
                        let eye = DVec3::from_array(camera.position);
                        let (hand, arms) = p.hand_scene(bot, eye, camera.yaw_deg as f64, camera.pitch_deg as f64);
                        std::sync::Arc::make_mut(&mut world.objects).extend(hand);
                        std::sync::Arc::make_mut(&mut world.people).extend(arms);
                    }
                    p.put_flares(&mut world, &camera, (out_w, out_h), skip, skip.is_some(), 0.0);
                    let key = scene_key(&world, &camera);
                    let img = match &last {
                        Some((k, img)) if *k == key => img.clone(),
                        _ => {
                            let req = ViewRequest {
                                camera,
                                width: out_w,
                                height: out_h,
                                view,
                                frames: None,
                            };
                            let img = renderer.render(&world, &[req], cancel)?.remove(0);
                            last = Some((key, img.clone()));
                            img
                        }
                    };
                    Ok(Snap {
                        tick: p.tick(),
                        camera,
                        markers: if mark { entity_markers(&st, skip) } else { Vec::new() },
                        img,
                    })
                };
                let feet = |p: &crate::play::PlaySession| -> Vec<(String, DVec3)> {
                    p.bot_states().into_iter().map(|b| (b.name, DVec3::from_array(b.pos))).collect()
                };
                let mut snaps = vec![snap(p, 0, cancel)?];
                let mut trails: Trails = vec![(p.tick(), feet(p))];
                let report = p.step_observed(&step, cancel, &mut |p, ran| {
                    if ran.is_multiple_of(2) || ran.is_multiple_of(every) {
                        trails.push((p.tick(), feet(p)));
                    }
                    if ran.is_multiple_of(every) && snaps.len() < max {
                        snaps.push(snap(p, ran, cancel)?);
                    }
                    Ok(())
                })?;
                // Always end on the final state.
                if snaps.last().map(|s| s.tick) != Some(p.tick()) {
                    if snaps.len() >= max {
                        snaps.pop();
                    }
                    trails.push((p.tick(), feet(p)));
                    snaps.push(snap(p, report.ticks_run, cancel)?);
                }
                Ok((snaps, trails, report, bot_order))
            })
            .await?;
        let start_tick = snaps[0].tick;
        let mut notes = Vec::new();
        let mut frames = Vec::new();
        let mut prev_tick = None;
        for (i, s) in snaps.iter().enumerate() {
            let mut img = s.img.clone();
            if a.trails {
                draw_trails(&mut img, &s.camera, &trails, s.tick, &bot_order);
            }
            let mut marker_notes = Vec::new();
            draw_markers(&mut img, &s.camera, &s.markers, &mut marker_notes);
            let events: Vec<String> = report
                .events
                .iter()
                .filter(|e| prev_tick.is_none_or(|p| e.tick > p) && e.tick <= s.tick)
                .map(event_words)
                .collect();
            for (k, e) in events.iter().take(3).enumerate() {
                let text: String = e.to_uppercase().chars().take(((img.width - 8) / 6) as usize).collect();
                let y = img.height as i32 - 12 - 12 * k as i32;
                im::label(&mut img, 6, y, &text, 1, [255, 230, 120]);
            }
            prev_tick = Some(s.tick);
            let time_s = (s.tick - start_tick) as f64 / voxel_sim::TICK_HZ as f64;
            frames.push(Frame {
                img,
                caption: format!("T {}  {:.1} S", s.tick, time_s),
                info: FrameInfo {
                    index: i,
                    tick: Some(s.tick),
                    time_s,
                    camera: s.camera,
                    changed: 0.0,
                    events,
                },
            });
        }
        if let Some(why) = &report.stopped_because {
            notes.push(format!("the step ended early: {why}"));
        }
        notes.push(
            "characters are drawn as their posed figures, props and debris as their models; labels mark entities, coloured lines bot paths"
                .into(),
        );
        let (root, dir) = self.captures_dir().await?;
        let title = format!(
            "PLAY {}  TICKS {}-{}  EVERY {every}",
            report.bots.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(" "),
            start_tick,
            report.tick
        );
        let frame_ms = every as f64 * 1000.0 / voxel_sim::TICK_HZ as f64;
        let (img, recording) = finish(frames, &title, "play", &a.out, frame_ms, &root, &dir, info, notes)?;
        Ok((img, PlayRecording { recording, report }))
    }

    async fn render_path_inner(&self, ct: CancellationToken, a: RenderPathArgs) -> ApiResult<(Image, Recording)> {
        let (tw, th) = a.out.validate()?;
        let n = frame_count("frames", a.frames)?;
        if a.markers.len() > 32 {
            return Err(ApiError::invalid("markers", "at most 32 markers"));
        }
        let given = [a.keys.is_some(), a.orbit.is_some(), a.cutscene.is_some()];
        if given.iter().filter(|g| **g).count() != 1 {
            return Err(ApiError::invalid("keys", "give exactly one of keys, orbit or cutscene"));
        }
        let (poses, times, what): (Vec<CameraPose>, Vec<f64>, String) = if let Some(o) = &a.orbit {
            o.validate("orbit")?;
            let secs = a.seconds.unwrap_or(8.0);
            if !(secs.is_finite() && (0.1..=3600.0).contains(&secs)) {
                return Err(ApiError::invalid("seconds", "0.1 to 3600"));
            }
            // n steps around a closed loop: the GIF repeats seamlessly.
            let us: Vec<f64> = (0..n).map(|i| i as f64 / n as f64).collect();
            (
                us.iter().map(|u| o.pose(*u)).collect(),
                us.iter().map(|u| u * secs).collect(),
                format!("ORBIT {:.0} M", o.distance),
            )
        } else {
            let c = match (&a.keys, &a.cutscene) {
                (Some(keys), _) => Cutscene {
                    description: String::new(),
                    bars: false,
                    ease: a.ease.unwrap_or(true),
                    keys: keys.clone(),
                    captions: Vec::new(),
                },
                (_, Some(name)) => {
                    let n = name.clone();
                    self.session_call(move |s| s.cutscene_get(&n))
                        .await
                        .map_err(|e| e.with_field("cutscene"))?
                }
                _ => unreachable!("one is given"),
            };
            if let Some((f, m)) = c.problems().into_iter().next() {
                let field = if a.keys.is_some() { f } else { format!("cutscene.{f}") };
                return Err(ApiError::invalid(field, m));
            }
            let len = c.length();
            let times: Vec<f64> = (0..n).map(|i| len * i as f64 / (n - 1) as f64).collect();
            let poses = times
                .iter()
                .map(|t| {
                    let s = c.sample(*t).expect("has keys");
                    CameraPose {
                        position: s.pos,
                        yaw_deg: s.yaw as f32,
                        pitch_deg: s.pitch.clamp(-89.0, 89.0) as f32,
                        fov_deg: s.fov as f32,
                    }
                })
                .collect();
            let what = match &a.cutscene {
                Some(name) => format!("CUTSCENE {name}"),
                None => format!("PATH {} KEYS", c.keys.len()),
            };
            (poses, times, what)
        };
        let (imgs, info) = self.render_poses(ct, None, &poses, (tw, th), a.view).await?;
        let mut notes = Vec::new();
        let frames: Vec<Frame> = imgs
            .into_iter()
            .enumerate()
            .map(|(i, mut img)| {
                draw_markers(&mut img, &poses[i], &a.markers, &mut notes);
                Frame {
                    img,
                    caption: format!("{:.1} S", times[i]),
                    info: FrameInfo {
                        index: i,
                        tick: None,
                        time_s: times[i],
                        camera: poses[i],
                        changed: 0.0,
                        events: Vec::new(),
                    },
                }
            })
            .collect();
        notes.sort();
        notes.dedup();
        let (root, dir) = self.captures_dir().await?;
        let step_ms = if n > 1 {
            (times[n - 1] - times[0]) * 1000.0 / (n - 1) as f64
        } else {
            500.0
        };
        let step_ms = if step_ms > 0.0 { step_ms } else { 500.0 };
        finish(
            frames,
            &format!("{what}  {:.1} S", times[n - 1]),
            "path",
            &a.out,
            step_ms,
            &root,
            &dir,
            info,
            notes,
        )
    }

    async fn viewport_record_inner(&self, ct: CancellationToken, a: ViewportRecordArgs) -> ApiResult<(Image, Recording)> {
        let (tw, th) = a.out.validate()?;
        let n = frame_count("frames", a.frames)?;
        if !(50..=10_000).contains(&a.interval_ms) {
            return Err(ApiError::invalid("interval_ms", "50 to 10000"));
        }
        let live = self.live_view()?;
        let cancel = Cancel::new(Some(Duration::from_millis(a.interval_ms * n as u64) + Duration::from_secs(60)));
        let c2 = cancel.clone();
        let watcher = tokio::spawn(async move {
            ct.cancelled().await;
            c2.cancel();
        });
        let interval = Duration::from_millis(a.interval_ms);
        let shots = tokio::task::spawn_blocking(move || {
            let t0 = Instant::now();
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let due = t0 + interval * i as u32;
                while Instant::now() < due {
                    cancel.check()?;
                    std::thread::sleep((due - Instant::now()).min(Duration::from_millis(20)));
                }
                cancel.check()?;
                let at = t0.elapsed().as_secs_f64();
                out.push((live.capture(tw, th)?, live.camera()?, at));
            }
            Ok::<_, ApiError>(out)
        })
        .await;
        watcher.abort();
        let shots = shots.map_err(|e| ApiError::internal(e.to_string()))??;
        let frames: Vec<Frame> = shots
            .into_iter()
            .enumerate()
            .map(|(i, (img, camera, at))| Frame {
                img,
                caption: format!("+{at:.1} S"),
                info: FrameInfo {
                    index: i,
                    tick: None,
                    time_s: at,
                    camera,
                    changed: 0.0,
                    events: Vec::new(),
                },
            })
            .collect();
        let (root, dir) = self.captures_dir().await?;
        let info = RendererInfo {
            kind: "editor viewport".into(),
            gpu: String::new(),
            backend: String::new(),
            software: false,
        };
        finish(
            frames,
            &format!("EDITOR VIEWPORT  {n} FRAMES  EVERY {} MS", a.interval_ms),
            "viewport",
            &a.out,
            a.interval_ms as f64,
            &root,
            &dir,
            info,
            vec!["what the person's editor window showed, as they saw it".into()],
        )
    }

    /// Apply `ops` as the server's author and tell the renderer at once
    /// what changed (so the next picture cannot race the event thread).
    async fn preview_edit(&self, ct: CancellationToken, ops: Vec<EditOp>, label: Option<String>) -> ApiResult<EditResult> {
        let (r, world) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
                let r = s.edit(author, &ops, label.as_deref())?;
                Ok((r, s.world_name()?))
            })
            .await
            .map_err(|e| e.0)?
            .0;
        self.notify(&world, r.seq, r.changed_min, r.changed_max);
        Ok(r)
    }

    fn notify(&self, world: &str, seq: u64, min: [f64; 3], max: [f64; 3]) {
        if let Some(r) = self.renderer_opt() {
            r.on_event(&Event::WorldChanged {
                world: world.into(),
                seq,
                min,
                max,
                adds_only: false,
            });
        }
    }

    /// Undo or redo the edit `seq`, checking it is that edit that moves.
    async fn preview_toggle(&self, ct: CancellationToken, e: &EditResult, redo: bool) -> ApiResult<UndoResult> {
        let (r, world) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
                let r = if redo { s.redo(author)? } else { s.undo(author)? };
                Ok((r, s.world_name()?))
            })
            .await
            .map_err(|e| e.0)?
            .0;
        self.notify(&world, r.seq, e.changed_min, e.changed_max);
        if r.target != e.seq {
            return Err(ApiError::new(
                ErrorCode::FailedPrecondition,
                format!(
                    "another edit by this author (entry {}) came in during the preview; {} it instead of entry {}",
                    r.target,
                    if redo { "redid" } else { "undid" },
                    e.seq
                ),
            )
            .with_hint("check history_list; undo or redo to put things right"));
        }
        Ok(r)
    }

    async fn edit_preview_inner(&self, ct: CancellationToken, a: EditPreviewArgs) -> ApiResult<(Image, EditPreview)> {
        let (w, h) = (size("width", a.width)?, size("height", a.height)?);
        if a.ops.is_empty() || a.ops.len() > 1000 {
            return Err(ApiError::invalid("ops", "1 to 1000 ops"));
        }
        self.renderer()?;
        let view = a.view;
        let shot = |cam: CameraPose| {
            let ct = ct.clone();
            async move {
                let (mut v, _) = self.render_poses(ct, None, &[cam], (w, h), view).await?;
                Ok::<_, ApiError>(v.remove(0))
            }
        };
        let mut notes = Vec::new();
        let (before, after, edit, undo, camera) = match &a.camera {
            Some(c) => {
                let cam = c.resolve("camera")?;
                let before = shot(cam).await?;
                let edit = self.preview_edit(ct.clone(), a.ops, a.label).await?;
                let after = shot(cam).await;
                // Undo even when the picture failed: a preview leaves no edit behind.
                let undo = if a.keep {
                    None
                } else {
                    Some(self.preview_toggle(ct.clone(), &edit, false).await?)
                };
                (before, after?, edit, undo, cam)
            }
            None => {
                // The edit decides where to look: apply, look, take it back
                // for the before picture, and redo when it is kept.
                let edit = self.preview_edit(ct.clone(), a.ops, a.label).await?;
                let lo = DVec3::from_array(edit.changed_min);
                let hi = DVec3::from_array(edit.changed_max);
                let centre = (lo + hi) * 0.5;
                let r = ((hi - lo).length() * 0.5).max(1.0);
                // Twice the change's size in view, so its surroundings show.
                let dist = r / (30f64.to_radians().tan()) * 2.0 + 2.0;
                let cam = look_from(centre + DVec3::new(0.62, 0.48, 0.62).normalize() * dist, centre, 60.0);
                let after = shot(cam).await;
                let undone = self.preview_toggle(ct.clone(), &edit, false).await?;
                let after = after?;
                let before = shot(cam).await;
                let undo = if a.keep {
                    self.preview_toggle(ct.clone(), &edit, true).await?;
                    notes.push("the edit was undone for the before picture and redone, so the journal shows edit, undo, redo".into());
                    None
                } else {
                    Some(undone)
                };
                (before?, after, edit, undo, cam)
            }
        };
        let (stats, sheet) = im::before_after(&before, &after, a.threshold)?;
        if stats.changed_fraction == 0.0 {
            notes.push("nothing visible changed from this camera: the edit may be hidden, behind the camera or too small".into());
        }
        if !a.keep {
            notes.push("the edit was undone: the world is as it was; call edit (or this with keep: true) to make it".into());
        }
        let (root, dir) = self.captures_dir().await?;
        let base = format!("{}-edit", stamp());
        let paths: Vec<PathBuf> = ["before", "after", "compare"]
            .iter()
            .map(|k| dir.join(format!("{base}-{k}.png")))
            .collect();
        for (p, img) in paths.iter().zip([&before, &after, &sheet]) {
            write(p, &im::encode_png(img)?)?;
        }
        Ok((
            sheet,
            EditPreview {
                sheet_path: rel(&root, &paths[2]),
                before_path: rel(&root, &paths[0]),
                after_path: rel(&root, &paths[1]),
                stats,
                edit,
                kept: a.keep,
                undo,
                camera,
                notes,
            },
        ))
    }
}

#[tool_router(router = record_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Run the game like play_step (same ticks, inputs, until) while filming it: a frame every `every` ticks (up to 48) from a bot's eyes, following a bot, a fixed camera or an orbit. Returns one contact sheet with every frame labelled by tick and time (entities marked, bot paths drawn, events written on the frame where they happened), the step report, and an animated GIF in .voxel/captures to show the person. Use it to see motion: did the bot walk the path, did the door open, where did it get stuck. Example: {\"ticks\": 300, \"inputs\": [{\"bot\": \"ana\", \"toward\": [12, 0, 4]}], \"camera\": {\"mode\": \"follow\", \"bot\": \"ana\"}}.",
        output_schema = schema_for_output::<PlayRecording>()
    )]
    async fn play_record(&self, ct: CancellationToken, Parameters(a): Parameters<PlayRecordArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.play_record_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Film the running game to a video: the game runs on for `seconds` (bots doing `inputs`, as in play_step) while every picture is drawn as play_view draws it (its figures, look, Flare effects, particles), at `fps` (default 24) and `width` x `height` (default 1920 x 1080), from a fixed `camera`, camera `keys` flown smoothly (as cutscenes take them) or a `bot`'s eyes. Writes .voxel/films/NAME/frame_00001.png..., sound.wav (the game's sounds as the camera hears them) and, with ffmpeg installed, video.mp4. Pictures between ticks are drawn at their own moment, so motion is smooth at any fps. frames (default 6) is how many frames each picture is built over. Stage the scene with a script first (game.play, game.walk_to, game.flare, game.set_look). Example: {\"seconds\": 10, \"keys\": [{\"t\": 0, \"pos\": [6, 2, 6], \"look_at\": [0, 1, 0]}, {\"t\": 10, \"pos\": [-6, 3, 6], \"look_at\": [0, 1, 0]}], \"name\": \"intro\"}.",
        output_schema = schema_for_output::<PlayFilm>()
    )]
    async fn play_film(&self, ct: CancellationToken, Parameters(a): Parameters<PlayFilmArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.play_film_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Fly a camera through the open world and film it: keys [{t, pos, look_at}] flown smoothly (as cutscenes do), an orbit around a point, or a saved cutscene by name. Returns a contact sheet of the frames (up to 48) and an animated GIF in .voxel/captures for the person. Use it to show a place from a moving camera, or to check a cutscene's motion. Example: {\"orbit\": {\"target\": [0, 4, 0], \"distance\": 24}, \"frames\": 12}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Recording>()
    )]
    async fn render_path(&self, ct: CancellationToken, Parameters(a): Parameters<RenderPathArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.render_path_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Before and after an edit in one picture: renders the view, applies the ops (as edit takes them), renders again, and undoes the edit unless keep is true. Returns before, after (change boxed) and the difference (changed pixels magenta) side by side, with the share of pixels changed. Without a camera it frames what the edit touches. Use it to try an edit and show it before committing to it.",
        output_schema = schema_for_output::<EditPreview>()
    )]
    async fn edit_preview(&self, ct: CancellationToken, Parameters(a): Parameters<EditPreviewArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.edit_preview_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Film the editor window's viewport as the person sees it (only when connected to the editor): a frame every interval_ms, up to 48. Returns a contact sheet and an animated GIF in .voxel/captures. Use it to see what the person is doing or showing you, or an effect that plays over time.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Recording>()
    )]
    async fn viewport_record(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ViewportRecordArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.viewport_record_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}

/// Most seconds one `play_film` call films.
const FILM_MAX_S: f64 = 120.0;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayFilmArgs {
    /// Seconds of game to film (up to 120).
    pub seconds: f64,
    /// Pictures a second (1 to 60, default 24).
    #[serde(default = "film_fps")]
    pub fps: f64,
    /// Pixels (64 to 2048; default 1920 x 1080).
    #[serde(default = "film_w")]
    pub width: u32,
    #[serde(default = "film_h")]
    pub height: u32,
    /// Frames each picture is built up over (1 to 64, default 6: films
    /// need fewer than single pictures).
    #[serde(default)]
    pub frames: Option<u32>,
    /// A fixed camera: {"position": [..], "look_at": [..], "fov": 50}.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Or camera keys flown smoothly, as cutscenes take them: [{"t": 0,
    /// "pos": [..], "look_at": [..], "fov": 45}, {"t": 4, ...}] (t counts
    /// from the film's start; cut and hold as in cutscenes).
    #[serde(default)]
    pub keys: Option<Vec<voxel_cutscene::Key>>,
    /// Or through a bot's eyes.
    #[serde(default)]
    pub bot: Option<String>,
    /// What bots do the whole time, as in play_step.
    #[serde(default)]
    pub inputs: Vec<BotInput>,
    /// The film's folder name under .voxel/films (default "film"); what
    /// was in it is replaced.
    #[serde(default)]
    pub name: Option<String>,
    /// Mix the game's sounds into sound.wav and the video (default true).
    #[serde(default = "yes_film")]
    pub sound: bool,
}

fn film_fps() -> f64 {
    24.0
}
fn film_w() -> u32 {
    1920
}
fn film_h() -> u32 {
    1080
}
fn yes_film() -> bool {
    true
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayFilm {
    /// The film's folder: frame_00001.png..., sound.wav, video.mp4.
    pub dir: String,
    /// video.mp4 when ffmpeg is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    pub pictures: usize,
    pub fps: f64,
    pub size: [u32; 2],
    /// Game ticks it covers.
    pub from_tick: u64,
    pub to_tick: u64,
    /// Sounds mixed in.
    pub sounds: usize,
    /// Seconds the filming took.
    pub took_s: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl VoxelServer {
    async fn play_film_inner(&self, ct: CancellationToken, a: PlayFilmArgs) -> ApiResult<(Image, PlayFilm)> {
        let began = Instant::now();
        if !(a.seconds > 0.0 && a.seconds <= FILM_MAX_S) {
            return Err(ApiError::invalid("seconds", format!("more than 0, at most {FILM_MAX_S}")));
        }
        if !(1.0..=60.0).contains(&a.fps) {
            return Err(ApiError::invalid("fps", "1 to 60 pictures a second"));
        }
        let (w, h) = (size("width", a.width)?, size("height", a.height)?);
        let frames = a.frames.unwrap_or(6);
        if !voxel_api::render::PICTURE_FRAMES_RANGE.contains(&frames) {
            return Err(ApiError::invalid("frames", "1 to 64 frames a picture"));
        }
        let path = match (&a.camera, &a.keys, &a.bot) {
            (Some(c), None, None) => {
                c.resolve("camera")?;
                None
            }
            (None, Some(k), None) if !k.is_empty() => Some(Cutscene {
                description: String::new(),
                bars: false,
                ease: false,
                keys: k.clone(),
                captions: Vec::new(),
            }),
            (None, None, Some(_)) => None,
            _ => return Err(ApiError::invalid("camera", "give one of camera, keys (not empty) or bot")),
        };
        let name = a.name.clone().unwrap_or_else(|| "film".into());
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(ApiError::invalid("name", "letters, digits, - and _"));
        }
        let (root, films) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("films")?))).await?;
        let dir = films.join(&name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display())))?;
        let start = self.with_play(ct.clone(), |p, _| Ok(p.tick())).await?;
        let hz = voxel_sim::TICK_HZ as f64;
        let count = (a.seconds * a.fps).round().max(1.0) as usize;
        let mut middle = None;
        let mut first_camera = None;
        let mut notes = Vec::new();
        for k in 0..count {
            if ct.is_cancelled() {
                return Err(ApiError::new(ErrorCode::Cancelled, "the film was stopped"));
            }
            let t = k as f64 / a.fps;
            let exact = t * hz;
            // Through a bot's eyes only whole ticks can be drawn.
            let need = if a.bot.is_some() { exact.round() } else { exact.ceil() };
            let back = need - exact;
            let goal = start + need as u64;
            let inputs = a.inputs.clone();
            self.with_play(ct.clone(), move |p, c| {
                let ticks = goal.saturating_sub(p.tick());
                if ticks > 0 {
                    p.step(
                        &StepSpec {
                            ticks,
                            inputs,
                            until: None,
                            clock: None,
                        },
                        c,
                    )?;
                }
                Ok(())
            })
            .await?;
            let camera = match &path {
                Some(cut) => cut.sample(t).map(|s| CameraSpec {
                    position: s.pos,
                    look_at: Some(s.look_at),
                    yaw: None,
                    pitch: None,
                    fov: Some(s.fov as f32),
                }),
                None => a.camera.clone(),
            };
            let view = crate::play_tools::PlayViewArgs {
                bot: if camera.is_some() { None } else { a.bot.clone() },
                camera,
                width: w,
                height: h,
                mark_entities: false,
                screens: false,
                back: if a.bot.is_some() { 0.0 } else { back.clamp(0.0, 1.0) },
                frames: Some(frames),
                inline: false,
                keep: false,
            };
            let (img, v) = self.play_view_inner(ct.clone(), view).await?;
            if k == 0 {
                first_camera = Some(v.camera);
                notes.extend(v.notes);
            }
            let file = dir.join(format!("frame_{:05}.png", k + 1));
            std::fs::write(&file, im::encode_png(&img)?).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", file.display())))?;
            if k == count / 2 {
                middle = Some(img);
            }
        }
        let end = start + (a.seconds * hz).round() as u64;
        // The rest of the last picture's time runs too, so sounds there are in.
        let to = self
            .with_play(ct.clone(), move |p, c| {
                let ticks = end.saturating_sub(p.tick());
                if ticks > 0 {
                    p.step(
                        &StepSpec {
                            ticks,
                            inputs: Vec::new(),
                            until: None,
                            clock: None,
                        },
                        c,
                    )?;
                }
                Ok(p.tick())
            })
            .await?;
        // The sound: every one-shot sound any bot heard, once, as the
        // camera's first place hears it.
        let mut sounds = 0;
        let mut sound = None;
        if a.sound {
            let cam = first_camera.expect("at least one picture");
            let cues = self
                .with_play(ct.clone(), move |p, _| {
                    let mut seen = std::collections::BTreeSet::new();
                    let mut cues = Vec::new();
                    for l in p.sounds_since(start) {
                        if l.slot.is_some()
                            || l.tick > end
                            || !seen.insert((l.tick, l.name.clone(), l.pos.map(|q| q.map(|v| (v * 100.0) as i64))))
                        {
                            continue;
                        }
                        let surface = l.material.as_deref().map(voxel_audio::Surface::of_material).unwrap_or_default();
                        let takes = p.session().sound_takes(&l.name, surface.name());
                        let samples = match takes.first() {
                            Some(s) => s.clone(),
                            None => match voxel_audio::builtin(&l.name, surface, cues.len() as u32 % 5) {
                                Some(s) => s,
                                None => continue,
                            },
                        };
                        cues.push(voxel_audio::Cue {
                            play: voxel_audio::Play {
                                samples,
                                pos: l.pos.map(DVec3::from_array),
                                volume: l.volume,
                                pitch: 1.0,
                            },
                            at: (l.tick.saturating_sub(start)) as f64 / voxel_sim::TICK_HZ as f64,
                            occlusion: 0.0,
                        });
                    }
                    Ok(cues)
                })
                .await?;
            sounds = cues.len();
            let (yaw, pitch) = (cam.yaw_deg.to_radians() as f64, cam.pitch_deg.to_radians() as f64);
            let forward = DVec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos());
            let listener = voxel_audio::Listener::looking(DVec3::from_array(cam.position), forward);
            let mix = voxel_audio::render_scene(listener, Default::default(), &cues, count as f64 / a.fps);
            let wav = dir.join("sound.wav");
            voxel_audio::write_wav(&wav, &mix, voxel_audio::RATE).map_err(|e| ApiError::new(ErrorCode::Io, e))?;
            sound = Some(wav);
        }
        let video = dir.join("video.mp4");
        let mut c = std::process::Command::new("ffmpeg");
        c.args(["-v", "error", "-y", "-framerate", &a.fps.to_string(), "-i"])
            .arg(dir.join("frame_%05d.png"));
        if let Some(s) = &sound {
            c.arg("-i").arg(s).args(["-c:a", "aac", "-b:a", "192k", "-shortest"]);
        }
        c.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", "-movflags", "+faststart"])
            .arg(&video);
        let video = match c.status() {
            Ok(s) if s.success() => Some(rel(&root, &video)),
            Ok(s) => {
                notes.push(format!(
                    "ffmpeg stopped with {s}: no video.mp4; the pictures and sound.wav are there"
                ));
                None
            }
            Err(_) => {
                notes.push("ffmpeg is not installed: no video.mp4; the pictures and sound.wav are there".into());
                None
            }
        };
        let img = middle.expect("at least one picture");
        Ok((
            img,
            PlayFilm {
                dir: rel(&root, &dir),
                video,
                sound: sound.map(|s| rel(&root, &s)),
                pictures: count,
                fps: a.fps,
                size: [w, h],
                from_tick: start,
                to_tick: to,
                sounds,
                took_s: (began.elapsed().as_secs_f64() * 10.0).round() / 10.0,
                notes,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_closes_and_looks_at_target() {
        let o = OrbitSpec {
            target: [1.0, 2.0, 3.0],
            distance: 10.0,
            elevation: Some(0.0),
            turns: 1.0,
            start_deg: 90.0,
            fov: None,
        };
        let a = o.pose(0.0);
        let b = o.pose(1.0);
        for k in 0..3 {
            assert!((a.position[k] - b.position[k]).abs() < 1e-9);
        }
        // Start on the +z side, looking back along -z.
        assert!((a.position[2] - 13.0).abs() < 1e-9);
        assert!((a.yaw_deg + 90.0).abs() < 1e-3, "{}", a.yaw_deg);
        assert!(o.validate("orbit").is_ok());
        let bad = OrbitSpec { distance: 0.0, ..o };
        assert!(bad.validate("orbit").is_err());
    }

    #[test]
    fn args_parse_like_play_step() {
        let a: PlayRecordArgs = serde_json::from_value(serde_json::json!({
            "ticks": 90,
            "inputs": [{"bot": "ana", "toward": [4, 0, 0]}],
            "until": {"arrived": true},
            "camera": {"mode": "orbit", "target": [0, 0, 0], "distance": 12},
            "tile_width": 160,
            "gif": false
        }))
        .unwrap();
        assert_eq!(a.ticks, 90);
        assert!(matches!(a.camera, Some(RecordCamera::Orbit(_))));
        assert_eq!((a.out.tile_width, a.out.tile_height, a.out.gif), (160, 200, false));
        let f: RecordCamera = serde_json::from_value(serde_json::json!({"mode": "follow", "bot": "ana"})).unwrap();
        assert!(matches!(f, RecordCamera::Follow { distance, .. } if distance == 6.0));
    }

    #[test]
    fn pad_and_trails() {
        let img = im::blank(100, 50, [200, 0, 0]);
        let p = pad_to(&img, 80, 80);
        assert_eq!((p.width, p.height), (80, 80));
        assert_eq!(&p.rgba[..3], &[0, 0, 0]);
        let mid = ((40 * 80 + 40) * 4) as usize;
        assert_eq!(&p.rgba[mid..mid + 3], &[200, 0, 0]);

        let cam = look_from(DVec3::new(0.0, 10.0, 0.01), DVec3::ZERO, 60.0);
        let trails: Trails = (0..5)
            .map(|t| (t, vec![("ana".to_string(), DVec3::new(t as f64 - 2.0, 0.0, 0.0))]))
            .collect();
        let mut a = im::blank(64, 64, [0, 0, 0]);
        draw_trails(&mut a, &cam, &trails, 4, &["ana".into()]);
        let mut b = im::blank(64, 64, [0, 0, 0]);
        draw_trails(&mut b, &cam, &trails, 1, &["ana".into()]);
        let lit = |i: &Image| i.rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 100).count();
        assert!(lit(&a) > lit(&b) && lit(&b) > 0, "{} {}", lit(&a), lit(&b));
    }
}
