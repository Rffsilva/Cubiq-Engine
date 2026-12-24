//! Replication of a world between editors: the host runs every command,
//! joiners mirror it.
//!
//! A world is its generator settings plus its journal, so a joiner only
//! needs a copy of the project files (see [`Session::snapshot_files`]) and
//! then every new journal entry ([`Session::journal_since`] on the host,
//! [`Session::apply_remote`] on the joiner). Entries carry baked ops, so
//! the joiner never re-runs a brush or a generator decision; it only needs
//! the model blobs that stamps name ([`Session::missing_models`]).
//!
//! A joiner's session is a replica: it refuses local changes with
//! `read_only`, and never writes its journal. Its world can always be
//! rebuilt from a fresh snapshot, which is what a joiner does when the
//! host compacts the journal or switches worlds.

use std::collections::BTreeSet;
use std::path::Path;

use voxel_project::journal::{Entry, Journal};

use super::{Session, op_bounds};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::models;
use crate::ops::{Record, StoredOp};

/// New entries for a joiner.
#[derive(Clone, Debug, Default)]
pub struct JournalTail {
    pub entries: Vec<Entry<Record>>,
    /// The host's journal restarted below the joiner's position (it was
    /// compacted, or another world is open): send a fresh snapshot.
    pub reset: bool,
}

/// Files of a snapshot: path relative to the project root, and bytes.
pub type SnapshotFiles = Vec<(String, Vec<u8>)>;

/// Files of a project a joiner needs, relative to the project root.
const SNAPSHOT_FILES: [&str; 3] = ["voxel.project.toml", "materials.toml", "cameras.toml"];

/// Largest snapshot sent to a joiner.
pub const MAX_SNAPSHOT_BYTES: u64 = 512 << 20;

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

fn read_dir_files(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>, total: &mut u64) -> ApiResult<()> {
    // The names first, then the files on several threads: a project of
    // many small models waits on the disk far more than on any core.
    let mut paths = Vec::new();
    list_files(dir, &mut paths)?;
    let read = crate::par::map(paths.len(), |i| std::fs::read(&paths[i]));
    for (p, b) in paths.iter().zip(read) {
        let b = b.map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
        *total += b.len() as u64;
        if *total > MAX_SNAPSHOT_BYTES {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, "the project is too large to share (512 MB)")
                    .with_hint("compact the world's journal with world_compact"),
            );
        }
        out.push((rel(root, p), b));
    }
    Ok(())
}

