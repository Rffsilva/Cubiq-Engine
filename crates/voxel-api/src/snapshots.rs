//! Project snapshots: a copy of the whole project (worlds, assets, scripts,
//! notes, tests, settings) under `.voxel/snapshots/<name>/`, to take before
//! risky project-wide work. Restoring one first snapshots the current state
//! as `before-restore-<n>`, so a restore can itself be taken back.
//!
//! `.voxel/` (caches, renders, the trash, other snapshots) and `.git/` are
//! never copied or replaced. A snapshot is built in a temporary folder and
//! renamed into place, so a crash never leaves half a snapshot.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_project::validate_name;

use super::{Event, Session, check_text};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::MAX_LABEL;

/// Snapshots, under `.voxel/`.
pub const SNAPSHOTS_DIR: &str = "snapshots";
const META: &str = "snapshot.json";
const FILES: &str = "files";

fn io(path: &Path, e: std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))
}

/// Top-level folders a snapshot leaves alone.
fn skip_top(rel: &Path) -> bool {
    rel == Path::new(".voxel") || rel == Path::new(".git")
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotInfo {
    pub name: String,
    pub created: String,
    /// Milliseconds since 1970, to order snapshots taken in one second.
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub files: u64,
    pub bytes: u64,
    /// Worlds in the snapshot.
    pub worlds: Vec<String>,
    /// Made by project_restore, not by a person or agent.
    #[serde(default)]
    pub auto: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ProjectRestoreResult {
    pub restored: String,
    /// The state before the restore, saved as this snapshot: restore it to
    /// undo the restore.
    pub backup: String,
    pub files: u64,
    pub worlds: Vec<String>,
    pub open_world: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// Names in `dir`, without `.voxel` and `.git`.
fn top_entries(dir: &Path) -> ApiResult<Vec<std::ffi::OsString>> {
    let rd = std::fs::read_dir(dir).map_err(|e| io(dir, e))?;
    let mut v: Vec<_> = rd.flatten().map(|e| e.file_name()).filter(|n| !skip_top(Path::new(n))).collect();
    v.sort();
    Ok(v)
}

/// Move each named entry from `from` to `to`; on failure move back the
/// ones already moved.
fn move_entries(from: &Path, to: &Path, names: &[std::ffi::OsString]) -> ApiResult<()> {
    for (i, n) in names.iter().enumerate() {
        if let Err(e) = std::fs::rename(from.join(n), to.join(n)) {
            for m in &names[..i] {
                let _ = std::fs::rename(to.join(m), from.join(m));
            }
            return Err(io(&from.join(n), e));
        }
    }
    voxel_project::fsutil::sync_dir(to);
    voxel_project::fsutil::sync_dir(from);
    Ok(())
}

fn worlds_in(files: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(files.join("worlds"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("world.toml").is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| validate_name("world", n).is_ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

impl Session {
    fn snapshots_root(&self) -> ApiResult<PathBuf> {
        Ok(self.project()?.voxel_dir().join(SNAPSHOTS_DIR))
    }

    /// Copy the whole project into `.voxel/snapshots/<name>/`.
    pub fn project_snapshot(&mut self, name: &str, note: Option<&str>) -> ApiResult<SnapshotInfo> {
        self.snapshot_make(name, note, false)
    }

    fn snapshot_make(&mut self, name: &str, note: Option<&str>, auto: bool) -> ApiResult<SnapshotInfo> {
        validate_name("snapshot", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let note = note.map(str::trim).filter(|n| !n.is_empty());
        if let Some(n) = note {
            check_text("note", n, MAX_LABEL)?;
        }
        let root = self.writable_project()?.root().to_path_buf();
        let snaps = self.snapshots_root()?;
        let dir = snaps.join(name);
        if dir.exists() {
            return Err(
                ApiError::new(ErrorCode::AlreadyExists, format!("a snapshot named '{name}' already exists"))
                    .with_field("name")
                    .with_hint("pick another name; project_snapshot_list shows the snapshots"),
            );
        }
        voxel_project::fsutil::create_dir_all(&snaps)?;
        let tmp = snaps.join(format!(".tmp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let res = (|| -> ApiResult<SnapshotInfo> {
            let files = tmp.join(FILES);
            let stats = voxel_project::fsutil::copy_dir(&root, &files, &skip_top)?;
            let info = SnapshotInfo {
                name: name.into(),
                created: voxel_project::project::now_rfc3339(),
                created_ms: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64),
                note: note.map(str::to_string),
                files: stats.files,
                bytes: stats.bytes,
                worlds: worlds_in(&files),
                auto,
            };
            let text = serde_json::to_vec_pretty(&info).map_err(|e| ApiError::internal(e.to_string()))?;
            voxel_project::fsutil::atomic_write(&tmp.join(META), &text)?;
            std::fs::rename(&tmp, &dir).map_err(|e| io(&dir, e))?;
            voxel_project::fsutil::sync_dir(&snaps);
            Ok(info)
        })();
        if res.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        res
    }

    /// Snapshots of the open project, oldest first.
    pub fn project_snapshot_list(&self) -> ApiResult<Vec<SnapshotInfo>> {
        let snaps = self.snapshots_root()?;
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&snaps) else {
            return Ok(out);
        };
        for ent in rd.flatten() {
            let p = ent.path().join(META);
            if !p.is_file() {
                continue;
            }
            match std::fs::read(&p)
                .map_err(|e| e.to_string())
                .and_then(|b| serde_json::from_slice::<SnapshotInfo>(&b).map_err(|e| e.to_string()))
            {
                Ok(i) => out.push(i),
                Err(e) => log::warn!("snapshot {}: {e}", p.display()),
            }
        }
        out.sort_by(|a, b| (&a.created, a.created_ms, &a.name).cmp(&(&b.created, b.created_ms, &b.name)));
        Ok(out)
    }

    /// Put the project back as it was in snapshot `name`. The current state
    /// is first saved as snapshot `before-restore-<n>`. Every file of the
    /// project except `.voxel/` and `.git/` is replaced.
    pub fn project_restore(&mut self, name: &str) -> ApiResult<ProjectRestoreResult> {
        validate_name("snapshot", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let root = self.writable_project()?.root().to_path_buf();
        let snap = self.snapshots_root()?.join(name);
        let files = snap.join(FILES);
        if !snap.join(META).is_file() || !files.is_dir() {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no snapshot named '{name}'"))
                .with_field("name")
                .with_hint("project_snapshot_list shows the snapshots"));
        }
        if !files.join(voxel_project::project::MANIFEST_FILE).is_file() {
            return Err(ApiError::new(
                ErrorCode::Corrupt,
                format!("snapshot '{name}' has no {}", voxel_project::project::MANIFEST_FILE),
            ));
        }
        let mut n = 1;
        let backup = loop {
            let b = format!("before-restore-{n}");
            if !self.snapshots_root()?.join(&b).exists() {
                break b;
            }
            n += 1;
        };
        self.snapshot_make(&backup, Some(&format!("automatic, before restoring '{name}'")), true)?;

        let tmp_root = self.project()?.voxel_dir().join("tmp");
        voxel_project::fsutil::create_dir_all(&tmp_root)?;
        let pid = std::process::id();
        let staging = tmp_root.join(format!("restore-new-{pid}"));
        let old = tmp_root.join(format!("restore-old-{pid}"));
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_dir_all(&old);
        // Everything is copied before anything is touched.
        let stats = voxel_project::fsutil::copy_dir(&files, &staging, &skip_top).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&staging);
        })?;
        voxel_project::fsutil::create_dir_all(&old)?;
        let open = self.world.as_ref().map(|w| w.name.clone());
        // Drop the journal's file handle before its folder moves.
        self.world = None;
        let current = top_entries(&root)?;
        let incoming = top_entries(&staging)?;
        let swap = move_entries(&root, &old, &current).and_then(|()| {
            move_entries(&staging, &root, &incoming).inspect_err(|_| {
                // Put the old project back.
                let _ = move_entries(&old, &root, &current);
            })
        });
        let mut notes = Vec::new();
        if let Err(e) = swap {
            let _ = std::fs::remove_dir_all(&staging);
            if let Some(w) = &open {
                let _ = self.world_open(w);
            }
            return Err(e.with_hint("nothing was changed; the project is as it was"));
        }
        for d in [&old, &staging] {
            if let Err(e) = std::fs::remove_dir_all(d) {
                notes.push(format!("could not tidy {}: {e}", d.display()));
            }
        }
        // Reload what the session keeps from project files.
        self.project.as_mut().expect("open").reload_manifest()?;
        let materials = crate::materials::Materials::load(&root)?;
        self.models = crate::models::ModelStore::new(Some(&root));
        self.set_materials(materials);
        self.emit(Event::ProjectOpened {
            root: root.display().to_string(),
        });
        self.emit(Event::MaterialsChanged);
        let worlds = self.project()?.list_worlds()?;
        let pick = open
            .filter(|w| worlds.contains(w))
            .or_else(|| self.project().ok()?.manifest().default_world.clone())
            .filter(|w| worlds.contains(w))
            .or_else(|| worlds.first().cloned());
        let mut open_world = None;
        if let Some(w) = pick {
            match self.world_open(&w) {
                Ok(_) => open_world = Some(w),
                Err(e) => notes.push(format!("world '{w}' did not open: {e}")),
            }
        }
        Ok(ProjectRestoreResult {
            restored: name.into(),
            backup,
            files: stats.files,
            worlds,
            open_world,
            notes,
        })
    }
}
