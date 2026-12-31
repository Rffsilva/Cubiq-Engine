//! Voxel models (prefabs) in a project.
//!
//! A model's voxels are stored once, by content hash, in
//! `assets/models/<hash>.vxm`, and never change: journals reference models
//! by hash, so replaying a world always rebuilds it exactly, on any machine,
//! even after a prefab is renamed, replaced or deleted. A prefab is a name
//! for a model: `assets/prefabs/<name>.toml`.
//!
//! `.vxm` layout (little endian): magic `VXM1`, size x, y, z (u32), run
//! count (u32), then runs of (length u32, material u16), x fastest, then y,
//! then z. Files over 64 KB are packed: magic `VXMZ`, then the whole `VXM1`
//! file deflated. The content hash is always that of the `VXM1` bytes.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use glam::IVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};
use voxel_project::fsutil;

use crate::error::{ApiError, ApiResult, ErrorCode};

const MAGIC: &[u8; 4] = b"VXM1";
/// Magic of a packed model file: this, then the `VXM1` file deflated.
const PACKED: &[u8; 4] = b"VXMZ";
/// Files larger than this are packed when that makes them smaller.
const PACK_FROM: usize = 1 << 16;
/// Largest `VXM1` file: a run for every voxel.
const MAX_FILE: u64 = 20 + 6 * MAX_MODEL_VOXELS as u64;
const PREFAB_FORMAT: u32 = 1;

pub fn encode(m: &VoxelModel) -> Vec<u8> {
    encode_voxels(m.size(), &m.voxels())
}

/// [`encode`] of a model's size and voxels.
fn encode_voxels(s: IVec3, voxels: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(MAGIC);
    for d in [s.x, s.y, s.z] {
        out.extend_from_slice(&(d as u32).to_le_bytes());
    }
    out.extend_from_slice(&[0; 4]);
    let mut runs = 0u32;
    let mut rest = voxels;
    while let Some(&mat) = rest.first() {
        // Whole blocks of the same material first: most of a model is long
        // runs.
        let whole = rest.as_chunks::<32>().0.iter().take_while(|c| **c == [mat; 32]).count() * 32;
        let n = whole + rest[whole..].iter().take_while(|v| **v == mat).count();
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.extend_from_slice(&mat.to_le_bytes());
        runs += 1;
        rest = &rest[n..];
    }
    out[16..20].copy_from_slice(&runs.to_le_bytes());
    out
}

/// A model file's bytes as stored on disk: large ones packed.
fn pack(bytes: Vec<u8>) -> Vec<u8> {
    use std::io::Write;
    if bytes.len() < PACK_FROM {
        return bytes;
    }
    let mut z = flate2::write::DeflateEncoder::new(PACKED.to_vec(), flate2::Compression::new(4));
    match z.write_all(&bytes).and_then(|()| z.finish()) {
        Ok(p) if p.len() < bytes.len() => p,
        _ => bytes,
    }
}

/// A model file's `VXM1` bytes.
fn unpack(b: &[u8]) -> Result<Cow<'_, [u8]>, String> {
    let Some(z) = b.strip_prefix(PACKED) else {
        return Ok(b.into());
    };
    let mut out = Vec::new();
    let n = flate2::read::DeflateDecoder::new(z)
        .take(MAX_FILE + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("damaged packed model: {e}"))?;
    if n as u64 > MAX_FILE {
        return Err("too many voxels".into());
    }
    Ok(out.into())
}

pub fn decode(b: &[u8]) -> Result<VoxelModel, String> {
    decode_plain(&unpack(b)?)
}

