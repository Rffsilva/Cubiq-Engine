//! What a blow can break, and what it does to the world.
//!
//! Every material has a strength; a blow has a power and a reach. Material
//! no stronger than the blow breaks all the way out to the reach, stronger
//! material closer in only, and `"never"` holds against everything. Places
//! can be kept whole whatever they are made of. The rules are data in the
//! world's folder (`breaking.toml`), so games set them without code.

use std::collections::BTreeMap;

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MODEL_KEEP, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::fracture::{Cut, Style, piece_name};
use crate::limits::VOXEL;
use crate::materials::MaterialInfo;
use crate::ops::StoredOp;
use crate::query::Sampler;
use crate::session::Session;

/// The file in the world's folder.
pub const BREAKING_FILE: &str = "breaking.toml";
/// Longest reach of one blow, metres.
pub const MAX_REACH_M: f64 = 6.0;
/// Power of explosions and of players' digging: every built-in material
/// gives way to it.
pub const USUAL_POWER: f64 = 10.0;
/// Below this share of a material's strength a blow does nothing.
const LEAST: f64 = 0.1;
/// Most chunks one blow throws out of the world.
pub const MAX_CHUNKS: usize = 24;
/// Chunks smaller than this many voxels are dust.
const CRUMB: usize = 12;
const AUTHOR: &str = "physics";

/// How much a material holds: a number, or "never" for what nothing breaks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Strength {
    Number(f64),
    Word(String),
}

impl Strength {
    /// Infinite for "never".
    pub fn value(&self) -> Option<f64> {
        match self {
            Strength::Number(n) if n.is_finite() && (0.0..=1e6).contains(n) => Some(*n),
            Strength::Word(w) if w == "never" => Some(f64::INFINITY),
            _ => None,
        }
    }

    pub fn of(v: f64) -> Self {
        if v.is_finite() {
            Strength::Number(v)
        } else {
            Strength::Word("never".into())
        }
    }
}

/// A box of the world that never breaks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    /// What reports call it, such as "castle gate".
    pub name: String,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Place {
    pub fn holds(&self, p: DVec3) -> bool {
        p.cmpge(DVec3::from_array(self.min)).all() && p.cmple(DVec3::from_array(self.max)).all()
    }
}

/// What is seen and heard of a blow. Names of effects and sounds, the
/// project's own or built in; "" for none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    #[serde(default)]
    pub effect: String,
    #[serde(default)]
    pub sound: String,
}

impl Cue {
    fn new(effect: &str, sound: &str) -> Self {
        Cue {
            effect: effect.into(),
            sound: sound.into(),
        }
    }
}

/// How players tell a blow that broke something from one that held.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Cues {
    /// Something broke. Default: debris and "break".
    pub broken: Cue,
    /// An object holds but will break. Default: dust and "impact".
    pub cracked: Cue,
    /// Too strong, or it never breaks. Default: sparks and "impact".
    pub held: Cue,
}

impl Default for Cues {
    fn default() -> Self {
        Cues {
            broken: Cue::new("debris", "break"),
            cracked: Cue::new("dust", "impact"),
            held: Cue::new("sparks", "impact"),
        }
    }
}

impl Cues {
    fn usual(&self) -> bool {
        *self == Cues::default()
    }
}

/// What can be broken in a world.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Breaking {
    /// Strength by material name, over the usual ones: `{"brick_red": 6,
    /// "gold": "never"}`. Explosions and digging have power 10.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, Strength>,
    /// Boxes in which nothing breaks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<Place>,
    /// What players see and hear of a blow.
    #[serde(default, skip_serializing_if = "Cues::usual")]
    pub cues: Cues,
}

/// The strength a material has when the world does not say.
pub fn usual_strength(m: &MaterialInfo) -> f64 {
    match m.name.as_str() {
        "leaves" | "leaves_dark" | "undergrowth" | "snow" => 0.5,
        "grass" | "dirt" | "sand" | "glass" | "window" => 1.0,
        "bark" | "roof" => 3.0,
        "asphalt" | "brick_red" => 4.0,
        "concrete" => 6.0,
        "rock" | "moss_rock" => 8.0,
        _ if m.metal => 9.0,
        n if Style::of(n) == Style::Glass => 1.0,
        n if Style::of(n) == Style::Wood => 3.0,
        _ => 5.0,
    }
}

