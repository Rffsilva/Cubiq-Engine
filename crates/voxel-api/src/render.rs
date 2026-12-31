//! Rendering, as the command layer sees it.
//!
//! The session knows nothing about GPUs. A renderer (the engine's headless
//! GPU renderer, or the editor's live viewport) implements [`WorldRenderer`]
//! and is handed to the MCP server, which asks it for images of the open
//! world. Camera math lives here so every renderer frames a view the same.

use std::sync::Arc;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{ChunkSource, EditList};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::ops::Vec3m;
use crate::session::{Cancel, Event};

/// What each pixel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DebugView {
    /// The lit, shaded image a player sees.
    #[default]
    Shaded,
    /// Surface directions as colours: good for reading shape.
    Normals,
    /// Which level of detail each pixel came from.
    Levels,
    /// Ray cost per pixel (performance).
    StepHeatMap,
    /// Pixels drawn from a coarser level because finer data was missing.
    Fallback,
    /// Material colour without lighting: good for checking materials.
    Albedo,
    AmbientOcclusion,
    Shadow,
    /// Distance from the camera.
    Distance,
    /// Light arriving from the sky and bounced off the world (the light
    /// cache), without sunlight or material colour.
    BouncedLight,
}

impl DebugView {
    pub fn index(self) -> u32 {
        self as u32
    }
}

/// A camera. Give `look_at`, or `yaw` and `pitch`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraSpec {
    /// Eye position, metres.
    pub position: Vec3m,
    /// Point to look at, metres.
    #[serde(default)]
    pub look_at: Option<Vec3m>,
    /// Degrees; 0 looks along +x, 90 along +z.
    #[serde(default)]
    pub yaw: Option<f32>,
    /// Degrees; negative looks down.
    #[serde(default)]
    pub pitch: Option<f32>,
    /// Horizontal field of view, degrees (default 70).
    #[serde(default)]
    pub fov: Option<f32>,
}

/// A resolved camera: position plus angles in radians.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CameraPose {
    pub position: Vec3m,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub fov_deg: f32,
}

impl CameraSpec {
    pub fn resolve(&self, field: &str) -> ApiResult<CameraPose> {
        let pos = crate::ops::finite3_pub(&format!("{field}.position"), self.position)?;
        let fov = self.fov.unwrap_or(70.0);
        if !(10.0..=150.0).contains(&fov) {
            return Err(ApiError::invalid(format!("{field}.fov"), "must be between 10 and 150 degrees"));
        }
        let (yaw, pitch) = match (self.look_at, self.yaw, self.pitch) {
            (Some(t), None, None) => {
                let t = crate::ops::finite3_pub(&format!("{field}.look_at"), t)?;
                let d = t - pos;
                if d.length() < 1e-6 {
                    return Err(ApiError::invalid(format!("{field}.look_at"), "must differ from the position"));
                }
                look_angles(d)
            }
            (None, yaw, pitch) => (yaw.unwrap_or(0.0), pitch.unwrap_or(0.0)),
            _ => return Err(ApiError::invalid(field, "give look_at, or yaw and pitch, not both")),
        };
        if !yaw.is_finite() || !pitch.is_finite() {
            return Err(ApiError::invalid(field, "angles must be finite"));
        }
        Ok(CameraPose {
            position: pos.to_array(),
            yaw_deg: yaw,
            pitch_deg: pitch.clamp(-89.0, 89.0),
            fov_deg: fov,
        })
    }
}

/// Yaw and pitch (degrees) that look along `d`, in the engine's convention
/// (forward = (cos yaw cos pitch, sin pitch, sin yaw cos pitch)).
pub fn look_angles(d: DVec3) -> (f32, f32) {
    let d = d.normalize();
    (d.z.atan2(d.x).to_degrees() as f32, d.y.asin().to_degrees() as f32)
}

