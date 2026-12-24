//! Films over MCP: a scene, its actors, camera and sound written as one
//! file, and pictures of any of its moments.

use std::sync::Arc;

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::film::Set;
use voxel_api::render::{CameraPose, Image, ViewRequest, WorldRef};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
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
}

fn tile() -> u32 {
    416
}

#[tool_router(router = film_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Pictures of moments of a film. A film is one JSON file in the project: `seconds`, `fps`, `width`, `height`, `light` (as lighting_set), `camera` {fov, keys: [{t, pos, look_at}]}, `models` {name: {clay: file, voxel: metres}}, `props` [{model, pos, yaw, scale}], `actors` [{clay, motion: a .kata file, voxel, finer: {head: 0.004}, cloth: [...], held: [{model, bone, aim}]}], `falling` (petals, snow), `flares` (drawn effects written in Flare: [{name, at: seconds, until, pos | actor + part, target, scale, colors}] and [{set, actor}] for those the moments of an actor's movement start), `blur`, `sound`. File names count from the film's folder. An actor's skin and cloth bend with the movement, which a rig in a game cannot do. Cloth: {kind: skirt|sleeve, bone, colour, length, top: [half depth, half width], hem: [..], pleats}. The guide has a whole example. Make the video itself with `cubiq film FILE --video OUT.mp4`.",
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
            let times = a.times.clone();
            // Building models and cloth takes a while: not on the session.
            let shots = tokio::task::spawn_blocking(move || shots(&file, &times, w))
                .await
                .map_err(|e| ApiError::internal(e.to_string()))??;
            let mut tiles: Vec<(Image, String)> = Vec::new();
            let mut cameras: Vec<CameraPose> = Vec::new();
            let mut last = None;
            for (t, world, view) in shots {
                cameras.push(view.camera);
                let (mut imgs, root, dir, info) = self.render_world_views(ct.clone(), Some(world), vec![view]).await?;
                tiles.extend(imgs.pop().map(|i| (i, format!("{t:.2} s"))));
                last = Some((root, dir, info));
            }
            let (root, dir, info) = last.ok_or_else(|| ApiError::invalid("times", "no moment to show"))?;
            let sheet = im::contact_sheet(&tiles, tiles.len().min(3) as u32);
            let path = save(&dir, "film", &sheet)?;
            let mut notes = vec![format!("make the video with: cubiq film {} --video out.mp4", a.file)];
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

type Shot = (f64, WorldRef, ViewRequest);

fn shots(file: &std::path::Path, times: &[f64], width: u32) -> Result<Vec<Shot>, ApiError> {
    let mut set = Set::load(file)?;
    let end = set.film.seconds;
    let times: Vec<f64> = if times.is_empty() {
        (0..6).map(|i| end * i as f64 / 5.0).collect()
    } else {
        times.to_vec()
    };
    let height = (width as u64 * set.film.height as u64 / set.film.width.max(1) as u64).clamp(16, 4096) as u32;
    let mut out = Vec::new();
    let mut palette = None;
    for t in times {
        if !(0.0..=end).contains(&t) {
            return Err(ApiError::invalid("times", format!("the film runs from 0 to {end} s")));
        }
        let mut world = set.scene(t)?;
        let seen = set.flares(t, &set.camera(t), width as f32 / height as f32);
        voxel_api::flare_run::put(&mut world, seen);
        palette = Some(world.palette.clone());
        let view = ViewRequest {
            camera: set.camera(t),
            width,
            height,
            view: Default::default(),
        };
        out.push((t, world, view));
    }
    // Colours only get added: the last table serves every moment.
    if let Some(p) = palette {
        out.iter_mut().for_each(|o| o.1.palette = Arc::clone(&p));
    }
    Ok(out)
}
