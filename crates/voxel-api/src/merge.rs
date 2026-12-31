//! Two git branches that each made materials: both gave the next free
//! numbers to different ones, and the stored models hold the numbers. After
//! a `git merge` (or in the middle of one, with conflicts in
//! `materials.toml`) [`run`] puts both tables together: this side keeps its
//! numbers, the other side's clashing materials get free ones, and the
//! prefabs and worlds that came from there are written with those.
//!
//! What came from the other side is told by its bytes: a file that is as it
//! was there, and not as it was here. So running it twice changes nothing.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use voxel_core::materials::{PROJECT_BASE, TABLE_SIZE};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::{Materials, ProjectMaterial};
use crate::models::{ModelStore, Prefab};
use crate::session::Session;
use crate::session::clay::made_for;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Merge {
    /// Project folder: a name in the projects folder, or an absolute path.
    /// Left out: the open project. (A project may not open before this.)
    #[serde(default)]
    pub path: Option<String>,
    /// The other side: a git commit or branch, or a folder with that copy
    /// of the project. Left out: what git is merging, picking or rebasing
    /// now, or what the last commit merged.
    #[serde(default)]
    pub theirs: Option<String>,
    /// This side as it was before the merge: a git commit or branch, or a
    /// folder. Left out: the commit that `theirs` was merged into.
    #[serde(default)]
    pub ours: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Moved {
    pub name: String,
    /// Its number on the other side, and now.
    pub from: u16,
    pub to: u16,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Merged {
    /// What was put together, for example "MERGE_HEAD into HEAD".
    pub sides: String,
    /// Materials the project has now.
    pub materials: usize,
    /// How many of them came from the other side.
    pub added: usize,
    /// Those of the other side that got another number, at most 200.
    pub moved: Vec<Moved>,
    /// Prefabs written again with the new numbers.
    pub prefabs: Vec<String>,
    /// Worlds whose edits were written again with them.
    pub worlds: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// The files that matter, of one side.
struct Side {
    label: String,
    /// The folder, or the commit.
    place: Result<PathBuf, String>,
    files: HashMap<String, Vec<u8>>,
}

fn precondition(m: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::FailedPrecondition, m)
}

fn git(root: &Path, args: &[&str], input: Option<String>) -> ApiResult<Vec<u8>> {
    let mut c = Command::new("git");
    c.arg("-C").arg(root).args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut c = c
        .spawn()
        .map_err(|e| precondition(format!("git does not run: {e}")).with_hint("give both sides as folders: theirs and ours"))?;
    let feed = input.zip(c.stdin.take()).map(|(text, mut pipe)| {
        // Of its own, or both ends wait for each other.
        std::thread::spawn(move || drop(pipe.write_all(text.as_bytes())))
    });
    let out = c
        .wait_with_output()
        .map_err(|e| ApiError::new(ErrorCode::Io, format!("git: {e}")))?;
    if let Some(f) = feed {
        let _ = f.join();
    }
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr);
        return Err(precondition(format!("git {}: {}", args[0], e.trim())));
    }
    Ok(out.stdout)
}

/// The commit a name stands for.
fn commit(root: &Path, name: &str) -> Option<String> {
    if name.starts_with('-') {
        return None;
    }
    let out = git(root, &["rev-parse", "--verify", "--quiet", &format!("{name}^{{commit}}")], None).ok()?;
    Some(String::from_utf8_lossy(&out).trim().to_string()).filter(|s| !s.is_empty())
}

fn matters(rel: &str) -> bool {
    let mut parts = rel.split('/');
    match parts.next() {
        Some("materials.toml") => parts.next().is_none(),
        Some("assets") => parts.next() == Some("prefabs") && rel.ends_with(".toml") && parts.count() == 1,
        Some("worlds") => rel.ends_with("/journal.jsonl") && parts.count() == 2,
        _ => false,
    }
}

/// Line ends as git may have changed them on Windows do not count.
fn plain(b: Vec<u8>) -> Vec<u8> {
    if !b.contains(&b'\r') {
        return b;
    }
    let next = b.iter().skip(1).copied().chain([0]);
    b.iter()
        .zip(next)
        .filter(|(c, n)| !(**c == b'\r' && *n == b'\n'))
        .map(|c| *c.0)
        .collect()
}

