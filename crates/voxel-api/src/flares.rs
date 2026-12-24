//! Visual effects written in Flare (crate voxel-flare): hits, auras, sword
//! trails, beams, shockwaves and flashes of the whole picture, as text in
//! `assets/flares/<name>.flare`; and sets, which effects the moments of a
//! character's movements start, in `assets/flares/<name>.set`. Built-in
//! ones come with the engine; a project file of the same name replaces one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use schemars::JsonSchema;
use serde::Serialize;
use voxel_flare::{Fault, Flare, Kind, Report, Set};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Most effects, and most sets, a project may hold.
pub const MAX_FLARES: usize = 500;
/// Longest text of an effect or a set, bytes.
pub const MAX_FLARE_BYTES: usize = 64 * 1024;

/// What a file had when it was read: a change shows as another one.
type Stamp = (SystemTime, u64);

/// What was read, and the files it came from as they were then: its own and
/// those of the effects it uses.
type Read<T> = (Vec<(PathBuf, Stamp)>, Arc<T>);

/// Texts already read, by file (effects and sets apart).
#[derive(Default)]
pub(crate) struct Kept {
    flares: HashMap<PathBuf, Read<Flare>>,
    sets: HashMap<PathBuf, Read<Set>>,
}

/// Built-in texts never change: the start of time stands for them.
fn stamp(p: &Path) -> Stamp {
    match std::fs::metadata(p) {
        Ok(m) => (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()),
        Err(_) => (SystemTime::UNIX_EPOCH, u64::MAX),
    }
}

/// The effects a text puts inside itself: `at 0.1 use dust_ring`.
fn uses(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        (w.next() == Some("at") && w.nth(1) == Some("use")).then(|| w.next())?
    })
}

pub(crate) type FlareCache = Mutex<Kept>;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FlareInfo {
    pub name: String,
    pub description: String,
    /// Comes with the engine (a project file of the same name replaces it).
    pub builtin: bool,
    /// Seconds until nothing shows (none: loops until stopped).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Why a project file does not read, when it does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FlareSetInfo {
    pub name: String,
    pub description: String,
    pub builtin: bool,
    /// The movement events it answers: event name, effects it starts.
    pub on: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broken: Option<String>,
}

fn fault(f: Fault) -> ApiError {
    let field = if f.line > 0 {
        format!("source.line[{}]", f.line)
    } else {
        "source".into()
    };
    let mut hint = f.hint.trim_end_matches('.').to_string();
    if !hint.is_empty() {
        hint.push_str(". ");
    }
    ApiError::invalid(field, f.to_string()).with_hint(format!("{hint}flare_language has the whole language"))
}

/// An effect from its text; `find` gives the texts of those it uses.
pub fn parse_with(source: &str, find: &dyn Fn(&str) -> Option<String>) -> ApiResult<Flare> {
    small(source)?;
    voxel_flare::parse_with(source, find).map_err(fault)
}

/// What an effect does in words. One that draws a ribbon where it is
/// started is made for something that moves: it is judged on a swinging
/// hand, not on a place that stands still.
pub fn report(f: &Flare) -> Report {
    let mut moving = f.clone();
    for l in &mut moving.lines {
        let ribbon = l.kind == Kind::Trail || (l.kind == Kind::Slash && l.arc.lo == 0.0 && l.arc.hi == 0.0);
        if ribbon && matches!(l.on.as_str(), "" | "here") {
            l.on = "hand_r".into();
        }
    }
    Report {
        story: voxel_flare::report(f).story,
        ..voxel_flare::report(&moving)
    }
}

fn small(source: &str) -> ApiResult<()> {
    if source.len() > MAX_FLARE_BYTES {
        return Err(ApiError::invalid(
            "source",
            format!("the text is {} bytes, at most {MAX_FLARE_BYTES}", source.len()),
        ));
    }
    Ok(())
}

/// The text of a built-in effect.
pub fn builtin(name: &str) -> Option<&'static str> {
    voxel_flare::BUILTIN.iter().find(|b| b.0 == name).map(|b| b.1)
}

/// The text of a built-in set.
pub fn builtin_set(name: &str) -> Option<&'static str> {
    voxel_flare::SETS.iter().find(|b| b.0 == name).map(|b| b.1)
}

fn kind(set: bool) -> &'static str {
    if set { "set" } else { "flare" }
}

impl Session {
    fn flare_file(&self, name: &str, set: bool) -> ApiResult<PathBuf> {
        voxel_project::validate_name("effect", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        Ok(self
            .project_root()?
            .join("assets")
            .join("flares")
            .join(format!("{name}.{}", kind(set))))
    }

    /// Names of the project's own effects (or sets).
    fn flare_names(&self, set: bool) -> ApiResult<Vec<String>> {
        let dir = self.project_root()?.join("assets").join("flares");
        let end = format!(".{}", kind(set));
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(&end).map(str::to_string))
            .collect();
        out.sort();
        Ok(out)
    }

