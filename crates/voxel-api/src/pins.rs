//! Pins: notes stuck to a place in the world, saved per world in
//! `worlds/<w>/pins.toml`. The one way the owner and agents point at
//! things for each other.
//!
//! The owner points at something in the editor and types what should
//! change; an agent reads the note together with the exact spot and the
//! camera the owner was looking through. Agents leave pins too (questions,
//! things to look at), optionally with a picture (`worlds/<w>/pins/<id>.png`).
//! Each pin has a thread of replies and a few tags.
//!
//! Pins are a small list, so a change rewrites the file (atomically);
//! `Event::PinsChanged` tells the editor to reload it. Older files (a
//! single `reply`, no thread) still load: the reply becomes the thread's
//! first entry, and `reply`/`reply_author` keep mirroring the latest reply
//! so older readers still show it.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Event, Session};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::render::{CameraPose, look_angles};

pub const PINS_FILE: &str = "pins.toml";
/// Folder of the pins' pictures, inside the world's folder.
pub const PINS_DIR: &str = "pins";
/// Most pins in one world.
pub const MAX_PINS: usize = 1000;
/// Longest note or reply, characters.
pub const MAX_PIN_TEXT: usize = 2000;
/// Most replies on one pin.
pub const MAX_REPLIES: usize = 200;
/// Most tags on one pin.
pub const MAX_TAGS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinStatus {
    /// Still to do.
    #[default]
    Open,
    /// Dealt with (see `replies`).
    Done,
}

/// One entry of a pin's thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PinReply {
    pub author: String,
    pub text: String,
}

/// A note stuck to a place in the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pin {
    /// Number shown on the marker. Never reused within a world.
    pub id: u32,
    /// The point the note is about, metres.
    pub pos: [f64; 3],
    /// Which way the surface there faces (unit length).
    pub normal: [f64; 3],
    /// What the author wants.
    pub text: String,
    /// Who wrote it: the owner's editor name, or an agent's.
    pub author: String,
    pub status: PinStatus,
    /// The world's journal entry number when the pin was placed: edits
    /// with a higher number were made after the note was written.
    pub created: u64,
    /// The latest reply (the last entry of `replies`), kept so older
    /// readers still show the answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply: String,
    /// Who wrote the latest reply.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply_author: String,
    /// The thread under the note, oldest first: answers, questions back,
    /// follow-ups from either side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<PinReply>,
    /// Short labels such as "bug", "question", "plan".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Attached picture, relative to the project folder
    /// (`worlds/<w>/pins/<id>.png`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// When it was placed, milliseconds since 1970 (0: not recorded).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub added_ms: u64,
    /// The box the note is about, [min, max] in metres, when the author
    /// selected one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<[[f64; 3]; 2]>,
    /// The level entity the note is about (see `entity_list`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    /// The camera the author was looking through when placing it.
    pub camera: CameraPose,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