/// Unit view direction for a pose.
pub fn forward(p: &CameraPose) -> DVec3 {
    let (y, pt) = ((p.yaw_deg as f64).to_radians(), (p.pitch_deg as f64).to_radians());
    DVec3::new(y.cos() * pt.cos(), pt.sin(), y.sin() * pt.cos())
}

/// Direction of the ray through pixel (`px`, `py`) of a `width` x `height`
/// picture (origin top-left, pixel centres at .5), as the renderer casts it.
pub fn pixel_ray(p: &CameraPose, width: u32, height: u32, px: f64, py: f64) -> DVec3 {
    let f = forward(p);
    let r = f.cross(DVec3::Y).normalize();
    let u = r.cross(f);
    let half = ((p.fov_deg as f64).to_radians() * 0.5).tan();
    let aspect = width as f64 / height.max(1) as f64;
    let ndc = (px / width as f64 * 2.0 - 1.0, 1.0 - py / height as f64 * 2.0);
    (f + r * half * ndc.0 + u * (half / aspect) * ndc.1).normalize()
}

/// Where a world point lands in a `width` x `height` picture, in pixels
/// from the top left, or None when it is behind the camera.
pub fn project_point(p: &CameraPose, width: u32, height: u32, point: DVec3) -> Option<(f64, f64)> {
    let f = forward(p);
    let r = f.cross(DVec3::Y).normalize();
    let u = r.cross(f);
    let d = point - DVec3::from_array(p.position);
    let z = d.dot(f);
    if z <= 1e-6 {
        return None;
    }
    let half = ((p.fov_deg as f64).to_radians() * 0.5).tan();
    let aspect = width as f64 / height.max(1) as f64;
    let nx = d.dot(r) / z / half;
    let ny = d.dot(u) / z / (half / aspect);
    Some(((nx + 1.0) * 0.5 * width as f64, (1.0 - ny) * 0.5 * height as f64))
}

/// Ask for a timing run: `frames` frames of one view after streaming settles.
#[derive(Clone, Debug)]
pub struct ProfileRequest {
    pub camera: CameraPose,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PassTime {
    pub name: String,
    pub ms_median: f64,
    pub ms_p95: f64,
}

/// How long frames of one view take, and what the world costs in memory.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Profile {
    pub frames: u32,
    pub output: [u32; 2],
    /// Resolution the rays are traced at before upscaling.
    pub internal: [u32; 2],
    /// "gpu timestamps" (per pass) or "wall clock" (whole frame, includes
    /// waiting for the GPU; less precise).
    pub timing_source: String,
    pub frame_ms_median: f64,
    pub frame_ms_p95: f64,
    pub frame_ms_max: f64,
    pub passes: Vec<PassTime>,
    /// Seconds streaming took to load everything in view before timing.
    pub stream_settle_s: f64,
    /// Chunks resident with real detail / uniform (all air or all solid).
    pub chunks_mixed: usize,
    pub chunks_uniform: usize,
    /// GPU memory reserved for the world, MB, and the fullest pool's fill.
    pub gpu_pools_mb: f64,
    pub pool_fill: f64,
}

#[derive(Clone, Debug)]
pub struct ViewRequest {
    pub camera: CameraPose,
    pub width: u32,
    pub height: u32,
    pub view: DebugView,
    /// Frames the picture is built up over (the temporal upscaler and
    /// light settle); none: [`PICTURE_FRAMES`]. Fewer are faster and
    /// noisier.
    pub frames: Option<u32>,
}

/// Frames a picture is built up over unless a request says otherwise.
pub const PICTURE_FRAMES: u32 = 16;
/// Fewest and most frames a request may ask for.
pub const PICTURE_FRAMES_RANGE: std::ops::RangeInclusive<u32> = 1..=64;

