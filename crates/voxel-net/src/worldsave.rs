//! Saved worlds: the changes players and scripts made to a world while a
//! game ran, kept in the game folder when the world's `save_world`
//! setting is on (see `voxel_api::session::playsave`).
//!
//! `saves/worlds/<world>.json` holds the edits; the models they place
//! (pieces that broke off are erased with one) are kept beside it in
//! `saves/worlds/<world>.models/<hash>.vxm`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use voxel_api::ops::StoredOp;
use voxel_api::session::playsave::PlayEdits;

/// The save file's format number.
pub const FORMAT: u32 = 1;

/// `saves/worlds/<world>.json`.
#[derive(Serialize, Deserialize, schemars::JsonSchema)]
pub struct File {
    format: u32,
    world: String,
    ops: Vec<StoredOp>,
}

/// The folder of saved worlds inside a server's game folder.
pub fn dir(game_dir: &Path) -> PathBuf {
    game_dir.join("saves").join("worlds")
}

/// The save file of `world` (a checked world name).
pub fn path(game_dir: &Path, world: &str) -> PathBuf {
    dir(game_dir).join(format!("{world}.json"))
}

fn models_dir(game_dir: &Path, world: &str) -> PathBuf {
    dir(game_dir).join(format!("{world}.models"))
}

/// Read the saved changes of `world`; none saved is `Ok(None)`. A file
/// that cannot be read is moved aside as `<file>.bad` and the error says
/// so (the game then starts from the world as built).
pub fn load(game_dir: &Path, world: &str) -> Result<Option<PlayEdits>, String> {
    let p = path(game_dir, world);
    let bytes = match std::fs::read(&p) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    let bad = |why: String| {
        let aside = p.with_extension("json.bad");
        let _ = std::fs::rename(&p, &aside);
        format!(
            "the saved world '{world}' could not be read ({why}); it was moved to {} and the world starts as built",
            aside.display()
        )
    };
    let f: File = serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?;
    if f.format != FORMAT {
        return Err(bad(format!("format {} where {FORMAT} was expected", f.format)));
    }
    let mut models = Vec::new();
    for h in f.ops.iter().filter_map(StoredOp::model) {
        if models.iter().any(|(m, _): &(String, Vec<u8>)| m == h) {
            continue;
        }
        let mp = models_dir(game_dir, world).join(format!("{h}.vxm"));
        let b = std::fs::read(&mp).map_err(|e| bad(format!("{}: {e}", mp.display())))?;
        models.push((h.to_string(), b));
    }
    Ok(Some(PlayEdits { ops: f.ops, models }))
}

/// Write the changes of `world` (the file is replaced in one step; models
/// are written first, so a file never names a model that is missing).
pub fn save(game_dir: &Path, world: &str, edits: &PlayEdits) -> Result<(), String> {
    let d = dir(game_dir);
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    if !edits.models.is_empty() {
        let md = models_dir(game_dir, world);
        std::fs::create_dir_all(&md).map_err(|e| format!("{}: {e}", md.display()))?;
        for (h, b) in &edits.models {
            let mp = md.join(format!("{h}.vxm"));
            if !mp.exists() {
                voxel_project::fsutil::atomic_write(&mp, b).map_err(|e| e.to_string())?;
            }
        }
    }
    let f = File {
        format: FORMAT,
        world: world.to_string(),
        ops: edits.ops.clone(),
    };
    let bytes = serde_json::to_vec(&f).map_err(|e| e.to_string())?;
    voxel_project::fsutil::atomic_write(&path(game_dir, world), &bytes).map_err(|e| e.to_string())
}

/// Forget the saved changes of `world`, or of every world when `None`.
/// Returns whether anything was removed.
pub fn clear(game_dir: &Path, world: Option<&str>) -> Result<bool, String> {
    let rm = |p: PathBuf| -> Result<bool, String> {
        let r = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
        match r {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    };
    match world {
        Some(w) => {
            let a = rm(path(game_dir, w))?;
            let b = rm(models_dir(game_dir, w))?;
            Ok(a || b)
        }
        None => rm(dir(game_dir)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voxel_api::ops::ShapeSpec;

    #[test]
    fn saves_load_back_and_bad_files_are_put_aside() {
        let d = tempfile::tempdir().unwrap();
        assert!(load(d.path(), "w").unwrap().is_none());
        let edits = PlayEdits {
            ops: vec![StoredOp::Carve {
                shape: ShapeSpec::Sphere {
                    center: [1.0, 2.0, 3.0],
                    radius: 1.0,
                },
            }],
            models: Vec::new(),
        };
        save(d.path(), "w", &edits).unwrap();
        let back = load(d.path(), "w").unwrap().unwrap();
        assert_eq!(back.ops, edits.ops);
        assert!(clear(d.path(), Some("w")).unwrap());
        assert!(load(d.path(), "w").unwrap().is_none());
        std::fs::write(path(d.path(), "w"), "not json").unwrap();
        let e = load(d.path(), "w").unwrap_err();
        assert!(e.contains("moved to"), "{e}");
        assert!(load(d.path(), "w").unwrap().is_none(), "the bad file is out of the way");
    }
}
