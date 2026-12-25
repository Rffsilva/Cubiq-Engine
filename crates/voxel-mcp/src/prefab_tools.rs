//! Prefabs over MCP: copy, import, list, inspect, delete and preview.
//! Placing one is the `stamp` op of the `edit` tool.

use std::sync::Arc;

use glam::{DVec3, IVec3};
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::prefabs::{ImportReport, PrefabInfo, ShapePart};
use voxel_api::render::{CameraPose, DebugView, ViewRequest, WorldRef, look_angles};
use voxel_api::{ApiError, limits::VOXEL};
use voxel_gen::{Edit, EditList, EditMode, Generator, Placement, Shape, flat::Flat};

use crate::image as im;
use crate::render_tools::{Rendered, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FromRegionArgs {
    /// Prefab name (a-z, 0-9, '-', '_').
    pub name: String,
    /// Corners of the box to copy, metres (edits included).
    pub min: [f64; 3],
    pub max: [f64; 3],
    #[serde(default)]
    pub description: String,
    /// Shrink to the solid voxels (default true), so the prefab's bottom
    /// centre is the bottom centre of what you built.
    #[serde(default = "yes")]
    pub trim: bool,
    /// Replace an existing prefab of that name.
    #[serde(default)]
    pub overwrite: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FromShapesArgs {
    /// Prefab name (a-z, 0-9, '-', '_').
    pub name: String,
    /// The shapes, in order: later ones win where they overlap, and a
    /// shape with `carve: true` cuts out of the ones before it. Metres;
    /// only their positions relative to each other matter.
    pub parts: Vec<ShapePart>,
    #[serde(default)]
    pub description: String,
    /// Replace an existing prefab of that name.
    #[serde(default)]
    pub overwrite: bool,
    /// Voxels per 6.25 cm world voxel edge: 1 (default, 6.25 cm), 2
    /// (3.1 cm, up to 4 m a side), 4 (1.6 cm, up to 2 m), 8 (8 mm, up to
    /// 1 m) or 16 (4 mm, up to 0.5 m). Finer
    /// prefabs keep their fine voxels for rig parts, held things and
    /// moving objects; stamping into the world uses 6.25 cm.
    #[serde(default = "one")]
    pub detail: u8,
}

fn one() -> u8 {
    1
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportArgs {
    pub name: String,
    /// Path of the .vox file: relative to the project (for example
    /// "assets/import/tree.vox") or absolute inside the projects folder.
    pub path: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub overwrite: bool,
    /// true (default): every colour becomes an exact project material.
    /// false: colours snap to the nearest built-in material.
    #[serde(default = "yes")]
    pub exact_colours: bool,
    /// One prefab per object of the MagicaVoxel scene instead of one for
    /// the whole scene.
    #[serde(default)]
    pub separate: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PrefabNameArgs {
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PreviewArgs {
    pub name: String,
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
    /// With zoom: the place to look at, metres from its bottom centre
    /// [x, y, z]. Left out: its middle.
    #[serde(default)]
    pub look_at: Option<[f64; 3]>,
}

/// Where a close-up looks, in world metres, and how much closer it is.
pub(crate) type Close = (Option<DVec3>, f64);

pub(crate) fn zoom(z: Option<f64>) -> Result<f64, ApiError> {
    match z {
        None => Ok(1.0),
        Some(z) if (1.0..=32.0).contains(&z) => Ok(z),
        Some(_) => Err(ApiError::invalid("zoom", "1 (all of it) to 32")),
    }
}

fn tile_w() -> u32 {
    384
}
fn tile_h() -> u32 {
    288
}

#[derive(Serialize, JsonSchema)]
pub struct PrefabList {
    pub prefabs: Vec<PrefabInfo>,
}

#[derive(Serialize, JsonSchema)]
pub struct Deleted {
    pub deleted: String,
    pub note: String,
}

#[tool_router(router = prefab_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Save the voxels in a box of the open world as a prefab: build something once (a house, a tree, a lamp post), then place copies with the edit tool's stamp op. Copies keep their materials. Max 64 m per side. Build it away from the level (x = 100), save it, then carve it away. Example: {\"name\": \"lamp\", \"min\": [99, 0, 99], \"max\": [101, 4, 101]}."
    )]
    async fn prefab_from_region(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<FromRegionArgs>,
    ) -> Result<Json<PrefabInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| {
            s.prefab_from_region(&a.name, a.min, a.max, &a.description, a.trim, a.overwrite, c)
        })
        .await
    }

    #[tool(
        description = "Build a small prefab (a coin, a heart, a crate, a lamp, a tree) from shapes in one call, without building it in a world first. Each part is a shape (\"kind\": box with min/max, sphere with center/radius, cylinder with base/height/radius, capsule with a/b/radius; metres) with a material, or `carve: true` to cut a hole. Later parts win; the result is trimmed to its solid voxels, so its bottom centre is where a stamp puts it. Up to 64 parts, 16 m a side; voxels are 6.25 cm, or finer with detail 2 (3.1 cm, 4 m a side), 4 (1.6 cm, 2 m), 8 (8 mm, 1 m) or 16 (4 mm, 0.5 m), for rig parts and held things. Example, a yellow coin: {\"name\": \"coin\", \"parts\": [{\"shape\": {\"kind\": \"cylinder\", \"base\": [0, 0, 0], \"height\": 0.125, \"radius\": 0.3}, \"material\": \"placed\"}]}. Look at it with prefab_preview, place it with the edit tool's stamp op or as an entity's model."
    )]
    async fn prefab_from_shapes(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<FromShapesArgs>,
    ) -> Result<Json<PrefabInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| {
            s.prefab_from_shapes_detail(&a.name, &a.description, &a.parts, a.detail, a.overwrite, c)
        })
        .await
    }

    #[tool(
        description = "Import a MagicaVoxel .vox file as a prefab: the whole visible scene as laid out in MagicaVoxel (moved and turned objects, groups; hidden objects and layers left out), or with separate: true one prefab per object (named <name>_<object name>, listed in `more`). z-up becomes y-up; one .vox voxel becomes one 6.25 cm engine voxel. Files without a palette use MagicaVoxel's default palette. By default each colour becomes an exact project material (named after the prefab, reused when the colour already exists), keeping MagicaVoxel's metal, glass and glow settings; with exact_colours=false colours snap to the nearest built-in material. The result lists the mapping. For a whole downloaded pack use pack_import."
    )]
    async fn prefab_import_vox(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<ImportArgs>,
    ) -> Result<Json<ImportReport>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.prefab_import_vox_with(&a.name, &a.path, &a.description, a.overwrite, a.exact_colours, a.separate)
        })
        .await
    }

    #[tool(
        description = "The project's prefabs with sizes (voxels and metres) and materials.",
        annotations(read_only_hint = true)
    )]
    async fn prefab_list(&self, ct: CancellationToken) -> Result<Json<PrefabList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(PrefabList { prefabs: s.prefab_list()? }))
            .await
    }

    #[tool(
        description = "One prefab's size, materials, origin and content hash.",
        annotations(read_only_hint = true)
    )]
    async fn prefab_info(&self, ct: CancellationToken, Parameters(a): Parameters<PrefabNameArgs>) -> Result<Json<PrefabInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.prefab_info(&a.name)).await
    }

    #[tool(
        description = "Delete a prefab's name. Copies already placed in worlds stay exactly as they are (their voxels are kept by content hash).",
        annotations(destructive_hint = true)
    )]
    async fn prefab_delete(&self, ct: CancellationToken, Parameters(a): Parameters<PrefabNameArgs>) -> Result<Json<Deleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.prefab_delete(&a.name)?;
            Ok(Deleted {
                deleted: a.name,
                note: "placed copies are unchanged".into(),
            })
        })
        .await
    }

    #[tool(
        description = "Look at a prefab from four sides on a plain ground, without placing it in any world, in its finest voxels. `zoom` and `look_at` show one bit of it large. Use after importing or copying to check it before stamping copies.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<Rendered>()
    )]
    async fn prefab_preview(&self, ct: CancellationToken, Parameters(a): Parameters<PreviewArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (tw, th) = (size("tile_width", a.tile_width)?, size("tile_height", a.tile_height)?);
            let name = a.name.clone();
            let zoom = zoom(a.zoom)?;
            let ((_, model, cell), palette) = self.session_call(move |s| Ok((s.prefab_object(&name)?, s.palette()))).await?;
            let ext = model.size().as_dvec3() * cell;
            let mut note = format!(
                "{} is {:.2} x {:.2} x {:.2} m; shown with its bottom centre at the origin on grass",
                a.name, ext.x, ext.y, ext.z
            );
            let larger = VOXEL / cell;
            if larger > 1.0 {
                note += &format!(
                    ", drawn {larger:.0}x life size so that its {:.1} mm voxels show, as they do on an entity or in a rig; stamped into the world it has the world's voxels",
                    cell * 1000.0
                );
            }
            let close = (a.look_at.map(|p| DVec3::from_array(p) * larger), zoom);
            self.model_sheet(
                ct,
                model,
                palette,
                &format!("prefab-{}", a.name),
                a.view,
                (tw, th),
                Some(close),
                vec![note],
            )
            .await
        };
        let (img, data) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}

