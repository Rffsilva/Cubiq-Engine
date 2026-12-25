//! Cutscenes over MCP: save, read, list, delete, and a strip of rendered
//! frames to check a camera move before a game plays it.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::render::{CameraPose, ViewRequest};
use voxel_api::session::cutscenes::CutsceneInfo;
use voxel_cutscene::{Cutscene, Shot};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct CutsceneList {
    pub cutscenes: Vec<CutsceneInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutsceneName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CutsceneFile {
    pub name: String,
    pub cutscene: Cutscene,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutsceneSave {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    pub cutscene: Cutscene,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CutsceneDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutscenePreviewArgs {
    /// A saved cutscene's name...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or a cutscene to try without saving.
    #[serde(default)]
    pub cutscene: Option<Cutscene>,
    /// Moments to show, seconds (at most 12). Default: 6 evenly spread
    /// from start to end.
    #[serde(default)]
    pub times: Vec<f64>,
    /// Pixels per frame (default 384 x 216, 16:9 like the game).
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    #[serde(default = "tile_h")]
    pub tile_height: u32,
}

fn tile_w() -> u32 {
    384
}
fn tile_h() -> u32 {
    216
}

#[derive(Serialize, JsonSchema)]
pub struct CutscenePreview {
    #[serde(flatten)]
    pub rendered: Rendered,
    /// The camera at each frame's moment.
    pub shots: Vec<TimedShot>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TimedShot {
    pub t: f64,
    #[serde(flatten)]
    pub shot: Shot,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<String>,
}

#[tool_router(router = cutscene_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The project's cutscenes: name, description, keys, captions and length.",
        annotations(read_only_hint = true)
    )]
    async fn cutscene_list(&self, ct: CancellationToken) -> Result<Json<CutsceneList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(CutsceneList {
                cutscenes: s.cutscene_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "One saved cutscene (shots, captions, events), to read or change. Example: {\"name\": \"intro\"}.",
        annotations(read_only_hint = true)
    )]
    async fn cutscene_get(&self, ct: CancellationToken, Parameters(a): Parameters<CutsceneName>) -> Result<Json<CutsceneFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(CutsceneFile {
                cutscene: s.cutscene_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a cutscene: a camera move through keys, with captions. Keys (in time order): {t seconds, pos [x,y,z], look_at [x,y,z], fov degrees (default 60; smaller zooms in), cut (jump here instead of flying), hold (stay on this key until the next)}. The camera flies a smooth curve through all keys. Captions: {t, seconds, text} at the bottom of the screen. bars (default true) adds black bars; ease (default true) starts slowly and comes to rest. Example, a 6 s fly-over: {\"name\":\"intro\",\"cutscene\":{\"keys\":[{\"t\":0,\"pos\":[-30,20,-30],\"look_at\":[0,5,0]},{\"t\":3,\"pos\":[0,25,-35],\"look_at\":[0,5,0]},{\"t\":6,\"pos\":[25,12,-20],\"look_at\":[0,8,0],\"fov\":45}],\"captions\":[{\"t\":0.5,\"seconds\":3,\"text\":\"The old fort\"}]}}. Check it with cutscene_preview; games play it with game.cutscene(player, name).",
        annotations(idempotent_hint = true)
    )]
    async fn cutscene_save(&self, ct: CancellationToken, Parameters(a): Parameters<CutsceneSave>) -> Result<Json<CutsceneInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.cutscene_save(&a.name, &a.cutscene))
            .await
    }

    #[tool(
        description = "Delete a saved cutscene file from the project. Example: {\"name\": \"intro\"}.",
        annotations(destructive_hint = true)
    )]
    async fn cutscene_delete(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<CutsceneName>,
    ) -> Result<Json<CutsceneDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.cutscene_delete(&a.name)?;
            Ok(CutsceneDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Frames of a cutscene rendered in the open world, as a strip of moments with the time, captions and black bars as players see them. Check framing, that the subject stays in view, and the pacing, before saving or playing it. Give a saved name or a cutscene object.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<CutscenePreview>()
    )]
    async fn cutscene_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<CutscenePreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            let c = match (a.name.clone(), a.cutscene.clone()) {
                (Some(n), None) => self.session_call(move |s| s.cutscene_get(&n)).await?,
                (None, Some(c)) => c,
                _ => return Err(ApiError::invalid("name", "give name or cutscene, not both")),
            };
            if let Some((f, m)) = c.problems().into_iter().next() {
                return Err(ApiError::invalid(format!("cutscene.{f}"), m));
            }
            let len = c.length();
            let times: Vec<f64> = if a.times.is_empty() {
                (0..6).map(|i| len * i as f64 / 5.0).collect()
            } else {
                a.times.clone()
            };
            if times.len() > 12 || times.iter().any(|t| !t.is_finite()) {
                return Err(ApiError::invalid("times", "at most 12 finite numbers"));
            }
            let mut shots = Vec::new();
            let mut views = Vec::new();
            for &t in &times {
                let s = c.sample(t).expect("has keys");
                views.push(ViewRequest {
                    camera: CameraPose {
                        position: s.pos,
                        yaw_deg: s.yaw as f32,
                        pitch_deg: s.pitch as f32,
                        fov_deg: s.fov as f32,
                    },
                    width: tw,
                    height: th,
                    view: Default::default(),
                    frames: None,
                });
                shots.push(TimedShot {
                    t,
                    shot: s,
                    captions: c.captions_at(t).into_iter().map(str::to_string).collect(),
                });
            }
            let (imgs, root, dir, info) = self.render_world_views(ct.clone(), None, views.clone()).await?;
            let mut tiles = Vec::new();
            for (mut img, sh) in imgs.into_iter().zip(&shots) {
                if c.bars {
                    let bar = (img.height as f32 * 0.1) as i32;
                    let (w, h) = (img.width as i32, img.height as i32);
                    im::fill_rect(&mut img, 0, 0, w, bar, [0, 0, 0], 1.0);
                    im::fill_rect(&mut img, 0, h - bar, w, bar, [0, 0, 0], 1.0);
                }
                for (i, line) in sh.captions.iter().enumerate() {
                    let text: String = line.chars().take(60).collect();
                    let x = (img.width as i32 - im::text_width(&text, 1)) / 2;
                    let y = img.height as i32 - (img.height as f32 * 0.1) as i32 - 14 - 12 * i as i32;
                    im::label(&mut img, x.max(2), y, &text, 1, [255, 255, 255]);
                }
                tiles.push((img, format!("{:.1} s  fov {:.0}", sh.t, sh.shot.fov)));
            }
            let sheet = im::contact_sheet(&tiles, if tiles.len() > 4 { 3 } else { 2 });
            let path = save(&dir, "cutscene", &sheet)?;
            let mut notes = vec![format!(
                "{:.1} s long, {} keys; frames left to right, top to bottom",
                len,
                c.keys.len()
            )];
            if info.software {
                notes.push("rendered on a software GPU: correct but slow".into());
            }
            Ok::<_, ApiError>((
                sheet.clone(),
                CutscenePreview {
                    rendered: Rendered {
                        path: rel(&root, &path),
                        width: sheet.width,
                        height: sheet.height,
                        cameras: views.iter().map(|v| v.camera).collect(),
                        renderer: info,
                        notes,
                    },
                    shots,
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}
