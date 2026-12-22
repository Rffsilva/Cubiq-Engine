//! Packaging a game for players: one folder that holds the engine program,
//! a copy of the project and a start script, so someone without Rust, the
//! editor or an AI agent can double-click and play.
//!
//! The folder is for the operating system the engine program was built
//! for: a program built on a Mac makes a Mac package.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Session;
use crate::error::{ApiError, ApiResult, ErrorCode};

/// Written into a package, so a later `game_package` to the same folder
/// knows it may replace what is there.
pub const MARKER_FILE: &str = "voxel-package.json";
/// The project's copy inside a package.
pub const GAME_DIR: &str = "game";
/// The players' instructions inside a package.
pub const README_FILE: &str = "README.txt";
/// Project folders that are never copied: caches, locks, version control.
const SKIP: &[&str] = &[".voxel", ".git", "reviews"];

/// The operating system a package is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PackageOs {
    Macos,
    Linux,
    Windows,
}

impl PackageOs {
    /// The system this program was built for (None on any other system).
    pub fn host() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Macos)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else {
            None
        }
    }

    /// The file a player starts: double-clickable in Finder on a Mac.
    pub fn start_script(self) -> &'static str {
        match self {
            Self::Macos => "play.command",
            Self::Linux => "play.sh",
            Self::Windows => "play.bat",
        }
    }

    /// The engine program's file name inside the package.
    pub fn program(self) -> &'static str {
        match self {
            Self::Windows => "cubiq.exe",
            _ => "cubiq",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Macos => "macOS",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        }
    }
}

/// What `game_package` made.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct GamePackage {
    /// The package folder: give this whole folder to players.
    pub folder: String,
    /// The project's name.
    pub game: String,
    /// The world players start in.
    pub world: String,
    /// The system the package runs on.
    pub os: PackageOs,
    /// The file a player starts, inside `folder`.
    pub start_script: String,
    /// The engine program inside `folder`.
    pub program: String,
    /// Project files copied into `folder`/game.
    pub files: usize,
    /// Size of the whole package.
    pub bytes: u64,
    /// The engine version that made it.
    pub engine: String,
    /// What to tell the owner.
    pub next_steps: Vec<String>,
}

fn io(path: &Path, e: std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))
}

/// Copy a project folder without its caches. Returns (files, bytes).
fn copy_tree(from: &Path, to: &Path, top: bool) -> ApiResult<(usize, u64)> {
    std::fs::create_dir_all(to).map_err(|e| io(to, e))?;
    let (mut files, mut bytes) = (0, 0);
    let mut entries: Vec<_> = std::fs::read_dir(from)
        .map_err(|e| io(from, e))?
        .collect::<Result<_, _>>()
        .map_err(|e| io(from, e))?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name();
        if top && SKIP.iter().any(|s| name == std::ffi::OsStr::new(s)) {
            continue;
        }
        let kind = e.file_type().map_err(|err| io(&e.path(), err))?;
        let dst = to.join(&name);
        if kind.is_dir() {
            let (f, b) = copy_tree(&e.path(), &dst, false)?;
            files += f;
            bytes += b;
        } else if kind.is_file() {
            bytes += std::fs::copy(e.path(), &dst).map_err(|err| io(&e.path(), err))?;
            files += 1;
        }
        // Links are left out: a package must not point outside itself.
    }
    Ok((files, bytes))
}

fn start_script(os: PackageOs, world: &str) -> String {
    if os == PackageOs::Windows {
        return format!(
            "@echo off\r\nrem Starts the game. Made by `cubiq package`; safe to read.\r\ncd /d \"%~dp0\"\r\ncubiq.exe play .\\{GAME_DIR} --world \"{world}\" %*\r\n"
        );
    }
    let unquarantine = match os {
        // Files that came through a browser or a chat app are quarantined;
        // clearing the flag on our own folder lets the program start.
        PackageOs::Macos => "xattr -dr com.apple.quarantine . 2>/dev/null || true\n",
        PackageOs::Linux | PackageOs::Windows => "",
    };
    format!(
        "#!/bin/sh\n# Starts the game. Made by `cubiq package`; safe to read.\ncd \"$(dirname \"$0\")\" || exit 1\n{unquarantine}chmod +x ./cubiq 2>/dev/null || true\nexec ./cubiq play ./{GAME_DIR} --world '{world}' \"$@\"\n"
    )
}

