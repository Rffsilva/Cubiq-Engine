//! Notes: pins with a comment, dropped on a place, an area or an entity of
//! a world, so the person and an agent can point at things for each other.
//!
//! Each note is its own file, `notes/<id>.toml`, written atomically, so
//! notes diff and merge cleanly in version control; an attached picture is
//! `notes/<id>.png`. Ids come from a counter in `notes/next_id.toml` and are
//! never reused. Notes are not world edits: they skip the journal and undo,
//! and a change emits [`Event::NotesChanged`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Event, Session, check_author, check_text};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::render::CameraPose;

/// Folder of the notes, relative to the project root.
pub const NOTES_DIR: &str = "notes";
/// Most notes a project may hold.
pub const MAX_NOTES: usize = 10_000;
/// Longest note or reply text, characters.
pub const MAX_NOTE_TEXT: usize = 4000;
/// Most replies on one note.
pub const MAX_REPLIES: usize = 500;
/// Most tags on one note.
pub const MAX_TAGS: usize = 16;
const COUNTER_FILE: &str = "next_id.toml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteStatus {
    /// Still to look at or to fix.
    #[default]
    Open,
    /// Handled.
    Done,
}

/// A box in the world, metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteArea {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl NoteArea {
    pub fn center(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| (self.min[i] + self.max[i]) * 0.5)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reply {
    pub author: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    /// Stable and increasing; never reused after a delete.
    pub id: u32,
    /// World the note belongs to.
    pub world: String,
    pub text: String,
    /// The point it is pinned to, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    /// The box it is about, metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<NoteArea>,
    /// Name of the level entity it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// Where the author was looking when writing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraPose>,
    pub author: String,
    #[serde(default)]
    pub status: NoteStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Reply>,
    /// Attached picture, relative to the project folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// A new note. Without a world it goes to the open world.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct NoteAdd {
    pub text: String,
    #[serde(default)]
    pub world: Option<String>,
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    #[serde(default)]
    pub area: Option<NoteArea>,
    #[serde(default)]
    pub entity: Option<String>,
    #[serde(default)]
    pub camera: Option<CameraPose>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Changes to a note; fields left out stay as they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct NoteUpdate {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub status: Option<NoteStatus>,
    /// Add a reply by the caller.
    #[serde(default)]
    pub reply: Option<String>,
    /// Move the pin.
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    #[serde(default)]
    pub area: Option<NoteArea>,
    #[serde(default)]
    pub entity: Option<String>,
    #[serde(default)]
    pub camera: Option<CameraPose>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Picture, relative to the project folder; "" removes it.
    #[serde(default)]
    pub image: Option<String>,
    /// Remove the pin point, area and entity before applying the above.
    #[serde(default)]
    pub clear_place: bool,
}

/// Which notes to list.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct NoteFilter {
    /// Only this world's notes (None: every world).
    #[serde(default)]
    pub world: Option<String>,
    /// Only open or only done notes (None: both).
    #[serde(default)]
    pub status: Option<NoteStatus>,
    /// Only notes whose place is within `radius` metres of this point.
    #[serde(default)]
    pub near: Option<[f64; 3]>,
    #[serde(default)]
    pub radius: Option<f64>,
    /// Only notes with this tag.
    #[serde(default)]
    pub tag: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Counter {
    next_id: u32,
}

fn io(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Io, e.to_string())
}

fn point(field: &str, v: [f64; 3]) -> ApiResult<[f64; 3]> {
    Ok(crate::ops::finite3_pub(field, v)?.to_array())
}

fn check_area(field: &str, a: &NoteArea) -> ApiResult<()> {
    point(&format!("{field}.min"), a.min)?;
    point(&format!("{field}.max"), a.max)?;
    if (0..3).any(|i| a.min[i] > a.max[i]) {
        return Err(ApiError::invalid(field, "min must not exceed max on any axis"));
    }
    Ok(())
}

fn check_camera(field: &str, c: &CameraPose) -> ApiResult<()> {
    point(&format!("{field}.position"), c.position)?;
    if ![c.yaw_deg, c.pitch_deg, c.fov_deg].iter().all(|v| v.is_finite()) || !(10.0..=150.0).contains(&c.fov_deg) {
        return Err(ApiError::invalid(field, "angles must be finite and fov 10 to 150 degrees"));
    }
    Ok(())
}

fn check_tags(tags: &[String]) -> ApiResult<()> {
    if tags.len() > MAX_TAGS {
        return Err(ApiError::invalid("tags", format!("at most {MAX_TAGS} tags")));
    }
    for t in tags {
        if t.is_empty() || t.len() > 32 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(ApiError::invalid("tags", format!("'{t}': tags are 1 to 32 of a-z, 0-9, '-', '_'")));
        }
    }
    Ok(())
}

fn check_note_text(field: &str, t: &str) -> ApiResult<()> {
    if t.trim().is_empty() {
        return Err(ApiError::invalid(field, "must not be empty"));
    }
    check_text(field, t, MAX_NOTE_TEXT)
}

