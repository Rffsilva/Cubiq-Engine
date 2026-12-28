//! Project copies: the server plays on a copy of the project, and each
//! client keeps a replica written from the server's snapshot.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Marks a folder as a copy made by the game (safe to overwrite).
pub const MARKER: &str = ".voxel/game-copy.txt";

/// Files a snapshot may hold, relative to the project root.
pub fn allowed_path(p: &str) -> bool {
    let ok_prefix = ["voxel.project.toml", "materials.toml", "cameras.toml"].contains(&p)
        || [
            "worlds/",
            "assets/models/",
            "assets/prefabs/",
            "assets/rigs/",
            "assets/sounds/",
            "assets/effects/",
            "assets/flares/",
            "assets/looks/",
            "assets/cutscenes/",
            "assets/ui/",
            "assets/dialogue/",
            "assets/quests/",
            "assets/textures/",
            "assets/fonts/",
        ]
        .iter()
        .any(|d| p.starts_with(d))
        // The dressed people rigs name; their meshes are made on the spot.
        || (p.starts_with("assets/people/") && p.ends_with(".json"))
        // Smooth models as they are drawn.
        || (p.starts_with("assets/clay/") && p.ends_with(".glb"));
    ok_prefix && !p.contains('\\') && !p.contains(':') && Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Files a game does not change while it runs: a player who has them needs
/// them only once (see [`crate::fetch`]).
pub fn is_asset(p: &str) -> bool {
    p.starts_with("assets/")
}

/// The first half of a file's BLAKE3 hash.
pub type Hash = [u8; 16];

pub fn hash(b: &[u8]) -> Hash {
    let mut h = [0u8; 16];
    h.copy_from_slice(&blake3::hash(b).as_bytes()[..16]);
    h
}

pub fn hex(h: &Hash) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Hash> {
    let mut h = [0u8; 16];
    let ok = s.len() == 32 && s.is_ascii() && (0..16).all(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map(|b| h[i] = b).is_ok());
    ok.then_some(h)
}

/// Flatten files into a list of (path, length) and one blob.
pub fn pack(files: Vec<(String, Vec<u8>)>) -> (Vec<(String, u64)>, Vec<u8>) {
    let mut list = Vec::with_capacity(files.len());
    let mut blob = Vec::new();
    for (p, b) in files {
        list.push((p, b.len() as u64));
        blob.extend(b);
    }
    (list, blob)
}

/// What a copy holds: per file its length, the time it was written and a
/// hash of its bytes, so the next start writes only what changed.
const MANIFEST: &str = ".voxel/game-copy.files";

/// Folders of a copy that are not part of the snapshot and stay: what
/// the game saves, and the copy's own bookkeeping.
const KEEP: &[&str] = &["saves", ".voxel"];

/// A file as the manifest knows it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Known {
    len: u64,
    modified: u128,
    hash: Hash,
}

fn read_manifest(dir: &Path) -> HashMap<String, Known> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(dir.join(MANIFEST)) else {
        return out;
    };
    for line in text.lines() {
        let mut it = line.splitn(4, '\t');
        let (Some(len), Some(modified), Some(hash), Some(path)) = (it.next(), it.next(), it.next(), it.next()) else {
            continue;
        };
        let (Ok(len), Ok(modified)) = (len.parse(), modified.parse()) else {
            continue;
        };
        let Some(h) = unhex(hash) else { continue };
        out.insert(path.to_string(), Known { len, modified, hash: h });
    }
    out
}

fn modified(p: &Path) -> Option<(u64, u128)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((m.len(), t))
}

/// Files fetched for a copy that is not written yet, each named by its hash.
pub fn got_dir(dir: &Path) -> PathBuf {
    dir.join(".voxel").join("got")
}

/// Where a player may have a game's files already.
pub struct Held {
    dir: PathBuf,
    known: HashMap<String, Known>,
    /// Other copies of the game: the installed one, an earlier visit's.
    others: Vec<PathBuf>,
}

impl Held {
    pub fn new(dir: &Path, others: &[PathBuf]) -> Self {
        Self {
            dir: dir.to_path_buf(),
            known: read_manifest(dir),
            others: others.to_vec(),
        }
    }

    /// The copy itself has it, unchanged since it was written.
    fn in_place(&self, path: &str, len: u64, h: &Hash) -> Option<Known> {
        let k = self.known.get(path).filter(|k| k.len == len && k.hash == *h)?;
        (modified(&self.dir.join(path)) == Some((k.len, k.modified))).then_some(*k)
    }

    /// Its bytes from anywhere else, checked.
    fn read(&self, path: &str, len: u64, h: &Hash) -> Option<Vec<u8>> {
        let got = got_dir(&self.dir).join(hex(h));
        std::iter::once(got)
            .chain(std::iter::once(&self.dir).chain(&self.others).map(|o| o.join(path)))
            .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == len))
            .find_map(|p| std::fs::read(p).ok().filter(|b| hash(b) == *h))
    }

    pub fn has(&self, path: &str, len: u64, h: &Hash) -> bool {
        self.in_place(path, len, h).is_some() || self.read(path, len, h).is_some()
    }
}

