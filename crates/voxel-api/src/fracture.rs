//! How things break into pieces, the same on every machine.
//!
//! A blow divides an object into cells: seeds are strewn in its voxels,
//! closer together near the blow, and every place belongs to its nearest
//! seed. A piece is some of the cells.
//!
//! A piece is named by how it came to be, `statue|<cut>|<cut>`, so a few
//! dozen letters are all that is sent to players: each machine makes the
//! same piece from the model it already has.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use voxel_gen::VoxelModel;

use crate::error::{ApiError, ApiResult};

/// Between a model's name and its cuts.
pub const CUT: char = '|';
/// Most cells of one cut (one bit each in the name).
pub const MAX_CELLS: usize = 64;
/// How often a piece may break again.
pub const MAX_CUTS: usize = 3;

/// How a material comes apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Lumps: stone, brick, pottery, ice.
    #[default]
    Stone,
    /// Splinters along the longest side: wood, bone, bamboo.
    Wood,
    /// Many small sharp pieces: glass, crystal.
    Glass,
}

impl Style {
    fn letter(self) -> char {
        match self {
            Style::Stone => 's',
            Style::Wood => 'w',
            Style::Glass => 'g',
        }
    }

    /// What a material of this name most likely breaks like.
    pub fn of(material: &str) -> Self {
        let has = |w: &[&str]| w.iter().any(|w| material.contains(w));
        if has(&["glass", "window", "crystal", "ice"]) {
            Style::Glass
        } else if has(&["wood", "bark", "plank", "bamboo", "oak", "timber", "log", "bone"]) {
            Style::Wood
        } else {
            Style::Stone
        }
    }
}

/// One blow to one model, and the cells a piece kept of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cut {
    /// Where it was hit, in voxels from the model's lowest corner.
    pub hit: IVec3,
    /// How far the blow reached, voxels: pieces are small within it.
    pub reach: i32,
    pub cells: u8,
    pub seed: u32,
    pub style: Style,
    /// The cells this piece has, a bit each.
    pub keep: u64,
}

impl Cut {
    fn word(&self) -> String {
        let h = self.hit;
        format!(
            "{},{},{};{};{};{:x};{}{:x}",
            h.x,
            h.y,
            h.z,
            self.reach,
            self.cells,
            self.seed,
            self.style.letter(),
            self.keep
        )
    }

    fn parse(s: &str) -> Option<Cut> {
        let f: Vec<&str> = s.split(';').collect();
        if f.len() != 5 || !s.is_ascii() {
            return None;
        }
        let hit: Vec<i32> = f[0].split(',').map(|v| v.parse().ok()).collect::<Option<_>>()?;
        let (style, keep) = f[4].split_at_checked(1)?;
        let cut = Cut {
            hit: IVec3::from_array(hit.try_into().ok()?),
            reach: f[1].parse().ok()?,
            cells: f[2].parse().ok()?,
            seed: u32::from_str_radix(f[3], 16).ok()?,
            style: match style {
                "s" => Style::Stone,
                "w" => Style::Wood,
                "g" => Style::Glass,
                _ => return None,
            },
            keep: u64::from_str_radix(keep, 16).ok()?,
        };
        let fits = |v: i32| (-4096..=4096).contains(&v);
        let ok =
            (1..=MAX_CELLS).contains(&(cut.cells as usize)) && (0..=4096).contains(&cut.reach) && cut.hit.to_array().into_iter().all(fits);
        ok.then_some(cut)
    }
}

/// The name of what `cut` leaves of the model `name`.
pub fn piece_name(name: &str, cut: &Cut) -> String {
    format!("{name}{CUT}{}", cut.word())
}

/// The whole model a piece came from, and its cuts in order. Any other
/// name has none.
pub fn parse_name(name: &str) -> Option<(&str, Vec<Cut>)> {
    let mut parts = name.split(CUT);
    let whole = parts.next()?;
    let cuts: Vec<Cut> = parts.map(Cut::parse).collect::<Option<_>>()?;
    (cuts.len() <= MAX_CUTS).then_some((whole, cuts))
}

/// The cells of a cut: every place belongs to the nearest seed.
#[derive(Clone, Debug)]
pub struct Cells {
    /// In voxels from the model's lowest corner.
    pub seeds: Vec<Vec3>,
    /// Distances count this many times along each axis (splinters are long
    /// where it is small).
    pub stretch: Vec3,
}

/// Splitmix64: the same numbers everywhere.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// 0 up to 1.
    fn part(&mut self) -> f32 {
        (self.roll() >> 48) as f32 / 65536.0
    }
}

