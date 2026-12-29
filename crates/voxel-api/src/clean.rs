//! What a project still uses: which materials and stored models anything
//! refers to. Rewriting a Clay model asks this before it gives a material
//! another colour, and [`Session::project_clean`] before it removes one.
//!
//! The answer errs on the side of "used": besides worlds (with everything
//! that can be undone, redone or restored) and prefabs, every script, rig,
//! scene and settings file counts, and a name in a comment is a use too.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::materials::PROJECT_BASE;
use voxel_gen::VoxelModel;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::Materials;
use crate::models::{ModelStore, Prefab, valid_hash};
use crate::session::Session;

#[derive(Debug, Default)]
pub(crate) struct Usage {
    /// Content hashes of stored models.
    pub models: HashSet<String>,
    /// Materials: ids from [`PROJECT_BASE`] up.
    pub materials: HashSet<u16>,
    /// Which of the prefabs left out are named somewhere.
    pub named: HashSet<String>,
}

/// Files about to be replaced: what they use does not count.
#[derive(Debug, Default)]
pub(crate) struct Without {
    pub prefabs: HashSet<String>,
    pub rig: Option<String>,
}

/// What a file's numbers mean.
#[derive(Clone, Copy, PartialEq)]
enum Numbers {
    /// Only those after `material`, `from` and `to` are materials: world
    /// journals and saved games, which are full of whole coordinates, and
    /// sounds, moves, effects and screens, full of other numbers.
    AfterKey,
    /// Any whole number may be one.
    Any,
}

struct Scan<'a> {
    names: HashMap<&'a str, u16>,
    without: &'a Without,
    out: Usage,
}

impl Scan<'_> {
    fn text(&mut self, text: &str, numbers: Numbers) {
        let mut key = false;
        for t in text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))) {
            if t.is_empty() {
                continue;
            }
            if t.bytes().all(|b| b.is_ascii_digit()) {
                if (key || numbers == Numbers::Any)
                    && let Ok(i) = t.parse::<u16>()
                    && i >= PROJECT_BASE
                {
                    self.out.materials.insert(i);
                }
                key = false;
                continue;
            }
            key = matches!(t, "material" | "from" | "to");
            for w in t.split('.') {
                self.word(w);
            }
        }
    }

    fn word(&mut self, w: &str) {
        if valid_hash(w) {
            self.out.models.insert(w.to_string());
        }
        let low;
        let w = if w.bytes().any(|b| b.is_ascii_uppercase()) {
            low = w.to_ascii_lowercase();
            &low
        } else {
            w
        };
        if let Some(i) = self.names.get(w) {
            self.out.materials.insert(*i);
        }
        if self.without.prefabs.contains(w) && !self.out.named.contains(w) {
            self.out.named.insert(w.to_string());
        }
    }

    fn folder(&mut self, root: &Path, dir: &Path) -> ApiResult<()> {
        let io = |p: &Path, e: std::io::Error| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()));
        for e in std::fs::read_dir(dir).map_err(|e| io(dir, e))? {
            let e = e.map_err(|e| io(dir, e))?;
            let p = e.path();
            let rel = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
            let kind = e.file_type().map_err(|e| io(&p, e))?;
            if kind.is_dir() {
                if rel == Path::new(".git") || rel == Path::new("assets/models") || rel == Path::new("assets/clay") {
                    continue;
                }
                if rel == Path::new(".voxel") {
                    // Deleted worlds can come back. The rest is pictures and
                    // copies that carry their own files.
                    let trash = p.join(crate::session::worlds::TRASH_DIR);
                    if trash.is_dir() {
                        self.folder(root, &trash)?;
                    }
                    continue;
                }
                self.folder(root, &p)?;
                continue;
            }
            if rel == Path::new("materials.toml") || rel.extension().is_some_and(|x| x == "vxm") {
                continue;
            }
            let name = rel.file_stem().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            let within = |d: &str| rel.parent() == Some(Path::new(d));
            if (within("assets/prefabs") && self.without.prefabs.contains(&name))
                || (within("assets/rigs") && self.without.rig.as_ref() == Some(&name))
            {
                continue;
            }
            let bytes = std::fs::read(&p).map_err(|e| io(&p, e))?;
            // Pictures, sounds and such name nothing.
            if bytes.iter().take(4096).any(|b| *b == 0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            if within("assets/prefabs")
                && let Ok(q) = toml::from_str::<Prefab>(&text)
            {
                self.out.models.insert(q.model);
                self.out.models.extend(q.fine.map(|f| f.model));
                continue;
            }
            let journal = rel.extension().is_some_and(|x| x == "jsonl") || rel.starts_with("saves");
            // Hertz, points and seconds are no materials.
            let other = ["sounds", "motions", "flares", "ui", "quests"]
                .iter()
                .any(|d| rel.starts_with(Path::new("assets").join(d)));
            self.text(&text, if journal || other { Numbers::AfterKey } else { Numbers::Any });
        }
        Ok(())
    }
}