/// Refuse a folder that holds a real project.
pub fn check_copy(dir: &Path) -> Result<(), String> {
    if dir.join("voxel.project.toml").exists() && !dir.join(MARKER).exists() {
        return Err(format!(
            "{} holds a project that is not a game copy; use a new or empty folder",
            dir.display()
        ));
    }
    Ok(())
}

/// Every file under `dir` but the folders in [`KEEP`], relative, with `/`.
fn files_under(root: &Path, dir: &Path, top: bool, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if top && KEEP.contains(&name.as_str()) {
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => files_under(root, &p, false, out),
            Ok(_) => {
                if let Ok(rel) = p.strip_prefix(root) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
            Err(_) => {}
        }
    }
}

/// A file of a snapshot: path, length, and its bytes or the hash of one
/// this computer has.
type Part<'a> = (&'a str, u64, Result<&'a [u8], Hash>);

/// Make a game copy hold exactly a snapshot (besides what the game saves,
/// in `saves/`). Files the copy already holds unchanged are not written
/// again, so a large project starts quickly after its first start; the
/// rest is written on several threads. Refuses folders that hold a real
/// project.
pub fn write_copy(dir: &Path, from: &str, files: &[(String, u64)], blob: &[u8]) -> Result<(), String> {
    write_copy_held(dir, from, files, blob, &HashMap::new(), &[])
}

/// What [`write_copy_held`] says when a file it should have is not there.
pub const NOT_HELD: &str = "a file of the game is no longer here: ";

/// [`write_copy`] where the blob leaves out the files in `held` (path and
/// hash): they are in this copy already, were fetched for it, or are in one
/// of the `others`.
pub fn write_copy_held(
    dir: &Path,
    from: &str,
    files: &[(String, u64)],
    blob: &[u8],
    held: &HashMap<String, Hash>,
    others: &[PathBuf],
) -> Result<(), String> {
    let total: u64 = files.iter().filter(|f| !held.contains_key(&f.0)).map(|f| f.1).sum();
    if total != blob.len() as u64 {
        return Err("snapshot size mismatch".into());
    }
    if let Some((bad, _)) = files.iter().find(|f| !allowed_path(&f.0)) {
        return Err(format!("the snapshot holds a file outside the project layout: {bad}"));
    }
    check_copy(dir)?;
    let _ = std::fs::remove_dir_all(dir.join(".voxel/lock"));
    let _ = std::fs::remove_file(dir.join(".voxel/lock"));
    let here = Held::new(dir, others);
    // Gone while it is being written: a copy stopped half-way is
    // checked in full next time.
    let _ = std::fs::remove_file(dir.join(MANIFEST));
    let mut at = 0usize;
    let parts: Vec<Part> = files
        .iter()
        .map(|(p, len)| {
            if let Some(h) = held.get(p) {
                return (p.as_str(), *len, Err(*h));
            }
            let b = &blob[at..at + *len as usize];
            at += *len as usize;
            (p.as_str(), *len, Ok(b))
        })
        .collect();
    // Whatever the snapshot does not hold goes (also what the last game
    // wrote into its copy).
    let wanted: std::collections::HashSet<&str> = parts.iter().map(|p| p.0).collect();
    let mut present = Vec::new();
    files_under(dir, dir, true, &mut present);
    for p in present.iter().filter(|p| !wanted.contains(p.as_str())) {
        let _ = std::fs::remove_file(dir.join(p));
    }
    // Marked first: a copy that stops half-way is still a copy.
    let m = dir.join(MARKER);
    std::fs::create_dir_all(m.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(m, format!("{from}\n")).map_err(|e| e.to_string())?;
    let done = voxel_api::par::map(parts.len(), |i| -> Result<(String, Known), String> {
        let (path, len, bytes) = parts[i];
        let p = dir.join(path);
        let h = bytes.map_or_else(|h| h, hash);
        if let Some(k) = here.in_place(path, len, &h) {
            return Ok((path.to_string(), k));
        }
        let b = match bytes {
            Ok(b) => std::borrow::Cow::Borrowed(b),
            Err(h) => here.read(path, len, &h).ok_or_else(|| format!("{NOT_HELD}{path}"))?.into(),
        };
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, &b).map_err(|e| format!("{}: {e}", p.display()))?;
        let (len, modified) = modified(&p).unwrap_or((len, 0));
        Ok((path.to_string(), Known { len, modified, hash: h }))
    });
    let mut manifest = String::new();
    for r in done {
        let (path, k) = r?;
        manifest.push_str(&format!("{}\t{}\t{}\t{path}\n", k.len, k.modified, hex(&k.hash)));
    }
    std::fs::write(dir.join(MANIFEST), manifest).map_err(|e| e.to_string())?;
    // What was fetched is in its place now.
    let _ = std::fs::remove_dir_all(got_dir(dir));
    Ok(())
}