impl Pin {
    /// The whole thread as text, one "author: text" line per reply.
    pub fn thread_text(&self) -> String {
        self.replies
            .iter()
            .map(|r| format!("{}: {}", r.author, r.text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Bring a pin read from an older file up to date: a lone `reply`
    /// becomes the thread, and `reply` mirrors the thread's last entry.
    fn normalize(&mut self) {
        if self.replies.is_empty() && !self.reply.is_empty() {
            self.replies.push(PinReply {
                author: self.reply_author.clone(),
                text: self.reply.clone(),
            });
        }
        self.sync_reply();
    }

    fn sync_reply(&mut self) {
        match self.replies.last() {
            Some(r) => {
                self.reply = r.text.clone();
                self.reply_author = r.author.clone();
            }
            None => {
                self.reply.clear();
                self.reply_author.clear();
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct PinsFile {
    /// Highest id ever given out, so numbers are not reused after deletes.
    #[serde(default)]
    last_id: u32,
    #[serde(default)]
    pin: Vec<Pin>,
}

/// A new pin.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinAdd {
    /// The point the note is about, metres.
    pub pos: [f64; 3],
    /// Which way the surface there faces. Default: up.
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// The note, in plain words.
    pub text: String,
    /// The view to save with it. Default: a view of the point from a few
    /// metres away.
    #[serde(default)]
    pub camera: Option<CameraPose>,
    /// A box the note is about, [min, max] in metres.
    #[serde(default)]
    pub selection: Option<[[f64; 3]; 2]>,
    /// A level entity the note is about.
    #[serde(default)]
    pub entity: Option<u32>,
    /// Short labels such as "bug", "question" (1 to 32 of a-z, 0-9, -, _).
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Change fields of a pin; fields left out stay as they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinUpdate {
    pub id: u32,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub status: Option<PinStatus>,
    /// Move the pin here.
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    /// New surface direction (with a move).
    #[serde(default)]
    pub normal: Option<[f64; 3]>,
    /// Add a reply by the caller to the thread; "" removes the whole
    /// thread.
    #[serde(default)]
    pub reply: Option<String>,
    /// Replace the tags.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Replace the saved view.
    #[serde(default)]
    pub camera: Option<CameraPose>,
    /// Picture, relative to the project folder; "" removes it.
    #[serde(default)]
    pub image: Option<String>,
}

/// Which pins to list.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct PinFilter {
    /// Only open or only done pins (None: both).
    #[serde(default)]
    pub status: Option<PinStatus>,
    /// Only pins with this tag.
    #[serde(default)]
    pub tag: Option<String>,
    /// Only pins within `radius` metres (default 16) of this point.
    #[serde(default)]
    pub near: Option<[f64; 3]>,
    #[serde(default)]
    pub radius: Option<f64>,
}

/// A finite point inside the world's coordinate limit.
fn point(field: &str, v: [f64; 3]) -> ApiResult<DVec3> {
    crate::ops::finite3_pub(field, v)
}

fn note(field: &str, s: &str, may_be_empty: bool) -> ApiResult<String> {
    let t = s.trim();
    if t.is_empty() && !may_be_empty {
        return Err(ApiError::invalid(field, "must not be empty").with_hint("say in a sentence what should change here"));
    }
    if t.chars().count() > MAX_PIN_TEXT {
        return Err(ApiError::invalid(field, format!("at most {MAX_PIN_TEXT} characters")));
    }
    Ok(t.to_string())
}

fn check_tags(tags: &[String]) -> ApiResult<Vec<String>> {
    if tags.len() > MAX_TAGS {
        return Err(ApiError::invalid("tags", format!("at most {MAX_TAGS} tags")));
    }
    let mut out: Vec<String> = Vec::with_capacity(tags.len());
    for t in tags {
        let t = t.trim().to_ascii_lowercase();
        if t.is_empty() || t.len() > 32 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(ApiError::invalid("tags", format!("'{t}': tags are 1 to 32 of a-z, 0-9, '-', '_'")));
        }
        if !out.contains(&t) {
            out.push(t);
        }
    }
    Ok(out)
}

fn unit_normal(n: [f64; 3]) -> ApiResult<DVec3> {
    let n = crate::ops::finite3_pub("normal", n)?;
    if n.length() < 1e-6 {
        return Err(ApiError::invalid("normal", "must not be zero"));
    }
    Ok(n.normalize())
}

fn check_camera(c: &CameraPose) -> ApiResult<()> {
    point("camera.position", c.position)?;
    if !(c.yaw_deg.is_finite() && c.pitch_deg.is_finite() && (10.0..=150.0).contains(&c.fov_deg)) {
        return Err(ApiError::invalid("camera", "angles must be finite and fov 10 to 150 degrees"));
    }
    Ok(())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Where a pin's own picture lives, relative to the project folder.
pub fn pin_image_rel(world: &str, id: u32) -> String {
    format!("worlds/{world}/{PINS_DIR}/{id}.png")
}

/// Read a pins file; a missing file is an empty list.
fn read_pins_file(path: &std::path::Path, world: &str) -> ApiResult<PinsFile> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(PinsFile::default()),
        Err(e) => return Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
    };
    let mut f: PinsFile = toml::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))?;
    f.pin.sort_by_key(|p| p.id);
    f.last_id = f.last_id.max(f.pin.last().map_or(0, |p| p.id));
    for p in &mut f.pin {
        p.normalize();
        // A pin's own picture follows its world through renames and copies.
        if let Some(img) = &p.image
            && img.starts_with("worlds/")
            && img.ends_with(&format!("/{PINS_DIR}/{}.png", p.id))
        {
            p.image = Some(pin_image_rel(world, p.id));
        }
    }
    Ok(f)
}

/// A view of `pos` from a few metres off its surface, for pins placed
/// without a camera.
pub fn default_camera(pos: DVec3, normal: DVec3) -> CameraPose {
    // Out along the surface direction, then back and up a little so a
    // pin on flat ground is not seen from straight above.
    let side = if normal.y.abs() > 0.9 {
        DVec3::new(1.0, 0.0, 0.6)
    } else {
        DVec3::ZERO
    };
    let off = (normal * 4.0 + side * 3.0 + DVec3::Y * 1.5).normalize() * 6.0;
    let eye = pos + off;
    let (yaw, pitch) = look_angles(pos - eye);
    CameraPose {
        position: eye.to_array(),
        yaw_deg: yaw,
        pitch_deg: pitch.clamp(-89.0, 89.0),
        fov_deg: 70.0,
    }
}

impl Session {
    fn pins_path(&self) -> ApiResult<std::path::PathBuf> {
        let w = self.world()?.name.clone();
        Ok(self.project()?.world_dir(&w).join(PINS_FILE))
    }

    fn pins_read(&self) -> ApiResult<PinsFile> {
        let w = self.world()?.name.clone();
        read_pins_file(&self.pins_path()?, &w)
    }

    /// The pins of any world of the open project (open or not), by id.
    pub fn pins_of_world(&self, world: &str) -> ApiResult<Vec<Pin>> {
        let path = self.project()?.world_dir(world).join(PINS_FILE);
        Ok(read_pins_file(&path, world)?.pin)
    }

    fn pins_write(&mut self, f: &PinsFile) -> ApiResult<()> {
        self.writable_project()?;
        let path = self.pins_path()?;
        let text = toml::to_string(f).map_err(|e| ApiError::internal(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&path, text.as_bytes())
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        let world = self.world()?.name.clone();
        self.emit(Event::PinsChanged { world });
        Ok(())
    }

    /// The open world's pins, by id (open and done).
    pub fn pin_list(&self) -> ApiResult<Vec<Pin>> {
        Ok(self.pins_read()?.pin)
    }

    /// Every world's pins, by world name; a world whose pins file cannot
    /// be read carries the error instead.
    pub fn pins_by_world(&self) -> ApiResult<Vec<(String, ApiResult<Vec<Pin>>)>> {
        Ok(self
            .project()?
            .list_worlds()?
            .into_iter()
            .map(|w| {
                let pins = self.pins_of_world(&w);
                (w, pins)
            })
            .collect())
    }

    /// The open world's pins that match `f`, by id.
    pub fn pin_find(&self, f: &PinFilter) -> ApiResult<Vec<Pin>> {
        let near = match f.near {
            Some(p) => Some((point("near", p)?, f.radius.unwrap_or(16.0))),
            None => None,
        };
        if let Some((_, r)) = near
            && !(r.is_finite() && r >= 0.0)
        {
            return Err(ApiError::invalid("radius", "must be a finite number of metres, 0 or more"));
        }
        let tag = f.tag.as_ref().map(|t| t.trim().to_ascii_lowercase());
        Ok(self
            .pins_read()?
            .pin
            .into_iter()
            .filter(|p| f.status.is_none_or(|s| p.status == s))
            .filter(|p| tag.as_ref().is_none_or(|t| p.tags.contains(t)))
            .filter(|p| near.is_none_or(|(c, r)| pin_distance(p, c) <= r))
            .collect())
    }

    /// One pin of the open world.
    pub fn pin_get(&self, id: u32) -> ApiResult<Pin> {
        self.pins_read()?.pin.into_iter().find(|p| p.id == id).ok_or_else(|| no_pin(id))
    }

    /// Stick a note to a place in the open world.
    pub fn pin_add(&mut self, author: &str, req: &PinAdd) -> ApiResult<Pin> {
        self.writable_project()?;
        let pos = point("pos", req.pos)?;
        let normal = match req.normal {
            Some(n) => unit_normal(n)?,
            None => DVec3::Y,
        };
        let text = note("text", &req.text, false)?;
        let tags = check_tags(&req.tags)?;
        let camera = match req.camera {
            Some(c) => {
                check_camera(&c)?;
                c
            }
            None => {
                // Pull the default view in front of anything in the way.
                let mut c = default_camera(pos, normal);
                let start = pos + normal * 0.15;
                let to = DVec3::from_array(c.position) - start;
                let cancel = crate::Cancel::new(Some(std::time::Duration::from_secs(2)));
                if let Ok(Some(hit)) = self.raycast(start.to_array(), to.to_array(), to.length(), &cancel)
                    && hit.distance > 1.0
                {
                    c.position = (start + to.normalize() * (hit.distance - 0.4)).to_array();
                }
                c
            }
        };
        let selection = match req.selection {
            Some([a, b]) => {
                let (a, b) = (point("selection[0]", a)?, point("selection[1]", b)?);
                Some([a.min(b).to_array(), a.max(b).to_array()])
            }
            None => None,
        };
        if let Some(id) = req.entity
            && !self.entity_list()?.iter().any(|e| e.id == id)
        {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no entity {id}"))
                .with_field("entity")
                .with_hint("entity_list shows them"));
        }
        let mut f = self.pins_read()?;
        if f.pin.len() >= MAX_PINS {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, format!("a world holds at most {MAX_PINS} pins"))
                    .with_hint("delete pins that are done"),
            );
        }
        f.last_id += 1;
        let pin = Pin {
            id: f.last_id,
            pos: pos.to_array(),
            normal: normal.to_array(),
            text,
            author: author.to_string(),
            status: PinStatus::Open,
            created: self.world()?.history.last_seq(),
            reply: String::new(),
            reply_author: String::new(),
            replies: Vec::new(),
            tags,
            image: None,
            added_ms: now_ms(),
            selection,
            entity: req.entity,
            camera,
        };
        f.pin.push(pin.clone());
        self.pins_write(&f)?;
        Ok(pin)
    }