fn readme(os: PackageOs, game: &str, world: &str, engine: &str) -> String {
    let script = os.start_script();
    let start = match os {
        PackageOs::Macos => format!(
            "1. Double-click {script}.\n2. The first time, macOS may say it cannot check the file. If it does:\n   right-click {script}, choose Open, then Open again. (Or open\n   System Settings > Privacy & Security and click \"Open Anyway\".)\n3. A Terminal window opens next to the game; leave it open while you play.\n\nNeeds a Mac with Apple Silicon or the same kind of processor this\npackage was made on."
        ),
        PackageOs::Windows => format!(
            "1. Double-click {script}.\n2. The first time, Windows may say it protected your PC. If it does:\n   click \"More info\", then \"Run anyway\".\n3. A console window opens next to the game; leave it open while you play.\n\nNeeds a 64-bit Windows 10 or 11 PC with a DirectX 12 graphics card."
        ),
        PackageOs::Linux => format!(
            "1. Open a terminal in this folder and run:  ./{script}\n   (or mark {script} as executable in your file manager and double-click it)\n\nNeeds a graphics card with Vulkan drivers, and the same kind of\nprocessor this package was made on."
        ),
    };
    format!(
        "{game}\n{line}\n\nA game for {os_title}, made with Cubiq {engine}.\n\nHow to start\n------------\n{start}\n\nHow to play\n-----------\nW A S D        walk\nSpace          jump\nShift          run\nHold the right mouse button and move the mouse to look around\nLeft click     dig, or press a button on the screen\nShift + click  build\n1 to 9         pick an answer in a conversation\nEsc            quit\n\nWhat is in this folder\n----------------------\n{script:<14} starts the game (world: {world})\n{program:<14} the game engine\n{game_dir:<14} the game itself\n\nYour progress is saved inside {GAME_DIR}/.voxel/. Delete that folder to\nstart over. Keep the files of this folder together.\n",
        line = "=".repeat(game.chars().count().max(4)),
        os_title = os.title(),
        program = os.program(),
        game_dir = format!("{GAME_DIR}/"),
    )
}

#[cfg(unix)]
fn make_executable(path: &Path) -> ApiResult<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| io(path, e))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> ApiResult<()> {
    Ok(())
}

/// Compare folders through links and `..`, also when `p` is not there yet.
fn real(p: &Path) -> PathBuf {
    let mut probe = p.to_path_buf();
    let mut tail = Vec::new();
    while !probe.exists() {
        let Some(name) = probe.file_name() else { break };
        tail.push(name.to_os_string());
        probe.pop();
    }
    let mut real = std::fs::canonicalize(&probe).unwrap_or(probe);
    for t in tail.iter().rev() {
        real.push(t);
    }
    real
}

impl Session {
    /// Where a package of the open project goes: `out` (inside the
    /// projects folder when the session has one), or by default
    /// `packages/<project>` in the projects folder.
    pub fn package_dir(&self, out: Option<&str>) -> ApiResult<PathBuf> {
        let name = self.project_info()?.name;
        let hint = format!("pass a folder name such as 'packages/{name}', or leave `out` away");
        let field = |e: ApiError| e.with_field("out").with_hint(hint.clone());
        match out {
            Some(o) => self.resolve_root(o).map_err(field),
            None => match self.projects_root() {
                Some(_) => self.resolve_root(&format!("packages/{name}")).map_err(field),
                None => Err(ApiError::invalid("out", "is needed (this session has no projects folder)")
                    .with_hint("pass an absolute folder such as /home/me/my-game-package")),
            },
        }
    }