impl Side {
    fn folder(root: &Path, label: &str) -> ApiResult<Self> {
        let mut files = HashMap::new();
        let mut take = |rel: String| {
            if matters(&rel)
                && let Ok(b) = std::fs::read(root.join(&rel))
            {
                files.insert(rel, plain(b));
            }
        };
        let names = |d: PathBuf| -> Vec<String> {
            let all = std::fs::read_dir(d).into_iter().flatten().flatten();
            all.filter_map(|e| e.file_name().into_string().ok()).collect()
        };
        take("materials.toml".into());
        for n in names(root.join("assets/prefabs")) {
            take(format!("assets/prefabs/{n}"));
        }
        for n in names(root.join("worlds")) {
            take(format!("worlds/{n}/journal.jsonl"));
        }
        Ok(Self {
            label: label.into(),
            place: Ok(root.to_path_buf()),
            files,
        })
    }

    fn commit(root: &Path, id: &str, label: &str) -> ApiResult<Self> {
        // Paths come out relative to the folder git runs in.
        let list = git(
            root,
            &["ls-tree", "-r", "-z", id, "--", "materials.toml", "assets/prefabs", "worlds"],
            None,
        )?;
        let list = String::from_utf8_lossy(&list).into_owned();
        let all: Vec<(&str, &str)> = list
            .split('\0')
            .filter_map(|l| {
                let (head, rel) = l.split_once('\t')?;
                Some((head.split(' ').nth(2)?, rel))
            })
            .filter(|f| matters(f.1))
            .collect();
        let ask: String = all.iter().map(|f| format!("{}\n", f.0)).collect();
        let out = git(root, &["cat-file", "--batch"], Some(ask))?;
        let mut rest = &out[..];
        let mut files = HashMap::new();
        for (_, rel) in &all {
            // "<id> blob <bytes>\n", the bytes, "\n"
            let bad = || ApiError::internal("git cat-file answered something else");
            let end = rest.iter().position(|b| *b == b'\n').ok_or_else(bad)?;
            let n: usize = std::str::from_utf8(&rest[..end])
                .ok()
                .and_then(|h| h.rsplit(' ').next()?.parse().ok())
                .ok_or_else(bad)?;
            let body = rest.get(end + 1..end + 1 + n).ok_or_else(bad)?;
            files.insert(rel.to_string(), plain(body.to_vec()));
            rest = rest.get(end + n + 2..).unwrap_or_default();
        }
        Ok(Self {
            label: label.into(),
            place: Err(id.into()),
            files,
        })
    }

    fn named(root: &Path, field: &str, name: &str) -> ApiResult<(Self, Option<String>)> {
        if let Some(id) = commit(root, name) {
            return Ok((Self::commit(root, &id, name)?, Some(id)));
        }
        let dir = Path::new(name);
        let dir = if dir.is_absolute() { dir.to_path_buf() } else { root.join(dir) };
        if dir.join("voxel.project.toml").is_file() {
            return Ok((Self::folder(&dir, name)?, None));
        }
        Err(ApiError::invalid(
            field,
            format!("'{name}' is neither a git commit or branch here nor a project folder"),
        ))
    }

    /// Any other file of that side.
    fn file(&self, root: &Path, rel: &str) -> Option<Vec<u8>> {
        match &self.place {
            Ok(dir) => std::fs::read(dir.join(rel)).ok(),
            // As a checkout would write it.
            Err(id) => git(root, &["cat-file", "--filters", &format!("{id}:./{rel}")], None).ok(),
        }
    }

    fn materials(&self) -> ApiResult<Materials> {
        match self.files.get("materials.toml") {
            Some(b) => Materials::parse(&String::from_utf8_lossy(b), &format!("materials.toml of {}", self.label)),
            None => Ok(Materials::default()),
        }
    }
}

struct Sides {
    ours: Side,
    theirs: Side,
    /// What both started from, when git knows it.
    base: Option<Side>,
}

