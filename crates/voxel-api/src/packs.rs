//! Free art and sound packs: import a whole downloaded pack folder at
//! once (MagicaVoxel models, glTF/GLB/OBJ models, WAV/OGG sounds), with
//! its licence checked and the credits written for the game.
//!
//! The rule (chosen by the engine's owner): CC0 and CC-BY packs are
//! accepted, and the credits CC-BY asks for are written into the game's
//! `CREDITS.md` automatically. Any other licence (non-commercial,
//! share-alike, no-derivatives, unknown) stops the import until a person
//! confirms they may use it.
//!
//! Credits live in `assets/credits.toml`; `CREDITS.md` at the project
//! root is made from it and ships with the game.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::mesh_import::{MeshImport, MeshUp};
use crate::session::Session;

/// Most files one pack import brings in.
pub const MAX_PACK_FILES: usize = 500;

/// A licence as the engine judges it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Licence {
    /// Public domain: use freely, no credit needed.
    Cc0,
    /// Use freely, but credit the author.
    CcBy,
    /// Anything else (named): needs a person's confirmation.
    Other(String),
}

impl Licence {
    pub fn label(&self) -> String {
        match self {
            Licence::Cc0 => "CC0 (public domain)".into(),
            Licence::CcBy => "CC-BY (credit the author)".into(),
            Licence::Other(s) => s.clone(),
        }
    }
}

/// Judge a licence text. None when it names no licence the engine knows.
pub fn detect_licence(text: &str) -> Option<Licence> {
    let t = text.to_ascii_lowercase().replace(['\r', '\n'], " ");
    let has = |w: &[&str]| w.iter().any(|x| t.contains(x));
    if has(&[
        "by-nc",
        "by nc",
        "noncommercial",
        "non-commercial",
        "non commercial",
        "not for commercial",
    ]) {
        return Some(Licence::Other("CC BY-NC (no commercial use)".into()));
    }
    if has(&["by-nd", "by nd", "noderivatives", "no derivatives", "no-derivatives"]) {
        return Some(Licence::Other("CC BY-ND (no changes allowed)".into()));
    }
    if has(&["by-sa", "by sa", "sharealike", "share-alike", "share alike"]) {
        return Some(Licence::Other("CC BY-SA (changes must be shared alike)".into()));
    }
    if has(&[
        "publicdomain/zero",
        "cc0",
        "cc-0",
        "cc 0",
        "creative commons zero",
        "public domain",
        "unlicense",
    ]) {
        return Some(Licence::Cc0);
    }
    if has(&[
        "licenses/by/",
        "cc-by",
        "cc by",
        "creative commons attribution",
        "attribution 4.0",
        "attribution 3.0",
        "ccby",
    ]) {
        return Some(Licence::CcBy);
    }
    if has(&[
        "gpl",
        "all rights reserved",
        "proprietary",
        "personal use only",
        "royalty",
        "standard license",
        "mit license",
    ]) {
        return Some(Licence::Other(format!(
            "not CC0 or CC-BY ({})",
            text.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("")
                .chars()
                .take(80)
                .collect::<String>()
        )));
    }
    None
}

/// The author named in a licence or readme text, if any.
pub fn detect_author(text: &str) -> Option<String> {
    let keys = [
        "created/distributed by",
        "created and distributed by",
        "created by",
        "made by",
        "author:",
        "authors:",
        "artist:",
        "copyright (c)",
        "copyright ©",
        "copyright",
        "©",
        "(c)",
    ];
    for line in text.lines().take(60) {
        let l = line.trim();
        let low = l.to_ascii_lowercase();
        for k in keys {
            if let Some(p) = low.find(k) {
                let rest = l[p + k.len()..].trim().trim_start_matches(':').trim();
                // Drop years and anything in brackets after the name.
                let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-' || c == ' ' || c == ',');
                let name: String = rest
                    .split(['(', '<', '|'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches(['.', ',', ';'])
                    .chars()
                    .take(80)
                    .collect();
                if name.len() >= 2 && !name.to_ascii_lowercase().starts_with("http") {
                    return Some(name);
                }
            }
        }
    }
    None
}

/// The first web address in a text.
pub fn detect_source(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '(' | ')' | '<' | '>' | '"' | '\'' | ',' | '[' | ']')))
        .find(|w| w.starts_with("http://") || w.starts_with("https://") || w.starts_with("www."))
        .map(|w| w.trim_end_matches('.').to_string())
}