    fn no_flare(&self, name: &str, set: bool) -> ApiError {
        let ready = if set { voxel_flare::SETS } else { voxel_flare::BUILTIN };
        let mut all = self.flare_names(set).unwrap_or_default();
        all.extend(
            ready
                .iter()
                .map(|b| b.0.to_string())
                .filter(|n| !all.contains(n))
                .collect::<Vec<_>>(),
        );
        let what = if set { "set of effects" } else { "effect" };
        let have = if all.is_empty() { "none yet".into() } else { all.join(", ") };
        ApiError::new(ErrorCode::NotFound, format!("there is no {what} '{name}'"))
            .with_field("name")
            .with_hint(format!("there are: {have}; flare_write makes a new one"))
    }

    /// The text of an effect (or a set): the project's, else the built-in.
    pub fn flare_source(&self, name: &str, set: bool) -> ApiResult<String> {
        let p = self.flare_file(name, set)?;
        if p.is_file() {
            return Ok(voxel_project::fsutil::read_to_string(&p)?);
        }
        let ready = if set { builtin_set(name) } else { builtin(name) };
        ready.map(str::to_string).ok_or_else(|| self.no_flare(name, set))
    }

    /// One effect ready to play: the project's file, else the built-in.
    /// Kept until the file changes, so a game can ask at every start.
    pub fn flare(&self, name: &str) -> ApiResult<Arc<Flare>> {
        self.kept(name, false, |k| &mut k.flares, |t, find| voxel_flare::parse_with(t, find))
    }

    /// One set of effects, kept in the same way.
    pub fn flare_set(&self, name: &str) -> ApiResult<Arc<Set>> {
        self.kept(name, true, |k| &mut k.sets, |t, _| voxel_flare::parse_set(t))
    }

    /// An effect from a text that is not saved (yet): it may use the
    /// project's effects and the engine's.
    pub fn flare_read(&self, source: &str) -> ApiResult<Flare> {
        parse_with(source, &|n| self.flare_source(n, false).ok())
    }

    /// An effect made from plain words; the project's own effects may be
    /// what they mean. Nothing is saved.
    pub fn flare_design(&self, words: &str, look: Option<voxel_flare::Look>) -> ApiResult<voxel_flare::Design> {
        if words.len() > 400 {
            return Err(ApiError::invalid(
                "words",
                "at most 400 letters: name what is seen, its colour and its size",
            ));
        }
        let own: Vec<(String, String)> = self
            .flare_names(false)?
            .into_iter()
            .filter_map(|n| Some((n.clone(), self.flare_source(&n, false).ok()?)))
            .collect();
        voxel_flare::design(words, look, &own).map_err(|e| ApiError::invalid("words", e).with_hint("flare_list has every ready effect"))
    }

    fn kept<T>(
        &self,
        name: &str,
        set: bool,
        of: impl Fn(&mut Kept) -> &mut HashMap<PathBuf, Read<T>>,
        parse: impl Fn(&str, &dyn Fn(&str) -> Option<String>) -> Result<T, Fault>,
    ) -> ApiResult<Arc<T>> {
        let p = self.flare_file(name, set)?;
        let mut k = self.flares.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((files, x)) = of(&mut k).get(&p)
            && files.iter().all(|(p, s)| *s == stamp(p))
        {
            return Ok(x.clone());
        }
        // Noted before reading: a change meanwhile is then read next time.
        let files = std::cell::RefCell::new(vec![(p.clone(), stamp(&p))]);
        let text = self.flare_source(name, set)?;
        let find = |n: &str| {
            let p = self.flare_file(n, false).ok()?;
            let s = stamp(&p);
            files.borrow_mut().push((p, s));
            self.flare_source(n, false).ok()
        };
        let x = Arc::new(parse(&text, &find).map_err(|f| {
            ApiError::new(ErrorCode::Corrupt, format!("{} '{name}': {f}", if set { "set" } else { "effect" })).with_hint(f.hint)
        })?);
        of(&mut k).insert(p, (files.into_inner(), x.clone()));
        Ok(x)
    }

    /// The project's own effects as lists of its files name them.
    pub(crate) fn own_flares(&self) -> impl Iterator<Item = String> {
        let names = self.flare_names(false).unwrap_or_default();
        names.into_iter().map(|n| format!("{n}.flare"))
    }

    /// Every effect: the project's own first, then the engine's.
    pub fn flare_list(&self) -> ApiResult<Vec<FlareInfo>> {
        let own = self.flare_names(false)?;
        let info = |name: &str, builtin: bool| match self.flare(name) {
            Ok(f) => FlareInfo {
                name: name.into(),
                description: f.about.clone(),
                builtin,
                seconds: f.length(),
                broken: None,
            },
            Err(e) => FlareInfo {
                name: name.into(),
                description: String::new(),
                builtin,
                seconds: None,
                broken: Some(e.message),
            },
        };
        let mut out: Vec<FlareInfo> = own.iter().map(|n| info(n, false)).collect();
        out.extend(
            voxel_flare::BUILTIN
                .iter()
                .filter(|b| !own.iter().any(|n| n == b.0))
                .map(|b| info(b.0, true)),
        );
        Ok(out)
    }

