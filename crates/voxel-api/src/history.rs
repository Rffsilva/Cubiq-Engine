//! Which edit entries are in effect, derived only from the journal.
//!
//! Undo and redo are per author, so in a shared session one person (or
//! agent) never undoes another's work. The state is a pure function of the
//! journal entries, so the live session, a reopened project and (later) a
//! multiplayer client that receives the same entries all agree.

use std::collections::HashMap;

use voxel_project::journal::Entry;

use crate::error::{ApiError, ApiResult};
use crate::ops::{Record, StoredOp};

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub seq: u64,
    pub author: String,
    pub time: String,
    pub label: Option<String>,
    pub ops: Vec<StoredOp>,
    pub active: bool,
}

/// A journal entry that is not an edit: undo, redo, checkpoint or revert.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub seq: u64,
    pub author: String,
    pub time: String,
    pub kind: StepKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepKind {
    /// Turned off edit entry `target`.
    Undo {
        target: u64,
    },
    /// Turned edit entry `target` back on.
    Redo {
        target: u64,
    },
    Checkpoint {
        name: String,
    },
    /// Turned off every edit after entry `to`.
    Revert {
        to: u64,
    },
}

#[derive(Clone, Debug, Default)]
pub struct History {
    /// Edit entries in journal order.
    pub groups: Vec<Group>,
    /// The other entries (undo, redo, checkpoint, revert) in journal order,
    /// so readers can say what happened since a given entry.
    pub steps: Vec<Step>,
    /// Checkpoint name -> the journal sequence number it was taken at.
    pub checkpoints: Vec<(String, u64)>,
    redo: HashMap<String, Vec<u64>>,
    last_seq: u64,
}

impl History {
    pub fn from_entries(entries: &[Entry<Record>]) -> ApiResult<Self> {
        let mut h = History::default();
        for e in entries {
            h.apply(e)?;
        }
        Ok(h)
    }

    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    fn group_mut(&mut self, seq: u64) -> Option<&mut Group> {
        self.groups.binary_search_by_key(&seq, |g| g.seq).ok().map(|i| &mut self.groups[i])
    }

    /// Fold one journal entry in. Errors mean the journal contradicts
    /// itself (an undo of something that is not active, for example).
    pub fn apply(&mut self, e: &Entry<Record>) -> ApiResult<()> {
        let bad = |m: String| ApiError::new(crate::error::ErrorCode::Corrupt, format!("journal entry {}: {m}", e.seq));
        match &e.record {
            Record::Edit { label, ops } => {
                self.groups.push(Group {
                    seq: e.seq,
                    author: e.author.clone(),
                    time: e.time.clone(),
                    label: label.clone(),
                    ops: ops.clone(),
                    active: true,
                });
                self.redo.remove(&e.author);
            }
            Record::Undo { target } => {
                let author = e.author.clone();
                let g = self
                    .group_mut(*target)
                    .ok_or_else(|| bad(format!("undo of unknown entry {target}")))?;
                if !g.active || g.author != author {
                    return Err(bad(format!("undo of entry {target}, which is not an active edit by {author}")));
                }
                g.active = false;
                self.redo.entry(author).or_default().push(*target);
            }
            Record::Redo { target } => {
                let stack = self.redo.entry(e.author.clone()).or_default();
                if stack.last() != Some(target) {
                    return Err(bad(format!("redo of entry {target}, which is not next to redo")));
                }
                stack.pop();
                let g = self
                    .group_mut(*target)
                    .ok_or_else(|| bad(format!("redo of unknown entry {target}")))?;
                g.active = true;
            }
            Record::Checkpoint { name } => self.checkpoints.push((name.clone(), e.seq)),
            Record::Revert { to } => {
                for g in self.groups.iter_mut().filter(|g| g.seq > *to) {
                    g.active = false;
                }
                self.redo.clear();
            }
        }
        let kind = match &e.record {
            Record::Edit { .. } => None,
            Record::Undo { target } => Some(StepKind::Undo { target: *target }),
            Record::Redo { target } => Some(StepKind::Redo { target: *target }),
            Record::Checkpoint { name } => Some(StepKind::Checkpoint { name: name.clone() }),
            Record::Revert { to } => Some(StepKind::Revert { to: *to }),
        };
        if let Some(kind) = kind {
            self.steps.push(Step {
                seq: e.seq,
                author: e.author.clone(),
                time: e.time.clone(),
                kind,
            });
        }
        self.last_seq = e.seq;
        Ok(())
    }

    /// The entry an undo by `author` would turn off.
    pub fn undo_target(&self, author: &str) -> Option<u64> {
        self.groups.iter().rev().find(|g| g.active && g.author == author).map(|g| g.seq)
    }

    pub fn redo_target(&self, author: &str) -> Option<u64> {
        self.redo.get(author).and_then(|s| s.last().copied())
    }

    pub fn active_ops(&self) -> impl Iterator<Item = &StoredOp> {
        self.groups.iter().filter(|g| g.active).flat_map(|g| g.ops.iter())
    }

    pub fn active_op_count(&self) -> usize {
        self.groups.iter().filter(|g| g.active).map(|g| g.ops.len()).sum()
    }

    pub fn checkpoint(&self, name: &str) -> Option<u64> {
        self.checkpoints.iter().rev().find(|c| c.0 == name).map(|c| c.1)
    }
}
