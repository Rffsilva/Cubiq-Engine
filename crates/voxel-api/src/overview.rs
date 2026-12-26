//! Facts about the whole open project in one pass, for a newcomer (person
//! or agent): every world with its size, last change, entity count and
//! checkpoints; asset counts by kind; saved level tests; open pins; and
//! references that point at nothing. Read-only and deterministic: the same
//! project gives the same answer.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_project::Journal;

use super::Session;
use super::entities::{ENTITIES_FILE, LevelEntity};
use super::pins::PinStatus;
use crate::error::ApiResult;
use crate::history::{History, StepKind};
use crate::ops::Record;

/// Journals bigger than this are not replayed for the overview: only their
/// size is reported.
const MAX_SCAN_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldStats {
    pub name: String,
    pub generator: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
    /// A model workshop, not a level.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub workshop: bool,
    /// Edit ops in effect.
    pub ops: usize,
    /// Box of every edit in effect, metres ([min, max]); null when the
    /// world is the generator's terrain only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<[[f64; 3]; 2]>,
    /// Size of that box, metres (x, y, z).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_m: Option<[f64; 3]>,
    pub entities: usize,
    /// Journal entries (the last sequence number).
    pub journal_entries: u64,
    pub journal_kb: u64,
    /// "seq author time kind [label]" of the newest journal entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_change: Option<String>,
    /// Newest first, at most 5.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct AssetCounts {
    pub prefabs: usize,
    /// Project materials (built-ins not counted).
    pub materials: usize,
    pub scripts: usize,
    pub cutscenes: usize,
    /// Project effects (built-ins not counted).
    pub effects: usize,
    /// Project rigs (the built-in "player" not counted).
    pub rigs: usize,
    /// Project sounds (built-ins not counted).
    pub sounds: usize,
    pub graphs: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TestBrief {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    pub checks: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PinBrief {
    pub id: u32,
    pub world: String,
    pub author: String,
    /// The pin's note, cut to 100 characters.
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct PinsBrief {
    /// Open and done pins across every world.
    pub open: usize,
    pub done: usize,
    /// The 5 newest open pins, across worlds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub newest: Vec<PinBrief>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ProjectFacts {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub root: String,
    pub writable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_world: Option<String>,
    pub worlds: Vec<WorldStats>,
    pub assets: AssetCounts,
    /// Saved level tests (tests/checks/).
    pub tests: Vec<TestBrief>,
    /// Pins the owner and agents left in the worlds (see pin_list).
    pub pins: PinsBrief,
    /// References that point at nothing, broken files.
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
struct EntitiesFile {
    #[serde(default)]
    entity: Vec<LevelEntity>,
}

fn step_name(k: &StepKind) -> &'static str {
    match k {
        StepKind::Undo { .. } => "undo",
        StepKind::Redo { .. } => "redo",
        StepKind::Checkpoint { .. } => "checkpoint",
        StepKind::Revert { .. } => "revert",
    }
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn cut(s: &str, n: usize) -> String {
    let s = s.trim().replace('\n', " ");
    if s.chars().count() <= n {
        s
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(3)).collect();
        t.push_str("...");
        t
    }
}

impl Session {
    /// Every world, asset count, saved level test and open note of the open
    /// project, plus references that point at nothing.
    pub fn project_facts(&self) -> ApiResult<ProjectFacts> {
        let p = self.project()?;
        let m = p.manifest();
        let mut warnings = Vec::new();

        // Assets first: the world scan checks references against them.
        let prefabs: BTreeSet<String> = self.models.prefab_names().unwrap_or_default().into_iter().collect();
        let scripts: BTreeSet<String> = self.script_list().unwrap_or_default().into_iter().map(|s| s.name).collect();
        let rigs = self.rig_list().unwrap_or_default();
        let rig_names: BTreeSet<String> = rigs.iter().map(|r| r.name.clone()).collect();
        let builtin_materials: BTreeSet<String> = crate::materials::list().into_iter().map(|m| m.name).collect();
        let assets = AssetCounts {
            prefabs: prefabs.len(),
            materials: self
                .materials()
                .list()
                .iter()
                .filter(|m| !builtin_materials.contains(&m.name))
                .count(),
            scripts: scripts.len(),
            cutscenes: self.cutscene_list().map(|v| v.len()).unwrap_or(0),
            effects: self.effect_list().map(|v| v.iter().filter(|e| !e.builtin).count()).unwrap_or(0),
            rigs: rigs.iter().filter(|r| !r.builtin).count(),
            sounds: self.sound_list().map(|v| v.iter().filter(|s| !s.builtin).count()).unwrap_or(0),
            graphs: self.graph_list().map(|v| v.len()).unwrap_or(0),
        };

        // Worlds.
        let default = m.default_world.clone();
        let open = self.world.as_ref().map(|w| w.name.clone());
        let names = p.list_worlds()?;
        let mut worlds = Vec::with_capacity(names.len());
        for w in &names {
            let dir = p.world_dir(w);
            let generator = p.read_world(w).map(|c| c.generator).unwrap_or_else(|e| {
                warnings.push(format!("world '{w}': world.toml does not load: {e}"));
                "?".into()
            });
            let mut st = WorldStats {
                name: w.clone(),
                generator,
                open: open.as_deref() == Some(w.as_str()),
                default: default.as_deref() == Some(w.as_str()),
                workshop: dir.join(super::workshop::WORKSHOP_FILE).exists(),
                ops: 0,
                content: None,
                size_m: None,
                entities: 0,
                journal_entries: 0,
                journal_kb: 0,
                last_change: None,
                checkpoints: Vec::new(),
            };
            let jpath = p.journal_path(w);
            let jbytes = std::fs::metadata(&jpath).map(|md| md.len()).unwrap_or(0);
            st.journal_kb = jbytes.div_ceil(1024);
            // The open world's history is in memory; others are read.
            let read;
            let history = match &self.world {
                Some(ow) if ow.name == *w => Some(&ow.history),
                _ if jbytes > MAX_SCAN_BYTES => {
                    warnings.push(format!(
                        "world '{w}': journal is {} MB; open it and world_compact it",
                        jbytes / (1024 * 1024)
                    ));
                    None
                }
                _ => match Journal::<Record>::open(&jpath, false)
                    .map_err(crate::ApiError::from)
                    .and_then(|(_, entries, _)| History::from_entries(&entries))
                {
                    Ok(h) => {
                        read = h;
                        Some(&read)
                    }
                    Err(e) => {
                        warnings.push(format!("world '{w}': journal does not load: {}", e.message));
                        None
                    }
                },
            };
            if let Some(h) = history {
                st.journal_entries = h.last_seq();
                st.ops = h.active_op_count();
                st.checkpoints = h.checkpoints.iter().rev().take(5).map(|c| c.0.clone()).collect();
                let mut lo = [f64::INFINITY; 3];
                let mut hi = [f64::NEG_INFINITY; 3];
                let mut missing: BTreeSet<String> = BTreeSet::new();
                for op in h.active_ops() {
                    // A stamp keeps the model it placed, by content: it stays
                    // whole when the prefab is changed or deleted.
                    if let crate::ops::StoredOp::Stamp { model, .. } = op
                        && self.models.get(model).is_err()
                    {
                        missing.insert(model.clone());
                        continue;
                    }
                    if let Ok(e) = op.to_edit(&self.models) {
                        let (a, b) = e.shape.bounds();
                        let (a, b) = (a.to_array(), b.to_array());
                        for i in 0..3 {
                            lo[i] = lo[i].min(a[i]);
                            hi[i] = hi[i].max(b[i]);
                        }
                    }
                }
                for mdl in missing {
                    warnings.push(format!("world '{w}': a stamped model ({mdl}) is missing from the project's files"));
                }
                if lo[0].is_finite() {
                    st.content = Some([lo.map(r2), hi.map(r2)]);
                    st.size_m = Some([0, 1, 2].map(|i| r2(hi[i] - lo[i])));
                }
                let last_g = h.groups.last().map(|g| (g.seq, &g.author, &g.time, "edit", g.label.clone()));
                let last_s = h.steps.last().map(|s| (s.seq, &s.author, &s.time, step_name(&s.kind), None));
                let last = match (last_g, last_s) {
                    (Some(g), Some(s)) => Some(if g.0 > s.0 { g } else { s }),
                    (g, s) => g.or(s),
                };
                st.last_change = last.map(|(seq, author, time, kind, label)| {
                    let mut s = format!("#{seq} {author} {time} {kind}");
                    if let Some(l) = label {
                        s.push_str(&format!(" \"{}\"", cut(&l, 40)));
                    }
                    s
                });
            }
            // Entities, read from the file so every world counts.
            match std::fs::read_to_string(dir.join(ENTITIES_FILE)) {
                Ok(text) => match toml::from_str::<EntitiesFile>(&text) {
                    Ok(f) => {
                        st.entities = f.entity.len();
                        let mut seen = BTreeSet::new();
                        for e in &f.entity {
                            if let Some(s) = e.script.as_deref().filter(|s| !s.is_empty())
                                && !scripts.contains(s)
                                && !crate::session::scripts::is_kit_script(s)
                                && seen.insert(format!("script {s}"))
                            {
                                warnings.push(format!("world '{w}': entity '{}' uses script '{s}', which does not exist", e.name));
                            }
                            if let Some(r) = e.rig.as_deref().filter(|r| !r.is_empty())
                                && !rig_names.contains(r)
                                && seen.insert(format!("rig {r}"))
                            {
                                warnings.push(format!("world '{w}': entity '{}' uses rig '{r}', which does not exist", e.name));
                            }
                            if let Some(mdl) = e.model.as_deref().filter(|m| !m.is_empty())
                                && !prefabs.contains(mdl)
                                && seen.insert(format!("model {mdl}"))
                            {
                                warnings.push(format!(
                                    "world '{w}': entity '{}' shows prefab '{mdl}', which does not exist",
                                    e.name
                                ));
                            }
                        }
                    }
                    Err(e) => warnings.push(format!("world '{w}': {ENTITIES_FILE} does not parse: {e}")),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => warnings.push(format!("world '{w}': {ENTITIES_FILE}: {e}")),
            }
            worlds.push(st);
        }
        let world_set: BTreeSet<&str> = names.iter().map(String::as_str).collect();
        if let Some(d) = &default
            && !world_set.contains(d.as_str())
        {
            warnings.push(format!("the project's default world '{d}' does not exist"));
        }

        // Saved level tests.
        let tests: Vec<TestBrief> = crate::checks::test_list(p.root(), self.materials())
            .unwrap_or_default()
            .into_iter()
            .map(|t| {
                let broken = t.description.starts_with("BROKEN:");
                if broken {
                    warnings.push(format!("test '{}': {}", t.name, cut(&t.description, 120)));
                }
                if let Some(w) = &t.world
                    && !world_set.contains(w.as_str())
                {
                    warnings.push(format!("test '{}' runs on world '{w}', which does not exist", t.name));
                }
                TestBrief {
                    name: t.name,
                    world: t.world,
                    checks: t.checks,
                    broken,
                }
            })
            .collect();

        // Pins, across worlds.
        let mut all = Vec::new();
        for w in &names {
            match self.pins_of_world(w) {
                Ok(v) => all.extend(v.into_iter().map(|p| (w.as_str(), p))),
                Err(e) => warnings.push(format!("world '{w}': pins could not be read: {}", cut(&e.message, 120))),
            }
        }
        let mut open_pins: Vec<_> = all.iter().filter(|(_, p)| p.status == PinStatus::Open).collect();
        // Newest first: by time placed, then (for pins from before times
        // were kept) by world and number.
        open_pins.sort_by(|a, b| (b.1.added_ms, b.0, b.1.id).cmp(&(a.1.added_ms, a.0, a.1.id)));
        let pins = PinsBrief {
            open: open_pins.len(),
            done: all.len() - open_pins.len(),
            newest: open_pins
                .iter()
                .take(5)
                .map(|(w, p)| PinBrief {
                    id: p.id,
                    world: w.to_string(),
                    author: p.author.clone(),
                    text: cut(&p.text, 100),
                })
                .collect(),
        };

        Ok(ProjectFacts {
            name: m.name.clone(),
            description: m.description.clone(),
            root: p.root().display().to_string(),
            writable: p.writable() && self.replica.is_none(),
            open_world: open,
            worlds,
            assets,
            tests,
            pins,
            warnings,
        })
    }
}