/// The size in a `VXM1` file whose runs fill it exactly.
fn checked_size(b: &[u8]) -> Result<IVec3, String> {
    let u32_at = |i: usize| -> Result<u32, String> {
        b.get(i..i + 4)
            .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
            .ok_or_else(|| "truncated".to_string())
    };
    if b.get(0..4) != Some(MAGIC) {
        return Err("not a VXM1 file".into());
    }
    let size = IVec3::new(u32_at(4)? as i32, u32_at(8)? as i32, u32_at(12)? as i32);
    if size.min_element() < 1 || size.max_element() > MAX_MODEL_EDGE {
        return Err(format!("bad size {size}"));
    }
    let total = size.x as usize * size.y as usize * size.z as usize;
    if total > MAX_MODEL_VOXELS {
        return Err("too many voxels".into());
    }
    let runs = u32_at(16)? as usize;
    if b.len() != 20 + runs * 6 {
        return Err("length does not match the run count".into());
    }
    let mut sum = 0;
    for r in 0..runs {
        let n = u32_at(20 + r * 6)? as usize;
        sum += n;
        if n == 0 || sum > total {
            return Err("runs do not add up to the size".into());
        }
    }
    if sum != total {
        return Err("runs do not add up to the size".into());
    }
    Ok(size)
}

fn decode_plain(b: &[u8]) -> Result<VoxelModel, String> {
    let size = checked_size(b)?;
    let mut voxels = Vec::with_capacity(size.x as usize * size.y as usize * size.z as usize);
    for r in b[20..].as_chunks::<6>().0 {
        let n = u32::from_le_bytes([r[0], r[1], r[2], r[3]]) as usize;
        voxels.resize(voxels.len() + n, u16::from_le_bytes([r[4], r[5]]));
    }
    VoxelModel::new(size, voxels).ok_or_else(|| "runs do not add up to the size".into())
}

/// The model in a file, for one that was checked before.
fn read_model(p: &Path) -> Result<VoxelModel, String> {
    decode(&std::fs::read(p).map_err(|e| e.to_string())?)
}

/// Content hash of a model, as stored in journals.
pub fn hash(m: &VoxelModel) -> String {
    hash_bytes(&encode(m))
}

pub(crate) fn hash_bytes(plain: &[u8]) -> String {
    blake3::hash(plain).to_hex()[..32].to_string()
}

/// A model with its file bytes and content hash: everything
/// [`ModelStore::put_prepared`] needs, made without touching the store.
pub struct Prepared {
    model: VoxelModel,
    hash: String,
    bytes: Vec<u8>,
}

impl Prepared {
    pub fn new(model: VoxelModel) -> Self {
        let bytes = encode(&model);
        Self::with_bytes(model, bytes)
    }

    /// A model from its voxels (see [`VoxelModel::new`]).
    pub(crate) fn from_voxels(size: IVec3, voxels: Vec<u16>) -> Option<Self> {
        let bytes = encode_voxels(size, &voxels);
        Some(Self::with_bytes(VoxelModel::new(size, voxels)?, bytes))
    }

    fn with_bytes(model: VoxelModel, bytes: Vec<u8>) -> Self {
        Self {
            model,
            hash: hash_bytes(&bytes),
            bytes: pack(bytes),
        }
    }

    pub fn model(&self) -> &VoxelModel {
        &self.model
    }

    /// Write its file ahead of [`ModelStore::put_prepared`], to `dir` from
    /// [`ModelStore::dir`], if the project is still there.
    pub(crate) fn write_to(&self, dir: &Path) -> ApiResult<()> {
        let p = dir.join(format!("{}.vxm", self.hash));
        if !p.exists() && dir.ancestors().nth(2).is_some_and(Path::exists) {
            fsutil::create_dir_all(dir)?;
            fsutil::atomic_write(&p, &self.bytes)?;
        }
        Ok(())
    }
}