/// The open world, as a renderer needs it.
#[derive(Clone)]
pub struct WorldRef {
    pub name: String,
    pub source: Arc<dyn ChunkSource>,
    pub edits: Arc<EditList>,
    /// Material table (built-ins plus the project's), indexed by id. A new
    /// Arc means the materials changed: upload it before drawing.
    pub palette: Arc<voxel_core::materials::Palette>,
    /// The world's light (see `Session::lighting`).
    pub light: crate::lighting::LightParams,
    /// Moving voxel objects drawn over the world: props, debris and
    /// characters' parts (see `Session::scene`).
    pub objects: Arc<Vec<SceneObject>>,
    /// Lamps that light what is near them (`game.light`).
    pub lamps: Arc<Vec<Lamp>>,
    /// Visual effects written in Flare, as shapes seen from the camera of
    /// the picture (see `flare_run`; `flare_run::put` also adds their lamps
    /// to `lamps`). A shake of the screen in it turns the camera when the
    /// picture is drawn.
    pub flares: Arc<voxel_flare::Frame>,
    /// Smooth people, creatures and things.
    pub people: Arc<Vec<crate::people::ScenePerson>>,
}

/// A lamp that lights what is within `radius` metres of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub at: DVec3,
    pub radius: f32,
    /// Linear colour times strength (1 = a fully glowing surface).
    pub colour: [f32; 3],
}

/// A voxel model drawn as a separate object, placed anywhere and turned
/// any way (not stamped into the world's voxels).
#[derive(Clone, Debug)]
pub struct SceneObject {
    /// The model's content hash: the same key always means the same voxels.
    pub key: String,
    pub model: Arc<voxel_gen::VoxelModel>,
    /// Centre of the model's box, metres.
    pub position: DVec3,
    pub rotation: glam::DQuat,
    /// Edge of one model voxel, metres.
    pub voxel_size: f64,
    /// Stretches the turned model about its centre (identity: not at all).
    pub warp: glam::DMat3,
    /// Drawn in these colours (by name, linear) instead of its model's own.
    pub colours: SceneColours,
    /// The colours its model names, when `colours` is given.
    pub names: Arc<[crate::models::PrefabColour]>,
}

/// Colours by the names a model gives them, linear: what an entity is
/// drawn in instead of its model's own.
pub type SceneColours = Option<Arc<[(String, [f32; 3])]>>;

/// [`SceneColours`] from "#rrggbb" by name (None when there are none).
pub fn scene_colours(c: &std::collections::BTreeMap<String, String>) -> SceneColours {
    let list: Vec<(String, [f32; 3])> = c
        .iter()
        .filter_map(|(n, hex)| {
            let v = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()?;
            Some((n.clone(), voxel_core::materials::from_srgb(v & 0xff_ffff, 0, 0).albedo))
        })
        .collect();
    (!list.is_empty()).then(|| list.into())
}

/// An RGBA8 image, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RendererInfo {
    /// For example "headless GPU" or "editor viewport".
    pub kind: String,
    pub gpu: String,
    pub backend: String,
    /// True when images come from a software GPU (slow, but correct).
    pub software: bool,
}

/// Drawn effects without a world: over rounded sticks (a body, a blade) on
/// a floor of one-metre squares at height 0.
#[derive(Clone, Debug)]
pub struct FlareShot {
    pub frame: Arc<voxel_flare::Frame>,
    /// The camera `frame` was made for, before any shake.
    pub view: voxel_flare::View,
    pub width: u32,
    pub height: u32,
    /// Each with its linear colour.
    pub sticks: Vec<(voxel_flare::Limb, [f32; 3])>,
    /// 1 day, 0.2 night.
    pub light: f32,
    /// One colour (sRGB) everywhere in place of the floor and the sky.
    pub plain: Option<[u8; 3]>,
}

