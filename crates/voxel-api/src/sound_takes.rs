//! Real recordings for Hum takes: which sound libraries a game reaches,
//! finding recordings by words, and the credits the recordings it uses
//! need.
//!
//! A game reaches its own sounds folder (`assets/sounds`, takes name files
//! there by path), the library folders listed in `sound_library.toml` at
//! the project root, the shared libraries of this machine (the
//! `CUBIQ_SOUND_LIBRARY` environment variable: folders separated like
//! PATH) and the engine's built-in recordings (`builtin/...`). Each
//! library folder has an index (`cubiq-sounds.tsv`, made by
//! `sound_library {"index": ...}` or `cubiq sound-index`).
//!
//! A sound written with takes from a library gets credits: every CC-BY
//! recording's author goes into `assets/credits.toml` and `CREDITS.md`,
//! which ship with the packaged game. Recordings under any other licence
//! (or none known) are refused until a person confirms them
//! (`credits_add` with `confirmed_by_person`).

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_audio::hum::takes::UsedTake;
use voxel_audio::library::{Found, IndexOptions, IndexReport, Library, Shelf};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::packs::{Credit, Licence, detect_licence, licence_version};
use crate::session::Session;

/// The project file naming a game's sound libraries.
pub const LIBRARY_FILE: &str = "sound_library.toml";
/// Shared libraries of this machine (folders, separated like PATH).
pub const LIBRARY_ENV: &str = "CUBIQ_SOUND_LIBRARY";

fn yes() -> bool {
    true
}

/// `sound_library.toml`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct LibraryConfig {
    /// Library folders (or index files kept elsewhere): absolute, or
    /// relative to the project.
    #[serde(default)]
    pub folders: Vec<String>,
    /// Also use this machine's shared libraries (CUBIQ_SOUND_LIBRARY).
    #[serde(default = "yes")]
    pub shared: bool,
    /// Also use the engine's built-in recordings (builtin/...).
    #[serde(default = "yes")]
    pub builtin: bool,
    /// Also use the Cubiq sound library installed on this machine
    /// (sound_library {"install": true} or `cubiq sound-install`).
    #[serde(default = "yes")]
    pub installed: bool,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            folders: Vec::new(),
            shared: true,
            builtin: true,
            installed: true,
        }
    }
}

fn read_config(root: &Path) -> LibraryConfig {
    std::fs::read_to_string(root.join(LIBRARY_FILE))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

/// The shared library folders named by `CUBIQ_SOUND_LIBRARY`.
pub fn shared_folders() -> Vec<PathBuf> {
    std::env::var_os(LIBRARY_ENV)
        .map(|v| std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()).collect())
        .unwrap_or_default()
}

