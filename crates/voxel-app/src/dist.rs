//! Setting the engine up and giving games away:
//!
//!   voxel new my-game --template coin_hunt   a ready project
//!   voxel play my-game                       the game only, no editor
//!   voxel package my-game --out my-game-pkg  a folder players can run
//!   voxel mcp-config --project my-game       MCP settings to paste
//!   voxel doctor                             is this machine ready?

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use voxel_api::session::dist::PackageOs;
use voxel_api::{Session, SessionConfig};

use crate::Common;

/// The template name that makes a project with one world and no game.
const EMPTY: &str = "empty";

#[derive(clap::Args, Debug, Clone)]
pub struct NewArgs {
    /// Folder to create (must be new or empty). Its name becomes the
    /// project's name: lowercase letters, digits and '-'.
    pub folder: PathBuf,
    /// What to start from: coin_hunt, race, arena_survival, parkour,
    /// village (small working games; village is a role-playing game with
    /// quests) or empty (one world, no game).
    #[arg(long, default_value = EMPTY)]
    pub template: String,
    /// The world's landscape (its generator): flat, layered (hills,
    /// biomes, trees), terrain, forest, city, lattice or empty.
    #[arg(long, default_value = "flat")]
    pub world_style: String,
    /// Name of the world.
    #[arg(long, default_value = "main")]
    pub world: String,
    /// Seed for the landscape and the template's random layout.
    #[arg(long, default_value_t = 1)]
    pub seed: u32,
}

#[derive(clap::Args, Debug, Clone)]
pub struct PlayArgs {
    /// The project folder.
    pub project: PathBuf,
    /// World to play (default: the project's default world).
    #[arg(long)]
    pub world: Option<String>,
    /// Save a picture of the window to this PNG and quit (testing).
    #[arg(long)]
    pub capture: Option<PathBuf>,
    /// Seconds to wait before --capture.
    #[arg(long, default_value_t = 8.0)]
    pub capture_after: f64,
}

#[derive(clap::Args, Debug, Clone)]
pub struct PackageArgs {
    /// The project folder.
    pub project: PathBuf,
    /// Folder to make: new, empty, or an earlier package (updated).
    #[arg(long)]
    pub out: PathBuf,
    /// World players start in (default: the project's default world).
    #[arg(long)]
    pub world: Option<String>,
    /// The engine program to put in the package (default: this program).
    /// Use it to package with another build, such as target/release/voxel.
    #[arg(long)]
    pub engine: Option<PathBuf>,
}

#[derive(clap::Args, Debug, Clone)]
pub struct McpConfigArgs {
    /// Open this project when the server starts; its parent folder becomes
    /// the projects folder.
    #[arg(long, conflicts_with = "projects_root")]
    pub project: Option<PathBuf>,
    /// Folder that holds the game projects (default: the server's own
    /// default, VoxelGames in your home folder).
    #[arg(long)]
    pub projects_root: Option<PathBuf>,
    /// Name of the server in the client's list.
    #[arg(long, default_value = "voxel")]
    pub name: String,
    /// Print only the Claude Desktop JSON (for programs to read).
    #[arg(long)]
    pub json: bool,
}

#[derive(clap::Args, Debug, Clone)]
pub struct DoctorArgs {
    /// The projects folder to test for write access (default: VoxelGames
    /// in your home folder).
    #[arg(long)]
    pub projects_root: Option<PathBuf>,
}

fn absolute(p: &Path) -> Result<PathBuf, String> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|d| d.join(p))
            .map_err(|e| format!("cannot find the current folder: {e}"))
    }
}

/// An existing project folder, as a real absolute path.
fn project_dir(p: &Path) -> Result<PathBuf, String> {
    let dir = p
        .canonicalize()
        .map_err(|e| format!("{}: {e}. Create a project with `voxel new <folder>`", p.display()))?;
    let manifest = voxel_project::project::MANIFEST_FILE;
    if !dir.join(manifest).is_file() {
        return Err(format!(
            "{} is not a game project (it has no {manifest}). Create one with `voxel new <folder>`",
            dir.display()
        ));
    }
    Ok(dir)
}