/// Everything the project at `root` uses, not counting the files in
/// `without`.
pub(crate) fn usage(root: &Path, mats: &Materials, models: &ModelStore, without: &Without) -> ApiResult<Usage> {
    let mut s = Scan {
        names: mats.project().iter().map(|m| (m.name.as_str(), m.id)).collect(),
        without,
        out: Usage::default(),
    };
    s.folder(root, root)?;
    let mut out = s.out;
    for h in &out.models {
        // Words that only look like a hash have no file.
        if let Some(m) = models.materials_in(h)? {
            out.materials.extend(m.iter().filter(|i| **i >= PROJECT_BASE));
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clean {
    /// Remove what is listed. Left out: only list it.
    #[serde(default)]
    pub apply: bool,
    /// Also give colours of different Clay models that look nearly the same
    /// one material. The models' voxels are saved again with it.
    #[serde(default)]
    pub share: bool,
    /// Materials to keep though nothing uses them yet, by name; `lib_*`
    /// keeps all that start with `lib_`.
    #[serde(default)]
    pub keep: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Cleaned {
    /// False: this was only a look, nothing changed.
    pub applied: bool,
    /// With `share`: colours of Clay models that others stand for.
    pub shared: usize,
    /// Project materials nothing uses.
    pub materials: usize,
    /// Their names, at most 200.
    pub names: Vec<String>,
    /// Project materials that stay.
    pub materials_left: usize,
    /// Files in `assets/models` that no prefab, world or script uses.
    pub model_files: usize,
    pub model_bytes: u64,
    pub model_files_left: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Session {
    /// Colours made for Clay models that look nearly like another one, and
    /// which one can stand for them.
    fn alike(&self) -> ApiResult<HashMap<u16, u16>> {
        let all = self.materials().project();
        let (near, rougher) = crate::session::clay::near(all.len());
        let mut stay: Vec<(&crate::materials::ProjectMaterial, glam::Vec3)> = Vec::new();
        let mut map = HashMap::new();
        for m in all {
            let (Some(_), Some(c)) = (crate::session::clay::made_for(m), m.rgb()) else {
                continue;
            };
            let look = crate::session::clay::looks(c);
            let same = stay
                .iter()
                .filter(|(o, l)| {
                    l.distance(look) <= near
                        && (o.roughness - m.roughness).abs() <= rougher
                        && o.metal == m.metal
                        && o.liquid == m.liquid
                        && o.emission == m.emission
                        && o.variation == m.variation
                        && o.transparency == m.transparency
                        && o.surface == m.surface
                        && o.strands == m.strands
                })
                .min_by(|a, b| a.1.distance(look).total_cmp(&b.1.distance(look)));
            match same {
                Some((o, _)) => drop(map.insert(m.id, o.id)),
                None => stay.push((m, look)),
            }
        }
        let mut shown = HashSet::new();
        for n in self.models.prefab_names()? {
            let Ok(p) = self.models.prefab(&n) else { continue };
            for h in std::iter::once(p.model).chain(p.fine.map(|f| f.model)) {
                shown.extend(self.models.materials_in(&h)?.iter().flat_map(|m| m.iter().copied()));
            }
        }
        map.retain(|m, _| shown.contains(m));
        Ok(map)
    }

    /// Saves every prefab again with other materials. Worlds keep theirs.
    fn recolour(&mut self, map: &HashMap<u16, u16>) -> ApiResult<()> {
        for n in self.models.prefab_names()? {
            // One that cannot be read is not ours to change.
            let Ok(old) = self.models.prefab(&n) else { continue };
            let again = |h: &str| -> ApiResult<Option<(String, Arc<VoxelModel>)>> {
                if !self.models.materials_in(h)?.is_some_and(|m| m.iter().any(|i| map.contains_key(i))) {
                    return Ok(None);
                }
                let m = self.models.get(h)?;
                let voxels = m.voxels().iter().map(|v| *map.get(v).unwrap_or(v)).collect();
                let m = VoxelModel::new(m.size(), voxels).ok_or_else(|| ApiError::internal("a model of another size"))?;
                self.models.put(m).map(Some)
            };
            let mut p = old.clone();
            if let Some((hash, m)) = again(&old.model)? {
                p.materials = Prefab::describe(&m, hash.clone(), "", String::new()).materials;
                p.model = hash;
            }
            if let Some(f) = &mut p.fine
                && let Some((hash, _)) = again(&f.model)?
            {
                f.model = hash;
            }
            if p.model != old.model || p.fine != old.fine {
                self.models.prefab_save(&n, &p)?;
            }
        }
        Ok(())
    }

    /// Lists, or removes, the materials and stored models nothing uses.
    pub fn project_clean(&mut self, a: &Clean) -> ApiResult<Cleaned> {
        let root = if a.apply { self.writable_project()? } else { self.project()? }
            .root()
            .to_path_buf();
        let map = if a.share { self.alike()? } else { HashMap::new() };
        if a.apply && !map.is_empty() {
            self.recolour(&map)?;
        }
        let used = usage(&root, self.materials(), &self.models, &Without::default())?;
        let kept = |n: &str| {
            a.keep.iter().any(|k| match k.strip_suffix('*') {
                Some(start) => n.starts_with(start),
                None => n == k,
            })
        };
        let gone: Vec<(u16, String)> = self
            .materials()
            .project()
            .iter()
            .filter(|m| !used.materials.contains(&m.id) && !kept(&m.name))
            .map(|m| (m.id, m.name.clone()))
            .collect();
        let all: BTreeSet<String> = self.models.stored()?;
        let files: Vec<&String> = all.iter().filter(|h| !used.models.contains(*h)).collect();
        let model_bytes = files.iter().map(|h| self.models.stored_bytes(h)).sum();
        if a.apply {
            for h in &files {
                self.models.forget(h)?;
            }
            if !gone.is_empty() {
                let ids: HashSet<u16> = gone.iter().map(|g| g.0).collect();
                let mut m = self.materials().clone();
                m.remove(&ids);
                self.commit_materials(m)?;
            }
        }
        let mut notes = Vec::new();
        if gone.len() > 200 {
            notes.push(format!("{} more materials are not listed", gone.len() - 200));
        }
        if !a.apply && !map.is_empty() {
            notes.push(format!(
                "{} colours of Clay models look nearly like another one; most of them go too with apply = true and are not in materials",
                map.len()
            ));
        }
        if !a.apply && (!gone.is_empty() || !files.is_empty()) {
            notes.push(
                "nothing was changed; apply = true removes these. A name that a script puts together from pieces is not seen: put it in keep"
                    .into(),
            );
        }
        Ok(Cleaned {
            applied: a.apply,
            shared: map.len(),
            materials: gone.len(),
            materials_left: self.materials().project().len() - if a.apply { 0 } else { gone.len() },
            names: gone.into_iter().take(200).map(|g| g.1).collect(),
            model_files: files.len(),
            model_bytes,
            model_files_left: all.len() - files.len(),
            notes,
        })
    }
}
