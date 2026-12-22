//! Grain, the engine's surface texture language, over MCP: write a texture
//! as text, see it as a picture and as words, and give it to materials.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::materials::MaterialInfo;
use voxel_api::render::Image;
use voxel_api::textures::{SurfaceChange, TextureInfo};
use voxel_api::{ApiError, ApiResult};
use voxel_grain::{Recipe, Report};

use crate::render_tools::{image_result, rel, save};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Pixels along the tile that reports measure, and along the picture.
const LOOK_SIDE: u32 = 512;

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextureLanguage {
    /// The whole language (Markdown).
    pub reference: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TextureWriteArgs {
    /// Name of the texture (a-z, 0-9, '-', '_').
    pub name: String,
    /// The Grain text (see texture_language).
    pub source: String,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct TextureLookArgs {
    /// A built-in or saved texture.
    #[serde(default)]
    pub name: Option<String>,
    /// Or a Grain text, without saving it.
    #[serde(default)]
    pub source: Option<String>,
    /// Colour of the material to show it on, "#rrggbb"; left out: the
    /// texture's `base`.
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextureLooked {
    pub name: String,
    /// What it is like, in numbers and letters.
    pub report: Report,
    /// The picture (2 by 2 tiles in low sun), in the project.
    pub picture: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TextureNameArgs {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextureSource {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextureList {
    /// The project's own first, then the engine's.
    pub textures: Vec<TextureInfo>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextureDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MaterialTextureArgs {
    /// Materials to change, project or built-in; `*` at the end takes all
    /// that start so, `!` before a name leaves it out: ["demon_*",
    /// "!demon_7"].
    pub materials: Vec<String>,
    /// A texture's name (texture_list), or "none".
    #[serde(default)]
    pub texture: Option<String>,
    /// Metres one tile covers; 0 goes back to what the texture says.
    #[serde(default)]
    pub size: Option<f32>,
    /// Strength of the relief: 0 flat, 1 as written, up to 4.
    #[serde(default)]
    pub relief: Option<f32>,
    /// 0 sharp cubes (walls, furniture), 1 light flows round the shape
    /// (bodies, rocks, hills).
    #[serde(default)]
    pub round: Option<f32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MaterialsTextured {
    pub materials: Vec<MaterialInfo>,
}

/// The report and the picture; takes a moment, needs no project.
async fn look(r: std::sync::Arc<Recipe>, color: Option<String>) -> ApiResult<(Report, Image)> {
    let rgb = match &color {
        Some(c) => {
            let c = voxel_api::materials::parse_color("color", c)?;
            [16, 8, 0].map(|s| voxel_grain::linear((c >> s) as u8))
        }
        None => r.base.unwrap_or([0.3; 3]),
    };
    tokio::task::spawn_blocking(move || {
        let b = voxel_grain::bake(&r, LOOK_SIDE);
        let px = voxel_grain::picture(&b, rgb, LOOK_SIDE);
        let img = Image {
            width: LOOK_SIDE,
            height: LOOK_SIDE,
            rgba: px.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        };
        (voxel_grain::report(&r, &b), img)
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))
}

impl VoxelServer {
    async fn texture_answer(
        &self,
        name: String,
        r: std::sync::Arc<Recipe>,
        color: Option<String>,
        next: String,
    ) -> ApiResult<(TextureLooked, Image)> {
        let (report, img) = look(r, color).await?;
        let (kept, label) = (img.clone(), format!("texture-{name}"));
        let picture = self
            .session_call(move |s| {
                let p = save(&s.output_dir("renders")?, &label, &kept)?;
                Ok(rel(&s.project_root()?, &p))
            })
            .await?;
        Ok((
            TextureLooked {
                name,
                report,
                picture,
                next,
            },
            img,
        ))
    }
}

#[tool_router(router = texture_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The reference of Grain, the engine's language for surface textures: how to write brick, bark, hide, cloth, cracked mud or anything else as a few lines of text, with relief that catches the light, or to use a picture file. Read it before texture_write. texture_source of a built-in texture is a good example to start from.",
        annotations(read_only_hint = true)
    )]
    async fn texture_language(&self) -> Result<Json<TextureLanguage>, ToolError> {
        Ok(Json(TextureLanguage {
            reference: voxel_grain::LANGUAGE.into(),
        }))
    }

    #[tool(
        description = "Make a surface texture from a Grain text (see texture_language). Saves it as assets/textures/<name>.grain and answers with a picture and a report in words: relief, feature size, contrast, what to fix. Then give it to materials with material_texture; materials that already use the name change at once. A mistake in the text comes back with its line and saves nothing. Example: {\"name\": \"old_brick\", \"source\": \"texture old_brick\\nsize 1.92\\nbase #9a4a36\\nbricks cell=0.24x0.08 gap=0.011 height=0.008 low=#a89a8a vary=0.28\\nnoise cell=0.05 octaves=5 height=0.0035 low=0.78 high=1.2\"}.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<TextureLooked>()
    )]
    async fn texture_write(&self, Parameters(a): Parameters<TextureWriteArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let name = a.name.clone();
            let r = self.session_call(move |s| s.texture_write(&a.name, &a.source, a.overwrite)).await?;
            let next = format!(
                "give it to materials: material_texture {{\"materials\": [\"rock\"], \"texture\": \"{name}\"}}, then look with render_view"
            );
            self.texture_answer(name, r, None, next).await
        };
        let (data, img) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "See a texture as a picture and as words without changing anything: a built-in or saved one by name, or a Grain text as source to try it before saving. `color` shows it on a material's colour. Example: {\"name\": \"bark\", \"color\": \"#6b4a2f\"}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<TextureLooked>()
    )]
    async fn texture_look(&self, Parameters(a): Parameters<TextureLookArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (name, source) = (a.name.clone(), a.source);
            let r = self
                .session_call(move |s| match (source, name) {
                    (Some(t), _) => Ok(std::sync::Arc::new(s.texture_read(&t)?)),
                    (None, Some(n)) => {
                        let t = s.texture_source(&n)?;
                        Ok(std::sync::Arc::new(s.texture_read(&t)?))
                    }
                    _ => Err(ApiError::invalid("name", "give the name of a texture, or a Grain text as source")),
                })
                .await?;
            let name = a.name.unwrap_or_else(|| r.name.clone());
            self.texture_answer(name, r, a.color, String::new()).await
        };
        let (data, img) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Every surface texture materials can use: the project's own and the engine's (turf, rock, bark, brick, planks, skin, leather, fur, scales, cloth, worn_metal and more), with what each shows, its tile size in metres and which materials use it.",
        annotations(read_only_hint = true)
    )]
    async fn texture_list(&self, ct: CancellationToken) -> Result<Json<TextureList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(TextureList {
                textures: s.texture_list(),
            })
        })
        .await
    }

    #[tool(
        description = "The Grain text of a saved or built-in texture, to learn from it or to change it: edit the text and save it with texture_write (a built-in one under a new name).",
        annotations(read_only_hint = true)
    )]
    async fn texture_source(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<TextureNameArgs>,
    ) -> Result<Json<TextureSource>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(TextureSource {
                source: s.texture_source(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Delete one of the project's textures. Refused while a material uses it; give that material another texture first with material_texture.",
        annotations(destructive_hint = true)
    )]
    async fn texture_delete(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<TextureNameArgs>,
    ) -> Result<Json<TextureDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.texture_delete(&a.name)?;
            Ok(TextureDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Give materials a surface texture and choose how light falls on them, for the project's own and the built-in materials. Only the fields given change. `round` 1 lets light follow the shape instead of each cube (bodies, rocks, hills), 0 keeps cubes sharp (walls, furniture). Every voxel of the material changes at once, in the world and on models. Examples: {\"materials\": [\"demon_*\"], \"texture\": \"leather\", \"round\": 1}, {\"materials\": [\"stone\"], \"texture\": \"stone_blocks\", \"size\": 2}, {\"materials\": [\"grass\"], \"texture\": \"none\"}.",
        annotations(idempotent_hint = true)
    )]
    async fn material_texture(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<MaterialTextureArgs>,
    ) -> Result<Json<MaterialsTextured>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let change = SurfaceChange {
                texture: a.texture,
                size: a.size,
                relief: a.relief,
                round: a.round,
            };
            Ok(MaterialsTextured {
                materials: s.material_texture(&a.materials, &change)?,
            })
        })
        .await
    }
}