/// A file name made into an asset name: a-z, 0-9 and '_'.
pub fn clean_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_matches('_')
        .chars()
        .take(48)
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

// ------------------------------------------------------------- credits

/// One credited pack or file.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Credit {
    /// The pack's (or file's) name.
    pub pack: String,
    pub licence: Licence,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Where it came from (web page).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Where the licence was read: a file in the project, or "given".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence_from: String,
    /// The licence's version, such as "3.0", when the licence names one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence_version: String,
    /// A person confirmed use of a licence other than CC0 or CC-BY.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
    /// What the game made from it: "prefab nature_tree", "sound door".
    #[serde(default)]
    pub items: Vec<String>,
    pub added: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct CreditsFile {
    #[serde(default, rename = "credit")]
    pub credits: Vec<Credit>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CreditsList {
    pub credits: Vec<Credit>,
    /// CREDITS.md as written (relative to the project).
    pub file: String,
    /// The credits text, ready for a credits screen.
    pub text: String,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct CreditAdd {
    /// Name of the pack or file, e.g. "Medieval Village Pack".
    pub pack: String,
    /// "CC0", "CC-BY" (or "CC-BY 4.0"), or the licence's own name.
    pub licence: String,
    #[serde(default)]
    pub author: String,
    /// Web page it came from.
    #[serde(default)]
    pub source: String,
    /// What the game uses from it, e.g. ["prefab castle", "sound bell"].
    #[serde(default)]
    pub items: Vec<String>,
    /// Only after a person confirmed the game may use a licence other
    /// than CC0 or CC-BY.
    #[serde(default)]
    pub confirmed_by_person: bool,
}

/// The version a Creative Commons licence text names ("CC BY 3.0",
/// "licenses/by/2.5/", "Attribution 3.0 Unported"), if any.
pub fn licence_version(text: &str) -> Option<&'static str> {
    let t = text.to_ascii_lowercase();
    // The licence's own link is the surest sign.
    for v in ["1.0", "2.0", "2.5", "3.0", "4.0"] {
        if t.contains(&format!("licenses/by/{v}")) {
            return Some(v);
        }
    }
    for v in ["4.0", "3.0", "2.5", "2.0", "1.0"] {
        let near = |w: &str| {
            t.match_indices(w)
                .any(|(i, _)| t[i + w.len()..].trim_start_matches([' ', '-', ':']).starts_with(v))
        };
        if near("cc by") || near("cc-by") || near("ccby") || near("attribution") || near("by") {
            return Some(v);
        }
    }
    None
}

/// "CC-BY 3.0, <its link>"; with no version known, the licence list.
fn cc_by_text(version: &str) -> String {
    if version.is_empty() {
        "CC-BY (version not given), https://creativecommons.org/licenses/".into()
    } else {
        format!("CC-BY {version}, https://creativecommons.org/licenses/by/{version}/")
    }
}

fn credits_text(c: &CreditsFile) -> String {
    let mut s = String::from("# Credits\n\nThis game uses these art and sound assets:\n\n");
    if c.credits.is_empty() {
        s.push_str("- (none yet)\n");
    }
    for k in &c.credits {
        let by = if k.author.is_empty() {
            String::new()
        } else {
            format!(" by {}", k.author)
        };
        let src = if k.source.is_empty() {
            String::new()
        } else {
            format!(" ({})", k.source)
        };
        let lic = match &k.licence {
            Licence::Cc0 => "CC0 (public domain, credited with thanks)".to_string(),
            Licence::CcBy => cc_by_text(&k.licence_version),
            Licence::Other(o) => o.clone(),
        };
        s.push_str(&format!("- **{}**{by}{src}. Licence: {lic}.\n", k.pack));
    }
    s.push_str("\nOther models, sounds and effects were made with the engine and its starter library, which needs no credit.\n");
    s
}

// ------------------------------------------------------------- pack import

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct PackImport {
    /// The unzipped pack folder: relative to the project (e.g.
    /// "assets/import/nature-kit") or absolute inside the projects folder.
    pub path: String,
    /// Put before every asset name ("nature" gives "nature_tree_oak").
    /// Left out: the folder name. "" for none.
    #[serde(default)]
    pub prefix: Option<String>,
    /// The pack's licence, when it has no licence file or the file is
    /// unclear: "CC0", "CC-BY", or the licence's name. Taken from the
    /// pack's web page.
    #[serde(default)]
    pub licence: Option<String>,
    /// The author to credit (found in the licence file when left out).
    #[serde(default)]
    pub author: Option<String>,
    /// The pack's web page (found in the licence file when left out).
    #[serde(default)]
    pub source: Option<String>,
    /// Only after a person confirmed the game may use a licence other
    /// than CC0 or CC-BY (non-commercial, share-alike, unknown...).
    #[serde(default)]
    pub confirmed_by_person: bool,
    /// 3D models (glTF/GLB/OBJ): longest side in metres. Left out: the
    /// file's own size, read as metres.
    #[serde(default)]
    pub size_m: Option<f64>,
    /// Give models project materials of their exact colours (default
    /// true); false snaps to built-in materials.
    #[serde(default = "yes")]
    pub exact_colours: bool,
    /// MagicaVoxel scenes: one prefab per object instead of one per file.
    #[serde(default)]
    pub separate_objects: bool,
    /// Replace assets the game already has with the same names.
    #[serde(default)]
    pub overwrite: bool,
    /// Only report what would be imported and the licence found.
    #[serde(default)]
    pub dry_run: bool,
    /// Most files to import (default 200, at most 500).
    #[serde(default = "two_hundred")]
    pub max_files: usize,
}

fn yes() -> bool {
    true
}

fn two_hundred() -> usize {
    200
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PackFile {
    /// Relative to the pack folder.
    pub file: String,
    /// prefab or sound.
    pub kind: String,
    /// The asset's name in the game.
    pub name: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PackFailure {
    pub file: String,
    pub error: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PackReport {
    pub pack: String,
    pub licence: Licence,
    pub licence_label: String,
    pub author: String,
    pub source: String,
    /// The licence file read, relative to the pack folder ("given" when
    /// passed in the call).
    pub licence_from: String,
    /// Imported (or, in a dry run, to import).
    pub imported: Vec<PackFile>,
    /// Already in the game (pass overwrite to replace).
    pub skipped: Vec<PackFile>,
    pub failed: Vec<PackFailure>,
    /// Files left out, by kind: "12 .fbx (FBX is not supported...)".
    pub not_supported: Vec<String>,
    pub dry_run: bool,
    pub notes: Vec<String>,
}

enum FileKind {
    Vox,
    Mesh(u8),
    Sound,
}

fn kind_of(p: &Path) -> Option<FileKind> {
    let e = p.extension()?.to_str()?.to_ascii_lowercase();
    Some(match e.as_str() {
        "vox" => FileKind::Vox,
        "glb" => FileKind::Mesh(0),
        "gltf" => FileKind::Mesh(1),
        "obj" => FileKind::Mesh(2),
        "wav" | "ogg" => FileKind::Sound,
        _ => return None,
    })
}

fn unsupported_note(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "fbx" => "FBX is not supported; most packs also ship glTF, GLB or OBJ",
        "blend" => "Blender files are not read; export glTF from Blender",
        "dae" | "3ds" | "stl" | "ply" | "x3d" | "usdz" | "usd" => "this 3D format is not supported; use glTF, GLB or OBJ",
        "mp3" | "flac" | "aiff" | "aif" | "m4a" => "only WAV and OGG sounds are read; convert to OGG or WAV",
        "qb" | "vxl" | "kv6" => "only MagicaVoxel .vox voxel files are read",
        _ => return None,
    })
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() > 20_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let hidden = p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.') || n == "__MACOSX");
        if hidden {
            continue;
        }
        if p.is_dir() {
            walk(&p, depth + 1, out);
        } else {
            out.push(p);
        }
    }
}

/// Licence and readme files at the top of a pack (and one level down).
fn licence_files(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    walk(dir, 7, &mut all); // depth 7: only the top two levels
    let mut v: Vec<PathBuf> = all
        .into_iter()
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
            let ext_ok = matches!(
                p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
                None | Some("txt" | "md" | "html" | "htm" | "rtf")
            );
            ext_ok
                && ["licen", "copying", "readme", "credit", "attribution", "terms"]
                    .iter()
                    .any(|k| n.starts_with(k) || n.contains(&format!("_{k}")))
        })
        .collect();
    // Licence files first.
    v.sort_by_key(|p| {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        (!n.starts_with("licen"), p.components().count(), n)
    });
    v
}

