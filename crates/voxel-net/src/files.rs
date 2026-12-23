//! Project copies: the server plays on a copy of the project, and each
//! client keeps a replica written from the server's snapshot.

use std::path::Path;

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

/// Replace a game copy's contents with a snapshot. Refuses folders that
/// hold a real project.
pub fn write_copy(dir: &Path, from: &str, files: &[(String, u64)], blob: &[u8]) -> Result<(), String> {
    let total: u64 = files.iter().map(|f| f.1).sum();
    if total != blob.len() as u64 {
        return Err("snapshot size mismatch".into());
    }
    if let Some((bad, _)) = files.iter().find(|f| !allowed_path(&f.0)) {
        return Err(format!("the snapshot holds a file outside the project layout: {bad}"));
    }
    if dir.join("voxel.project.toml").exists() && !dir.join(MARKER).exists() {
        return Err(format!(
            "{} holds a project that is not a game copy; use a new or empty folder",
            dir.display()
        ));
    }
    for d in ["worlds", "assets/models", "assets/prefabs", "assets/clay", ".voxel/lock"] {
        let _ = std::fs::remove_dir_all(dir.join(d));
    }
    let mut at = 0usize;
    for (path, len) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, &blob[at..at + *len as usize]).map_err(|e| format!("{}: {e}", p.display()))?;
        at += *len as usize;
    }
    let m = dir.join(MARKER);
    std::fs::create_dir_all(m.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(m, format!("{from}\n")).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
