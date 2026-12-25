//! Pins over MCP: the notes the owner sticks to places in the editor
//! ("make this wall taller") and the ones agents leave for the owner, with
//! what is around each one, pictures from the view the author had, a reply
//! thread and tags (see "Pins: pointing at things" in guide.md).

use std::time::Duration;

use base64::Engine as _;
use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::render::{CameraPose, CameraSpec, DebugView, Image, RendererInfo, ViewRequest, look_angles, project_point};
use voxel_api::session::entities::LevelEntity;
use voxel_api::session::pins::{Pin, PinAdd, PinFilter, PinStatus, PinUpdate};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode, Session};

use crate::image as im;
use crate::render_tools::{Marker, Rendered, draw_markers, image_result, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Entities this close to a pin (metres) are listed with it.
const NEAR_M: f64 = 6.0;
/// Most entities listed for one pin.
const NEAR_MAX: usize = 6;
/// Pins that get the full surroundings (materials, entities) in one list.
const CONTEXT_MAX: usize = 60;
/// Most pins drawn on one picture.
const MAX_SHOWN: usize = 64;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    #[default]
    Open,
    Done,
    All,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PinListArgs {
    /// open (default), done or all.
    #[serde(default)]
    pub status: Option<StatusFilter>,
    /// Same as status "all" (kept for older callers).
    #[serde(default)]
    pub include_done: bool,
    /// Only pins with this tag.
    #[serde(default)]
    pub tag: Option<String>,
    /// Only pins within `radius` metres (default 16) of this point.
    #[serde(default)]
    pub near: Option<[f64; 3]>,
    #[serde(default)]
    pub radius: Option<f64>,
    /// Only the one-line summaries (`lines`), not the full entries.
    #[serde(default)]
    pub brief: bool,
    /// Every world's pins, one line each (implies brief).
    #[serde(default)]
    pub all_worlds: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct NearEntity {
    pub id: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub pos: [f64; 3],
    /// Metres from the pin (0 inside its selection box).
    pub distance_m: f64,
    /// True for the entity the pin was attached to.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub attached: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PinEntry {
    #[serde(flatten)]
    pub pin: Pin,
    /// Material of the surface the pin sits on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_material: Option<String>,
    /// Solid materials around the pin (in its selection box, or within
    /// 1 m), most common first, such as "rock 62%".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials_nearby: Vec<String>,
    /// Level entities near the pin, nearest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entities_nearby: Vec<NearEntity>,
    /// Journal entries written since the pin was placed (0: nothing in
    /// the world has changed since the note).
    pub edits_since: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PinList {
    /// The world listed ("*" with all_worlds).
    pub world: String,
    /// Pins still to do, and pins done, in this world (all worlds with
    /// all_worlds).
    pub open: usize,
    pub done: usize,
    /// One line per listed pin: `#id status [x y z] author: "text"
    /// (replies; picture; tags; box; entity)`.
    pub lines: Vec<String>,
    /// The listed pins in full, with their surroundings (empty when brief).
    pub pins: Vec<PinEntry>,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinViewArgs {
    /// Pin number from pin_list.
    pub id: u32,
    /// Size of each of the two pictures.
    #[serde(default = "default_w")]
    pub width: u32,
    #[serde(default = "default_h")]
    pub height: u32,
    #[serde(default)]
    pub view: DebugView,
}

fn default_w() -> u32 {
    1024
}
fn default_h() -> u32 {
    640
}
fn default_true() -> bool {
    true
}

#[derive(Serialize, JsonSchema)]
pub struct PinView {
    pub pin: PinEntry,
    /// Saved PNG of the author's view, relative to the project folder.
    pub path: String,
    /// Saved PNG of the close-up.
    pub closeup_path: String,
    /// The two cameras: the author's saved view, then the close-up.
    pub cameras: Vec<CameraPose>,
    pub notes: Vec<String>,
}

fn pic_w() -> u32 {
    960
}
fn pic_h() -> u32 {
    600
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinAddArgs {
    /// The point the note is about, metres (from raycast, pixel_pick or
    /// an entity's position).
    pub pos: [f64; 3],
    /// What you want the owner to know or decide, in plain words.
    pub text: String,
    /// Which way the surface there faces (a raycast's normal). Default up.
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// The view to save with it: the owner's camera flies here when they
    /// click the pin. Default: a view of the point from a few metres off.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// A box the note is about, [min, max] in metres.
    #[serde(default)]
    pub selection: Option<[[f64; 3]; 2]>,
    /// A level entity the note is about.
    #[serde(default)]
    pub entity: Option<u32>,
    /// Short labels such as "question", "plan", "bug".
    #[serde(default)]
    pub tags: Vec<String>,
    /// Also save a picture with the pin (worlds/<w>/pins/<id>.png): the
    /// editor viewport when an editor is connected (its view becomes the
    /// pin's camera unless you pass one), else a render from the pin's
    /// camera. The picture is returned too.
    #[serde(default)]
    pub capture: bool,
    #[serde(default = "pic_w")]
    pub width: u32,
    #[serde(default = "pic_h")]
    pub height: u32,
}

impl PinAddArgs {
    /// A plain note at a point, without a picture.
    pub(crate) fn note(pos: [f64; 3], text: String, tags: Vec<String>) -> Self {
        Self {
            pos,
            text,
            normal: None,
            camera: None,
            selection: None,
            entity: None,
            tags,
            capture: false,
            width: pic_w(),
            height: pic_h(),
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct PinAdded {
    #[serde(flatten)]
    pub pin: Pin,
    /// The saved picture, when one was taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Rendered>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinIdArgs {
    /// Pin number from pin_list.
    pub id: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinReplyArgs {
    pub id: u32,
    /// Your reply: an answer, a question back, progress.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinUpdateArgs {
    pub id: u32,
    #[serde(default)]
    pub text: Option<String>,
    /// open or done (e.g. reopen).
    #[serde(default)]
    pub status: Option<PinStatus>,
    /// Move the pin here, metres.
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    /// The surface direction at the new place.
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// A new saved view.
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Replace the tags.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PinDeleted {
    pub deleted: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinShowArgs {
    /// Pins to show (default: every open pin of the open world).
    #[serde(default)]
    pub ids: Vec<u32>,
    /// With no ids, also show done pins.
    #[serde(default)]
    pub include_done: bool,
    /// Camera for the picture (default: the pin's saved camera when one
    /// pin is shown, else a view framing every pin).
    #[serde(default)]
    pub camera: Option<CameraSpec>,
    /// Move the editor viewport to look at the pins and capture it, so the
    /// owner sees the same place (needs the editor connected).
    #[serde(default)]
    pub live: bool,
    #[serde(default = "pic_w")]
    pub width: u32,
    #[serde(default = "pic_h")]
    pub height: u32,
}

#[derive(Serialize, JsonSchema)]
pub struct PinsShown {
    #[serde(flatten)]
    pub rendered: Rendered,
    /// The pins on the picture, one line each; markers are labelled #id.
    pub pins: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinResolveArgs {
    /// Pin number from pin_list.
    pub id: u32,
    /// One or two plain sentences for the owner: what you changed, or why
    /// not. Shown next to the pin in the editor.
    pub reply: String,
    /// false: write the reply but leave the pin open, to ask the owner a
    /// question about it. Default true.
    #[serde(default = "default_true")]
    pub done: bool,
}

/// Distance from a point to a box (0 inside).
fn box_distance(p: DVec3, lo: DVec3, hi: DVec3) -> f64 {
    (lo - p).max(p - hi).max(DVec3::ZERO).length()
}

/// The entities worth telling an agent about for a pin: the one it is
/// attached to, then those inside its selection or within `NEAR_M`.
pub(crate) fn near_entities(pin: &Pin, entities: &[LevelEntity]) -> Vec<NearEntity> {
    let pos = DVec3::from_array(pin.pos);
    let mut v: Vec<NearEntity> = entities
        .iter()
        .filter_map(|e| {
            // Entities stand on their position: measure from mid-height.
            let h = e.size.map_or(0.5, |s| s[1] * 0.5);
            let c = DVec3::from_array(e.pos) + DVec3::Y * h;
            let mut d = (c - pos).length().min((DVec3::from_array(e.pos) - pos).length());
            if let Some([lo, hi]) = pin.selection {
                d = d.min(box_distance(c, DVec3::from_array(lo), DVec3::from_array(hi)));
            }
            let attached = pin.entity == Some(e.id);
            (attached || d <= NEAR_M).then(|| NearEntity {
                id: e.id,
                kind: e.kind.clone(),
                name: e.name.clone(),
                model: e.model.clone(),
                pos: e.pos,
                distance_m: (d * 100.0).round() / 100.0,
                attached,
            })
        })
        .collect();
    v.sort_by(|a, b| {
        b.attached
            .cmp(&a.attached)
            .then(a.distance_m.total_cmp(&b.distance_m))
            .then(a.id.cmp(&b.id))
    });
    v.truncate(NEAR_MAX);
    v
}

/// What a pin is about: its selection box, or the point itself.
fn focus(pin: &Pin) -> (DVec3, f64) {
    match pin.selection {
        Some([lo, hi]) => {
            let (lo, hi) = (DVec3::from_array(lo), DVec3::from_array(hi));
            ((lo + hi) * 0.5, (hi - lo).length() * 0.5)
        }
        None => (DVec3::from_array(pin.pos), 0.0),
    }
}

/// A camera near the pin, on the line towards the author's camera (which
/// had a clear view of it), looking at what the pin is about.
pub(crate) fn closeup(pin: &Pin) -> CameraPose {
    let (target, radius) = focus(pin);
    let want = (radius * 2.2).max(3.0);
    let to_cam = DVec3::from_array(pin.camera.position) - target;
    let far = to_cam.length();
    let (dir, dist) = if far > 0.25 {
        (to_cam / far, want.min(far))
    } else {
        let n = DVec3::from_array(pin.normal);
        ((n + DVec3::new(0.5, 0.6, 0.3)).normalize(), want)
    };
    let eye = target + dir * dist;
    let (yaw, pitch) = look_angles(target - eye);
    CameraPose {
        position: eye.to_array(),
        yaw_deg: yaw,
        pitch_deg: pitch.clamp(-89.0, 89.0),
        fov_deg: 50.0,
    }
}

/// The box to count materials in around a pin.
fn material_box(pin: &Pin) -> ([f64; 3], [f64; 3]) {
    match pin.selection {
        Some([lo, hi]) => {
            // A flat selection (one voxel thick) still has volume.
            let (lo, hi) = (DVec3::from_array(lo), DVec3::from_array(hi));
            let pad = (DVec3::splat(0.0625) - (hi - lo)).max(DVec3::ZERO) * 0.5;
            ((lo - pad).to_array(), (hi + pad).to_array())
        }
        None => {
            let p = DVec3::from_array(pin.pos);
            ((p - 1.0).to_array(), (p + 1.0).to_array())
        }
    }
}

/// A pin with what is around it. `full` also samples the materials.
fn entry(s: &Session, pin: Pin, entities: &[LevelEntity], last_seq: u64, full: bool) -> PinEntry {
    let mut on_material = None;
    let mut materials_nearby = Vec::new();
    if full {
        let (p, n) = (DVec3::from_array(pin.pos), DVec3::from_array(pin.normal));
        // Just under the surface the pin sits on, then the point itself.
        let probes = vec![(p - n * 0.03).to_array(), p.to_array()];
        if let Ok(v) = s.voxel_get(&probes) {
            on_material = v.into_iter().find(|v| v.solid).map(|v| v.material_name);
        }
        let (lo, hi) = material_box(&pin);
        if let Ok(st) = s.region_stats(lo, hi, &Cancel::new(Some(Duration::from_secs(5)))) {
            materials_nearby = st
                .materials
                .iter()
                .take(4)
                .map(|m| format!("{} {:.0}%", m.name, m.fraction * 100.0))
                .collect();
        }
    }
    PinEntry {
        entities_nearby: near_entities(&pin, entities),
        edits_since: last_seq.saturating_sub(pin.created),
        on_material,
        materials_nearby,
        pin,
    }
}

fn pin_entry(s: &Session, id: u32) -> ApiResult<PinEntry> {
    let pin = s.pin_get(id)?;
    let entities = s.entity_list().unwrap_or_default();
    let seq = s.world_info("")?.journal_entries;
    Ok(entry(s, pin, &entities, seq, true))
}

/// The edges of a box, drawn where they are in front of the camera.
fn draw_box(img: &mut Image, c: &CameraPose, lo: DVec3, hi: DVec3, rgb: [u8; 3]) {
    let corner = |i: usize| {
        DVec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        )
    };
    for a in 0..8usize {
        for bit in [1usize, 2, 4] {
            if a & bit != 0 {
                continue;
            }
            let (p, q) = (corner(a), corner(a | bit));
            // In short pieces, so an edge that runs behind the camera
            // still shows its visible part.
            let n = 24;
            for i in 0..n {
                let (t0, t1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
                let (Some(u), Some(v)) = (
                    project_point(c, img.width, img.height, p + (q - p) * t0),
                    project_point(c, img.width, img.height, p + (q - p) * t1),
                ) else {
                    continue;
                };
                let lim = 4.0 * img.width.max(img.height) as f64;
                if u.0.abs().max(u.1.abs()).max(v.0.abs()).max(v.1.abs()) > lim {
                    continue;
                }
                im::line(img, (u.0 as i32, u.1 as i32), (v.0 as i32, v.1 as i32), rgb, 1.0);
                im::line(img, (u.0 as i32 + 1, u.1 as i32), (v.0 as i32 + 1, v.1 as i32), rgb, 1.0);
            }
        }
    }
}

/// Mark a pin (and its selection box and entity) on a picture of it.
fn mark(img: &mut Image, cam: &CameraPose, e: &PinEntry, title: &str, notes: &mut Vec<String>) {
    if let Some([lo, hi]) = e.pin.selection {
        draw_box(img, cam, DVec3::from_array(lo), DVec3::from_array(hi), [255, 210, 60]);
    }
    let mut markers = vec![Marker {
        at: e.pin.pos,
        label: format!("PIN {}", e.pin.id),
    }];
    if let Some(n) = e.entities_nearby.iter().find(|n| n.attached) {
        markers.push(Marker {
            at: n.pos,
            label: format!("ENTITY {} {}", n.id, n.kind),
        });
    }
    let mut local = Vec::new();
    draw_markers(img, cam, &markers, &mut local);
    notes.extend(local.into_iter().map(|n| format!("{}: {n}", title.to_lowercase())));
    let s = if img.width >= 900 { 2 } else { 1 };
    im::label(img, 6 * s, 6 * s, title, s, [255, 255, 255]);
}

fn short(t: &str, max: usize) -> String {
    let first = t.lines().next().unwrap_or("");
    let mut s: String = first.chars().take(max).collect();
    if first.chars().count() > max || t.lines().nth(1).is_some() {
        s.push_str("...");
    }
    s
}

/// One compact line for a pin.
pub(crate) fn pin_line(p: &Pin, world: Option<&str>) -> String {
    let mut s = format!("#{} {}", p.id, if p.status == PinStatus::Open { "open" } else { "done" });
    if let Some(w) = world {
        s.push_str(&format!(" world {w}"));
    }
    s.push_str(&format!(" [{:.1} {:.1} {:.1}]", p.pos[0], p.pos[1], p.pos[2]));
    if let Some(e) = p.entity {
        s.push_str(&format!(" entity {e}"));
    }
    s.push_str(&format!(" {}: \"{}\"", p.author, short(&p.text, 100)));
    let mut extra = Vec::new();
    if let Some(r) = p.replies.last() {
        extra.push(format!(
            "{} {}, last {}: \"{}\"",
            p.replies.len(),
            if p.replies.len() == 1 { "reply" } else { "replies" },
            r.author,
            short(&r.text, 60)
        ));
    }
    if p.selection.is_some() {
        extra.push("box".into());
    }
    if p.image.is_some() {
        extra.push("picture".into());
    }
    if !p.tags.is_empty() {
        extra.push(format!("tags {}", p.tags.join(",")));
    }
    if !extra.is_empty() {
        s.push_str(&format!(" ({})", extra.join("; ")));
    }
    s
}

fn json_result<T: Serialize>(data: &T) -> Result<CallToolResult, ToolError> {
    let json = serde_json::to_value(data).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    let mut r = CallToolResult::success(vec![ContentBlock::text(json.to_string())]);
    r.structured_content = Some(json);
    Ok(r)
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

/// The box around the pins' points and selection boxes.
fn pins_bounds(pins: &[Pin]) -> Option<(DVec3, DVec3)> {
    let mut b: Option<(DVec3, DVec3)> = None;
    let mut grow = |p: DVec3| {
        b = Some(match b {
            Some((lo, hi)) => (lo.min(p), hi.max(p)),
            None => (p, p),
        })
    };
    for p in pins {
        grow(DVec3::from_array(p.pos));
        if let Some([lo, hi]) = p.selection {
            grow(DVec3::from_array(lo));
            grow(DVec3::from_array(hi));
        }
    }
    b
}

/// Markers labelled #id (and selection boxes in yellow) for pins on a
/// picture taken from `cam`.
fn draw_pins(img: &mut Image, cam: &CameraPose, pins: &[Pin], remarks: &mut Vec<String>) {
    let mut markers = Vec::new();
    for p in pins {
        if let Some([lo, hi]) = p.selection {
            draw_box(img, cam, DVec3::from_array(lo), DVec3::from_array(hi), [255, 210, 60]);
        }
        markers.push(pin_marker(p));
    }
    draw_markers(img, cam, &markers, remarks);
}

fn pin_marker(p: &Pin) -> Marker {
    Marker {
        at: p.pos,
        label: format!("#{} {}", p.id, short(&p.text, 20)),
    }
}

/// Several pictures inline (each scaled to fit) plus structured data.
fn images_result<T: Serialize>(imgs: &[&Image], data: &T) -> Result<CallToolResult, ToolError> {
    let mut blocks = Vec::new();
    for img in imgs {
        let png = im::encode_png(&im::fit(img, 1536, 1536)).map_err(ToolError)?;
        blocks.push(ContentBlock::image(
            base64::engine::general_purpose::STANDARD.encode(png),
            "image/png",
        ));
    }
    let json = serde_json::to_value(data).map_err(|e| ToolError(ApiError::internal(e.to_string())))?;
    blocks.push(ContentBlock::text(json.to_string()));
    let mut r = CallToolResult::success(blocks);
    r.structured_content = Some(json);
    Ok(r)
}

impl VoxelServer {
    /// Markers for the open world's open pins, for render_view.
    pub(crate) async fn open_pin_markers(&self) -> ApiResult<Vec<Marker>> {
        self.session_call(|s| {
            let f = PinFilter {
                status: Some(PinStatus::Open),
                ..Default::default()
            };
            Ok(s.pin_find(&f)?.iter().take(MAX_SHOWN).map(pin_marker).collect())
        })
        .await
    }

    /// A picture of pins: the live viewport (moved to `camera` first when
    /// `move_live`), or a headless render from `camera` (default: framing
    /// them all). Returns the picture with the pins drawn, the camera, the
    /// renderer and remarks.
    async fn picture_of_pins(
        &self,
        ct: CancellationToken,
        pins: &[Pin],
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
                    let (lo, hi) =
                        pins_bounds(pins).ok_or_else(|| ApiError::invalid("camera", "no pins to look at").with_hint("pass a camera"))?;
                    framing(lo, hi)?
                }
            };
            let req = ViewRequest {
                camera: cam,
                width: w,
                height: h,
                view: Default::default(),
                frames: None,
            };
            let (mut imgs, _, _, info) = self.render_world_views(ct, None, vec![req]).await?;
            if info.software {
                remarks.push("rendered on a software GPU: correct but slow".into());
            }
            (imgs.remove(0), cam, info)
        };
        draw_pins(&mut img, &cam, pins, &mut remarks);
        Ok((img, cam, info, remarks))
    }

    pub(crate) async fn pin_add_inner(&self, ct: CancellationToken, a: PinAddArgs) -> ApiResult<(Option<Image>, PinAdded)> {
        let camera = a.camera.as_ref().map(|c| c.resolve("camera")).transpose()?;
        let wh = if a.capture {
            Some((size("width", a.width)?, size("height", a.height)?))
        } else {
            None
        };
        let live = self.live_view().is_ok();
        if a.capture && !live {
            // Refuse before saving, so a failed picture leaves no pin.
            self.renderer()?;
        }
        let author = self.author_name();
        let req = PinAdd {
            pos: a.pos,
            normal: a.normal,
            text: a.text,
            camera,
            selection: a.selection,
            entity: a.entity,
            tags: a.tags,
        };
        let au = author.clone();
        let pin = self.session_call(move |s| s.pin_add(&au, &req)).await?;
        let Some(wh) = wh else {
            return Ok((None, PinAdded { pin, picture: None }));
        };
        let id = pin.id;
        let shot = self
            .picture_of_pins(ct, std::slice::from_ref(&pin), Some(pin.camera), live, false, wh)
            .await;
        let (img, cam, info, remarks) = shot.map_err(|mut e| {
            e.message = format!("pin {id} was saved, but its picture could not be taken: {}", e.message);
            e
        })?;
        let png = im::encode_png(&img)?;
        // The editor's view is what the picture shows: keep it as the
        // pin's camera unless the caller chose one.
        let new_cam = (live && camera.is_none()).then_some(cam);
        let pin = self
            .session_call(move |s| {
                let mut p = s.pin_attach_png(&author, id, &png)?;
                if let Some(c) = new_cam {
                    p = s.pin_update(
                        &author,
                        &PinUpdate {
                            id,
                            camera: Some(c),
                            ..Default::default()
                        },
                    )?;
                }
                Ok(p)
            })
            .await?;
        let path = pin.image.clone().unwrap_or_default();
        Ok((
            Some(img.clone()),
            PinAdded {
                pin,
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

    async fn pin_show_inner(&self, ct: CancellationToken, a: PinShowArgs) -> ApiResult<(Image, PinsShown)> {
        let wh = (size("width", a.width)?, size("height", a.height)?);
        let camera = a.camera.as_ref().map(|c| c.resolve("camera")).transpose()?;
        if a.ids.len() > MAX_SHOWN {
            return Err(ApiError::invalid("ids", format!("at most {MAX_SHOWN} pins")));
        }
        let (ids, include_done) = (a.ids, a.include_done);
        let (pins, total) = self
            .session_call(move |s| {
                if ids.is_empty() {
                    let f = PinFilter {
                        status: (!include_done).then_some(PinStatus::Open),
                        ..Default::default()
                    };
                    let all = s.pin_find(&f)?;
                    let n = all.len();
                    Ok((all.into_iter().take(MAX_SHOWN).collect::<Vec<_>>(), n))
                } else {
                    let v = ids.iter().map(|id| s.pin_get(*id)).collect::<ApiResult<Vec<_>>>()?;
                    let n = v.len();
                    Ok((v, n))
                }
            })
            .await?;
        if pins.is_empty() {
            return Err(ApiError::new(ErrorCode::NotFound, "no open pins to show")
                .with_hint("pin_list {\"status\": \"all\"} shows every pin; include_done draws done ones"));
        }
        let camera = match camera {
            Some(c) => Some(c),
            None if pins.len() == 1 => Some(pins[0].camera),
            None if a.live => {
                // The live viewport needs a pose to move to.
                let (lo, hi) = pins_bounds(&pins).ok_or_else(|| ApiError::invalid("camera", "no pins to look at"))?;
                Some(framing(lo, hi)?)
            }
            None => None,
        };
        let (img, cam, info, mut remarks) = self.picture_of_pins(ct, &pins, camera, a.live, true, wh).await?;
        if total > pins.len() {
            remarks.push(format!("{} of {total} pins drawn", pins.len()));
        }
        let (root, dir) = self.session_call(|s| Ok((s.project_root()?, s.output_dir("renders")?))).await?;
        let path = save(&dir, "pins", &img)?;
        let lines = pins.iter().map(|p| pin_line(p, None)).collect();
        Ok((
            img.clone(),
            PinsShown {
                rendered: Rendered {
                    path: rel(&root, &path),
                    width: img.width,
                    height: img.height,
                    cameras: vec![cam],
                    renderer: info,
                    notes: remarks,
                },
                pins: lines,
            },
        ))
    }
}

#[tool_router(router = pin_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Pins in the open world: notes the owner stuck to exact places in the editor (\"make this wall taller\") and ones agents left. `lines` has one line per pin (`#id status [x y z] author: \"text\" (replies; picture; tags; box)`); `pins` has each in full: position, the material it sits on, materials and entities nearby, selection box or entity, reply thread, tags, picture path and the camera the author was looking through. Call this at the start of every session and when the owner says they left notes or pins. Default: open pins. Filters: status (open, done, all), tag, near [x,y,z] + radius (metres, default 16); brief=true returns lines only; all_worlds=true lists every world's pins as lines. Then pin_show or pin_view to see them, do the work, and pin_resolve with a short reply. Example: {} or {\"status\": \"all\", \"tag\": \"question\"}.",
        annotations(read_only_hint = true)
    )]
    async fn pin_list(&self, ct: CancellationToken, Parameters(a): Parameters<PinListArgs>) -> Result<Json<PinList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let status = match a.status.unwrap_or(if a.include_done { StatusFilter::All } else { StatusFilter::Open }) {
                StatusFilter::Open => Some(PinStatus::Open),
                StatusFilter::Done => Some(PinStatus::Done),
                StatusFilter::All => None,
            };
            let filter = PinFilter {
                status,
                tag: a.tag.clone(),
                near: a.near,
                radius: a.radius,
            };
            if a.all_worlds {
                if a.near.is_some() {
                    return Err(ApiError::invalid("near", "near works on the open world only, not with all_worlds"));
                }
                let tag = a.tag.as_ref().map(|t| t.trim().to_ascii_lowercase());
                let (mut open, mut done, mut lines, mut notes) = (0, 0, Vec::new(), Vec::new());
                for (w, pins) in s.pins_by_world()? {
                    let pins = match pins {
                        Ok(p) => p,
                        Err(e) => {
                            notes.push(format!("world '{w}': {}", e.message));
                            continue;
                        }
                    };
                    open += pins.iter().filter(|p| p.status == PinStatus::Open).count();
                    done += pins.iter().filter(|p| p.status == PinStatus::Done).count();
                    lines.extend(
                        pins.iter()
                            .filter(|p| status.is_none_or(|st| p.status == st))
                            .filter(|p| tag.as_ref().is_none_or(|t| p.tags.contains(t)))
                            .map(|p| pin_line(p, Some(&w))),
                    );
                }
                notes.push("pins of other worlds: world_open one, then pin_list for the full entries".into());
                return Ok(PinList {
                    world: "*".into(),
                    open,
                    done,
                    lines,
                    pins: Vec::new(),
                    notes,
                });
            }
            let all = s.pin_list()?;
            let open = all.iter().filter(|p| p.status == PinStatus::Open).count();
            let done = all.len() - open;
            let found = s.pin_find(&filter)?;
            let lines: Vec<String> = found.iter().map(|p| pin_line(p, None)).collect();
            let pins: Vec<PinEntry> = if a.brief {
                Vec::new()
            } else {
                let entities = s.entity_list().unwrap_or_default();
                let seq = s.world_info("")?.journal_entries;
                found
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| entry(s, p, &entities, seq, i < CONTEXT_MAX))
                    .collect()
            };
            let mut notes = Vec::new();
            if lines.is_empty() {
                notes.push(if all.is_empty() {
                    "no pins in this world yet: the owner adds them in the editor with the Pin tool (key P); pin_add leaves one".into()
                } else if status == Some(PinStatus::Open) && a.tag.is_none() && a.near.is_none() {
                    format!("no open pins ({done} done; status \"all\" lists them)")
                } else {
                    format!("no pins match ({open} open, {done} done in this world)")
                });
            } else {
                notes.push("pin_show {} draws them on one picture; pin_view {id} shows one from its author's camera plus a close-up; pin_resolve {id, reply} answers it, pin_reply {id, text} asks back".into());
            }
            if pins.len() > CONTEXT_MAX {
                notes.push(format!("materials are listed for the first {CONTEXT_MAX} pins only"));
            }
            Ok(PinList {
                world: s.world_name()?,
                open,
                done,
                lines,
                pins,
                notes,
            })
        })
        .await
    }

    #[tool(
        description = "See what a feedback pin points at: two pictures, first the view its author had when placing it, then a close-up, both with the pin marked (and its selection box in yellow, its entity labelled). Returns the pin with its surroundings too. Look before you change anything for a pin.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<PinView>()
    )]
    async fn pin_view(&self, ct: CancellationToken, Parameters(a): Parameters<PinViewArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (w, h) = (size("width", a.width)?, size("height", a.height)?);
            let e = self.session_call(move |s| pin_entry(s, a.id)).await?;
            let cams = vec![e.pin.camera, closeup(&e.pin)];
            let views = cams
                .iter()
                .map(|c| ViewRequest {
                    camera: *c,
                    width: w,
                    height: h,
                    view: a.view,
                    frames: None,
                })
                .collect();
            let (mut imgs, root, dir, info) = self.render_world_views(ct, None, views).await?;
            let mut notes = vec![format!(
                "picture 1: the view {} had when placing the pin; picture 2: a close-up from {:.1} m. The magenta cross is the pin's exact point.",
                e.pin.author,
                (DVec3::from_array(cams[1].position) - focus(&e.pin).0).length()
            )];
            let mut close = imgs.remove(1);
            let mut wide = imgs.remove(0);
            mark(&mut wide, &cams[0], &e, &format!("PIN {} AUTHOR VIEW", e.pin.id), &mut notes);
            mark(&mut close, &cams[1], &e, &format!("PIN {} CLOSE-UP", e.pin.id), &mut notes);
            if e.edits_since > 0 {
                notes.push(format!(
                    "{} journal entries were written after this note: the place may have changed since",
                    e.edits_since
                ));
            }
            if info.software {
                notes.push("rendered on a software GPU: correct but slow".into());
            }
            let path = save(&dir, &format!("pin-{}", e.pin.id), &wide)?;
            let closeup_path = save(&dir, &format!("pin-{}-closeup", e.pin.id), &close)?;
            Ok::<_, ApiError>((
                wide,
                close,
                PinView {
                    pin: e,
                    path: rel(&root, &path),
                    closeup_path: rel(&root, &closeup_path),
                    cameras: cams,
                    notes,
                },
            ))
        };
        let (wide, close, data) = go.await.map_err(ToolError)?;
        images_result(&[&wide, &close], &data)
    }

    #[tool(
        description = "Leave a pin for the owner at a place in the open world: a question (\"should this bridge have railings?\"), a plan, or something to look at after a change. It shows in the editor as a numbered marker and in the Pins tab; clicking it flies the owner's camera to the saved view. tags label it (\"question\", \"plan\"); capture=true also saves a picture with it (worlds/<w>/pins/<id>.png): the editor viewport when an editor is connected, else a render from the pin's camera; the picture is returned too. Example: {\"pos\": [12, 3, -4], \"text\": \"I made the door 1 m wide. Wide enough?\", \"camera\": {\"position\": [16, 5, -8], \"look_at\": [12, 3, -4]}, \"tags\": [\"question\"], \"capture\": true}. Write in plain words; the owner is not a game developer.",
        annotations(destructive_hint = false, idempotent_hint = false),
        output_schema = schema_for_output::<PinAdded>()
    )]
    async fn pin_add(&self, ct: CancellationToken, Parameters(a): Parameters<PinAddArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.pin_add_inner(ct, a).await.map_err(ToolError)?;
        match img {
            Some(img) => image_result(&img, &data),
            None => json_result(&data),
        }
    }

    #[tool(
        description = "One pin in full: note, place, the material it sits on, what is nearby, its camera (pass it to render_view or viewport_camera_set), reply thread, tags and picture path. Example: {\"id\": 3}.",
        annotations(read_only_hint = true)
    )]
    async fn pin_get(&self, ct: CancellationToken, Parameters(a): Parameters<PinIdArgs>) -> Result<Json<PinEntry>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| pin_entry(s, a.id)).await
    }

    #[tool(
        description = "Add a reply to a pin's thread, signed with your name, and leave its status as it is: ask the owner a follow-up question or report progress. The owner reads the thread in the editor's Pins tab. Example: {\"id\": 3, \"text\": \"Red like the roof, or brighter?\"}.",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn pin_reply(&self, ct: CancellationToken, Parameters(a): Parameters<PinReplyArgs>) -> Result<Json<Pin>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            if a.text.trim().is_empty() {
                return Err(ApiError::invalid("text", "must not be empty"));
            }
            s.pin_update(
                author,
                &PinUpdate {
                    id: a.id,
                    reply: Some(a.text),
                    ..Default::default()
                },
            )
        })
        .await
    }

    #[tool(
        description = "Change a pin: its note text, status (open or done, e.g. reopen), place (pos, with normal), saved camera or tags. Fields left out stay. To answer a pin use pin_resolve or pin_reply instead. Example: {\"id\": 3, \"pos\": [14, 1, -4], \"tags\": [\"question\"]}.",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn pin_update(&self, ct: CancellationToken, Parameters(a): Parameters<PinUpdateArgs>) -> Result<Json<Pin>, ToolError> {
        let camera = a.camera.as_ref().map(|c| c.resolve("camera")).transpose().map_err(ToolError)?;
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            s.pin_update(
                author,
                &PinUpdate {
                    id: a.id,
                    text: a.text,
                    status: a.status,
                    pos: a.pos,
                    normal: a.normal,
                    camera,
                    tags: a.tags,
                    ..Default::default()
                },
            )
        })
        .await
    }

    #[tool(
        description = "Delete a pin and its picture for good. Prefer pin_resolve: done pins are the record of what changed and why. Example: {\"id\": 3}.",
        annotations(destructive_hint = true)
    )]
    async fn pin_delete(&self, ct: CancellationToken, Parameters(a): Parameters<PinIdArgs>) -> Result<Json<PinDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.pin_delete(a.id)?;
            Ok(PinDeleted { deleted: a.id })
        })
        .await
    }

    #[tool(
        description = "One picture of the open world with pins drawn on it as markers labelled #id (selection boxes in yellow), plus a line per pin. Default: every open pin, framed together; a single pin uses its saved camera. live=true moves the owner's editor viewport to look at them and captures it, so the owner sees the same place. Example: {} or {\"ids\": [3, 5]} or {\"live\": true}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<PinsShown>()
    )]
    async fn pin_show(&self, ct: CancellationToken, Parameters(a): Parameters<PinShowArgs>) -> Result<CallToolResult, ToolError> {
        let (img, data) = self.pin_show_inner(ct, a).await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Answer a pin once you have dealt with it: marks it done and adds your reply to its thread, which the owner reads in the editor's Pins tab. Keep the reply to one or two plain sentences: what you changed, or why you did not. With done=false the pin stays open and the reply is a question back to the owner. Example: {\"id\": 3, \"reply\": \"Raised the wall from 3 m to 5 m and matched the stone.\"}",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn pin_resolve(&self, ct: CancellationToken, Parameters(a): Parameters<PinResolveArgs>) -> Result<Json<Pin>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            if a.reply.trim().is_empty() {
                return Err(ApiError::invalid("reply", "must not be empty").with_hint("tell the owner in a sentence what you did"));
            }
            if a.done {
                s.pin_resolve(author, a.id, &a.reply)
            } else {
                s.pin_update(
                    author,
                    &PinUpdate {
                        id: a.id,
                        reply: Some(a.reply),
                        ..Default::default()
                    },
                )
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxel_api::render::forward;

    fn pin(selection: Option<[[f64; 3]; 2]>, entity: Option<u32>) -> Pin {
        Pin {
            id: 1,
            pos: [10.0, 2.0, 10.0],
            normal: [0.0, 1.0, 0.0],
            text: "taller".into(),
            author: "editor".into(),
            status: PinStatus::Open,
            created: 0,
            reply: String::new(),
            reply_author: String::new(),
            replies: Vec::new(),
            tags: Vec::new(),
            image: None,
            added_ms: 0,
            selection,
            entity,
            camera: CameraPose {
                position: [30.0, 12.0, 10.0],
                yaw_deg: 180.0,
                pitch_deg: -25.0,
                fov_deg: 70.0,
            },
        }
    }

    fn ent(id: u32, kind: &str, pos: [f64; 3]) -> LevelEntity {
        serde_json::from_value(serde_json::json!({"id": id, "kind": kind, "pos": pos})).unwrap()
    }

    #[test]
    fn closeup_stays_on_the_authors_line_of_sight() {
        let p = pin(None, None);
        let c = closeup(&p);
        let (eye, pos, cam) = (
            DVec3::from_array(c.position),
            DVec3::from_array(p.pos),
            DVec3::from_array(p.camera.position),
        );
        assert!(((eye - pos).length() - 3.0).abs() < 1e-9);
        // Between the pin and the author's camera, looking at the pin.
        assert!((eye - pos).normalize().dot((cam - pos).normalize()) > 0.999_999);
        assert!(forward(&c).dot((pos - eye).normalize()) > 0.999_99);
        let (x, y) = project_point(&c, 800, 600, pos).unwrap();
        assert!((x - 400.0).abs() < 1.0 && (y - 300.0).abs() < 1.0);

        // A camera already nearer than 3 m is not pushed back.
        let mut near = pin(None, None);
        near.camera.position = [11.0, 2.5, 10.0];
        let c = closeup(&near);
        assert!((DVec3::from_array(c.position) - DVec3::from_array(near.camera.position)).length() < 1e-9);

        // A big selection is framed whole: further away, aimed at its middle.
        let big = pin(Some([[0.0, 0.0, 0.0], [20.0, 4.0, 20.0]]), None);
        let c = closeup(&big);
        let mid = DVec3::new(10.0, 2.0, 10.0);
        assert!((DVec3::from_array(c.position) - mid).length() > 15.0);
        assert!(forward(&c).dot((mid - DVec3::from_array(c.position)).normalize()) > 0.999_99);

        // A camera on the pin itself still gives a usable view.
        let mut on = pin(None, None);
        on.camera.position = on.pos;
        let c = closeup(&on);
        assert!(c.position[1] > on.pos[1] && c.pitch_deg.is_finite());
    }

    #[test]
    fn nearby_entities_are_ranked() {
        let es = [
            ent(1, "spawn", [11.0, 2.0, 10.0]),
            ent(2, "coin", [10.0, 2.0, 14.0]),
            ent(3, "prop", [80.0, 2.0, 10.0]),
            ent(4, "door", [15.5, 0.0, 15.5]),
        ];
        // Plain pin: only what is within reach, nearest first.
        let near = near_entities(&pin(None, None), &es);
        assert_eq!(near.iter().map(|n| n.id).collect::<Vec<_>>(), vec![1, 2]);
        assert!(near[0].distance_m <= 1.0 && !near[0].attached);

        // The attached entity always comes first, however far away.
        let near = near_entities(&pin(None, Some(3)), &es);
        assert_eq!(near.iter().map(|n| n.id).collect::<Vec<_>>(), vec![3, 1, 2]);
        assert!(near[0].attached);

        // A selection box reaches what is inside it.
        let near = near_entities(&pin(Some([[14.0, 0.0, 14.0], [17.0, 3.0, 17.0]]), None), &es);
        let door = near.iter().find(|n| n.id == 4).expect("door is inside the box");
        assert_eq!(door.distance_m, 0.0);

        // Never a long list.
        let many: Vec<LevelEntity> = (0..40).map(|i| ent(i, "coin", [10.0, 2.0, 10.0 + i as f64 * 0.1])).collect();
        assert_eq!(near_entities(&pin(None, None), &many).len(), NEAR_MAX);
    }

    #[test]
    fn selection_box_is_drawn_and_material_box_has_volume() {
        let p = pin(Some([[9.0, 0.0, 9.0], [11.0, 0.0, 11.0]]), None);
        let (lo, hi) = material_box(&p);
        assert!(hi[1] - lo[1] > 0.05);
        let (lo, hi) = material_box(&pin(None, None));
        assert_eq!((lo, hi), ([9.0, 1.0, 9.0], [11.0, 3.0, 11.0]));

        let mut img = im::blank(320, 200, [0, 0, 0]);
        let cam = closeup(&p);
        draw_box(
            &mut img,
            &cam,
            DVec3::new(9.0, 0.0, 9.0),
            DVec3::new(11.0, 2.0, 11.0),
            [255, 210, 60],
        );
        let lit = img.rgba.chunks(4).filter(|px| px[0] == 255 && px[1] == 210).count();
        assert!(lit > 200, "{lit} pixels drawn");
        // A box behind the camera draws nothing and does not panic.
        let mut img2 = im::blank(320, 200, [0, 0, 0]);
        draw_box(
            &mut img2,
            &cam,
            DVec3::new(200.0, 0.0, 9.0),
            DVec3::new(201.0, 2.0, 11.0),
            [255, 210, 60],
        );
        assert!(img2.rgba.chunks(4).all(|px| px[0] == 0));
    }
}