/// Every library folder a project (or no project) reaches, with where it
/// was named.
fn folders_for(root: Option<&Path>) -> (Vec<(PathBuf, &'static str)>, bool) {
    let cfg = root.map(read_config).unwrap_or_default();
    let mut v: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(root) = root {
        for f in &cfg.folders {
            let p = Path::new(f);
            v.push((if p.is_absolute() { p.to_path_buf() } else { root.join(p) }, "game"));
        }
    }
    if cfg.shared {
        for p in shared_folders() {
            if !v.iter().any(|(q, _)| *q == p) {
                v.push((p, "shared"));
            }
        }
    }
    if cfg.installed
        && let Some(p) = super::sound_pack::installed()
        && !v.iter().any(|(q, _)| *q == p)
    {
        v.push((p, "installed"));
    }
    (v, cfg.builtin)
}

/// The recordings a project at `root` (or none) can reach.
pub fn shelf_for(root: Option<&Path>) -> Shelf {
    let (folders, builtin) = folders_for(root);
    let paths: Vec<PathBuf> = folders.into_iter().map(|(p, _)| p).collect();
    Shelf::new(root.map(|r| r.join("assets").join("sounds")), &paths, builtin)
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SoundFound {
    /// Best first. Write one in a take: `take hit = <id>`; several make
    /// a pool (one per play, in turn).
    pub recordings: Vec<Found>,
    /// Libraries searched.
    pub libraries: Vec<String>,
    pub notes: Vec<String>,
}

/// One library a game reaches.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LibraryInfo {
    pub folder: String,
    /// "game" (sound_library.toml), "shared" (CUBIQ_SOUND_LIBRARY),
    /// "installed" (the Cubiq sound library on this machine) or "builtin".
    pub from: String,
    pub recordings: usize,
    pub licences: std::collections::BTreeMap<String, usize>,
    pub hours: f32,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LibraryStatus {
    pub libraries: Vec<LibraryInfo>,
    /// Folders named but not usable, with what to do.
    pub problems: Vec<String>,
    /// The project's settings (sound_library.toml), if a project is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<LibraryConfig>,
    /// What an `index` did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed: Option<IndexReport>,
    /// What an `install` did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<super::sound_pack::InstallReport>,
    pub notes: Vec<String>,
}

/// Changes to the libraries (all optional; none: just the status).
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct LibraryChange {
    /// Make or refresh the index of this folder of recordings (WAV, OGG,
    /// FLAC; an index.tsv there gives licences, authors and tags).
    #[serde(default)]
    pub index: Option<String>,
    /// Write that index here instead of into the folder (for a shared or
    /// read-only folder).
    #[serde(default)]
    pub index_file: Option<String>,
    /// For files the folder's index.tsv does not cover: their licence
    /// ("CC0-1.0", "CC-BY-4.0"), author and source.
    #[serde(default)]
    pub licence: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    /// Add this library (folder or index file) to the game's
    /// sound_library.toml (indexed first if it has no index).
    #[serde(default)]
    pub add: Option<String>,
    /// Take this library out of sound_library.toml.
    #[serde(default)]
    pub remove: Option<String>,
    /// Use this machine's shared libraries (CUBIQ_SOUND_LIBRARY).
    #[serde(default)]
    pub shared: Option<bool>,
    /// Use the engine's built-in recordings.
    #[serde(default)]
    pub builtin: Option<bool>,
    /// Download and install the Cubiq sound library on this machine
    /// (about 11,000 real CC0 / CC-BY recordings, ~640 MB; every game
    /// then reaches it). Again later to update it.
    #[serde(default)]
    pub install: Option<bool>,
    /// The library's version to install (a commit or branch of
    /// Rffsilva/Cubiq-Sounds; default: the engine's pinned one).
    #[serde(default)]
    pub install_ref: Option<String>,
    /// Use the installed Cubiq sound library in this game.
    #[serde(default)]
    pub installed: Option<bool>,
}

fn io(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Io, e.to_string())
}

/// A take's licence as the credits know it.
fn licence_of(text: &str) -> Licence {
    detect_licence(text).unwrap_or_else(|| {
        Licence::Other(if text.trim().is_empty() {
            "unknown".into()
        } else {
            text.trim().into()
        })
    })
}

impl Session {
    fn project_root_opt(&self) -> Option<PathBuf> {
        self.project_root().ok()
    }

    /// The recordings this game can reach (or the shared and built-in
    /// ones, with no project open).
    pub fn sound_shelf(&self) -> Shelf {
        shelf_for(self.project_root_opt().as_deref())
    }

    /// Recordings that best match some words.
    pub fn sound_find(&self, words: &str, limit: usize, max_seconds: Option<f32>) -> ApiResult<SoundFound> {
        if words.trim().is_empty() || words.len() > 300 {
            return Err(ApiError::invalid(
                "words",
                "say what to find in a few words: \"sword clash\", \"footstep snow\", \"low boom\"",
            ));
        }
        if !(1..=100).contains(&limit) {
            return Err(ApiError::invalid("limit", "1 to 100"));
        }
        let shelf = self.sound_shelf();
        let mut notes = shelf.problems.clone();
        if !shelf.has_library() {
            notes.push(format!(
                "only the engine's few built-in recordings were searched: install the Cubiq sound library with sound_library {{\"install\": true}}, or add one with sound_library {{\"add\": \"/path/to/recordings\"}} (or set {LIBRARY_ENV})"
            ));
        }
        let recordings = shelf.find(words, limit, max_seconds);
        if recordings.is_empty() {
            notes.push("nothing matched: try fewer or plainer words (\"metal hit\", \"whoosh\", \"step gravel\")".into());
        } else {
            notes.push(
                "use one: 'take hit = ID' then 'at 0 hit x' in a Hum source (sound_write); cut with ID@FROM+LEN, shape with trim, speed, semi, reverse, filter, amp, level"
                    .into(),
            );
        }
        if recordings.iter().any(|r| r.licence.to_ascii_uppercase().contains("BY")) {
            notes.push("CC-BY recordings are credited in CREDITS.md when a sound uses them; show it on a credits screen".into());
        }
        let mut libraries: Vec<String> = shelf.libraries.iter().map(|l| l.root.display().to_string()).collect();
        if shelf.builtin {
            libraries.push("builtin".into());
        }
        Ok(SoundFound {
            recordings,
            libraries,
            notes,
        })
    }

    /// The game's sound libraries, after the changes asked for.
    pub fn sound_library(&self, c: &LibraryChange) -> ApiResult<LibraryStatus> {
        let root = self.project_root_opt();
        let mut notes = Vec::new();
        let mut indexed = None;
        let abs = |s: &str| -> PathBuf {
            let p = PathBuf::from(s);
            match (&root, p.is_absolute()) {
                (Some(r), false) => r.join(p),
                _ => p,
            }
        };
        if let Some(f) = &c.index {
            let o = IndexOptions {
                licence: c.licence.clone(),
                author: c.author.clone(),
                source: c.source.clone(),
                index_file: c.index_file.as_deref().map(abs),
                ..IndexOptions::default()
            };
            let r = voxel_audio::library::build_index(&abs(f), &o).map_err(|e| ApiError::invalid("index", e))?;
            if r.licences.contains_key("unknown") {
                notes.push(format!(
                    "{} recordings have no known licence: pass licence (and author) for them, or add an index.tsv with a licence column; sounds cannot use them until a person confirms",
                    r.licences["unknown"]
                ));
            }
            indexed = Some(r);
        }
        let mut installed = None;
        if c.install == Some(true) {
            installed = Some(super::sound_pack::install(c.install_ref.as_deref()).map_err(|e| {
                ApiError::new(ErrorCode::Io, e).with_hint(
                    "needs curl and tar, and about 1.5 GB free while it unpacks; try again, or set CUBIQ_SOUND_PACK_URL to a local copy",
                )
            })?);
        }
        let changes = c.add.is_some() || c.remove.is_some() || c.shared.is_some() || c.builtin.is_some() || c.installed.is_some();
        if changes {
            let Some(root) = &root else {
                return Err(ApiError::precondition(
                    "no project is open: open one, or set CUBIQ_SOUND_LIBRARY for every game on this machine",
                ));
            };
            self.writable_root()?;
            let mut cfg = read_config(root);
            if let Some(a) = &c.add {
                let p = abs(a);
                if p.is_dir() && !p.join(voxel_audio::library::INDEX_FILE).is_file() {
                    let o = IndexOptions {
                        licence: c.licence.clone(),
                        author: c.author.clone(),
                        source: c.source.clone(),
                        ..IndexOptions::default()
                    };
                    indexed = Some(voxel_audio::library::build_index(&p, &o).map_err(|e| ApiError::invalid("add", e))?);
                }
                Library::open(&p).map_err(|e| ApiError::invalid("add", e))?;
                if !cfg.folders.contains(a) {
                    cfg.folders.push(a.clone());
                }
                if p.is_absolute() && !p.starts_with(root) {
                    notes.push(
                        "the library is outside the project: sounds made from it keep their rendered WAV when the game is packaged, so players need no library"
                            .into(),
                    );
                }
            }
            if let Some(r) = &c.remove {
                let before = cfg.folders.len();
                cfg.folders.retain(|f| f != r);
                if cfg.folders.len() == before {
                    return Err(
                        ApiError::invalid("remove", format!("'{r}' is not in {LIBRARY_FILE}")).with_hint("sound_library {} lists them")
                    );
                }
            }
            if let Some(s) = c.shared {
                cfg.shared = s;
            }
            if let Some(b) = c.builtin {
                cfg.builtin = b;
            }
            if let Some(i) = c.installed {
                cfg.installed = i;
            }
            let text = toml::to_string(&cfg).map_err(io)?;
            voxel_project::fsutil::atomic_write(&root.join(LIBRARY_FILE), text.as_bytes()).map_err(io)?;
        }
        let (folders, builtin) = folders_for(root.as_deref());
        let mut libraries = Vec::new();
        let mut problems = Vec::new();
        for (p, from) in folders {
            match Library::open(&p) {
                Ok(l) => libraries.push(info(&l, from)),
                Err(e) => problems.push(e),
            }
        }
        if builtin {
            libraries.push(info(&Library::builtin(), "builtin"));
        }
        if libraries.iter().all(|l| l.from == "builtin") {
            notes.push(format!(
                "no sound library yet: install the Cubiq sound library (about 11,000 real recordings) with sound_library {{\"install\": true}}, or index a folder of recordings and add it, sound_library {{\"add\": \"/path/to/recordings\"}}, or set {LIBRARY_ENV} for every game on this machine"
            ));
        }
        Ok(LibraryStatus {
            libraries,
            problems,
            config: root.as_deref().map(read_config),
            indexed,
            installed,
            notes,
        })
    }

    /// Refuse recordings whose licence the game may not use yet.
    pub(crate) fn takes_licences_ok(&self, used: &[UsedTake]) -> ApiResult<()> {
        let confirmed = self.credits_list().map(|c| c.credits).unwrap_or_default();
        for u in used {
            let c = &u.credit;
            if matches!(c.library.as_str(), "game" | "builtin") {
                continue;
            }
            match licence_of(&c.licence) {
                Licence::Cc0 => {}
                Licence::CcBy if c.author.trim().is_empty() => {
                    return Err(ApiError::invalid(
                        "source",
                        format!("take '{}' plays '{}' ({}), CC-BY with no author to credit", u.take, c.id, c.licence),
                    )
                    .with_hint("pick another recording (sound_find), or name its author in the library's index.tsv and index it again"));
                }
                Licence::CcBy => {}
                Licence::Other(name) => {
                    let pack = credit_pack(c);
                    if !confirmed.iter().any(|k| k.pack == pack && k.confirmed) {
                        return Err(ApiError::precondition(format!(
                            "take '{}' plays '{}', whose licence is {name}: not CC0 or CC-BY",
                            u.take, c.id
                        ))
                        .with_field("source")
                        .with_hint(format!(
                            "pick another recording (sound_find shows licences), or ask the person; only if they say the game may use it, credits_add {{\"pack\": \"{pack}\", \"licence\": \"{}\", \"confirmed_by_person\": true}} and write again",
                            c.licence
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// Record the credits a sound's takes need (CC-BY authors, CC0 with
    /// thanks) in assets/credits.toml and CREDITS.md. Returns notes.
    pub(crate) fn takes_credit(&self, sound: &str, used: &[UsedTake]) -> ApiResult<Vec<String>> {
        let mut notes = Vec::new();
        let mut packs: Vec<(String, Credit)> = Vec::new();
        for u in used {
            let c = &u.credit;
            if matches!(c.library.as_str(), "game" | "builtin") {
                continue;
            }
            let pack = credit_pack(c);
            let item = format!(
                "sound {sound} ({})",
                Path::new(&c.file).file_name().and_then(|f| f.to_str()).unwrap_or(&c.file)
            );
            match packs.iter_mut().find(|(p, _)| *p == pack) {
                Some((_, k)) => {
                    if !k.items.contains(&item) {
                        k.items.push(item);
                    }
                }
                None => {
                    let licence = licence_of(&c.licence);
                    if licence == Licence::CcBy {
                        notes.push(format!(
                            "'{pack}' is CC-BY: its author ({}) is credited in CREDITS.md, which ships with the game; show it on a credits screen",
                            c.author
                        ));
                    }
                    let confirmed = matches!(licence, Licence::Other(_));
                    packs.push((
                        pack.clone(),
                        Credit {
                            pack,
                            licence,
                            author: c.author.clone(),
                            source: String::new(),
                            licence_from: format!("sound library {}", c.library),
                            licence_version: licence_version(&c.licence).unwrap_or_default().into(),
                            confirmed,
                            items: vec![item],
                            added: voxel_project::project::now_rfc3339(),
                        },
                    ));
                }
            }
        }
        for (_, k) in packs {
            self.credits_merge(k)?;
        }
        Ok(notes)
    }
}

/// The name a recording is credited under: its pack (source), else its file.
fn credit_pack(c: &voxel_audio::hum::takes::TakeCredit) -> String {
    if c.source.trim().is_empty() {
        Path::new(&c.file)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(&c.file)
            .to_string()
    } else {
        c.source.trim().to_string()
    }
}

fn info(l: &Library, from: &str) -> LibraryInfo {
    let mut licences = std::collections::BTreeMap::new();
    let mut secs = 0.0f32;
    for e in &l.entries {
        *licences.entry(e.licence.clone()).or_insert(0) += 1;
        secs += e.seconds;
    }
    LibraryInfo {
        folder: l.root.display().to_string(),
        from: from.into(),
        recordings: l.entries.len(),
        licences,
        hours: (secs / 36.0).round() / 100.0,
    }
}