fn not_found(id: u32) -> ApiError {
    ApiError::new(ErrorCode::NotFound, format!("no note #{id}")).with_hint("note_list shows them")
}

impl Session {
    fn notes_dir(&self) -> ApiResult<PathBuf> {
        Ok(self.project_root()?.join(NOTES_DIR))
    }

    fn note_path(&self, id: u32) -> ApiResult<PathBuf> {
        Ok(self.notes_dir()?.join(format!("{id}.toml")))
    }

    /// Every note of the project, by id. Unreadable files are skipped
    /// with a warning so one bad file does not hide the rest.
    fn notes_all(&self) -> ApiResult<BTreeMap<u32, Note>> {
        let mut out = BTreeMap::new();
        let Ok(rd) = std::fs::read_dir(self.notes_dir()?) else {
            return Ok(out);
        };
        for e in rd.flatten() {
            let p = e.path();
            let Some(id) = p
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".toml"))
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            match std::fs::read_to_string(&p)
                .map_err(io)
                .and_then(|t| toml::from_str::<Note>(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))))
            {
                Ok(mut n) => {
                    n.id = id;
                    out.insert(id, n);
                }
                Err(e) => log::warn!("note {}: {e}", p.display()),
            }
        }
        Ok(out)
    }

    fn note_write(&self, n: &Note) -> ApiResult<()> {
        let dir = self.notes_dir()?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(io)?;
        let text = toml::to_string_pretty(n).map_err(|e| ApiError::internal(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&self.note_path(n.id)?, text.as_bytes()).map_err(io)
    }

    fn note_next_id(&self, all: &BTreeMap<u32, Note>) -> ApiResult<u32> {
        let p = self.notes_dir()?.join(COUNTER_FILE);
        let stored = std::fs::read_to_string(&p)
            .ok()
            .and_then(|t| toml::from_str::<Counter>(&t).ok())
            .map_or(1, |c| c.next_id);
        let after_max = all.keys().next_back().map_or(1, |m| m + 1);
        Ok(stored.max(after_max).max(1))
    }

    /// The point a note is about: its pin, the middle of its area, or its
    /// entity (when the note's world is open and the entity exists).
    pub fn note_point(&self, n: &Note) -> Option<[f64; 3]> {
        if let Some(p) = n.pos {
            return Some(p);
        }
        if let Some(a) = &n.area {
            return Some(a.center());
        }
        let name = n.entity.as_deref()?;
        if self.world_name().ok()? != n.world {
            return None;
        }
        self.entity_list().ok()?.into_iter().find(|e| e.name == name).map(|e| e.pos)
    }

    fn note_check_entity(&self, world: &str, name: &str) -> ApiResult<()> {
        if self.world_name().ok().as_deref() == Some(world) && !self.entity_list()?.iter().any(|e| e.name == name) {
            return Err(
                ApiError::new(ErrorCode::NotFound, format!("no entity named '{name}' in world '{world}'"))
                    .with_field("entity")
                    .with_hint("entity_list shows the names"),
            );
        }
        Ok(())
    }

    fn note_check_image(&self, rel: &str) -> ApiResult<()> {
        let root = self.project_root()?;
        let p = voxel_project::fsutil::resolve_inside(&root, rel).map_err(|e| ApiError::from(e).with_field("image"))?;
        if !p.is_file() {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no file {rel} in the project")).with_field("image"));
        }
        Ok(())
    }

    /// Notes matching `f`, by id.
    pub fn notes_list(&self, f: &NoteFilter) -> ApiResult<Vec<Note>> {
        let near = match f.near {
            Some(p) => Some((point("near", p)?, f.radius.unwrap_or(16.0))),
            None => None,
        };
        if let Some((_, r)) = near
            && !(r.is_finite() && r >= 0.0)
        {
            return Err(ApiError::invalid("radius", "must be a finite number of metres, 0 or more"));
        }
        Ok(self
            .notes_all()?
            .into_values()
            .filter(|n| f.world.as_ref().is_none_or(|w| &n.world == w))
            .filter(|n| f.status.is_none_or(|s| n.status == s))
            .filter(|n| f.tag.as_ref().is_none_or(|t| n.tags.contains(t)))
            .filter(|n| {
                near.is_none_or(|(c, r)| {
                    self.note_point(n)
                        .is_some_and(|p| (0..3).map(|i| (p[i] - c[i]).powi(2)).sum::<f64>() <= r * r)
                })
            })
            .collect())
    }

    pub fn note_get(&self, id: u32) -> ApiResult<Note> {
        self.project()?;
        let p = self.note_path(id)?;
        let t = std::fs::read_to_string(&p).map_err(|_| not_found(id))?;
        let mut n: Note = toml::from_str(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))?;
        n.id = id;
        Ok(n)
    }

    /// Pin a new note. `author` is who wrote it (the person or the agent).
    pub fn note_add(&mut self, author: &str, a: NoteAdd) -> ApiResult<Note> {
        self.writable_root()?;
        check_author(author)?;
        check_note_text("text", &a.text)?;
        let world = match a.world {
            Some(w) => {
                voxel_project::validate_name("world", &w).map_err(|e| ApiError::from(e).with_field("world"))?;
                if !self.project()?.list_worlds()?.iter().any(|n| n == &w) {
                    return Err(ApiError::new(ErrorCode::NotFound, format!("no world '{w}'")).with_field("world"));
                }
                w
            }
            None => self.world_name()?,
        };
        let pos = a.pos.map(|p| point("pos", p)).transpose()?;
        if let Some(ar) = &a.area {
            check_area("area", ar)?;
        }
        if let Some(e) = &a.entity {
            self.note_check_entity(&world, e)?;
        }
        if let Some(c) = &a.camera {
            check_camera("camera", c)?;
        }
        check_tags(&a.tags)?;
        let all = self.notes_all()?;
        if all.len() >= MAX_NOTES {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, format!("a project holds at most {MAX_NOTES} notes"))
                    .with_hint("delete notes that are done with note_delete"),
            );
        }
        let id = self.note_next_id(&all)?;
        let n = Note {
            id,
            world: world.clone(),
            text: a.text,
            pos,
            area: a.area,
            entity: a.entity,
            camera: a.camera,
            author: author.to_string(),
            status: NoteStatus::Open,
            replies: Vec::new(),
            image: None,
            tags: a.tags,
        };
        // The counter first: a crash between the two writes skips an id
        // instead of reusing one.
        let counter = toml::to_string(&Counter { next_id: id + 1 }).map_err(|e| ApiError::internal(e.to_string()))?;
        voxel_project::fsutil::create_dir_all(&self.notes_dir()?).map_err(io)?;
        voxel_project::fsutil::atomic_write(&self.notes_dir()?.join(COUNTER_FILE), counter.as_bytes()).map_err(io)?;
        self.note_write(&n)?;
        self.emit(Event::NotesChanged { world });
        Ok(n)
    }

    /// Change a note: text, status, a reply by `author`, its place,
    /// camera, tags or picture.
    pub fn note_update(&mut self, id: u32, author: &str, u: NoteUpdate) -> ApiResult<Note> {
        self.writable_root()?;
        check_author(author)?;
        let mut n = self.note_get(id)?;
        if let Some(t) = &u.text {
            check_note_text("text", t)?;
        }
        if let Some(r) = &u.reply {
            check_note_text("reply", r)?;
            if n.replies.len() >= MAX_REPLIES {
                return Err(ApiError::new(
                    ErrorCode::LimitExceeded,
                    format!("a note holds at most {MAX_REPLIES} replies"),
                ));
            }
        }
        let pos = u.pos.map(|p| point("pos", p)).transpose()?;
        if let Some(a) = &u.area {
            check_area("area", a)?;
        }
        if let Some(e) = &u.entity {
            self.note_check_entity(&n.world, e)?;
        }
        if let Some(c) = &u.camera {
            check_camera("camera", c)?;
        }
        if let Some(t) = &u.tags {
            check_tags(t)?;
        }
        if let Some(i) = u.image.as_deref().filter(|i| !i.is_empty()) {
            self.note_check_image(i)?;
        }
        if u.clear_place {
            n.pos = None;
            n.area = None;
            n.entity = None;
        }
        if let Some(t) = u.text {
            n.text = t;
        }
        if let Some(s) = u.status {
            n.status = s;
        }
        if let Some(r) = u.reply {
            n.replies.push(Reply {
                author: author.to_string(),
                text: r,
            });
        }
        if pos.is_some() {
            n.pos = pos;
        }
        if u.area.is_some() {
            n.area = u.area;
        }
        if u.entity.is_some() {
            n.entity = u.entity;
        }
        if u.camera.is_some() {
            n.camera = u.camera;
        }
        if let Some(t) = u.tags {
            n.tags = t;
        }
        if let Some(i) = u.image {
            n.image = (!i.is_empty()).then_some(i);
        }
        self.note_write(&n)?;
        self.emit(Event::NotesChanged { world: n.world.clone() });
        Ok(n)
    }

    /// Save a PNG as the note's picture, `notes/<id>.png`, and attach it.
    pub fn note_attach_png(&mut self, id: u32, author: &str, png: &[u8]) -> ApiResult<Note> {
        self.writable_root()?;
        self.note_get(id)?;
        let rel = format!("{NOTES_DIR}/{id}.png");
        voxel_project::fsutil::atomic_write(&self.project_root()?.join(&rel), png).map_err(io)?;
        self.note_update(
            id,
            author,
            NoteUpdate {
                image: Some(rel),
                ..Default::default()
            },
        )
    }

    /// Delete a note, and its picture when it is the note's own
    /// `notes/<id>.png`.
    pub fn note_delete(&mut self, id: u32) -> ApiResult<Note> {
        self.writable_root()?;
        let n = self.note_get(id)?;
        std::fs::remove_file(self.note_path(id)?).map_err(io)?;
        let own = format!("{NOTES_DIR}/{id}.png");
        if n.image.as_deref() == Some(own.as_str()) {
            let _ = std::fs::remove_file(self.project_root()?.join(&own));
        }
        self.emit(Event::NotesChanged { world: n.world.clone() });
        Ok(n)
    }
}
