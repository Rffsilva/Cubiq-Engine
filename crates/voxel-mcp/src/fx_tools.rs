//! Particle effects over MCP: list, read, save, delete, and pictures of
//! an effect at several moments of its life.

use std::sync::Arc;

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::lighting::{LightParams, Lighting};
use voxel_api::render::{CameraPose, ViewRequest, WorldRef, look_angles};
use voxel_api::session::effects::EffectInfo;
use voxel_api::{ApiError, MaterialRef};
use voxel_fx::{Effect, Emitter};
use voxel_gen::{Edit, EditList, EditMode, Generator, Shape, flat::Flat};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct EffectList {
    pub effects: Vec<EffectInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EffectName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EffectFile {
    pub name: String,
    pub effect: Effect,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EffectSave {
    /// a-z, 0-9, '-', '_'. A built-in name replaces that effect in this
    /// project.
    pub name: String,
    pub effect: Effect,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EffectDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EffectPreviewArgs {
    /// A saved or built-in effect's name...
    #[serde(default)]
    pub name: Option<String>,
    /// ...or an effect to try without saving.
    #[serde(default)]
    pub effect: Option<Effect>,
    /// Seconds after the start to show, at most 8. Default: six moments
    /// over its life.
    #[serde(default)]
    pub times: Vec<f64>,
    /// What "surface" means (default dirt).
    #[serde(default)]
    pub material: Option<String>,
    /// Night shows glowing particles best.
    #[serde(default)]
    pub night: bool,
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    #[serde(default = "tile_h")]
    pub tile_height: u32,
}

fn tile_w() -> u32 {
    256
}
fn tile_h() -> u32 {
    256
}

#[tool_router(router = fx_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Particle effects, made of small cubes: built-in (dust, debris, sparks, smoke, splash) and the project's, with particle counts and length. Drawn effects (hits, auras, sword trails, beams, flashes) are flares: flare_list.",
        annotations(read_only_hint = true)
    )]
    async fn effect_list(&self, ct: CancellationToken) -> Result<Json<EffectList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(EffectList { effects: s.effect_list()? }))
            .await
    }

    #[tool(description = "One effect's settings, to copy or change.", annotations(read_only_hint = true))]
    async fn effect_get(&self, ct: CancellationToken, Parameters(a): Parameters<EffectName>) -> Result<Json<EffectFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(EffectFile {
                effect: s.effect_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a particle effect (small cubes; for drawn anime effects write a flare: flare_language). burst (all at once) and/or rate per second for duration s; life [min,max] s; speed [min,max] m/s; direction [x,y,z] and spread degrees (0 jet, 180 all around); radius m (start in a ball); gravity m/s² (-9.8 falls, positive rises like smoke); drag (0 none, 3 strong); size [birth, death] m; materials over life, birth first (glowing materials glow: define them with material_define emission; \"surface\" = the material that was hit); spin. Example fire: {\"name\":\"fire\",\"effect\":{\"rate\":40,\"duration\":5,\"life\":[0.4,0.9],\"speed\":[0.5,1.5],\"spread\":15,\"radius\":0.25,\"gravity\":2,\"drag\":1,\"size\":[0.2,0.04],\"materials\":[\"flame_yellow\",\"flame_orange\",\"smoke_grey\"]}}. Check with effect_preview; scripts start it with game.effect(name, pos).",
        annotations(idempotent_hint = true)
    )]
    async fn effect_save(&self, ct: CancellationToken, Parameters(a): Parameters<EffectSave>) -> Result<Json<EffectInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.effect_save(&a.name, &a.effect))
            .await
    }

    #[tool(
        description = "Delete the project's effect file (a built-in of the same name comes back).",
        annotations(destructive_hint = true)
    )]
    async fn effect_delete(&self, ct: CancellationToken, Parameters(a): Parameters<EffectName>) -> Result<Json<EffectDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.effect_delete(&a.name)?;
            Ok(EffectDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Pictures of an effect at several moments after it starts (a 1 m grid floor for scale), without a game: check its shape, size, colours and timing. Pass effect to try settings before saving. Particles smaller than a world voxel (6.25 cm) show as one voxel.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn effect_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<EffectPreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            let (name, given) = (a.name.clone(), a.effect.clone());
            let (fx, palette, mats) = self
                .session_call(move |s| {
                    let fx = match (given, name) {
                        (Some(fx), _) => fx,
                        (None, Some(n)) => s.effect_get(&n)?,
                        (None, None) => return Err(ApiError::invalid("name", "give name or effect")),
                    };
                    if let Some((f, m)) = s.effect_problems(&fx).into_iter().next() {
                        return Err(ApiError::invalid(format!("effect.{f}"), m));
                    }
                    let mut mats = std::collections::HashMap::new();
                    for m in fx.materials.iter().chain(std::iter::once(&"dirt".to_string())) {
                        if let Ok(id) = s.materials().resolve("m", &MaterialRef::Name(m.clone())) {
                            mats.insert(m.clone(), id);
                        }
                    }
                    Ok((fx, s.palette(), mats))
                })
                .await?;
            let surface = a.material.clone().unwrap_or_else(|| "dirt".into());
            let surface_id = {
                let s2 = surface.clone();
                self.session_call(move |s| s.materials().resolve("material", &MaterialRef::Name(s2)))
                    .await?
            };
            let times: Vec<f64> = if a.times.is_empty() {
                (1..=6).map(|i| fx.length() * i as f64 / 7.0).collect()
            } else {
                a.times.clone()
            };
            if times.len() > 8 || times.iter().any(|t| !t.is_finite() || *t < 0.0) {
                return Err(ApiError::invalid("times", "at most 8 times, 0 or more seconds"));
            }
            let light = if a.night {
                Lighting {
                    time: Some(0.0),
                    ..Default::default()
                }
                .params()?
            } else {
                LightParams::classic()
            };
            let origin = DVec3::new(0.0, 1.0, 0.0);
            let em = Emitter {
                effect: "preview".into(),
                pos: origin,
                dir: DVec3::Y,
                surface: Some(surface.clone()),
                seed: 1,
                start: 0.0,
                pace: 1.0,
            };
            // Frame the whole effect: the box of its particles over time.
            let (mut lo, mut hi) = (origin, origin);
            for i in 0..=12 {
                let mut ps = Vec::new();
                em.particles(&fx, fx.length() * i as f64 / 12.0, &mut ps);
                for p in ps {
                    lo = lo.min(p.pos - p.size);
                    hi = hi.max(p.pos + p.size);
                }
            }
            let centre = (lo + hi) * 0.5;
            let dist = ((hi - lo).length() * 0.9).max(2.0);
            let eye = centre + DVec3::new(dist * 0.8, dist * 0.45, dist * 0.6);
            let (yaw, pitch) = look_angles(centre - eye);
            let cam = CameraPose {
                position: eye.to_array(),
                yaw_deg: yaw,
                pitch_deg: pitch,
                fov_deg: 55.0,
            };
            let mut tiles = Vec::new();
            let mut last = None;
            for t in &times {
                let mut ps = Vec::new();
                em.particles(&fx, *t, &mut ps);
                let edits = Arc::new(EditList::default());
                // A 1 m checker floor for scale.
                for i in -6..6 {
                    for k in -6..6 {
                        if (i + k) % 2 == 0 {
                            edits.push(Edit {
                                shape: Shape::Box {
                                    min: DVec3::new(i as f64, -0.0625, k as f64),
                                    max: DVec3::new(i as f64 + 1.0, 0.0, k as f64 + 1.0),
                                },
                                mode: EditMode::Paint,
                                material: voxel_core::materials::id::ASPHALT,
                            });
                        }
                    }
                }
                for p in &ps {
                    let id = if p.material == surface {
                        surface_id
                    } else {
                        *mats.get(&p.material).unwrap_or(&voxel_core::materials::id::PLACED)
                    };
                    let h = (p.size * 0.5).max(0.032);
                    edits.push(Edit {
                        shape: Shape::Box {
                            min: p.pos - DVec3::splat(h),
                            max: p.pos + DVec3::splat(h),
                        },
                        mode: EditMode::Fill,
                        material: id,
                    });
                }
                let ground = Generator::Flat(Flat {
                    height: 0.0,
                    top: voxel_core::materials::id::CONCRETE,
                    under: voxel_core::materials::id::CONCRETE,
                    top_depth: 0.25,
                });
                let world = WorldRef {
                    people: Default::default(),
                    name: format!("effect preview {t}"),
                    source: ground.source(1, edits.clone()),
                    edits,
                    palette: palette.clone(),
                    light,
                    objects: Default::default(),
                    lamps: Default::default(),
                    flares: Default::default(),
                };
                let view = ViewRequest {
                    camera: cam,
                    width: tw,
                    height: th,
                    view: Default::default(),
                    frames: None,
                };
                let (mut imgs, r, d, inf) = self.render_world_views(ct.clone(), Some(world), vec![view]).await?;
                tiles.push((imgs.remove(0), format!("{t:.2} s  {} parts", ps.len())));
                last = Some((r, d, inf));
            }
            let (root, dir, info) = last.ok_or_else(|| ApiError::invalid("times", "give at least one time"))?;
            let sheet = im::contact_sheet(&tiles, (tiles.len() as u32).min(3));
            let path = save(&dir, "effect", &sheet)?;
            let mut notes = vec![format!(
                "{} particles in all, {:.2} s long; started at [0, 1, 0] pointing up; floor squares are 1 m",
                fx.count(),
                fx.length()
            )];
            if info.software {
                notes.push("rendered on a software GPU: correct but slow".into());
            }
            Ok::<_, ApiError>((
                sheet.clone(),
                Rendered {
                    path: rel(&root, &path),
                    width: sheet.width,
                    height: sheet.height,
                    cameras: vec![cam],
                    renderer: info,
                    notes,
                },
            ))
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}