impl VoxelServer {
    /// A model from four sides on a grass plane (bottom centre at the
    /// origin, one model voxel drawn as one world voxel), as a contact
    /// sheet saved under the project's renders.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn model_sheet(
        &self,
        ct: CancellationToken,
        model: Arc<voxel_gen::VoxelModel>,
        palette: Arc<voxel_core::materials::Palette>,
        label: &str,
        view: DebugView,
        (tw, th): (u32, u32),
        close: Option<Close>,
        mut notes: Vec<String>,
    ) -> Result<(voxel_api::render::Image, Rendered), ApiError> {
        let sz = model.size();
        // Bottom centre at the origin, on a grass plane at y = 0.
        let at = Placement {
            origin: IVec3::new(-sz.x / 2, 0, -sz.z / 2),
            turns: 0,
            mirror: false,
        };
        let edits = Arc::new(EditList::default());
        edits.push(Edit {
            shape: Shape::Model { model: model.clone(), at },
            mode: EditMode::Stamp { carve_air: false },
            material: 0,
        });
        let ground = Generator::Flat(Flat {
            height: 0.0,
            top: voxel_core::materials::id::GRASS,
            under: voxel_core::materials::id::DIRT,
            top_depth: 0.25,
        });
        let world = WorldRef {
            people: Default::default(),
            name: format!("preview {label}"),
            source: ground.source(1, edits.clone()),
            edits,
            palette,
            light: voxel_api::lighting::LightParams::classic(),
            objects: Default::default(),
            lamps: Default::default(),
            flares: Default::default(),
        };
        let ext = sz.as_dvec3() * VOXEL;
        let (look, zoom) = close.unwrap_or((None, 1.0));
        let centre = look.unwrap_or(DVec3::new(0.0, ext.y * 0.5, 0.0));
        let dist = (ext.length() * 1.1).max(1.5) / zoom;
        let mut eyes = Vec::new();
        for (i, l) in ["FROM +X", "FROM +Z", "FROM -X", "FROM -Z"].iter().enumerate() {
            let ang = i as f64 * std::f64::consts::FRAC_PI_2 + 0.35;
            eyes.push((centre + DVec3::new(ang.cos() * dist, dist * 0.45, ang.sin() * dist), l.to_string()));
        }
        let views: Vec<ViewRequest> = eyes
            .iter()
            .map(|(p, _)| {
                let (yaw, pitch) = look_angles(centre - *p);
                ViewRequest {
                    camera: CameraPose {
                        position: p.to_array(),
                        yaw_deg: yaw,
                        pitch_deg: pitch,
                        fov_deg: 60.0,
                    },
                    width: tw,
                    height: th,
                    view,
                    frames: None,
                }
            })
            .collect();
        let cams: Vec<CameraPose> = views.iter().map(|v| v.camera).collect();
        let (imgs, root, dir, info) = self.render_world_views(ct, Some(world), views).await?;
        let tiles: Vec<(voxel_api::render::Image, String)> = imgs.into_iter().zip(eyes.into_iter().map(|e| e.1)).collect();
        let sheet = im::contact_sheet(&tiles, 2);
        let path = save(&dir, label, &sheet)?;
        if info.software {
            notes.push("rendered on a software GPU: correct but slow".into());
        }
        Ok((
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
    }
}
