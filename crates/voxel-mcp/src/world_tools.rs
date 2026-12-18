//! Experimenting safely over MCP: copy, rename, delete (to the trash) and
//! restore worlds; named checkpoints with notes; undoable reverts; diffs
//! between two points of a world's history; and whole-project snapshots
//! (see "Experiment safely" in guide.md).

use std::time::Duration;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::session::snapshots::{ProjectRestoreResult, SnapshotInfo};
use voxel_api::session::worlds::{
    CheckpointList, StatePoint, WorldCopyResult, WorldDeleteResult, WorldDiff, WorldRenameResult, WorldRestoreResult,
};
use voxel_api::session::{CheckpointInfo, RevertResult};

use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Copies and restores move whole folders: give them longer.
const COPY_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldCopyArgs {
    /// World to copy (default: the open world).
    #[serde(default)]
    pub from: Option<String>,
    /// Name of the new world: a-z, 0-9, '-', '_'.
    pub to: String,
    /// Copy the world as it was at this checkpoint (a branch from it).
    #[serde(default)]
    pub checkpoint: Option<String>,
    /// Or as it was just after this journal entry.
    #[serde(default)]
    pub upto_seq: Option<u64>,
    /// Open the copy afterwards (default false: the open world stays open).
    #[serde(default)]
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldRenameArgs {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldDeleteArgs {
    /// World to move to the trash.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldRestoreArgs {
    /// Trash id from world_list's `trash` (or world_delete's result), or a
    /// world name (its latest deletion).
    pub id: String,
    /// Restore under this name instead (when the old name is taken).
    #[serde(default, rename = "as")]
    pub as_name: Option<String>,
    /// Open it afterwards.
    #[serde(default)]
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CheckpointSaveArgs {
    /// a-z, 0-9, '-', '_'. Saving a name again moves it to now (the old one
    /// stays listed, reachable by its seq).
    pub name: String,
    /// What this state holds or why you saved it ("castle walls done,
    /// before trying a moat").
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RevertArgs {
    /// Checkpoint to go back to.
    #[serde(default)]
    pub checkpoint: Option<String>,
    /// Or a journal entry number: every edit after it is turned off.
    #[serde(default)]
    pub seq: Option<u64>,
}

fn now() -> StatePoint {
    StatePoint::now()
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorldDiffArgs {
    /// Checkpoint name, journal entry number, or "now".
    pub from: StatePoint,
    /// Checkpoint name, journal entry number, or "now" (default).
    #[serde(default = "now")]
    pub to: StatePoint,
    /// Also count solid voxels per material in the changed box, before and
    /// after (default true; large boxes are sampled coarser).
    #[serde(default = "yes")]
    pub voxels: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SnapshotArgs {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    /// Why you took it.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SnapshotNameArgs {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SnapshotList {
    /// Oldest first.
    pub snapshots: Vec<SnapshotInfo>,
}

#[tool_router(router = world_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Copy a world to a new world: voxels (its journal), settings, entities, lighting and bookmarks. With checkpoint or upto_seq the copy is the world as it was then (a branch to experiment on); entities and other files are copied as they are now. Example: {\"to\": \"level-1-moat-try\"} or {\"from\": \"level-1\", \"to\": \"level-1-old\", \"checkpoint\": \"walls-done\", \"open\": true}.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn world_copy(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WorldCopyArgs>,
    ) -> Result<Json<WorldCopyResult>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, _, _| {
            let from = match a.from {
                Some(f) => f,
                None => s.world_name().map_err(|_| {
                    ApiError::invalid("from", "no world is open: name the world to copy").with_hint("world_list shows the worlds")
                })?,
            };
            s.world_copy(&from, &a.to, a.checkpoint.as_deref(), a.upto_seq, a.open)
        })
        .await
    }

    #[tool(
        description = "Rename a world. Its bookmarks, notes and default-world mark follow; if it is open it stays open under the new name. Example: {\"from\": \"level-1-moat-try\", \"to\": \"level-1\"}.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn world_rename(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WorldRenameArgs>,
    ) -> Result<Json<WorldRenameResult>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, _, _| s.world_rename(&a.from, &a.to)).await
    }

    #[tool(
        description = "Delete a world by moving it to the project trash (.voxel/trash/) with its bookmarks: nothing is lost, world_restore brings it back and world_list lists the trash. If it was open, the default (or first) other world opens.",
        annotations(destructive_hint = true, idempotent_hint = false)
    )]
    async fn world_delete(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WorldDeleteArgs>,
    ) -> Result<Json<WorldDeleteResult>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, _, author| s.world_delete(author, &a.name))
            .await
    }

    #[tool(
        description = "Bring a deleted world back from the trash. id: a trash id from world_list (or the world's name for its latest deletion); `as` restores it under a new name. Example: {\"id\": \"level-1-1\", \"as\": \"level-1-old\", \"open\": true}.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn world_restore(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<WorldRestoreArgs>,
    ) -> Result<Json<WorldRestoreResult>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, _, _| {
            s.world_restore(&a.id, a.as_name.as_deref(), a.open)
        })
        .await
    }

    #[tool(
        description = "Name the current state of the open world, with a note, so you can come back to it (revert), branch from it (world_copy) or compare with it (world_diff). Save one before every experiment. Example: {\"name\": \"walls-done\", \"note\": \"castle walls finished, before trying a moat\"}.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn checkpoint_save(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<CheckpointSaveArgs>,
    ) -> Result<Json<CheckpointInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            s.checkpoint_with_note(author, &a.name, a.note.as_deref())
        })
        .await
    }

    #[tool(
        description = "Checkpoints of the open world, oldest first: name, journal entry, author, time, note, and how many edits in effect came after each (what a revert to it would turn off).",
        annotations(read_only_hint = true)
    )]
    async fn checkpoint_list(&self, ct: CancellationToken) -> Result<Json<CheckpointList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| s.checkpoint_list()).await
    }

    #[tool(
        description = "Go back to a checkpoint or journal entry: every edit after it, by anyone, is turned off. Nothing is deleted, and the revert is itself undoable: your next undo turns those edits back on (redo reverts again). Example: {\"checkpoint\": \"walls-done\"} or {\"seq\": 12}.",
        annotations(destructive_hint = true, idempotent_hint = false)
    )]
    async fn revert(&self, ct: CancellationToken, Parameters(a): Parameters<RevertArgs>) -> Result<Json<RevertResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, author| {
            s.revert_to(author, a.checkpoint.as_deref(), a.seq)
        })
        .await
    }

    #[tool(
        description = "What differs in the open world between two points of its history (checkpoint names, journal entry numbers or \"now\"): edit batches added and removed, op kinds, materials, the changed box, and solid voxel counts per material in that box. Entities and other files are not compared. Example: {\"from\": \"walls-done\"} (to now) or {\"from\": 4, \"to\": \"moat\", \"voxels\": false}.",
        annotations(read_only_hint = true)
    )]
    async fn world_diff(&self, ct: CancellationToken, Parameters(a): Parameters<WorldDiffArgs>) -> Result<Json<WorldDiff>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, cancel, _| s.world_diff(&a.from, &a.to, a.voxels, cancel))
            .await
    }

    #[tool(
        description = "Copy the whole project (every world, prefab, script, sound, note, test and setting; not the .voxel caches) to .voxel/snapshots/<name>/. Take one before risky project-wide work; project_restore puts it back. Example: {\"name\": \"before-rework\", \"note\": \"all levels playable\"}.",
        annotations(destructive_hint = false, idempotent_hint = false)
    )]
    async fn project_snapshot(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SnapshotArgs>,
    ) -> Result<Json<SnapshotInfo>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, _, _| s.project_snapshot(&a.name, a.note.as_deref()))
            .await
    }

    #[tool(
        description = "Snapshots of the open project, oldest first: name, time, note, size, worlds, and whether project_restore made it automatically.",
        annotations(read_only_hint = true)
    )]
    async fn project_snapshot_list(&self, ct: CancellationToken) -> Result<Json<SnapshotList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(SnapshotList {
                snapshots: s.project_snapshot_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Put the whole project back as it was in a snapshot. The current state is saved first as snapshot before-restore-<n> (in the result's `backup`): restore that to undo the restore. Example: {\"name\": \"before-rework\"}.",
        annotations(destructive_hint = true, idempotent_hint = false)
    )]
    async fn project_restore(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SnapshotNameArgs>,
    ) -> Result<Json<ProjectRestoreResult>, ToolError> {
        self.run(ct, COPY_TIMEOUT, move |s, _, _| s.project_restore(&a.name)).await
    }
}
