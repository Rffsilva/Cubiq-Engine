//! Worlds that games save: the changes players and scripts make while a
//! game runs (digging, building, pieces breaking off) kept between
//! sessions.
//!
//! A game plays on a copy of the project, made fresh each time it starts.
//! When the world's `save_world` setting is on, the game server writes the
//! edits made since the start into its save folder, and puts them back on
//! top of the (possibly newer) authored world the next time it starts.
//! The world in the project never changes: the saved changes belong to
//! the game, like players' saved data.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Session, WorldInfo};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::MAX_EDITS_PER_WORLD;
use crate::ops::StoredOp;

/// Author of the journal entry that puts saved changes back.
pub const SAVED_AUTHOR: &str = "saved";

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct WorldSettingsArgs {
    /// true: games keep the changes players and scripts make to this
    /// world (digging, building) between sessions. They are saved with the
    /// game, not the player, and put back when the game starts again.
    /// false: every game starts from the world as built.
    #[serde(default)]
    pub save_world: Option<bool>,
    /// A new description of the world.
    #[serde(default)]
    pub description: Option<String>,
}

/// Edits made while a game ran, in the form they are journaled, with the
/// models they place (pieces that broke off are erased with a model).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayEdits {
    pub ops: Vec<StoredOp>,
    /// Model hash and its bytes ([`crate::models::encode`]).
    pub models: Vec<(String, Vec<u8>)>,
}

impl Session {
    /// Change the open world's settings (see [`WorldSettingsArgs`]).
    pub fn world_settings(&mut self, a: &WorldSettingsArgs) -> ApiResult<WorldInfo> {
        if let Some(d) = &a.description {
            super::check_text("description", d, crate::limits::MAX_DESCRIPTION)?;
        }
        self.writable_world()?;
        let name = self.world()?.name.clone();
        let mut cfg = self.world()?.config.clone();
        if let Some(v) = a.save_world {
            cfg.save_world = v;
        }
        if let Some(d) = &a.description {
            cfg.description = d.clone();
        }
        self.writable_project()?.write_world(&name, &cfg)?;
        self.world.as_mut().expect("checked above").config = cfg;
        self.world_info("")
    }

    /// Whether games keep changes to the open world between sessions.
    pub fn saves_world(&self) -> bool {
        self.world.as_ref().is_some_and(|w| w.config.save_world)
    }

    /// Sync each journal entry of the open world to disk (the default) or
    /// not. Game servers turn it off on their throwaway copy: a sync takes
    /// milliseconds, and games edit the world many times a second.
    /// Worlds opened later follow it too.
    pub fn set_durable(&mut self, durable: bool) {
        self.durable = durable;
        if let Some(w) = self.world.as_mut() {
            w.journal.set_durable(durable);
        }
    }

    /// The newest journal entry of the open world (0: none).
    pub fn last_seq(&self) -> ApiResult<u64> {
        Ok(self.world()?.history.last_seq())
    }

    /// The edits in effect that were made after journal entry `seq`, with
    /// the models they need.
    pub fn edits_after(&self, seq: u64) -> ApiResult<PlayEdits> {
        let w = self.world()?;
        let ops: Vec<StoredOp> = w
            .history
            .groups
            .iter()
            .filter(|g| g.active && g.seq > seq)
            .flat_map(|g| g.ops.iter().cloned())
            .collect();
        let mut models: Vec<(String, Vec<u8>)> = Vec::new();
        for h in ops.iter().filter_map(StoredOp::model) {
            if models.iter().any(|(m, _)| m == h) {
                continue;
            }
            let m = self.models.get(h)?;
            models.push((h.to_string(), crate::models::encode(&m)));
        }
        Ok(PlayEdits { ops, models })
    }

    /// Put saved edits back into the open world as one journal entry.
    /// Returns how many ops were applied (0 when there were none).
    pub fn restore_edits(&mut self, saved: PlayEdits) -> ApiResult<usize> {
        if saved.ops.is_empty() {
            return Ok(0);
        }
        self.drop_covered(saved.ops.len());
        let room = MAX_EDITS_PER_WORLD.saturating_sub(self.world()?.history.active_op_count());
        if saved.ops.len() > room {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "the saved world holds {} changes; with the world's own edits that is more than {MAX_EDITS_PER_WORLD}",
                    saved.ops.len()
                ),
            )
            .with_hint("run world_compact on the world, or clear the saved changes (world_settings save_world false, then true)"));
        }
        for (hash, bytes) in &saved.models {
            let m = crate::models::decode(bytes).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("saved model {hash}: {e}")))?;
            let (h, _) = self.models.put(m)?;
            if &h != hash {
                return Err(ApiError::new(
                    ErrorCode::Corrupt,
                    format!("saved model {hash} does not match its hash"),
                ));
            }
        }
        let n = saved.ops.len();
        self.commit_stored(SAVED_AUTHOR, Some("changes saved by the game"), saved.ops, n)?;
        Ok(n)
    }
}
