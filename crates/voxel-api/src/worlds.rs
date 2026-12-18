//! Safe experiments on worlds: copy a world (whole, or "branch from" a
//! checkpoint), rename it, delete it to the project trash and restore it,
//! list checkpoints with their notes, and compare two points of a world's
//! history.
//!
//! Nothing here deletes for good: a deleted world is moved to
//! `.voxel/trash/<name>-<n>/` with its camera bookmarks, and
//! [`Session::world_restore`] brings it back.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{EditList, union_bounds};
use voxel_project::{Bookmark, Journal, validate_name};

use super::{Cancel, Event, Session, check_author, op_bounds};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::history::History;
use crate::ops::{Record, StoredOp, Vec3m};

/// Deleted worlds, under `.voxel/`.
pub const TRASH_DIR: &str = "trash";
const TRASH_META: &str = "trash.json";
const TRASH_WORLD: &str = "world";
/// Most changed edit batches a diff lists one by one.
const MAX_DIFF_BATCHES: usize = 50;
/// Voxel budget of each side of a diff's voxel count.
const DIFF_VOXELS: u64 = 2_000_000;

fn io(path: &Path, e: std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------------------
// Results

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldCopyResult {
    /// The new world.
    pub name: String,
    pub from: String,
    /// The copy holds the source's journal up to and including this entry.
    pub upto_seq: u64,
    pub entries_copied: u64,
    /// Source entries after `upto_seq`, not in the copy.
    pub entries_left_out: u64,
    /// Files copied besides the journal (world.toml, entities, lighting...).
    pub files_copied: u64,
    pub bookmarks_copied: usize,
    /// True when the copy is now the open world.
    pub opened: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldRenameResult {
    pub from: String,
    pub to: String,
    /// The world was open; it is open again under the new name.
    pub was_open: bool,
    pub bookmarks_moved: usize,
    pub notes_moved: usize,
    pub default_world: Option<String>,
}

/// A deleted world waiting in the trash.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TrashEntry {
    /// Pass to world_restore.
    pub id: String,
    /// The world's name when it was deleted.
    pub world: String,
    pub deleted: String,
    pub by: String,
    pub was_default: bool,
    /// Always true: marks trash entries apart from live worlds.
    pub deleted_world: bool,
}

#[derive(Serialize, Deserialize)]
struct TrashMeta {
    world: String,
    deleted: String,
    by: String,
    was_default: bool,
    #[serde(default)]
    bookmarks: Vec<Bookmark>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldDeleteResult {
    pub name: String,
    /// Where it went: pass this id (or the world's name) to world_restore.
    pub trash_id: String,
    /// The deleted world was open; this world was opened instead (none if
    /// the project has no other world).
    pub opened_instead: Option<String>,
    pub default_world: Option<String>,
    pub hint: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldRestoreResult {
    pub name: String,
    pub trash_id: String,
    pub bookmarks_restored: usize,
    pub opened: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckpointEntry {
    pub name: String,
    pub seq: u64,
    pub author: String,
    pub time: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Edit batches in effect now that came after it: what a revert to it
    /// would turn off.
    pub edits_after: usize,
    /// False when a later checkpoint took the same name (revert uses the
    /// latest one; name this one by its seq).
    pub latest: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckpointList {
    pub world: String,
    /// The newest journal entry ("now").
    pub last_seq: u64,
    /// Oldest first.
    pub checkpoints: Vec<CheckpointEntry>,
}

/// A point in a world's history: a journal entry number, a checkpoint
/// name, or "now".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StatePoint {
    /// The world just after this journal entry.
    Seq(u64),
    /// A checkpoint name, or "now".
    Name(String),
}

impl StatePoint {
    pub fn now() -> Self {
        StatePoint::Name("now".into())
    }
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct DiffSide {
    /// Edit batches.
    pub batches: usize,
    pub ops: usize,
    /// Op kind -> count (fill, carve, paint, replace, stamp).
    pub op_kinds: BTreeMap<String, usize>,
    pub materials: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DiffBox {
    pub min: Vec3m,
    pub max: Vec3m,
}

fn diff_box(b: Option<(DVec3, DVec3)>) -> Option<DiffBox> {
    b.map(|(lo, hi)| DiffBox {
        min: lo.to_array(),
        max: hi.to_array(),
    })
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DiffBatch {
    pub seq: u64,
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub ops: usize,
    /// "added": in effect at `to` but not at `from`; "removed": the other
    /// way round.
    pub change: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<DiffBox>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MaterialDelta {
    pub name: String,
    pub before: u64,
    pub after: u64,
    pub delta: i64,
}

/// Solid voxels inside the changed box, before and after.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct VoxelDelta {
    /// Level sampled: 0 counts real voxels; each level up doubles the cell,
    /// so counts above 0 are estimates in cells of `voxel_size`.
    pub level: i8,
    pub voxel_size: f64,
    pub solid_before: u64,
    pub solid_after: u64,
    pub solid_delta: i64,
    /// Materials whose count changed, largest change first.
    pub materials: Vec<MaterialDelta>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldDiff {
    pub world: String,
    pub from_seq: u64,
    pub to_seq: u64,
    /// What `from` and `to` named ("checkpoint base (entry 4)", "now").
    pub from: String,
    pub to: String,
    /// One line for people.
    pub summary: String,
    /// Edit batches in effect at `to` but not at `from`.
    pub added: DiffSide,
    /// Edit batches in effect at `from` but not at `to`.
    pub removed: DiffSide,
    /// Box (metres) around everything that may differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_box: Option<DiffBox>,
    /// The changed batches, oldest first (at most 50).
    pub batches: Vec<DiffBatch>,
    pub batches_total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voxels: Option<VoxelDelta>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn op_kind(op: &StoredOp) -> &'static str {
    match op {
        StoredOp::Carve { .. } => "carve",
        StoredOp::Fill { .. } => "fill",
        StoredOp::Paint { .. } => "paint",
        StoredOp::Replace { .. } => "replace",
        StoredOp::Stamp { .. } => "stamp",
    }
}

fn op_materials(op: &StoredOp) -> Vec<u16> {
    match op {
        StoredOp::Fill { material, .. } | StoredOp::Paint { material, .. } => vec![*material],
        StoredOp::Replace { from, to, .. } => vec![*from, *to],
        StoredOp::Carve { .. } | StoredOp::Stamp { .. } => Vec::new(),
    }
}

impl Session {
    fn trash_root(&self) -> ApiResult<PathBuf> {
        Ok(self.project()?.voxel_dir().join(TRASH_DIR))
    }

    fn world_exists(&self, name: &str) -> ApiResult<bool> {
        let p = self.project()?;
        Ok(p.world_dir(name).exists())
    }

    fn require_world(&self, field: &str, name: &str) -> ApiResult<()> {
        validate_name("world", name).map_err(|e| ApiError::from(e).with_field(field))?;
        self.project()?.read_world(name).map_err(|e| {
            ApiError::from(e)
                .with_field(field)
                .with_hint("world_list shows the worlds and, under `trash`, deleted ones")
        })?;
        Ok(())
    }

    fn require_free(&self, field: &str, name: &str) -> ApiResult<()> {
        validate_name("world", name).map_err(|e| ApiError::from(e).with_field(field))?;
        if self.world_exists(name)? {
            return Err(
                ApiError::new(ErrorCode::AlreadyExists, format!("a world named '{name}' already exists"))
                    .with_field(field)
                    .with_hint("pick another name, or world_delete the old one first (it goes to the trash)"),
            );
        }
        Ok(())
    }

    /// Move the camera bookmarks of world `from` to `to` (or copy them).
    fn bookmarks_follow(&self, from: &str, to: &str, copy: bool) -> ApiResult<usize> {
        let p = self.writable_project()?;
        let mut c = p.read_cameras()?;
        let mine: Vec<Bookmark> = c.bookmarks.iter().filter(|b| b.world == from).cloned().collect();
        if mine.is_empty() {
            return Ok(0);
        }
        if !copy {
            c.bookmarks.retain(|b| b.world != from);
        }
        c.bookmarks.retain(|b| b.world != to);
        c.bookmarks.extend(mine.iter().cloned().map(|mut b| {
            b.world = to.to_string();
            b
        }));
        c.bookmarks.sort_by(|a, b| (&a.world, &a.name).cmp(&(&b.world, &b.name)));
        p.write_cameras(&c)?;
        Ok(mine.len())
    }

    /// Point the notes of world `from` at `to`.
    fn notes_follow(&mut self, from: &str, to: &str) -> ApiResult<usize> {
        let notes = self.notes_list(&super::notes::NoteFilter {
            world: Some(from.to_string()),
            ..Default::default()
        })?;
        if notes.is_empty() {
            return Ok(0);
        }
        let dir = self.project_root()?.join(super::notes::NOTES_DIR);
        for mut n in notes.iter().cloned() {
            n.world = to.to_string();
            let text = toml::to_string_pretty(&n).map_err(|e| ApiError::internal(e.to_string()))?;
            voxel_project::fsutil::atomic_write(&dir.join(format!("{}.toml", n.id)), text.as_bytes())?;
        }
        self.emit(Event::NotesChanged { world: to.to_string() });
        Ok(notes.len())
    }

    /// Journal entry `seq`, or the latest checkpoint called `name`, in a
    /// world's history.
    fn resolve_upto(h: &History, checkpoint: Option<&str>, seq: Option<u64>) -> ApiResult<Option<u64>> {
        match (checkpoint, seq) {
            (None, None) => Ok(None),
            (Some(_), Some(_)) => Err(ApiError::invalid("checkpoint", "give checkpoint or upto_seq, not both")),
            (Some(c), None) => h.checkpoint(c).map(Some).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("no checkpoint named '{c}'"))
                    .with_field("checkpoint")
                    .with_hint("checkpoint_list shows the checkpoints of the open world")
            }),
            (None, Some(s)) if s <= h.last_seq() => Ok(Some(s)),
            (None, Some(s)) => Err(ApiError::invalid(
                "upto_seq",
                format!("entry {s} does not exist yet (last is {})", h.last_seq()),
            )),
        }
    }

    /// Copy world `from` to a new world `to`: settings, journal, entities,
    /// lighting and every other file of the world (not the compaction
    /// backups under history/), plus its camera bookmarks. With a
    /// checkpoint or `upto_seq`, the copy's journal stops there: a branch
    /// of the world as it was then. Files that are not in the journal
    /// (entities, lighting, scripts) are copied as they are now.
    pub fn world_copy(
        &mut self,
        from: &str,
        to: &str,
        checkpoint: Option<&str>,
        upto_seq: Option<u64>,
        open: bool,
    ) -> ApiResult<WorldCopyResult> {
        self.require_world("from", from)?;
        self.require_free("to", to)?;
        let p = self.writable_project()?;
        let src = p.world_dir(from);
        let dst = p.world_dir(to);
        let (_, entries, _) = Journal::<Record>::open(&p.journal_path(from), false)?;
        let h = History::from_entries(&entries)?;
        let upto = Self::resolve_upto(&h, checkpoint, upto_seq)?;
        let last = h.last_seq();
        let cut = upto.unwrap_or(last);
        let tmp_root = p.voxel_dir().join("tmp");
        voxel_project::fsutil::create_dir_all(&tmp_root)?;
        let tmp = tmp_root.join(format!("copy-{to}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let res = (|| -> ApiResult<u64> {
            let stats = voxel_project::fsutil::copy_dir(&src, &tmp, &|r: &Path| {
                r == Path::new("history")
                    || r == Path::new("journal.jsonl")
                    || r.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })?;
            let mut text = Vec::new();
            for e in entries.iter().filter(|e| e.seq <= cut) {
                serde_json::to_writer(&mut text, e).map_err(|e| ApiError::internal(e.to_string()))?;
                text.push(b'\n');
            }
            voxel_project::fsutil::atomic_write(&tmp.join("journal.jsonl"), &text)?;
            std::fs::rename(&tmp, &dst).map_err(|e| io(&dst, e))?;
            voxel_project::fsutil::sync_dir(dst.parent().unwrap_or(&dst));
            Ok(stats.files)
        })();
        let files = match res {
            Ok(f) => f,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp);
                return Err(e);
            }
        };
        let bookmarks = self.bookmarks_follow(from, to, true)?;
        let mut notes = Vec::new();
        if upto.is_some() {
            notes.push(
                "the journal (voxels) is copied as it was then; entities, lighting and other world files are copied as they are now"
                    .to_string(),
            );
        }
        let opened = if open {
            self.world_open(to)?;
            true
        } else {
            false
        };
        Ok(WorldCopyResult {
            name: to.into(),
            from: from.into(),
            upto_seq: cut,
            entries_copied: entries.iter().filter(|e| e.seq <= cut).count() as u64,
            entries_left_out: entries.iter().filter(|e| e.seq > cut).count() as u64,
            files_copied: files,
            bookmarks_copied: bookmarks,
            opened,
            notes,
        })
    }

    /// Rename a world. Its bookmarks and notes follow, and so does the
    /// default world. If it is open it is reopened under the new name.
    pub fn world_rename(&mut self, from: &str, to: &str) -> ApiResult<WorldRenameResult> {
        self.require_world("from", from)?;
        self.require_free("to", to)?;
        let p = self.writable_project()?;
        let (a, b) = (p.world_dir(from), p.world_dir(to));
        let was_open = self.world.as_ref().is_some_and(|w| w.name == from);
        if was_open {
            // Drop the journal's file handle before the folder moves.
            self.world = None;
        }
        if let Err(e) = std::fs::rename(&a, &b) {
            if was_open {
                self.world_open(from)?;
            }
            return Err(io(&a, e));
        }
        voxel_project::fsutil::sync_dir(b.parent().unwrap_or(&b));
        if self.project()?.manifest().default_world.as_deref() == Some(from) {
            self.project.as_mut().expect("open").set_default_world(Some(to))?;
        }
        let bookmarks_moved = self.bookmarks_follow(from, to, false)?;
        let notes_moved = self.notes_follow(from, to)?;
        if was_open {
            self.world_open(to)?;
        }
        Ok(WorldRenameResult {
            from: from.into(),
            to: to.into(),
            was_open,
            bookmarks_moved,
            notes_moved,
            default_world: self.project()?.manifest().default_world.clone(),
        })
    }

    /// Move a world to the project trash (`.voxel/trash/<name>-<n>/`) with
    /// its bookmarks. Nothing is deleted for good: world_restore brings it
    /// back. If it was open, the default (or first) other world opens.
    pub fn world_delete(&mut self, author: &str, name: &str) -> ApiResult<WorldDeleteResult> {
        check_author(author)?;
        self.require_world("name", name)?;
        let trash = self.trash_root()?;
        voxel_project::fsutil::create_dir_all(&trash)?;
        let mut n = 1;
        let id = loop {
            let id = format!("{name}-{n}");
            if !trash.join(&id).exists() {
                break id;
            }
            n += 1;
        };
        let p = self.writable_project()?;
        let src = p.world_dir(name);
        let was_default = p.manifest().default_world.as_deref() == Some(name);
        let bookmarks: Vec<Bookmark> = p.read_cameras()?.bookmarks.into_iter().filter(|b| b.world == name).collect();
        let dir = trash.join(&id);
        voxel_project::fsutil::create_dir_all(&dir)?;
        let meta = TrashMeta {
            world: name.into(),
            deleted: voxel_project::project::now_rfc3339(),
            by: author.into(),
            was_default,
            bookmarks,
        };
        let text = serde_json::to_vec_pretty(&meta).map_err(|e| ApiError::internal(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&dir.join(TRASH_META), &text)?;
        let was_open = self.world.as_ref().is_some_and(|w| w.name == name);
        if was_open {
            self.world = None;
        }
        if let Err(e) = std::fs::rename(&src, dir.join(TRASH_WORLD)) {
            let _ = std::fs::remove_dir_all(&dir);
            if was_open {
                self.world_open(name)?;
            }
            return Err(io(&src, e));
        }
        voxel_project::fsutil::sync_dir(&dir);
        // The bookmarks live in the trash now.
        let p = self.writable_project()?;
        let mut c = p.read_cameras()?;
        if c.bookmarks.iter().any(|b| b.world == name) {
            c.bookmarks.retain(|b| b.world != name);
            p.write_cameras(&c)?;
        }
        let left = p.list_worlds()?;
        if was_default {
            let next = left.first().cloned();
            self.project.as_mut().expect("open").set_default_world(next.as_deref())?;
        }
        let default_world = self.project()?.manifest().default_world.clone();
        let mut opened_instead = None;
        if was_open {
            match default_world.clone().or_else(|| left.first().cloned()) {
                Some(w) => {
                    self.world_open(&w)?;
                    opened_instead = Some(w);
                }
                None => {
                    // No world left: tell viewers to reload the project.
                    let root = self.project()?.root().display().to_string();
                    self.emit(Event::ProjectOpened { root });
                }
            }
        }
        Ok(WorldDeleteResult {
            name: name.into(),
            trash_id: id.clone(),
            opened_instead,
            default_world,
            hint: format!("world_restore {{\"id\": \"{id}\"}} brings it back"),
        })
    }

    /// Deleted worlds in the trash, newest first.
    pub fn world_trash_list(&self) -> ApiResult<Vec<TrashEntry>> {
        let trash = self.trash_root()?;
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&trash) else {
            return Ok(out);
        };
        for ent in rd.flatten() {
            let id = ent.file_name().to_string_lossy().into_owned();
            let path = ent.path();
            if !path.join(TRASH_WORLD).is_dir() {
                continue;
            }
            match std::fs::read(path.join(TRASH_META))
                .map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<TrashMeta>(&b).map_err(|e| e.to_string()))
            {
                Ok(m) => out.push(TrashEntry {
                    id,
                    world: m.world,
                    deleted: m.deleted,
                    by: m.by,
                    was_default: m.was_default,
                    deleted_world: true,
                }),
                Err(e) => log::warn!("trash entry {}: {e}", path.display()),
            }
        }
        out.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| b.id.cmp(&a.id)));
        Ok(out)
    }

    /// Bring a deleted world back from the trash. `id` is a trash id from
    /// world_list's `trash` or a world name (its latest deletion).
    /// `as_name` restores it under another name.
    pub fn world_restore(&mut self, id: &str, as_name: Option<&str>, open: bool) -> ApiResult<WorldRestoreResult> {
        self.writable_project()?;
        let list = self.world_trash_list()?;
        let entry = list
            .iter()
            .find(|e| e.id == id)
            .or_else(|| list.iter().find(|e| e.world == id))
            .cloned()
            .ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("nothing in the trash called '{id}'"))
                    .with_field("id")
                    .with_hint("world_list shows the trash")
            })?;
        let target = as_name.unwrap_or(&entry.world).to_string();
        self.require_free(if as_name.is_some() { "as" } else { "id" }, &target)
            .map_err(|e| e.with_hint("a world with that name exists: pass `as` with a new name"))?;
        let dir = self.trash_root()?.join(&entry.id);
        let meta: TrashMeta = serde_json::from_slice(&std::fs::read(dir.join(TRASH_META)).map_err(|e| io(&dir, e))?)
            .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", dir.display())))?;
        let p = self.writable_project()?;
        let dst = p.world_dir(&target);
        voxel_project::fsutil::create_dir_all(dst.parent().unwrap_or(&dst))?;
        std::fs::rename(dir.join(TRASH_WORLD), &dst).map_err(|e| io(&dst, e))?;
        voxel_project::fsutil::sync_dir(dst.parent().unwrap_or(&dst));
        let mut notes = Vec::new();
        let mut c = p.read_cameras()?;
        let n_bm = meta.bookmarks.len();
        if n_bm > 0 {
            c.bookmarks.retain(|b| b.world != target);
            c.bookmarks.extend(meta.bookmarks.into_iter().map(|mut b| {
                b.world = target.clone();
                b
            }));
            c.bookmarks.sort_by(|a, b| (&a.world, &a.name).cmp(&(&b.world, &b.name)));
            p.write_cameras(&c)?;
        }
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            notes.push(format!("could not tidy the trash folder {}: {e}", dir.display()));
        }
        if meta.was_default && self.project()?.manifest().default_world.is_none() {
            self.project.as_mut().expect("open").set_default_world(Some(&target))?;
        }
        if target != meta.world {
            let n = self.notes_follow(&meta.world, &target)?;
            if n > 0 {
                notes.push(format!("{n} notes of '{}' now belong to '{target}'", meta.world));
            }
        }
        if open {
            self.world_open(&target)?;
        }
        Ok(WorldRestoreResult {
            name: target,
            trash_id: entry.id,
            bookmarks_restored: n_bm,
            opened: open,
            notes,
        })
    }

    /// Checkpoints of the open world, oldest first, with their notes.
    pub fn checkpoint_list(&self) -> ApiResult<CheckpointList> {
        let w = self.world()?;
        let h = &w.history;
        let checkpoints = h
            .checkpoints
            .iter()
            .map(|(name, seq)| {
                let step = h.steps.iter().find(|s| s.seq == *seq);
                CheckpointEntry {
                    name: name.clone(),
                    seq: *seq,
                    author: step.map(|s| s.author.clone()).unwrap_or_default(),
                    time: step.map(|s| s.time.clone()).unwrap_or_default(),
                    note: h.checkpoint_notes.get(seq).cloned(),
                    edits_after: h.groups.iter().filter(|g| g.active && g.seq > *seq).count(),
                    latest: h.checkpoint(name) == Some(*seq),
                }
            })
            .collect();
        Ok(CheckpointList {
            world: w.name.clone(),
            last_seq: h.last_seq(),
            checkpoints,
        })
    }

    fn resolve_point(h: &History, field: &str, p: &StatePoint) -> ApiResult<(u64, String)> {
        match p {
            StatePoint::Seq(s) if *s <= h.last_seq() => Ok((*s, format!("entry {s}"))),
            StatePoint::Seq(s) => Err(ApiError::invalid(
                field,
                format!("entry {s} does not exist yet (last is {})", h.last_seq()),
            )),
            StatePoint::Name(n) if n == "now" => Ok((h.last_seq(), format!("now (entry {})", h.last_seq()))),
            StatePoint::Name(n) => h.checkpoint(n).map(|s| (s, format!("checkpoint {n} (entry {s})"))).ok_or_else(|| {
                ApiError::new(ErrorCode::NotFound, format!("no checkpoint named '{n}'"))
                    .with_field(field)
                    .with_hint("give a checkpoint name from checkpoint_list, a journal entry number, or \"now\"")
            }),
        }
    }

    /// What differs in the open world between two points of its history
    /// (journal entries, checkpoints or now): the edit batches in effect at
    /// one and not the other, their op kinds, materials and box, and (with
    /// `voxels`) solid voxel counts per material in that box.
    pub fn world_diff(&self, from: &StatePoint, to: &StatePoint, voxels: bool, cancel: &Cancel) -> ApiResult<WorldDiff> {
        let w = self.world()?;
        let h = &w.history;
        let last = h.last_seq();
        let (from_seq, from_desc) = Self::resolve_point(h, "from", from)?;
        let (to_seq, to_desc) = Self::resolve_point(h, "to", to)?;
        let entries = if from_seq != last || to_seq != last {
            let p = self.project()?;
            Journal::<Record>::open(&p.journal_path(&w.name), false)?.1
        } else {
            Vec::new()
        };
        let active_at = |seq: u64| -> ApiResult<HashSet<u64>> {
            if seq == last {
                return Ok(h.groups.iter().filter(|g| g.active).map(|g| g.seq).collect());
            }
            let n = entries.iter().take_while(|e| e.seq <= seq).count();
            let past = History::from_entries(&entries[..n])?;
            Ok(past.groups.iter().filter(|g| g.active).map(|g| g.seq).collect())
        };
        let a = active_at(from_seq)?;
        let b = active_at(to_seq)?;
        let mut sides = [DiffSide::default(), DiffSide::default()];
        let mut mats: [BTreeSet<u16>; 2] = Default::default();
        let mut batches = Vec::new();
        let mut boxes = Vec::new();
        let mut total = 0;
        for g in &h.groups {
            let side = match (a.contains(&g.seq), b.contains(&g.seq)) {
                (false, true) => 0,
                (true, false) => 1,
                _ => continue,
            };
            cancel.check()?;
            total += 1;
            let s = &mut sides[side];
            s.batches += 1;
            s.ops += g.ops.len();
            for op in &g.ops {
                *s.op_kinds.entry(op_kind(op).to_string()).or_default() += 1;
                mats[side].extend(op_materials(op));
            }
            let bb = op_bounds(&g.ops, &self.models)?;
            boxes.push(bb);
            if batches.len() < MAX_DIFF_BATCHES {
                batches.push(DiffBatch {
                    seq: g.seq,
                    author: g.author.clone(),
                    label: g.label.clone(),
                    ops: g.ops.len(),
                    change: if side == 0 { "added" } else { "removed" }.into(),
                    bounds: diff_box(bb),
                });
            }
        }
        for (s, m) in sides.iter_mut().zip(&mats) {
            s.materials = m.iter().map(|id| self.materials.label(*id)).collect();
        }
        let changed = union_bounds(boxes.into_iter().flatten());
        let mut notes = Vec::new();
        let delta = match (voxels, changed) {
            (true, Some((lo, hi))) => {
                let pad = DVec3::splat(crate::limits::VOXEL);
                let (lo, hi) = (lo - pad, hi + pad);
                let source_at = |seq: u64, set: &HashSet<u64>| -> ApiResult<Arc<dyn voxel_gen::ChunkSource>> {
                    if seq == last {
                        return Ok(w.source.clone());
                    }
                    let mut list = Vec::new();
                    for g in h.groups.iter().filter(|g| set.contains(&g.seq)) {
                        for op in &g.ops {
                            list.push(op.to_edit(&self.models)?);
                        }
                    }
                    let edits = Arc::new(EditList::default());
                    edits.set_all(list);
                    self.compact_source(edits)
                };
                let stop = || cancel.is_cancelled();
                let count = |seq, set| -> ApiResult<crate::query::RegionStats> {
                    crate::query::region_stats_within(source_at(seq, set)?, lo, hi, DIFF_VOXELS, &stop)
                };
                match count(from_seq, &a).and_then(|x| count(to_seq, &b).map(|y| (x, y))) {
                    Ok((x, y)) => {
                        let mut per: BTreeMap<u16, (u64, u64)> = BTreeMap::new();
                        for m in &x.materials {
                            per.entry(m.material).or_default().0 = m.voxels;
                        }
                        for m in &y.materials {
                            per.entry(m.material).or_default().1 = m.voxels;
                        }
                        let mut materials: Vec<MaterialDelta> = per
                            .into_iter()
                            .filter(|(_, (p, q))| p != q)
                            .map(|(id, (p, q))| MaterialDelta {
                                name: self.materials.label(id),
                                before: p,
                                after: q,
                                delta: q as i64 - p as i64,
                            })
                            .collect();
                        materials.sort_by_key(|m| std::cmp::Reverse(m.delta.unsigned_abs()));
                        materials.truncate(16);
                        let sb: u64 = x.materials.iter().map(|m| m.voxels).sum();
                        let sa: u64 = y.materials.iter().map(|m| m.voxels).sum();
                        Some(VoxelDelta {
                            level: y.level,
                            voxel_size: y.voxel_size,
                            solid_before: sb,
                            solid_after: sa,
                            solid_delta: sa as i64 - sb as i64,
                            materials,
                        })
                    }
                    Err(e) if e.code == ErrorCode::Cancelled => return Err(e),
                    Err(e) => {
                        notes.push(format!("voxels not counted: {}", e.message));
                        None
                    }
                }
            }
            _ => None,
        };
        cancel.check()?;
        let side_text = |s: &DiffSide| {
            let kinds: Vec<String> = s.op_kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
            let mut t = format!("{} batches ({} ops: {})", s.batches, s.ops, kinds.join(", "));
            if !s.materials.is_empty() {
                t.push_str(&format!("; materials {}", s.materials.join(", ")));
            }
            t
        };
        let mut summary = format!("from {from_desc} to {to_desc}: ");
        if total == 0 {
            summary.push_str("no difference in voxel edits");
        } else {
            let mut parts = Vec::new();
            if sides[0].batches > 0 {
                parts.push(format!("added {}", side_text(&sides[0])));
            }
            if sides[1].batches > 0 {
                parts.push(format!("removed {}", side_text(&sides[1])));
            }
            summary.push_str(&parts.join("; "));
            if let Some(d) = &delta {
                summary.push_str(&format!("; solid voxels {:+}", d.solid_delta));
            }
        }
        notes.push("entities, lighting and scripts are files, not journal entries: they are not compared".into());
        Ok(WorldDiff {
            world: w.name.clone(),
            from_seq,
            to_seq,
            from: from_desc,
            to: to_desc,
            summary,
            added: std::mem::take(&mut sides[0]),
            removed: std::mem::take(&mut sides[1]),
            changed_box: diff_box(changed),
            batches,
            batches_total: total,
            voxels: delta,
            notes,
        })
    }
}