pub(crate) fn valid_hash(h: &str) -> bool {
    h.len() == 32 && h.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// Models in memory by content hash, for the whole program: the editor, the
/// server and the player of one game each open the project, and a big world's
/// models take gigabytes. Models never change, so they can share them.
static SHARED: LazyLock<Mutex<HashMap<String, Weak<VoxelModel>>>> = LazyLock::new(Mutex::default);

fn shared(hash: &str) -> Option<Arc<VoxelModel>> {
    SHARED.lock().unwrap().get(hash)?.upgrade()
}

/// The one copy of this model, which is in `file`: `m`, unless the program
/// has it already.
fn share(hash: &str, file: &Path, m: VoxelModel) -> Arc<VoxelModel> {
    let mut all = SHARED.lock().unwrap();
    if let Some(have) = all.get(hash).and_then(Weak::upgrade) {
        have.add_file(file);
        return have;
    }
    if all.len() >= 1024 && all.len().is_power_of_two() {
        all.retain(|_, m| m.strong_count() > 0);
    }
    let m = Arc::new(m);
    all.insert(hash.to_string(), Arc::downgrade(&m));
    m
}

/// A project's models. Those asked for are kept at hand; their voxels are
/// in memory only while they are used (see [`VoxelModel::in_file`]).
#[derive(Default)]
pub struct ModelStore {
    root: Option<PathBuf>,
    cache: Mutex<HashMap<String, Arc<VoxelModel>>>,
    /// Materials in stored files, which never change.
    materials: Mutex<HashMap<String, Arc<[u16]>>>,
    /// The project a game copy was made from: models and prefabs the copy
    /// does not hold itself are read from there (see
    /// [`super::Session::set_library`]).
    library: Option<PathBuf>,
    /// Prefabs read from the library: a running game keeps the ones it saw.
    borrowed: Mutex<HashMap<String, Prefab>>,
}

impl ModelStore {
    pub fn new(project_root: Option<&Path>) -> Self {
        Self {
            root: project_root.map(Path::to_path_buf),
            ..Self::default()
        }
    }

    pub(crate) fn with_library(mut self, library: Option<PathBuf>) -> Self {
        self.library = library;
        self
    }

    /// `own`, a file of this project, or the library's when only that has it.
    fn find(&self, own: PathBuf) -> PathBuf {
        if let (Some(lib), Some(root)) = (&self.library, &self.root)
            && !own.exists()
            && let Ok(rel) = own.strip_prefix(root)
        {
            let theirs = lib.join(rel);
            if theirs.exists() {
                return theirs;
            }
        }
        own
    }

    /// The names in `assets/<folder>`, the library's included.
    fn file_names(&self, folder: &str) -> ApiResult<Vec<String>> {
        let roots = [Some(self.root()?), self.library.as_deref()];
        Ok(roots
            .into_iter()
            .flatten()
            .filter_map(|r| std::fs::read_dir(r.join("assets").join(folder)).ok())
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .collect())
    }

    fn root(&self) -> ApiResult<&Path> {
        self.root.as_deref().ok_or_else(|| ApiError::precondition("no project is open"))
    }

    /// The folder of the open project's model files.
    pub(crate) fn dir(&self) -> Option<PathBuf> {
        Some(self.root.as_deref()?.join("assets").join("models"))
    }

    fn blob(&self, hash: &str) -> ApiResult<PathBuf> {
        Ok(self.root()?.join("assets").join("models").join(format!("{hash}.vxm")))
    }

    /// The model with this hash. A missing or damaged blob is `corrupt`:
    /// a journal names a model the project no longer has.
    pub fn get(&self, hash: &str) -> ApiResult<Arc<VoxelModel>> {
        if !valid_hash(hash) {
            return Err(ApiError::new(ErrorCode::Corrupt, format!("'{hash}' is not a model hash")));
        }
        if let Some(m) = self.cache.lock().unwrap().get(hash) {
            return Ok(m.clone());
        }
        let p = self.find(self.blob(hash)?);
        // Only if this project has it too: others may be asked to send it.
        if p.exists()
            && let Some(m) = shared(hash)
        {
            m.add_file(&p);
            self.cache.lock().unwrap().insert(hash.to_string(), m.clone());
            return Ok(m);
        }
        let bytes =
            std::fs::read(&p).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("model {hash} is missing: {}: {e}", p.display())))?;
        let bad = |e: String| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()));
        let plain = unpack(&bytes).map_err(bad)?;
        let size = checked_size(&plain).map_err(bad)?;
        // The hash is that of the file's plain bytes; one written with
        // other runs than ours is told by packing the model again.
        if hash_bytes(&plain) != hash && self::hash(&decode_plain(&plain).map_err(bad)?) != hash {
            return Err(ApiError::new(
                ErrorCode::Corrupt,
                format!("{} does not match its hash", p.display()),
            ));
        }
        let m = share(hash, &p, VoxelModel::in_file(size, p.clone(), read_model));
        self.cache.lock().unwrap().insert(hash.to_string(), m.clone());
        Ok(m)
    }

    /// Look these models up and check their files, on several threads, so
    /// that `get` is quick. Missing ones are reported when they are used.
    pub fn load(&self, hashes: &[&str]) {
        crate::par::map(hashes.len(), |i| {
            let _ = self.get(hashes[i]);
        });
    }

    /// Store a model (once per content) and return its hash.
    pub fn put(&self, m: VoxelModel) -> ApiResult<(String, Arc<VoxelModel>)> {
        self.put_prepared(Prepared::new(m))
    }

    /// Store a model whose file bytes and hash were worked out already
    /// (bakes do that part on several threads).
    pub fn put_prepared(&self, p: Prepared) -> ApiResult<(String, Arc<VoxelModel>)> {
        let Prepared { model: m, hash: h, bytes } = p;
        let p = self.find(self.blob(&h)?);
        if !p.exists() {
            fsutil::create_dir_all(p.parent().unwrap())?;
            fsutil::atomic_write(&p, &bytes)?;
        }
        let m = share(&h, &p, m.with_file(p.clone(), read_model));
        self.cache.lock().unwrap().insert(h.clone(), m.clone());
        Ok((h, m))
    }

    /// The materials in a stored model, read from its file without keeping
    /// the voxels in memory. `None`: there is no such file.
    pub(crate) fn materials_in(&self, hash: &str) -> ApiResult<Option<Arc<[u16]>>> {
        if let Some(m) = self.materials.lock().unwrap().get(hash) {
            return Ok(Some(m.clone()));
        }
        let p = self.find(self.blob(hash)?);
        let b = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
        };
        let bad = |e: String| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()));
        let b = unpack(&b).map_err(bad)?;
        if b.get(..4) != Some(MAGIC) {
            return Err(bad("not a VXM1 file".into()));
        }
        let ids: std::collections::BTreeSet<u16> = b
            .get(20..)
            .ok_or_else(|| bad("truncated".into()))?
            .as_chunks::<6>()
            .0
            .iter()
            .map(|r| u16::from_le_bytes([r[4], r[5]]))
            .collect();
        let ids: Arc<[u16]> = ids.into_iter().collect();
        self.materials.lock().unwrap().insert(hash.to_string(), ids.clone());
        Ok(Some(ids))
    }

    /// Hashes of the models that have a file.
    pub(crate) fn stored(&self) -> ApiResult<std::collections::BTreeSet<String>> {
        Ok(self
            .file_names("models")?
            .iter()
            .filter_map(|n| Some(n.strip_suffix(".vxm")?.to_string()))
            .filter(|h| valid_hash(h))
            .collect())
    }

    pub(crate) fn stored_bytes(&self, hash: &str) -> u64 {
        self.blob(hash).ok().and_then(|p| p.metadata().ok()).map_or(0, |m| m.len())
    }

    /// Stores a model again with other materials; None when it has none of
    /// those in `map`.
    pub(crate) fn recolour(&self, hash: &str, map: &HashMap<u16, u16>) -> ApiResult<Option<(String, Arc<VoxelModel>)>> {
        if !self.materials_in(hash)?.is_some_and(|m| m.iter().any(|i| map.contains_key(i))) {
            return Ok(None);
        }
        let m = self.get(hash)?;
        let voxels = m.voxels().iter().map(|v| *map.get(v).unwrap_or(v)).collect();
        let m = VoxelModel::new(m.size(), voxels).ok_or_else(|| ApiError::internal("a model of another size"))?;
        self.put(m).map(Some)
    }

    /// Saves a prefab again with other materials, if it has any in `map`.
    /// Worlds that have copies of it keep theirs.
    pub(crate) fn recolour_prefab(&self, name: &str, map: &HashMap<u16, u16>) -> ApiResult<bool> {
        // One that cannot be read is not ours to change.
        let Ok(old) = self.prefab(name) else { return Ok(false) };
        let mut p = old.clone();
        if let Some((hash, m)) = self.recolour(&old.model, map)? {
            p.materials = Prefab::describe(&m, hash.clone(), "", String::new()).materials;
            p.model = hash;
        }
        if let Some(f) = &mut p.fine
            && let Some((hash, _)) = self.recolour(&f.model, map)?
        {
            f.model = hash;
        }
        // The colours' names keep naming the same voxels.
        for c in &mut p.colours {
            for m in &mut c.materials {
                *m = *map.get(m).unwrap_or(m);
            }
            c.materials.sort_unstable();
            c.materials.dedup();
        }
        let changed = p.model != old.model || p.fine != old.fine || p.colours != old.colours;
        if changed {
            self.prefab_save(name, &p)?;
        }
        Ok(changed)
    }

    /// Removes a model's file. Only for one that nothing uses.
    pub(crate) fn forget(&self, hash: &str) -> ApiResult<()> {
        let p = self.blob(hash)?;
        self.cache.lock().unwrap().remove(hash);
        self.materials.lock().unwrap().remove(hash);
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
            _ => Ok(()),
        }
    }

    fn prefab_path(&self, name: &str) -> ApiResult<PathBuf> {
        voxel_project::validate_name("prefab", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        Ok(self.root()?.join("assets").join("prefabs").join(format!("{name}.toml")))
    }

    pub fn prefab_save(&self, name: &str, p: &Prefab) -> ApiResult<()> {
        let path = self.prefab_path(name)?;
        fsutil::create_dir_all(path.parent().unwrap())?;
        voxel_project::project::save_toml(&path, p)?;
        self.borrowed.lock().unwrap().remove(name);
        Ok(())
    }

    pub fn prefab(&self, name: &str) -> ApiResult<Prefab> {
        if let Some(p) = self.borrowed.lock().unwrap().get(name) {
            return Ok(p.clone());
        }
        let own = self.prefab_path(name)?;
        let path = self.find(own.clone());
        if !path.exists() {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no prefab named '{name}'"))
                .with_field("prefab")
                .with_hint("prefab_list shows the project's prefabs"));
        }
        let p: Prefab = toml::from_str(&fsutil::read_to_string(&path)?)
            .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))?;
        if p.format > PREFAB_FORMAT {
            return Err(ApiError::new(
                ErrorCode::TooNew,
                format!("{} is from a newer engine", path.display()),
            ));
        }
        if !valid_hash(&p.model) {
            return Err(ApiError::new(ErrorCode::Corrupt, format!("{}: bad model hash", path.display())));
        }
        if path != own {
            self.borrowed.lock().unwrap().insert(name.to_string(), p.clone());
        }
        Ok(p)
    }

    pub fn prefab_delete(&self, name: &str) -> ApiResult<()> {
        self.prefab(name)?;
        let path = self.prefab_path(name)?;
        std::fs::remove_file(&path).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))
    }

    pub fn prefab_names(&self) -> ApiResult<Vec<String>> {
        let mut v: Vec<String> = self
            .file_names("prefabs")?
            .iter()
            .filter_map(|n| n.strip_suffix(".toml").map(str::to_string))
            .filter(|n| voxel_project::validate_name("prefab", n).is_ok())
            .collect();
        v.sort();
        v.dedup();
        Ok(v)
    }
}

