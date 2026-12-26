//! Clay, the engine's 3D model language, over MCP: write models as text,
//! look at any model as a picture and as words, and learn from existing
//! models and from pictures.
//!
//! - `model_language`: the whole language, its styles and ready-made pieces.
//! - `model_write`: build a text, save it as a prefab and rig, and say
//!   what came out.
//! - `model_look`: the picture and the report of a model, a text or a
//!   model file.
//! - `model_source`: the text of a saved model.
//! - `model_match`: write an existing model file in Clay.
//! - `model_typical`: what real things of a kind measure.
//! - `model_picture`: what a picture shows: colours, outline, drawing.
//! - `model_compare`: how like a model file or a picture a model is.
//! - `model_export`: a GLB file for other programs.

use std::path::PathBuf;

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::Image;
use voxel_api::session::clay::{self, ClaySaved};
use voxel_api::{ApiError, ApiResult, ErrorCode};
use voxel_clay::draw::{Picture, View, draw};
use voxel_clay::picture::{self, Seen};
use voxel_clay::report::report;
use voxel_clay::{Fine, Mesh, Style, compare, glb, matcher, original, typical};

use crate::render_tools::{image_result, rel, save};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

fn yes() -> bool {
    true
}

fn shades() -> u32 {
    32
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ModelLanguageArgs {
    /// Get the text of a whole example instead: demon (also
    /// demon_real, demon_low, demon_bible, demon_toon, demon_stone and
    /// demon_block: the same idea in six styles), dragon, elephant, girl,
    /// man, cherry, samurai, temple, tractor, ranger, wasp, wizard, basket,
    /// helicopter, nightstand, pickup_truck, poppy or robot_soldier; or
    /// person: every word a real human body can be described with; animal:
    /// the kinds of real animals; real: 2,100 real things to start from, or
    /// "real old wooden chair": the ones that fit those words best.
    #[serde(default)]
    pub example: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookArgs {
    /// voxels, blocky, lifelike, smooth_characters or smooth. Leave out to only look.
    #[serde(default)]
    pub look: Option<clay::Look>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelLanguage {
    /// The whole language (Markdown): shapes, parts, colours, styles, kit;
    /// or the example asked for.
    pub reference: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelWriteArgs {
    /// Name of the model, its prefab and its rig (a-z, 0-9, '-', '_').
    pub name: String,
    /// The Clay text (see model_language). Example: "model cup\nstyle toy\nlathe 0.03,0 0.04,0.1 color=#c03028".
    pub source: String,
    /// Voxels: 1 (6.25 cm), 2 (3.1 cm), 4 (1.6 cm), 8 (8 mm) or 16 (4 mm).
    /// Left out: 8 for a rig up to 4 m tall (coarser for giants), 4 for
    /// anything without joints. They show on entities, props and rigs.
    #[serde(default)]
    pub detail: Option<u8>,
    /// Voxels of the rig's heads and hands and what sits on them, the same
    /// numbers. Left out: twice as fine as the rest (4 mm on a person), or
    /// `detail` when you give that.
    #[serde(default)]
    pub close_detail: Option<u8>,
    /// Make a rig when the model has joints (default true).
    #[serde(default = "yes")]
    pub rig: bool,
    /// At most about this many materials for its colours (1 to 128, default 32).
    #[serde(default = "shades")]
    pub colours: u32,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelWritten {
    /// What came out, in words: verdict, what is wrong and where, counts,
    /// size, colours, letter pictures.
    pub report: String,
    /// Nothing that was asked for with `meant` is missing.
    pub counts_right: bool,
    pub saved: ClaySaved,
    /// The picture, for a person.
    pub picture: String,
    pub next: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ModelLookArgs {
    /// A saved Clay model.
    #[serde(default)]
    pub name: Option<String>,
    /// Or a Clay text, built without saving it.
    #[serde(default)]
    pub source: Option<String>,
    /// Or a model file in the project (.glb, .gltf, .obj), to study it.
    #[serde(default)]
    pub file: Option<String>,
    /// See it in another style (Clay models only): "toon", "stone"...
    #[serde(default)]
    pub style: Option<String>,
    /// Look closely at one part and all on it: "head", "hand_r".
    #[serde(default)]
    pub part: Option<String>,
    /// Sides to see, degrees: 0 front, 90 its right side, 180 back. Up to
    /// 6; default 30, 0, 90, 200.
    #[serde(default)]
    pub yaw: Vec<f32>,
    /// Degrees above; default 12.
    #[serde(default)]
    pub pitch: Option<f32>,
    /// Show the finest detail too: pores, veins, horn rings, scratches of
    /// the surfaces skin, leather, horn, hair and worn. Takes up to half a
    /// minute; for the last looks at a realistic model. Clay models only.
    #[serde(default)]
    pub fine: bool,
    /// List every part with its place, size, share and colour (default true).
    #[serde(default = "yes")]
    pub parts: bool,
    /// Draw it with letters too (default true).
    #[serde(default = "yes")]
    pub letters: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelLooked {
    pub report: String,
    pub picture: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelNameArgs {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelSource {
    pub name: String,
    pub source: String,
    /// True when `source` is only the beginning (copies of detailed models
    /// are long); the whole is in `file`.
    pub cut_short: bool,
    pub file: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelMatchArgs {
    /// The model file in the project: .glb, .gltf or .obj.
    pub file: String,
    /// Save the copy as this model (text, prefab, rig). Left out: only
    /// measure it.
    #[serde(default)]
    pub save_as: Option<String>,
    /// Height of the copy in metres; left out: as in the file.
    #[serde(default)]
    pub height: Option<f32>,
    /// At most this many exact faces (default 6000).
    #[serde(default)]
    pub faces: Option<usize>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Measured {
    pub name: String,
    /// 0 to 100.
    pub score: f32,
    pub measured: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelMatched {
    /// 0 to 100: all twelve measures; form alone; colour alone.
    pub score: f32,
    pub form: f32,
    pub colour: f32,
    pub measures: Vec<Measured>,
    /// Pieces of the original, and how many became plain shapes (the rest
    /// are exact faces, `skin`).
    pub pieces: usize,
    pub plain_shapes: usize,
    /// Share of the surface made of plain shapes, 0 to 1.
    pub plain_share: f32,
    pub text_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<ClaySaved>,
    /// Ours left, the original right.
    pub picture: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelTypicalArgs {
    /// A kind of thing: "chair", "sports car", "lighthouse". Leave out for
    /// the list of kinds.
    #[serde(default)]
    pub what: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelTypical {
    /// What real ones measure, or the list of kinds.
    pub text: String,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelPictureArgs {
    /// A picture in the project: .png, .jpg or .webp.
    pub file: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PictureRead {
    /// Colours ready to paste, how it is drawn, settings, outline.
    pub reading: String,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelCompareArgs {
    /// A saved Clay model.
    #[serde(default)]
    pub name: Option<String>,
    /// Or a Clay text.
    #[serde(default)]
    pub source: Option<String>,
    /// What it should look like, in the project: a model (.glb .gltf .obj)
    /// or a picture (.png .jpg .webp).
    pub file: String,
    /// For a picture: the side it shows, degrees (0 front, 90 right side);
    /// left out: found by itself.
    #[serde(default)]
    pub yaw: Option<f32>,
    #[serde(default)]
    pub pitch: Option<f32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelCompared {
    /// 0 to 100.
    pub score: f32,
    /// What is off, and by how much.
    pub text: String,
    /// Ours left, the original right.
    pub picture: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelExportArgs {
    /// A saved Clay model.
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelExported {
    /// The GLB, relative to the project.
    pub file: String,
    pub bytes: usize,
    pub parts: usize,
    pub faces: usize,
}

fn image(p: Picture) -> Image {
    Image {
        width: p.width as u32,
        height: p.height as u32,
        rgba: p.rgb.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
    }
}

/// Work that takes seconds and needs no project.
async fn away<R: Send + 'static>(f: impl FnOnce() -> ApiResult<R> + Send + 'static) -> ApiResult<R> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
}

fn is_model(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["glb", "gltf", "obj"].contains(&e.to_ascii_lowercase().as_str()))
}

fn original_of(p: &std::path::Path) -> ApiResult<original::Original> {
    original::load(p).map_err(|e| ApiError::invalid("file", e))
}

fn picture_of(p: &std::path::Path) -> ApiResult<Seen> {
    let b = std::fs::read(p).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()).with_field("file"))?;
    Seen::read(&b).map_err(|e| ApiError::invalid("file", e))
}

/// A box around one part and everything on it.
fn close(mesh: &Mesh, names: &[(String, String, Option<usize>)], part: &str) -> ApiResult<(glam::Vec3, glam::Vec3)> {
    let mut on = vec![false; names.len()];
    for i in 0..names.len() {
        on[i] = names[i].0 == part || names[i].1 == part || names[i].2.is_some_and(|p| on[p]);
    }
    let faces = mesh
        .faces
        .iter()
        .zip(&mesh.part)
        .filter(|(_, p)| on.get(**p as usize) == Some(&true));
    let (lo, hi) = faces.flat_map(|(f, _)| f).fold((glam::Vec3::MAX, glam::Vec3::MIN), |(a, b), i| {
        let p = mesh.at[*i as usize];
        (a.min(p), b.max(p))
    });
    if lo.x > hi.x {
        let have: Vec<&str> = names.iter().map(|n| n.0.as_str()).take(80).collect();
        return Err(
            ApiError::invalid("part", format!("there is nothing to see called '{part}'")).with_hint(format!("parts: {}", have.join(" ")))
        );
    }
    Ok((lo, hi))
}

fn sides(mesh: &Mesh, style: &Style, yaws: &[f32], pitch: f32, frame: Option<(glam::Vec3, glam::Vec3)>) -> Picture {
    let v = View {
        width: 460,
        height: 460,
        pitch,
        frame,
        ..View::default()
    };
    let columns = if yaws.len() > 4 { 3 } else { yaws.len().clamp(1, 2) };
    let mut out = Picture::new(460 * columns, 460 * yaws.len().div_ceil(columns), [255; 3]);
    for (i, y) in yaws.iter().enumerate() {
        out.put(&draw(mesh, &View { yaw: *y, ..v }, style), i % columns * 460, i / columns * 460);
    }
    out
}

fn beside(a: &Mesh, sa: &Style, b: &Mesh, frame: (glam::Vec3, glam::Vec3)) -> Picture {
    let mut out = Picture::new(920, 920, [255; 3]);
    for (row, yaw) in [30.0, 200.0].into_iter().enumerate() {
        let v = View {
            width: 460,
            height: 460,
            yaw,
            frame: Some(frame),
            ..View::default()
        };
        out.put(&draw(a, &v, sa), 0, row * 460);
        out.put(&draw(b, &v, &Style::default()), 460, row * 460);
    }
    out
}

fn measures(l: &compare::Likeness) -> Vec<Measured> {
    l.measures
        .iter()
        .map(|m| Measured {
            name: m.name.to_string(),
            score: m.score,
            measured: m.measured.clone(),
        })
        .collect()
}

impl VoxelServer {
    /// Saves a picture under the project's renders; its path in the project.
    async fn keep_picture(&self, label: String, img: &Image) -> ApiResult<String> {
        let img = img.clone();
        self.session_call(move |s| {
            let p = save(&s.output_dir("renders")?, &label, &img)?;
            Ok(rel(&s.project_root()?, &p))
        })
        .await
    }

    async fn clay_file(&self, file: &str) -> ApiResult<PathBuf> {
        let f = file.to_string();
        self.session_call(move |s| s.import_path(&f).map_err(|e| e.with_field("file")))
            .await
    }

    async fn clay_text(&self, name: Option<String>, source: Option<String>) -> ApiResult<String> {
        match (source, name) {
            (Some(s), _) => Ok(s),
            (None, Some(n)) => self.session_call(move |s| s.clay_source(&n)).await,
            _ => Err(ApiError::invalid("name", "give the name of a Clay model, or a Clay text as source")),
        }
    }
}

#[tool_router(router = clay_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The reference of Clay, the engine's 3D model language: how to write any 3D model as text (named parts with joints, built from balls, boxes, tubes, turned outlines, plates and hulls that blend, cut and paint each other), 20 art styles (painted, lowpoly, toon, anime, chibi, stone, ink...), ready-made bodies, wings, horns, weapons, trees, and how to go from words or a picture to a model. Read it before model_write; {\"example\": \"demon\"} gives a whole model's text to learn from (demon, and the same demon redesigned as demon_real, demon_low, demon_bible, demon_toon, demon_stone, demon_block; dragon, elephant, girl, man (a sculpted face with hair), ranger (a real person, smooth, in clothes that bend), cherry (a tree in flower), samurai, temple, tractor, wasp, wizard, and six finished smooth things: pickup_truck, helicopter, nightstand, basket, poppy, robot_soldier); {\"example\": \"person\"} lists every word for a real human body, {\"example\": \"animal\"} the kinds, poses and proportions of real animals, {\"example\": \"real\"} 2,100 real things to start from (furniture, tools, weapons, vehicles, statues...), {\"example\": \"real old wooden chair\"} those that fit some words best.",
        annotations(read_only_hint = true)
    )]
    async fn model_language(&self, Parameters(a): Parameters<ModelLanguageArgs>) -> Result<Json<ModelLanguage>, ToolError> {
        let reference = match &a.example {
            Some(n) if n == "person" => voxel_clay::person_words(),
            Some(n) if n == "animal" => voxel_clay::animal_words(),
            Some(n) if n == "real" => voxel_clay::real_words(None),
            Some(n) if n.starts_with("real ") => voxel_clay::real_words(n.strip_prefix("real ")),
            None => voxel_clay::language(),
            Some(n) => voxel_clay::EXAMPLES
                .iter()
                .find(|e| e.0 == n)
                .map(|e| e.1.to_string())
                .ok_or_else(|| {
                    let have: Vec<&str> = voxel_clay::EXAMPLES.iter().map(|e| e.0).collect();
                    ToolError(
                        ApiError::invalid("example", format!("there is no example '{n}'"))
                            .with_hint(format!("examples: {}", have.join(", "))),
                    )
                })?,
        };
        Ok(Json(ModelLanguage { reference }))
    }

    #[tool(
        description = "Make a 3D model from a Clay text (see model_language): a character, creature, prop, building, vehicle, anything, in any of 20 art styles. A line `person woman athletic age=30 height=1.68` starts from a real human body with a face and hands, and lines `skin #c99474`, `hair ponytail #5a2f1a`, `wear top #35503a neck=high` dress it; a line `animal tiger height=0.95 pose=walk` starts from a real animal's body with its coat (about 40 kinds; proportions by numbers); a line `real sofa_02 height=0.8` puts in a real thing; it is shown in voxels, unless a line `output smooth` (or the game's look, see project_look) makes it one smooth skin that bends at its joints (assets/clay/<name>.glb). Saves the text (assets/clay/<name>.clay), a prefab with its own materials, and a rig when it has joints. Answers with a picture from four sides and a report in words: whether the counts asked for with `meant wing=6 arm=3` are right, parts that float, hide, clash or are too thin, sizes, proportions, colours, letter pictures. Fix what it names and write again. A mistake in the text comes back with its line and saves nothing. Example: {\"name\": \"demon\", \"source\": \"model demon\\nstyle painted\\nmeant wing=6 arm=3\\nbody human height=2.3 muscle=1\\npart arm3 on chest at=-0.06,chest_up*0.6,shoulder*0.7 is=human_arm size=body_unit thick=arm_thick\\npart wing on chest at=chest_back,chest_up*0.7,0.09 pair copies=3 step=0,-0.16,0 spin=0,34,0 is=wing_bat\"}.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<ModelWritten>()
    )]
    async fn model_write(&self, Parameters(a): Parameters<ModelWriteArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (n, over) = (a.name.clone(), a.overwrite);
            let look = self
                .session_call(move |s| {
                    s.clay_check(&n, over)?;
                    Ok(s.project_info()?.look)
                })
                .await?;
            let (built, img) = away(move || {
                let b = clay::build(
                    &a.source,
                    clay::Fineness {
                        detail: a.detail,
                        close: a.close_detail,
                        look,
                    },
                    a.rig,
                )?;
                let img = image(sides(&b.mesh, &b.model.style, &[30.0, 0.0, 90.0, 200.0], 12.0, None));
                Ok((b, img))
            })
            .await?;
            let (text, right) = (built.report.text(false, true), built.report.wrong() == 0);
            let name = a.name.clone();
            let saved = self
                .session_call(move |s| s.clay_save(&name, &built, a.colours, a.overwrite))
                .await?;
            let picture = self.keep_picture(format!("clay-{}", a.name), &img).await?;
            let next = match &saved.rig {
                Some(_) => format!(
                    "stamp it with edit (prefab '{0}'), or give an entity the rig '{0}' and move it with clips; look closer with model_look {{\"name\": \"{0}\", \"part\": \"head\"}}",
                    a.name
                ),
                None => format!(
                    "stamp it with edit (prefab '{0}'); look closer with model_look {{\"name\": \"{0}\"}}",
                    a.name
                ),
            };
            Ok((
                img,
                ModelWritten {
                    report: text,
                    counts_right: right,
                    saved,
                    picture,
                    next,
                },
            ))
        };
        let (img, data): (Image, ModelWritten) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "The game's look: whether its models are shown in voxels or smooth. `voxels` (the usual): everything in voxels, characters too, every `person` drawn in plain boxes (simple face, flat colours, clean clothes that armour fits over). `blocky`: the same, said outright; `lifelike`: the same, with every `person` a real body cut into small cubes. `smooth_characters`: people and creatures (a `person`, or joints and a `head`) as smooth skins that bend, things in voxels. `smooth`: things too. The world itself is always voxels. A line `output voxels blocky`, `output voxels lifelike`, `output voxels` or `output smooth` in a model's text goes before the look. Without `look` it says what the game has and which models are shown how; with it, it changes the look and shows the saved models that way, for up to about a minute: when `left` names some, call it again. Example: {\"look\": \"smooth_characters\"}.",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn project_look(&self, Parameters(a): Parameters<LookArgs>) -> Result<Json<clay::Looks>, ToolError> {
        let go = async {
            let mut out = self.session_call(move |s| s.project_look(a.look)).await?;
            if a.look.is_none() {
                return Ok(out);
            }
            let start = std::time::Instant::now();
            let mut notes = Vec::new();
            for n in std::mem::take(&mut out.left) {
                if start.elapsed().as_secs() > 50 {
                    break;
                }
                let (name, look) = (n.clone(), out.look);
                let (text, rig) = self
                    .session_call(move |s| Ok((s.clay_source(&name)?, s.rig_get(&name).is_ok())))
                    .await?;
                let fine = clay::Fineness {
                    look,
                    ..Default::default()
                };
                let b = away(move || clay::build(&text, fine, rig)).await?;
                if let Some(e) = &b.why {
                    notes.push(format!("{n} stays in voxels: {e}"));
                    continue;
                }
                notes.extend(self.session_call(move |s| s.clay_reshow(&n, &b)).await?);
            }
            out = self.session_call(|s| s.project_look(None)).await?;
            out.notes.extend(notes);
            Ok(out)
        };
        go.await.map(Json).map_err(ToolError)
    }

    #[tool(
        description = "See a 3D model as a picture and in words, without saving anything: a saved Clay model (name), a Clay text (source), or a model file in the project (file: .glb, .gltf, .obj) to learn how it is built. The report gives a verdict, problems with fixes, how many there are of each part, size, colours with their share, every part with its place, size and colour, and the model drawn in letters from the front and side. `part` looks closely at one part, `fine: true` shows pores, veins and scratches (up to 3 sides, slower), `style` shows it in another art style. A person that the game draws in plain boxes is shown so. Example: {\"name\": \"demon\", \"part\": \"head\", \"yaw\": [0, 40]}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<ModelLooked>()
    )]
    async fn model_look(&self, Parameters(a): Parameters<ModelLookArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            if a.yaw.len() > 6 || a.yaw.iter().chain(&a.pitch).any(|v| !v.is_finite()) {
                return Err(ApiError::invalid("yaw", "give 1 to 6 sides, in degrees"));
            }
            let file = match &a.file {
                Some(f) => Some(self.clay_file(f).await?),
                None => None,
            };
            let text = if file.is_none() {
                Some(self.clay_text(a.name.clone(), a.source.clone()).await?)
            } else {
                None
            };
            let game = self
                .session_call(|s| Ok(s.project_info().map(|p| p.look).unwrap_or_default()))
                .await?;
            let label = format!("clay-look-{}", a.name.as_deref().unwrap_or("model"));
            let (img, words) = away(move || {
                let mut baked = None;
                let (mesh, style, names, r) = match (&file, &text) {
                    (Some(f), _) => {
                        let o = original_of(f)?;
                        let r = report(&o.mesh, &o.names, None);
                        let names = o.names.iter().map(|n| (n.clone(), n.clone(), None)).collect::<Vec<_>>();
                        (o.mesh, Style::default(), names, r)
                    }
                    (_, text) => {
                        let m = clay::parse(text.as_deref().unwrap_or_default(), a.style.as_deref())?;
                        // As the game shows it, unless asked for more than that.
                        let (m, mesh, r) = if a.fine || a.style.is_some() {
                            clay::look(&m)
                        } else {
                            clay::shown(&m, game)?
                        };
                        if a.fine && !mesh.faces.is_empty() {
                            baked = Some(voxel_clay::bake::bake(&m, Fine::default(), 90_000, 2048));
                        }
                        let names = m.parts.iter().map(|p| (p.name.clone(), p.stem.clone(), p.parent)).collect();
                        (mesh, m.style, names, r)
                    }
                };
                let frame = match &a.part {
                    Some(p) if !mesh.faces.is_empty() => Some(close(&mesh, &names, p)?),
                    _ => None,
                };
                let yaws = if a.yaw.is_empty() {
                    vec![30.0, 0.0, 90.0, 200.0]
                } else {
                    a.yaw.clone()
                };
                let img = if mesh.faces.is_empty() {
                    Picture::new(8, 8, [255; 3])
                } else if let Some(b) = &baked {
                    let v = View {
                        width: 720,
                        height: 720,
                        pitch: a.pitch.unwrap_or(12.0),
                        frame,
                        ..View::default()
                    };
                    voxel_clay::draw::sheet_baked(b, &yaws[..yaws.len().min(3)], &v, &style)
                } else {
                    sides(&mesh, &style, &yaws, a.pitch.unwrap_or(12.0), frame)
                };
                Ok((image(img), r.text(a.parts, a.letters)))
            })
            .await?;
            let picture = self.keep_picture(label, &img).await?;
            Ok((img, ModelLooked { report: words, picture }))
        };
        let (img, data): (Image, ModelLooked) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "The Clay text of a saved model, to read or change and send back with model_write (overwrite: true). Example: {\"name\": \"demon\"}.",
        annotations(read_only_hint = true)
    )]
    async fn model_source(&self, ct: CancellationToken, Parameters(a): Parameters<ModelNameArgs>) -> Result<Json<ModelSource>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let all = s.clay_source(&a.name)?;
            const MOST: usize = 60_000;
            let cut_short = all.len() > MOST;
            let source = if cut_short { all.chars().take(MOST).collect() } else { all };
            Ok(ModelSource {
                file: format!("assets/clay/{}.clay", a.name),
                name: a.name,
                source,
                cut_short,
            })
        })
        .await
    }

    #[tool(
        description = "Write an existing 3D model (.glb, .gltf or .obj in the project, with its textures) in Clay: pieces that are plain shapes become shapes, the rest exact faces with their colours. Says how close the copy is on twelve measures (surface distance, coverage, outline, depth, edges, size, colours...) and shows both side by side, ours left. With save_as it becomes a Clay model, prefab and rig that you can pose, restyle (toon, stone, lowpoly) or add parts to. The text is then a trace of the surface, not a lesson in how to build it: to learn, look at the file with model_look and write it yourself, then model_compare. Check the file's licence before shipping it. Example: {\"file\": \"assets/import/fox.glb\", \"save_as\": \"fox\", \"height\": 0.6}.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<ModelMatched>()
    )]
    async fn model_match(&self, Parameters(a): Parameters<ModelMatchArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            if let Some(h) = a.height
                && !(h.is_finite() && (0.01..=500.0).contains(&h))
            {
                return Err(ApiError::invalid("height", "0.01 to 500 metres"));
            }
            if let Some(n) = a.save_as.clone() {
                self.session_call(move |s| s.clay_check(&n, a.overwrite)).await?;
            }
            let file = self.clay_file(&a.file).await?;
            let name = a
                .save_as
                .clone()
                .unwrap_or_else(|| file.file_stem().map_or("model".into(), |s| s.to_string_lossy().to_string()));
            let (save_it, faces, height) = (a.save_as.is_some(), a.faces.unwrap_or(6000).clamp(50, 60_000), a.height);
            let (img, mut out, built) = away(move || {
                let mut o = original_of(&file)?;
                if let Some(h) = height {
                    let (lo, hi) = o.mesh.bounds();
                    let k = h / (hi.y - lo.y).max(1e-6);
                    o.mesh.at.iter_mut().for_each(|p| *p *= k);
                }
                let c = matcher::copy(
                    &o,
                    &name,
                    matcher::Options {
                        faces,
                        ..Default::default()
                    },
                );
                let m = clay::parse(&c.text, None)?;
                let ours = voxel_clay::mesh(&m, Fine::default());
                let built = if save_it {
                    Some(clay::build(&c.text, clay::Fineness::default(), true)?)
                } else {
                    None
                };
                let (x, y) = (compare::Ready::new(ours), compare::Ready::new(o.mesh));
                let l = compare::compare(&x, &y);
                let img = image(beside(&x.mesh, &m.style, &y.mesh, y.mesh.bounds()));
                let out = ModelMatched {
                    score: l.score,
                    form: l.form,
                    colour: l.colour,
                    measures: measures(&l),
                    pieces: c.pieces,
                    plain_shapes: c.shapes,
                    plain_share: c.share,
                    text_bytes: c.text.len(),
                    saved: None,
                    picture: String::new(),
                };
                Ok((img, out, built))
            })
            .await?;
            if let (Some(b), Some(n)) = (built, a.save_as.clone()) {
                out.saved = Some(self.session_call(move |s| s.clay_save(&n, &b, 64, a.overwrite)).await?);
            }
            out.picture = self.keep_picture("clay-match".into(), &img).await?;
            Ok((img, out))
        };
        let (img, data): (Image, ModelMatched) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "What real things of a kind measure, from about 390 kinds in several hundred thousand real 3D models: height against width, depth, how full they are, where along the height the mass sits (seat, handle, crown), how many colours and parts, and the usual colours. Ask before you write a model, for true proportions; then add the line `meant kind=chair` and the report says where yours differs. Without `what` it lists the kinds. Example: {\"what\": \"office chair\"}.",
        annotations(read_only_hint = true)
    )]
    async fn model_typical(&self, Parameters(a): Parameters<ModelTypicalArgs>) -> Result<Json<ModelTypical>, ToolError> {
        let what = a.what.unwrap_or_default();
        if what.trim().is_empty() {
            let all: Vec<&str> = typical::kinds().iter().map(|k| k.name.as_str()).collect();
            return Ok(Json(ModelTypical {
                text: all.join(", "),
                next: "ask for one: {\"what\": \"chair\"}".into(),
            }));
        }
        let kind = typical::kind(&what).ok_or_else(|| ToolError(ApiError::invalid("what", typical::none(&what))))?;
        Ok(Json(ModelTypical {
            text: kind.text(),
            next: format!("write it with model_write and the line: meant kind={}", kind.name.replace(' ', "_")),
        }))
    }

    #[tool(
        description = "Read a picture (concept art, a photo, a screenshot; .png, .jpg or .webp in the project) for modelling from it: its colours ready to paste into Clay with their share and height, how it is drawn (light, contrast, colour strength, dark lines, grain) as style settings, how wide the thing is at each height, and its outline in letters. Look at the picture yourself too if you can: naming the style and counting parts is yours to do. Then write the model and check it with model_compare. Example: {\"file\": \"refs/knight.png\"}.",
        annotations(read_only_hint = true)
    )]
    async fn model_picture(&self, Parameters(a): Parameters<ModelPictureArgs>) -> Result<Json<PictureRead>, ToolError> {
        let go = async {
            let f = self.clay_file(&a.file).await?;
            away(move || Ok(picture::describe(&picture_of(&f)?))).await
        };
        let reading = go.await.map_err(ToolError)?;
        let next = format!(
            "write it with model_write, then model_compare {{\"name\": \"...\", \"file\": \"{}\"}}",
            a.file
        );
        Ok(Json(PictureRead { reading, next }))
    }

    #[tool(
        description = "How like an original a Clay model is, with what to change. Against a model file (.glb, .gltf, .obj): twelve measures of form and colour. Against a picture (.png, .jpg, .webp): the side that fits best, the outline (where it is too wide or too narrow), missing and extra colours, the way it is drawn. Shows both side by side, ours left. Scores: against models, hand-written copies that look right at a glance reach 45 to 65, traced ones 95+. Example: {\"name\": \"knight\", \"file\": \"refs/knight.png\"}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<ModelCompared>()
    )]
    async fn model_compare(&self, Parameters(a): Parameters<ModelCompareArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let file = self.clay_file(&a.file).await?;
            let text = self.clay_text(a.name.clone(), a.source.clone()).await?;
            let (img, score, words) = away(move || {
                let m = clay::parse(&text, None)?.posed();
                let mut ours = voxel_clay::mesh(&m, Fine::default());
                if ours.faces.is_empty() {
                    return Err(ApiError::invalid("source", "the model has no shapes"));
                }
                if !is_model(&file) {
                    let p = picture_of(&file)?;
                    let from = a.yaw.map(|y| (y, a.pitch.unwrap_or(8.0)));
                    let l = picture::like(&ours, &m.style, &p, from);
                    let img = image(picture::beside(&ours, &m.style, &p, &l, 480));
                    return Ok((img, l.score, l.text));
                }
                let o = original_of(&file)?;
                let ((lo, hi), (a, b)) = (ours.bounds(), o.mesh.bounds());
                let k = (b - a).y / (hi - lo).y.max(1e-6);
                let (from, to) = ((lo + hi) * 0.5, (a + b) * 0.5);
                for p in &mut ours.at {
                    *p = glam::Vec3::new((p.x - from.x) * k + to.x, (p.y - lo.y) * k + a.y, (p.z - from.z) * k + to.z);
                }
                let (x, y) = (compare::Ready::new(ours), compare::Ready::new(o.mesh));
                let l = compare::compare(&x, &y);
                let mut words = format!(
                    "{:.0} of 100 alike (form {:.0}, colour {:.0}), after making both as tall\n",
                    l.score, l.form, l.colour
                );
                for m in &l.measures {
                    words.push_str(&format!("{}: {:.0}, {}\n", m.name, m.score, m.measured));
                }
                Ok((image(beside(&x.mesh, &m.style, &y.mesh, (a, b))), l.score, words))
            })
            .await?;
            let picture = self.keep_picture("clay-compare".into(), &img).await?;
            Ok((
                img,
                ModelCompared {
                    score,
                    text: words,
                    picture,
                },
            ))
        };
        let (img, data): (Image, ModelCompared) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Write a Clay model as a GLB file for other engines and programs (Blender, Godot, Unity, Unreal): one node per part, hung at its joints, with smooth faces, colours, metal and glow. With `output smooth` or a `person`: one skin with joint weights, fine pictures and coarser copies. Example: {\"name\": \"demon\"}.",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn model_export(&self, Parameters(a): Parameters<ModelExportArgs>) -> Result<Json<ModelExported>, ToolError> {
        let go = async {
            let text = self.clay_text(Some(a.name.clone()), None).await?;
            let look = self.session_call(|s| Ok(s.project_info()?.look)).await?;
            let (bytes, parts, faces) = away(move || {
                let mut m = clay::parse(&text, None)?;
                clay::follow(&mut m, look);
                if m.smooth || m.body.is_some() {
                    let (bytes, faces) = clay::smooth_glb(&m, None)?;
                    return Ok((bytes, m.parts.len(), faces));
                }
                let mesh = voxel_clay::mesh(&m, Fine::default());
                Ok((glb::glb(&mesh, &m), m.parts.len(), mesh.faces.len()))
            })
            .await?;
            let name = a.name.clone();
            let n = bytes.len();
            let file = self
                .session_call(move |s| {
                    let p = s.output_dir("exports")?.join(format!("{name}.glb"));
                    std::fs::write(&p, bytes).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
                    Ok(rel(&s.project_root()?, &p))
                })
                .await?;
            Ok(ModelExported {
                file,
                bytes: n,
                parts,
                faces,
            })
        };
        go.await.map(Json).map_err(ToolError)
    }
}