impl Session {
    fn credits_path(&self) -> ApiResult<PathBuf> {
        Ok(self.project_root()?.join("assets").join("credits.toml"))
    }

    fn credits_load(&self) -> ApiResult<CreditsFile> {
        let p = self.credits_path()?;
        match std::fs::read_to_string(&p) {
            Ok(t) => toml::from_str(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(CreditsFile::default()),
            Err(e) => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
        }
    }

    fn credits_store(&self, c: &CreditsFile) -> ApiResult<()> {
        let root = self.project_root()?;
        let p = self.credits_path()?;
        voxel_project::fsutil::create_dir_all(p.parent().unwrap())?;
        voxel_project::project::save_toml(&p, c)?;
        voxel_project::fsutil::atomic_write(&root.join("CREDITS.md"), credits_text(c).as_bytes())?;
        Ok(())
    }

    /// Record a credit (replacing an earlier one for the same pack, with
    /// its items kept).
    fn credits_record(&self, mut k: Credit) -> ApiResult<()> {
        let mut c = self.credits_load()?;
        if let Some(old) = c.credits.iter_mut().find(|x| x.pack == k.pack) {
            for i in std::mem::take(&mut old.items) {
                if !k.items.contains(&i) {
                    k.items.push(i);
                }
            }
            *old = k;
        } else {
            c.credits.push(k);
        }
        self.credits_store(&c)
    }

    /// Add a credit, or only its new items when the pack is credited
    /// already (its licence, date and confirmation stay as they were).
    pub(crate) fn credits_merge(&self, k: Credit) -> ApiResult<()> {
        let mut c = self.credits_load()?;
        match c.credits.iter_mut().find(|x| x.pack == k.pack) {
            Some(old) => {
                let new: Vec<String> = k.items.into_iter().filter(|i| !old.items.contains(i)).collect();
                if new.is_empty() {
                    return Ok(());
                }
                old.items.extend(new);
            }
            None => c.credits.push(k),
        }
        self.credits_store(&c)
    }

    /// The game's credits and the CREDITS.md text.
    pub fn credits_list(&self) -> ApiResult<CreditsList> {
        let c = self.credits_load()?;
        let mut notes = vec![
            "CREDITS.md ships with the game; show its text on a credits screen (CC-BY requires the credit to be visible to players)"
                .to_string(),
        ];
        if c.credits.iter().any(|k| matches!(k.licence, Licence::Other(_))) {
            notes.push(
                "some assets use a licence other than CC0 or CC-BY that a person confirmed: check its terms before selling the game".into(),
            );
        }
        Ok(CreditsList {
            text: credits_text(&c),
            credits: c.credits,
            file: "CREDITS.md".into(),
            notes,
        })
    }

    /// Add a credit by hand (an asset imported on its own, a sound found
    /// on a web page).
    pub fn credits_add(&self, req: &CreditAdd) -> ApiResult<CreditsList> {
        self.writable_root()?;
        if req.pack.trim().is_empty() || req.pack.len() > 200 {
            return Err(ApiError::invalid("pack", "give the pack's or file's name (at most 200 characters)"));
        }
        let licence = detect_licence(&req.licence).unwrap_or_else(|| Licence::Other(req.licence.trim().to_string()));
        check_licence(&licence, req.confirmed_by_person, &req.author)?;
        self.credits_record(Credit {
            pack: req.pack.trim().into(),
            licence,
            author: req.author.trim().into(),
            source: req.source.trim().into(),
            licence_from: "given".into(),
            licence_version: licence_version(&req.licence).unwrap_or_default().into(),
            confirmed: req.confirmed_by_person,
            items: req.items.clone(),
            added: voxel_project::project::now_rfc3339(),
        })?;
        self.credits_list()
    }

    /// Import a whole pack folder; see [`PackImport`].
    pub fn pack_import(&mut self, req: &PackImport) -> ApiResult<PackReport> {
        if !req.dry_run {
            self.writable_root()?;
        }
        if !(1..=MAX_PACK_FILES).contains(&req.max_files) {
            return Err(ApiError::invalid("max_files", format!("1 to {MAX_PACK_FILES}")));
        }
        let root = self.project_root()?;
        let dir = self.import_path(&req.path)?;
        if !dir.is_dir() {
            return Err(ApiError::invalid(
                "path",
                "give the pack's folder (unzip it first, e.g. into assets/import/)",
            ));
        }
        let pack_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "pack".into());
        let prefix = match &req.prefix {
            Some(p) => clean_name(p),
            None => clean_name(&pack_name)
                .chars()
                .take(24)
                .collect::<String>()
                .trim_matches('_')
                .to_string(),
        };
        let rel_of = |p: &Path| p.strip_prefix(&dir).unwrap_or(p).to_string_lossy().replace('\\', "/");

        // The licence: given, or read from the pack's files.
        let mut texts = String::new();
        let mut licence_from = String::new();
        let mut licence = None;
        let mut version = None;
        for f in licence_files(&dir) {
            let Ok(bytes) = std::fs::read(&f) else { continue };
            let t = String::from_utf8_lossy(&bytes[..bytes.len().min(64 << 10)]).into_owned();
            if licence.is_none()
                && let Some(l) = detect_licence(&t)
            {
                licence = Some(l);
                licence_from = rel_of(&f);
                version = licence_version(&t);
            }
            texts.push_str(&t);
            texts.push('\n');
        }
        if let Some(given) = &req.licence {
            licence = Some(detect_licence(given).unwrap_or_else(|| Licence::Other(given.trim().to_string())));
            licence_from = "given".into();
            version = licence_version(given);
        }
        let Some(licence) = licence else {
            return Err(ApiError::precondition(format!("no licence was found in '{}'", req.path))
                .with_field("licence")
                .with_hint("look up the licence on the pack's web page, then pass licence: \"CC0\" or \"CC-BY\" (with author for CC-BY)"));
        };
        let author = req
            .author
            .clone()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| detect_author(&texts))
            .unwrap_or_default();
        let source = req
            .source
            .clone()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| detect_source(&texts))
            .unwrap_or_default();
        if !req.dry_run {
            check_licence(&licence, req.confirmed_by_person, &author)?;
        }

        // The files: one per name, preferring MagicaVoxel, then GLB,
        // glTF, OBJ (packs often ship one model in several formats).
        let mut files = Vec::new();
        walk(&dir, 0, &mut files);
        let mut chosen: BTreeMap<(u8, String), (u8, PathBuf)> = BTreeMap::new();
        let mut unsupported: BTreeMap<String, usize> = BTreeMap::new();
        for f in files {
            let stem = clean_name(&f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
            match kind_of(&f) {
                Some(FileKind::Sound) => {
                    chosen.entry((1, stem)).or_insert((0, f));
                }
                Some(k) => {
                    let rank = match k {
                        FileKind::Vox => 0,
                        FileKind::Mesh(r) => 1 + r,
                        FileKind::Sound => unreachable!(),
                    };
                    let e = chosen.entry((0, stem)).or_insert((rank, f.clone()));
                    if rank < e.0 {
                        *e = (rank, f);
                    }
                }
                None => {
                    let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                    if unsupported_note(&ext).is_some() {
                        *unsupported.entry(ext).or_default() += 1;
                    }
                }
            }
        }
        let mut notes = Vec::new();
        let total = chosen.len();
        if total == 0 {
            return Err(
                ApiError::invalid("path", "the folder has no .vox, .glb, .gltf, .obj, .wav or .ogg files").with_hint(
                    if unsupported.is_empty() {
                        "unzip the pack into the project first".to_string()
                    } else {
                        format!("found only: {}", unsupported.keys().cloned().collect::<Vec<_>>().join(", "))
                    },
                ),
            );
        }
        if total > req.max_files {
            notes.push(format!(
                "the pack has {total} usable files; only the first {} were taken (raise max_files, up to {MAX_PACK_FILES})",
                req.max_files
            ));
        }
        let mut imported = Vec::new();
        let mut skipped = Vec::new();
        let mut failed = Vec::new();
        let mut used_names: Vec<String> = Vec::new();
        let label = licence.label();
        for ((group, stem), (_, file)) in chosen.into_iter().take(req.max_files) {
            let base = if prefix.is_empty() {
                stem.clone()
            } else {
                format!("{prefix}_{stem}")
            };
            let base: String = if base.is_empty() {
                "item".into()
            } else {
                base.chars().take(60).collect()
            };
            let mut name = base.clone();
            let mut k = 2;
            while used_names.contains(&name) {
                name = format!("{base}_{k}");
                k += 1;
            }
            used_names.push(name.clone());
            let kind = if group == 1 { "sound" } else { "prefab" };
            let entry = PackFile {
                file: rel_of(&file),
                kind: kind.into(),
                name: name.clone(),
            };
            let exists = if group == 1 {
                crate::session::sounds::sound_file(&root.join("assets").join("sounds"), &name).is_some()
            } else {
                root.join("assets").join("prefabs").join(format!("{name}.toml")).is_file()
            };
            if exists && !req.overwrite {
                skipped.push(entry);
                continue;
            }
            if req.dry_run {
                imported.push(entry);
                continue;
            }
            let path = match file.strip_prefix(&root) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => file.to_string_lossy().to_string(),
            };
            let desc = format!(
                "from {pack_name} ({})",
                match &licence {
                    Licence::Cc0 => "CC0".to_string(),
                    Licence::CcBy => format!("CC-BY{}", if author.is_empty() { String::new() } else { format!(", {author}") }),
                    Licence::Other(o) => o.clone(),
                }
            );
            let desc: String = desc.chars().take(200).collect();
            let r = if group == 1 {
                self.sound_import(&name, &path, true).map(|_| ())
            } else if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("vox")) {
                self.prefab_import_vox_with(&name, &path, &desc, true, req.exact_colours, req.separate_objects)
                    .map(|r| {
                        for m in r.more {
                            used_names.push(m.name);
                        }
                    })
            } else {
                self.prefab_import_mesh(&MeshImport {
                    name: name.clone(),
                    path: path.clone(),
                    size_m: req.size_m,
                    detail: 1,
                    up: MeshUp::default(),
                    solid: true,
                    exact_colours: req.exact_colours,
                    max_colours: 16,
                    description: desc.clone(),
                    overwrite: true,
                })
                .map(|_| ())
            };
            match r {
                Ok(()) => imported.push(entry),
                Err(e) => failed.push(PackFailure {
                    file: entry.file,
                    error: e.message.clone(),
                }),
            }
        }
        let not_supported = unsupported
            .iter()
            .map(|(ext, n)| {
                format!(
                    "{n} .{ext} file{} ({})",
                    if *n == 1 { "" } else { "s" },
                    unsupported_note(ext).unwrap_or("")
                )
            })
            .collect();
        if req.dry_run {
            notes.push(format!("dry run: nothing was changed. Licence found: {label}"));
            if let Err(e) = check_licence(&licence, req.confirmed_by_person, &author) {
                notes.push(format!("a real import would stop: {}", e.message));
            }
        } else if !imported.is_empty() {
            self.credits_record(Credit {
                pack: pack_name.clone(),
                licence: licence.clone(),
                author: author.clone(),
                source: source.clone(),
                licence_from: licence_from.clone(),
                licence_version: version.unwrap_or_default().into(),
                confirmed: req.confirmed_by_person && matches!(licence, Licence::Other(_)),
                items: imported.iter().map(|f| format!("{} {}", f.kind, f.name)).collect(),
                added: voxel_project::project::now_rfc3339(),
            })?;
            notes.push("the credit was written to assets/credits.toml and CREDITS.md (credits_list shows it)".into());
        }
        if matches!(licence, Licence::CcBy) {
            notes.push(format!(
                "CC-BY: players must see the credit '{}'; put CREDITS.md's text on a credits screen",
                if author.is_empty() { "(author)" } else { &author }
            ));
        }
        Ok(PackReport {
            pack: pack_name,
            licence_label: label,
            licence,
            author,
            source,
            licence_from,
            imported,
            skipped,
            failed,
            not_supported,
            dry_run: req.dry_run,
            notes,
        })
    }
}