    /// Make a folder players can run: the engine program `exe`, a copy of
    /// the open project, a start script and a README. `out` must be new,
    /// empty or an earlier package (which is replaced). `world` is where
    /// players start (default: the project's default world).
    pub fn game_package(&self, out: &Path, exe: &Path, world: Option<&str>, os: PackageOs) -> ApiResult<GamePackage> {
        let info = self.project_info()?;
        let root = self.project_root()?;
        let worlds: Vec<String> = self.world_list()?.into_iter().map(|w| w.name).collect();
        let world = match world {
            Some(w) => w.to_string(),
            None => info.default_world.clone().or_else(|| worlds.first().cloned()).ok_or_else(|| {
                ApiError::precondition("the project has no world to play").with_hint("make one first: world_create or template_apply")
            })?,
        };
        if !worlds.contains(&world) {
            return Err(ApiError::new(ErrorCode::NotFound, format!("the project has no world '{world}'"))
                .with_field("world")
                .with_hint(format!("worlds: {}", worlds.join(", "))));
        }
        if !exe.is_file() {
            return Err(
                ApiError::new(ErrorCode::NotFound, format!("the engine program {} is not a file", exe.display()))
                    .with_field("exe")
                    .with_hint("build it with `cargo build --release -p voxel-app` (target/release/cubiq)"),
            );
        }
        if !out.is_absolute() {
            return Err(ApiError::invalid("out", "must be an absolute path"));
        }
        let (out_real, root_real) = (real(out), real(&root));
        if out_real.starts_with(&root_real) || root_real.starts_with(&out_real) {
            return Err(
                ApiError::invalid("out", "must be a folder of its own: not the project, not inside it, not around it")
                    .with_hint("use a folder next to the project, such as <project>-package"),
            );
        }
        if out.exists() {
            if !out.is_dir() {
                return Err(ApiError::invalid("out", format!("{} is a file; give a folder", out.display())));
            }
            let empty = std::fs::read_dir(out).map_err(|e| io(out, e))?.next().is_none();
            if !empty && !out.join(MARKER_FILE).is_file() {
                return Err(ApiError::new(
                    ErrorCode::AlreadyExists,
                    format!("{} has other files in it and is not an earlier package", out.display()),
                )
                .with_field("out")
                .with_hint("give a new or empty folder"));
            }
            // An earlier package: its copy of the game is replaced whole,
            // so files deleted from the project do not linger.
            let game = out.join(GAME_DIR);
            if game.exists() {
                std::fs::remove_dir_all(&game).map_err(|e| io(&game, e))?;
            }
        }
        std::fs::create_dir_all(out).map_err(|e| io(out, e))?;

        let (files, mut bytes) = copy_tree(&root, &out.join(GAME_DIR), true)?;
        let program = out.join(os.program());
        // Remove first: the old program may be running, or be a link.
        let _ = std::fs::remove_file(&program);
        bytes += std::fs::copy(exe, &program).map_err(|e| io(exe, e))?;
        make_executable(&program)?;

        let script = out.join(os.start_script());
        let text = start_script(os, &world);
        std::fs::write(&script, &text).map_err(|e| io(&script, e))?;
        make_executable(&script)?;
        let readme_text = readme(os, &info.name, &world, super::ENGINE_VERSION);
        let readme_path = out.join(README_FILE);
        std::fs::write(&readme_path, &readme_text).map_err(|e| io(&readme_path, e))?;
        bytes += (text.len() + readme_text.len()) as u64;

        let mut report = GamePackage {
            folder: out.display().to_string(),
            game: info.name.clone(),
            world,
            os,
            start_script: os.start_script().into(),
            program: os.program().into(),
            files,
            bytes,
            engine: super::ENGINE_VERSION.into(),
            next_steps: vec![
                format!(
                    "To try it: run {} (it opens a window, so it needs a screen and a GPU).",
                    script.display()
                ),
                format!(
                    "To share it: zip the whole folder {} and send it; players read {README_FILE}. It runs on {} only, on the same kind of processor as this machine.",
                    out.display(),
                    os.title()
                ),
                "After changing the game, package again to the same folder to update it.".into(),
            ],
        };
        if os == PackageOs::Macos {
            // A script cannot carry a Developer ID signature; an app can.
            report.next_steps.insert(
                2,
                "Other Macs warn about this folder's start script. For players, run `cubiq package <project folder>` in a terminal instead: it makes a .app, signed and notarized when the owner's Apple Developer ID is set up.".into(),
            );
        }
        let marker = out.join(MARKER_FILE);
        let json = serde_json::to_string_pretty(&report).map_err(|e| ApiError::internal(e.to_string()))?;
        std::fs::write(&marker, json).map_err(|e| io(&marker, e))?;
        Ok(report)
    }
}