impl Cells {
    pub fn of(cut: &Cut, m: &VoxelModel) -> Cells {
        let size = m.size();
        let voxels = m.voxels();
        // Shares of the dice for each solid voxel: whole numbers, so every
        // machine agrees.
        let near = (cut.reach as i64 * cut.reach as i64 / 4).max(4);
        let mut at = Vec::new();
        let mut sum = 0u64;
        let mut i = 0;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    if voxels[i] != 0 {
                        let d = (IVec3::new(x, y, z) - cut.hit).as_i64vec3().length_squared();
                        sum += (1u64 << 32) / (d + near) as u64 + 1;
                        at.push((sum, IVec3::new(x, y, z)));
                    }
                    i += 1;
                }
            }
        }
        let mut stretch = Vec3::ONE;
        if cut.style == Style::Wood {
            // The grain runs along the longest side.
            let long = (0..3).max_by_key(|i| (size[*i], *i == 1)).unwrap_or(1);
            stretch[long] = 0.25;
        }
        let mut dice = Dice(cut.seed as u64 ^ 0x5eed_c0de);
        let mut seeds: Vec<Vec3> = Vec::new();
        let mut tries = 0;
        while seeds.len() < cut.cells as usize && tries < cut.cells as usize * 8 && sum > 0 {
            tries += 1;
            let want = dice.roll() % sum;
            let v = at[at.partition_point(|a| a.0 <= want)].1;
            let p = v.as_vec3() + Vec3::new(dice.part(), dice.part(), dice.part());
            // Two seeds in one place would leave an empty cell.
            if seeds.iter().all(|s| ((*s - p) * stretch).length_squared() > 1.0) {
                seeds.push(p);
            }
        }
        if seeds.is_empty() {
            seeds.push(cut.hit.as_vec3());
        }
        Cells { seeds, stretch }
    }

    pub fn len(&self) -> usize {
        self.seeds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seeds.is_empty()
    }

    /// The cell a place (in voxels) is in.
    pub fn cell(&self, p: Vec3) -> usize {
        let mut best = (0, f32::MAX);
        for (i, s) in self.seeds.iter().enumerate() {
            let d = ((*s - p) * self.stretch).length_squared();
            if d < best.1 {
                best = (i, d);
            }
        }
        best.0
    }

    /// The cell of every voxel of a model (`u8::MAX` for air).
    pub fn label(&self, m: &VoxelModel) -> Vec<u8> {
        let size = m.size();
        let voxels = m.voxels();
        let mut out = vec![u8::MAX; voxels.len()];
        let mut i = 0;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    if voxels[i] != 0 {
                        out[i] = self.cell(IVec3::new(x, y, z).as_vec3() + Vec3::splat(0.5)) as u8;
                    }
                    i += 1;
                }
            }
        }
        out
    }
}

/// The cells of a cut and the cell of each voxel of the model it cuts.
pub type Labels = Arc<(Cells, Vec<u8>)>;

/// The last cuts' cells: all pieces of one blow share them.
static LABELS: Mutex<Vec<((String, Cut), Labels)>> = Mutex::new(Vec::new());
const LABELS_MAX: usize = 48;

/// The cells of a cut through the model with this hash.
pub fn labels(hash: &str, m: &VoxelModel, cut: &Cut) -> Labels {
    let key = (hash.to_string(), Cut { keep: 0, ..*cut });
    let shelf = || LABELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(l) = shelf().iter().find(|l| l.0 == key) {
        return l.1.clone();
    }
    let cells = Cells::of(cut, m);
    let voxels = cells.label(m);
    let l = Arc::new((cells, voxels));
    let mut all = shelf();
    if all.len() >= LABELS_MAX {
        all.remove(0);
    }
    all.push((key, l.clone()));
    l
}

/// A piece made from its name.
#[derive(Clone, Debug)]
pub struct Piece {
    pub hash: String,
    pub model: Arc<VoxelModel>,
}

/// The part of a model whose voxels `keep` says yes to, cropped, and its
/// lowest corner. None when nothing is left.
pub fn crop(m: &VoxelModel, keep: impl Fn(usize) -> bool) -> Option<(IVec3, VoxelModel)> {
    let size = m.size();
    let voxels = m.voxels();
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    let mut i = 0;
    for z in 0..size.z {
        for y in 0..size.y {
            for x in 0..size.x {
                if voxels[i] != 0 && keep(i) {
                    lo = lo.min(IVec3::new(x, y, z));
                    hi = hi.max(IVec3::new(x, y, z));
                }
                i += 1;
            }
        }
    }
    if lo.x > hi.x {
        return None;
    }
    let n = hi - lo + IVec3::ONE;
    let mut out = Vec::with_capacity((n.x * n.y * n.z) as usize);
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let i = (x + size.x * (y + size.y * z)) as usize;
                out.push(if keep(i) { voxels[i] } else { 0 });
            }
        }
    }
    Some((lo, VoxelModel::new(n, out)?))
}