/// Strengths of all materials of a world by id, ready to look up.
#[derive(Clone, Debug, Default)]
pub struct Strengths {
    by_id: Vec<f64>,
    pub keep: Vec<Place>,
}

impl Strengths {
    pub fn of(&self, id: u16) -> f64 {
        self.by_id.get(id as usize).copied().unwrap_or(5.0)
    }

    pub fn kept(&self, p: DVec3) -> Option<&Place> {
        self.keep.iter().find(|k| k.holds(p))
    }
}

/// One blow to the world.
#[derive(Clone, Copy, Debug)]
pub struct Blow {
    pub at: DVec3,
    pub reach: f64,
    pub power: f64,
    /// Most chunks that fly out; the rest is dust.
    pub chunks: usize,
    pub seed: u32,
}

/// A chunk knocked out of the world.
#[derive(Clone, Debug)]
pub struct Chunk {
    /// Its model: a piece of what the blow took out.
    pub model: String,
    /// The middle of its box, metres.
    pub middle: DVec3,
    pub material: u16,
    pub voxels: usize,
}

/// What a blow did to the world, or would do.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Damage {
    /// Voxels broken out, by material.
    pub broken: BTreeMap<String, usize>,
    /// Voxels within reach that held, by material or kept place.
    pub held: BTreeMap<String, usize>,
    /// Lowest and highest corner of the hole, metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hole: Option<[[f64; 3]; 2]>,
    #[serde(skip)]
    pub chunks: Vec<Chunk>,
}

struct Hole {
    lo: IVec3,
    size: IVec3,
    /// What was there; 0 where nothing breaks.
    voxels: Vec<u16>,
}

impl Session {
    fn breaking_path(&self) -> ApiResult<std::path::PathBuf> {
        let w = self.world_name()?;
        Ok(self.project()?.world_dir(&w).join(BREAKING_FILE))
    }

    /// What can be broken in the open world.
    pub fn breaking(&self) -> ApiResult<Breaking> {
        let path = self.breaking_path()?;
        match std::fs::read_to_string(&path) {
            Ok(t) => toml::from_str(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Breaking::default()),
            Err(e) => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
        }
    }

