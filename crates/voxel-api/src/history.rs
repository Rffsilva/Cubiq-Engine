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

/// A revert entry: which edit entries it turned off. Its author can undo
/// it (the entries come back on) and redo it, like an edit.
#[derive(Clone, Debug, PartialEq)]
pub struct RevertGroup {
    pub seq: u64,
    pub author: String,
    pub to: u64,
    pub turned_off: Vec<u64>,
    /// False once undone.
    pub active: bool,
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
    /// Checkpoint entry -> the note saved with it.
    pub checkpoint_notes: HashMap<u64, String>,
    /// Revert entries in journal order.
    pub reverts: Vec<RevertGroup>,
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

    fn revert_index(&self, seq: u64) -> Option<usize> {
        self.reverts.binary_search_by_key(&seq, |r| r.seq).ok()
    }

    /// The revert entry `seq`, if it is one.
    pub fn revert(&self, seq: u64) -> Option<&RevertGroup> {
        self.revert_index(seq).map(|i| &self.reverts[i])
    }

    /// Edit entries an undo or redo of `target` switches: the entry itself,
    /// or for a revert entry the edits it turned off.
    pub fn groups_switched_by(&self, target: u64) -> Vec<u64> {
        match self.revert(target) {
            Some(r) => r.turned_off.clone(),
            None => vec![target],
        }
    }

    fn set_active(&mut self, seqs: &[u64], on: bool) {
        for s in seqs {
            if let Some(g) = self.group_mut(*s) {
                g.active = on;
            }
        }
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
            Record::Undo { target } if self.revert_index(*target).is_some() => {
                let i = self.revert_index(*target).expect("checked");
                let r = &mut self.reverts[i];
                if !r.active || r.author != e.author {
                    return Err(bad(format!(
                        "undo of revert {target}, which is not an active revert by {}",
                        e.author
                    )));
                }
                r.active = false;
                // Edits a later revert still in effect covers stay off.
                let covered = self.reverts[i + 1..].iter().filter(|r| r.active).map(|r| r.to).min();
                let back: Vec<u64> = self.reverts[i]
                    .turned_off
                    .iter()
                    .copied()
                    .filter(|s| covered.is_none_or(|to| *s <= to))
                    .collect();
                self.set_active(&back, true);
                self.redo.entry(e.author.clone()).or_default().push(*target);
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
                if let Some(i) = self.revert_index(*target) {
                    self.reverts[i].active = true;
                    let off = self.reverts[i].turned_off.clone();
                    self.set_active(&off, false);
                } else {
                    let g = self
                        .group_mut(*target)
                        .ok_or_else(|| bad(format!("redo of unknown entry {target}")))?;
                    g.active = true;
                }
            }
            Record::Checkpoint { name, note } => {
                self.checkpoints.push((name.clone(), e.seq));
                if let Some(n) = note {
                    self.checkpoint_notes.insert(e.seq, n.clone());
                }
            }
            Record::Revert { to } => {
                let mut turned_off = Vec::new();
                for g in self.groups.iter_mut().filter(|g| g.seq > *to && g.active) {
                    g.active = false;
                    turned_off.push(g.seq);
                }
                self.reverts.push(RevertGroup {
                    seq: e.seq,
                    author: e.author.clone(),
                    to: *to,
                    turned_off,
                    active: true,
                });
                self.redo.clear();
            }
        }
        let kind = match &e.record {
            Record::Edit { .. } => None,
            Record::Undo { target } => Some(StepKind::Undo { target: *target }),
            Record::Redo { target } => Some(StepKind::Redo { target: *target }),
            Record::Checkpoint { name, .. } => Some(StepKind::Checkpoint { name: name.clone() }),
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

    /// The entry an undo by `author` would turn off: their latest edit or
    /// revert still in effect.
    pub fn undo_target(&self, author: &str) -> Option<u64> {
        let g = self.groups.iter().rev().find(|g| g.active && g.author == author).map(|g| g.seq);
        let r = self.reverts.iter().rev().find(|r| r.active && r.author == author).map(|r| r.seq);
        g.max(r)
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

    /// Forget the ops in effect marked false, in the order of
    /// [`Self::active_ops`] (see [`crate::Session::set_durable`]).
    pub(crate) fn keep_ops(&mut self, keep: &[bool]) {
        let mut k = keep.iter();
        for g in self.groups.iter_mut().filter(|g| g.active) {
            g.ops.retain(|_| k.next().copied().unwrap_or(true));
        }
    }

    pub fn checkpoint(&self, name: &str) -> Option<u64> {
        self.checkpoints.iter().rev().find(|c| c.0 == name).map(|c| c.1)
    }
}