/// CC0 passes; CC-BY needs an author; anything else needs a person's
/// confirmation.
fn check_licence(l: &Licence, confirmed: bool, author: &str) -> ApiResult<()> {
    match l {
        Licence::Cc0 => Ok(()),
        Licence::CcBy if author.trim().is_empty() => Err(ApiError::invalid("author", "a CC-BY pack must be credited, but no author was found")
            .with_hint("pass author: the name the pack's page asks to be credited")),
        Licence::CcBy => Ok(()),
        Licence::Other(name) if !confirmed => Err(ApiError::precondition(format!("the licence is {name}, not CC0 or CC-BY"))
            .with_field("confirmed_by_person")
            .with_hint("ask the person whether the game may use it (non-commercial licences forbid selling the game); only if they say yes, call again with confirmed_by_person: true")),
        Licence::Other(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licences_are_told_apart() {
        let kenney = "License (Creative Commons Zero, CC0)\nhttp://creativecommons.org/publicdomain/zero/1.0/\nYou may use these assets in personal and commercial projects.\nCreated/distributed by Kenney (www.kenney.nl)";
        assert_eq!(detect_licence(kenney), Some(Licence::Cc0));
        assert_eq!(detect_author(kenney).as_deref(), Some("Kenney"));
        assert_eq!(
            detect_source(kenney).as_deref(),
            Some("http://creativecommons.org/publicdomain/zero/1.0/")
        );
        assert_eq!(detect_licence("Licensed under CC-BY 4.0. Author: Jane Doe"), Some(Licence::CcBy));
        assert_eq!(
            detect_author("Licensed under CC-BY 4.0.\nAuthor: Jane Doe").as_deref(),
            Some("Jane Doe")
        );
        assert!(matches!(detect_licence("CC BY-NC 4.0"), Some(Licence::Other(_))));
        assert!(matches!(
            detect_licence("Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)"),
            Some(Licence::Other(_))
        ));
        assert_eq!(detect_licence("hello"), None);
        assert_eq!(clean_name("Tree Oak (Large)-01.glb"), "tree_oak_large_01_glb");
        assert!(check_licence(&Licence::CcBy, false, "").is_err());
        assert_eq!(licence_version("CC-BY 3.0"), Some("3.0"));
        assert_eq!(licence_version("Creative Commons Attribution 3.0 Unported"), Some("3.0"));
        assert_eq!(licence_version("https://creativecommons.org/licenses/by/2.5/"), Some("2.5"));
        assert_eq!(licence_version("CC BY 4.0"), Some("4.0"));
        assert_eq!(licence_version("CC-BY"), None);
        assert_eq!(cc_by_text("3.0"), "CC-BY 3.0, https://creativecommons.org/licenses/by/3.0/");
        assert!(check_licence(&Licence::Other("x".into()), false, "a").is_err());
        assert!(check_licence(&Licence::Other("x".into()), true, "").is_ok());
    }
}