    /// Change a pin's note, place, status, tags, view or picture, or add
    /// a reply to its thread. Everything is checked before anything
    /// changes.
    pub fn pin_update(&mut self, author: &str, req: &PinUpdate) -> ApiResult<Pin> {
        self.writable_project()?;
        let text = req.text.as_deref().map(|t| note("text", t, false)).transpose()?;
        let pos = req.pos.map(|v| point("pos", v)).transpose()?;
        let normal = req.normal.map(unit_normal).transpose()?;
        let reply = req.reply.as_deref().map(|r| note("reply", r, true)).transpose()?;
        let tags = req.tags.as_deref().map(check_tags).transpose()?;
        if let Some(c) = &req.camera {
            check_camera(c)?;
        }
        if let Some(i) = req.image.as_deref().filter(|i| !i.is_empty()) {
            let root = self.project_root()?;
            let p = voxel_project::fsutil::resolve_inside(&root, i).map_err(|e| ApiError::from(e).with_field("image"))?;
            if !p.is_file() {
                return Err(ApiError::new(ErrorCode::NotFound, format!("no file {i} in the project")).with_field("image"));
            }
        }
        let mut f = self.pins_read()?;
        let p = f.pin.iter_mut().find(|p| p.id == req.id).ok_or_else(|| no_pin(req.id))?;
        if let Some(t) = text {
            p.text = t;
        }
        if let Some(v) = pos {
            p.pos = v.to_array();
        }
        if let Some(n) = normal {
            p.normal = n.to_array();
        }
        if let Some(s) = req.status {
            p.status = s;
        }
        match reply {
            Some(r) if r.is_empty() => p.replies.clear(),
            // The same words from the same author again (a retried call)
            // are not a new reply.
            Some(r) if p.replies.last().is_some_and(|l| l.author == author && l.text == r) => {}
            Some(r) => {
                if p.replies.len() >= MAX_REPLIES {
                    return Err(
                        ApiError::new(ErrorCode::LimitExceeded, format!("a pin holds at most {MAX_REPLIES} replies"))
                            .with_hint("resolve it and start a new pin"),
                    );
                }
                p.replies.push(PinReply {
                    author: author.to_string(),
                    text: r,
                });
            }
            None => {}
        }
        p.sync_reply();
        if let Some(t) = tags {
            p.tags = t;
        }
        if let Some(c) = req.camera {
            p.camera = c;
        }
        if let Some(i) = &req.image {
            p.image = (!i.is_empty()).then(|| i.clone());
        }
        let out = p.clone();
        self.pins_write(&f)?;
        Ok(out)
    }

