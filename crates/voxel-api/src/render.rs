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

use crate::error::{ApiError, ApiResult};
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

#[derive(Clone, Debug)]
pub struct ViewRequest {
    pub camera: CameraPose,
    pub width: u32,
    pub height: u32,
    pub view: DebugView,
}

/// The open world, as a renderer needs it.
#[derive(Clone)]
pub struct WorldRef {
    pub name: String,
    pub source: Arc<dyn ChunkSource>,
    pub edits: Arc<EditList>,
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

pub trait WorldRenderer: Send + Sync {
    fn info(&self) -> RendererInfo;
    /// Render each view of `world`. Must stream the world around each
    /// camera fully before taking the picture, within `cancel`'s deadline.
    fn render(&self, world: &WorldRef, views: &[ViewRequest], cancel: &Cancel) -> ApiResult<Vec<Image>>;
    /// The session's events, in order: invalidate what changed.
    fn on_event(&self, event: &Event);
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
