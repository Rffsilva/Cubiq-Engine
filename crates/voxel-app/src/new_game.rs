//! `cubiq new`: a new game project, ready for Claude Code.
//!
//! Makes the project (manifest, a first world, a spawn point and a starter
//! script, or a whole starter game with `--template`) and the files that let a fresh Claude Code session build it:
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

/// The template name for a world with a spawn point and a starter script
/// but no game yet.
pub const EMPTY: &str = "empty";

#[derive(clap::Args, Debug, Clone)]
pub struct NewArgs {
    /// Folder to create. Its name (lowercase letters, digits, - and _)
    /// becomes the project name.
    pub path: PathBuf,
    /// What to start from: coin_hunt, race, arena_survival, parkour,
    /// village (small working games; village is a role-playing game with
    /// quests) or empty (a spawn point and a starter script, no game).
    #[arg(long, default_value = EMPTY)]
    pub template: String,
    /// The first world's landscape (its generator): terrain (hills and
    /// valleys), flat (hand-built levels), layered (hills, biomes, trees),
    /// forest, city, lattice or empty. Default: terrain, or flat with a
    /// template (the templates are laid out on flat ground).
    #[arg(long, alias = "generator")]
    pub world_style: Option<String>,
    /// Name of the first world.
    #[arg(long, default_value = "main")]
    pub world: String,
    /// Seed of the first world (and the template's random layout).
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
            eprintln!("cubiq new: {e}");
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
        "${USERPROFILE}/.voxel/bin/cubiq.exe".to_string()
    } else {
        "${HOME}/.voxel/bin/cubiq".to_string()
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

/// Refuse an unknown template or world style before anything is written.
fn check_choices(a: &NewArgs) -> Result<String, String> {
    let templates: Vec<String> = voxel_api::session::templates::list().into_iter().map(|t| t.name).collect();
    if a.template != EMPTY && !templates.contains(&a.template) {
        return Err(format!(
            "there is no template '{}'. Use --template with one of: {}, {EMPTY}",
            a.template,
            templates.join(", ")
        ));
    }
    let styles: Vec<String> = voxel_api::generators::list().into_iter().map(|g| g.id).collect();
    let style = a
        .world_style
        .clone()
        .unwrap_or_else(|| if a.template == EMPTY { "terrain" } else { "flat" }.to_string());
    if !styles.contains(&style) {
        return Err(format!(
            "there is no world style '{style}'. Use --world-style with one of: {}",
            styles.join(", ")
        ));
    }
    Ok(style)
}

fn create(a: &NewArgs) -> Result<String, String> {
    let world_style = check_choices(a)?;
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

    let mut made = Vec::new();
    if a.template == EMPTY {
        let params = if world_style == "flat" {
            serde_json::json!({"height": 0})
        } else {
            serde_json::Value::Null
        };
        s.world_create(&a.world, &world_style, &params, a.seed, "The first level", true)
            .map_err(|e| e.to_string())?;
        // A spawn point on the ground near the origin, where a player can
        // stand (not in a tree, a rock or a steep bank), so the game is
        // playable at once.
        let cancel = Cancel::default();
        let pos = voxel_api::checks::standable_near(&s, [0.0, 0.0], 24.0, &cancel)
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                let g = s
                    .ground_height(&[[0.0, 0.0]], &cancel)
                    .ok()
                    .and_then(|g| g.first().and_then(|p| p.height))
                    .unwrap_or(0.0);
                [0.0, g, 0.0]
            });
        let spawn: EntityPlace =
            serde_json::from_value(serde_json::json!({"kind": "spawn", "name": "start", "pos": pos})).map_err(|e| e.to_string())?;
        s.entity_place(&spawn).map_err(|e| e.to_string())?;
        s.script_write("main", &fill(MAIN_LUAU, &title, &name)).map_err(|e| e.to_string())?;
        made.push(format!(
            "world \"{}\" ({} landscape) with a spawn point at [{:.1}, {:.1}, {:.1}] (the ground there is {:.0} m up)",
            a.world, world_style, pos[0], pos[1], pos[2], pos[1]
        ));
        made.push("scripts/main.luau, a starter script".to_string());
    } else {
        let options = serde_json::json!({"generator": world_style, "seed": a.seed});
        let t = s.template_apply(&a.template, &a.world, &options).map_err(|e| e.to_string())?;
        made.push(format!(
            "world \"{}\" ({} landscape) with the {} game: {} entities, scripts: {}",
            t.world,
            world_style,
            t.template,
            t.entities,
            t.scripts.join(", ")
        ));
        if !t.quests.is_empty() {
            made.push(format!("Quests: {}. Dialogues: {}", t.quests.join(", "), t.dialogues.join(", ")));
        }
        made.push(format!("the game's settings are the props of the entity '{}'", t.settings_entity));
    }
    s.close();

    // A template's scripts must pass the same check agents run.
    let scripts = voxel_script::load_dir(&root)?;
    let problems = voxel_script::check(&scripts);
    if let Some(p) = problems.iter().find(|p| p.severity == "error") {
        return Err(format!(
            "the new project's scripts have errors ({}); this is an engine bug",
            crate::editor::play::problem_line(p)
        ));
    }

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
         {}\
         - CLAUDE.md, .mcp.json and .claude/settings.json for Claude Code\n\
         - {git}\n\
         \n\
         Next:\n\
         \x20 cd {dir}\n\
         \x20 cubiq play .      play it now\n\
         \x20 cubiq edit .      look around and build by hand\n\
         \x20 claude            start Claude Code here; it reads CLAUDE.md and uses the voxel tools",
        root.display(),
        made.iter().map(|m| format!("- {m}\n")).collect::<String>(),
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
            let exe = home.join(r".voxel\bin\cubiq.exe");
            assert_eq!(mcp_command(Some(&exe), Some(home)), "${USERPROFILE}/.voxel/bin/cubiq.exe");
            let dev = Path::new(r"C:\src\engine\target\release\cubiq.exe");
            assert_eq!(mcp_command(Some(dev), Some(home)), r"C:\src\engine\target\release\cubiq.exe");
        } else {
            let home = Path::new("/Users/sam");
            let exe = home.join(".voxel/bin/cubiq");
            assert_eq!(mcp_command(Some(&exe), Some(home)), "${HOME}/.voxel/bin/cubiq");
            let dev = Path::new("/src/engine/target/release/cubiq");
            assert_eq!(mcp_command(Some(dev), Some(home)), "/src/engine/target/release/cubiq");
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
            template: EMPTY.into(),
            world_style: Some("flat".into()),
            world: "main".into(),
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

    /// A layered landscape (hills, trees) gets a spawn point a person can
    /// stand on: the engine's own check passes.
    #[test]
    fn layered_spawn_is_standable() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("hills");
        let a = NewArgs {
            path: path.clone(),
            template: EMPTY.into(),
            world_style: Some("layered".into()),
            world: "main".into(),
            seed: 1,
            description: "test".into(),
            title: None,
            no_git: true,
        };
        create(&a).unwrap();
        let mut s = Session::new(SessionConfig::default());
        s.project_open(&path.to_string_lossy()).unwrap();
        s.world_open("main").unwrap();
        let spawn = s.entity_list().unwrap().into_iter().find(|e| e.kind == "spawn").unwrap();
        let p = spawn.pos;
        let spec: voxel_api::checks::CheckSpec = serde_json::from_value(serde_json::json!({
            "check": "standable", "at": [p[0], p[2]], "below": p[1] + 0.5, "ground": {"min": p[1] - 0.5, "max": p[1] + 0.5}
        }))
        .unwrap();
        let rep = voxel_api::checks::run(&s, &[spec], &Cancel::default()).unwrap();
        assert!(rep.passed, "{:?}", rep.results);
    }
}
