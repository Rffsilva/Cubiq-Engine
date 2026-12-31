//! The session: one open project, one open world, and every command.
//!
//! A session is used from one thread (see [`crate::handle`]), so commands
//! never interleave. Each change is written to the world's journal before
//! it is applied, so what the session shows is always what a reopen would
//! rebuild from disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{ChunkSource, EditList, Generator, union_bounds};
use voxel_project::journal::Entry;
use voxel_project::{Journal, Project, WorldConfig, validate_name};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::generators;
use crate::history::History;

#[path = "act.rs"]
pub mod act;
#[path = "breaking.rs"]
pub mod breaking;
#[path = "clay.rs"]
pub mod clay;
#[path = "clipping.rs"]
pub mod clipping;
#[path = "collapse.rs"]
pub mod collapse;
#[path = "cutscenes.rs"]
pub mod cutscenes;
#[path = "describe.rs"]
pub mod describe;
#[path = "destruction.rs"]
pub mod destruction;
#[path = "dialogue.rs"]
pub mod dialogue;
#[path = "digest.rs"]
pub mod digest;
#[path = "dist.rs"]
pub mod dist;
#[path = "effects.rs"]
pub mod effects;
#[path = "entities.rs"]
pub mod entities;
#[path = "figures.rs"]
pub mod figures;
#[path = "flares.rs"]
pub mod flares;
#[path = "library.rs"]
pub mod library;
#[path = "lighting.rs"]
pub mod lighting;
#[path = "motions.rs"]
pub mod motions;
#[path = "overview.rs"]
pub mod overview;
#[path = "person_files.rs"]
pub mod person_files;
#[path = "pins.rs"]
pub mod pins;
#[path = "places.rs"]
pub mod places;
#[path = "playsave.rs"]
pub mod playsave;
#[path = "quests.rs"]
pub mod quests;
#[path = "replica.rs"]
pub mod replica;
#[path = "reviews.rs"]
pub mod reviews;
#[path = "rigs.rs"]
pub mod rigs;
#[path = "scene.rs"]
pub mod scene;
#[path = "screens.rs"]
pub mod screens;
#[path = "scripts.rs"]
pub mod scripts;
#[path = "snapshots.rs"]
pub mod snapshots;
#[path = "sound_pack.rs"]
pub mod sound_pack;
#[path = "sound_takes.rs"]
pub mod sound_takes;
#[path = "sounds.rs"]
pub mod sounds;
#[path = "team.rs"]
pub mod team;
#[path = "templates.rs"]
pub mod templates;
#[path = "workshop.rs"]
pub mod workshop;
#[path = "worlds.rs"]
pub mod worlds;
use crate::limits::*;
use crate::models::ModelStore;
use crate::ops::{EditOp, Record, StoredOp, Vec3m};
use crate::query::{RayHit, RegionStats, Sampler};

pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Lets a long command stop early: set by the caller, polled by the work.
#[derive(Clone, Debug, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    deadline: Option<Instant>,
}

impl Cancel {
    pub fn new(timeout: Option<Duration>) -> Self {
        Self {
            flag: Arc::default(),
            deadline: timeout.map(|t| Instant::now() + t),
        }
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire) || self.deadline.is_some_and(|d| Instant::now() > d)
    }

    pub fn check(&self) -> ApiResult<()> {
        if self.flag.load(Ordering::Acquire) {
            return Err(ApiError::new(ErrorCode::Cancelled, "cancelled by the caller"));
        }
        if self.deadline.is_some_and(|d| Instant::now() > d) {
            return Err(
                ApiError::new(ErrorCode::Timeout, "the command ran out of time").with_hint("use a smaller region or fewer items per call")
            );
        }
        Ok(())
    }
}

