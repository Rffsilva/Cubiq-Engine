//! Lighting and the material editor over MCP: a world's time of day,
//! sun, sky, bounce light and fog, and pictures to judge them; pictures
//! of materials (colour, shine, metal, glow, speckle) under that light.

use std::sync::Arc;

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::lighting::{LightParams, Lighting};
use voxel_api::materials::MaterialRef;
use voxel_api::render::{CameraPose, CameraSpec, ViewRequest, WorldRef, look_angles};
use voxel_gen::{Edit, EditList, EditMode, Generator, Shape, flat::Flat};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct LightingState {
    /// The saved settings (what lighting_set takes).
    pub lighting: Lighting,
    /// What they mean for the renderer: sun direction and linear colours.
    pub light: LightParams,
    /// Settings that do nothing as they are, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LookSaveArgs {
    /// The look's name (letters, digits, _ and -), such as "storybook" or
    /// "ember".
    pub name: String,
    /// The lighting settings it changes, any of lighting_set's fields
    /// except `time`; the others stay the world's own. null removes the
    /// look.
    pub look: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct LookEntry {
    pub name: String,
    /// The settings it changes.
    pub look: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Looks {
    pub looks: Vec<LookEntry>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LightingPreviewArgs {
    /// Where to look from: {position, look_at}.
    pub camera: CameraSpec,
    /// Hours to show (0-24), at most 8. Default dawn, morning, noon,
    /// dusk and night.
    #[serde(default)]
    pub times: Vec<f64>,
    /// Settings to try instead of the saved ones (not saved). Their `time`
    /// is replaced by each of `times`.
    #[serde(default)]
    pub lighting: Option<Lighting>,
    #[serde(default = "tile_w")]
    pub tile_width: u32,
    #[serde(default = "tile_h")]
    pub tile_height: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MaterialPreviewArgs {
    /// Material names or ids, at most 12. Default: the project's own
    /// materials (or a few built-ins when it has none).
    #[serde(default)]
    pub materials: Vec<MaterialRef>,
    /// Light to show them under (not saved). Default: the open world's
    /// light, or the classic afternoon light.
    #[serde(default)]
    pub lighting: Option<Lighting>,
    #[serde(default = "mat_w")]
    pub tile_width: u32,
    #[serde(default = "mat_h")]
    pub tile_height: u32,
}

fn tile_w() -> u32 {
    384
}
fn tile_h() -> u32 {
    240
}
fn mat_w() -> u32 {
    256
}
fn mat_h() -> u32 {
    192
}

fn looks(s: &voxel_api::Session) -> voxel_api::ApiResult<Looks> {
    Ok(Looks {
        looks: s.look_list()?.into_iter().map(|(name, look)| LookEntry { name, look }).collect(),
    })
}

fn hours(t: f64) -> String {
    let m = (t * 60.0).round() as i64;
    format!("{:02}:{:02}", (m / 60) % 24, m % 60)
}

#[tool_router(router = look_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The open world's light settings: time of day, sun direction and strength, sky colours, sky light, bounced light, fog, exposure, glow. Also the resulting sun direction and colours.",
        annotations(read_only_hint = true)
    )]
    async fn lighting_get(&self, ct: CancellationToken) -> Result<Json<LightingState>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            let l = s.lighting()?;
            Ok(LightingState {
                notes: l.idle(),
                light: l.params()?,
                lighting: l,
            })
        })
        .await
    }

    #[tool(
        description = "Set the open world's light. Fields left out take their defaults, so start from lighting_get. Example: {\"time\": 18.5, \"fog_m\": 900} for a hazy sunset; {\"time\": 0} for moonlit night (glowing materials stand out); {} for the classic fixed afternoon. sun_heading turns where the sun rises (degrees, 0 = +x); sun_height is the noon height; ambient = sky light (lighter shadows); bounce = light reflected off the ground under roofs and overhangs where the light cache has not looked yet (ground_colour tints it; light bounces between surfaces and from glowing materials by itself); room_light: sky light in closed rooms (default 1 = unlit rooms are dark grey; 0 = truly dark, only light from openings, lamps and glowing materials, for horror and caves). exposure brightens the picture. Stylised look (all off by default): fog_height (metres; thick low fog that thins going up, 20-80 fills valleys) with fog_base (world y of the valley floor or water), fog_sun (sun glow in haze, 0-3), bloom (glow around bright light, 0.3 subtle), saturation and contrast (1 = unchanged), warmth (-1 cool to 1 warm), vignette (0-1 darker corners). water_waves: waves on water and other liquids (default 1; 0 = calm mirror, 3 = choppy); water reflects the sky, the sun and (on higher presets) the world. wind (default 1; 0 = still, 3 = storm) and wind_heading (degrees, where it blows to) move grass blades, leaves and fur. figure_light \"toon\" draws smooth characters and the voxel world in an anime look: two flat tones, the shadow a tint (toon_shadow, default \"#d5c2d5\"), no gloss, hard-edged sunlight and a line round each figure (outline_width in pixels of a 1080-high picture, default 2.5, 0 = none; outline_colour, default a dark shade of the figure's colour); default \"real\". With toon: toon_tones (2-5 flat tones), line_swell (0-3, a line that swells in the shade), rim_colour (a thin rim round figures), ink (\"ink\": black and white with hatching in the shade, \"inverted\": white on black) and ink_keep (the one colour ink keeps). contact_shadow (0-1): a soft shadow on the ground under smooth figures' feet, default 0.75 with toon, 0 with real. Named looks to switch between: look_save. A good start: {\"fog_height\": 40, \"fog_base\": <ground y>, \"fog_sun\": 1, \"bloom\": 0.3, \"saturation\": 1.06, \"contrast\": 1.04, \"warmth\": 0.08, \"vignette\": 0.2}. Saved in the world; editors and game renders follow at once. Check with lighting_preview or render_view.",
        annotations(idempotent_hint = true)
    )]
    async fn lighting_set(&self, ct: CancellationToken, Parameters(a): Parameters<Lighting>) -> Result<Json<LightingState>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let light = s.lighting_set(&a)?;
            let notes = a.idle();
            Ok(LightingState { lighting: a, light, notes })
        })
        .await
    }

    #[tool(
        description = "Save a named look of the project (assets/looks/NAME.json): the lighting settings it changes, any of lighting_set's fields but time. Scripts switch to it in one tick with game.set_look(name, {player = p, fade = 0}), for everyone or one player, and back with game.set_look(nil). A look goes over the world's own lighting, so the last look leaves nothing behind. Examples: a soft storybook {\"figure_light\": \"toon\", \"toon_shadow\": \"#e0c8d8\", \"outline_width\": 1.5, \"warmth\": 0.2, \"bloom\": 0.3}; a burning fight look {\"figure_light\": \"toon\", \"toon_tones\": 3, \"toon_shadow\": \"#7a3040\", \"outline_width\": 3, \"line_swell\": 1.5, \"rim_colour\": \"#ffb040\", \"sky_colour\": \"#401010\", \"horizon_colour\": \"#ff6020\", \"fog_m\": 120}; black-and-white ink keeping the cat's orange {\"figure_light\": \"toon\", \"ink\": \"ink\", \"ink_keep\": \"#e08030\", \"outline_width\": 3}; \"ink\": \"inverted\" for white on black. look: null removes it. Look with play_view after a script switched it.",
        annotations(idempotent_hint = true)
    )]
    async fn look_save(&self, ct: CancellationToken, Parameters(a): Parameters<LookSaveArgs>) -> Result<Json<Looks>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.look_save(&a.name, a.look.as_ref())?;
            looks(s)
        })
        .await
    }

    #[tool(
        description = "The project's named looks (look_save) and the settings each changes. Scripts switch with game.set_look(name, {player, fade}); game.look(player) says which is on.",
        annotations(read_only_hint = true)
    )]
    async fn look_list(&self, ct: CancellationToken) -> Result<Json<Looks>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| looks(s)).await
    }

    #[tool(
        description = "One camera at several times of day in a contact sheet, without saving anything: the quickest way to choose a time and judge shadows, sky and fog. Pass lighting to try other settings.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn lighting_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<LightingPreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            let cam = a.camera.resolve("camera")?;
            let times = if a.times.is_empty() {
                vec![6.5, 10.0, 13.0, 17.5, 0.0]
            } else {
                a.times.clone()
            };
            if times.len() > 8 {
                return Err(ApiError::invalid("times", "at most 8"));
            }
            let try_light = a.lighting.clone();
            let (world, base) = self
                .session_call(move |s| {
                    let l = match try_light {
                        Some(l) => l,
                        None => s.lighting()?,
                    };
                    Ok((s.world_ref()?, l))
                })
                .await?;
            let mut tiles = Vec::new();
            let mut root = None;
            let mut dir = None;
            let mut info = None;
            for (i, t) in times.iter().enumerate() {
                let l = Lighting {
                    time: Some(*t),
                    ..base.clone()
                };
                let p = l.params().map_err(|e| e.with_field(format!("times[{i}]")))?;
                let w = WorldRef { light: p, ..world.clone() };
                let view = ViewRequest {
                    camera: cam,
                    width: tw,
                    height: th,
                    view: Default::default(),
                    frames: None,
                };
                let (mut imgs, r, d, inf) = self.render_world_views(ct.clone(), Some(w), vec![view]).await?;
                let sun = if p.sun_elevation < 0.0 {
                    "moon".to_string()
                } else {
                    format!("sun {:.0} deg", p.sun_elevation)
                };
                tiles.push((imgs.remove(0), format!("{} {sun}", hours(*t))));
                (root, dir, info) = (Some(r), Some(d), Some(inf));
            }
            let (root, dir, info) = (root.unwrap(), dir.unwrap(), info.unwrap());
            let sheet = im::contact_sheet(&tiles, if tiles.len() > 4 { 3 } else { 2 });
            let path = save(&dir, "lighting", &sheet)?;
            let mut notes = vec!["nothing was saved: pick a time and call lighting_set".to_string()];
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

    #[tool(
        description = "Pictures of materials, each as a ball and a block on a grey floor, under the world's light (or the lighting you pass): check colour, shine, metal, glow and speckle before using a material, and how it looks at night.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn material_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MaterialPreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            if a.materials.len() > 12 {
                return Err(ApiError::invalid("materials", "at most 12"));
            }
            let (wanted, try_light) = (a.materials.clone(), a.lighting.clone());
            let (mats, palette, light) = self
                .session_call(move |s| {
                    let m = s.materials();
                    let ids: Vec<(u16, String)> = if wanted.is_empty() {
                        let own: Vec<(u16, String)> = m.project().iter().take(12).map(|p| (p.id, p.name.clone())).collect();
                        if own.is_empty() {
                            ["grass", "rock", "bark", "window", "snow", "brick_red"]
                                .iter()
                                .map(|n| {
                                    m.resolve("materials", &MaterialRef::Name(n.to_string()))
                                        .map(|i| (i, n.to_string()))
                                })
                                .collect::<Result<_, _>>()?
                        } else {
                            own
                        }
                    } else {
                        wanted
                            .iter()
                            .enumerate()
                            .map(|(i, r)| {
                                let id = m.resolve(&format!("materials[{i}]"), r)?;
                                Ok((id, m.label(id)))
                            })
                            .collect::<Result<_, ApiError>>()?
                    };
                    let light = match try_light {
                        Some(l) => l.params()?,
                        None => s.lighting().and_then(|l| l.params()).unwrap_or_else(|_| LightParams::classic()),
                    };
                    Ok((ids, s.palette(), light))
                })
                .await?;
            let floor = voxel_core::materials::id::CONCRETE;
            let mut tiles = Vec::new();
            let mut last = None;
            for (id, name) in &mats {
                // A ball and a block, 1 m across, on a concrete floor at y = 0.
                let edits = Arc::new(EditList::default());
                edits.push(Edit {
                    shape: Shape::Sphere {
                        center: DVec3::new(-0.7, 0.5, 0.0),
                        radius: 0.5,
                    },
                    mode: EditMode::Fill,
                    material: *id,
                });
                edits.push(Edit {
                    shape: Shape::Box {
                        min: DVec3::new(0.2, 0.0, -0.5),
                        max: DVec3::new(1.2, 1.0, 0.5),
                    },
                    mode: EditMode::Fill,
                    material: *id,
                });
                let ground = Generator::Flat(Flat {
                    height: 0.0,
                    top: floor,
                    under: floor,
                    top_depth: 0.25,
                });
                let world = WorldRef {
                    people: Default::default(),
                    name: format!("material preview {name}"),
                    source: ground.source(1, edits.clone()),
                    edits,
                    palette: palette.clone(),
                    light,
                    objects: Default::default(),
                    lamps: Default::default(),
                    flares: Default::default(),
                };
                let target = DVec3::new(0.25, 0.45, 0.0);
                let eye = DVec3::new(1.2, 1.5, 2.6);
                let (yaw, pitch) = look_angles(target - eye);
                let cam = CameraPose {
                    position: eye.to_array(),
                    yaw_deg: yaw,
                    pitch_deg: pitch,
                    fov_deg: 55.0,
                };
                let view = ViewRequest {
                    camera: cam,
                    width: tw,
                    height: th,
                    view: Default::default(),
                    frames: None,
                };
                let (mut imgs, r, d, inf) = self.render_world_views(ct.clone(), Some(world), vec![view]).await?;
                tiles.push((imgs.remove(0), name.clone()));
                last = Some((r, d, inf, cam));
            }
            let (root, dir, info, cam) = last.ok_or_else(|| ApiError::invalid("materials", "no materials to show"))?;
            let sheet = im::contact_sheet(&tiles, (tiles.len() as f64).sqrt().ceil() as u32);
            let path = save(&dir, "materials", &sheet)?;
            let mut notes = vec![format!(
                "each tile: a 1 m ball and a 1 m block on concrete; sun {:.0}° above the horizon",
                light.sun_elevation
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