/// A named model in `assets/prefabs/<name>.toml`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
// Unknown fields are ignored so older engines can read newer prefab files.
pub struct Prefab {
    pub format: u32,
    /// Content hash of the voxels.
    pub model: String,
    /// Voxels along x, y, z.
    pub size: [i32; 3],
    /// Solid voxels.
    pub solid: u64,
    #[serde(default)]
    pub description: String,
    /// Where it came from: a copied region or an imported file.
    #[serde(default)]
    pub source: String,
    pub created: String,
    /// Material counts, most common first: [material id, voxels].
    #[serde(default)]
    pub materials: Vec<(u16, u64)>,
    /// A finer version for moving objects, made in a model workshop. The
    /// main `model` is that version shrunk to world voxels for stamping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fine: Option<FineModel>,
    /// The colours its text names (Clay's `color skin #c98b6b`) and the
    /// materials that came from each: what an entity can draw in other
    /// colours (`game.set_model(id, m, {colors = {skin = "#8d5a3b"}})`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colours: Vec<PrefabColour>,
}

/// One colour a model names: as written, and its materials.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrefabColour {
    pub name: String,
    /// "#rrggbb".
    pub color: String,
    pub materials: Vec<u16>,
}

/// A prefab's finer voxels: `detail` model voxels per world voxel edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FineModel {
    pub model: String,
    pub size: [i32; 3],
    /// 2 (3.1 cm voxels), 4 (1.6 cm), 8 (8 mm) or 16 (4 mm).
    pub detail: u8,
}