/// Something other clients (the viewer, later the network) need to know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    ProjectOpened {
        root: String,
    },
    ProjectClosed,
    WorldOpened {
        world: String,
    },
    /// Voxels inside `[min, max]` (metres) may have changed.
    WorldChanged {
        world: String,
        seq: u64,
        min: Vec3m,
        max: Vec3m,
        /// The change only added or recoloured material (nothing was
        /// removed), so it cannot have cut a piece loose.
        #[serde(default)]
        adds_only: bool,
    },
    /// The project's material table changed: colours, not voxels. Upload
    /// [`crate::render::WorldRef::palette`] (or `Session::palette`) again.
    MaterialsChanged,
    /// The world's level entities changed (see `entity_list`).
    EntitiesChanged {
        world: String,
    },
    /// The world's light settings changed (see `Session::lighting`).
    LightingChanged {
        world: String,
    },
    /// The world's pins changed (see `pin_list`). Not a world edit:
    /// nothing to redraw except pin markers and the Pins tab.
    PinsChanged {
        world: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct SessionConfig {
    /// Projects are created and opened inside this folder; relative paths
    /// resolve against it. Without it, paths must be absolute.
    pub projects_root: Option<PathBuf>,
}

struct OpenWorld {
    name: String,
    config: WorldConfig,
    generator: Generator,
    edits: Arc<EditList>,
    source: Arc<dyn ChunkSource>,
    journal: Journal<Record>,
    history: History,
    /// The newest entries this session wrote, so that games can pass them
    /// on without reading the journal back (see `journal_since`).
    recent: std::collections::VecDeque<Entry<Record>>,
    /// In a game: how many ops there may be before the ones written over
    /// are dropped (see [`Session::drop_covered`]).
    fold_at: usize,
    /// Ground heights already found, for games that ask about the same
    /// places again and again (see [`Session::ground_height`]).
    ground: std::sync::Mutex<GroundCache>,
}

/// Ground heights already found in a world; all forgotten when the
/// world's edits change. (Keeping the voxels read on the way down for the
/// next place was measured slower than reading afresh.)
#[derive(Default)]
struct GroundCache {
    /// [`EditList::version`] they were found at.
    version: u64,
    found: HashMap<[u64; 2], GroundSample>,
}

/// Most places a [`GroundCache`] keeps before it starts again.
const GROUND_CACHE: usize = 1 << 16;

/// The first [`OpenWorld::fold_at`].
const FOLD_AT: usize = 20_000;

/// Entries kept in [`OpenWorld::recent`].
const RECENT_ENTRIES: usize = 512;

pub struct Session {
    config: SessionConfig,
    project: Option<Project>,
    world: Option<OpenWorld>,
    listeners: Vec<Sender<Event>>,
    pub(crate) models: ModelStore,
    /// Smooth people already read, so a game can look one up every frame.
    pub(crate) people: person_files::PersonCache,
    /// Project rigs already read, so a game can look one up every tick.
    pub(crate) rigs: rigs::RigCache,
    /// Rigs with the bodies and faces of others.
    pub(crate) dressed: rigs::DressedCache,
    /// Rigs as games play them, with swimming lent to those without.
    pub(crate) swimmers: rigs::SwimCache,
    /// Effects written in Flare already read, so a game can start one at once.
    pub(crate) flares: flares::FlareCache,
    materials: crate::materials::Materials,
    /// GPU material table for renderers, rebuilt when materials change.
    palette: Arc<voxel_core::materials::Palette>,
    /// Set on a joined editor: the host it mirrors. Local changes are
    /// refused; they go through the host (see replica.rs).
    replica: Option<String>,
    /// Where a game copy finds the models and prefabs it does not hold
    /// itself (see [`Session::set_library`]).
    pub(crate) library: Option<PathBuf>,
    /// World changes are forced to the disk one by one (see [`Session::set_durable`]).
    durable: bool,
    /// Who the current command acts for (set per call by the MCP server):
    /// entity and script changes are checked against team claims with it.
    actor: String,
}

// ---------------------------------------------------------------------------
// Results

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EngineInfo {
    pub engine_version: String,
    /// Every project and world file format this engine writes.
    pub formats: Formats,
    pub limits: Limits,
    pub coordinates: String,
    pub generators: Vec<String>,
    pub materials: usize,
    pub project_open: Option<String>,
    pub world_open: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Formats {
    pub manifest: u32,
    pub world: u32,
    pub cameras: u32,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ProjectInfo {
    pub name: String,
    pub description: String,
    pub root: String,
    /// False when another process holds the project; changes are refused.
    pub writable: bool,
    pub worlds: Vec<String>,
    pub default_world: Option<String>,
    /// How its models are shown (`project_look`).
    pub look: voxel_project::Look,
    pub open_world: Option<String>,
    pub created: String,
    pub engine_version_on_disk: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ValidationReport {
    pub ok: bool,
    pub issues: Vec<ValidationIssue>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldSummary {
    pub name: String,
    pub generator: String,
    pub seed: u32,
    pub description: String,
    pub is_default: bool,
    pub is_open: bool,
    /// A model workshop (see workshop_open), not a level.
    pub workshop: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldInfo {
    pub name: String,
    pub generator: String,
    pub params: serde_json::Value,
    pub seed: u32,
    pub description: String,
    /// A good place to put a camera or a player, metres.
    pub spawn_point: Vec3m,
    /// Edit ops currently in effect.
    pub active_ops: usize,
    /// Journal entries written so far.
    pub journal_entries: u64,
    pub checkpoints: Vec<CheckpointInfo>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub writable: bool,
    /// Games keep the changes players and scripts make to this world
    /// between sessions (set with world_settings).
    pub save_world: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CheckpointInfo {
    pub name: String,
    pub seq: u64,
    /// What the checkpoint holds, as written when it was saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EditResult {
    /// Journal entry of this batch: name it in `revert`.
    pub seq: u64,
    pub ops_applied: usize,
    /// Box (metres) of everything the batch may have changed.
    pub changed_min: Vec3m,
    pub changed_max: Vec3m,
    pub active_ops_in_world: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct UndoResult {
    /// Journal entry of the undo or redo itself.
    pub seq: u64,
    /// The edit entry that was turned off or back on.
    pub target: u64,
    pub label: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct HistoryItem {
    pub seq: u64,
    pub author: String,
    pub time: String,
    pub label: Option<String>,
    pub ops: usize,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct HistoryPage {
    /// Newest first.
    pub items: Vec<HistoryItem>,
    pub total: usize,
    pub checkpoints: Vec<CheckpointInfo>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RevertResult {
    pub seq: u64,
    pub reverted_to: u64,
    pub entries_turned_off: usize,
    /// How to take the revert back.
    pub undo_hint: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct VoxelSample {
    pub point: Vec3m,
    pub material: u16,
    pub material_name: String,
    /// False for air and for liquids (water).
    pub solid: bool,
    /// True for a liquid: drawn, but nothing collides with it.
    pub liquid: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GroundSample {
    pub x: f64,
    pub z: f64,
    /// Top of the highest solid voxel under the probe, or null if none
    /// within 1 km below the start height. Tree tops are not ground: where
    /// the probe meets leaves first, this is the ground under the tree
    /// (down through the leaves and the trunk under them).
    pub height: Option<f64>,
    pub material_name: Option<String>,
    /// Height of the water surface when the ground here is under water
    /// (or another liquid): the ground height is the bed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub water: Option<f64>,
    /// Top of the tree over this point (its leaves or trunk), when the
    /// ground here is under a tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canopy: Option<f64>,
    /// The biome here, for worlds that have them (layered, blocks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biome: Option<String>,
}

/// Leaves: a probe for the ground that meets them first goes on down
/// through the tree ([`Session::ground_height`]).
pub fn is_leaves(m: u16) -> bool {
    use voxel_core::materials::id;
    matches!(m, id::LEAVES | id::LEAVES_DARK)
}

/// Leaves and bark: what a tree is made of.
fn is_tree_material(m: u16) -> bool {
    is_leaves(m) || m == voxel_core::materials::id::BARK
}

// ---------------------------------------------------------------------------

fn check_text(field: &str, s: &str, max: usize) -> ApiResult<()> {
    if s.chars().count() > max {
        return Err(ApiError::invalid(field, format!("longer than {max} characters")));
    }
    if s.chars().any(|c| c.is_control() && c != '\n') {
        return Err(ApiError::invalid(field, "contains control characters"));
    }
    Ok(())
}

/// Author of a compacted world's base entry. Nobody else may use it, so
/// nobody's undo can switch the base off.
pub const COMPACT_AUTHOR: &str = "(compacted)";

fn check_author(a: &str) -> ApiResult<()> {
    if a.is_empty() || a.len() > 128 || a.chars().any(char::is_control) {
        return Err(ApiError::invalid("author", "must be 1 to 128 printable characters"));
    }
    if a == COMPACT_AUTHOR {
        return Err(ApiError::invalid("author", format!("'{COMPACT_AUTHOR}' is reserved")));
    }
    Ok(())
}

fn op_bounds(ops: &[StoredOp], models: &ModelStore) -> ApiResult<Option<(DVec3, DVec3)>> {
    let mut b = Vec::with_capacity(ops.len());
    for op in ops {
        b.push(op.to_edit(models)?.shape.bounds());
    }
    Ok(union_bounds(b))
}

impl Session {
    pub fn new(config: SessionConfig) -> Self {
        Self {
            config,
            project: None,
            world: None,
            listeners: Vec::new(),
            models: ModelStore::default(),
            people: Default::default(),
            rigs: Default::default(),
            dressed: Default::default(),
            swimmers: Default::default(),
            flares: Default::default(),
            materials: Default::default(),
            palette: Arc::new(voxel_core::materials::Palette::new(voxel_core::materials::table())),
            replica: None,
            durable: true,
            library: None,
            actor: String::new(),
        }
    }

    pub fn subscribe(&mut self, tx: Sender<Event>) {
        self.listeners.push(tx);
    }

    fn emit(&mut self, e: Event) {
        self.listeners.retain(|l| l.send(e.clone()).is_ok());
    }

    pub(crate) fn resolve_root(&self, path: &str) -> ApiResult<PathBuf> {
        if path.trim().is_empty() {
            return Err(ApiError::invalid("path", "must not be empty"));
        }
        let p = Path::new(path);
        if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(ApiError::invalid("path", "must not contain '..'"));
        }
        match &self.config.projects_root {
            Some(base) => {
                let full = if p.is_absolute() { p.to_path_buf() } else { base.join(p) };
                // Compare without symlinks or `..`: normalise what exists.
                let base_real = std::fs::canonicalize(base)
                    .map_err(|e| ApiError::new(ErrorCode::Io, format!("projects folder {}: {e}", base.display())))?;
                let mut probe = full.clone();
                let mut tail = Vec::new();
                while !probe.exists() {
                    let Some(name) = probe.file_name() else { break };
                    tail.push(name.to_os_string());
                    probe.pop();
                }
                let mut real = std::fs::canonicalize(&probe).unwrap_or(probe);
                for t in tail.iter().rev() {
                    real.push(t);
                }
                if !real.starts_with(&base_real) {
                    return Err(
                        ApiError::invalid("path", format!("must be inside the projects folder {}", base_real.display()))
                            .with_hint("pass a folder name such as 'my-game'"),
                    );
                }
                Ok(real)
            }
            None if p.is_absolute() => Ok(p.to_path_buf()),
            None => Err(ApiError::invalid(
                "path",
                "must be an absolute path (this server has no projects folder set)",
            )),
        }
    }

    pub(crate) fn project(&self) -> ApiResult<&Project> {
        self.project
            .as_ref()
            .ok_or_else(|| ApiError::precondition("no project is open").with_hint("call project_open or project_create first"))
    }

    /// Refuses when the project may not be changed (read-only or joined).
    pub(crate) fn writable_root(&self) -> ApiResult<()> {
        self.writable_project().map(|_| ())
    }

    pub(crate) fn writable_project(&self) -> ApiResult<&Project> {
        let p = self.project()?;
        if let Some(host) = &self.replica {
            return Err(ApiError::new(
                ErrorCode::ReadOnly,
                format!("this editor is joined to {host}; its world is a copy kept in sync by the host"),
            )
            .with_hint("make changes in the editor window (they go through the host), or connect agents to the host's MCP server"));
        }
        if !p.writable() {
            return Err(ApiError::new(
                ErrorCode::ReadOnly,
                "the project is open read-only because another process is writing it",
            )
            .with_hint("close the other session (another MCP server or viewer), then project_open again"));
        }
        Ok(p)
    }

    fn world(&self) -> ApiResult<&OpenWorld> {
        self.world
            .as_ref()
            .ok_or_else(|| ApiError::precondition("no world is open").with_hint("call world_open or world_create first"))
    }

    // ------------------------------------------------------------- engine

    pub fn engine_info(&self) -> EngineInfo {
        EngineInfo {
            engine_version: ENGINE_VERSION.into(),
            formats: Formats {
                manifest: voxel_project::project::MANIFEST_FORMAT,
                world: voxel_project::project::WORLD_FORMAT,
                cameras: voxel_project::project::CAMERAS_FORMAT,
            },
            limits: limits(),
            coordinates: "metres; right-handed, y up; ground level is usually near y = 0; one voxel is 0.0625 m".into(),
            generators: generators::list().into_iter().map(|g| g.id).collect(),
            materials: self.materials.list().len(),
            project_open: self.project.as_ref().map(|p| p.root().display().to_string()),
            world_open: self.world.as_ref().map(|w| w.name.clone()),
        }
    }

    // ------------------------------------------------------------- project

    pub fn project_create(&mut self, path: &str, name: Option<&str>, description: &str) -> ApiResult<ProjectInfo> {
        check_text("description", description, MAX_DESCRIPTION)?;
        let root = self.resolve_root(path)?;
        let name = match name {
            Some(n) => n.to_string(),
            None => root
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default(),
        };
        validate_name("project", &name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let project = Project::create(&root, &name, description, ENGINE_VERSION).map_err(|e| ApiError::from(e).with_field("path"))?;
        let materials = crate::materials::Materials::load(project.root())?;
        self.close();
        self.project = Some(project);
        self.models = ModelStore::new(self.project.as_ref().map(|p| p.root())).with_library(self.library.clone());
        self.set_materials(materials);
        let root = self.project()?.root().display().to_string();
        self.emit(Event::ProjectOpened { root });
        self.project_info()
    }

    /// Open a project. If another process holds it, open read-only.
    pub fn project_open(&mut self, path: &str) -> ApiResult<ProjectInfo> {
        let root = self.resolve_root(path)?;
        let mut notes = Vec::new();
        let project = match Project::open(&root, true) {
            Ok(p) => p,
            Err(e) if e.kind == voxel_project::ProjectErrorKind::Locked => {
                notes.push(format!("opened read-only: {}", e.message));
                Project::open(&root, false)?
            }
            Err(e) => return Err(ApiError::from(e).with_field("path")),
        };
        let materials = crate::materials::Materials::load(project.root())?;
        self.close();
        self.project = Some(project);
        self.models = ModelStore::new(self.project.as_ref().map(|p| p.root())).with_library(self.library.clone());
        self.set_materials(materials);
        let root = self.project()?.root().display().to_string();
        self.emit(Event::ProjectOpened { root });
        if let Some(w) = self.project()?.manifest().default_world.clone() {
            match self.world_open(&w) {
                Ok(i) => notes.extend(i.notes),
                Err(e) => notes.push(format!("default world '{w}' did not open: {e}")),
            }
        }
        let mut info = self.project_info()?;
        info.notes.splice(0..0, notes);
        Ok(info)
    }

    pub fn close(&mut self) {
        let had = self.project.is_some();
        self.world = None;
        self.project = None;
        self.models = ModelStore::default();
        self.set_materials(Default::default());
        if had {
            self.emit(Event::ProjectClosed);
        }
    }

    pub fn project_info(&self) -> ApiResult<ProjectInfo> {
        let p = self.project()?;
        let m = p.manifest();
        Ok(ProjectInfo {
            name: m.name.clone(),
            description: m.description.clone(),
            root: p.root().display().to_string(),
            writable: p.writable() && self.replica.is_none(),
            worlds: p.list_worlds()?,
            default_world: m.default_world.clone(),
            look: m.look,
            open_world: self.world.as_ref().map(|w| w.name.clone()),
            created: m.created.clone(),
            engine_version_on_disk: m.engine.clone(),
            notes: self.materials().nearly_full().into_iter().collect(),
        })
    }

    pub fn project_validate(&self) -> ApiResult<ValidationReport> {
        let p = self.project()?;
        let mut issues: Vec<ValidationIssue> = p
            .validate()
            .into_iter()
            .map(|i| ValidationIssue {
                path: i.path,
                message: i.message,
            })
            .collect();
        // Every journal must parse and replay.
        for w in p.list_worlds()? {
            let path = p.journal_path(&w);
            let rel = format!("worlds/{w}/journal.jsonl");
            match Journal::<Record>::open(&path, false) {
                Ok((_, entries, report)) => {
                    if report.truncated_bytes > 0 {
                        issues.push(ValidationIssue {
                            path: rel.clone(),
                            message: format!(
                                "ends with {} bytes of an unfinished entry (dropped on next open)",
                                report.truncated_bytes
                            ),
                        });
                    }
                    match History::from_entries(&entries) {
                        Ok(h) => {
                            for op in h.active_ops() {
                                if let Err(e) = op.to_edit(&self.models) {
                                    issues.push(ValidationIssue {
                                        path: rel.clone(),
                                        message: e.message,
                                    });
                                    break;
                                }
                            }
                        }
                        Err(e) => issues.push(ValidationIssue {
                            path: rel,
                            message: e.message,
                        }),
                    }
                }
                Err(e) => issues.push(ValidationIssue {
                    path: rel,
                    message: e.message,
                }),
            }
            if let Ok(cfg) = p.read_world(&w)
                && let Err(e) = self.build_generator(&cfg.generator, &serde_json::to_value(&cfg.params).unwrap_or_default())
            {
                issues.push(ValidationIssue {
                    path: format!("worlds/{w}/world.toml"),
                    message: e.to_string(),
                });
            }
        }
        Ok(ValidationReport {
            ok: issues.is_empty(),
            issues,
        })
    }

    // ------------------------------------------------------------- worlds

    pub fn world_create(
        &mut self,
        name: &str,
        generator: &str,
        params: &serde_json::Value,
        seed: u32,
        description: &str,
        make_default: bool,
    ) -> ApiResult<WorldInfo> {
        check_text("description", description, MAX_DESCRIPTION)?;
        validate_name("world", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let (_, saved) = self.build_generator(generator, params)?;
        let p = self.writable_project()?;
        let table: toml::Table = toml::Table::try_from(&saved).map_err(|e| ApiError::internal(format!("params to TOML: {e}")))?;
        let cfg = WorldConfig {
            format: voxel_project::project::WORLD_FORMAT,
            generator: generator.into(),
            seed,
            params: table,
            description: description.into(),
            save_world: false,
        };
        p.create_world(name, &cfg).map_err(|e| ApiError::from(e).with_field("name"))?;
        let first = p.manifest().default_world.is_none();
        if make_default || first {
            self.project.as_mut().unwrap().set_default_world(Some(name))?;
        }
        self.world_open(name)
    }

    pub fn world_list(&self) -> ApiResult<Vec<WorldSummary>> {
        let p = self.project()?;
        let default = p.manifest().default_world.clone();
        let open = self.world.as_ref().map(|w| w.name.clone());
        let mut out = Vec::new();
        for w in p.list_worlds()? {
            let cfg = p.read_world(&w)?;
            let workshop = p.world_dir(&w).join(workshop::WORKSHOP_FILE).exists();
            out.push(WorldSummary {
                workshop,
                is_default: default.as_deref() == Some(&w),
                is_open: open.as_deref() == Some(&w),
                name: w,
                generator: cfg.generator,
                seed: cfg.seed,
                description: cfg.description,
            });
        }
        Ok(out)
    }

    pub fn world_open(&mut self, name: &str) -> ApiResult<WorldInfo> {
        let p = self.project()?;
        let config = p.read_world(name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let params = serde_json::to_value(&config.params).map_err(|e| ApiError::internal(e.to_string()))?;
        let (generator, _) = self.build_generator(&config.generator, &params).map_err(|e| {
            ApiError::new(ErrorCode::Corrupt, format!("worlds/{name}/world.toml: {}", e.message)).with_hint(match e.field {
                // A prefab that places name was deleted.
                Some(f) => format!("{f}: {}; or fix the file by hand", e.hint.unwrap_or_default()),
                None => "fix the file by hand, or run project_validate".into(),
            })
        })?;
        let (mut journal, entries, report) = Journal::<Record>::open(&p.journal_path(name), p.writable())?;
        journal.set_durable(self.durable);
        let history = History::from_entries(&entries)?;
        let edits = Arc::new(EditList::default());
        let mut models: Vec<&str> = history.active_ops().filter_map(|op| op.model()).collect();
        models.sort_unstable();
        models.dedup();
        self.models.load(&models);
        let mut list = Vec::with_capacity(history.active_op_count());
        for op in history.active_ops() {
            list.push(op.to_edit(&self.models)?);
        }
        edits.set_all(list);
        let source = generator.source(config.seed, edits.clone());
        self.world = Some(OpenWorld {
            name: name.to_string(),
            config,
            generator,
            edits,
            source,
            journal,
            history,
            recent: Default::default(),
            fold_at: FOLD_AT,
            ground: Default::default(),
        });
        self.drop_covered(0);
        self.emit(Event::WorldOpened { world: name.to_string() });
        let mut info = self.world_info("")?;
        info.notes.extend(self.biome_notes());
        if report.truncated_bytes > 0 {
            info.notes.push(format!(
                "the last journal entry was incomplete (the program stopped while writing it) and was dropped: {} bytes",
                report.truncated_bytes
            ));
        }
        Ok(info)
    }

    /// The biome at (x, z) of the open world; None when its generator
    /// has no biomes.
    pub fn biome_at(&self, x: f64, z: f64) -> ApiResult<Option<String>> {
        let w = self.world()?;
        if !(x.is_finite() && z.is_finite()) {
            return Err(ApiError::invalid("x", "x and z must be finite numbers"));
        }
        Ok(w.source.biome(x, z))
    }

    /// Warnings about the open world's biomes: ones that never or rarely
    /// appear near the middle of the world.
    pub fn biome_notes(&self) -> Vec<String> {
        let Ok(w) = self.world() else {
            return Vec::new();
        };
        let Some((radius, cover)) = w.generator.biome_coverage(w.config.seed) else {
            return Vec::new();
        };
        let missing: Vec<&str> = cover.iter().filter(|(_, c)| *c == 0.0).map(|(n, _)| n.as_str()).collect();
        let rare: Vec<String> = cover
            .iter()
            .filter(|(_, c)| *c > 0.0 && *c < 0.02)
            .map(|(n, c)| format!("{n} ({:.1}%)", c * 100.0))
            .collect();
        let mut notes = Vec::new();
        let km = radius / 1000.0;
        let fix = "set params.climate_spread (or land.climate_spread) to about 2.5 so the climate reaches every biome, or move the biome's climate towards [0, 0]";
        if !missing.is_empty() {
            notes.push(format!(
                "warning: biomes {} never appear within {km:.0} km of the centre; {fix}",
                missing.join(", ")
            ));
        }
        if !rare.is_empty() {
            notes.push(format!(
                "warning: biomes {} cover under 2% of the land within {km:.0} km of the centre; {fix}",
                rare.join(", ")
            ));
        }
        notes
    }

    /// `author` decides `can_undo` and `can_redo`; empty means "anyone".
    pub fn world_info(&self, author: &str) -> ApiResult<WorldInfo> {
        let w = self.world()?;
        let (can_undo, can_redo) = if author.is_empty() {
            (w.history.groups.iter().any(|g| g.active), false)
        } else {
            (w.history.undo_target(author).is_some(), w.history.redo_target(author).is_some())
        };
        Ok(WorldInfo {
            name: w.name.clone(),
            generator: w.config.generator.clone(),
            params: serde_json::to_value(&w.config.params).unwrap_or_default(),
            seed: w.config.seed,
            description: w.config.description.clone(),
            spawn_point: w.source.spawn_point().to_array(),
            active_ops: w.history.active_op_count(),
            journal_entries: w.history.last_seq(),
            checkpoints: w
                .history
                .checkpoints
                .iter()
                .map(|(n, s)| CheckpointInfo {
                    name: n.clone(),
                    seq: *s,
                    note: w.history.checkpoint_notes.get(s).cloned(),
                })
                .collect(),
            can_undo,
            can_redo,
            writable: w.journal.is_writable(),
            save_world: w.config.save_world,
            notes: if w.journal.last_seq() >= 2000 || w.history.active_op_count() >= 5000 {
                vec![
                    "this world has a long edit history: world_compact makes it faster to load and stream (undo history is dropped)".into(),
                ]
            } else {
                Vec::new()
            },
        })
    }

    /// The open world's chunk source, for renderers and other readers.
    pub fn world_source(&self) -> ApiResult<(String, Arc<dyn ChunkSource>, Arc<EditList>)> {
        let w = self.world()?;
        Ok((w.name.clone(), w.source.clone(), w.edits.clone()))
    }

    /// The GPU material table (built-ins plus project materials).
    pub fn palette(&self) -> Arc<voxel_core::materials::Palette> {
        self.palette.clone()
    }

    /// Built-in and project materials.
    pub fn materials(&self) -> &crate::materials::Materials {
        &self.materials
    }

    /// Which materials are liquids (built-in water and the project's).
    pub fn liquids(&self) -> voxel_core::materials::Liquids {
        self.materials.liquids()
    }

    fn set_materials(&mut self, m: crate::materials::Materials) {
        self.palette = Arc::new(m.gpu_table());
        self.materials = m;
    }

    /// Create a project material or change one (by name). Its id never
    /// changes, so voxels already placed take the new look.
    pub fn material_define(
        &mut self,
        name: &str,
        color: &str,
        roughness: f32,
        emission: f32,
        description: &str,
    ) -> ApiResult<crate::materials::MaterialInfo> {
        let mut m = self.materials.clone();
        let id = m.define(name, color, roughness, emission, description)?;
        self.commit_materials(m)?;
        Ok(self.materials.list().into_iter().find(|i| i.id == id).expect("just defined"))
    }

    /// Create or change a project material with every setting (metal,
    /// variation...).
    pub fn material_define_full(&mut self, spec: &crate::materials::MaterialSpec) -> ApiResult<crate::materials::MaterialInfo> {
        let mut m = self.materials.clone();
        let id = m.define_full(spec)?;
        self.commit_materials(m)?;
        Ok(self.materials.list().into_iter().find(|i| i.id == id).expect("just defined"))
    }

    /// Give any material (built-in ones too) grass blades, leaves or fur,
    /// or take them away; `None` puts it back as it comes.
    pub fn material_strands(
        &mut self,
        material: &crate::materials::MaterialRef,
        strands: Option<&crate::strands::StrandSpec>,
    ) -> ApiResult<crate::materials::MaterialInfo> {
        let mut m = self.materials.clone();
        let id = m.set_strands("material", material, strands)?;
        self.commit_materials(m)?;
        Ok(self.materials.list().into_iter().find(|i| i.id == id).expect("just changed"))
    }

    /// Save a changed material table and tell renderers.
    pub(crate) fn commit_materials(&mut self, m: crate::materials::Materials) -> ApiResult<()> {
        let root = self.writable_project()?.root().to_path_buf();
        m.save(&root)?;
        self.set_materials(m);
        self.emit(Event::MaterialsChanged);
        Ok(())
    }

    /// The folder projects live in, if the session was given one.
    pub fn projects_root(&self) -> Option<PathBuf> {
        self.config.projects_root.clone()
    }

    /// Name of the open world.
    pub fn world_name(&self) -> ApiResult<String> {
        Ok(self.world()?.name.clone())
    }

    /// The open world for pictures, with its level entities (props,
    /// rigged characters) as objects.
    pub fn world_ref(&self) -> ApiResult<crate::render::WorldRef> {
        let mut w = self.world_terrain_ref()?;
        let (objects, people) = self.level_scene();
        (w.objects, w.people) = (Arc::new(objects), Arc::new(people));
        Ok(w)
    }

    /// The open world for pictures: voxels only, no objects.
    pub fn world_terrain_ref(&self) -> ApiResult<crate::render::WorldRef> {
        let (name, source, edits) = self.world_source()?;
        Ok(crate::render::WorldRef {
            people: Default::default(),
            name,
            source,
            edits,
            palette: self.palette.clone(),
            light: self.lighting().and_then(|l| l.params()).unwrap_or_else(|e| {
                log::warn!("lighting: {e}; using the default light");
                crate::lighting::LightParams::classic()
            }),
            objects: Default::default(),
            lamps: Default::default(),
            flares: Default::default(),
        })
    }

    /// Where renders and other generated files go: `.voxel/<kind>/` in the
    /// open project (never committed).
    pub fn output_dir(&self, kind: &str) -> ApiResult<PathBuf> {
        let dir = self.project()?.voxel_dir().join(kind);
        std::fs::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display())))?;
        Ok(dir)
    }

    pub fn project_root(&self) -> ApiResult<PathBuf> {
        Ok(self.project()?.root().to_path_buf())
    }

    // ------------------------------------------------------------- editing

    /// The open world's ops in effect and its journal length.
    pub(crate) fn compact_snapshot(&self) -> ApiResult<crate::compact::Snapshot> {
        let w = self.world()?;
        Ok(crate::compact::Snapshot {
            entries: w.journal.last_seq(),
            ops: w.history.active_ops().cloned().collect(),
        })
    }

    /// The open world's generator over another edit list.
    pub(crate) fn compact_source(&self, edits: Arc<EditList>) -> ApiResult<Arc<dyn ChunkSource>> {
        let w = self.world()?;
        Ok(w.generator.source(w.config.seed, edits))
    }

    /// Replace the open world's journal with one entry holding `ops`,
    /// keeping the old one under `history/`, and reopen the world.
    /// Returns the backup path and the journal sizes before and after.
    pub(crate) fn compact_replace_journal(&mut self, author: &str, label: &str, ops: Vec<StoredOp>) -> ApiResult<(PathBuf, u64, u64)> {
        check_author(author)?;
        let name = self.writable_world()?.name.clone();
        let p = self.writable_project()?;
        let path = p.journal_path(&name);
        let dir = p.world_dir(&name);
        let seq = self.world()?.journal.last_seq();
        let before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let hist = dir.join("history");
        voxel_project::fsutil::create_dir_all(&hist)?;
        let mut backup = hist.join(format!("journal-to-{seq}.jsonl"));
        let mut k = 2;
        while backup.exists() {
            backup = hist.join(format!("journal-to-{seq}-{k}.jsonl"));
            k += 1;
        }
        let io = |e: std::io::Error, what: &std::path::Path| ApiError::internal(format!("{}: {e}", what.display()));
        // Copy, not move: journal.jsonl must exist at every moment.
        std::fs::copy(&path, &backup).map_err(|e| io(e, &backup))?;
        voxel_project::fsutil::sync_file(&backup).map_err(|e| io(e, &backup))?;
        let tmp = dir.join("journal.jsonl.compact");
        let _ = std::fs::remove_file(&tmp);
        {
            let (mut j, _, _) = Journal::<Record>::open(&tmp, true)?;
            j.append(
                COMPACT_AUTHOR,
                Record::Edit {
                    label: Some(format!("{label}, by {author}")),
                    ops,
                },
            )?;
        }
        let after = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        // The open journal's file handle points at the old file; drop it
        // before the swap.
        self.world = None;
        std::fs::rename(&tmp, &path).map_err(|e| io(e, &path))?;
        voxel_project::fsutil::sync_dir(&dir);
        self.world_open(&name)?;
        Ok((backup, before, after))
    }

    fn writable_world(&mut self) -> ApiResult<&mut OpenWorld> {
        self.writable_project()?;
        let w = self
            .world
            .as_mut()
            .ok_or_else(|| ApiError::precondition("no world is open").with_hint("call world_open or world_create first"))?;
        Ok(w)
    }

    fn append(&mut self, author: &str, record: Record) -> ApiResult<Entry<Record>> {
        let w = self.writable_world()?;
        let entry = w.journal.append(author, record)?;
        if let Err(e) = w.history.apply(&entry) {
            // The journal now holds an entry the history refused: a bug.
            // Rebuild from disk so the session matches what a reopen shows.
            log::error!("history refused entry {}: {e}", entry.seq);
            let name = w.name.clone();
            self.world_open(&name)?;
            return Err(ApiError::internal(format!("history refused a new entry: {e}")));
        }
        w.recent.push_back(entry.clone());
        if w.recent.len() > RECENT_ENTRIES {
            w.recent.pop_front();
        }
        Ok(entry)
    }

    /// In a game's copy of a world, forget the changes that later ones have
    /// written over, once there are many: a game that moves water or opens
    /// doors would fill the world's list otherwise. An editor keeps them
    /// all, to undo.
    pub(crate) fn drop_covered(&mut self, coming: usize) {
        if self.durable {
            return;
        }
        let Some(w) = self.world.as_mut() else { return };
        let n = w.history.active_op_count();
        if n + coming < w.fold_at || w.edits.len() != n {
            return;
        }
        let keep = voxel_gen::covered::needed(&w.edits.snapshot());
        w.edits.keep(&keep);
        w.history.keep_ops(&keep);
        let left = keep.iter().filter(|k| **k).count();
        // Not again before the list has grown well, or it would be gone
        // through on every change.
        w.fold_at = (left * 2).clamp(FOLD_AT, MAX_EDITS_PER_WORLD.max(left + 1000));
    }

    fn sync_edits(&mut self) -> ApiResult<()> {
        let w = self.world()?;
        let mut list = Vec::with_capacity(w.history.active_op_count());
        for op in w.history.active_ops() {
            list.push(op.to_edit(&self.models)?);
        }
        w.edits.set_all(list);
        Ok(())
    }

    fn changed(&mut self, seq: u64, b: Option<(DVec3, DVec3)>, adds_only: bool) {
        if let (Some((lo, hi)), Some(w)) = (b, self.world.as_ref()) {
            let world = w.name.clone();
            self.emit(Event::WorldChanged {
                world,
                seq,
                min: lo.to_array(),
                max: hi.to_array(),
                adds_only,
            });
        }
    }

    /// Apply a batch of ops as one undoable step. All ops are checked first;
    /// if any is invalid, nothing changes.
    pub fn edit(&mut self, author: &str, ops: &[EditOp], label: Option<&str>) -> ApiResult<EditResult> {
        check_author(author)?;
        if let Some(l) = label {
            check_text("label", l, MAX_LABEL)?;
        }
        if ops.is_empty() {
            return Err(ApiError::invalid("ops", "needs at least one op"));
        }
        if ops.len() > MAX_OPS_PER_BATCH {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("{} ops in one batch; the limit is {MAX_OPS_PER_BATCH}", ops.len()),
            )
            .with_field("ops")
            .with_hint("split the work into several batches"));
        }
        // Ops apply in order and each sees the ones before it: brushes read
        // the world, so they are baked into stamps here (see sculpt.rs),
        // and baked parts are pushed into the live edit list as they go.
        // On any failure the list is rebuilt from the journal.
        // When a brush follows other ops, those ops must be in the live
        // edit list before the brush reads the world.
        let has_brush = ops.iter().any(EditOp::is_baked);
        let mut stored = Vec::with_capacity(ops.len());
        let mut pushed = 0usize;
        let mut err = None;
        for (i, op) in ops.iter().enumerate() {
            let field = format!("ops[{i}]");
            let r = match op {
                EditOp::Sculpt(s) => self.sculpt_bake(&field, s).inspect(|v| pushed += v.len()),
                EditOp::Texture(t) => self.texture_bake(&field, t).inspect(|v| pushed += v.len()),
                EditOp::Scatter(t) => self.scatter_bake(&field, t).inspect(|v| pushed += v.len()),
                EditOp::Graph(g) => self.graph_bake(&field, g).inspect(|v| pushed += v.len()),
                EditOp::Spline(sp) => self.spline_bake(&field, sp).inspect(|v| pushed += v.len()),
                EditOp::FillWater(f) => self.water_bake(&field, f).inspect(|v| pushed += v.len()),
                _ => op.resolve(&field, &self.models, &self.materials).and_then(|o| {
                    if has_brush {
                        self.world_source()?.2.push(o.to_edit(&self.models)?);
                        pushed += 1;
                    }
                    Ok(vec![o])
                }),
            };
            match r {
                Ok(v) => stored.extend(v),
                Err(e) => {
                    // The other mistakes of the batch too, unless looking
                    // for them would mean baking.
                    let more: Vec<String> = ops[i + 1..]
                        .iter()
                        .enumerate()
                        .filter(|(_, op)| !op.is_baked())
                        .filter_map(|(k, op)| op.resolve(&format!("ops[{}]", i + 1 + k), &self.models, &self.materials).err())
                        .map(|e| format!("{}: {}", e.field.as_deref().unwrap_or("?"), e.message))
                        .collect();
                    err = Some(match more.len() {
                        0 => e,
                        n => {
                            let mut list = more[..n.min(8)].join("; ");
                            if n > 8 {
                                list += &format!("; and {} more", n - 8);
                            }
                            let hint = e.hint.clone().map(|h| h + ". ").unwrap_or_default();
                            e.with_hint(format!("{hint}Also wrong in this batch: {list}"))
                        }
                    });
                    break;
                }
            }
        }
        if pushed > 0 {
            // Back to the journal's state; the batch is pushed again below.
            self.sync_edits()?;
        }
        if let Some(e) = err {
            return Err(e);
        }
        if stored.is_empty() {
            let hint = if ops.iter().any(|o| matches!(o, EditOp::Graph(_))) {
                "every output's amount or mask is 0 over this area (graph_preview shows them): nothing to do here, so go on with the next area, or fix the graph"
            } else {
                "aim the stroke path at the ground surface"
            };
            return Err(ApiError::precondition("the batch changes nothing (there was nothing to shape where it reaches)").with_hint(hint));
        }
        self.commit_stored(author, label, stored, ops.len())
    }

    /// Journal ops that are already in their stored form (resolved or
    /// baked) as one undoable batch.
    pub(crate) fn commit_stored(
        &mut self,
        author: &str,
        label: Option<&str>,
        stored: Vec<StoredOp>,
        ops_applied: usize,
    ) -> ApiResult<EditResult> {
        self.drop_covered(stored.len());
        let w = self.writable_world()?;
        if w.history.active_op_count() + stored.len() > MAX_EDITS_PER_WORLD {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("the world would hold more than {MAX_EDITS_PER_WORLD} edit ops"),
            )
            .with_hint("changes that later ones write over do not count in a running game; use fewer, larger boxes, put what does not change into the world before the game starts (then world_compact), and give an endless world its villages and roads with places_set, which uses none"));
        }
        let bounds = op_bounds(&stored, &self.models)?;
        if let Some((lo, hi)) = bounds {
            let world = self.world()?.name.clone();
            self.check_claims_box(author, &world, lo.to_array(), hi.to_array())?;
        }
        let adds_only = stored.iter().all(StoredOp::adds_only);
        let mut new_edits = Vec::with_capacity(stored.len());
        for op in &stored {
            new_edits.push(op.to_edit(&self.models)?);
        }
        let entry = self.append(
            author,
            Record::Edit {
                label: label.map(str::to_string),
                ops: stored,
            },
        )?;
        let w = self.world()?;
        for e in new_edits {
            w.edits.push(e);
        }
        let active = w.history.active_op_count();
        self.changed(entry.seq, bounds, adds_only);
        let (lo, hi) = bounds.unwrap_or_default();
        Ok(EditResult {
            seq: entry.seq,
            ops_applied,
            changed_min: lo.to_array(),
            changed_max: hi.to_array(),
            active_ops_in_world: active,
        })
    }

    pub fn undo(&mut self, author: &str) -> ApiResult<UndoResult> {
        check_author(author)?;
        let w = self.writable_world()?;
        let target = w.history.undo_target(author).ok_or_else(|| {
            ApiError::precondition(format!("nothing to undo for '{author}'"))
                .with_hint("undo only reverses your own edits and reverts; revert goes back past anyone's")
        })?;
        self.step(author, Record::Undo { target }, target)
    }

    pub fn redo(&mut self, author: &str) -> ApiResult<UndoResult> {
        check_author(author)?;
        let w = self.writable_world()?;
        let target = w
            .history
            .redo_target(author)
            .ok_or_else(|| ApiError::precondition(format!("nothing to redo for '{author}'")))?;
        self.step(author, Record::Redo { target }, target)
    }

    fn step(&mut self, author: &str, record: Record, target: u64) -> ApiResult<UndoResult> {
        let entry = self.append(author, record)?;
        self.sync_edits()?;
        let w = self.world()?;
        let g = w.history.groups.iter().find(|g| g.seq == target).cloned();
        let switched = w.history.groups_switched_by(target);
        let mut parts = Vec::new();
        for gr in w.history.groups.iter().filter(|gr| switched.contains(&gr.seq)) {
            parts.push(op_bounds(&gr.ops, &self.models)?);
        }
        let bounds = union_bounds(parts.into_iter().flatten());
        let revert_label = w.history.revert(target).map(|r| format!("revert to entry {}", r.to));
        let (can_undo, can_redo) = (w.history.undo_target(author).is_some(), w.history.redo_target(author).is_some());
        self.changed(entry.seq, bounds, false);
        Ok(UndoResult {
            seq: entry.seq,
            target,
            label: g.and_then(|g| g.label).or(revert_label),
            can_undo,
            can_redo,
        })
    }

    pub fn checkpoint(&mut self, author: &str, name: &str) -> ApiResult<CheckpointInfo> {
        self.checkpoint_with_note(author, name, None)
    }

    /// Name the current state, with a note on what it holds ("before the
    /// castle rework"). Saving a name again moves it to now.
    pub fn checkpoint_with_note(&mut self, author: &str, name: &str, note: Option<&str>) -> ApiResult<CheckpointInfo> {
        check_author(author)?;
        validate_name("checkpoint", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let note = note.map(str::trim).filter(|n| !n.is_empty());
        if let Some(n) = note {
            check_text("note", n, MAX_LABEL)?;
        }
        let entry = self.append(
            author,
            Record::Checkpoint {
                name: name.into(),
                note: note.map(str::to_string),
            },
        )?;
        Ok(CheckpointInfo {
            name: name.into(),
            seq: entry.seq,
            note: note.map(str::to_string),
        })
    }

    pub fn history(&self, limit: usize, offset: usize) -> ApiResult<HistoryPage> {
        let w = self.world()?;
        let limit = limit.clamp(1, 500);
        let items = w
            .history
            .groups
            .iter()
            .rev()
            .skip(offset)
            .take(limit)
            .map(|g| HistoryItem {
                seq: g.seq,
                author: g.author.clone(),
                time: g.time.clone(),
                label: g.label.clone(),
                ops: g.ops.len(),
                active: g.active,
            })
            .collect();
        Ok(HistoryPage {
            items,
            total: w.history.groups.len(),
            checkpoints: w
                .history
                .checkpoints
                .iter()
                .map(|(n, s)| CheckpointInfo {
                    name: n.clone(),
                    seq: *s,
                    note: w.history.checkpoint_notes.get(s).cloned(),
                })
                .collect(),
        })
    }

    /// Turn off every edit after a checkpoint or journal entry, by anyone.
    pub fn revert_to(&mut self, author: &str, checkpoint: Option<&str>, seq: Option<u64>) -> ApiResult<RevertResult> {
        check_author(author)?;
        let w = self.writable_world()?;
        let to = match (checkpoint, seq) {
            (Some(c), None) => w
                .history
                .checkpoint(c)
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no checkpoint named '{c}'")).with_field("checkpoint"))?,
            (None, Some(s)) if s <= w.history.last_seq() => s,
            (None, Some(s)) => {
                return Err(ApiError::invalid(
                    "seq",
                    format!("entry {s} does not exist yet (last is {})", w.history.last_seq()),
                ));
            }
            _ => return Err(ApiError::invalid("checkpoint", "give exactly one of checkpoint or seq")),
        };
        let off: Vec<_> = w.history.groups.iter().filter(|g| g.active && g.seq > to).cloned().collect();
        let bounds = union_bounds(
            off.iter()
                .map(|g| op_bounds(&g.ops, &self.models))
                .collect::<ApiResult<Vec<_>>>()?
                .into_iter()
                .flatten(),
        );
        let entry = self.append(author, Record::Revert { to })?;
        self.sync_edits()?;
        self.changed(entry.seq, bounds, false);
        Ok(RevertResult {
            seq: entry.seq,
            reverted_to: to,
            entries_turned_off: off.len(),
            undo_hint: "your next undo turns these edits back on (redo reverts again)".into(),
        })
    }

    // ------------------------------------------------------------- queries

    pub fn voxel_get(&self, points: &[Vec3m]) -> ApiResult<Vec<VoxelSample>> {
        let w = self.world()?;
        if points.is_empty() || points.len() > 1000 {
            return Err(ApiError::invalid("points", "give 1 to 1000 points"));
        }
        let mut s = Sampler::new(w.source.clone(), 0);
        let liquids = self.materials.liquids();
        points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let v = crate::ops::finite3_pub(&format!("points[{i}]"), *p)?;
                let m = s.voxel_at(v);
                Ok(VoxelSample {
                    point: *p,
                    material: m,
                    material_name: self.materials.label(m),
                    solid: liquids.solid(m),
                    liquid: liquids.is(m),
                })
            })
            .collect()
    }

    pub fn raycast(&self, origin: Vec3m, direction: Vec3m, max_distance: f64, cancel: &Cancel) -> ApiResult<Option<RayHit>> {
        let w = self.world()?;
        let o = crate::ops::finite3_pub("origin", origin)?;
        let d = crate::ops::finite3_pub("direction", direction)?;
        if !(max_distance.is_finite() && max_distance > 0.0 && max_distance <= MAX_RAY_DISTANCE) {
            return Err(ApiError::invalid(
                "max_distance",
                format!("must be between 0 and {MAX_RAY_DISTANCE} m"),
            ));
        }
        let mut s = Sampler::new(w.source.clone(), 0);
        let mut r = crate::query::raycast(&mut s, o, d, max_distance, &|| cancel.is_cancelled())?;
        cancel.check()?;
        if let Some(h) = r.as_mut() {
            h.material_name = self.materials.label(h.material);
        }
        Ok(r)
    }

    /// Exact ground height (edits included) at each (x, z). Liquids are
    /// not ground: under water the height is the bed, and `water` the
    /// surface.
    pub fn ground_height(&self, points: &[[f64; 2]], cancel: &Cancel) -> ApiResult<Vec<GroundSample>> {
        if points.is_empty() || points.len() > 256 {
            return Err(ApiError::invalid("points", "give 1 to 256 [x, z] pairs"));
        }
        let w = self.world()?;
        let mut out = Vec::with_capacity(points.len());
        for (i, &[x, z]) in points.iter().enumerate() {
            crate::ops::finite3_pub(&format!("points[{i}]"), [x, 0.0, z])?;
            out.push(self.ground_at(w, &mut Sampler::new(w.source.clone(), 0), x, z, cancel)?);
        }
        Ok(out)
    }

    /// [`Self::ground_height`] for any number of points, for games that ask
    /// often. Places asked before are answered from memory until the
    /// world's edits change.
    pub fn ground_samples(&self, points: &[[f64; 2]], cancel: &Cancel) -> ApiResult<Vec<GroundSample>> {
        let w = self.world()?;
        for (i, &[x, z]) in points.iter().enumerate() {
            crate::ops::finite3_pub(&format!("points[{i}]"), [x, 0.0, z])?;
        }
        let mut cache = w.ground.lock().unwrap_or_else(|e| e.into_inner());
        let version = w.edits.version();
        if cache.version != version || cache.found.len() > GROUND_CACHE {
            cache.found.clear();
            cache.version = version;
        }
        let key = |&[x, z]: &[f64; 2]| [x.to_bits(), z.to_bits()];
        if let [p] = points {
            if let Some(g) = cache.found.get(&key(p)) {
                return Ok(vec![g.clone()]);
            }
            let g = self.ground_at(w, &mut Sampler::new(w.source.clone(), 0), p[0], p[1], cancel)?;
            cache.found.insert(key(p), g.clone());
            return Ok(vec![g]);
        }
        let mut missing: Vec<[f64; 2]> = points.iter().filter(|p| !cache.found.contains_key(&key(p))).copied().collect();
        missing.sort_unstable_by_key(key);
        missing.dedup_by_key(|p| key(p));
        // Many new places are shared out between threads.
        const PIECE: usize = 32;
        let work = |k: usize| {
            let piece = &missing[k * PIECE..((k + 1) * PIECE).min(missing.len())];
            piece
                .iter()
                .map(|&[x, z]| self.ground_at(w, &mut Sampler::new(w.source.clone(), 0), x, z, cancel))
                .collect::<ApiResult<Vec<_>>>()
        };
        let n = missing.len().div_ceil(PIECE);
        let pieces = if n <= 1 {
            (0..n).map(work).collect()
        } else {
            crate::par::map(n, work)
        };
        let mut found = missing.iter();
        for piece in pieces {
            for g in piece? {
                cache.found.insert(key(found.next().unwrap()), g);
            }
        }
        Ok(points.iter().map(|p| cache.found[&key(p)].clone()).collect())
    }

    /// The ground at one place: see [`Self::ground_height`].
    fn ground_at(&self, w: &OpenWorld, s: &mut Sampler, x: f64, z: f64, cancel: &Cancel) -> ApiResult<GroundSample> {
        let liquids = self.materials.liquids();
        {
            let s: &mut Sampler = s;
            // Start above the generator's own estimate and above the edits
            // over this place (not those elsewhere).
            let mut top = w.source.ground_height(x, z) + 64.0;
            if let Some(t) = w.edits.top_over(x, z) {
                top = top.max(t + 1.0);
            }
            let hit = crate::query::raycast(s, DVec3::new(x, top, z), DVec3::NEG_Y, 1000.0, &|| cancel.is_cancelled())?;
            cancel.check()?;
            let mut ground = hit.as_ref().map(|h| (h.point[1], h.material));
            let mut water = None;
            let mut canopy = None;
            let mut hit = hit;
            // Down through a tree (leaves, the air under them, its trunk)
            // to what it stands on. Bark met first is a roof or a wall
            // made of it, and stays ground.
            if let Some(h) = hit.as_mut().filter(|h| is_leaves(h.material)) {
                canopy = Some(h.point[1]);
                let mut v = (DVec3::from_array(h.voxel_center) / VOXEL).floor().as_ivec3();
                let lowest = v.y - (1000.0 / VOXEL) as i32;
                ground = None;
                while v.y > lowest {
                    v.y -= 1;
                    let mut m = s.voxel(v);
                    // A trunk goes on into the ground: it ends where the
                    // ground around it starts.
                    if m == voxel_core::materials::id::BARK {
                        let around = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
                            .map(|d| s.voxel(v + d * 10))
                            .into_iter()
                            .filter(|&n| n != 0 && !is_tree_material(n))
                            .collect::<Vec<_>>();
                        if around.len() >= 2 {
                            m = around[0];
                        }
                    }
                    if m != 0 && !is_tree_material(m) {
                        h.material = m;
                        h.point[1] = (v.y + 1) as f64 * VOXEL;
                        h.voxel_center[1] = (v.y as f64 + 0.5) * VOXEL;
                        ground = Some((h.point[1], m));
                        break;
                    }
                }
                cancel.check()?;
            }
            // Through liquid (and air pockets under it) down to the bed.
            if let Some(h) = hit.as_ref().filter(|h| liquids.is(h.material)) {
                water = Some(h.point[1]);
                let mut v = (DVec3::from_array(h.voxel_center) / VOXEL).floor().as_ivec3();
                let lowest = v.y - (1000.0 / VOXEL) as i32;
                ground = None;
                while v.y > lowest {
                    v.y -= 1;
                    let m = s.voxel(v);
                    if liquids.solid(m) {
                        ground = Some(((v.y + 1) as f64 * VOXEL, m));
                        break;
                    }
                }
                cancel.check()?;
            }
            Ok(GroundSample {
                x,
                z,
                height: ground.map(|g| g.0),
                material_name: ground.map(|g| self.materials.label(g.1)),
                water,
                canopy,
                biome: w.source.biome(x, z),
            })
        }
    }

    /// The heights [`Self::ground_height`] gives, for any number of points
    /// and without the materials: what bakes that look at the ground over
    /// an area use. The points are shared out between threads; each
    /// height is the same whichever thread works it out.
    pub(crate) fn ground_heights(&self, points: &[[f64; 2]]) -> ApiResult<Vec<Option<f64>>> {
        let w = self.world()?;
        if let Some(i) = points.iter().position(|p| !(p[0].is_finite() && p[1].is_finite())) {
            crate::ops::finite3_pub(&format!("points[{}]", i % 256), [points[i][0], 0.0, points[i][1]])?;
        }
        let edits = &w.edits;
        let source = &w.source;
        const PIECE: usize = 64;
        let pieces = crate::par::map(points.len().div_ceil(PIECE), |k| {
            let mut s = Sampler::new(source.clone(), 0);
            let piece = &points[k * PIECE..((k + 1) * PIECE).min(points.len())];
            let height = |&[x, z]: &[f64; 2]| {
                let mut top = source.ground_height(x, z) + 64.0;
                if let Some(t) = edits.top_over(x, z) {
                    top = top.max(t + 1.0);
                }
                let hit = crate::query::raycast(&mut s, DVec3::new(x, top, z), DVec3::NEG_Y, 1000.0, &|| false)?;
                Ok(hit.map(|h| h.point[1]))
            };
            piece.iter().map(height).collect::<ApiResult<Vec<_>>>()
        });
        let mut out = Vec::with_capacity(points.len());
        for piece in pieces {
            out.extend(piece?);
        }
        Ok(out)
    }

    pub fn region_stats(&self, min: Vec3m, max: Vec3m, cancel: &Cancel) -> ApiResult<RegionStats> {
        let w = self.world()?;
        let a = crate::ops::finite3_pub("min", min)?;
        let b = crate::ops::finite3_pub("max", max)?;
        let (lo, hi) = (a.min(b), a.max(b));
        if (hi - lo).min_element() <= 0.0 {
            return Err(ApiError::invalid("max", "the box has no volume"));
        }
        let mut r = crate::query::region_stats(w.source.clone(), lo, hi, &|| cancel.is_cancelled())?;
        cancel.check()?;
        for m in &mut r.materials {
            m.name = self.materials.label(m.material);
        }
        Ok(r)
    }
}

impl Session {
    /// Save (or replace) a named camera for the open world in the
    /// project's cameras.toml, shared with the editor.
    pub fn bookmark_save(&mut self, name: &str, pose: &crate::render::CameraPose) -> ApiResult<()> {
        voxel_project::validate_name("bookmark", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let world = self.world()?.name.clone();
        let p = self.writable_project()?;
        let mut c = p.read_cameras()?;
        c.bookmarks.retain(|b| !(b.name == name && b.world == world));
        c.bookmarks.push(voxel_project::Bookmark {
            name: name.into(),
            world,
            position: pose.position,
            yaw: pose.yaw_deg,
            pitch: pose.pitch_deg,
            fov: pose.fov_deg,
        });
        c.bookmarks.sort_by(|a, b| (&a.world, &a.name).cmp(&(&b.world, &b.name)));
        p.write_cameras(&c)?;
        Ok(())
    }

    /// Cameras saved for the open world.
    pub fn bookmark_list(&self) -> ApiResult<Vec<(String, crate::render::CameraPose)>> {
        let world = self.world()?.name.clone();
        Ok(self
            .project()?
            .read_cameras()?
            .bookmarks
            .into_iter()
            .filter(|b| b.world == world)
            .map(|b| {
                (
                    b.name,
                    crate::render::CameraPose {
                        position: b.position,
                        yaw_deg: b.yaw,
                        pitch_deg: b.pitch,
                        fov_deg: b.fov,
                    },
                )
            })
            .collect())
    }
}

impl Session {
    /// After a panic: reload the open world from disk so memory matches
    /// the journal again.
    pub fn recover(&mut self) {
        if let Some(name) = self.world.as_ref().map(|w| w.name.clone()) {
            self.world = None;
            if let Err(e) = self.world_open(&name) {
                log::error!("could not reload world '{name}' after a panic: {e}");
            }
        }
    }
}