fn fail(command: &str, e: impl std::fmt::Display) -> i32 {
    eprintln!("voxel {command}: {e}");
    1
}

// ------------------------------------------------------------------- new

pub fn new(a: &NewArgs) -> i32 {
    match new_inner(a) {
        Ok(()) => 0,
        Err(e) => fail("new", e),
    }
}

fn new_inner(a: &NewArgs) -> Result<(), String> {
    // Check the choices before anything is written.
    let templates: Vec<String> = voxel_api::session::templates::list().into_iter().map(|t| t.name).collect();
    if a.template != EMPTY && !templates.contains(&a.template) {
        return Err(format!(
            "there is no template '{}'. Use --template with one of: {}, {EMPTY}",
            a.template,
            templates.join(", ")
        ));
    }
    let styles: Vec<String> = voxel_api::generators::list().into_iter().map(|g| g.id).collect();
    if !styles.contains(&a.world_style) {
        return Err(format!(
            "there is no world style '{}'. Use --world-style with one of: {}",
            a.world_style,
            styles.join(", ")
        ));
    }
    let folder = absolute(&a.folder)?;
    let mut s = Session::new(SessionConfig { projects_root: None });
    let info = s
        .project_create(&folder.to_string_lossy(), None, "Created by voxel new")
        .map_err(|e| format!("{e}. The folder's name is the project's name: use lowercase letters, digits and '-', such as my-game"))?;
    let root = PathBuf::from(&info.root);
    println!("Created project '{}' in {}", info.name, root.display());

    if a.template == EMPTY {
        let params = if a.world_style == "flat" {
            json!({"height": 0})
        } else {
            Value::Null
        };
        s.world_create(&a.world, &a.world_style, &params, a.seed, "", true)
            .map_err(|e| e.to_string())?;
        println!("World '{}' ({}), no game yet.", a.world, a.world_style);
    } else {
        let options = json!({"generator": a.world_style, "seed": a.seed});
        let t = s.template_apply(&a.template, &a.world, &options).map_err(|e| e.to_string())?;
        println!(
            "World '{}' ({}) with the {} game: {} entities, scripts: {}.",
            t.world,
            a.world_style,
            t.template,
            t.entities,
            t.scripts.join(", ")
        );
        if !t.quests.is_empty() {
            println!("Quests: {}. Dialogues: {}.", t.quests.join(", "), t.dialogues.join(", "));
        }
        println!("The game's settings are the props of the entity '{}'.", t.settings_entity);
    }
    s.close();

    let scripts = voxel_script::load_dir(&root)?;
    let problems = voxel_script::check(&scripts);
    for p in &problems {
        eprintln!("{}: {}", p.severity, crate::editor::play::problem_line(p));
    }
    if problems.iter().any(|p| p.severity == "error") {
        return Err("the new project's scripts have errors (above); this is an engine bug".into());
    }

    let dir = root.display();
    println!();
    println!("Next:");
    println!("  voxel play {dir}                  play it");
    println!("  voxel edit {dir}                  open the editor");
    println!("  voxel mcp-config --project {dir}  connect an AI agent (Claude) to it");
    Ok(())
}

// ------------------------------------------------------------------ play

pub fn play(common: Common, a: PlayArgs) -> i32 {
    let project = match project_dir(&a.project) {
        Ok(p) => p,
        Err(e) => return fail("play", e),
    };
    // The editor in player mode: its play mode is the game client, and
    // with `player` set it shows nothing else and quits when the game stops.
    crate::editor::run(
        common,
        crate::editor::EditArgs {
            project,
            world: a.world,
            generator: "flat".into(),
            author: "player".into(),
            mcp_port: None,
            capture: a.capture,
            capture_after: a.capture_after,
            preview: None,
            share: None,
            join: None,
            key: None,
            player: true,
        },
    )
}

