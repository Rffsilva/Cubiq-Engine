//! Animation over MCP: rigs (rigid voxel parts on pivots) and their
//! keyframed clips, and pictures of a clip frame by frame.

use std::sync::Arc;

use glam::{DVec3, IVec3};
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_anim::{Clip, Rig};
use voxel_api::render::{CameraPose, DebugView, ViewRequest, WorldRef, look_angles};
use voxel_api::session::rigs::RigInfo;
use voxel_api::{ApiError, limits::VOXEL};
use voxel_gen::{Edit, EditList, EditMode, Generator, Placement, Shape, flat::Flat};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct RigList {
    pub rigs: Vec<RigInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RigFile {
    pub name: String,
    pub rig: Rig,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigSave {
    /// Rig name (a-z, 0-9, '-', '_'). "player" replaces the built-in rig
    /// every player uses.
    pub name: String,
    pub rig: Rig,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClipSave {
    /// The rig to add the clip to (a built-in rig is copied into the
    /// project first).
    pub rig: String,
    /// Clip name: "wave", "attack". idle, walk, run, jump and fall are
    /// played automatically for characters.
    pub name: String,
    pub clip: Clip,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RigSaved {
    pub rig: RigInfo,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RigDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigPreviewArgs {
    pub name: String,
    /// Clip to show frame by frame. Left out: the rest pose from four
    /// sides.
    #[serde(default)]
    pub clip: Option<String>,
    /// Models it carries, exactly as `game.attach` would put them:
    /// [{"part": "hand_r", "model": "sword", "offset": [0, -0.08, 0],
    /// "turn": [0, -90, 0]}]. To see that a sword sits in the hand.
    #[serde(default)]
    pub carry: Vec<voxel_sim::Attachment>,
    /// Frames of the clip, evenly spaced (1 to 8).
    #[serde(default = "four")]
    pub frames: u32,
    /// Look from the figure's right side (default; shows forward and back
    /// swings), "front" or "back".
    #[serde(default)]
    pub side: Side,
    #[serde(default)]
    pub view: DebugView,
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    #[serde(default = "tile_h")]
    pub tile_height: u32,
    /// Come closer: 4 shows a quarter of it, as large as the whole was (1
    /// to 32).
    #[serde(default)]
    pub zoom: Option<f64>,
    /// With zoom: the part to look at, for example "head". Left out: the
    /// middle.
    #[serde(default)]
    pub part: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Right,
    Left,
    Front,
    Back,
}

fn four() -> u32 {
    4
}
fn tile_w() -> u32 {
    320
}
fn tile_h() -> u32 {
    320
}

#[tool_router(router = rig_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Rigs for animation: the project's (assets/rigs/<name>.toml) and the built-in ones: \"player\", which every player uses, and \"human\", a person with elbows and knees. A rig is parts (each a prefab on a pivot) and clips (keyframed turns).",
        annotations(read_only_hint = true)
    )]
    async fn rig_list(&self, ct: CancellationToken) -> Result<Json<RigList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(RigList { rigs: s.rig_list()? })).await
    }

    #[tool(
        description = "A rig in full: parts (name, model prefab, parent, pivot, offset) and clips (length, looping, keys per part: t seconds, rot degrees [x, y, z], pos metres, ease). Coordinates: metres, y up, the entity faces +x, +z is its right, feet at the origin. Copy the built-in \"player\" to start a new character.",
        annotations(read_only_hint = true)
    )]
    async fn rig_get(&self, ct: CancellationToken, Parameters(a): Parameters<RigName>) -> Result<Json<RigFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(RigFile {
                rig: s.rig_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Create or replace a rig. Parts list parents before children; `pivot` is the joint in the parent's frame (or the entity's: feet at the origin, facing +x); `offset` is the centre of the part's model from the pivot at rest (a leg hanging from the hip: [0, -0.4, 0]). `model` is a prefab (use detail 2 to 16 in the model workshop for finer voxels). Key turns are degrees about x, y, z: z swings a part forward/back, x sideways, y turns it. Refused with the list of problems if it would not work. Check it with rig_preview.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn rig_save(&self, ct: CancellationToken, Parameters(a): Parameters<RigSave>) -> Result<Json<RigSaved>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(RigSaved {
                rig: s.rig_save(&a.name, &a.rig)?,
            })
        })
        .await
    }

    #[tool(
        description = "Add or replace one clip of a rig key by key (motion_write is easier: it writes a clip from movement in words and says how it looks), keeping its parts and other clips. Scripts play it with game.play(id, name); idle, walk, run, jump and fall play by themselves on characters. Looping clips repeat; others hold their last pose. Keys: [{t, rot: [x, y, z] degrees, pos: [x, y, z] metres (optional), ease: smooth|linear|step}] per part name.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn clip_save(&self, ct: CancellationToken, Parameters(a): Parameters<ClipSave>) -> Result<Json<RigSaved>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(RigSaved {
                rig: s.clip_save(&a.rig, &a.name, &a.clip)?,
            })
        })
        .await
    }

    #[tool(
        description = "Delete a project rig file. A built-in rig of the same name (\"player\") comes back.",
        annotations(destructive_hint = true)
    )]
    async fn rig_delete(&self, ct: CancellationToken, Parameters(a): Parameters<RigName>) -> Result<Json<RigDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.rig_delete(&a.name)?;
            Ok(RigDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Pictures of a rig: its rest pose from four sides, or a clip frame by frame side by side (time under each frame), with the models it carries (carry). `zoom` with `part` shows one part large. Use after rig_save or clip_save to see that parts join up and motions look right. Figures are drawn larger than life so their fine voxels show (the note says how much).",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn rig_preview(&self, ct: CancellationToken, Parameters(a): Parameters<RigPreviewArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            if !(1..=8).contains(&a.frames) {
                return Err(ApiError::invalid("frames", "1 to 8 frames"));
            }
            let zoom = crate::prefab_tools::zoom(a.zoom)?;
            let (name, clip, frames, carry) = (a.name.clone(), a.clip.clone(), a.frames, a.carry.clone());
            let part = a.part.clone();
            // Each frame posed into one model, all standing in a row along z.
            let (posed, palette, times, spots, smooth) = self
                .session_call(move |s| {
                    let rig = s.rig_get(&name)?;
                    let mut times = Vec::new();
                    let mut poses = Vec::new();
                    match &clip {
                        Some(c) => {
                            let cl = rig.clips.get(c).ok_or_else(|| {
                                let have: Vec<&str> = rig.clips.keys().map(String::as_str).collect();
                                ApiError::invalid("clip", format!("rig '{name}' has no clip '{c}' (it has: {})", have.join(", ")))
                            })?;
                            let n = frames as f64;
                            for i in 0..frames {
                                let t = if cl.looping || frames == 1 {
                                    cl.length * i as f64 / n
                                } else {
                                    cl.length * i as f64 / (n - 1.0)
                                };
                                times.push(Some(t));
                                poses.push(rig.sample(cl, t));
                            }
                        }
                        None => {
                            times.push(None);
                            poses.push(rig.rest());
                        }
                    }
                    let part = match &part {
                        None => None,
                        Some(p) => Some(rig.part_index(p).ok_or_else(|| {
                            let have: Vec<&str> = rig.parts.iter().map(|p| p.name.as_str()).collect();
                            ApiError::invalid("part", format!("the rig has no part '{p}' (it has: {})", have.join(", ")))
                        })?),
                    };
                    // The parts looked at, metres from the feet.
                    let spots: Vec<Option<DVec3>> = poses.iter().map(|p| part.map(|i| rig.pose(p)[i].centre)).collect();
                    if let Some(p) = s.rig_person(&rig)? {
                        // What it holds, each frame at the origin.
                        let held = poses.iter().map(|p| s.carried(&rig, p, DVec3::ZERO, &carry)).collect::<Vec<_>>();
                        return Ok((Vec::new(), s.palette(), times, spots, Some((p, rig, poses, held))));
                    }
                    let posed: Vec<_> = poses
                        .iter()
                        .map(|p| s.rig_pose_carrying(&rig, p, &carry))
                        .collect::<Result<_, _>>()?;
                    Ok((posed, s.palette(), times, spots, None))
                })
                .await?;
            let models: Vec<_> = posed.into_iter().map(|(m, v, feet)| (Arc::new(m), VOXEL / v, feet)).collect();
            let scale = models.iter().map(|m| m.1).fold(1.0, f64::max);
            let edits = Arc::new(EditList::default());
            let height = match &smooth {
                Some((p, ..)) => p.height() as f64,
                None => models.iter().map(|(m, ..)| m.size().y as f64 * VOXEL).fold(0.0, f64::max),
            };
            let width = models
                .iter()
                .map(|(m, ..)| m.size().x.max(m.size().z) as f64 * VOXEL)
                .fold(0.0, f64::max);
            let dist = (height.max(width) * 1.3).max(2.0);
            // Frames stand in a row across the line of sight, far enough
            // apart that each picture shows one.
            let across = match a.side {
                Side::Right | Side::Left => IVec3::X,
                Side::Front | Side::Back => IVec3::Z,
            };
            let spacing = ((dist * 1.4 + width) / VOXEL).ceil() as i32;
            let mut centres = Vec::new();
            for (i, (m, scale, feet)) in models.iter().enumerate() {
                let base = across * (i as i32 * spacing);
                let origin = base - feet.round().as_ivec3();
                edits.push(Edit {
                    shape: Shape::Model {
                        model: m.clone(),
                        at: Placement {
                            origin,
                            turns: 0,
                            mirror: false,
                        },
                    },
                    mode: EditMode::Stamp { carve_air: false },
                    material: 0,
                });
                let look = spots[i].map_or(DVec3::Y * height * 0.5, |p| p * *scale);
                centres.push(base.as_dvec3() * VOXEL + look);
            }
            let mut people = Vec::new();
            let mut objects = Vec::new();
            if let Some((p, rig, poses, held)) = &smooth {
                for (i, pose) in poses.iter().enumerate() {
                    let at = (across * (i as i32 * spacing)).as_dvec3() * VOXEL;
                    people.push(p.posed(
                        rig,
                        pose,
                        glam::DAffine3::from_translation(at),
                        a.carry.iter().map(|a| a.part.as_str()),
                    ));
                    let (things, more) = held[i].clone();
                    objects.extend(things.into_iter().map(|mut o| {
                        o.position += at;
                        o
                    }));
                    people.extend(more.into_iter().map(|mut p| {
                        p.place = glam::DAffine3::from_translation(at) * p.place;
                        p
                    }));
                    centres.push(at + spots[i].unwrap_or(DVec3::Y * height * 0.5));
                }
            }
            let ground = Generator::Flat(Flat {
                height: 0.0,
                top: voxel_core::materials::id::GRASS,
                under: voxel_core::materials::id::DIRT,
                top_depth: 0.25,
            });
            let world = WorldRef {
                people: Arc::new(people),
                name: format!("rig preview {}", a.name),
                source: ground.source(1, edits.clone()),
                edits,
                palette,
                light: voxel_api::lighting::LightParams::classic(),
                objects: Arc::new(objects),
                lamps: Default::default(),
                flares: Default::default(),
            };
            let mut tiles = Vec::new();
            let mut views = Vec::new();
            let rest = times.len() == 1 && times[0].is_none();
            let dirs: Vec<(DVec3, String)> = if rest {
                vec![
                    (DVec3::new(1.0, 0.0, 0.25), "FRONT".into()),
                    (DVec3::new(0.25, 0.0, 1.0), "RIGHT".into()),
                    (DVec3::new(-1.0, 0.0, -0.25), "BACK".into()),
                    (DVec3::new(-0.25, 0.0, -1.0), "LEFT".into()),
                ]
            } else {
                let d = match a.side {
                    Side::Right => DVec3::new(0.2, 0.0, 1.0),
                    Side::Left => DVec3::new(0.2, 0.0, -1.0),
                    Side::Front => DVec3::new(1.0, 0.0, 0.2),
                    Side::Back => DVec3::new(-1.0, 0.0, 0.2),
                };
                times.iter().map(|t| (d, format!("t = {:.2} s", t.unwrap_or(0.0)))).collect()
            };
            for (i, (d, label)) in dirs.into_iter().enumerate() {
                let c = centres[if rest { 0 } else { i }];
                let dist = dist / zoom;
                let eye = c + d.normalize() * dist + DVec3::Y * dist * 0.2;
                let (yaw, pitch) = look_angles(c - eye);
                views.push(ViewRequest {
                    camera: CameraPose {
                        position: eye.to_array(),
                        yaw_deg: yaw,
                        pitch_deg: pitch,
                        fov_deg: 50.0,
                    },
                    width: tw,
                    height: th,
                    view: a.view,
                    frames: None,
                });
                tiles.push(label);
            }
            let cams: Vec<CameraPose> = views.iter().map(|v| v.camera).collect();
            let (imgs, root, dir, info) = self.render_world_views(ct, Some(world), views).await?;
            let tiles: Vec<(voxel_api::render::Image, String)> = imgs.into_iter().zip(tiles).collect();
            let cols = if rest { 2 } else { tiles.len().min(4) as u32 };
            let sheet = im::contact_sheet(&tiles, cols);
            let label = match &a.clip {
                Some(c) => format!("rig-{}-{c}", a.name),
                None => format!("rig-{}", a.name),
            };
            let path = save(&dir, &label, &sheet)?;
            let how = match &smooth {
                Some(_) => "drawn smooth, as the rig's `smooth` says".to_string(),
                None => format!("drawn {scale:.0}x life size so the parts' fine voxels show"),
            };
            let mut notes = vec![format!("{how}; the figure faces +x (FRONT), +z is its right")];
            if info.software {
                notes.push("rendered on a software GPU: correct but slow".into());
            }
            Ok::<_, ApiError>((
                sheet.clone(),
                Rendered {
                    path: rel(&root, &path),
                    width: sheet.width,
                    height: sheet.height,
                    cameras: cams,
                    renderer: info,
                    notes,
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}
