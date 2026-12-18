//! `voxel package`: a game project as an app players can download.
//!
//! The result is a macOS app bundle:
//!
//! ```text
//! <Name>.app/Contents/Info.plist
//! <Name>.app/Contents/MacOS/<exe>              this engine binary
//! <Name>.app/Contents/Resources/game/          the project, minus editor files
//! <Name>.app/Contents/Resources/game/.voxel-package.toml   the stamp
//! ```
//!
//! The engine binary notices it sits in such a bundle (`player::bundled_game`)
//! and starts straight into the game. On a Mac the app is also ad-hoc signed
//! and zipped; elsewhere only the folder is built.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The stamp `voxel package` writes into the bundled game folder. Packaged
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
    /// Do not make the .zip (macOS only; the .app folder is always made).
    #[arg(long)]
    pub no_zip: bool,
}

/// `<project>/package.toml`: defaults for the flags.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    name: Option<String>,
    id: Option<String>,
    version: Option<String>,
    icon: Option<PathBuf>,
}

/// What `voxel package` records about a bundle (the stamp).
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
    /// The engine binary to put in the app (normally this one).
    pub exe: PathBuf,
}

/// What `build` made.
#[derive(Debug)]
pub struct Report {
    pub app: PathBuf,
    pub zip: Option<PathBuf>,
    pub notes: Vec<String>,
}

pub fn run(a: &PackageArgs) -> i32 {
    let opts = match options(a) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("voxel package: {e}");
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
            eprintln!("voxel package: {e}");
            return 1;
        }
    };
    for n in &r.notes {
        println!("note: {n}");
    }
    println!();
    println!("Done. Your game is at:");
    println!("  {}", r.app.display());
    if let Some(z) = &r.zip {
        println!("Send players this file:");
        println!("  {}", z.display());
        println!("They unzip it and double-click \"{}.app\".", opts.name);
    }
    println!();
    println!("Next steps:");
    println!("  - Try it yourself first: double-click the app. It starts straight into the game");
    println!("    (Esc frees the mouse, Esc again quits).");
    println!("  - On other Macs, players see a warning that the app is from an unidentified");
    println!("    developer. That stays until the app is signed and notarized with an Apple");
    println!("    Developer account. Until then, players open it anyway like this:");
    println!("      right-click (or Control-click) the app > Open > Open, or");
    println!("      System Settings > Privacy & Security > scroll down > Open Anyway.");
    println!("  - The app runs on macOS 13 or later, on Macs with the same kind of processor");
    println!("    (Apple silicon or Intel) as the Mac that packaged it.");
    0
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
    Ok(Options {
        project,
        out,
        name,
        id,
        version,
        icon,
        zip: !a.no_zip,
        exe,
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

/// Build the app (and on a Mac, sign and zip it).
pub fn build(o: &Options) -> Result<Report, String> {
    let mut notes = validate(&o.project)?;
    let app = o.out.join(format!("{}.app", o.name));
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(|e| format!("cannot replace {}: {e}", app.display()))?;
    }
    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    let game = resources.join("game");
    let io = |what: &Path, e: io::Error| format!("{}: {e}", what.display());
    std::fs::create_dir_all(&macos).map_err(|e| io(&macos, e))?;
    std::fs::create_dir_all(&resources).map_err(|e| io(&resources, e))?;

    // The game: project files minus editor files (and the output folder,
    // if it is inside the project).
    let out_rel = std::fs::canonicalize(&o.out)
        .ok()
        .and_then(|out| out.strip_prefix(&o.project).ok().map(Path::to_path_buf));
    let skip = |rel: &Path| excluded_from_package(rel) || out_rel.as_deref().is_some_and(|r| !r.as_os_str().is_empty() && rel == r);
    copy_tree(&o.project, &game, &skip).map_err(|e| format!("copying the game: {e}"))?;
    let hash = hash_tree(&game, &|rel| rel == Path::new(STAMP_FILE)).map_err(|e| io(&game, e))?;
    let stamp = Stamp {
        name: o.name.clone(),
        id: o.id.clone(),
        version: o.version.clone(),
        engine: voxel_api::session::ENGINE_VERSION.into(),
        hash,
    };
    let text = toml::to_string(&stamp).map_err(|e| e.to_string())?;
    std::fs::write(game.join(STAMP_FILE), text).map_err(|e| io(&game, e))?;

    // The engine.
    let exe = exe_name(&o.name);
    let exe_path = macos.join(&exe);
    std::fs::copy(&o.exe, &exe_path).map_err(|e| format!("copying {}: {e}", o.exe.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&exe_path, std::fs::Permissions::from_mode(0o755));
    }

    let mut icon_file = None;
    if let Some(icon) = &o.icon {
        match make_icns(icon, &resources.join("AppIcon.icns")) {
            Ok(()) => icon_file = Some("AppIcon.icns"),
            Err(e) => notes.push(format!("no app icon: {e}")),
        }
    }
    let plist = info_plist(&o.name, &o.id, &exe, &o.version, icon_file);
    std::fs::write(contents.join("Info.plist"), plist).map_err(|e| io(&contents, e))?;
    std::fs::write(contents.join("PkgInfo"), "APPL????").map_err(|e| io(&contents, e))?;

    let mut zip = None;
    if cfg!(target_os = "macos") {
        match tool("codesign", &["--force", "--deep", "--sign", "-"], &app) {
            Ok(()) => notes.push("signed ad hoc (fine on this Mac; other Macs still warn)".into()),
            Err(e) => notes.push(format!("not signed: {e}")),
        }
        if o.zip {
            let z = o.out.join(format!("{}-{}-mac.zip", o.name, o.version));
            let _ = std::fs::remove_file(&z);
            let st = std::process::Command::new("ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(&app)
                .arg(&z)
                .status();
            match st {
                Ok(s) if s.success() => zip = Some(z),
                Ok(s) => notes.push(format!("no zip: ditto failed ({s})")),
                Err(e) => notes.push(format!("no zip: cannot run ditto: {e}")),
            }
        }
    } else {
        notes.push(format!(
            "built on {}: the .app folder is made, but this engine binary is for {} and the app is not signed or zipped. Run `voxel package` on a Mac to get an app Mac players can run",
            std::env::consts::OS,
            std::env::consts::OS
        ));
    }
    Ok(Report { app, zip, notes })
}

/// Run a tool on `target`; Err with its output on failure.
fn tool(cmd: &str, args: &[&str], target: &Path) -> Result<(), String> {
    let out = std::process::Command::new(cmd)
        .args(args)
        .arg(target)
        .output()
        .map_err(|e| format!("cannot run {cmd}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{cmd} failed: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// A PNG as an .icns file, with macOS's `sips` and `iconutil`.
fn make_icns(png: &Path, icns: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("making an .icns needs macOS (sips and iconutil)".into());
    }
    let tmp = std::env::temp_dir().join(format!("voxel-icon-{}.iconset", std::process::id()));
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
            exe,
        };
        let r = build(&o).unwrap();
        let app = project.join("dist/Tiny Game.app");
        assert_eq!(r.app, app);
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
