//! Crash-safe file writes and paths that cannot escape the project.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{ProjectError, ProjectErrorKind, Result};

/// Write `bytes` to `path` so that, after a crash at any point, the file
/// holds either its old contents or the new ones.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // Its own name each time: two threads may write the same file.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.tmp-{}-{n}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        sync_dir(dir);
        Ok(())
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(ProjectError::io(path, e));
    }
    Ok(())
}

/// Make a rename durable. Best effort: not every platform can open a
/// directory for syncing.
/// Flush a file that is already written to disk. Opened for writing: on
/// Windows, flushing (FlushFileBuffers) a read-only handle is "Access is
/// denied".
pub fn sync_file(path: &Path) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

pub fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

pub fn read_to_string(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| ProjectError::io(path, e))
}

pub fn create_dir_all(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| ProjectError::io(path, e))
}

/// Resolve a path given relative to the project root (as an agent would
/// pass it) to a path inside the root. Absolute paths, `..` and symlinks
/// that lead out of the project are refused. The target need not exist.
pub fn resolve_inside(root: &Path, rel: &str) -> Result<PathBuf> {
    let outside = || {
        ProjectError::new(
            ProjectErrorKind::OutsideProject,
            format!("path '{rel}' must be relative to the project folder and stay inside it"),
        )
    };
    let p = Path::new(rel);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return Err(outside()),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(outside());
    }
    let root_real = fs::canonicalize(root).map_err(|e| ProjectError::io(root, e))?;
    // Walk down the existing part of the path and check each real location,
    // so a symlink inside the project cannot point outside it.
    let mut cur = root_real.clone();
    for c in out.components() {
        cur.push(c);
        match fs::symlink_metadata(&cur) {
            Ok(_) => {
                let real = fs::canonicalize(&cur).map_err(|e| ProjectError::io(&cur, e))?;
                if !real.starts_with(&root_real) {
                    return Err(outside());
                }
                cur = real;
            }
            // The rest does not exist yet, so there is nothing more to follow.
            Err(_) => break,
        }
    }
    Ok(root_real.join(out))
}

/// Files and bytes a [`copy_dir`] copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CopyStats {
    pub files: u64,
    pub bytes: u64,
}

/// Copy the folder `src` into `dst` (created if missing), recursively.
/// `skip` sees each entry's path relative to `src` and leaves out those it
/// returns true for. Symbolic links are left out too: a copy never reaches
/// outside the folder. Each copied file is flushed to disk.
pub fn copy_dir(src: &Path, dst: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<CopyStats> {
    let mut stats = CopyStats::default();
    copy_dir_inner(src, dst, Path::new(""), skip, &mut stats)?;
    sync_dir(dst);
    Ok(stats)
}

fn copy_dir_inner(src: &Path, dst: &Path, rel: &Path, skip: &dyn Fn(&Path) -> bool, stats: &mut CopyStats) -> Result<()> {
    create_dir_all(dst)?;
    let rd = fs::read_dir(src).map_err(|e| ProjectError::io(src, e))?;
    let mut ents: Vec<_> = rd.flatten().collect();
    ents.sort_by_key(|e| e.file_name());
    for ent in ents {
        let name = ent.file_name();
        let r = rel.join(&name);
        if skip(&r) {
            continue;
        }
        let from = ent.path();
        let to = dst.join(&name);
        let ft = ent.file_type().map_err(|e| ProjectError::io(&from, e))?;
        if ft.is_dir() {
            copy_dir_inner(&from, &to, &r, skip, stats)?;
        } else if ft.is_file() {
            let n = fs::copy(&from, &to).map_err(|e| ProjectError::io(&from, e))?;
            sync_file(&to).map_err(|e| ProjectError::io(&to, e))?;
            stats.files += 1;
            stats.bytes += n;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.toml");
        atomic_write(&p, b"one").unwrap();
        atomic_write(&p, b"two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        // No temporary files left behind.
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn copy_dir_skips_and_counts() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("a/b")).unwrap();
        fs::create_dir_all(src.join("skip-me")).unwrap();
        fs::write(src.join("top.txt"), "12345").unwrap();
        fs::write(src.join("a/b/deep.txt"), "xy").unwrap();
        fs::write(src.join("skip-me/x"), "no").unwrap();
        let dst = d.path().join("dst");
        let s = copy_dir(&src, &dst, &|p| p == Path::new("skip-me")).unwrap();
        assert_eq!(s, CopyStats { files: 2, bytes: 7 });
        assert_eq!(fs::read_to_string(dst.join("a/b/deep.txt")).unwrap(), "xy");
        assert!(!dst.join("skip-me").exists());
    }

    #[test]
    fn paths_stay_inside() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        fs::create_dir(root.join("renders")).unwrap();
        assert!(resolve_inside(root, "renders/a.png").is_ok());
        assert!(resolve_inside(root, "./new/b.png").is_ok());
        for bad in ["../x", "/etc/passwd", "renders/../../x", "", "."] {
            let e = resolve_inside(root, bad).unwrap_err();
            assert_eq!(e.kind, ProjectErrorKind::OutsideProject, "{bad}");
        }
        #[cfg(unix)]
        {
            let out = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(out.path(), root.join("link")).unwrap();
            assert!(resolve_inside(root, "link/x.png").is_err());
        }
    }
}
