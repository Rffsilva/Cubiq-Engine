//! Append-only log of changes, one JSON object per line.
//!
//! Each line is written with a single `write` and synced before the call
//! returns, so after a crash the file holds every acknowledged entry plus,
//! at worst, part of the one being written. That torn tail has no final
//! newline; [`Journal::open`] cuts it off and says so. A complete line that
//! does not parse is real damage and is reported, never skipped.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{ProjectError, Result};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry<T> {
    /// 1, 2, 3, ... with no gaps.
    pub seq: u64,
    /// RFC 3339, UTC. Informational only: replay never reads it.
    pub time: String,
    /// Who made the change (an MCP client, the viewer, a script).
    pub author: String,
    pub record: T,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenReport {
    /// Bytes of a torn last line that were cut off.
    pub truncated_bytes: usize,
}

pub struct Journal<T> {
    path: PathBuf,
    file: Option<File>,
    last_seq: u64,
    /// Sync each entry to disk before `append` returns (the default).
    durable: bool,
    _t: PhantomData<fn() -> T>,
}

impl<T: Serialize + DeserializeOwned> Journal<T> {
    /// Open (creating if missing) and read every entry. `writable` false
    /// never modifies the file, even to cut a torn tail.
    pub fn open(path: &Path, writable: bool) -> Result<(Self, Vec<Entry<T>>, OpenReport)> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(ProjectError::io(path, e)),
        };
        let complete = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let mut report = OpenReport::default();
        if complete < bytes.len() {
            report.truncated_bytes = bytes.len() - complete;
            log::warn!(
                "{}: dropped {} bytes of an entry that was being written when the program stopped",
                path.display(),
                report.truncated_bytes
            );
        }
        let text = std::str::from_utf8(&bytes[..complete]).map_err(|e| ProjectError::corrupt(path, format!("not UTF-8: {e}")))?;
        let mut entries: Vec<Entry<T>> = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let e: Entry<T> = serde_json::from_str(line).map_err(|e| ProjectError::corrupt(path, format!("line {}: {e}", i + 1)))?;
            let want = entries.last().map_or(1, |p| p.seq + 1);
            if e.seq != want {
                return Err(ProjectError::corrupt(
                    path,
                    format!("line {}: entry {} where {} was expected", i + 1, e.seq, want),
                ));
            }
            entries.push(e);
        }
        let file = if writable {
            let f = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(path)
                .map_err(|e| ProjectError::io(path, e))?;
            if report.truncated_bytes > 0 {
                f.set_len(complete as u64).map_err(|e| ProjectError::io(path, e))?;
                f.sync_all().map_err(|e| ProjectError::io(path, e))?;
            }
            Some(f)
        } else {
            None
        };
        let last_seq = entries.last().map_or(0, |e| e.seq);
        Ok((
            Self {
                path: path.to_path_buf(),
                file,
                last_seq,
                durable: true,
                _t: PhantomData,
            },
            entries,
            report,
        ))
    }

    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_writable(&self) -> bool {
        self.file.is_some()
    }

    /// Whether each entry is synced to disk before `append` returns. A
    /// game's throwaway copy of a world turns this off: a sync takes
    /// milliseconds, and a game that changes the world many times a
    /// second keeps what must last in its save files instead.
    pub fn set_durable(&mut self, durable: bool) {
        self.durable = durable;
    }

    /// Append one entry and make it durable. Returns it as written.
    pub fn append(&mut self, author: &str, record: T) -> Result<Entry<T>> {
        let Some(file) = self.file.as_mut() else {
            return Err(ProjectError::new(crate::ProjectErrorKind::Locked, "the project is open read-only"));
        };
        let entry = Entry {
            seq: self.last_seq + 1,
            time: crate::project::now_rfc3339(),
            author: author.to_string(),
            record,
        };
        let mut line = serde_json::to_vec(&entry).map_err(|e| ProjectError::corrupt(&self.path, e))?;
        line.push(b'\n');
        use std::io::Seek;
        file.seek(std::io::SeekFrom::End(0)).map_err(|e| ProjectError::io(&self.path, e))?;
        file.write_all(&line).map_err(|e| ProjectError::io(&self.path, e))?;
        if self.durable {
            file.sync_data().map_err(|e| ProjectError::io(&self.path, e))?;
        }
        self.last_seq = entry.seq;
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Rec {
        n: i64,
        s: String,
    }

    fn rec(n: i64) -> Rec {
        Rec {
            n,
            s: format!("r{n}\nwith newline"),
        }
    }

    #[test]
    fn append_and_reopen() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("j.jsonl");
        let (mut j, e, _) = Journal::<Rec>::open(&p, true).unwrap();
        assert!(e.is_empty());
        for n in 0..5 {
            j.append("test", rec(n)).unwrap();
        }
        drop(j);
        let (j, e, r) = Journal::<Rec>::open(&p, true).unwrap();
        assert_eq!(r.truncated_bytes, 0);
        assert_eq!(e.len(), 5);
        assert_eq!(e[4].record, rec(4));
        assert_eq!(j.last_seq(), 5);
    }

    #[test]
    fn read_only_refuses_append() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("j.jsonl");
        let (mut j, _, _) = Journal::<Rec>::open(&p, false).unwrap();
        assert!(j.append("x", rec(1)).is_err());
        assert!(!p.exists());
    }

    #[test]
    fn corrupt_middle_line_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("j.jsonl");
        let (mut j, _, _) = Journal::<Rec>::open(&p, true).unwrap();
        j.append("a", rec(1)).unwrap();
        j.append("a", rec(2)).unwrap();
        drop(j);
        let mut s = std::fs::read_to_string(&p).unwrap();
        s = s.replacen("\"n\":1", "\"n\":oops", 1);
        std::fs::write(&p, s).unwrap();
        let e = Journal::<Rec>::open(&p, true).err().unwrap();
        assert_eq!(e.kind, crate::ProjectErrorKind::Corrupt);
        assert!(e.message.contains("line 1"), "{}", e.message);
    }

    proptest! {
        /// Cut the file at any byte, as a crash mid-write would: opening
        /// keeps exactly the entries whose line was complete, and appending
        /// afterwards continues the sequence.
        #[test]
        fn any_crash_point_recovers(n in 1usize..12, cut_frac in 0.0f64..1.0) {
            let d = tempfile::tempdir().unwrap();
            let p = d.path().join("j.jsonl");
            let (mut j, _, _) = Journal::<Rec>::open(&p, true).unwrap();
            for i in 0..n {
                j.append("a", rec(i as i64)).unwrap();
            }
            drop(j);
            let full = std::fs::read(&p).unwrap();
            let cut = ((full.len() as f64) * cut_frac) as usize;
            std::fs::write(&p, &full[..cut]).unwrap();
            let complete_lines = full[..cut].iter().filter(|&&b| b == b'\n').count();
            let (mut j, e, r) = Journal::<Rec>::open(&p, true).unwrap();
            prop_assert_eq!(e.len(), complete_lines);
            prop_assert_eq!(r.truncated_bytes > 0, !full[..cut].is_empty() && full[cut - 1] != b'\n');
            j.append("b", rec(99)).unwrap();
            drop(j);
            let (_, e, r) = Journal::<Rec>::open(&p, true).unwrap();
            prop_assert_eq!(r.truncated_bytes, 0);
            prop_assert_eq!(e.len(), complete_lines + 1);
            prop_assert_eq!(e.last().unwrap().seq as usize, complete_lines + 1);
        }
    }
}