/// Pieces made lately, by the hash of the whole model and the cuts.
type Shelf = Mutex<HashMap<(String, Vec<Cut>), Arc<Piece>>>;
static SHELF: LazyLock<Shelf> = LazyLock::new(Default::default);
const SHELF_MAX: usize = 1024;

/// What is left of a model after its cuts.
pub fn piece(hash: &str, whole: &Arc<VoxelModel>, cuts: &[Cut]) -> ApiResult<Arc<Piece>> {
    let key = (hash.to_string(), cuts.to_vec());
    let shelf = || SHELF.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = shelf().get(&key) {
        return Ok(p.clone());
    }
    let mut model = whole.clone();
    let mut from = hash.to_string();
    // The cut before may be known: pieces of one thing share it.
    if let Some((_, before)) = cuts.split_last()
        && !before.is_empty()
    {
        let p = piece(hash, whole, before)?;
        model = p.model.clone();
        from.clone_from(&p.hash);
    }
    if let Some(cut) = cuts.last() {
        let known = labels(&from, &model, cut);
        let labels = &known.1;
        let (_, left) = crop(&model, |i| labels[i] != u8::MAX && cut.keep >> labels[i] & 1 == 1)
            .ok_or_else(|| ApiError::invalid("model", "nothing is left of this piece"))?;
        model = Arc::new(left);
    }
    let p = Arc::new(Piece {
        // Named by how it was made: quicker than reading all its voxels.
        hash: crate::models::hash_bytes(cuts.iter().fold(hash.to_string(), |n, c| piece_name(&n, c)).as_bytes()),
        model,
    });
    let mut all = shelf();
    if all.len() >= SHELF_MAX {
        all.clear();
    }
    all.insert(key, p.clone());
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(n: IVec3) -> Arc<VoxelModel> {
        Arc::new(VoxelModel::new(n, vec![3; (n.x * n.y * n.z) as usize]).unwrap())
    }

    fn cut(keep: u64) -> Cut {
        Cut {
            hit: IVec3::new(0, 20, 8),
            reach: 6,
            cells: 12,
            seed: 77,
            style: Style::Stone,
            keep,
        }
    }

    #[test]
    fn names_say_the_cuts() {
        let n = piece_name(
            &piece_name("statue", &cut(5)),
            &Cut {
                style: Style::Wood,
                ..cut(1)
            },
        );
        let (whole, cuts) = parse_name(&n).unwrap();
        assert_eq!(whole, "statue");
        assert_eq!(
            cuts,
            vec![
                cut(5),
                Cut {
                    style: Style::Wood,
                    ..cut(1)
                }
            ]
        );
        assert_eq!(parse_name("barrel").unwrap(), ("barrel", vec![]));
        for bad in ["a|", "a|1,2;3;4;5;s1", "a|1,2,3;3;99;5;s1", "a|1,2,3;3;4;5;x1", "a|1,2,3;3;4;5;é1"] {
            assert!(parse_name(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_pieces_make_the_whole_again() {
        let m = block(IVec3::new(16, 40, 16));
        let all: usize = (0..12)
            .filter_map(|i| piece("x", &m, &[cut(1 << i)]).ok())
            .map(|p| p.model.voxels().iter().filter(|v| **v != 0).count())
            .sum();
        assert_eq!(all, 16 * 40 * 16);
        assert_eq!(piece("x", &m, &[cut(u64::MAX)]).unwrap().model.size(), m.size());
        assert!(piece("x", &m, &[cut(0)]).is_err());
    }

    #[test]
    fn small_pieces_near_the_blow() {
        let m = block(IVec3::new(16, 40, 16));
        let c = Cells::of(&cut(0), &m);
        let (mut near, mut far) = (Vec::new(), Vec::new());
        let labels = c.label(&m);
        for (i, s) in c.seeds.iter().enumerate() {
            let n = labels.iter().filter(|l| **l as usize == i).count();
            if s.distance(cut(0).hit.as_vec3()) < 9.0 {
                &mut near
            } else {
                &mut far
            }
            .push(n);
        }
        let mean = |v: &[usize]| v.iter().sum::<usize>() / v.len().max(1);
        assert!(near.len() >= 3 && !far.is_empty(), "{} near, {} far", near.len(), far.len());
        assert!(mean(&near) < mean(&far), "{} {}", mean(&near), mean(&far));
    }
}