// --------------------------------------------------------------- package

pub fn package(a: &PackageArgs) -> i32 {
    match package_inner(a) {
        Ok(()) => 0,
        Err(e) => fail("package", e),
    }
}

fn package_inner(a: &PackageArgs) -> Result<(), String> {
    let project = project_dir(&a.project)?;
    let out = absolute(&a.out)?;
    let exe = match &a.engine {
        Some(e) => absolute(e)?,
        None => std::env::current_exe().map_err(|e| format!("cannot find this program's own file: {e}"))?,
    };
    let os = PackageOs::host().ok_or("packages can be made on macOS and Linux only")?;
    let mut s = Session::new(SessionConfig { projects_root: None });
    s.project_open(&project.to_string_lossy()).map_err(|e| e.to_string())?;
    let r = s.game_package(&out, &exe, a.world.as_deref(), os).map_err(|e| e.to_string())?;
    s.close();
    println!(
        "Packaged '{}' (world '{}') for {}: {} project files, {:.1} MB",
        r.game,
        r.world,
        r.os.title(),
        r.files,
        r.bytes as f64 / 1e6
    );
    println!("  {}", r.folder);
    println!("    {:<14} starts the game", r.start_script);
    println!(
        "    {:<14} how to start and play, for players",
        voxel_api::session::dist::README_FILE
    );
    println!("    {:<14} the engine", r.program);
    println!("    {:<14} the game", format!("{}/", voxel_api::session::dist::GAME_DIR));
    for n in &r.next_steps {
        println!("{n}");
    }
    if a.engine.is_none() && cfg!(debug_assertions) {
        println!("Note: this is a debug build of the engine (slow and large). Package with the release build: target/release/voxel.");
    }
    Ok(())
}

// ------------------------------------------------------------ mcp-config

/// What an MCP client needs to start this engine's server.
#[derive(Clone, Debug, PartialEq)]
pub struct McpConfig {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

/// Quote for a POSIX shell when the text needs it.
fn sh_quote(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+:=@%".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

impl McpConfig {
    pub fn new(a: &McpConfigArgs) -> Result<Self, String> {
        let exe = std::env::current_exe()
            .and_then(|e| e.canonicalize())
            .map_err(|e| format!("cannot find this program's own file: {e}"))?;
        let mut args = vec!["mcp".to_string()];
        if let Some(p) = &a.project {
            let dir = project_dir(p)?;
            let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
                return Err(format!("{} needs a parent folder", dir.display()));
            };
            args.extend([
                "--projects-root".into(),
                parent.to_string_lossy().into_owned(),
                "--open".into(),
                name.to_string_lossy().into_owned(),
            ]);
        } else if let Some(r) = &a.projects_root {
            // The server creates the folder; it need not exist yet.
            let root = r.canonicalize().or_else(|_| absolute(r))?;
            args.extend(["--projects-root".into(), root.to_string_lossy().into_owned()]);
        }
        if a.name.is_empty() || !a.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("--name '{}' must be letters, digits, '-' or '_'", a.name));
        }
        Ok(Self {
            name: a.name.clone(),
            command: exe.to_string_lossy().into_owned(),
            args,
        })
    }

    /// The command that adds the server to Claude Code, for every project
    /// of this user.
    pub fn claude_code(&self) -> String {
        let mut parts = vec![
            "claude".to_string(),
            "mcp".into(),
            "add".into(),
            "-s".into(),
            "user".into(),
            sh_quote(&self.name),
            "--".into(),
            sh_quote(&self.command),
        ];
        parts.extend(self.args.iter().map(|a| sh_quote(a)));
        parts.join(" ")
    }

    /// The `mcpServers` entry for Claude Desktop's config file.
    pub fn claude_desktop(&self) -> Value {
        json!({ "mcpServers": { self.name.clone(): { "command": self.command, "args": self.args } } })
    }

    fn desktop_file() -> &'static str {
        if cfg!(target_os = "macos") {
            "~/Library/Application Support/Claude/claude_desktop_config.json"
        } else {
            "~/.config/Claude/claude_desktop_config.json"
        }
    }

    pub fn print(&self) {
        println!("Claude Code: run this once in a terminal, then start a new Claude Code session:");
        println!();
        println!("  {}", self.claude_code());
        println!();
        println!("Claude Desktop: put this in {}", Self::desktop_file());
        println!("(merge it into \"mcpServers\" if the file has one), then restart Claude Desktop:");
        println!();
        let text = serde_json::to_string_pretty(&self.claude_desktop()).unwrap_or_default();
        for l in text.lines() {
            println!("  {l}");
        }
        println!();
        println!("Any other MCP client: start `{}` with the arguments", self.command);
        println!("{:?} and talk MCP over stdin/stdout.", self.args);
        println!("The agent should read the resource voxel://guide first.");
    }
}

