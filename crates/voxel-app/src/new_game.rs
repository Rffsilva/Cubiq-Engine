//! `voxel new`: a new game project, ready for Claude Code.
//!
//! Makes the project (manifest, a first world, a spawn point and a starter
//! script) and the files that let a fresh Claude Code session build it:
//! `CLAUDE.md` (how to work on the game), `.mcp.json` (the `voxel` MCP
//! server for this folder), `.claude/settings.json` (that server switched
//! on), plus `README.md`, `.gitignore` and a git repository.

use std::path::{Path, PathBuf};

use voxel_api::session::entities::EntityPlace;
use voxel_api::{Cancel, Session, SessionConfig};

const CLAUDE_MD: &str = include_str!("../templates/new-game/CLAUDE.md");
const README_MD: &str = include_str!("../templates/new-game/README.md");
const GITIGNORE: &str = include_str!("../templates/new-game/gitignore");
const MAIN_LUAU: &str = include_str!("../templates/new-game/main.luau");

#[derive(clap::Args, Debug, Clone)]
pub struct NewArgs {
    /// Folder to create. Its name (lowercase letters, digits, - and _)
    /// becomes the project name.
    pub path: PathBuf,
    /// Generator of the first world: terrain (hills and valleys), flat
    /// (hand-built levels), forest, city or empty.
    #[arg(long, default_value = "terrain")]
    pub generator: String,
    /// Seed of the first world.
    #[arg(long, default_value_t = 1)]
    pub seed: u32,
    /// One line about the game.
    #[arg(long, default_value = "")]
    pub description: String,
    /// Display name used in the window title and docs (default: from the
    /// folder name, "my-game" -> "My Game").
    #[arg(long)]
    pub title: Option<String>,
    /// Do not run `git init`.
    #[arg(long)]
    pub no_git: bool,
}

pub fn run(a: &NewArgs) -> i32 {
    match create(a) {
        Ok(report) => {
            println!("{report}");
            0
        }
        Err(e) => {
            eprintln!("voxel new: {e}");
            2
        }
    }
}

