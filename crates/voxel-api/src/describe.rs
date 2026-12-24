//! `world_summary`: the open world as one bounded JSON summary, so an
//! agent can orient itself in a single call instead of dozens of queries.
//!
//! Everything here is read from what the session already has (the
//! journal's active ops, the entity file, asset folders) plus a coarse
//! grid of ground probes. Lists are capped and say how much they left
//! out (`more`), so the answer stays small on any world.

use std::collections::BTreeMap;

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::lighting::Lighting;
use super::pins::PinStatus;
use super::{Cancel, Session};
use crate::error::{ApiError, ApiResult};
use crate::limits::MAX_COORD;
use crate::ops::StoredOp;
use crate::query::{Sampler, raycast};

/// Largest side of a `box`, metres.
pub const MAX_DESCRIBE_SIDE: f64 = 8192.0;
const MAX_PROBLEMS: usize = 30;
const MAX_NAMES: usize = 40;
const MAX_PREFAB_KINDS: usize = 20;
/// Entities examined for problems.
const MAX_CHECKED: usize = 2000;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DescribeArgs {
    /// 0: totals only (no grid, no entity lists). 1 (default): a grid of
    /// up to 100 cells of 32 m, a few entities per kind. 2: up to 400
    /// cells of 16 m and longer lists.
    #[serde(default = "one")]
    pub detail: u8,
    /// Describe only this area: {"min": [x, z], "max": [x, z]} in metres.
    /// Left out: everything that was edited or has entities.
    #[serde(default, rename = "box")]
    pub area: Option<Area>,
}

fn one() -> u8 {
    1
}