pub fn mcp_config(a: &McpConfigArgs) -> i32 {
    match McpConfig::new(a) {
        Ok(c) if a.json => {
            println!("{}", serde_json::to_string_pretty(&c.claude_desktop()).unwrap_or_default());
            0
        }
        Ok(c) => {
            c.print();
            0
        }
        Err(e) => fail("mcp-config", e),
    }
}

// ---------------------------------------------------------------- doctor

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Ok,
    Warn,
    Fail,
}

fn line(level: Level, what: &str, detail: &str) -> Level {
    let tag = match level {
        Level::Ok => "[ ok ]",
        Level::Warn => "[warn]",
        Level::Fail => "[FAIL]",
    };
    println!("{tag} {what}: {detail}");
    level
}

fn check_gpu() -> Level {
    let instance = voxel_render::gpu::GpuContext::instance();
    match pollster::block_on(voxel_render::gpu::GpuContext::new(&instance, None)) {
        Ok(ctx) => {
            let a = ctx.summary();
            let text = format!("{} ({}, {})", a.name, a.backend, a.device_type);
            if a.device_type == "Cpu" {
                line(
                    Level::Warn,
                    "GPU",
                    &format!(
                        "{text}. This is a software renderer: everything works, but slowly. Fine for agents and tests, not for playing"
                    ),
                )
            } else {
                line(Level::Ok, "GPU", &text)
            }
        }
        Err(e) => {
            let fix = if cfg!(target_os = "macos") {
                "Macs with Metal work out of the box; on a virtual machine there may be no GPU"
            } else {
                "install Vulkan drivers for your graphics card, or mesa-vulkan-drivers for the software renderer (then set WGPU_BACKEND=vulkan)"
            };
            line(
                Level::Fail,
                "GPU",
                &format!(
                    "{e}. The editor, `voxel play` and pictures for agents need one ({fix}). Without it, `voxel mcp --no-render` still builds worlds"
                ),
            )
        }
    }
}

fn check_write(root: &Path) -> Level {
    let probe = root.join(format!(".voxel-doctor-{}", std::process::id()));
    let r = std::fs::create_dir_all(root)
        .and_then(|_| std::fs::write(&probe, b"ok"))
        .and_then(|_| std::fs::remove_file(&probe));
    match r {
        Ok(()) => line(Level::Ok, "Projects folder", &format!("{} can be written", root.display())),
        Err(e) => line(
            Level::Fail,
            "Projects folder",
            &format!(
                "{} cannot be written: {e}. Pick another with --projects-root <folder>",
                root.display()
            ),
        ),
    }
}

