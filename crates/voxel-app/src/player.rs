//! `cubiq play` and packaged games: the game without the editor.
//!
//! Both run the editor in player mode (`EditArgs::player`): the game starts
//! at once in single player, fills the screen, and nothing of the editor
//! shows. Playing runs on a copy of the world in `<project>/.voxel/play`,
//! so the project's worlds never change.

use std::path::{Path, PathBuf};

use crate::Common;
use crate::editor::{self, EditArgs};
use crate::package::{STAMP_FILE, Stamp, copy_tree};

#[derive(clap::Args, Debug, Clone)]
pub struct PlayArgs {
    /// The game project folder, or a packaged game.
    pub project: PathBuf,
    /// World to play (default: the project's default world).
    #[arg(long)]
    pub world: Option<String>,
    /// Save a picture of the window to this PNG and quit (testing and
    /// docs). See --capture-after.
    #[arg(long)]
    pub capture: Option<PathBuf>,
    /// Seconds to wait before --capture.
    #[arg(long, default_value_t = 12.0)]
    pub capture_after: f64,
    /// Play a timed list of controls into the game window and quit at its
    /// end: a JSON list of steps, such as
    /// `[{"t":0,"walk":[1,0]},{"t":2,"look_at":[4,1,0],"press":["primary"]}]`.
    /// For demos and window tests with no one at the keyboard.
    #[arg(long)]
    pub replay: Option<PathBuf>,
    #[command(flatten)]
    pub together: Together,
    #[command(flatten)]
    pub test: TestRun,
}

/// The name of a player who gave none, in their own game.
pub const PLAYER_NAME: &str = "player";

/// Playing with friends: let them in, or go to one's game.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct Together {
    /// Let friends join this game: prints the address and key to send
    /// them. They need the same game and engine version.
    #[arg(long, conflicts_with = "join")]
    pub host: bool,
    /// Join a friend's game: its address, such as 192.168.1.20:7800.
    #[arg(long, value_name = "ADDRESS")]
    pub join: Option<String>,
    /// With --join: the key the host sent you. With --host: use this key
    /// instead of a new random one (short keys can be guessed).
    #[arg(long)]
    pub key: Option<String>,
    /// With --host: the UDP port to listen on (default 7800, or any free
    /// one when that is taken).
    #[arg(long, requires = "host")]
    pub port: Option<u16>,
    /// Your name in the game. What a game saves for a player goes by name.
    /// Default: "player" alone, and a made-up name that stays yours in
    /// friends' games.
    #[arg(long)]
    pub name: Option<String>,
}

/// What a packaged game takes on its command line; without any, it plays.
#[derive(clap::Parser, Debug)]
#[command(about = "Play the game, alone or with friends")]
pub struct GameCli {
    #[command(flatten)]
    pub common: Common,
    #[command(flatten)]
    pub together: Together,
    #[command(subcommand)]
    pub command: Option<GameCommand>,
}

#[derive(clap::Subcommand, Debug)]
pub enum GameCommand {
    /// Run a server for this game, without a window: players join it with
    /// its address and key.
    Serve(crate::game_cli::ServeOptions),
}

/// Is this command line for the packaged game (and not for the engine,
/// which the same program is too)?
pub fn for_the_game(args: &[std::ffi::OsString]) -> bool {
    args.first()
        .is_none_or(|a| a == "serve" || a.to_str().is_some_and(|a| a.starts_with('-')))
}

/// For tests and demos with no one at the keyboard: pictures at chosen
/// moments, no sound on the speakers, a recording of the window and its
/// sound, and a window that does not take the focus.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct TestRun {
    /// Take a picture at each of these times (seconds after the game is
    /// ready), e.g. `--shots 2,5,8`, then quit. The pictures go to
    /// --capture's name with -1, -2... added (default shot.png).
    #[arg(long, value_delimiter = ',')]
    pub shots: Vec<f64>,
    /// Never open the speakers (the game is mixed silently; --record
    /// still records its sound).
    #[arg(long)]
    pub mute: bool,
    /// Record the window (PNG frames) and its sound (sound.wav) into this
    /// folder until the game quits; with ffmpeg installed also video.mp4.
    #[arg(long)]
    pub record: Option<PathBuf>,
    /// Frames per second of --record.
    #[arg(long, default_value_t = 15.0)]
    pub record_fps: f64,
    /// Size of the window, and so of --record's pictures, in pixels, e.g.
    /// `--record-size 1280x720` (a window, not the full screen).
    #[arg(long, value_parser = parse_size)]
    pub record_size: Option<(u32, u32)>,
    /// Open the window without taking the focus, so it can run behind
    /// other work.
    #[arg(long)]
    pub background: bool,
}