/// Both sides, as asked for or as git has them.
fn sides(root: &Path, a: &Merge) -> ApiResult<Sides> {
    let base_of = |one: &str, two: &str| -> ApiResult<Option<Side>> {
        let Ok(id) = git(root, &["merge-base", one, two], None) else {
            return Ok(None);
        };
        let id = String::from_utf8_lossy(&id).trim().to_string();
        Side::commit(root, &id, "the common start").map(Some)
    };
    if let Some(t) = &a.theirs {
        let (theirs, tid) = Side::named(root, "theirs", t)?;
        // Before the merge: HEAD, or its first parent once it is committed.
        let ours = match (&a.ours, &tid) {
            (Some(o), _) => o.clone(),
            (None, Some(id)) if commit(root, "HEAD^2").as_ref() == Some(id) => "HEAD^1".into(),
            (None, Some(_)) => "HEAD".into(),
            (None, None) => {
                return Err(ApiError::invalid("ours", "must be given when theirs is a folder")
                    .with_hint("a folder or git commit with the project as it was before the other side's files were copied in"));
            }
        };
        let (ours, oid) = Side::named(root, "ours", &ours)?;
        let base = match (oid, tid) {
            (Some(o), Some(t)) => base_of(&o, &t)?,
            _ => None,
        };
        return Ok(Sides { ours, theirs, base });
    }
    let at = |ours: &str, theirs: &str, picked: bool| -> ApiResult<Sides> {
        let ours = a.ours.as_deref().unwrap_or(ours);
        let base = if picked {
            match commit(root, &format!("{theirs}^")) {
                Some(id) => Some(Side::commit(root, &id, "the commit before")?),
                None => None,
            }
        } else {
            base_of(ours, theirs)?
        };
        Ok(Sides {
            ours: Side::named(root, "ours", ours)?.0,
            theirs: Side::named(root, "theirs", theirs)?.0,
            base,
        })
    };
    git(root, &["rev-parse", "--git-dir"], None)?;
    if commit(root, "MERGE_HEAD").is_some() {
        return at("HEAD", "MERGE_HEAD", false);
    }
    if commit(root, "CHERRY_PICK_HEAD").is_some() {
        return at("HEAD", "CHERRY_PICK_HEAD", true);
    }
    // REBASE_HEAD stays behind when a rebase is over.
    let busy = |d: &str| {
        let p = git(root, &["rev-parse", "--git-path", d], None).ok();
        p.is_some_and(|p| root.join(String::from_utf8_lossy(&p).trim()).is_dir())
    };
    if (busy("rebase-merge") || busy("rebase-apply")) && commit(root, "REBASE_HEAD").is_some() {
        return at("HEAD", "REBASE_HEAD", true);
    }
    if commit(root, "HEAD^2").is_some() {
        return at("HEAD^1", "HEAD^2", false);
    }
    Err(precondition("git is not merging anything here, and the last commit is no merge")
        .with_hint("run `git merge <branch>` first and call this again before or after committing it; or name the other side in theirs"))
}

/// How it looks, whatever its number and name.
fn look(m: &ProjectMaterial) -> ProjectMaterial {
    ProjectMaterial {
        id: 0,
        name: String::new(),
        description: String::new(),
        ..m.clone()
    }
}

struct Together {
    mats: Materials,
    map: HashMap<u16, u16>,
    moved: Vec<Moved>,
    notes: Vec<String>,
}

