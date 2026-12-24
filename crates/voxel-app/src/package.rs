//! `cubiq package`: a game project as an app players can download.
//!
//! For Mac players (the default on a Mac) the result is an app bundle:
//!
//! ```text
//! <Name>.app/Contents/Info.plist
//! <Name>.app/Contents/MacOS/<exe>              this engine binary
//! <Name>.app/Contents/Resources/game/          the project, minus editor files
//! <Name>.app/Contents/Resources/game/.voxel-package.toml   the stamp
//! ```
//!
//! For Windows players (`--platform windows`, the default on Windows) it is
//! a folder with the Windows engine renamed after the game:
//!
//! ```text
//! <Name>/<exe>.exe                             the Windows engine binary
//! <Name>/game/                                 the project, minus editor files
//! <Name>/game/.voxel-package.toml              the stamp
//! ```
//!
//! The engine binary notices it sits in such a layout (`player::bundled_game`)
//! and starts straight into the game. On a Mac the app is also signed (with
//! the owner's Apple Developer ID when there is one, see `sign`) and zipped. A Windows package can be made on a Mac: the Windows engine
//! of the same version is downloaded from the GitHub release once and kept
//! in `~/.voxel/engines/`.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sign::{self, Notarizing, Signing, Trust};

/// The stamp `cubiq package` writes into the bundled game folder. Packaged
/// games compare it to know when their per-user copy is out of date.
pub const STAMP_FILE: &str = ".voxel-package.toml";
/// Optional packaging defaults in the project folder.
pub const CONFIG_FILE: &str = "package.toml";

#[derive(clap::Args, Debug, Clone)]
pub struct PackageArgs {
    /// The game project folder.
    pub project: std::path::PathBuf,
    /// Where to put the app (default: <project>/dist).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// The name players see (default: the project's name).
    #[arg(long)]
    pub name: Option<String>,
    /// Bundle identifier, reverse-DNS style, e.g. com.example.mygame.
    #[arg(long)]
    pub id: Option<String>,
    /// Version players see, e.g. 0.1.0.
    #[arg(long)]
    pub version: Option<String>,
    /// App icon: a square PNG, ideally 1024 x 1024 (made into .icns on a Mac).
    #[arg(long)]
    pub icon: Option<PathBuf>,
    /// Who the package is for: mac, windows, or both (`--platform mac,windows`).
    /// Default: this computer's kind (mac on Linux).
    #[arg(long, value_enum, value_delimiter = ',')]
    pub platform: Vec<Platform>,
    /// The Windows engine (cubiq.exe) to put in a Windows package. Default:
    /// this program on Windows; elsewhere the release of this engine version,
    /// downloaded once from GitHub.
    #[arg(long)]
    pub windows_engine: Option<PathBuf>,
    /// Do not make the .zip files (the app folders are always made).
    #[arg(long)]
    pub no_zip: bool,
    /// Sign the Mac app with this "Developer ID Application" certificate
    /// (its name or SHA-1). Default: the one in this Mac's keychain, if any.
    #[arg(long, conflicts_with = "no_sign")]
    pub sign: Option<String>,
    /// Have Apple check (notarize) the signed Mac app, with the credentials
    /// saved by `xcrun notarytool store-credentials <PROFILE>`; stop if that
    /// fails. Default: try the profile "voxel-notary" on a signed app.
    #[arg(long, value_name = "PROFILE", conflicts_with_all = ["no_sign", "no_notarize"])]
    pub notarize: Option<String>,
    /// Do not send the Mac app to Apple (quicker, for trying it yourself).
    #[arg(long)]
    pub no_notarize: bool,
    /// Do not sign with a Developer ID (other Macs then warn about the app).
    #[arg(long)]
    pub no_sign: bool,
}

/// The kinds of computer a game can be packaged for.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Mac,
    Windows,
}

impl Platform {
    /// This computer's kind; Linux packages for the Mac (the main platform).
    pub fn host() -> Platform {
        if cfg!(windows) { Platform::Windows } else { Platform::Mac }
    }
}

/// Where the GitHub releases are, for downloading the Windows engine.
pub const RELEASES: &str = "https://github.com/Rffsilva/Cubiq-Engine/releases/download";

/// `<project>/package.toml`: defaults for the flags.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    name: Option<String>,
    id: Option<String>,
    version: Option<String>,
    icon: Option<PathBuf>,
    platforms: Option<Vec<Platform>>,
}

/// What `cubiq package` records about a bundle (the stamp).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    pub name: String,
    pub id: String,
    pub version: String,
    pub engine: String,
    /// blake3 of the game files (paths and contents).
    pub hash: String,
}

impl Stamp {
    pub fn read(game: &Path) -> Option<Stamp> {
        toml::from_str(&std::fs::read_to_string(game.join(STAMP_FILE)).ok()?).ok()
    }
}

/// Everything `build` needs, flags and defaults resolved.
#[derive(Clone, Debug)]
pub struct Options {
    pub project: PathBuf,
    pub out: PathBuf,
    pub name: String,
    pub id: String,
    pub version: String,
    pub icon: Option<PathBuf>,
    pub zip: bool,
    /// The engine binary to put in the Mac app (normally this one).
    pub exe: PathBuf,
    /// Who to package for, in order, without repeats.
    pub platforms: Vec<Platform>,
    /// The Windows engine, if given (see `PackageArgs::windows_engine`).
    pub windows_exe: Option<PathBuf>,
    pub signing: Signing,
    pub notarizing: Notarizing,
}