/// The files under `dir`, sorted folder by folder.
fn list_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> ApiResult<()> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display()))),
    };
    let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            list_files(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

/// Model hashes named by stamps in these entries.
fn stamp_models(entries: &[Entry<Record>]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for e in entries {
        if let Record::Edit { ops, .. } = &e.record {
            for op in ops {
                if let StoredOp::Stamp { model, .. } = op {
                    out.insert(model.clone());
                }
            }
        }
    }
    out
}

impl Session {
    /// Make this session a replica of `host` (or a normal session again).
    pub fn set_replica(&mut self, host: Option<String>) {
        self.replica = host;
    }

    pub fn replica_host(&self) -> Option<&str> {
        self.replica.as_deref()
    }

    /// The open world's last journal sequence number.
    pub fn journal_seq(&self) -> ApiResult<u64> {
        Ok(self.world()?.history.last_seq())
    }

    /// Journal entries of the open world after `seq` (host side).
    pub fn journal_since(&self, seq: u64) -> ApiResult<JournalTail> {
        let w = self.world()?;
        let last = w.history.last_seq();
        if last < seq {
            return Ok(JournalTail {
                entries: Vec::new(),
                reset: true,
            });
        }
        if last == seq {
            return Ok(JournalTail::default());
        }
        // Usually asked for the last few entries, by every player of a
        // game: those are at hand.
        if w.recent.front().is_some_and(|e| e.seq <= seq + 1) && w.recent.back().is_some_and(|e| e.seq == last) {
            return Ok(JournalTail {
                entries: w.recent.iter().filter(|e| e.seq > seq).cloned().collect(),
                reset: false,
            });
        }
        let (_, entries, _) = Journal::<Record>::open(w.journal.path(), false)?;
        let entries: Vec<_> = entries.into_iter().filter(|e| e.seq > seq).collect();
        // The file and the history agree unless the journal was rewritten
        // under us; a gap means the joiner must start over.
        let reset = entries.first().is_some_and(|e| e.seq != seq + 1);
        Ok(JournalTail { entries, reset })
    }

    /// The files a joiner needs to open the same world: the project
    /// manifest, materials, cameras, the open world's folder (settings and
    /// journal), model blobs, prefabs and other assets, and notes. Paths are relative to the root.
    pub fn snapshot_files(&self) -> ApiResult<(String, SnapshotFiles)> {
        let p = self.project()?;
        let world = self.world()?.name.clone();
        let root = p.root().to_path_buf();
        let mut out = Vec::new();
        let mut total = 0;
        for f in SNAPSHOT_FILES {
            if let Ok(b) = std::fs::read(root.join(f)) {
                total += b.len() as u64;
                out.push((f.to_string(), b));
            }
        }
        read_dir_files(&root, &p.world_dir(&world), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("models"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("prefabs"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("rigs"), &mut out, &mut total)?;
        let people = self.person_list()?.into_iter().map(|n| format!("assets/people/{n}.json"));
        // Smooth models, without the texts they were made from.
        let clay = self.clay_list()?.into_iter().map(|n| format!("assets/clay/{n}.glb"));
        for f in people.chain(clay.filter(|f| root.join(f).is_file())) {
            let b = std::fs::read(root.join(&f)).map_err(|e| ApiError::new(ErrorCode::Io, format!("{f}: {e}")))?;
            total += b.len() as u64;
            out.push((f, b));
        }
        read_dir_files(&root, &root.join("assets").join("sounds"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("effects"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("flares"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("cutscenes"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("ui"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("fonts"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("dialogue"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("quests"), &mut out, &mut total)?;
        read_dir_files(&root, &root.join("assets").join("textures"), &mut out, &mut total)?;
        Ok((world, out))
    }

    /// Stamp models these entries need that this project does not have.
    pub fn missing_models(&self, entries: &[Entry<Record>]) -> ApiResult<Vec<String>> {
        let mut out = Vec::new();
        for h in stamp_models(entries) {
            if self.models.get(&h).is_err() {
                out.push(h);
            }
        }
        Ok(out)
    }

    /// A model blob's bytes (`.vxm`), to send to a joiner.
    pub fn model_blob(&self, hash: &str) -> ApiResult<Vec<u8>> {
        Ok(models::encode(&*self.models.get(hash)?))
    }

    /// Store a blob received from the host. It must decode and match its
    /// hash.
    pub fn store_model_blob(&self, hash: &str, bytes: &[u8]) -> ApiResult<()> {
        let m = models::decode(bytes).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("model {hash}: {e}")))?;
        let (h, _) = self.models.put(m)?;
        if h != hash {
            return Err(ApiError::new(ErrorCode::Corrupt, format!("model {hash} arrived with hash {h}")));
        }
        Ok(())
    }

    /// Fold the host's entries into this replica, in order, without
    /// writing the journal. Each must follow the last one applied.
    pub fn apply_remote(&mut self, entries: &[Entry<Record>]) -> ApiResult<()> {
        if self.replica.is_none() {
            return Err(ApiError::precondition("apply_remote is for joined editors"));
        }
        let missing = self.missing_models(entries)?;
        if !missing.is_empty() {
            return Err(ApiError::new(
                ErrorCode::Corrupt,
                format!("entries name models this copy does not have: {}", missing.join(", ")),
            ));
        }
        for e in entries {
            let w = self.world.as_mut().ok_or_else(|| ApiError::precondition("no world is open"))?;
            let expected = w.history.last_seq() + 1;
            if e.seq != expected {
                return Err(ApiError::new(
                    ErrorCode::Corrupt,
                    format!("entry {} arrived where {expected} was expected", e.seq),
                ));
            }
            // Which groups the entry turns on or off, for the redraw.
            let touched: Vec<u64> = match &e.record {
                Record::Edit { .. } => vec![e.seq],
                Record::Undo { target } | Record::Redo { target } => w.history.groups_switched_by(*target),
                Record::Revert { to } => w.history.groups.iter().filter(|g| g.seq > *to && g.active).map(|g| g.seq).collect(),
                Record::Checkpoint { .. } => Vec::new(),
            };
            w.history.apply(e)?;
            let ops: Vec<StoredOp> = w
                .history
                .groups
                .iter()
                .filter(|g| touched.contains(&g.seq))
                .flat_map(|g| g.ops.iter().cloned())
                .collect();
            self.sync_edits()?;
            let b = op_bounds(&ops, &self.models)?;
            self.changed(e.seq, b, false);
        }
        Ok(())
    }
}

/// Check an author name from the network: the same rule as every command.
pub fn check_author_name(a: &str) -> ApiResult<()> {
    super::check_author(a)
}