/// "my-cool_game" -> "My Cool Game".
pub fn title_from(name: &str) -> String {
    name.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The command `.mcp.json` runs. Claude Code expands `${HOME}`, so a
/// binary from the installer is written in a form that works for anyone
/// who clones the game; any other binary by its full path.
pub fn mcp_command(exe: Option<&Path>, home: Option<&Path>) -> String {
    // Claude Code expands ${VAR} in .mcp.json. Windows has no HOME.
    let installed = if cfg!(windows) {
        "${USERPROFILE}/.voxel/bin/voxel.exe".to_string()
    } else {
        "${HOME}/.voxel/bin/voxel".to_string()
    };
    match (exe, home) {
        (Some(e), Some(h)) if e.starts_with(h.join(".voxel").join("bin")) => installed,
        (Some(e), _) => e.display().to_string(),
        (None, _) => installed,
    }
}

pub fn mcp_json(command: &str) -> String {
    let v = serde_json::json!({
        "mcpServers": {
            "voxel": {
                "command": command,
                "args": ["mcp", "--project", "."]
            }
        }
    });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

const CLAUDE_SETTINGS: &str = r#"{
  "enabledMcpjsonServers": ["voxel"],
  "permissions": {
    "allow": ["mcp__voxel"]
  }
}
"#;

fn fill(template: &str, title: &str, name: &str) -> String {
    template
        .replace("{{title}}", title)
        .replace("{{name}}", name)
        .replace("{{engine}}", voxel_api::session::ENGINE_VERSION)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn create(a: &NewArgs) -> Result<String, String> {
    let root = if a.path.is_absolute() {
        a.path.clone()
    } else {
        std::env::current_dir().map_err(|e| e.to_string())?.join(&a.path)
    };
    if root.exists() && root.read_dir().map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(format!(
            "{} already exists and is not empty; pick a new folder name",
            root.display()
        ));
    }
    let mut s = Session::new(SessionConfig::default());
    let info = s
        .project_create(&root.to_string_lossy(), None, &a.description)
        .map_err(|e| e.to_string())?;
    let name = info.name.clone();
    let title = a.title.clone().unwrap_or_else(|| title_from(&name));

    s.world_create("main", &a.generator, &serde_json::Value::Null, a.seed, "The first level", true)
        .map_err(|e| e.to_string())?;
    // A spawn point on the ground at the origin, so the game is playable
    // at once.
    let ground = s
        .ground_height(&[[0.0, 0.0]], &Cancel::default())
        .ok()
        .and_then(|g| g.first().and_then(|p| p.height))
        .unwrap_or(0.0);
    let spawn: EntityPlace = serde_json::from_value(serde_json::json!({"kind": "spawn", "name": "start", "pos": [0.0, ground, 0.0]}))
        .map_err(|e| e.to_string())?;
    s.entity_place(&spawn).map_err(|e| e.to_string())?;
    s.script_write("main", &fill(MAIN_LUAU, &title, &name)).map_err(|e| e.to_string())?;
    s.close();

    write(&root.join("CLAUDE.md"), &fill(CLAUDE_MD, &title, &name))?;
    write(&root.join("README.md"), &fill(README_MD, &title, &name))?;
    write(&root.join(".gitignore"), GITIGNORE)?;
    let exe = std::env::current_exe().ok();
    let home = crate::platform::home_dir();
    write(&root.join(".mcp.json"), &mcp_json(&mcp_command(exe.as_deref(), home.as_deref())))?;
    write(&root.join(".claude").join("settings.json"), CLAUDE_SETTINGS)?;

    let git = if a.no_git {
        "no git repository (--no-git)".to_string()
    } else {
        match std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status() {
            Ok(st) if st.success() => "a git repository (nothing committed yet)".to_string(),
            _ => "no git repository (git is not installed; that's fine)".to_string(),
        }
    };

    let dir = a.path.display();
    Ok(format!(
        "Made the game \"{title}\" in {}:\n\
         - world \"main\" ({} generator) with a spawn point\n\
         - scripts/main.luau, a starter script\n\
         - CLAUDE.md, .mcp.json and .claude/settings.json for Claude Code\n\
         - {git}\n\
         \n\
         Next:\n\
         \x20 cd {dir}\n\
         \x20 voxel play .      play it now\n\
         \x20 voxel edit .      look around and build by hand\n\
         \x20 claude            start Claude Code here; it reads CLAUDE.md and uses the voxel tools",
        root.display(),
        a.generator,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        assert_eq!(title_from("my-cool_game"), "My Cool Game");
        assert_eq!(title_from("arena"), "Arena");
    }

    #[test]
    fn mcp_command_prefers_portable_path() {
        if cfg!(windows) {
            let home = Path::new(r"C:\Users\sam");
            let exe = home.join(r".voxel\bin\voxel.exe");
            assert_eq!(mcp_command(Some(&exe), Some(home)), "${USERPROFILE}/.voxel/bin/voxel.exe");
            let dev = Path::new(r"C:\src\engine\target\release\voxel.exe");
            assert_eq!(mcp_command(Some(dev), Some(home)), r"C:\src\engine\target\release\voxel.exe");
        } else {
            let home = Path::new("/Users/sam");
            let exe = home.join(".voxel/bin/voxel");
            assert_eq!(mcp_command(Some(&exe), Some(home)), "${HOME}/.voxel/bin/voxel");
            let dev = Path::new("/src/engine/target/release/voxel");
            assert_eq!(mcp_command(Some(dev), Some(home)), "/src/engine/target/release/voxel");
        }
        let j: serde_json::Value = serde_json::from_str(&mcp_json("voxel")).unwrap();
        assert_eq!(j["mcpServers"]["voxel"]["args"][2], ".");
    }

    #[test]
    fn makes_a_complete_project() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("my-game");
        let a = NewArgs {
            path: path.clone(),
            generator: "flat".into(),
            seed: 1,
            description: "test".into(),
            title: None,
            no_git: true,
        };
        let report = create(&a).unwrap();
        assert!(report.contains("My Game"));
        for f in [
            "voxel.project.toml",
            "CLAUDE.md",
            "README.md",
            ".gitignore",
            ".mcp.json",
            ".claude/settings.json",
            "scripts/main.luau",
            "worlds/main/world.toml",
        ] {
            assert!(path.join(f).exists(), "{f} missing");
        }
        let claude = std::fs::read_to_string(path.join("CLAUDE.md")).unwrap();
        assert!(claude.starts_with("# My Game"));
        assert!(!claude.contains("{{"));
        // Opens again, with the default world, the spawn and a clean script.
        let mut s = Session::new(SessionConfig::default());
        let info = s.project_open(&path.to_string_lossy()).unwrap();
        assert_eq!(info.default_world.as_deref(), Some("main"));
        s.world_open("main").unwrap();
        let ents = s.entity_list().unwrap();
        assert!(ents.iter().any(|e| e.kind == "spawn"));
        let scripts = voxel_script::load_dir(&path).unwrap();
        assert!(voxel_script::check(&scripts).is_empty());
        // A second run refuses the now non-empty folder.
        assert!(create(&a).is_err());
    }
}
