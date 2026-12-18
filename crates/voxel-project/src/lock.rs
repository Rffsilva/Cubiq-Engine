//! One writer per project.
//!
//! An OS file lock on `.voxel/lock`: the operating system drops it when the
//! process exits or crashes, so a stale lock can never block a project.
//! Who holds it is recorded for the error message in `<lock>.owner`, a
//! separate file: Windows locks are mandatory, so other processes cannot
//! read the locked file itself.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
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
                let holder = std::fs::read_to_string(owner_path(path)).unwrap_or_default();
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
        let _ = std::fs::write(owner_path(path), &info);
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

/// `<lock>.owner`: who holds the lock.
fn owner_path(lock: &Path) -> PathBuf {
    let mut name = lock.file_name().unwrap_or_default().to_os_string();
    name.push(".owner");
    lock.with_file_name(name)
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(owner_path(&self.path));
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
