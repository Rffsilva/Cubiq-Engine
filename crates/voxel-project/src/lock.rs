//! One writer per project.
//!
//! An OS file lock on `.voxel/lock`: the operating system drops it when the
//! process exits or crashes, so a stale lock can never block a project. The
//! file also records who holds it, for the error message.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::{ProjectError, ProjectErrorKind, Result};

#[derive(Debug)]
pub struct ProjectLock {
    file: File,
    path: PathBuf,
}

impl ProjectLock {
    /// Take the lock, or explain who has it.
    pub fn acquire(path: &Path) -> Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| ProjectError::io(path, e))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let mut holder = String::new();
                let _ = file.read_to_string(&mut holder);
                let holder = holder.trim();
                return Err(ProjectError::new(
                    ProjectErrorKind::Locked,
                    format!(
                        "the project is open for writing in another process{}; it can be opened read-only meanwhile",
                        if holder.is_empty() { String::new() } else { format!(" ({holder})") }
                    ),
                ));
            }
            Err(TryLockError::Error(e)) => return Err(ProjectError::io(path, e)),
        }
        let info = format!("pid {} since {}", std::process::id(), crate::project::now_rfc3339());
        let _ = file.set_len(0);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.write_all(info.as_bytes());
        let _ = file.sync_all();
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_lock_fails_until_first_drops() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("lock");
        let a = ProjectLock::acquire(&p).unwrap();
        let e = ProjectLock::acquire(&p).unwrap_err();
        assert_eq!(e.kind, ProjectErrorKind::Locked);
        assert!(e.message.contains("pid"), "{}", e.message);
        drop(a);
        ProjectLock::acquire(&p).unwrap();
    }
}
