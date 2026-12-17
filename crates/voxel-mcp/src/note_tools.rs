//! Notes over MCP: pins with comments that the person and the agent leave
//! on places, areas and entities, with pictures, so each can point at
//! things for the other (see "Notes: pointing at things" in guide.md).

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::{CameraPose, CameraSpec, Image, RendererInfo, ViewRequest, project_point};
use voxel_api::session::notes::{Note, NoteAdd, NoteArea, NoteFilter, NoteStatus, NoteUpdate};
use voxel_api::{ApiError, ApiResult};

use crate::image as im;
use crate::render_tools::{Marker, Rendered, draw_markers, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Most notes drawn on one picture.
const MAX_SHOWN: usize = 64;

fn pic_w() -> u32 {
    960
}
fn pic_h() -> u32 {
    600
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteAddArgs {
    /// The comment: what is wrong, what you changed, or what you ask.
    pub text: String,
    /// Point it is pinned to, metres.
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    /// Box it is about, metres: {"min": [x,y,z], "max": [x,y,z]}.
    #[serde(default)]
    pub area: Option<NoteArea>,
    /// Name of a level entity it is about (entity_list shows names).
    #[serde(default)]
    pub entity: Option<String>,
    /// Camera that shows it; saved with the note and used for the picture.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Short labels such as "bug", "question", "done-by-ai".
    #[serde(default)]
    pub tags: Vec<String>,
    /// Also save a picture with the note (notes/<id>.png): the editor
    /// viewport when one is attached, else a render from `camera` or from
    /// a camera looking at the note.
    #[serde(default)]
    pub capture: bool,
    #[serde(default = "pic_w")]
    pub width: u32,
    #[serde(default = "pic_h")]
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    #[default]
    Open,
    Done,
    All,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NoteListArgs {
    /// Every world's notes, not just the open world's.
    #[serde(default)]
    pub all_worlds: bool,
    /// open (default), done or all.
    #[serde(default)]
    pub status: StatusFilter,
    /// Only notes within `radius` metres (default 16) of this point.
    #[serde(default)]
    pub near: Option<[f64; 3]>,
    #[serde(default)]
    pub radius: Option<f64>,
    #[serde(default)]
    pub tag: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteId {
    pub id: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteReplyArgs {
    pub id: u32,
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteResolveArgs {
    pub id: u32,
    /// What you did about it, shown to the person under the note.
    #[serde(default)]
    pub reply: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteUpdateArgs {
    pub id: u32,
    #[serde(default)]
    pub text: Option<String>,
    /// open or done.
    #[serde(default)]
    pub status: Option<NoteStatus>,
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    #[serde(default)]
    pub area: Option<NoteArea>,
    #[serde(default)]
    pub entity: Option<String>,
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Remove the pin point, area and entity first (to re-pin elsewhere).
    #[serde(default)]
    pub clear_place: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteShowArgs {
    /// Notes to show (default: every open note of the open world).
    #[serde(default)]
    pub ids: Vec<u32>,
    /// With no ids, also show done notes.
    #[serde(default)]
    pub include_done: bool,
    /// Camera for the picture (default: the note's saved camera when one
    /// note is shown, else a view framing every note).
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Move the editor viewport to look at the notes and capture it,
    /// instead of a headless render (needs the editor attached).
    #[serde(default)]
    pub live: bool,
    #[serde(default = "pic_w")]
    pub width: u32,
    #[serde(default = "pic_h")]
    pub height: u32,
}

/// A note plus the point it is about.
#[derive(Debug, Serialize, JsonSchema)]
pub struct NoteView {
    #[serde(flatten)]
    pub note: Note,
    /// Where it points: the pin, the middle of the area, or the entity's
    /// position. Null when it has no place.
    pub point: Option<[f64; 3]>,
}

#[derive(Serialize, JsonSchema)]
pub struct NoteAdded {
    pub note: NoteView,
    /// The saved picture, when one was taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Rendered>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NoteLines {
    /// World listed (null with all_worlds).
    pub world: Option<String>,
    pub count: usize,
    /// One line per note: `#id status [x y z] author: "text" (extras)`.
    pub lines: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NoteDeleted {
    pub deleted: u32,
}

#[derive(Serialize, JsonSchema)]
pub struct NotesShown {
    #[serde(flatten)]
    pub rendered: Rendered,
    /// The notes on the picture, one line each; markers are labelled #id.
    pub pins: Vec<String>,
}

fn json_result<T: Serialize>(data: &T) -> Result<CallToolResult, ToolError> {
    let json = serde_json::to_value(data).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    let mut r = CallToolResult::success(vec![ContentBlock::text(json.to_string())]);
    r.structured_content = Some(json);
    Ok(r)
}

fn short(t: &str, max: usize) -> String {
    let first = t.lines().next().unwrap_or("");
    let mut s: String = first.chars().take(max).collect();
    if first.chars().count() > max || t.lines().nth(1).is_some() {
        s.push_str("...");
    }
    s
}

/// One compact line for a note.
pub(crate) fn note_line(n: &Note, point: Option<[f64; 3]>, with_world: bool) -> String {
    let mut s = format!("#{} {}", n.id, if n.status == NoteStatus::Open { "open" } else { "done" });
    if with_world {
        s.push_str(&format!(" world {}", n.world));
    }
    if let Some(p) = point {
        s.push_str(&format!(" [{:.1} {:.1} {:.1}]", p[0], p[1], p[2]));
    }
    if let Some(e) = &n.entity {
        s.push_str(&format!(" entity {e}"));
    }
    s.push_str(&format!(" {}: \"{}\"", n.author, short(&n.text, 100)));
    let mut extra = Vec::new();
    if let Some(r) = n.replies.last() {
        extra.push(format!(
            "{} {}, last {}: \"{}\"",
            n.replies.len(),
            if n.replies.len() == 1 { "reply" } else { "replies" },
            r.author,
            short(&r.text, 60)
        ));
    }
    if n.area.is_some() {
        extra.push("area".into());
    }
    if n.image.is_some() {
        extra.push("picture".into());
    }
    if !n.tags.is_empty() {
        extra.push(format!("tags {}", n.tags.join(",")));
    }
    if !extra.is_empty() {
        s.push_str(&format!(" ({})", extra.join("; ")));
    }
    s
}

fn view(s: &voxel_api::Session, note: Note) -> NoteView {
    NoteView {
        point: s.note_point(&note),
        note,
    }
}

fn resolve_camera(c: Option<CameraSpec>) -> ApiResult<Option<CameraPose>> {
    c.map(|c| c.resolve("camera")).transpose()
}

/// A camera looking down at a box from the south-west, far enough to see
/// all of it.
fn framing(min: DVec3, max: DVec3) -> ApiResult<CameraPose> {
    let c = (min + max) * 0.5;
    let r = ((max - min).length() * 0.5).max(3.0);
    let dist = (r / (35f64.to_radians()).tan() * 1.4).max(10.0);
    let dir = DVec3::new(-0.55, 0.65, -0.75).normalize();
    CameraSpec {
        position: (c + dir * dist).to_array(),
        look_at: Some(c.to_array()),
        fov: Some(70.0),
        ..Default::default()
    }
    .resolve("camera")
}

/// The box around the notes' places (points and areas).
fn notes_bounds(items: &[(Note, Option<[f64; 3]>)]) -> Option<(DVec3, DVec3)> {
    let mut b: Option<(DVec3, DVec3)> = None;
    let mut grow = |p: DVec3| {
        b = Some(match b {
            Some((lo, hi)) => (lo.min(p), hi.max(p)),
            None => (p, p),
        })
    };
    for (n, p) in items {
        if let Some(a) = &n.area {
            grow(DVec3::from_array(a.min));
            grow(DVec3::from_array(a.max));
        }
        if let Some(p) = p {
            grow(DVec3::from_array(*p));
        }
    }
    b
}

/// Outline of a note's area on the picture.
fn draw_area(img: &mut Image, cam: &CameraPose, a: &NoteArea) {
    let corner = |i: usize| {
        DVec3::new(
            if i & 1 == 0 { a.min[0] } else { a.max[0] },
            if i & 2 == 0 { a.min[1] } else { a.max[1] },
            if i & 4 == 0 { a.min[2] } else { a.max[2] },
        )
    };
    let (w, h) = (img.width as f64, img.height as f64);
    let px: Vec<Option<(i32, i32)>> = (0..8)
        .map(|i| {
            project_point(cam, img.width, img.height, corner(i))
                // Far off-picture corners would make long lines: skip them.
                .filter(|(x, y)| x.abs() < 4.0 * w && y.abs() < 4.0 * h)
                .map(|(x, y)| (x as i32, y as i32))
        })
        .collect();
    for i in 0..8usize {
        for bit in [1, 2, 4] {
            let j = i | bit;
            if j != i
                && let (Some(p), Some(q)) = (px[i], px[j])
            {
                im::line(img, p, q, [255, 200, 40], 0.9);
            }
        }
    }
}

/// Markers (and area outlines) for notes on a picture taken from `cam`.
fn draw_notes(img: &mut Image, cam: &CameraPose, items: &[(Note, Option<[f64; 3]>)], remarks: &mut Vec<String>) {
    let mut markers = Vec::new();
    for (n, p) in items {
        if let Some(a) = &n.area {
            draw_area(img, cam, a);
        }
        match p {
            Some(p) => markers.push(Marker {
                at: *p,
                label: format!("#{} {}", n.id, short(&n.text, 20)),
            }),
            None => remarks.push(format!("note #{} has no place to mark", n.id)),
        }
    }
    draw_markers(img, cam, &markers, remarks);
}

impl VoxelServer {
    /// Markers for the open world's open notes, for render_view.
    pub(crate) async fn open_note_markers(&self) -> ApiResult<Vec<Marker>> {
        self.session_call(|s| {
            let f = NoteFilter {
                world: Some(s.world_name()?),
                status: Some(NoteStatus::Open),
                ..Default::default()
            };
            Ok(s.notes_list(&f)?
                .into_iter()
                .filter_map(|n| {
                    s.note_point(&n).map(|at| Marker {
                        at,
                        label: format!("#{} {}", n.id, short(&n.text, 20)),
                    })
                })
                .take(MAX_SHOWN)
                .collect())
        })
        .await
    }

    /// A picture of notes: the live viewport (moved to `camera` first when
    /// `move_live`), or a headless render from `camera`. Returns the
    /// picture with the notes drawn, the camera, renderer and folders.
    async fn picture_of_notes(
        &self,
        ct: CancellationToken,
        items: &[(Note, Option<[f64; 3]>)],
        camera: Option<CameraPose>,
        live: bool,
        move_live: bool,
        (w, h): (u32, u32),
    ) -> ApiResult<(Image, CameraPose, RendererInfo, Vec<String>)> {
        let mut remarks = Vec::new();
        let (mut img, cam, info) = if live {
            let lv = self.live_view()?;
            let set = if move_live { camera } else { None };
            let (img, cam) = tokio::task::spawn_blocking(move || {
                if let Some(c) = set {
                    lv.set_camera(c)?;
                }
                let img = lv.capture(w, h)?;
                Ok::<_, ApiError>((img, set.map_or_else(|| lv.camera(), Ok)?))
            })
            .await
            .map_err(|e| ApiError::internal(e.to_string()))??;
            let info = RendererInfo {
                kind: "editor viewport".into(),
                gpu: String::new(),
                backend: String::new(),
                software: false,
            };
            (img, cam, info)
        } else {
            let cam = match camera {
                Some(c) => c,
                None => {
                    let (lo, hi) = notes_bounds(items)
                        .ok_or_else(|| ApiError::invalid("camera", "the notes have no place to look at").with_hint("pass a camera"))?;
                    framing(lo, hi)?
                }
            };
            let req = ViewRequest {
                camera: cam,
                width: w,
                height: h,
                view: Default::default(),
            };
            let (mut imgs, _, _, info) = self.render_world_views(ct, None, vec![req]).await?;
            if info.software {
                remarks.push("rendered on a software GPU: correct but slow".into());
            }
            (imgs.remove(0), cam, info)
        };
        draw_notes(&mut img, &cam, items, &mut remarks);
        Ok((img, cam, info, remarks))
    }

    async fn note_add_inner(&self, ct: CancellationToken, a: NoteAddArgs) -> ApiResult<(Option<Image>, NoteAdded)> {
        let camera = resolve_camera(a.camera)?;
        let wh = if a.capture {
            Some((size("width", a.width)?, size("height", a.height)?))
        } else {
            None
        };
        let live = self.live_view().is_ok();
        if a.capture && !live && camera.is_none() && a.pos.is_none() && a.area.is_none() && a.entity.is_none() {
            return Err(ApiError::invalid(
                "capture",
                "a picture needs pos, area, entity or camera when no editor is attached",
            ));
        }
        if a.capture && !live {
            // Refuse before saving, so a failed picture leaves no note.
            self.renderer()?;
        }
        let author = self.author_name();
        let add = NoteAdd {
            text: a.text,
            world: None,
            pos: a.pos,
            area: a.area,
            entity: a.entity,
            camera,
            tags: a.tags,
        };
        let au = author.clone();
        let (note, point) = self
            .session_call(move |s| {
                let n = s.note_add(&au, add)?;
                let p = s.note_point(&n);
                Ok((n, p))
            })
            .await?;
        let Some(wh) = wh else {
            return Ok((
                None,
                NoteAdded {
                    note: NoteView { note, point },
                    picture: None,
                },
            ));
        };
        let cam = match (camera, live) {
            (Some(c), false) => Some(c),
            (None, false) => {
                let items = [(note.clone(), point)];
                Some(match notes_bounds(&items) {
                    Some((lo, hi)) => framing(lo, hi)?,
                    None => {
                        // Keep the note; say why there is no picture.
                        return Err(ApiError::invalid(
                            "capture",
                            format!(
                                "note #{} was saved, but a picture needs pos, area, entity or camera when no editor is attached",
                                note.id
                            ),
                        ));
                    }
                })
            }
            (_, true) => None,
        };
        let items = vec![(note.clone(), point)];
        let (img, cam, info, remarks) = self.picture_of_notes(ct, &items, cam, live, false, wh).await?;
        let png = im::encode_png(&img)?;
        let id = note.id;
        let note = self
            .session_call(move |s| {
                let mut n = s.note_attach_png(id, &author, &png)?;
                if n.camera.is_none() {
                    n = s.note_update(
                        id,
                        &author,
                        NoteUpdate {
                            camera: Some(cam),
                            ..Default::default()
                        },
                    )?;
                }
                Ok(n)
            })
            .await?;
        let path = note.image.clone().unwrap_or_default();
        Ok((
            Some(img.clone()),
            NoteAdded {
                note: NoteView { note, point },
                picture: Some(Rendered {
                    path,
                    width: img.width,
                    height: img.height,
                    cameras: vec![cam],
                    renderer: info,
                    notes: remarks,
                }),
            },
        ))
    }

    async fn note_show_inner(&self, ct: CancellationToken, a: NoteShowArgs) -> ApiResult<(Image, NotesShown)> {
        let wh = (size("width", a.width)?, size("height", a.height)?);
        let camera = resolve_camera(a.camera)?;
        if a.ids.len() > MAX_SHOWN {
            return Err(ApiError::invalid("ids", format!("at most {MAX_SHOWN} notes")));
        }
        let (ids, include_done) = (a.ids, a.include_done);
        let items: Vec<(Note, Option<[f64; 3]>)> = self
            .session_call(move |s| {
                let notes = if ids.is_empty() {
                    let f = NoteFilter {
                        world: Some(s.world_name()?),
                        status: (!include_done).then_some(NoteStatus::Open),
                        ..Default::default()
                    };
                    s.notes_list(&f)?
                } else {
                    let world = s.world_name()?;
                    let mut v = Vec::new();
                    for id in ids {
                        let n = s.note_get(id)?;
                        if n.world != world {
                            return Err(ApiError::invalid(
                                "ids",
                                format!("note #{id} is in world '{}', not the open world '{world}'", n.world),
                            )
                            .with_hint("open that world with world_open first"));
                        }
                        v.push(n);
                    }
                    v
                };
                Ok(notes
                    .into_iter()
                    .take(MAX_SHOWN)
                    .map(|n| {
                        let p = s.note_point(&n);
                        (n, p)
                    })
                    .collect())
            })
            .await?;
        if items.is_empty() {
            return Err(ApiError::new(voxel_api::ErrorCode::NotFound, "no notes to show").with_hint("note_list shows them"));
        }
        let camera = match camera {
            Some(c) => Some(c),
            None if items.len() == 1 && items[0].0.camera.is_some() => items[0].0.camera,
            None if a.live => {
                // The live viewport needs a pose to move to.
                let (lo, hi) = notes_bounds(&items)
                    .ok_or_else(|| ApiError::invalid("camera", "the notes have no place to look at").with_hint("pass a camera"))?;
                Some(framing(lo, hi)?)
            }
            None => None,
        };
        let (img, cam, info, remarks) = self.picture_of_notes(ct, &items, camera, a.live, true, wh).await?;
        let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("renders")?))).await?;
        let path = save(&dir, "notes", &img)?;
        let pins = items.iter().map(|(n, p)| note_line(n, *p, false)).collect();
        Ok((
            img.clone(),
            NotesShown {
                rendered: Rendered {
                    path: rel(&root, &path),
                    width: img.width,
                    height: img.height,
                    cameras: vec![cam],
                    renderer: info,
                    notes: remarks,
                },
                pins,
            },
        ))
    }
}

#[tool_router(router = note_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Pin a note (a comment) on a place, an area or an entity of the open world, to show the person what you changed or to ask something. Give pos, area {min,max} or entity (or none for a general note), optional camera and tags. capture=true also saves a picture with the note (notes/<id>.png): the editor viewport when one is attached, otherwise a render from camera or from a camera looking at the note; the picture is returned too. Example: {\"text\":\"Widened the gate to 3 m. Better?\",\"pos\":[12,1,-4],\"tags\":[\"question\"],\"capture\":true}.",
        output_schema = schema_for_output::<NoteAdded>()
    )]
    async fn note_add(&self, ct: CancellationToken, Parameters(a): Parameters<NoteAddArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.note_add_inner(ct, a).await.map_err(ToolError)?;
        match img {
            Some(img) => image_result(&img, &data),
            None => json_result(&data),
        }
    }

    #[tool(
        description = "Notes on the open world, one compact line each: `#id status [x y z] author: \"text\" (replies; picture; tags)`. Default: open notes only. Filters: status (open, done, all), near [x,y,z] with radius (metres, default 16), tag, all_worlds. Check this first when the person says they left notes or pins. Example: {\"status\":\"open\",\"near\":[0,0,0],\"radius\":30}.",
        annotations(read_only_hint = true)
    )]
    async fn note_list(&self, ct: CancellationToken, Parameters(a): Parameters<NoteListArgs>) -> Result<Json<NoteLines>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let world = if a.all_worlds { None } else { Some(s.world_name()?) };
            let f = NoteFilter {
                world: world.clone(),
                status: match a.status {
                    StatusFilter::Open => Some(NoteStatus::Open),
                    StatusFilter::Done => Some(NoteStatus::Done),
                    StatusFilter::All => None,
                },
                near: a.near,
                radius: a.radius,
                tag: a.tag,
            };
            let lines: Vec<String> = s
                .notes_list(&f)?
                .iter()
                .map(|n| note_line(n, s.note_point(n), a.all_worlds))
                .collect();
            Ok(NoteLines {
                world,
                count: lines.len(),
                lines,
            })
        })
        .await
    }

    #[tool(
        description = "One note in full: text, place, the point it is about, camera (pass it to render_view or viewport_camera_set), replies, picture path (open it with image tools) and tags. Example: {\"id\":3}.",
        annotations(read_only_hint = true)
    )]
    async fn note_get(&self, ct: CancellationToken, Parameters(a): Parameters<NoteId>) -> Result<Json<NoteView>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| Ok(view(s, s.note_get(a.id)?))).await
    }

    #[tool(
        description = "Answer a note: adds a reply under it, signed with your name, and leaves it open. Use it to ask the person a follow-up question. Example: {\"id\":3,\"text\":\"Red like the roof, or brighter?\"}."
    )]
    async fn note_reply(&self, ct: CancellationToken, Parameters(a): Parameters<NoteReplyArgs>) -> Result<Json<NoteView>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            let n = s.note_update(
                a.id,
                author,
                NoteUpdate {
                    reply: Some(a.text),
                    ..Default::default()
                },
            )?;
            Ok(view(s, n))
        })
        .await
    }

    #[tool(
        description = "Mark a note done after handling it, with an optional reply saying what you did (the person reads it in the notes panel). Example: {\"id\":3,\"reply\":\"Painted the door red_paint and made it 2.5 m tall.\"}."
    )]
    async fn note_resolve(&self, ct: CancellationToken, Parameters(a): Parameters<NoteResolveArgs>) -> Result<Json<NoteView>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            let n = s.note_update(
                a.id,
                author,
                NoteUpdate {
                    reply: a.reply,
                    status: Some(NoteStatus::Done),
                    ..Default::default()
                },
            )?;
            Ok(view(s, n))
        })
        .await
    }

    #[tool(
        description = "Change a note: text, status (open or done, e.g. reopen), move its pin (pos, area, entity; clear_place removes the old place first), camera or tags. Fields left out stay. Example: {\"id\":3,\"pos\":[14,1,-4],\"clear_place\":true}."
    )]
    async fn note_update(&self, ct: CancellationToken, Parameters(a): Parameters<NoteUpdateArgs>) -> Result<Json<NoteView>, ToolError> {
        let camera = resolve_camera(a.camera).map_err(ToolError)?;
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            let n = s.note_update(
                a.id,
                author,
                NoteUpdate {
                    text: a.text,
                    status: a.status,
                    reply: None,
                    pos: a.pos,
                    area: a.area,
                    entity: a.entity,
                    camera,
                    tags: a.tags,
                    image: None,
                    clear_place: a.clear_place,
                },
            )?;
            Ok(view(s, n))
        })
        .await
    }

    #[tool(
        description = "Delete a note and its picture for good. Prefer note_resolve so the person sees what was done. Example: {\"id\":3}.",
        annotations(destructive_hint = true)
    )]
    async fn note_delete(&self, ct: CancellationToken, Parameters(a): Parameters<NoteId>) -> Result<Json<NoteDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.note_delete(a.id)?;
            Ok(NoteDeleted { deleted: a.id })
        })
        .await
    }

    #[tool(
        description = "One picture of the open world with notes drawn on it as markers labelled #id (areas outlined in yellow), plus a line per note. Default: every open note, framed together; a single note uses its saved camera. live=true moves the editor viewport to look at them and captures it, so the person sees the same place. Example: {\"ids\":[3,5]} or {\"live\":true}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<NotesShown>()
    )]
    async fn note_show(&self, ct: CancellationToken, Parameters(a): Parameters<NoteShowArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.note_show_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }
}