pub trait WorldRenderer: Send + Sync {
    fn info(&self) -> RendererInfo;
    /// Render each view of `world`. Must stream the world around each
    /// camera fully before taking the picture, within `cancel`'s deadline.
    fn render(&self, world: &WorldRef, views: &[ViewRequest], cancel: &Cancel) -> ApiResult<Vec<Image>>;
    /// One view of `world` where its drawn effects lie over `under` in
    /// place of the world's own picture; the world still hides them where
    /// it stands in front.
    fn render_over(&self, world: &WorldRef, view: &ViewRequest, under: Image, cancel: &Cancel) -> ApiResult<Image> {
        let _ = (world, view, under, cancel);
        Err(ApiError::new(
            ErrorCode::FailedPrecondition,
            "this renderer cannot draw effects over a picture",
        ))
    }
    /// Pictures of drawn effects without a world: quick.
    fn flares(&self, shots: Vec<FlareShot>, cancel: &Cancel) -> ApiResult<Vec<Image>> {
        let _ = (shots, cancel);
        Err(ApiError::new(
            ErrorCode::FailedPrecondition,
            "this renderer cannot draw effects alone",
        ))
    }
    /// The session's events, in order: invalidate what changed.
    fn on_event(&self, event: &Event);
    /// What the last picture left out, in words (figures that did not fit
    /// the model pool...). Empty when nothing was.
    fn last_notes(&self) -> Vec<String> {
        Vec::new()
    }

    /// A channel the session can send its events to directly. A renderer
    /// that offers one sees every event sent before a render request when
    /// that request arrives: an edit followed at once by a render shows the
    /// edit. Without one, events go through `on_event` from another thread
    /// and may arrive after the next render.
    fn event_sink(&self) -> Option<crossbeam_channel::Sender<Event>> {
        None
    }

    /// Time frames of one view. Renderers that cannot measure say so.
    fn profile(&self, world: &WorldRef, req: &ProfileRequest, cancel: &Cancel) -> ApiResult<Profile> {
        let _ = (world, req, cancel);
        Err(ApiError::new(ErrorCode::FailedPrecondition, "this renderer cannot profile"))
    }
}

/// A window a person is looking at (the editor's viewport). Lets an agent
/// see exactly what the person sees and move the shared camera.
pub trait LiveView: Send + Sync {
    /// The viewport as it is now, scaled to fit `max_width` x `max_height`
    /// (aspect kept).
    fn capture(&self, max_width: u32, max_height: u32) -> ApiResult<Image>;
    fn camera(&self) -> ApiResult<CameraPose>;
    fn set_camera(&self, pose: CameraPose) -> ApiResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_inverts_pixel_ray() {
        let c = CameraSpec {
            position: [3.0, 5.0, -2.0],
            look_at: Some([10.0, 0.0, 4.0]),
            fov: Some(65.0),
            ..Default::default()
        }
        .resolve("c")
        .unwrap();
        for (x, y) in [(0.5, 0.5), (320.0, 200.0), (639.5, 10.25)] {
            let d = pixel_ray(&c, 640, 400, x, y);
            let p = DVec3::from_array(c.position) + d * 17.0;
            let (px, py) = project_point(&c, 640, 400, p).unwrap();
            assert!((px - x).abs() < 1e-6 && (py - y).abs() < 1e-6, "{px} {py}");
        }
        assert!(project_point(&c, 640, 400, DVec3::from_array(c.position) - forward(&c)).is_none());
    }

    #[test]
    fn look_at_angles() {
        let c = CameraSpec {
            position: [0.0, 10.0, 0.0],
            look_at: Some([10.0, 0.0, 0.0]),
            ..Default::default()
        }
        .resolve("camera")
        .unwrap();
        assert!((c.yaw_deg - 0.0).abs() < 1e-4 && (c.pitch_deg + 45.0).abs() < 1e-4);
        let f = forward(&c);
        assert!((f - DVec3::new(1.0, -1.0, 0.0).normalize()).length() < 1e-5);
        let c = CameraSpec {
            position: [0.0; 3],
            look_at: Some([0.0, 0.0, 5.0]),
            ..Default::default()
        }
        .resolve("c")
        .unwrap();
        assert!((c.yaw_deg - 90.0).abs() < 1e-4);
        assert!(
            CameraSpec {
                position: [0.0; 3],
                look_at: Some([1.0; 3]),
                yaw: Some(3.0),
                ..Default::default()
            }
            .resolve("c")
            .is_err()
        );
    }
}