/// One package `build` made.
#[derive(Debug)]
pub struct Built {
    pub platform: Platform,
    /// The `.app` (Mac) or the folder (Windows).
    pub app: PathBuf,
    pub zip: Option<PathBuf>,
    /// How far signing got (Mac).
    pub trust: Trust,
}

/// What `build` made.
#[derive(Debug)]
pub struct Report {
    pub built: Vec<Built>,
    pub notes: Vec<String>,
}

pub fn run(a: &PackageArgs) -> i32 {
    let opts = match options(a) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("cubiq package: {e}");
            return 2;
        }
    };
    println!(
        "Packaging {} as \"{}\" {} ({})",
        opts.project.display(),
        opts.name,
        opts.version,
        opts.id
    );
    let r = match build(&opts) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("cubiq package: {e}");
            return 1;
        }
    };
    for n in &r.notes {
        println!("note: {n}");
    }
    println!();
    for b in &r.built {
        match b.platform {
            Platform::Mac => print_mac_steps(b, &opts.name),
            Platform::Windows => print_windows_steps(b, &opts.name),
        }
    }
    println!("Playing with friends: the game's menu can open the Play together screen (game.play_together),");
    println!("and the program takes --host, or --join ADDRESS --key KEY. `cubiq serve <package>` runs a server.");
    0
}

fn print_mac_steps(b: &Built, name: &str) {
    println!("Mac: your game is at:");
    println!("  {}", b.app.display());
    if let Some(z) = &b.zip {
        println!("Send Mac players this file:");
        println!("  {}", z.display());
        println!("They unzip it and double-click \"{name}.app\".");
    }
    println!("  - Try it yourself first: double-click the app. It starts straight into the game");
    println!("    (Esc frees the mouse, Esc again quits).");
    match b.trust {
        Trust::Notarized => {
            println!("  - It is signed and notarized: other Macs open it with a double-click, after the");
            println!("    usual question about an app downloaded from the internet.");
        }
        t => {
            println!("  - On other Macs, players see a warning that Apple could not check the app.");
            if t == Trust::Signed {
                println!("    It is signed with your Developer ID but not notarized (see the notes above).");
            } else {
                println!("    That stays until the app is signed and notarized with an Apple Developer");
                println!("    account; docs/shipping.md has the one-time setup.");
            }
            println!("    Until then, players try to open it once, then go to");
            println!("      System Settings > Privacy & Security > scroll down > Open Anyway.");
        }
    }
    println!("  - The app runs on macOS 13 or later, on Macs with the same kind of processor");
    println!("    (Apple silicon or Intel) as the Mac that packaged it.");
    println!();
}

fn print_windows_steps(b: &Built, name: &str) {
    let exe = format!("{}.exe", exe_name(name));
    println!("Windows: your game is at:");
    println!("  {}", b.app.display());
    if let Some(z) = &b.zip {
        println!("Send Windows players this file:");
        println!("  {}", z.display());
        println!("They right-click it > Extract All, open the \"{name}\" folder and double-click {exe}.");
    }
    println!("  - It runs on 64-bit Windows 10 or 11 with a DirectX 12 or Vulkan graphics card.");
    println!("  - Windows SmartScreen warns about apps from unknown publishers until the .exe is");
    println!("    signed with a code-signing certificate. Until then, players click");
    println!("      More info > Run anyway.");
    println!("  - Saves and the playable copy of the game go to %APPDATA%\\<game id>.");
    println!();
}