    /// Save a PNG as the pin's picture, `worlds/<w>/pins/<id>.png`, and
    /// attach it.
    pub fn pin_attach_png(&mut self, author: &str, id: u32, png: &[u8]) -> ApiResult<Pin> {
        self.writable_project()?;
        self.pin_get(id)?;
        let world = self.world()?.name.clone();
        let rel = pin_image_rel(&world, id);
        let path = self.project_root()?.join(&rel);
        if let Some(dir) = path.parent() {
            voxel_project::fsutil::create_dir_all(dir).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display())))?;
        }
        voxel_project::fsutil::atomic_write(&path, png).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        self.pin_update(
            author,
            &PinUpdate {
                id,
                image: Some(rel),
                ..Default::default()
            },
        )
    }

    /// Mark a pin done, with a short answer its author can read.
    pub fn pin_resolve(&mut self, author: &str, id: u32, reply: &str) -> ApiResult<Pin> {
        // An empty reply keeps what was written before.
        let reply = Some(reply.trim()).filter(|r| !r.is_empty()).map(str::to_string);
        self.pin_update(
            author,
            &PinUpdate {
                id,
                status: Some(PinStatus::Done),
                reply,
                ..Default::default()
            },
        )
    }

    /// Delete a pin for good, with its own picture.
    pub fn pin_delete(&mut self, id: u32) -> ApiResult<()> {
        self.writable_project()?;
        let mut f = self.pins_read()?;
        let Some(i) = f.pin.iter().position(|p| p.id == id) else {
            return Err(no_pin(id));
        };
        let gone = f.pin.remove(i);
        self.pins_write(&f)?;
        let world = self.world()?.name.clone();
        let own = pin_image_rel(&world, id);
        if gone.image.as_deref() == Some(own.as_str()) {
            let _ = std::fs::remove_file(self.project_root()?.join(&own));
        }
        Ok(())
    }
}