/// Both tables as one. `used`: numbers that files from the other side have.
fn together(ours: &Materials, theirs: &Materials, base: Option<&Materials>, used: &HashSet<u16>) -> ApiResult<Together> {
    let find = |m: &Materials, n: &str| m.project.iter().find(|x| x.name == n).cloned();
    let mut out = ours.clone();
    let mut taken: HashSet<u16> = ours.project.iter().map(|m| m.id).collect();
    let mut names: HashSet<String> = ours.project.iter().map(|m| m.name.clone()).collect();
    names.extend(theirs.project.iter().map(|m| m.name.clone()));
    let (mut map, mut moved, mut notes) = (HashMap::new(), Vec::new(), Vec::new());
    let (mut fresh, mut both, mut dropped) = (Vec::new(), Vec::new(), Vec::new());
    for t in &theirs.project {
        let was = base.and_then(|b| find(b, &t.name));
        let Some(o) = find(ours, &t.name) else {
            if was.is_some() && !used.contains(&t.id) {
                dropped.push(t.name.clone());
            } else if taken.insert(t.id) {
                out.project.push(t.clone());
            } else {
                fresh.push(t.clone());
            }
            continue;
        };
        if look(&o) != look(t) {
            if made_for(t).is_some() {
                // Models of each side have it as it is there.
                if used.contains(&t.id) {
                    fresh.push(t.clone());
                }
                continue;
            }
            let same = |a: &ProjectMaterial| was.as_ref().is_some_and(|b| look(b) == look(a));
            if same(&o) {
                if let Some(m) = out.project.iter_mut().find(|m| m.name == t.name) {
                    *m = ProjectMaterial { id: o.id, ..t.clone() };
                }
            } else if !same(t) {
                both.push(t.name.clone());
            }
        }
        if o.id != t.id {
            map.insert(t.id, o.id);
            moved.push(Moved {
                name: t.name.clone(),
                from: t.id,
                to: o.id,
            });
        }
    }
    let mut next = taken
        .iter()
        .chain(theirs.project.iter().map(|m| &m.id))
        .max()
        .map_or(PROJECT_BASE, |m| m + 1);
    for t in fresh {
        let id = if (next as usize) < TABLE_SIZE {
            next += 1;
            Some(next - 1)
        } else {
            (PROJECT_BASE..TABLE_SIZE as u16).find(|i| !taken.contains(i))
        };
        let Some(id) = id else {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "both sides together have more than the {} materials a project can have",
                    crate::materials::MAX_PROJECT_MATERIALS
                ),
            )
            .with_hint("run project_clean with share: true and apply: true on each branch first, then merge again"));
        };
        taken.insert(id);
        let name = if out.project.iter().any(|m| m.name == t.name) {
            let start = t.name.rsplit_once('_').map_or(t.name.as_str(), |n| n.0);
            let free = (0..)
                .map(|i| format!("{start}_{i}"))
                .find(|n| !names.contains(n))
                .unwrap_or_default();
            names.insert(free.clone());
            free
        } else {
            t.name.clone()
        };
        map.insert(t.id, id);
        moved.push(Moved {
            name: name.clone(),
            from: t.id,
            to: id,
        });
        out.project.push(ProjectMaterial { id, name, ..t });
    }
    for (n, s) in &theirs.look {
        let was = base.and_then(|b| b.look.get(n));
        match ours.look.get(n) {
            Some(o) if o == s => {}
            o if o == was => drop(out.look.insert(n.clone(), s.clone())),
            _ if was == Some(s) => {}
            _ => both.push(n.clone()),
        }
    }
    for s in &theirs.builtin {
        let of = |m: &Materials| m.builtin.iter().find(|x| x.material == s.material).cloned();
        let (o, was) = (of(ours), base.and_then(of));
        if o.as_ref() == Some(s) || was.as_ref() == Some(s) {
            continue;
        }
        if o == was {
            out.builtin.retain(|x| x.material != s.material);
            out.builtin.push(s.clone());
        } else {
            both.push(s.material.clone());
        }
    }
    let some = |v: &[String]| v.iter().take(20).cloned().collect::<Vec<_>>().join(", ");
    if !both.is_empty() {
        notes.push(format!(
            "changed differently on both sides, kept as on this one: {}. Set them again with material_define if the other look was meant",
            some(&both)
        ));
    }
    if !dropped.is_empty() {
        notes.push(format!(
            "removed on this side and not used by the other's models, so left out: {}",
            some(&dropped)
        ));
    }
    out.check()
        .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("the two tables do not fit together: {e}")))?;
    Ok(Together {
        mats: out,
        map,
        moved,
        notes,
    })
}

/// Goes through the edits of a world's journal line: numbers of materials,
/// and models by hash.
fn each_op(v: &mut Value, f: &mut impl FnMut(&mut serde_json::Map<String, Value>)) {
    match v {
        Value::Object(o) => {
            if o.get("op").is_some_and(Value::is_string) {
                f(o);
            }
            o.values_mut().for_each(|v| each_op(v, f));
        }
        Value::Array(a) => a.iter_mut().for_each(|v| each_op(v, f)),
        _ => {}
    }
}

const NUMBERS: [&str; 3] = ["material", "from", "to"];

fn number(v: Option<&Value>) -> Option<u16> {
    v.and_then(Value::as_u64).and_then(|n| u16::try_from(n).ok())
}