/// Resolve flags, `<project>/package.toml` and defaults.
fn options(a: &PackageArgs) -> Result<Options, String> {
    let project = std::fs::canonicalize(&a.project).map_err(|e| format!("{}: {e}", a.project.display()))?;
    let cfg_path = project.join(CONFIG_FILE);
    let cfg: Config = match std::fs::read_to_string(&cfg_path) {
        Ok(t) => toml::from_str(&t).map_err(|e| format!("{}: {e}", cfg_path.display()))?,
        Err(_) => Config::default(),
    };
    let manifest: voxel_project::Manifest = {
        let p = project.join(voxel_project::project::MANIFEST_FILE);
        let t = std::fs::read_to_string(&p).map_err(|_| format!("{} is not a game project (no {})", project.display(), p.display()))?;
        toml::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))?
    };
    let name = a
        .name
        .clone()
        .or(cfg.name)
        .unwrap_or_else(|| crate::new_game::title_from(&manifest.name));
    let name = name.trim().to_string();
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.starts_with('.') {
        return Err(format!("the name \"{name}\" cannot be an app name (no / \\ : or leading dot)"));
    }
    let id = a.id.clone().or(cfg.id).unwrap_or_else(|| format!("games.voxel.{}", slug(&name)));
    check_id(&id)?;
    let version = a.version.clone().or(cfg.version).unwrap_or_else(|| "0.1.0".into());
    check_version(&version)?;
    let icon = a
        .icon
        .clone()
        .or(cfg.icon.map(|i| if i.is_absolute() { i } else { project.join(i) }));
    if let Some(i) = &icon
        && !i.is_file()
    {
        return Err(format!("icon {} not found", i.display()));
    }
    let out = match &a.out {
        Some(o) if o.is_absolute() => o.clone(),
        Some(o) => std::env::current_dir().map_err(|e| e.to_string())?.join(o),
        None => project.join("dist"),
    };
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program's file: {e}"))?;
    let mut platforms = Vec::new();
    for p in if a.platform.is_empty() {
        cfg.platforms.unwrap_or_default()
    } else {
        a.platform.clone()
    } {
        if !platforms.contains(&p) {
            platforms.push(p);
        }
    }
    if platforms.is_empty() {
        platforms.push(Platform::host());
    }
    let windows_exe = match &a.windows_engine {
        Some(p) if p.is_file() => Some(p.clone()),
        Some(p) => return Err(format!("Windows engine {} not found", p.display())),
        None => None,
    };
    Ok(Options {
        project,
        out,
        name,
        id,
        version,
        icon,
        zip: !a.no_zip,
        exe,
        platforms,
        windows_exe,
        signing: match &a.sign {
            _ if a.no_sign => Signing::AdHoc,
            Some(i) => Signing::Identity(i.clone()),
            None => Signing::Auto,
        },
        notarizing: match &a.notarize {
            _ if a.no_notarize => Notarizing::Off,
            Some(p) => Notarizing::Profile(p.clone()),
            None => Notarizing::Auto,
        },
    })
}

/// Lowercase letters, digits and dashes, for ids.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { "game".into() } else { s }
}

/// The executable's file name inside the app: the name without spaces or
/// odd characters.
pub fn exe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if s.is_empty() { "game".into() } else { s }
}

fn check_id(id: &str) -> Result<(), String> {
    let ok =
        id.contains('.') && id.split('.').all(|p| !p.is_empty()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "bundle id \"{id}\" is not valid: use reverse-DNS form with letters, digits, '-' and '.', e.g. com.example.mygame"
        ))
    }
}

fn check_version(v: &str) -> Result<(), String> {
    let ok = (1..=3).contains(&v.split('.').count()) && v.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if ok {
        Ok(())
    } else {
        Err(format!("version \"{v}\" is not valid: use numbers and dots, e.g. 0.1.0"))
    }
}

/// Project files players do not get: editor state, builds, version
/// control, AI-agent setup.
pub fn excluded_from_package(rel: &Path) -> bool {
    let mut parts = rel.components();
    let Some(first) = parts.next() else { return false };
    let first = first.as_os_str();
    let top = parts.next().is_none();
    if rel.file_name().is_some_and(|n| n == ".DS_Store") {
        return true;
    }
    [".voxel", "dist", ".git", ".claude"].iter().any(|n| first == *n)
        || (top
            && [".mcp.json", "CLAUDE.md", CONFIG_FILE, STAMP_FILE, ".gitignore"]
                .iter()
                .any(|n| first == *n))
}

/// Copy `src` into `dst` (created), skipping paths (relative to `src`) for
/// which `skip` is true. Returns the number of files copied.
pub fn copy_tree(src: &Path, dst: &Path, skip: &dyn Fn(&Path) -> bool) -> io::Result<u64> {
    let mut n = 0;
    std::fs::create_dir_all(dst)?;
    let (files, dirs) = walk(src, skip)?;
    // Empty folders too (a project's `prefabs/` may be empty).
    for rel in dirs {
        std::fs::create_dir_all(dst.join(rel))?;
    }
    for rel in files {
        let to = dst.join(&rel);
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(src.join(&rel), &to)?;
        n += 1;
    }
    Ok(n)
}

/// Files and folders under `root` (relative paths, sorted), without
/// skipped ones.
fn walk(root: &Path, skip: &dyn Fn(&Path) -> bool) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut out = Vec::new();
    let mut dirs = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(root.join(&dir))? {
            let e = e?;
            let rel = dir.join(e.file_name());
            if skip(&rel) {
                continue;
            }
            // Follows symlinks: the bundle gets real files.
            let meta = std::fs::metadata(e.path())?;
            if meta.is_dir() {
                dirs.push(rel.clone());
                stack.push(rel);
            } else if meta.is_file() {
                out.push(rel);
            }
        }
    }
    out.sort();
    dirs.sort();
    Ok((out, dirs))
}

