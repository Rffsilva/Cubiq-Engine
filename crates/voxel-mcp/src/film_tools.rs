//! Films over MCP: a scene, its actors, camera and sound written as one
//! file, and pictures of any of its moments.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use voxel_api::film::Set;
use voxel_api::render::{CameraPose, Image, WorldRenderer};
use voxel_api::{ApiError, Cancel, ErrorCode};

use crate::image as im;
use crate::render_tools::{RENDER_TIMEOUT, Rendered, image_result, rel, save, size};
use crate::tools::{ToolError, VoxelServer};

const MOST: usize = 12;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FilmLookArgs {
    /// The film file in the project, for example "films/duel.json".
    pub file: String,
    /// Moments to show, seconds, at most 12. Default: six over the film.
    #[serde(default)]
    pub times: Vec<f64>,
    /// Width of each picture; its height follows the film's shape.
    #[serde(default = "tile")]
    pub tile_width: u32,
    /// Draw the film's motion blur too, as the video will have it: slow,
    /// each moment is then drawn `samples` times.
    #[serde(default)]
    pub blur: bool,
}

fn tile() -> u32 {
    416
}

#[tool_router(router = film_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Pictures of moments of a film. A film is one JSON file in the project: `seconds`, `fps`, `width`, `height`, `light` (as lighting_set), `camera` {fov, keys: [{t, pos, look_at}]}, `models` {name: {clay: file, voxel: metres}}, `props` [{model, pos, yaw, scale}], `actors` [{clay, motion: a .kata file, voxel, finer: {head: 0.004}, cloth: [...], held: [{model, bone, aim}]}], `falling` (petals, snow), `flares` (drawn effects written in Flare: [{name, at: seconds, until, pos | actor + part, offset, aims, target, target_part, with, scale, colors}] and [{set, actor}] for those the moments of an actor's movement start), `blur`, `sound`. File names count from the film's folder. An actor's skin and cloth bend with the movement, which a rig in a game cannot do. Cloth: {kind: skirt|sleeve, bone, colour, length, top: [half depth, half width], hem: [..], pleats}. The guide has a whole example. Make the video itself with `cubiq film FILE --video OUT.mp4`.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn film_look(&self, ct: CancellationToken, Parameters(a): Parameters<FilmLookArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            if a.times.len() > MOST {
                return Err(ApiError::invalid("times", format!("at most {MOST} moments")));
            }
            let w = size("tile_width", a.tile_width)?;
            let name = a.file.clone();
            let file = self
                .session_call(move |s| s.import_path(&name).map_err(|e| e.with_field("file")))
                .await?;
            // Without a GPU the film's own mistakes are still told.
            let gpu = self.renderer();
            let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("renders")?))).await?;
            let (times, blur) = (a.times.clone(), a.blur);
            let cancel = Cancel::new(Some(RENDER_TIMEOUT));
            let _stop = Stop(cancel.clone());
            // Building models and cloth takes a while: not on the session.
            let work = tokio::task::spawn_blocking(move || {
                let mut set = checked(&file, &times)?;
                let gpu = gpu?;
                pictures(&mut set, &times, w, blur, gpu.as_ref(), &cancel).map(|p| (p, gpu.info()))
            });
            let ((shots, blurred), info) = tokio::select! {
                r = work => r.map_err(|e| ApiError::internal(e.to_string()))??,
                _ = ct.cancelled() => return Err(ApiError::new(ErrorCode::Cancelled, "cancelled")),
            };
            let mut tiles: Vec<(Image, String)> = Vec::new();
            let mut cameras: Vec<CameraPose> = Vec::new();
            for (t, img, camera) in shots {
                cameras.push(camera);
                tiles.push((img, format!("{t:.2} s")));
            }
            let sheet = im::contact_sheet(&tiles, tiles.len().min(3) as u32);
            let path = save(&dir, "film", &sheet)?;
            let mut notes = vec![format!("make the video with: cubiq film {} --video out.mp4", a.file)];
            if blurred && !a.blur {
                notes.push("the film has motion blur at some of these moments: blur: true shows it".into());
            }
            if info.software {
                notes.push("rendered on a software GPU: correct but slow".into());
            }
            Ok::<_, ApiError>((
                sheet.clone(),
                Rendered {
                    path: rel(&root, &path),
                    width: sheet.width,
                    height: sheet.height,
                    cameras,
                    renderer: info,
                    notes,
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}

/// Tells the drawing to stop when nobody waits for it any more.
struct Stop(Cancel);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

type Shot = (f64, Image, CameraPose);

/// The film, when it has all these moments.
fn checked(file: &std::path::Path, times: &[f64]) -> Result<Set, ApiError> {
    let set = Set::load(file)?;
    let end = set.film.seconds;
    if times.iter().any(|t| !(0.0..=end).contains(t)) {
        return Err(ApiError::invalid("times", format!("the film runs from 0 to {end} s")));
    }
    Ok(set)
}

/// The pictures, and whether the film has motion blur at any of them.
fn pictures(
    set: &mut Set,
    times: &[f64],
    width: u32,
    blur: bool,
    gpu: &dyn WorldRenderer,
    cancel: &Cancel,
) -> Result<(Vec<Shot>, bool), ApiError> {
    let end = set.film.seconds;
    let times: Vec<f64> = if times.is_empty() {
        (0..6).map(|i| end * i as f64 / 5.0).collect()
    } else {
        times.to_vec()
    };
    let height = (width as u64 * set.film.height as u64 / set.film.width.max(1) as u64).clamp(16, 4096) as u32;
    let blurred = times.iter().any(|t| set.moments(*t).len() > 1);
    if !blur {
        set.film.blur.clear();
    }
    let draw = |t: f64| Ok((t, set.picture(gpu, t, (width, height), cancel)?, set.camera(t)));
    Ok((times.into_iter().map(draw).collect::<Result<_, ApiError>>()?, blurred))
}