fn journal(rel: &str, bytes: &[u8]) -> ApiResult<Vec<Value>> {
    let bad = |e: String| ApiError::new(ErrorCode::Corrupt, format!("{rel}: {e}"));
    std::str::from_utf8(bytes)
        .map_err(|e| bad(e.to_string()))?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).map_err(|e| bad(e.to_string())))
        .collect()
}

/// The stored models that a side's prefabs and worlds have.
fn models_in(s: &Side) -> ApiResult<HashSet<String>> {
    let mut out = HashSet::new();
    for (rel, bytes) in s.files.iter().filter(|f| f.0 != "materials.toml") {
        if rel.starts_with("worlds/") {
            for mut l in journal(rel, bytes)? {
                each_op(&mut l, &mut |o| {
                    out.extend(o.get("model").and_then(Value::as_str).map(String::from))
                });
            }
        } else if let Ok(p) = toml::from_str::<Prefab>(&String::from_utf8_lossy(bytes)) {
            out.insert(p.model);
            out.extend(p.fine.map(|f| f.model));
        }
    }
    out.retain(|h| crate::models::valid_hash(h));
    Ok(out)
}

/// Puts the materials of two merged branches together in the project at
/// `root`, which nobody else may have open.
pub fn run(root: &Path, a: &Merge) -> ApiResult<Merged> {
    let Sides { ours, theirs, base } = sides(root, a)?;
    let now = Side::folder(root, "the project")?;
    let unsettled: Vec<&str> = now
        .files
        .iter()
        .filter(|(rel, b)| *rel != "materials.toml" && b.split(|c| *c == b'\n').any(|l| l.starts_with(b"<<<<<<< ")))
        .map(|f| f.0.as_str())
        .collect();
    if !unsettled.is_empty() {
        let mut names = unsettled;
        names.sort_unstable();
        return Err(
            precondition(format!("changed on both sides, and git left both in: {}", names.join(", ")))
                .with_hint("take one side of each whole (git checkout --ours FILE, or --theirs FILE), then call this again"),
        );
    }
    let new: Vec<&String> = theirs
        .files
        .keys()
        .filter(|f| {
            f.as_str() != "materials.toml" && !ours.files.contains_key(*f) && !base.as_ref().is_some_and(|b| b.files.contains_key(*f))
        })
        .collect();
    if !new.is_empty() && new.iter().all(|f| !now.files.contains_key(*f)) {
        return Err(precondition(format!("the files of {} are not here yet", theirs.label))
            .with_hint("run `git merge` with it first; conflicts in materials.toml are fine, this settles them"));
    }

    // One side dropped a model's old version while the other put the same
    // one to a new use: git then removes its file.
    let mut lost = 0;
    for h in models_in(&now)? {
        let rel = format!("assets/models/{h}.vxm");
        if !root.join(&rel).exists()
            && let Some(b) = [&ours, &theirs].iter().find_map(|s| s.file(root, &rel))
        {
            voxel_project::fsutil::create_dir_all(&root.join("assets/models"))?;
            voxel_project::fsutil::atomic_write(&root.join(&rel), &b)?;
            lost += 1;
        }
    }

    // Files as they were there, and not as they were here.
    let mut from_there: Vec<&String> = now
        .files
        .iter()
        .filter(|(rel, b)| *rel != "materials.toml" && theirs.files.get(*rel) == Some(*b) && ours.files.get(*rel) != Some(*b))
        .map(|f| f.0)
        .collect();
    from_there.sort_unstable();
    let models = ModelStore::new(Some(root));
    let mut used = HashSet::new();
    let mut hashes = HashSet::new();
    let mut prefabs = Vec::new();
    let mut worlds = Vec::new();
    for rel in from_there {
        let bytes = &now.files[rel];
        if let Some(n) = rel.strip_prefix("assets/prefabs/").and_then(|n| n.strip_suffix(".toml")) {
            if let Ok(p) = toml::from_str::<Prefab>(&String::from_utf8_lossy(bytes)) {
                hashes.insert(p.model);
                hashes.extend(p.fine.map(|f| f.model));
                prefabs.push(n.to_string());
            }
            continue;
        }
        let mut lines = journal(rel, bytes)?;
        for l in &mut lines {
            each_op(l, &mut |o| {
                used.extend(NUMBERS.iter().filter_map(|k| number(o.get(*k))));
                hashes.extend(o.get("model").and_then(Value::as_str).map(String::from));
            });
        }
        worlds.push((rel, lines));
    }
    for h in hashes.iter().filter(|h| crate::models::valid_hash(h)) {
        used.extend(models.materials_in(h)?.iter().flat_map(|m| m.iter().copied()));
    }

    // Work done here since the merge counts too, if the file has it all.
    let (was, there) = (ours.materials()?, theirs.materials()?);
    let here = now
        .materials()
        .ok()
        .filter(|m| {
            was.project
                .iter()
                .all(|o| m.project.iter().any(|x| x.id == o.id && x.name == o.name))
        })
        .unwrap_or(was);
    let base = base.map(|b| b.materials()).transpose()?;
    let t = together(&here, &there, base.as_ref(), &used)?;

    let mut done = Merged {
        sides: format!("{} into {}", theirs.label, ours.label),
        materials: t.mats.project.len(),
        added: t.mats.project.len() - here.project.len(),
        moved: t.moved,
        prefabs: Vec::new(),
        worlds: Vec::new(),
        notes: t.notes,
    };
    for n in prefabs {
        if models.recolour_prefab(&n, &t.map)? {
            done.prefabs.push(n);
        }
    }
    for (rel, mut lines) in worlds {
        let mut changed = false;
        let mut failed = None;
        for l in &mut lines {
            each_op(l, &mut |o| {
                for k in NUMBERS {
                    if let Some(to) = number(o.get(k)).and_then(|n| t.map.get(&n)) {
                        o.insert(k.into(), (*to).into());
                        changed = true;
                    }
                }
                let Some(h) = o.get("model").and_then(Value::as_str) else { return };
                match models.recolour(h, &t.map) {
                    Ok(Some((new, _))) => {
                        o.insert("model".into(), new.into());
                        changed = true;
                    }
                    Ok(None) => {}
                    Err(e) => failed = Some(e),
                }
            });
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if changed {
            let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
            voxel_project::fsutil::atomic_write(&root.join(rel), text.as_bytes())?;
            done.worlds.push(rel.split('/').nth(1).unwrap_or_default().to_string());
        }
    }
    if done.prefabs.is_empty() && done.worlds.is_empty() {
        // From a run before this one.
        done.moved.clear();
    }
    let file = root.join("materials.toml");
    if !t.mats.project.is_empty() || file.exists() {
        t.mats.save(root)?;
    }
    if !done.prefabs.is_empty() || !done.worlds.is_empty() {
        // The files with the old numbers, unless something still has them.
        let left = crate::clean::usage(root, &t.mats, &models, &Default::default())?;
        for h in hashes.iter().filter(|h| crate::models::valid_hash(h) && !left.models.contains(*h)) {
            models.forget(h)?;
        }
    }
    if lost > 0 {
        done.notes.push(format!(
            "brought back {lost} model files that one side had removed and the other uses"
        ));
    }
    if done.moved.len() > 200 {
        done.notes
            .push(format!("{} more that moved are not listed", done.moved.len() - 200));
        done.moved.truncate(200);
    }
    done.notes.extend(t.mats.nearly_full());
    done.notes
        .push("a script that has a material's number instead of its name is not changed. Look, then `git add -A` and commit".into());
    Ok(done)
}

impl Session {
    /// [`run`] for the open project, or for one that does not open because
    /// of the merge.
    pub fn project_merge(&mut self, a: &Merge) -> ApiResult<Merged> {
        let open = self.project().ok().map(|p| p.root().to_path_buf());
        let root = match (&a.path, &open) {
            (Some(p), _) => self.resolve_root(p)?,
            (None, Some(r)) => r.clone(),
            (None, None) => return Err(precondition("no project is open").with_hint("give its folder in path")),
        };
        let root = std::fs::canonicalize(&root).unwrap_or(root);
        if open.as_ref() != Some(&root) {
            // Nobody else may write it meanwhile.
            let _lock = voxel_project::Project::open(&root, true).map_err(|e| ApiError::from(e).with_field("path"))?;
            return run(&root, a);
        }
        self.writable_check()?;
        let done = run(&root, a);
        // Everything read before may be from before the merge.
        self.close();
        let back = self.project_open(&root.display().to_string());
        let done = done?;
        back?;
        Ok(done)
    }
}