fn check_luau() -> Level {
    let script = |source: &str| voxel_script::Script {
        name: "doctor".into(),
        source: source.into(),
    };
    let good = voxel_script::check(&[script("local total = 0\nfor i = 1, 4 do total += i end\nreturn total\n")]);
    let bad = voxel_script::check(&[script("local = = 1\n")]);
    if good.is_empty() && !bad.is_empty() {
        line(Level::Ok, "Luau scripting", "scripts compile, and mistakes are caught")
    } else {
        line(
            Level::Fail,
            "Luau scripting",
            &format!(
                "the script checker misbehaves (good script: {good:?}; broken script: {} problems). Rebuild the engine",
                bad.len()
            ),
        )
    }
}

fn check_path(exe: &Path) -> Level {
    let found = std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join("voxel")).find(|p| p.is_file()));
    match found {
        Some(p) if p.canonicalize().ok().as_deref() == Some(exe) => line(
            Level::Ok,
            "Command",
            &format!("`voxel` on your PATH is this program ({})", p.display()),
        ),
        Some(p) => line(
            Level::Warn,
            "Command",
            &format!(
                "`voxel` on your PATH is {}, not this program ({}). Run scripts/install.sh again to update it",
                p.display(),
                exe.display()
            ),
        ),
        None => line(
            Level::Warn,
            "Command",
            &format!(
                "`voxel` is not on your PATH; use the full path {} or run scripts/install.sh",
                exe.display()
            ),
        ),
    }
}

pub fn doctor(a: &DoctorArgs) -> i32 {
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).unwrap_or_default();
    println!(
        "Voxel engine {} on {} {}",
        voxel_api::session::ENGINE_VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("Program: {}", exe.display());
    println!();
    let root = a
        .projects_root
        .clone()
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("VoxelGames")));
    let mut levels = vec![check_gpu()];
    levels.push(match &root {
        Some(r) => match absolute(r) {
            Ok(r) => check_write(&r),
            Err(e) => line(Level::Fail, "Projects folder", &e),
        },
        None => line(Level::Fail, "Projects folder", "HOME is not set; pass --projects-root <folder>"),
    });
    levels.push(check_luau());
    levels.push(check_path(&exe));
    if cfg!(debug_assertions) {
        levels.push(line(
            Level::Warn,
            "Build",
            "this is a debug build (slow). Use the release build: cargo build --release -p voxel-app",
        ));
    }
    println!();
    let cfg = McpConfig::new(&McpConfigArgs {
        project: None,
        projects_root: a.projects_root.clone(),
        name: "voxel".into(),
        json: false,
    });
    match cfg {
        Ok(c) => {
            println!("Connect an AI agent (MCP):");
            println!();
            c.print();
        }
        Err(e) => {
            levels.push(line(Level::Fail, "MCP settings", &e));
        }
    }
    println!();
    let fails = levels.iter().filter(|l| **l == Level::Fail).count();
    let warns = levels.iter().filter(|l| **l == Level::Warn).count();
    if fails > 0 {
        println!("Result: {fails} problem(s) to fix (marked FAIL above), {warns} warning(s).");
        1
    } else {
        println!("Result: ready, {warns} warning(s).");
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting() {
        assert_eq!(sh_quote("/usr/local/bin/voxel"), "/usr/local/bin/voxel");
        assert_eq!(sh_quote("/Users/me/My Games"), "'/Users/me/My Games'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert_eq!(sh_quote(""), "''");
    }

    #[test]
    fn config_shapes() {
        let c = McpConfig {
            name: "voxel".into(),
            command: "/opt/voxel".into(),
            args: vec!["mcp".into(), "--projects-root".into(), "/home/me/My Games".into()],
        };
        assert_eq!(
            c.claude_code(),
            "claude mcp add -s user voxel -- /opt/voxel mcp --projects-root '/home/me/My Games'"
        );
        let d = c.claude_desktop();
        assert_eq!(d["mcpServers"]["voxel"]["command"], "/opt/voxel");
        assert_eq!(d["mcpServers"]["voxel"]["args"][2], "/home/me/My Games");
    }
}