    /// Every set of effects: the project's own first, then the engine's.
    pub fn flare_set_list(&self) -> ApiResult<Vec<FlareSetInfo>> {
        let own = self.flare_names(true)?;
        let info = |name: &str, builtin: bool| match self.flare_set(name) {
            Ok(s) => FlareSetInfo {
                name: name.into(),
                description: s.about.clone(),
                builtin,
                on: s.on.clone(),
                broken: None,
            },
            Err(e) => FlareSetInfo {
                name: name.into(),
                description: String::new(),
                builtin,
                on: Default::default(),
                broken: Some(e.message),
            },
        };
        let mut out: Vec<FlareSetInfo> = own.iter().map(|n| info(n, false)).collect();
        out.extend(
            voxel_flare::SETS
                .iter()
                .filter(|b| !own.iter().any(|n| n == b.0))
                .map(|b| info(b.0, true)),
        );
        Ok(out)
    }

    /// A set from its text; every effect it names must be there.
    pub fn flare_set_read(&self, source: &str) -> ApiResult<Set> {
        small(source)?;
        let set = voxel_flare::parse_set(source).map_err(fault)?;
        for (event, effects) in &set.on {
            for e in effects {
                self.flare(e).map_err(|x| {
                    ApiError::invalid("source", format!("on {event}: {}", x.message))
                        .with_hint(x.hint.unwrap_or_else(|| "write the effect first with flare_write".into()))
                })?;
            }
        }
        Ok(set)
    }

    fn flare_save(&self, name: &str, source: &str, overwrite: bool, set: bool) -> ApiResult<()> {
        let p = self.flare_file(name, set)?;
        if p.exists() && !overwrite {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("'{name}' already exists"))
                .with_field("name")
                .with_hint("pass overwrite: true to replace it"));
        }
        if !p.exists() && self.flare_names(set)?.len() >= MAX_FLARES {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, format!("a project keeps at most {MAX_FLARES} of them"))
                    .with_hint("delete unused ones with flare_delete"),
            );
        }
        if let Some(d) = p.parent() {
            voxel_project::fsutil::create_dir_all(d)?;
        }
        voxel_project::fsutil::atomic_write(&p, source.as_bytes())?;
        self.forget_flare(&p);
        Ok(())
    }

    /// Two writes within one step of the file clock would look the same.
    fn forget_flare(&self, p: &Path) {
        let mut k = self.flares.lock().unwrap_or_else(|e| e.into_inner());
        k.flares.retain(|_, (files, _)| files.iter().all(|f| f.0 != p));
        k.sets.remove(p);
    }

    /// Check and save an effect. A built-in name replaces the built-in in
    /// this project.
    pub fn flare_write(&self, name: &str, source: &str, overwrite: bool) -> ApiResult<(Arc<Flare>, Report)> {
        self.writable_check()?;
        self.flare_file(name, false)?;
        // A text that uses the name it is about to get would never end.
        let f = parse_with(source, &|n| {
            if n == name {
                Some(source.into())
            } else {
                self.flare_source(n, false).ok()
            }
        })?;
        self.flare_save(name, source, overwrite, false)?;
        let report = report(&f);
        Ok((Arc::new(f), report))
    }

    /// Check and save a set of effects.
    pub fn flare_set_write(&self, name: &str, source: &str, overwrite: bool) -> ApiResult<Arc<Set>> {
        self.writable_check()?;
        self.flare_file(name, true)?;
        let s = self.flare_set_read(source)?;
        self.flare_save(name, source, overwrite, true)?;
        Ok(Arc::new(s))
    }

    /// Delete the project's effect or set (a built-in of that name comes
    /// back). An effect a project set starts stays.
    pub fn flare_delete(&self, name: &str, set: bool) -> ApiResult<()> {
        self.writable_check()?;
        let p = self.flare_file(name, set)?;
        if !p.is_file() {
            let e = self.no_flare(name, set);
            let ready = if set { builtin_set(name) } else { builtin(name) }.is_some();
            return Err(if ready {
                ApiError::precondition(format!("'{name}' comes with the engine and cannot be deleted"))
                    .with_field("name")
                    .with_hint("write your own under the same name to replace it in this project")
            } else {
                e
            });
        }
        if !set && builtin(name).is_none() {
            let users: Vec<String> = self
                .flare_names(true)?
                .into_iter()
                .filter(|s| self.flare_set(s).is_ok_and(|x| x.on.values().flatten().any(|e| e == name)))
                .collect();
            if !users.is_empty() {
                return Err(
                    ApiError::precondition(format!("'{name}' is started by the set {}", users.join(", ")))
                        .with_field("name")
                        .with_hint("change or delete the set first"),
                );
            }
            let users: Vec<String> = self
                .flare_names(false)?
                .into_iter()
                .filter(|f| f != name && self.flare_source(f, false).is_ok_and(|t| uses(&t).any(|u| u == name)))
                .collect();
            if !users.is_empty() {
                return Err(
                    ApiError::precondition(format!("'{name}' is used by the effect {}", users.join(", ")))
                        .with_field("name")
                        .with_hint("change or delete that one first"),
                );
            }
        }
        std::fs::remove_file(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())))?;
        self.forget_flare(&p);
        Ok(())
    }
}