/// A fingerprint of the files under `root` (paths and contents).
pub fn hash_tree(root: &Path, skip: &dyn Fn(&Path) -> bool) -> io::Result<String> {
    let mut h = blake3::Hasher::new();
    for rel in walk(root, skip)?.0 {
        let name = rel.to_string_lossy().replace('\\', "/");
        h.update(&(name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        let bytes = std::fs::read(root.join(&rel))?;
        h.update(&(bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    Ok(h.finalize().to_hex().to_string())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The app's Info.plist. `icon` is the .icns file name in Resources.
pub fn info_plist(name: &str, id: &str, exe: &str, version: &str, icon: Option<&str>) -> String {
    let mut keys: Vec<(&str, String)> = vec![
        ("CFBundleName", format!("<string>{}</string>", xml_escape(name))),
        ("CFBundleDisplayName", format!("<string>{}</string>", xml_escape(name))),
        ("CFBundleIdentifier", format!("<string>{}</string>", xml_escape(id))),
        ("CFBundleExecutable", format!("<string>{}</string>", xml_escape(exe))),
        ("CFBundleShortVersionString", format!("<string>{}</string>", xml_escape(version))),
        ("CFBundleVersion", format!("<string>{}</string>", xml_escape(version))),
        ("CFBundlePackageType", "<string>APPL</string>".into()),
        ("CFBundleInfoDictionaryVersion", "<string>6.0</string>".into()),
        ("LSMinimumSystemVersion", "<string>13.0</string>".into()),
        ("NSHighResolutionCapable", "<true/>".into()),
        ("LSApplicationCategoryType", "<string>public.app-category.games</string>".into()),
    ];
    if let Some(i) = icon {
        keys.push(("CFBundleIconFile", format!("<string>{}</string>", xml_escape(i))));
    }
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    for (k, v) in keys {
        s += &format!("\t<key>{k}</key>\n\t{v}\n");
    }
    s += "</dict>\n</plist>\n";
    s
}

/// Check the project can be played: it opens, has a default world that
/// opens, and its scripts have no errors.
pub fn validate(project: &Path) -> Result<Vec<String>, String> {
    let mut s = voxel_api::Session::new(voxel_api::SessionConfig::default());
    let p = project.to_string_lossy().to_string();
    let info = s.project_open(&p).map_err(|e| format!("cannot open {}: {e}", project.display()))?;
    let Some(world) = info.default_world.clone() else {
        return Err("the project has no default world: players would have nothing to start in. Set one in the editor (Worlds tab) or with the MCP tool".into());
    };
    if info.open_world.as_deref() != Some(world.as_str()) {
        let why = info.notes.join("; ");
        return Err(format!("the default world '{world}' does not open: {why}"));
    }
    s.close();
    let scripts = voxel_script::load_dir(project)?;
    let problems = voxel_script::check(&scripts);
    let (errors, warnings): (Vec<_>, Vec<_>) = problems.iter().partition(|p| p.severity == "error");
    if !errors.is_empty() {
        let list: Vec<String> = errors
            .iter()
            .map(|p| format!("  {}", crate::editor::play::problem_line(p)))
            .collect();
        return Err(format!(
            "the scripts have {} error(s); fix them first:\n{}",
            errors.len(),
            list.join("\n")
        ));
    }
    Ok(warnings
        .iter()
        .map(|p| format!("script warning: {}", crate::editor::play::problem_line(p)))
        .collect())
}

/// Build a package for each platform asked for.
pub fn build(o: &Options) -> Result<Report, String> {
    let mut notes = validate(&o.project)?;
    let mut built = Vec::new();
    for p in &o.platforms {
        built.push(match p {
            Platform::Mac => build_mac(o, &mut notes)?,
            Platform::Windows => build_windows(o, &mut notes)?,
        });
    }
    Ok(Report { built, notes })
}

fn io_err(what: &Path, e: io::Error) -> String {
    format!("{}: {e}", what.display())
}

/// Copy the game into `game` (created) and write the stamp.
fn stage_game(o: &Options, game: &Path, notes: &mut Vec<String>) -> Result<(), String> {
    // The game: project files minus editor files (and the output folder,
    // if it is inside the project).
    let out_rel = std::fs::canonicalize(&o.out)
        .ok()
        .and_then(|out| out.strip_prefix(&o.project).ok().map(Path::to_path_buf));
    let skip = |rel: &Path| excluded_from_package(rel) || out_rel.as_deref().is_some_and(|r| !r.as_os_str().is_empty() && rel == r);
    copy_tree(&o.project, game, &skip).map_err(|e| format!("copying the game: {e}"))?;
    let (n, saved) = slim_sounds(game);
    if n > 0 {
        let note = format!(
            "{n} sounds ship as their Hum sources ({:.1} MB smaller); the game renders them on its first start",
            saved as f64 / 1e6
        );
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    if std::fs::read_to_string(game.join("CREDITS.md")).is_ok_and(|t| t.contains("CC-BY")) {
        let note = "the game uses CC-BY assets or recordings: CREDITS.md ships with it; show its text on a credits screen".to_string();
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    let hash = hash_tree(game, &|rel| rel == Path::new(STAMP_FILE)).map_err(|e| io_err(game, e))?;
    let stamp = Stamp {
        name: o.name.clone(),
        id: o.id.clone(),
        version: o.version.clone(),
        engine: voxel_api::session::ENGINE_VERSION.into(),
        hash,
    };
    let text = toml::to_string(&stamp).map_err(|e| e.to_string())?;
    std::fs::write(game.join(STAMP_FILE), text).map_err(|e| io_err(game, e))
}

/// Sounds written in Hum ship as their source alone when the WAV next to
/// it is just what the source renders: a few hundred bytes instead of
/// megabytes. The game renders them on its first start
/// (`player::run_bundled`). Returns how many and the bytes saved.
pub fn slim_sounds(game: &Path) -> (usize, u64) {
    let dir = game.join("assets").join("sounds");
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return (0, 0);
    };
    let (mut n, mut saved) = (0, 0);
    for p in rd.flatten().map(|e| e.path()) {
        if p.extension().is_none_or(|x| x != "hum") {
            continue;
        }
        let wav = p.with_extension("wav");
        let (Ok(src), Ok(bytes)) = (std::fs::read_to_string(&p), std::fs::read(&wav)) else {
            continue;
        };
        if voxel_api::session::sounds::wav_is_rendered_hum(&src, &bytes) && std::fs::remove_file(&wav).is_ok() {
            n += 1;
            saved += bytes.len() as u64;
        }
    }
    (n, saved)
}

/// Build the Mac app (and on a Mac, sign and zip it).
fn build_mac(o: &Options, notes: &mut Vec<String>) -> Result<Built, String> {
    let app = o.out.join(format!("{}.app", o.name));
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(|e| format!("cannot replace {}: {e}", app.display()))?;
    }
    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    let game = resources.join("game");
    let io = io_err;
    std::fs::create_dir_all(&macos).map_err(|e| io(&macos, e))?;
    std::fs::create_dir_all(&resources).map_err(|e| io(&resources, e))?;
    stage_game(o, &game, notes)?;

    // The engine.
    let exe = exe_name(&o.name);
    let exe_path = macos.join(&exe);
    std::fs::copy(&o.exe, &exe_path).map_err(|e| format!("copying {}: {e}", o.exe.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&exe_path, std::fs::Permissions::from_mode(0o755));
    }

    // The game's own icon, or Cubiq's when it has none.
    let mut icon_file = None;
    let engine_icon = std::env::temp_dir().join(format!("cubiq-icon-{}.png", std::process::id()));
    let icon = match &o.icon {
        Some(i) => Some(i.clone()),
        None => std::fs::write(&engine_icon, crate::icon::APP_PNG).ok().map(|()| {
            notes.push("the app has Cubiq's icon; set icon in package.toml (a square PNG) for the game's own".into());
            engine_icon.clone()
        }),
    };
    if let Some(icon) = &icon {
        match make_icns(icon, &resources.join("AppIcon.icns")) {
            Ok(()) => icon_file = Some("AppIcon.icns"),
            Err(e) => notes.push(format!("no app icon: {e}")),
        }
    }
    let _ = std::fs::remove_file(&engine_icon);
    let plist = info_plist(&o.name, &o.id, &exe, &o.version, icon_file);
    std::fs::write(contents.join("Info.plist"), plist).map_err(|e| io(&contents, e))?;
    std::fs::write(contents.join("PkgInfo"), "APPL????").map_err(|e| io(&contents, e))?;

    let mut zip = None;
    let mut trust = Trust::Local;
    if cfg!(target_os = "macos") {
        trust = sign::sign_app(&app, &o.signing, &o.notarizing, &o.out, notes)?;
        // After signing: the zip carries the stapled ticket.
        if o.zip {
            let z = o.out.join(format!("{}-{}-mac.zip", o.name, o.version));
            match make_zip(&app, &z) {
                Ok(()) => zip = Some(z),
                Err(e) => notes.push(format!("no Mac zip: {e}")),
            }
        }
    } else {
        notes.push(format!(
            "built on {}: the .app folder is made, but this engine binary is for {} and the app is not signed or zipped. Run `cubiq package` on a Mac to get an app Mac players can run",
            std::env::consts::OS,
            std::env::consts::OS
        ));
    }
    Ok(Built {
        platform: Platform::Mac,
        app,
        zip,
        trust,
    })
}

/// Build the Windows folder (and zip it).
fn build_windows(o: &Options, notes: &mut Vec<String>) -> Result<Built, String> {
    let engine = windows_engine(o)?;
    let dir = o.out.join(&o.name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("cannot replace {}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
    stage_game(o, &dir.join("game"), notes)?;
    let exe_path = dir.join(format!("{}.exe", exe_name(&o.name)));
    std::fs::copy(&engine, &exe_path).map_err(|e| format!("copying {}: {e}", engine.display()))?;
    if o.icon.is_some() {
        notes.push("the Windows .exe keeps the engine's icon (custom Windows icons are not supported yet)".into());
    }
    let mut zip = None;
    if o.zip {
        let z = o.out.join(format!("{}-{}-windows.zip", o.name, o.version));
        match make_zip(&dir, &z) {
            Ok(()) => zip = Some(z),
            Err(e) => notes.push(format!("no Windows zip: {e}")),
        }
    }
    Ok(Built {
        platform: Platform::Windows,
        app: dir,
        zip,
        trust: Trust::Local,
    })
}

/// `folder` zipped as `zip`, with `folder` itself as the top entry. Uses
/// the zip tools each system ships: ditto on macOS, tar on Windows 10+,
/// zip elsewhere.
fn make_zip(folder: &Path, zip: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(zip);
    let parent = folder.parent().ok_or("the folder has no parent")?;
    let name = folder.file_name().ok_or("the folder has no name")?;
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("ditto");
        c.args(["-c", "-k", "--keepParent"]).arg(folder).arg(zip);
        c
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("tar");
        c.args(["-a", "-c", "-f"]).arg(zip).arg("-C").arg(parent).arg(name);
        c
    } else {
        let mut c = std::process::Command::new("zip");
        c.args(["-q", "-r", "-X"]).arg(zip).arg(name).current_dir(parent);
        c
    };
    let prog = cmd.get_program().to_string_lossy().to_string();
    match cmd.output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!("{prog} failed: {}", String::from_utf8_lossy(&out.stderr).trim())),
        Err(e) => Err(format!("cannot run {prog}: {e}")),
    }
}

/// The Windows engine for a Windows package: given, this program (on
/// Windows), or the release of this version from GitHub, kept in
/// `~/.voxel/engines/v<version>/windows-x86_64/cubiq.exe`.
fn windows_engine(o: &Options) -> Result<PathBuf, String> {
    if let Some(p) = &o.windows_exe {
        return Ok(p.clone());
    }
    if cfg!(windows) {
        return Ok(o.exe.clone());
    }
    let version = voxel_api::session::ENGINE_VERSION;
    let home = crate::platform::home_dir().ok_or("no home folder (HOME) to keep the Windows engine in")?;
    let cached = home
        .join(".voxel")
        .join("engines")
        .join(format!("v{version}"))
        .join("windows-x86_64")
        .join("cubiq.exe");
    if cached.is_file() {
        return Ok(cached);
    }
    println!("Downloading the Windows engine v{version} (once; kept in {})", cached.display());
    download_windows_engine(version, &cached).map_err(|e| {
        format!(
            "{e}\nA Windows package needs the Windows engine of the same version (v{version}). \
             Download cubiq-v{version}-windows-x86_64.zip from {RELEASES}/v{version}/ yourself \
             and pass its bin\\cubiq.exe with --windows-engine, or package on a Windows PC."
        )
    })?;
    Ok(cached)
}

fn download_windows_engine(version: &str, dest: &Path) -> Result<(), String> {
    let name = format!("cubiq-v{version}-windows-x86_64");
    let tmp = std::env::temp_dir().join(format!("voxel-win-engine-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| io_err(&tmp, e))?;
    let r = (|| {
        let zip = tmp.join(format!("{name}.zip"));
        let sums = tmp.join("SHA256SUMS");
        for (url, to) in [
            (format!("{RELEASES}/v{version}/{name}.zip"), &zip),
            (format!("{RELEASES}/v{version}/SHA256SUMS"), &sums),
        ] {
            let out = std::process::Command::new("curl")
                .args(["-fsSL", "--retry", "2", "-o"])
                .arg(to)
                .arg(&url)
                .output()
                .map_err(|e| format!("cannot run curl: {e}"))?;
            if !out.status.success() {
                return Err(format!("downloading {url} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
            }
        }
        let want = std::fs::read_to_string(&sums)
            .map_err(|e| io_err(&sums, e))?
            .lines()
            .find_map(|l| {
                let (h, f) = l.split_once(char::is_whitespace)?;
                (f.trim().trim_start_matches('*') == format!("{name}.zip")).then(|| h.to_ascii_lowercase())
            })
            .ok_or_else(|| format!("SHA256SUMS of v{version} does not list {name}.zip"))?;
        let have = sha256_hex(&std::fs::read(&zip).map_err(|e| io_err(&zip, e))?);
        if have != want {
            return Err(format!("{name}.zip does not match its checksum (got {have}, want {want})"));
        }
        // bsdtar (macOS, Windows) reads zip files; GNU tar does not, so unzip there.
        let ok = std::process::Command::new("tar")
            .arg("-xf")
            .arg(&zip)
            .arg("-C")
            .arg(&tmp)
            .output()
            .is_ok_and(|o| o.status.success())
            || std::process::Command::new("unzip")
                .args(["-q", "-o"])
                .arg(&zip)
                .arg("-d")
                .arg(&tmp)
                .output()
                .is_ok_and(|o| o.status.success());
        let exe = tmp.join(&name).join("bin").join("cubiq.exe");
        if !ok || !exe.is_file() {
            return Err(format!("cannot unpack {name}.zip (needs tar or unzip)"));
        }
        let dir = dest.parent().ok_or("bad cache path")?;
        std::fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
        std::fs::copy(&exe, dest).map_err(|e| io_err(dest, e))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A PNG as an .icns file, with macOS's `sips` and `iconutil`.
fn make_icns(png: &Path, icns: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("making an .icns needs macOS (sips and iconutil)".into());
    }
    let tmp = std::env::temp_dir().join(format!("cubiq-icon-{}.iconset", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let r = (|| {
        for size in [16u32, 32, 128, 256, 512] {
            for scale in [1u32, 2] {
                let px = (size * scale).to_string();
                let name = if scale == 1 {
                    format!("icon_{size}x{size}.png")
                } else {
                    format!("icon_{size}x{size}@2x.png")
                };
                let out = std::process::Command::new("sips")
                    .args(["-z", &px, &px])
                    .arg(png)
                    .arg("--out")
                    .arg(tmp.join(name))
                    .output()
                    .map_err(|e| format!("cannot run sips: {e}"))?;
                if !out.status.success() {
                    return Err(format!("sips failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
                }
            }
        }
        let out = std::process::Command::new("iconutil")
            .args(["-c", "icns"])
            .arg(&tmp)
            .arg("-o")
            .arg(icns)
            .output()
            .map_err(|e| format!("cannot run iconutil: {e}"))?;
        if !out.status.success() {
            return Err(format!("iconutil failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn exclusions() {
        for p in [
            ".voxel/play/x",
            "dist/Game.app/x",
            ".git/HEAD",
            ".mcp.json",
            "CLAUDE.md",
            ".claude/settings.json",
            "package.toml",
            "a/.DS_Store",
        ] {
            assert!(excluded_from_package(Path::new(p)), "{p}");
        }
        for p in [
            "voxel.project.toml",
            "worlds/main/world.toml",
            "scripts/a.luau",
            "docs/CLAUDE.md",
            "a/dist/x",
        ] {
            assert!(!excluded_from_package(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn copy_and_hash() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        write(&src.join("voxel.project.toml"), "x");
        write(&src.join("scripts/a.luau"), "print(1)");
        write(&src.join(".voxel/play/state"), "big");
        write(&src.join("CLAUDE.md"), "agent notes");
        std::fs::create_dir_all(src.join("prefabs")).unwrap();
        let dst = d.path().join("dst");
        let n = copy_tree(&src, &dst, &excluded_from_package).unwrap();
        assert_eq!(n, 2);
        assert!(dst.join("scripts/a.luau").is_file());
        assert!(!dst.join(".voxel").exists());
        assert!(!dst.join("CLAUDE.md").exists());
        assert!(dst.join("prefabs").is_dir());
        let h1 = hash_tree(&src, &excluded_from_package).unwrap();
        assert_eq!(h1, hash_tree(&dst, &|_| false).unwrap());
        write(&src.join("scripts/a.luau"), "print(2)");
        assert_ne!(h1, hash_tree(&src, &excluded_from_package).unwrap());
    }

    #[test]
    fn plist() {
        let p = info_plist("My <Game>", "com.example.game", "MyGame", "1.2.3", Some("AppIcon.icns"));
        for want in [
            "<key>CFBundleName</key>\n\t<string>My &lt;Game&gt;</string>",
            "<key>CFBundleDisplayName</key>",
            "<key>CFBundleIdentifier</key>\n\t<string>com.example.game</string>",
            "<key>CFBundleExecutable</key>\n\t<string>MyGame</string>",
            "<key>CFBundleShortVersionString</key>\n\t<string>1.2.3</string>",
            "<key>CFBundleVersion</key>\n\t<string>1.2.3</string>",
            "<key>CFBundlePackageType</key>\n\t<string>APPL</string>",
            "<key>LSMinimumSystemVersion</key>\n\t<string>13.0</string>",
            "<key>NSHighResolutionCapable</key>\n\t<true/>",
            "<key>LSApplicationCategoryType</key>\n\t<string>public.app-category.games</string>",
            "<key>CFBundleIconFile</key>\n\t<string>AppIcon.icns</string>",
        ] {
            assert!(p.contains(want), "missing {want} in\n{p}");
        }
        assert!(!info_plist("G", "a.b", "G", "1", None).contains("CFBundleIconFile"));
    }

    #[test]
    fn checksum() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn names_and_checks() {
        assert_eq!(slug("My Cool Game!"), "my-cool-game");
        assert_eq!(exe_name("My Cool Game!"), "MyCoolGame");
        assert_eq!(exe_name("!!"), "game");
        assert!(check_id("com.example.game").is_ok());
        assert!(check_id("nodots").is_err());
        assert!(check_id("com..x").is_err());
        assert!(check_version("0.1.0").is_ok());
        assert!(check_version("1.a").is_err());
    }

    /// Issue #66: a sound written in Hum ships as its source alone and is
    /// made again on the first start; other sounds ship as they are.
    #[test]
    fn hum_sounds_ship_as_sources() {
        let d = tempfile::tempdir().unwrap();
        let project = d.path().join("tune");
        {
            let mut s = voxel_api::Session::new(voxel_api::SessionConfig::default());
            s.project_create(&project.to_string_lossy(), None, "test").unwrap();
            s.world_create("main", "flat", &serde_json::Value::Null, 1, "", true).unwrap();
            let src = "tempo 120\nvoice lead = flute\nlead: | E5 D5 C5 . |\n";
            s.sound_write_hum("tune", src, false).unwrap();
            s.sound_save_samples("plain", &[0.1, -0.2, 0.3, 0.0], false).unwrap();
            // A sound made from a recording (a take) keeps its WAV: the
            // recording may come from a library players do not have.
            let rec: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
            s.sound_save_samples("clang", &rec, false).unwrap();
            s.sound_write_hum("hit", "take t = clang.wav\nat 0 t x\n", false).unwrap();
            s.close();
        }
        let sounds = project.join("assets/sounds");
        let original = std::fs::read(sounds.join("tune.wav")).unwrap();
        let game = d.path().join("staged");
        copy_tree(&project, &game, &excluded_from_package).unwrap();
        let (n, saved) = slim_sounds(&game);
        assert_eq!(n, 1);
        assert_eq!(saved, original.len() as u64);
        let staged = game.join("assets/sounds");
        assert!(staged.join("tune.hum").is_file());
        assert!(!staged.join("tune.wav").exists());
        assert!(staged.join("plain.wav").is_file());
        assert!(staged.join("hit.wav").is_file() && staged.join("hit.hum").is_file());
        // A changed WAV (no longer what the source makes) is kept.
        std::fs::write(sounds.join("tune.wav"), &original[..original.len() - 2]).unwrap();
        let game2 = d.path().join("staged2");
        copy_tree(&project, &game2, &excluded_from_package).unwrap();
        assert_eq!(slim_sounds(&game2).0, 0);
        // First start: the sound is made again, the same to the bit.
        let (made, problems) = voxel_api::session::sounds::render_missing_hum_sounds(&game);
        assert_eq!((made, problems.len()), (1, 0), "{problems:?}");
        assert_eq!(std::fs::read(staged.join("tune.wav")).unwrap(), original);
        assert_eq!(voxel_api::session::sounds::render_missing_hum_sounds(&game).0, 0);
    }

    /// A tiny project made through the API, packaged: the bundle layout.
    #[test]
    fn package_tiny_project() {
        let d = tempfile::tempdir().unwrap();
        let project = d.path().join("tiny");
        {
            let mut s = voxel_api::Session::new(voxel_api::SessionConfig::default());
            s.project_create(&project.to_string_lossy(), None, "test").unwrap();
            s.world_create("main", "flat", &serde_json::Value::Null, 1, "", true).unwrap();
            s.close();
        }
        write(&project.join("scripts/hello.luau"), "-- nothing\n");
        write(&project.join("CLAUDE.md"), "agent notes");
        write(&project.join(".voxel/play/junk"), "x");
        let exe = d.path().join("fake-voxel");
        std::fs::write(&exe, b"binary").unwrap();
        let o = Options {
            project: std::fs::canonicalize(&project).unwrap(),
            out: project.join("dist"),
            name: "Tiny Game".into(),
            id: "com.example.tiny".into(),
            version: "0.2.0".into(),
            icon: None,
            zip: false,
            exe: exe.clone(),
            platforms: vec![Platform::Mac],
            windows_exe: None,
            signing: Signing::AdHoc,
            notarizing: Notarizing::Off,
        };
        let r = build(&o).unwrap();
        let app = project.join("dist/Tiny Game.app");
        assert_eq!(r.built.len(), 1);
        assert_eq!(r.built[0].app, app);
        let c = app.join("Contents");
        assert_eq!(std::fs::read(c.join("MacOS/TinyGame")).unwrap(), b"binary");
        let plist = std::fs::read_to_string(c.join("Info.plist")).unwrap();
        assert!(plist.contains("<string>com.example.tiny</string>"));
        let game = c.join("Resources/game");
        assert!(game.join(voxel_project::project::MANIFEST_FILE).is_file());
        assert!(game.join("scripts/hello.luau").is_file());
        assert!(game.join("worlds").is_dir());
        assert!(!game.join(".voxel").exists());
        assert!(!game.join("CLAUDE.md").exists());
        assert!(!game.join("dist").exists());
        let stamp = Stamp::read(&game).unwrap();
        assert_eq!(stamp.id, "com.example.tiny");
        assert_eq!(stamp.version, "0.2.0");
        assert_eq!(stamp.hash, hash_tree(&game, &|rel| rel == Path::new(STAMP_FILE)).unwrap());
        // The packaged binary would find this game.
        assert_eq!(crate::player::bundled_game_at(&c.join("MacOS/TinyGame")), Some(game.clone()));
        // Packaging again replaces the app.
        build(&o).unwrap();

        // Windows, with a given engine: <Name>/<exe>.exe beside <Name>/game.
        let win_exe = d.path().join("cubiq.exe");
        std::fs::write(&win_exe, b"windows binary").unwrap();
        let ow = Options {
            platforms: vec![Platform::Windows, Platform::Mac],
            windows_exe: Some(win_exe),
            ..o.clone()
        };
        let r = build(&ow).unwrap();
        assert_eq!(
            r.built.iter().map(|b| b.platform).collect::<Vec<_>>(),
            vec![Platform::Windows, Platform::Mac]
        );
        let win = project.join("dist/Tiny Game");
        assert_eq!(r.built[0].app, win);
        assert_eq!(std::fs::read(win.join("TinyGame.exe")).unwrap(), b"windows binary");
        let wgame = win.join("game");
        assert!(wgame.join("scripts/hello.luau").is_file());
        assert!(!wgame.join("CLAUDE.md").exists());
        assert_eq!(Stamp::read(&wgame).unwrap().hash, stamp.hash);
        assert_eq!(crate::player::bundled_game_at(&win.join("TinyGame.exe")), Some(wgame));

        // Script errors stop packaging, listed.
        write(&project.join("scripts/bad.luau"), "if then end end\n");
        let e = build(&o).unwrap_err();
        assert!(e.contains("bad.luau"), "{e}");
    }

    #[test]
    fn no_default_world() {
        let d = tempfile::tempdir().unwrap();
        let project = d.path().join("empty");
        let mut s = voxel_api::Session::new(voxel_api::SessionConfig::default());
        s.project_create(&project.to_string_lossy(), None, "test").unwrap();
        s.close();
        let e = validate(&project).unwrap_err();
        assert!(e.contains("default world"), "{e}");
    }
}