/// "1280x720" as (1280, 720).
fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s.split_once(['x', 'X']).ok_or("WIDTHxHEIGHT, e.g. 1280x720")?;
    let (w, h): (u32, u32) = (
        w.trim().parse().map_err(|_| "WIDTHxHEIGHT, e.g. 1280x720")?,
        h.trim().parse().map_err(|_| "WIDTHxHEIGHT, e.g. 1280x720")?,
    );
    if !(64..=7680).contains(&w) || !(64..=4320).contains(&h) {
        return Err("width 64 to 7680, height 64 to 4320".into());
    }
    Ok((w, h))
}

/// The game inside a packaged app, if this binary is one.
pub fn bundled_game() -> Option<PathBuf> {
    bundled_game_at(&std::env::current_exe().ok()?)
}

/// Where `cubiq package` puts the game next to the engine binary:
///
/// - Mac: `<X>.app/Contents/MacOS/<exe>` with
///   `<X>.app/Contents/Resources/game/voxel.project.toml`;
/// - Windows: `<X>/<exe>.exe` with `<X>/game/voxel.project.toml` and the
///   package stamp (`<X>/game/.voxel-package.toml`), so an engine binary that
///   merely sits beside a project folder called `game` is not mistaken for a
///   packaged game.
///
/// Checked by path shape, so it works on any OS. Returns the game folder.
pub fn bundled_game_at(exe: &Path) -> Option<PathBuf> {
    mac_bundled_game(exe).or_else(|| windows_bundled_game(exe))
}

fn mac_bundled_game(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    if macos.file_name()? != "MacOS" || contents.file_name()? != "Contents" || app.extension()? != "app" {
        return None;
    }
    let game = contents.join("Resources").join("game");
    game.join(voxel_project::project::MANIFEST_FILE).is_file().then_some(game)
}

fn windows_bundled_game(exe: &Path) -> Option<PathBuf> {
    if !exe.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    let game = exe.parent()?.join("game");
    (game.join(voxel_project::project::MANIFEST_FILE).is_file() && game.join(STAMP_FILE).is_file()).then_some(game)
}

/// Where a packaged game keeps its playable copy: the app bundle may be
/// read-only (and signed: it must not change). `~/Library/Application
/// Support/<id>/game` on a Mac, `%APPDATA%\<id>\game` on Windows.
pub fn data_dir(id: &str) -> Option<PathBuf> {
    Some(crate::platform::data_base_dir()?.join(id).join("game"))
}

/// Make `dst` a copy of the bundled game `src`, unless it already is one
/// (same stamp). Keeps `dst/.voxel` (play state). Returns whether it copied.
pub fn sync_copy(src: &Path, dst: &Path) -> std::io::Result<bool> {
    let want = std::fs::read_to_string(src.join(STAMP_FILE)).ok();
    let have = std::fs::read_to_string(dst.join(STAMP_FILE)).ok();
    if want.is_some() && want == have && dst.join(voxel_project::project::MANIFEST_FILE).is_file() {
        return Ok(false);
    }
    if dst.exists() {
        for e in std::fs::read_dir(dst)? {
            let e = e?;
            if e.file_name() == ".voxel" {
                continue;
            }
            if e.file_type()?.is_dir() {
                std::fs::remove_dir_all(e.path())?;
            } else {
                std::fs::remove_file(e.path())?;
            }
        }
    }
    let top = |rel: &Path, name: &str| rel.components().next().is_some_and(|c| c.as_os_str() == name);
    copy_tree(src, dst, &|rel| top(rel, ".voxel") || rel == Path::new(STAMP_FILE))?;
    // The stamp last: an interrupted copy is redone next time.
    if want.is_some() {
        std::fs::copy(src.join(STAMP_FILE), dst.join(STAMP_FILE))?;
    }
    Ok(true)
}

/// The game folder inside a packaged game: a Mac `.app`, or the folder
/// with the Windows program or a start script beside `game`.
pub fn packaged_game(package: &Path) -> Option<PathBuf> {
    let manifest = voxel_project::project::MANIFEST_FILE;
    let has = |g: PathBuf| g.join(manifest).is_file().then_some(g);
    if package.join(manifest).is_file() {
        return None;
    }
    has(package.join("Contents").join("Resources").join("game")).or_else(|| has(package.join("game")))
}