    /// Replace the open world's rules. A game that runs reads them when it
    /// starts.
    pub fn breaking_set(&mut self, b: &Breaking) -> ApiResult<()> {
        self.strengths(b)?;
        self.writable_project()?;
        let path = self.breaking_path()?;
        let text = toml::to_string(b).map_err(|e| ApiError::internal(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&path, text.as_bytes())
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))
    }

    /// Check rules and make them ready.
    pub fn strengths(&self, b: &Breaking) -> ApiResult<Strengths> {
        let list = self.materials().list();
        for (name, s) in &b.materials {
            let field = format!("materials.{name}");
            self.materials().resolve(&field, &name.as_str().into())?;
            if s.value().is_none() {
                return Err(ApiError::invalid(&field, "a strength is a number from 0 to 1000000, or \"never\"")
                    .with_hint("dirt is 1, wood 3, brick 4, concrete 6, rock 8; explosions have power 10"));
            }
        }
        for (i, k) in b.keep.iter().enumerate() {
            let (lo, hi) = (DVec3::from_array(k.min), DVec3::from_array(k.max));
            if !(lo.is_finite() && hi.is_finite() && lo.cmplt(hi).all()) {
                return Err(ApiError::invalid(format!("keep[{i}]"), "min must be below max on every axis"));
            }
        }
        for (name, c) in [("broken", &b.cues.broken), ("cracked", &b.cues.cracked), ("held", &b.cues.held)] {
            if !c.effect.is_empty() {
                self.effect_get(&c.effect)
                    .map_err(|e| e.with_field(format!("cues.{name}.effect")))?;
            }
            if !c.sound.is_empty() && !self.sound_exists(&c.sound) {
                return Err(ApiError::invalid(
                    format!("cues.{name}.sound"),
                    format!("there is no sound '{}'", c.sound),
                ));
            }
        }
        let mut by_id = vec![5.0; list.iter().map(|m| m.id as usize + 1).max().unwrap_or(0)];
        for m in &list {
            by_id[m.id as usize] = match b.materials.get(&m.name) {
                Some(s) => s.value().unwrap_or(5.0),
                None => usual_strength(m),
            };
        }
        Ok(Strengths {
            by_id,
            keep: b.keep.clone(),
        })
    }

    /// The strength of every material in the open world, for reports.
    pub fn strength_list(&self) -> ApiResult<BTreeMap<String, Strength>> {
        let s = self.strengths(&self.breaking()?)?;
        Ok(self
            .materials()
            .list()
            .into_iter()
            .filter(|m| !m.liquid)
            .map(|m| (m.name.clone(), Strength::of(s.of(m.id))))
            .collect())
    }

    fn hole(&self, b: &Blow, s: &Strengths) -> ApiResult<(Option<Hole>, Damage)> {
        if !b.at.is_finite() {
            return Err(ApiError::invalid("pos", "must be three finite numbers"));
        }
        if !(b.reach > 0.0 && b.reach <= MAX_REACH_M) {
            return Err(ApiError::invalid(
                "radius",
                format!("must be more than 0 and at most {MAX_REACH_M} m"),
            ));
        }
        if b.power.is_nan() || b.power < 0.0 {
            return Err(ApiError::invalid("power", "must be a number, 0 or more"));
        }
        let mut sampler = Sampler::new(self.world()?.source.clone(), 0);
        let liquids = self.liquids();
        let lo = ((b.at - b.reach) / VOXEL).floor().as_ivec3();
        let hi = ((b.at + b.reach) / VOXEL).floor().as_ivec3();
        let size = hi - lo + IVec3::ONE;
        let mut voxels = Vec::with_capacity((size.x * size.y * size.z) as usize);
        let (mut broken, mut held) = (BTreeMap::<u16, usize>::new(), BTreeMap::<u16, usize>::new());
        let mut places = BTreeMap::<String, usize>::new();
        let mut any: Option<(IVec3, IVec3)> = None;
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let v = IVec3::new(x, y, z);
                    let p = (v.as_dvec3() + DVec3::splat(0.5)) * VOXEL;
                    let d = p.distance(b.at);
                    // A ragged rim.
                    let rim = if d > b.reach || d < b.reach * 0.2 {
                        b.reach
                    } else {
                        b.reach * (1.0 - RAGGED * ragged(v, b.seed))
                    };
                    if d > rim {
                        voxels.push(0);
                        continue;
                    }
                    let m = sampler.voxel(v);
                    if !liquids.solid(m) {
                        voxels.push(0);
                        continue;
                    }
                    if let Some(k) = s.kept(p) {
                        *places.entry(k.name.clone()).or_default() += 1;
                        voxels.push(0);
                        continue;
                    }
                    let share = (b.power / s.of(m).max(1e-9)).min(1.0);
                    if share < LEAST || d > rim * share {
                        *held.entry(m).or_default() += 1;
                        voxels.push(0);
                        continue;
                    }
                    *broken.entry(m).or_default() += 1;
                    any = Some(any.map_or((v, v), |(a, c)| (a.min(v), c.max(v))));
                    voxels.push(m);
                }
            }
        }
        let label = |m: BTreeMap<u16, usize>| m.into_iter().map(|(m, n)| (self.materials().label(m), n));
        let mut held: BTreeMap<String, usize> = label(held).collect();
        held.extend(places);
        let damage = Damage {
            broken: label(broken).collect(),
            held,
            hole: any.map(|(a, c)| [(a.as_dvec3() * VOXEL).to_array(), ((c + IVec3::ONE).as_dvec3() * VOXEL).to_array()]),
            chunks: Vec::new(),
        };
        Ok((any.map(|_| Hole { lo, size, voxels }), damage))
    }

    /// What a blow would do to the world. Changes nothing.
    pub fn strike_preview(&self, b: &Blow, s: &Strengths) -> ApiResult<Damage> {
        Ok(self.hole(b, s)?.1)
    }

    /// Strike the world: breaks a hole (one journal entry) and gives the
    /// chunks that come out of it.
    pub fn strike_world(&mut self, b: &Blow, s: &Strengths) -> ApiResult<Damage> {
        let (hole, mut damage) = self.hole(b, s)?;
        let Some(h) = hole else { return Ok(damage) };
        let bad = || ApiError::internal("the hole is too large");
        let whole = VoxelModel::new(h.size, h.voxels).ok_or_else(bad)?;
        let (lo, out) = crate::fracture::crop(&whole, |_| true).ok_or_else(bad)?;
        let at = h.lo + lo;
        let taken = out.voxels().iter().map(|v| if *v != 0 { 0 } else { MODEL_KEEP }).collect();
        let erase = VoxelModel::new(out.size(), taken).ok_or_else(bad)?;
        let solid = out.voxels().iter().filter(|v| **v != 0).count();
        let (erase, _) = self.models.put(erase)?;
        self.commit_stored(
            AUTHOR,
            Some("broken"),
            vec![StoredOp::Stamp {
                model: erase,
                origin: at.to_array(),
                turns: 0,
                mirror: false,
                carve_air: true,
            }],
            1,
        )?;
        let want = b.chunks.min(MAX_CHUNKS).min(solid / (CRUMB * 2));
        if want == 0 {
            return Ok(damage);
        }
        let (hash, out) = self.models.put(out)?;
        let mut names = BTreeMap::<u16, usize>::new();
        for v in out.voxels().iter().filter(|v| **v != 0) {
            *names.entry(*v).or_default() += 1;
        }
        let most = names.iter().max_by_key(|(_, n)| **n).map_or(0, |(m, _)| *m);
        let mut cut = Cut {
            hit: (b.at / VOXEL).floor().as_ivec3() - at,
            // Lumps of all sizes, not only in the middle.
            reach: (b.reach / VOXEL) as i32 * 2,
            cells: (want + want / 2).min(crate::fracture::MAX_CELLS) as u8,
            seed: b.seed,
            style: Style::of(&self.materials().label(most)),
            keep: 0,
        };
        let known = crate::fracture::labels(&hash, &out, &cut);
        let (cells, labels) = &*known;
        for c in 0..cells.len() {
            let Some((lo, m)) = crate::fracture::crop(&out, |i| labels[i] as usize == c) else {
                continue;
            };
            let voxels = m.voxels();
            let n = voxels.iter().filter(|v| **v != 0).count();
            if n < CRUMB {
                continue;
            }
            cut.keep = 1 << c;
            damage.chunks.push(Chunk {
                model: piece_name(&format!("#{hash}"), &cut),
                middle: ((at + lo).as_dvec3() + m.size().as_dvec3() * 0.5) * VOXEL,
                material: voxels.iter().find(|v| **v != 0).copied().unwrap_or(most),
                voxels: n,
            });
        }
        // The biggest fly; the rest is dust.
        damage.chunks.sort_by_key(|c| std::cmp::Reverse(c.voxels));
        damage.chunks.truncate(want);
        Ok(damage)
    }
}

/// How far the rim of a hole goes in at most, a share of its reach.
const RAGGED: f64 = 0.18;

/// 0 to 1, much alike for places near each other.
fn ragged(v: IVec3, seed: u32) -> f64 {
    let at = |c: IVec3| {
        let mut h =
            seed ^ (c.x as u32).wrapping_mul(0x9e37_79b1) ^ (c.y as u32).wrapping_mul(0x85eb_ca77) ^ (c.z as u32).wrapping_mul(0xc2b2_ae3d);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        ((h ^ (h >> 15)) & 0xffff) as f64 / 65535.0
    };
    let c = IVec3::new(v.x >> 2, v.y >> 2, v.z >> 2);
    let f = (v - c * 4).as_dvec3() / 4.0;
    let mut sum = 0.0;
    for i in 0..8 {
        let o = IVec3::new(i & 1, i >> 1 & 1, i >> 2 & 1);
        let w = o.as_dvec3() * f + (IVec3::ONE - o).as_dvec3() * (DVec3::ONE - f);
        sum += at(c + o) * w.x * w.y * w.z;
    }
    sum
}
