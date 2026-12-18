//! Setting the engine up (`cubiq new`, `play` and `package` are in
//! `new_game.rs`, `player.rs` and `package.rs`):
//!
//!   cubiq mcp-config --project my-game       MCP settings to paste
//!   cubiq doctor                             is this machine ready?

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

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
pub(crate) fn project_dir(p: &Path) -> Result<PathBuf, String> {
    let dir = p
        .canonicalize()
        .map_err(|e| format!("{}: {e}. Create a project with `cubiq new <folder>`", p.display()))?;
    let manifest = voxel_project::project::MANIFEST_FILE;
    if !dir.join(manifest).is_file() {
        return Err(format!(
            "{} is not a game project (it has no {manifest}). Create one with `cubiq new <folder>`",
            dir.display()
        ));
    }
    Ok(dir)
}

fn fail(command: &str, e: impl std::fmt::Display) -> i32 {
    eprintln!("voxel {command}: {e}");
    1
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
    // Windows shells (PowerShell, cmd) take backslash paths as they are
    // and double quotes around spaces; POSIX shells need single quotes.
    let extra = if cfg!(windows) { "\\?" } else { "" };
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:=@%".contains(c) || extra.contains(c));
    if plain {
        s.to_string()
    } else if cfg!(windows) {
        format!("\"{}\"", s.replace('"', "\\\""))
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
                    "{e}. The editor, `cubiq play` and pictures for agents need one ({fix}). Without it, `cubiq mcp --no-render` still builds worlds"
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
    let found = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(if cfg!(windows) { "cubiq.exe" } else { "cubiq" }))
            .find(|p| p.is_file())
    });
    match found {
        Some(p) if p.canonicalize().ok().as_deref() == Some(exe) => line(
            Level::Ok,
            "Command",
            &format!("`cubiq` on your PATH is this program ({})", p.display()),
        ),
        Some(p) => line(
            Level::Warn,
            "Command",
            &format!(
                "`cubiq` on your PATH is {}, not this program ({}). Run scripts/install-from-source.sh again to update it",
                p.display(),
                exe.display()
            ),
        ),
        None => line(
            Level::Warn,
            "Command",
            &format!(
                "`cubiq` is not on your PATH; use the full path {} or run scripts/install-from-source.sh",
                exe.display()
            ),
        ),
    }
}

pub fn doctor(a: &DoctorArgs) -> i32 {
    let exe = std::env::current_exe().and_then(|e| e.canonicalize()).unwrap_or_default();
    println!(
        "Cubiq {} on {} {}",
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
        assert_eq!(sh_quote("/usr/local/bin/cubiq"), "/usr/local/bin/cubiq");
        if cfg!(windows) {
            assert_eq!(sh_quote(r"\\?\C:\Program Files\voxel.exe"), r#""\\?\C:\Program Files\voxel.exe""#);
            assert_eq!(sh_quote(r"C:\voxel\voxel.exe"), r"C:\voxel\voxel.exe");
            assert_eq!(sh_quote(""), r#""""#);
        } else {
            assert_eq!(sh_quote("/Users/me/My Games"), "'/Users/me/My Games'");
            assert_eq!(sh_quote("it's"), r"'it'\''s'");
            assert_eq!(sh_quote(""), "''");
        }
    }

    #[test]
    fn config_shapes() {
        let c = McpConfig {
            name: "voxel".into(),
            command: "/opt/voxel".into(),
            args: vec!["mcp".into(), "--projects-root".into(), "/home/me/My Games".into()],
        };
        let q = if cfg!(windows) { '"' } else { '\'' };
        assert_eq!(
            c.claude_code(),
            format!("claude mcp add -s user voxel -- /opt/voxel mcp --projects-root {q}/home/me/My Games{q}")
        );
        let d = c.claude_desktop();
        assert_eq!(d["mcpServers"]["voxel"]["command"], "/opt/voxel");
        assert_eq!(d["mcpServers"]["voxel"]["args"][2], "/home/me/My Games");
    }
}