/// The project folder for `path`: a project itself, or a packaged game,
/// copied to where it can be written.
pub fn playable(path: &Path) -> Result<PathBuf, String> {
    match packaged_game(path) {
        Some(g) if g.join(STAMP_FILE).is_file() => unpack(&g),
        Some(g) => crate::dist::project_dir(&g),
        // Its game folder itself, straight from inside a package.
        None if path.join(STAMP_FILE).is_file() => unpack(path),
        None => crate::dist::project_dir(path),
    }
}

/// The player's own copy of a packaged game, made (again) when needed: the
/// package itself may be read-only, and signed.
fn unpack(game: &Path) -> Result<PathBuf, String> {
    let id = Stamp::read(game).map(|s| s.id).unwrap_or_else(|| "voxel-game".into());
    let dir = data_dir(&id).ok_or("cannot find a folder for game data (no home folder is set)")?;
    match sync_copy(game, &dir) {
        Ok(true) => log::info!("copied the game to {}", dir.display()),
        Ok(false) => {}
        Err(e) => return Err(format!("cannot copy the game to {}: {e}", dir.display())),
    }
    // Sounds shipped as their Hum source only (`cubiq package`): made once.
    let (made, problems) = voxel_api::session::sounds::render_missing_hum_sounds(&dir);
    if made > 0 {
        log::info!("rendered {made} sounds from their Hum sources");
    }
    for p in problems {
        log::warn!("sound not rendered: {p}");
    }
    Ok(dir)
}

/// A packaged app was started: play its game, or serve it to others.
/// `VOXEL_CAPTURE` / `VOXEL_CAPTURE_AFTER` / `VOXEL_REPLAY` /
/// `VOXEL_WINDOWED` in the environment are for tests.
pub fn run_bundled(game: &Path) -> i32 {
    let cli = <GameCli as clap::Parser>::parse();
    if let Some(GameCommand::Serve(o)) = &cli.command {
        return crate::game_cli::serve_game(game, o);
    }
    // After the command line: its messages still reach a terminal.
    if std::env::var_os("VOXEL_KEEP_CONSOLE").is_none() {
        crate::platform::hide_own_console();
    }
    let dir = match unpack(game) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let mut common = cli.common;
    common.windowed |= std::env::var_os("VOXEL_WINDOWED").is_some();
    let a = PlayArgs {
        project: dir,
        world: None,
        capture: std::env::var_os("VOXEL_CAPTURE").map(PathBuf::from),
        capture_after: std::env::var("VOXEL_CAPTURE_AFTER")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12.0),
        replay: std::env::var_os("VOXEL_REPLAY").map(PathBuf::from),
        together: cli.together,
        test: TestRun::default(),
    };
    run(common, &a)
}