/// A rectangle of ground, metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Area {
    /// [x, z] of one corner.
    pub min: [f64; 2],
    /// [x, z] of the opposite corner.
    pub max: [f64; 2],
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorldDescription {
    pub world: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub generator: String,
    pub seed: u32,
    /// The natural ground in words, such as "flat ground at y = 0 m
    /// (grass over dirt)".
    pub terrain: String,
    /// The generator's settings, when they are short.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    pub writable: bool,
    /// The world's default place for a player or a camera, metres.
    pub spawn_point: [f64; 3],
    /// Box [min, max] (metres) around every voxel edit; null when nothing
    /// was built.
    pub edited: Option<[[f64; 3]; 2]>,
    /// The ground area this description covers.
    pub area: Area,
    /// Lowest and highest ground found in the area, metres.
    pub ground: Option<[f64; 2]>,
    /// Coarse map of the area (detail 1 and 2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<Grid>,
    pub prefabs_placed: Placed,
    pub entities: Entities,
    /// What the project holds, by name.
    pub assets: Assets,
    pub lighting: Lighting,
    pub pins: Pins,
    pub journal: JournalInfo,
    /// Things that look wrong. Empty is good.
    pub problems: Vec<Problem>,
    #[serde(skip_serializing_if = "is_zero")]
    pub problems_more: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Grid {
    /// Side of a cell, metres.
    pub cell_m: f64,
    pub columns: usize,
    pub rows: usize,
    /// Ground probes per cell.
    pub probes: usize,
    /// Row by row from the low z side, each row from low x.
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Cell {
    /// The cell's low corner; it reaches cell_m further in x and z.
    pub x: f64,
    pub z: f64,
    /// Lowest and highest ground probed, metres (null: no ground).
    pub ground: Option<[f64; 2]>,
    /// The most common surface material.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// Voxel edit ops touching the cell: how built-up it is.
    #[serde(skip_serializing_if = "is_zero")]
    pub edits: usize,
    /// Prefab copies standing in it.
    #[serde(skip_serializing_if = "is_zero")]
    pub prefabs: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub entities: usize,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Placed {
    /// Copies of named prefabs stamped into the voxels (stamp, scatter).
    pub total: usize,
    /// Most common first.
    pub prefabs: Vec<PlacedPrefab>,
    /// Prefab names not listed.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
    /// Raw voxel blocks: sculpted, textured, graph and spline ground, and
    /// copies of prefabs that were changed or deleted since.
    #[serde(skip_serializing_if = "is_zero")]
    pub unnamed_blocks: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlacedPrefab {
    pub prefab: String,
    pub count: usize,
    /// Bottom centre of the first copies, metres.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<[f64; 3]>,
    /// Copies not listed.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Entities {
    pub total: usize,
    /// Spawns and triggers first, then the other kinds by name.
    pub kinds: Vec<EntityKind>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EntityKind {
    pub kind: String,
    pub count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<EntityBrief>,
    /// Entities of this kind not listed (entity_list has them all).
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EntityBrief {
    pub id: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub pos: [f64; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub props: Option<BTreeMap<String, Value>>,
    /// Only the names, when the props are long.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prop_keys: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Names {
    pub count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

impl Names {
    fn of(mut v: Vec<String>) -> Self {
        let count = v.len();
        v.truncate(MAX_NAMES);
        Self {
            count,
            more: count - v.len(),
            names: v,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Assets {
    pub scripts: Names,
    pub screens: Names,
    pub dialogues: Names,
    pub cutscenes: Names,
    /// The project's own effects (the built-in ones are always there);
    /// drawn ones as "name.flare".
    pub effects: Names,
    pub scenes: Names,
    pub prefabs: Names,
    pub graphs: Names,
    /// The project's own materials.
    pub materials: Names,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Pins {
    /// Owner notes still to do (pin_list has them in full).
    pub open: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PinBrief>,
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PinBrief {
    pub id: u32,
    pub text: String,
    pub pos: [f64; 3],
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct JournalInfo {
    pub entries: u64,
    /// Edit ops in effect.
    pub active_ops: usize,
    pub checkpoints: Vec<String>,
    pub can_undo: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Problem {
    /// "no_spawn", "underground", "floating", "missing_prefab", "script".
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn r3(v: [f64; 3]) -> [f64; 3] {
    v.map(r2)
}

/// The generator's ground in a sentence.
fn terrain_words(generator: &str, params: &Value) -> String {
    let text = |k: &str, d: &str| params.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
    match generator {
        "flat" => format!(
            "flat ground at y = {} m ({} over {})",
            params.get("height").and_then(Value::as_f64).unwrap_or(0.0),
            text("top", "grass"),
            text("under", "dirt")
        ),
        "empty" => "nothing: no ground except what was built".into(),
        "terrain" => match text("style", "gentle").as_str() {
            "mountains" => "procedural terrain: ridged mountains, valleys, rock and snow".into(),
            _ => "procedural terrain: gentle rolling hills".into(),
        },
        "forest" => "gentle hills covered in trees".into(),
        "city" => "a grid of streets and buildings".into(),
        "layered" => "procedural terrain from layer and biome settings".into(),
        other => other.to_string(),
    }
}

impl Session {
    /// A compact summary of the open world: see [`WorldDescription`].
    pub fn world_summary(&self, args: &DescribeArgs, cancel: &Cancel) -> ApiResult<WorldDescription> {
        if args.detail > 2 {
            return Err(ApiError::invalid("detail", "must be 0, 1 or 2"));
        }
        let detail = args.detail as usize;
        let focus = match &args.area {
            Some(a) => {
                let all = [a.min[0], a.min[1], a.max[0], a.max[1]];
                if all.iter().any(|c| !c.is_finite() || c.abs() > MAX_COORD) {
                    return Err(ApiError::invalid("box", "corners must be finite [x, z] metres inside the world"));
                }
                let lo = [a.min[0].min(a.max[0]), a.min[1].min(a.max[1])];
                let hi = [a.min[0].max(a.max[0]), a.min[1].max(a.max[1])];
                if hi[0] - lo[0] < 1.0 || hi[1] - lo[1] < 1.0 || hi[0] - lo[0] > MAX_DESCRIBE_SIDE || hi[1] - lo[1] > MAX_DESCRIBE_SIDE {
                    return Err(ApiError::invalid(
                        "box",
                        format!("each side must be between 1 and {MAX_DESCRIBE_SIDE} m"),
                    ));
                }
                Some(Area { min: lo, max: hi })
            }
            None => None,
        };
        let inside = |x: f64, z: f64| focus.is_none_or(|a| x >= a.min[0] && x <= a.max[0] && z >= a.min[1] && z <= a.max[1]);
        let w = self.world()?;
        let info = self.world_info("")?;
        let mut notes = info.notes.clone();

        // Voxel edits: their boxes, and which are copies of named prefabs.
        let mut by_hash: BTreeMap<String, String> = BTreeMap::new();
        let prefab_names = self.models.prefab_names()?;
        for n in &prefab_names {
            if let Ok(p) = self.models.prefab(n) {
                by_hash.entry(p.model).or_insert_with(|| n.clone());
            }
        }
        let mut boxes: Vec<(DVec3, DVec3)> = Vec::new();
        let mut stamps: BTreeMap<&str, Vec<[f64; 3]>> = BTreeMap::new();
        let mut unnamed = 0usize;
        for (n, op) in w.history.active_ops().enumerate() {
            if n % 4096 == 0 {
                cancel.check()?;
            }
            let b = op.to_edit(&self.models)?.shape.bounds();
            boxes.push(b);
            if let StoredOp::Stamp { model, .. } = op {
                let at = [(b.0.x + b.1.x) * 0.5, b.0.y, (b.0.z + b.1.z) * 0.5];
                if !inside(at[0], at[2]) {
                    continue;
                }
                match by_hash.get(model) {
                    Some(name) => stamps.entry(name.as_str()).or_default().push(r3(at)),
                    None => unnamed += 1,
                }
            }
        }
        let edited = voxel_gen::union_bounds(boxes.iter().copied());
        let entities: Vec<_> = self.entity_list()?.into_iter().filter(|e| inside(e.pos[0], e.pos[2])).collect();

        // The area: the box asked for, else everything built or placed,
        // else a patch around the world's spawn point.
        let area = focus.unwrap_or_else(|| {
            let mut points: Vec<[f64; 2]> = entities.iter().map(|e| [e.pos[0], e.pos[2]]).collect();
            if let Some((a, b)) = edited {
                points.extend([[a.x, a.z], [b.x, b.z]]);
            }
            if points.is_empty() {
                let s = info.spawn_point;
                points.extend([[s[0] - 48.0, s[2] - 48.0], [s[0] + 48.0, s[2] + 48.0]]);
            }
            let lo = points.iter().fold([f64::INFINITY; 2], |a, p| [a[0].min(p[0]), a[1].min(p[1])]);
            let hi = points.iter().fold([f64::NEG_INFINITY; 2], |a, p| [a[0].max(p[0]), a[1].max(p[1])]);
            Area { min: lo, max: hi }
        });

        // The grid: cells double in size until the area fits the budget.
        let (mut cell, budget, per_side) = match detail {
            0 => (32.0, 16, 2usize),
            1 => (32.0, 100, 3),
            _ => (16.0, 400, 4),
        };
        let layout = |cell: f64| {
            let ox = (area.min[0] / cell).floor() * cell;
            let oz = (area.min[1] / cell).floor() * cell;
            let cols = (((area.max[0] - ox) / cell).ceil() as usize).max(1);
            let rows = (((area.max[1] - oz) / cell).ceil() as usize).max(1);
            (ox, oz, cols, rows)
        };
        while {
            let (_, _, c, r) = layout(cell);
            c * r > budget
        } {
            cell *= 2.0;
        }
        let (ox, oz, cols, rows) = layout(cell);
        if detail > 0 && cell > 64.0 {
            notes.push(format!(
                "the area is large, so grid cells are {cell} m: pass a `box` to look closer at one part"
            ));
        }
        let mut cells: Vec<Cell> = Vec::with_capacity(cols * rows);
        let mut coarse = Sampler::new(w.source.clone(), 2);
        let none = || false;
        let mut range: Option<[f64; 2]> = None;
        for r in 0..rows {
            for c in 0..cols {
                cancel.check()?;
                let (x0, z0) = (ox + c as f64 * cell, oz + r as f64 * cell);
                let mut ground: Option<[f64; 2]> = None;
                let mut surfaces: BTreeMap<u16, usize> = BTreeMap::new();
                for pz in 0..per_side {
                    for px in 0..per_side {
                        let x = x0 + (px as f64 + 0.5) / per_side as f64 * cell;
                        let z = z0 + (pz as f64 + 0.5) / per_side as f64 * cell;
                        let mut top = w.source.ground_height(x, z) + 32.0;
                        if let Some((lo, hi)) = edited
                            && x >= lo.x
                            && x <= hi.x
                            && z >= lo.z
                            && z <= hi.z
                        {
                            top = top.max(hi.y + 1.0);
                        }
                        let mut hit = raycast(&mut coarse, DVec3::new(x, top, z), DVec3::NEG_Y, 1000.0, &none)?;
                        if hit.as_ref().is_some_and(|h| h.distance == 0.0) {
                            // Started inside a hill the estimate missed.
                            hit = raycast(&mut coarse, DVec3::new(x, top + 512.0, z), DVec3::NEG_Y, 1600.0, &none)?;
                        }
                        if let Some(h) = hit {
                            let y = h.point[1];
                            ground = Some(ground.map_or([y, y], |g| [g[0].min(y), g[1].max(y)]));
                            *surfaces.entry(h.material).or_insert(0) += 1;
                        }
                    }
                }
                if let Some(g) = ground {
                    range = Some(range.map_or(g, |a| [a[0].min(g[0]), a[1].max(g[1])]));
                }
                let (x1, z1) = (x0 + cell, z0 + cell);
                cells.push(Cell {
                    x: x0,
                    z: z0,
                    ground: ground.map(|g| [r2(g[0]), r2(g[1])]),
                    surface: surfaces
                        .iter()
                        .max_by_key(|(m, n)| (**n, std::cmp::Reverse(**m)))
                        .map(|(m, _)| self.materials().label(*m)),
                    edits: boxes
                        .iter()
                        .filter(|(lo, hi)| lo.x < x1 && hi.x > x0 && lo.z < z1 && hi.z > z0)
                        .count(),
                    prefabs: stamps
                        .values()
                        .flatten()
                        .filter(|p| p[0] >= x0 && p[0] < x1 && p[2] >= z0 && p[2] < z1)
                        .count(),
                    entities: entities
                        .iter()
                        .filter(|e| e.pos[0] >= x0 && e.pos[0] < x1 && e.pos[2] >= z0 && e.pos[2] < z1)
                        .count(),
                });
            }
        }
        let grid = (detail > 0).then(|| Grid {
            cell_m: cell,
            columns: cols,
            rows,
            probes: per_side * per_side,
            cells,
        });

        // Prefab copies.
        let listed = [0usize, 5, 20][detail];
        let mut placed: Vec<PlacedPrefab> = stamps
            .iter()
            .map(|(name, at)| PlacedPrefab {
                prefab: name.to_string(),
                count: at.len(),
                positions: at.iter().take(listed).copied().collect(),
                more: at.len().saturating_sub(listed),
            })
            .collect();
        placed.sort_by(|a, b| b.count.cmp(&a.count).then(a.prefab.cmp(&b.prefab)));
        let total = placed.iter().map(|p| p.count).sum();
        let more = placed.len().saturating_sub(MAX_PREFAB_KINDS);
        placed.truncate(MAX_PREFAB_KINDS);
        if unnamed > 0 {
            notes.push(
                "roads, rivers, sculpting, textures and graphs become plain voxels when they are applied: they show in the grid (edits, ground, surface) and in pictures, not as objects in this list".into(),
            );
        }

        // Entities by kind.
        let listed = [0usize, 6, 25][detail];
        let mut kinds: BTreeMap<(u8, &str), Vec<&super::entities::LevelEntity>> = BTreeMap::new();
        for e in &entities {
            let rank = match e.kind.as_str() {
                "spawn" => 0,
                "trigger" => 1,
                _ => 2,
            };
            kinds.entry((rank, e.kind.as_str())).or_default().push(e);
        }
        let brief = |e: &super::entities::LevelEntity| {
            let long = serde_json::to_string(&e.props).map_or(true, |s| s.len() > 300);
            EntityBrief {
                id: e.id,
                name: e.name.clone(),
                pos: r3(e.pos),
                size: e.size,
                model: e.model.clone(),
                script: e.script.clone(),
                rig: e.rig.clone(),
                props: (!long && !e.props.is_empty()).then(|| e.props.clone()),
                prop_keys: long.then(|| e.props.keys().cloned().collect()),
            }
        };
        let entity_kinds = kinds
            .iter()
            .map(|((_, kind), list)| EntityKind {
                kind: kind.to_string(),
                count: list.len(),
                items: list.iter().take(listed).map(|e| brief(e)).collect(),
                more: list.len().saturating_sub(listed),
            })
            .collect();

        // Problems.
        let mut problems = Vec::new();
        if focus.is_none() && !entities.iter().any(|e| e.kind == "spawn") {
            problems.push(Problem {
                kind: "no_spawn".into(),
                message: "the world has no spawn entity: players appear at the world's default spawn_point".into(),
                entity: None,
                pos: None,
            });
        }
        let mut fine = Sampler::new(w.source.clone(), 0);
        let liquids = self.liquids();
        for e in entities.iter().take(MAX_CHECKED) {
            cancel.check()?;
            let label = if e.name.is_empty() {
                format!("{} {}", e.kind, e.id)
            } else {
                format!("{} {} ('{}')", e.kind, e.id, e.name)
            };
            let mut add = |kind: &str, message: String| {
                problems.push(Problem {
                    kind: kind.into(),
                    message,
                    entity: Some(e.id),
                    pos: Some(r3(e.pos)),
                })
            };
            if let Some(m) = &e.model
                && !prefab_names.contains(m)
            {
                add(
                    "missing_prefab",
                    format!("{label} draws prefab '{m}', which the project no longer has"),
                );
            }
            // Triggers are volumes and platforms are solid boxes of their
            // own: both may overlap the ground on purpose.
            if e.kind == "trigger" || e.kind == "platform" {
                continue;
            }
            let p = DVec3::from_array(e.pos);
            if liquids.solid(fine.voxel_at(p + DVec3::Y * 0.25)) && liquids.solid(fine.voxel_at(p + DVec3::Y * 1.0)) {
                add(
                    "underground",
                    format!("{label} is inside solid ground: move it up (ground_height gives the surface there)"),
                );
                continue;
            }
            // Scripted things (pickups, moving parts) may hover on purpose.
            if e.kind != "spawn" && e.script.is_some() {
                continue;
            }
            match raycast(&mut fine, p + DVec3::Y * 0.25, DVec3::NEG_Y, 64.0, &none)? {
                None => add("floating", format!("{label} has nothing under it for 64 m")),
                Some(h) if h.distance - 0.25 > 1.0 => add(
                    "floating",
                    format!(
                        "{label} is {:.1} m above the ground{}",
                        h.distance - 0.25,
                        if e.kind == "spawn" { ": players drop when they appear" } else { "" }
                    ),
                ),
                _ => {}
            }
        }
        if entities.len() > MAX_CHECKED {
            notes.push(format!("only the first {MAX_CHECKED} entities were checked for problems"));
        }
        let problems_more = problems.len().saturating_sub(MAX_PROBLEMS);
        problems.truncate(MAX_PROBLEMS);

        // What the project holds.
        let names = |r: ApiResult<Vec<String>>| Names::of(r.unwrap_or_default());
        let assets = Assets {
            scripts: names(self.script_list().map(|l| l.into_iter().map(|s| s.name).collect())),
            screens: names(self.ui_list().map(|l| l.into_iter().map(|s| s.name).collect())),
            dialogues: names(self.dialogue_list().map(|l| l.into_iter().map(|s| s.name).collect())),
            cutscenes: names(self.cutscene_list().map(|l| l.into_iter().map(|s| s.name).collect())),
            effects: names(self.effect_list().map(|l| {
                let own = l.into_iter().filter(|e| !e.builtin).map(|s| s.name);
                own.chain(self.own_flares()).collect()
            })),
            scenes: names(self.scene_list().map(|l| l.into_iter().map(|s| s.name).collect())),
            prefabs: Names::of(prefab_names.clone()),
            graphs: names(self.graph_list().map(|l| l.into_iter().map(|s| s.name).collect())),
            materials: Names::of(self.materials().project().iter().map(|m| m.name.clone()).collect()),
        };

        let open: Vec<_> = self
            .pin_list()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.status == PinStatus::Open)
            .collect();
        let pins = Pins {
            open: open.len(),
            items: open
                .iter()
                .take(if detail == 0 { 0 } else { 5 })
                .map(|p| PinBrief {
                    id: p.id,
                    text: p.text.chars().take(120).collect(),
                    pos: r3(p.pos),
                })
                .collect(),
            more: open.len().saturating_sub(if detail == 0 { 0 } else { 5 }),
        };

        let params = Some(info.params.clone()).filter(|p| p.as_object().is_some_and(|o| !o.is_empty()) && p.to_string().len() <= 400);
        Ok(WorldDescription {
            world: info.name,
            description: info.description,
            terrain: terrain_words(&info.generator, &info.params),
            generator: info.generator,
            seed: info.seed,
            params,
            writable: info.writable,
            spawn_point: r3(info.spawn_point),
            edited: edited.map(|(a, b)| [r3(a.to_array()), r3(b.to_array())]),
            area: Area {
                min: [ox, oz],
                max: [ox + cols as f64 * cell, oz + rows as f64 * cell],
            },
            ground: range.map(|g| [r2(g[0]), r2(g[1])]),
            grid,
            prefabs_placed: Placed {
                total,
                prefabs: placed,
                more,
                unnamed_blocks: unnamed,
            },
            entities: Entities {
                total: entities.len(),
                kinds: entity_kinds,
            },
            assets,
            lighting: self.lighting()?,
            pins,
            journal: JournalInfo {
                entries: info.journal_entries,
                active_ops: info.active_ops,
                checkpoints: info.checkpoints.iter().rev().take(10).map(|c| c.name.clone()).collect(),
                can_undo: info.can_undo,
            },
            problems,
            problems_more,
            notes,
        })
    }
}