/// A game folder in use by this process: the operating system lets go
/// of it when the process ends, also when it is killed.
#[derive(Debug)]
pub struct DirLock {
    _file: std::fs::File,
}

/// A game folder under `base` that no running game uses (`<prefix>0`,
/// `<prefix>1`...), kept from game to game so a project's files are
/// written to it only once ([`write_copy`] writes what changed).
pub fn claim_dir(base: &Path, prefix: &str) -> Result<(std::path::PathBuf, DirLock), String> {
    std::fs::create_dir_all(base).map_err(|e| format!("{}: {e}", base.display()))?;
    for n in 0..256 {
        let lock = base.join(format!("{prefix}{n}.lock"));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .map_err(|e| format!("{}: {e}", lock.display()))?;
        if file.try_lock().is_ok() {
            return Ok((base.join(format!("{prefix}{n}")), DirLock { _file: file }));
        }
    }
    Err(format!("256 games are running in {}", base.display()))
}

/// Remove game folders older engines named after their process
/// (`<pid>-g<n>`, `<pid>-<n>-g<n>`) and left behind when they were
/// stopped: untouched for an hour, so no running game loses its folder.
pub fn sweep_old_dirs(base: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(base) else { return 0 };
    let old = |name: &str| {
        let Some((head, n)) = name.rsplit_once("-g") else { return false };
        !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
            && !head.is_empty()
            && head.bytes().all(|b| b.is_ascii_digit() || b == b'-')
            && head.as_bytes()[0].is_ascii_digit()
    };
    let hour = std::time::Duration::from_secs(3600);
    let mut gone = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let idle = e
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d > hour);
        if old(&name) && idle && e.path().is_dir() && std::fs::remove_dir_all(e.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_folders_are_shared_out_and_old_ones_swept() {
        let d = tempfile::tempdir().unwrap();
        let (a, _la) = claim_dir(d.path(), "game-").unwrap();
        let (b, lb) = claim_dir(d.path(), "game-").unwrap();
        assert_ne!(a, b);
        drop(lb);
        assert_eq!(claim_dir(d.path(), "game-").unwrap().0, b, "free again once let go");
        std::fs::create_dir_all(d.path().join("123-g4")).unwrap();
        std::fs::create_dir_all(d.path().join("server")).unwrap();
        // Fresh folders stay: only those left for an hour go.
        assert_eq!(sweep_old_dirs(d.path()), 0);
        assert!(d.path().join("server").exists());
    }

    /// Dev team issue #163: a second start writes only what changed, and
    /// the copy ends up holding exactly the snapshot (saves stay).
    #[test]
    fn copies_write_only_what_changed() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("copy");
        let files = |v: &str| {
            pack(vec![
                ("voxel.project.toml".to_string(), b"name = 'g'".to_vec()),
                ("assets/prefabs/a.toml".to_string(), b"a".to_vec()),
                ("assets/prefabs/b.toml".to_string(), v.as_bytes().to_vec()),
            ])
        };
        let (l, b) = files("one");
        write_copy(&dir, "s", &l, &b).unwrap();
        let a = dir.join("assets/prefabs/a.toml");
        let first = std::fs::metadata(&a).unwrap().modified().unwrap();
        // What a game leaves in its copy, and what it saves.
        std::fs::write(dir.join("assets/prefabs/stray.toml"), "x").unwrap();
        std::fs::create_dir_all(dir.join("saves")).unwrap();
        std::fs::write(dir.join("saves/p.json"), "{}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (l, b) = files("two");
        write_copy(&dir, "s", &l, &b).unwrap();
        assert_eq!(
            std::fs::metadata(&a).unwrap().modified().unwrap(),
            first,
            "unchanged: not written again"
        );
        assert_eq!(std::fs::read_to_string(dir.join("assets/prefabs/b.toml")).unwrap(), "two");
        assert!(!dir.join("assets/prefabs/stray.toml").exists());
        assert!(dir.join("saves/p.json").exists());
        // A file changed in the copy is put back.
        std::fs::write(&a, "changed by the game").unwrap();
        write_copy(&dir, "s", &l, &b).unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a");
    }

    #[test]
    fn paths_stay_inside_the_layout() {
        assert!(allowed_path("worlds/a/world.toml"));
        assert!(!allowed_path("worlds/../x"));
        assert!(!allowed_path("/etc/passwd"));
        assert!(!allowed_path("scripts/a.luau"));
        assert!(allowed_path("assets/people/ronin.json"));
        assert!(!allowed_path("assets/people/ronin.glb"));
        assert!(allowed_path("assets/clay/demon.glb"));
        assert!(!allowed_path("assets/clay/demon.clay"));
    }
}