pub fn run(common: Common, a: &PlayArgs) -> i32 {
    // Only an existing project: the editor would make a new one.
    let project = match playable(&a.project) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cubiq play: {e}");
            return 1;
        }
    };
    let author = match (&a.together.name, &a.together.join) {
        (Some(n), _) => n.clone(),
        (None, Some(_)) => editor::own_name(&project),
        (None, None) => PLAYER_NAME.into(),
    };
    let args = EditArgs {
        project,
        world: a.world.clone(),
        generator: "terrain".into(),
        author,
        mcp_port: None,
        capture: a.capture.clone(),
        capture_after: a.capture_after,
        replay: a.replay.clone(),
        test: a.test.clone(),
        preview: None,
        share: None,
        join: None,
        key: None,
        player: true,
        together: a.together.clone(),
    };
    editor::run(common, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_detection() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path().join("My Game.app");
        let exe = app.join("Contents/MacOS/MyGame");
        // No game inside yet.
        assert_eq!(bundled_game_at(&exe), None);
        let game = app.join("Contents/Resources/game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("voxel.project.toml"), "x").unwrap();
        assert_eq!(bundled_game_at(&exe), Some(game));
        // Wrong shapes.
        assert_eq!(bundled_game_at(&app.join("Contents/Other/MyGame")), None);
        assert_eq!(bundled_game_at(Path::new("/usr/bin/cubiq")), None);
        assert_eq!(bundled_game_at(Path::new("voxel")), None);
        // Windows layout: <X>/<exe>.exe beside <X>/game with the stamp.
        let win = d.path().join("My Game");
        let wexe = win.join("MyGame.exe");
        let wgame = win.join("game");
        std::fs::create_dir_all(&wgame).unwrap();
        std::fs::write(wgame.join("voxel.project.toml"), "x").unwrap();
        // A project folder called `game` next to an engine is not a package.
        assert_eq!(bundled_game_at(&wexe), None);
        std::fs::write(wgame.join(STAMP_FILE), "hash = \"1\"").unwrap();
        assert_eq!(bundled_game_at(&wexe), Some(wgame.clone()));
        assert_eq!(bundled_game_at(&win.join("MyGame.EXE")), Some(wgame));
        assert_eq!(bundled_game_at(&win.join("MyGame")), None);
        let notapp = d.path().join("Plain/Contents/MacOS/x");
        std::fs::create_dir_all(d.path().join("Plain/Contents/Resources/game")).unwrap();
        std::fs::write(d.path().join("Plain/Contents/Resources/game/voxel.project.toml"), "x").unwrap();
        assert_eq!(bundled_game_at(&notapp), None);
    }

    #[test]
    fn copy_follows_stamp() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("bundle");
        let dst = d.path().join("data/game");
        std::fs::create_dir_all(src.join("scripts")).unwrap();
        std::fs::create_dir_all(src.join(".voxel")).unwrap();
        std::fs::write(src.join("voxel.project.toml"), "x").unwrap();
        std::fs::write(src.join("scripts/a.luau"), "1").unwrap();
        std::fs::write(src.join(".voxel/junk"), "j").unwrap();
        std::fs::write(src.join(STAMP_FILE), "hash = \"1\"").unwrap();
        assert!(sync_copy(&src, &dst).unwrap());
        assert!(dst.join("scripts/a.luau").is_file());
        assert!(!dst.join(".voxel/junk").exists());
        // Same stamp: left alone, play state kept.
        std::fs::create_dir_all(dst.join(".voxel/play")).unwrap();
        std::fs::write(dst.join(".voxel/play/save"), "s").unwrap();
        assert!(!sync_copy(&src, &dst).unwrap());
        // New version: copied again, stale files gone, play state kept.
        std::fs::remove_file(src.join("scripts/a.luau")).unwrap();
        std::fs::write(src.join("scripts/b.luau"), "2").unwrap();
        std::fs::write(src.join(STAMP_FILE), "hash = \"2\"").unwrap();
        assert!(sync_copy(&src, &dst).unwrap());
        assert!(!dst.join("scripts/a.luau").exists());
        assert!(dst.join("scripts/b.luau").is_file());
        assert!(dst.join(".voxel/play/save").is_file());
        assert_eq!(std::fs::read_to_string(dst.join(STAMP_FILE)).unwrap(), "hash = \"2\"");
    }

    #[test]
    fn packages_and_projects_are_told_apart() {
        let d = tempfile::tempdir().unwrap();
        let put = |p: &str| {
            let p = d.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        };
        put("My.app/Contents/Resources/game/voxel.project.toml");
        put("win/game/voxel.project.toml");
        put("proj/voxel.project.toml");
        put("proj/game/voxel.project.toml");
        let at = |p: &str| packaged_game(&d.path().join(p));
        assert!(at("My.app").unwrap().ends_with("Contents/Resources/game"));
        assert!(at("win").unwrap().ends_with("win/game"));
        assert_eq!(at("proj"), None);
        assert_eq!(at("nothing"), None);
        // Not stamped by `cubiq package`: played where it is.
        assert!(playable(&d.path().join("win")).unwrap().ends_with("win/game"));
    }

    #[test]
    fn a_packaged_game_takes_a_command_line() {
        use clap::Parser;
        let args = |a: &[&str]| for_the_game(&a.iter().map(Into::into).collect::<Vec<_>>());
        assert!(args(&[]) && args(&["--join", "x"]) && args(&["serve"]));
        assert!(!args(&["play", "."]) && !args(&["mcp"]));
        let c = GameCli::try_parse_from(["g", "--join", "1.2.3.4", "--key", "k", "--name", "Ana", "--windowed"]).unwrap();
        assert_eq!(c.together.join.as_deref(), Some("1.2.3.4"));
        assert!(c.common.windowed && c.command.is_none());
        assert_eq!(parse_size("1280x720"), Ok((1280, 720)));
        assert!(parse_size("1280").is_err() && parse_size("10x10").is_err());
        let c = GameCli::try_parse_from(["g", "serve", "--port", "7801", "--max-players", "8"]).unwrap();
        let Some(GameCommand::Serve(o)) = c.command else { panic!() };
        assert_eq!((o.port, o.max_players), (7801, Some(8)));
        assert!(GameCli::try_parse_from(["g", "--host", "--join", "x"]).is_err());
        assert!(GameCli::try_parse_from(["g", "--port", "1"]).is_err());
    }

    #[test]
    fn data_dirs() {
        let d = data_dir("com.example.game").unwrap();
        assert!(d.ends_with("com.example.game/game"), "{}", d.display());
    }
}