/// Distance from a point to what a pin is about (its selection box, or
/// its point).
pub fn pin_distance(p: &Pin, c: DVec3) -> f64 {
    let d = (DVec3::from_array(p.pos) - c).length();
    match p.selection {
        Some([lo, hi]) => {
            let (lo, hi) = (DVec3::from_array(lo), DVec3::from_array(hi));
            d.min((lo - c).max(c - hi).max(DVec3::ZERO).length())
        }
        None => d,
    }
}

fn no_pin(id: u32) -> ApiError {
    ApiError::new(ErrorCode::NotFound, format!("no pin {id}")).with_hint("pin_list shows them")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_camera_looks_at_the_point() {
        for n in [DVec3::Y, DVec3::X, DVec3::new(0.0, 0.0, -1.0)] {
            let pos = DVec3::new(10.0, 5.0, -3.0);
            let c = default_camera(pos, n);
            let to = (pos - DVec3::from_array(c.position)).normalize();
            assert!(to.dot(crate::render::forward(&c)) > 0.999, "{n}");
            // On the outside of the surface, not straight above.
            assert!((DVec3::from_array(c.position) - pos).dot(n) > 1.0);
            assert!(c.pitch_deg > -80.0);
        }
    }

    #[test]
    fn file_text_round_trips() {
        let pin = Pin {
            id: 7,
            pos: [1.5, 2.0, -3.25],
            normal: [0.0, 1.0, 0.0],
            text: "make this wall taller\nand \"red\"".into(),
            author: "editor".into(),
            status: PinStatus::Done,
            created: 12,
            reply: "raised it by 2 m".into(),
            reply_author: "agent".into(),
            replies: vec![
                PinReply {
                    author: "agent".into(),
                    text: "how much?".into(),
                },
                PinReply {
                    author: "agent".into(),
                    text: "raised it by 2 m".into(),
                },
            ],
            tags: vec!["bug".into()],
            image: Some("worlds/w/pins/7.png".into()),
            added_ms: 1_700_000_000_000,
            selection: Some([[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]]),
            entity: Some(4),
            camera: CameraPose {
                position: [4.0, 6.0, 1.0],
                yaw_deg: 135.0,
                pitch_deg: -20.0,
                fov_deg: 70.0,
            },
        };
        let bare = Pin {
            id: 8,
            status: PinStatus::Open,
            reply: String::new(),
            reply_author: String::new(),
            replies: Vec::new(),
            tags: Vec::new(),
            image: None,
            added_ms: 0,
            selection: None,
            entity: None,
            ..pin.clone()
        };
        let text = toml::to_string(&PinsFile {
            last_id: 9,
            pin: vec![pin.clone(), bare.clone()],
        })
        .unwrap();
        assert!(text.contains("status = \"done\""), "{text}");
        let back: PinsFile = toml::from_str(&text).unwrap();
        assert_eq!(back.last_id, 9);
        assert_eq!(back.pin, vec![pin, bare]);
    }

    #[test]
    fn old_files_with_one_reply_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PINS_FILE);
        std::fs::write(
            &path,
            r#"last_id = 3
[[pin]]
id = 2
pos = [1.0, 2.0, 3.0]
normal = [0.0, 1.0, 0.0]
text = "taller"
author = "sam"
status = "done"
created = 4
reply = "raised it"
reply_author = "agent"
image = "worlds/old-name/pins/2.png"
[pin.camera]
position = [5.0, 5.0, 5.0]
yaw_deg = 10.0
pitch_deg = -20.0
fov_deg = 70.0
"#,
        )
        .unwrap();
        let f = read_pins_file(&path, "lvl").unwrap();
        let p = &f.pin[0];
        assert_eq!(
            p.replies,
            vec![PinReply {
                author: "agent".into(),
                text: "raised it".into()
            }]
        );
        assert_eq!((p.reply.as_str(), p.reply_author.as_str()), ("raised it", "agent"));
        assert!(p.tags.is_empty() && p.added_ms == 0);
        // The picture follows the world's folder after a rename.
        assert_eq!(p.image.as_deref(), Some("worlds/lvl/pins/2.png"));
        assert_eq!(f.last_id, 3);
    }

    #[test]
    fn tags_are_checked_and_tidied() {
        assert_eq!(
            check_tags(&["Bug".into(), " bug ".into(), "to-do".into()]).unwrap(),
            ["bug", "to-do"]
        );
        assert!(check_tags(&["two words".into()]).is_err());
        assert!(check_tags(&vec!["a".to_string(); MAX_TAGS + 1]).is_err());
    }
}
