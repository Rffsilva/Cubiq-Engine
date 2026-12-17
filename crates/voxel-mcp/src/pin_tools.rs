//! Feedback pins over MCP: the notes the owner sticks to places in the
//! editor ("make this wall taller"), with what is around each one and
//! pictures from the view the owner had. Agents answer a pin when they
//! have dealt with it and can leave notes of their own.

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
use voxel_api::render::{CameraPose, CameraSpec, DebugView, Image, ViewRequest, look_angles, project_point};
use voxel_api::session::entities::LevelEntity;
use voxel_api::session::pins::{Pin, PinAdd, PinStatus, PinUpdate};
use voxel_api::{ApiError, ApiResult, Cancel, Session};

use crate::image as im;
use crate::render_tools::{Marker, draw_markers, rel, save, size};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Entities this close to a pin (metres) are listed with it.
const NEAR_M: f64 = 6.0;
/// Most entities listed for one pin.
const NEAR_MAX: usize = 6;
/// Pins that get the full surroundings (materials, entities) in one list.
const CONTEXT_MAX: usize = 60;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct PinListArgs {
    /// Also list pins that are done (default false: open pins only).
    #[serde(default)]
    pub include_done: bool,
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
    pub world: String,
    /// Pins still to do, and pins done, in this world.
    pub open: usize,
    pub done: usize,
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

#[tool_router(router = pin_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The owner's feedback pins in the open world: notes stuck to exact places in the editor (\"make this wall taller\"), each with its position, the material it sits on, materials and entities nearby, its selection box or entity if it has one, and the camera the owner was looking through. Call this at the start of every session and after the owner says they left notes. Lists open pins; include_done adds finished ones. Then pin_view to see one, do the work, and pin_resolve with a short reply.",
        annotations(read_only_hint = true)
    )]
    async fn pin_list(&self, ct: CancellationToken, Parameters(a): Parameters<PinListArgs>) -> Result<Json<PinList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let all = s.pin_list()?;
            let open = all.iter().filter(|p| p.status == PinStatus::Open).count();
            let done = all.len() - open;
            let entities = s.entity_list().unwrap_or_default();
            let seq = s.world_info("")?.journal_entries;
            let pins: Vec<PinEntry> = all
                .into_iter()
                .filter(|p| a.include_done || p.status == PinStatus::Open)
                .enumerate()
                .map(|(i, p)| entry(s, p, &entities, seq, i < CONTEXT_MAX))
                .collect();
            let mut notes = Vec::new();
            if pins.is_empty() {
                notes.push(if done > 0 {
                    format!("no open pins ({done} done; include_done lists them)")
                } else {
                    "no pins in this world yet: the owner adds them in the editor with the Pin tool (key P)".into()
                });
            } else {
                notes.push("pin_view {id} shows a pin from the author's camera plus a close-up; pin_resolve {id, reply} answers it".into());
            }
            if pins.len() > CONTEXT_MAX {
                notes.push(format!("materials are listed for the first {CONTEXT_MAX} pins only"));
            }
            Ok(PinList {
                world: s.world_name()?,
                open,
                done,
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
        description = "Leave a note for the owner at a place in the open world: a question (\"should this bridge have railings?\") or something to check. It shows in the editor as a numbered marker and in the Pins tab; clicking it flies the owner's camera to the saved view. Example: {\"pos\": [12, 3, -4], \"text\": \"I made the door 1 m wide. Wide enough?\", \"camera\": {\"position\": [16, 5, -8], \"look_at\": [12, 3, -4]}}. Write in plain words; the owner is not a game developer.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn pin_add(&self, ct: CancellationToken, Parameters(a): Parameters<PinAddArgs>) -> Result<Json<Pin>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            let camera = a.camera.as_ref().map(|c| c.resolve("camera")).transpose()?;
            s.pin_add(
                author,
                &PinAdd {
                    pos: a.pos,
                    normal: a.normal,
                    text: a.text,
                    camera,
                    selection: a.selection,
                    entity: a.entity,
                },
            )
        })
        .await
    }

    #[tool(
        description = "Answer a feedback pin once you have dealt with it: marks it done and shows your reply to the owner in the editor's Pins tab. Keep the reply to one or two plain sentences: what you changed, or why you did not. With done=false the pin stays open and the reply is a question back to the owner. Example: {\"id\": 3, \"reply\": \"Raised the wall from 3 m to 5 m and matched the stone.\"}",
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