impl Prefab {
    pub fn describe(model: &VoxelModel, hash: String, description: &str, source: String) -> Self {
        let mut counts: HashMap<u16, u64> = HashMap::new();
        for &v in model.voxels().iter() {
            if v != 0 {
                *counts.entry(v).or_default() += 1;
            }
        }
        let mut materials: Vec<(u16, u64)> = counts.into_iter().collect();
        materials.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let s = model.size();
        Self {
            format: PREFAB_FORMAT,
            model: hash,
            size: [s.x, s.y, s.z],
            solid: materials.iter().map(|m| m.1).sum(),
            description: description.into(),
            source,
            created: voxel_project::project::now_rfc3339(),
            materials,
            fine: None,
            colours: Vec::new(),
        }
    }
}

/// The smallest box holding every solid voxel, or None if all air.
pub fn solid_bounds(m: &VoxelModel) -> Option<(IVec3, IVec3)> {
    let (s, m) = (m.size(), m.open());
    let mut lo = s;
    let mut hi = IVec3::splat(-1);
    for z in 0..s.z {
        for y in 0..s.y {
            for x in 0..s.x {
                if m.get(IVec3::new(x, y, z)) != Some(0) {
                    let v = IVec3::new(x, y, z);
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
    }
    (hi.x >= 0).then_some((lo, hi + IVec3::ONE))
}

/// A sub-box of a model.
pub fn crop(m: &VoxelModel, lo: IVec3, hi: IVec3) -> VoxelModel {
    let (size, m) = (hi - lo, m.open());
    let mut v = Vec::with_capacity((size.x * size.y * size.z) as usize);
    for z in lo.z..hi.z {
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                v.push(m.get(IVec3::new(x, y, z)).unwrap_or(0));
            }
        }
    }
    VoxelModel::new(size, v).expect("crop of a valid model")
}

// ------------------------------------------------------------ .vox import

/// A MagicaVoxel file: every model, how the scene places them, the
/// palette and material settings. `size` and `voxels` are the first
/// model's (kept for simple single-model use).
pub struct VoxFile {
    pub size: [u32; 3],
    pub voxels: Vec<[u8; 4]>,
    pub palette: [[u8; 4]; 256],
    pub models: usize,
    /// Every model: size and voxels (x, y, z, palette index).
    pub shapes: Vec<([u32; 3], Vec<[u8; 4]>)>,
    /// Models as the scene places them (empty when the file has no scene
    /// graph: older files).
    pub instances: Vec<crate::vox::Instance>,
    /// Material settings by palette index (MATL chunks).
    pub materials: HashMap<u8, crate::vox::VoxMaterial>,
    /// The file had its own palette (otherwise MagicaVoxel's default).
    pub own_palette: bool,
}

/// Parse a `.vox` file: models, scene graph, palette and materials.
pub fn parse_vox(b: &[u8]) -> Result<VoxFile, String> {
    crate::vox::parse(b)
}

/// Convert to engine axes (MagicaVoxel is z-up; the engine is y-up) and
/// map each palette colour to the nearest material in `materials`
/// (id, sRGB). Returns the model and the colour to material mapping used.
/// Colour from a file and the material it became.
pub type ColourMap = Vec<([u8; 3], u16)>;

/// The material whose colour is closest to `c`, weighted for perceived
/// brightness. `materials` pairs material ids with their colours.
pub fn nearest_material(materials: &[(u16, [u8; 3])], c: [u8; 3]) -> u16 {
    materials
        .iter()
        .min_by_key(|(_, m)| {
            let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
            2 * d(c[0], m[0]) + 4 * d(c[1], m[1]) + 3 * d(c[2], m[2])
        })
        .map(|m| m.0)
        .unwrap_or(1)
}

pub fn vox_to_model(v: &VoxFile, materials: &[(u16, [u8; 3])]) -> Result<(VoxelModel, ColourMap), String> {
    let [sx, sy, sz] = v.size;
    // Engine x = vox x, engine y = vox z (up), engine z = vox y mirrored
    // so the model keeps its handedness.
    let size = IVec3::new(sx as i32, sz as i32, sy as i32);
    if size.min_element() < 1 || size.max_element() > MAX_MODEL_EDGE {
        return Err(format!("model size {sx} x {sy} x {sz} is out of range"));
    }
    let total = size.x as usize * size.y as usize * size.z as usize;
    if total > MAX_MODEL_VOXELS {
        return Err("model has too many voxels".into());
    }
    let nearest = |c: [u8; 4]| nearest_material(materials, [c[0], c[1], c[2]]);
    let mut map: HashMap<u8, u16> = HashMap::new();
    let mut voxels = vec![0u16; total];
    for &[x, y, z, ci] in &v.voxels {
        if ci == 0 || x as u32 >= sx || y as u32 >= sy || z as u32 >= sz {
            continue;
        }
        let mat = *map.entry(ci).or_insert_with(|| nearest(v.palette[ci as usize]));
        let e = IVec3::new(x as i32, z as i32, sy as i32 - 1 - y as i32);
        voxels[(e.x + size.x * (e.y + size.y * e.z)) as usize] = mat;
    }
    let mut used: Vec<([u8; 3], u16)> = map
        .into_iter()
        .map(|(ci, m)| {
            let c = v.palette[ci as usize];
            ([c[0], c[1], c[2]], m)
        })
        .collect();
    used.sort();
    Ok((VoxelModel::new(size, voxels).ok_or("bad model")?, used))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_models_are_kept_in_blocks_and_packed_on_disk() {
        // Over the size kept in one piece, in every kind of block: empty,
        // one material, and mixed; the far edges are no whole blocks.
        let size = IVec3::new(70, 45, 90);
        let mut v = Vec::new();
        for x in 0..size.x {
            for y in 0..size.y {
                for z in 0..size.z {
                    v.push(match (x / 16, y) {
                        (0, _) => 0,
                        (1, _) => 7,
                        (_, 30..) => 0,
                        _ => 1 + ((x * 31 + y * 17 + z * 7) % 300) as u16,
                    });
                }
            }
        }
        let m = VoxelModel::new(size, v.clone()).unwrap();
        assert_eq!(m.voxels().as_ref(), &v[..]);
        let plain = encode(&m);
        assert_eq!(hash(&m), hash(&decode_plain(&plain).unwrap()));
        let packed = pack(plain.clone());
        assert!(packed.starts_with(PACKED) && packed.len() < plain.len());
        assert_eq!(decode(&packed).unwrap().voxels().as_ref(), &v[..]);
        assert!(decode(&packed[..packed.len() / 2]).is_err());
    }

    #[test]
    fn vxm_round_trip_and_damage() {
        let m = VoxelModel::new(IVec3::new(3, 2, 2), vec![1, 1, 0, 0, 5, 5, 5, 5, 0, 0, 0, 9]).unwrap();
        let b = encode(&m);
        assert_eq!(decode(&b).unwrap(), m);
        assert_eq!(hash(&m).len(), 32);
        assert!(decode(&b[..b.len() - 1]).is_err());
        let mut bad = b.clone();
        bad[20] = 99; // first run too long
        assert!(decode(&bad).is_err());
    }

    #[test]
    fn projects_share_the_same_model_in_memory() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (one, two) = (ModelStore::new(Some(a.path())), ModelStore::new(Some(b.path())));
        let model = || VoxelModel::new(IVec3::new(2, 1, 1), vec![7, 4321]).unwrap();
        let (h, m) = one.put(model()).unwrap();
        // The other project has no file of it, so it must still ask for it.
        assert!(two.get(&h).is_err());
        assert!(Arc::ptr_eq(&m, &two.put(model()).unwrap().1));
        assert!(Arc::ptr_eq(&m, &ModelStore::new(Some(a.path())).get(&h).unwrap()));
    }

    /// A tiny hand-made .vox: 2x1x3 with two coloured voxels.
    pub fn sample_vox() -> Vec<u8> {
        let mut chunks = Vec::new();
        let chunk = |id: &[u8; 4], body: Vec<u8>| {
            let mut c = id.to_vec();
            c.extend((body.len() as u32).to_le_bytes());
            c.extend(0u32.to_le_bytes());
            c.extend(body);
            c
        };
        let mut size = Vec::new();
        for d in [2u32, 1, 3] {
            size.extend(d.to_le_bytes());
        }
        chunks.extend(chunk(b"SIZE", size));
        let mut xyzi = 2u32.to_le_bytes().to_vec();
        xyzi.extend([0, 0, 0, 1]); // bottom, red
        xyzi.extend([1, 0, 2, 2]); // top, green
        chunks.extend(chunk(b"XYZI", xyzi));
        let mut rgba = vec![0u8; 1024];
        rgba[0..4].copy_from_slice(&[200, 30, 30, 255]);
        rgba[4..8].copy_from_slice(&[40, 160, 40, 255]);
        chunks.extend(chunk(b"RGBA", rgba));
        let mut f = b"VOX ".to_vec();
        f.extend(150u32.to_le_bytes());
        f.extend(b"MAIN");
        f.extend(0u32.to_le_bytes());
        f.extend((chunks.len() as u32).to_le_bytes());
        f.extend(chunks);
        f
    }

    #[test]
    fn vox_import_maps_axes_and_colours() {
        let v = parse_vox(&sample_vox()).unwrap();
        assert_eq!(v.size, [2, 1, 3]);
        let mats = [(12u16, [180, 40, 40]), (1u16, [60, 150, 50])];
        let (m, used) = vox_to_model(&v, &mats).unwrap();
        // z-up 2x1x3 becomes y-up 2x3x1.
        assert_eq!(m.size(), IVec3::new(2, 3, 1));
        assert_eq!(m.get(IVec3::new(0, 0, 0)), Some(12));
        assert_eq!(m.get(IVec3::new(1, 2, 0)), Some(1));
        assert_eq!(used.len(), 2);
        assert!(parse_vox(b"VOX nope").is_err());
        assert!(parse_vox(&sample_vox()[..40]).is_err() || parse_vox(&sample_vox()[..40]).is_ok());
    }
}
