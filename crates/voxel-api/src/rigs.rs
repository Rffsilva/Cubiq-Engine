//! Rigs for animation: `assets/rigs/<name>.toml` in the project (crate
//! voxel-anim describes them). A rig's parts are prefabs; the built-in
//! "player" rig uses built-in models named `@player_<part>`. A project
//! file of the same name replaces a built-in rig.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use glam::{DQuat, DVec3, IVec3};
use schemars::JsonSchema;
use serde::Serialize;
use voxel_anim::{Clip, LocalPose, Rig};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};
use voxel_sim::drawn::Drawn;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::models;
use crate::session::Session;

/// Rigs a game plays by name: the rig as saved and as it is played.
pub(crate) type SwimCache = std::sync::Mutex<HashMap<String, (Arc<Rig>, Arc<Rig>)>>;

/// By rig, body and parts: what it was made of, and the rig.
pub(crate) type DressedCache = Mutex<HashMap<(String, Option<String>, BTreeMap<String, String>), (Vec<Arc<Rig>>, Arc<Rig>)>>;

/// Largest rig file. Clips made from recordings carry many keys.
pub const MAX_RIG_BYTES: usize = 8 * 1024 * 1024;
/// Most rigs a project may hold.
pub const MAX_RIGS: usize = 200;

/// How old a rig file must be before it is kept in memory: past the coarsest
/// file clock (2 s on FAT), so a second write is never missed.
const SETTLED: Duration = Duration::from_secs(2);

/// Rig files already read, by path, with the change time and length they had.
/// A file written a moment ago is kept only for [`FRESH_KEEP`] after it
/// was read (it may still change within the clock's step).
pub(crate) type RigCache = Mutex<HashMap<PathBuf, ((SystemTime, u64), Arc<Rig>, Option<std::time::Instant>)>>;

/// How long a rig read from a file written a moment ago is used before it
/// is read again: long enough for every figure of a tick and a frame to
/// share one read, short enough to see a second write.
const FRESH_KEEP: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RigInfo {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Part names, parents first.
    pub parts: Vec<String>,
    pub clips: Vec<String>,
    /// Comes with the engine (no file in the project).
    pub builtin: bool,
}

impl RigInfo {
    fn of(name: &str, rig: &Rig, builtin: bool) -> Self {
        Self {
            name: name.into(),
            description: rig.description.clone(),
            parts: rig.parts.iter().map(|p| p.name.clone()).collect(),
            clips: rig.clips.keys().cloned().collect(),
            builtin,
        }
    }
}

/// Built-in part models by name: (hash, model, voxel size in metres).
type Builtins = HashMap<String, (String, Arc<VoxelModel>, f64)>;

fn builtins() -> &'static Builtins {
    static B: OnceLock<Builtins> = OnceLock::new();
    B.get_or_init(|| {
        let vs = VOXEL / voxel_anim::builtin::BUILTIN_DETAIL as f64;
        voxel_anim::builtin_models()
            .into_iter()
            .filter_map(|(name, size, voxels)| {
                let m = VoxelModel::new(size, voxels)?;
                Some((name, (models::hash(&m), Arc::new(m), vs)))
            })
            .collect()
    })
}

/// A built-in part model (`@player_torso`): hash, voxels, voxel size.
pub fn builtin_object(name: &str) -> ApiResult<(String, Arc<VoxelModel>, f64)> {
    builtins()
        .get(name)
        .cloned()
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("there is no built-in model '{name}'")))
}

fn rig_problem(name: &str, problems: &[String]) -> ApiError {
    ApiError::invalid("rig", format!("rig '{name}' has problems: {}", problems.join("; ")))
        .with_hint("rig_get shows a working rig ('player') to copy from")
}

impl Session {
    pub(crate) fn rigs_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("rigs"))
    }

    /// The project's rigs and the built-in ones, sorted by name.
    pub fn rig_list(&self) -> ApiResult<Vec<RigInfo>> {
        let mut out: Vec<RigInfo> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.rigs_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".toml")) else {
                    continue;
                };
                if voxel_project::validate_name("rig", name).is_err() {
                    continue;
                }
                if let Ok(rig) = self.rig_get(name) {
                    out.push(RigInfo::of(name, &rig, false));
                }
            }
        }
        for name in voxel_anim::builtin_rig_names() {
            if !out.iter().any(|r| r.name == name)
                && let Some(rig) = voxel_anim::builtin_rig(name)
            {
                out.push(RigInfo::of(name, &rig, true));
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// A rig by name: the project's file, else a built-in rig.
    pub fn rig_get(&self, name: &str) -> ApiResult<Rig> {
        self.rig_shared(name).map(|r| (*r).clone())
    }

    /// [`Self::rig_get`] without a copy. The project's file is read again
    /// only after it changed: a rig with many clips takes tens of
    /// milliseconds to read, too long for a game that looks it up in a tick.
    pub fn rig_shared(&self, name: &str) -> ApiResult<Arc<Rig>> {
        voxel_project::validate_name("rig", name)?;
        let p = self.rigs_dir()?.join(format!("{name}.toml"));
        let io = |e: std::io::Error| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()));
        let stamp = match std::fs::metadata(&p) {
            Ok(m) => (m.modified().map_err(io)?, m.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return voxel_anim::builtin_rig(name).map(Arc::new).ok_or_else(|| {
                    ApiError::new(ErrorCode::NotFound, format!("there is no rig '{name}'")).with_hint("rig_list shows the rigs")
                });
            }
            Err(e) => return Err(io(e)),
        };
        if let Some((seen, rig, fresh)) = self.rigs.lock().expect("rig cache").get(&p)
            && *seen == stamp
            && fresh.is_none_or(|t| t.elapsed() < FRESH_KEEP)
        {
            return Ok(rig.clone());
        }
        let text = std::fs::read_to_string(&p).map_err(io)?;
        let rig = Arc::new(voxel_anim::parse(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))?);
        // A file written a moment ago can change again within the clock's
        // step, so it is kept only a moment (dev team issue #143: a freshly
        // built rig was read again for every figure).
        let fresh = (!stamp.0.elapsed().is_ok_and(|age| age > SETTLED)).then(std::time::Instant::now);
        self.rigs.lock().expect("rig cache").insert(p, (stamp, rig.clone(), fresh));
        Ok(rig)
    }

    /// The smooth person or Clay model a rig names, ready to be posed; none
    /// if it names none.
    pub fn rig_person(&self, rig: &Rig) -> ApiResult<Option<crate::people::Moved>> {
        let Some(name) = &rig.smooth else { return Ok(None) };
        let bad = |n: &str, e: String| ApiError::invalid("smooth", format!("{n}: {e}"));
        let mut body = self.smooth_source(name)?.get(rig).map_err(|e| bad(name, e))?;
        if !rig.layers.is_empty() {
            let mut faces = Vec::new();
            for l in &rig.layers {
                let face = self.smooth_source(&l.smooth)?.get(rig).map_err(|e| bad(&l.smooth, e))?;
                faces.push((face, l.parts.as_slice()));
            }
            body = body.wearing(&faces, rig).map_err(|e| bad(name, e))?;
        }
        Ok(Some(body))
    }

    /// A rig as a game plays it: a person saved without swimming has the
    /// built-in person's.
    fn rig_swimming(&self, name: &str) -> ApiResult<Arc<Rig>> {
        let own = self.rig_shared(name)?;
        let mut kept = self.swimmers.lock().expect("rig cache");
        if let Some((from, rig)) = kept.get(name)
            && Arc::ptr_eq(from, &own)
        {
            return Ok(rig.clone());
        }
        let mut lent = (*own).clone();
        let rig = if voxel_anim::human::lend_swimming(&mut lent) {
            Arc::new(lent)
        } else {
            own.clone()
        };
        if kept.len() > 256 {
            kept.clear();
        }
        kept.insert(name.to_string(), (own, rig.clone()));
        Ok(rig)
    }

    /// A rig with the body and the face `drawn` gives it; its joints, clips
    /// and part numbers stay.
    pub fn rig_drawn(&self, name: &str, drawn: Option<&Drawn>) -> ApiResult<Arc<Rig>> {
        let base = self.rig_swimming(name)?;
        let Some(d) = drawn.filter(|d| d.model.is_some() || !d.parts.is_empty()) else {
            return Ok(base);
        };
        let body = d.model.as_ref().map(|m| self.rig_shared(m)).transpose()?;
        let parts = d.parts.iter().map(|(p, r)| Ok((p.clone(), self.rig_shared(r)?)));
        let parts: Vec<(String, Arc<Rig>)> = parts.collect::<ApiResult<_>>()?;
        let from: Vec<Arc<Rig>> = [&base]
            .into_iter()
            .chain(&body)
            .chain(parts.iter().map(|p| &p.1))
            .cloned()
            .collect();
        let key = (name.to_string(), d.model.clone(), d.parts.clone());
        let mut kept = self.dressed.lock().expect("rig cache");
        if let Some((was, rig)) = kept.get(&key)
            && was.len() == from.len()
            && was.iter().zip(&from).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
        {
            return Ok(rig.clone());
        }
        let parts: Vec<(String, &Rig)> = parts.iter().map(|(p, r)| (p.clone(), &**r)).collect();
        let what = d
            .model
            .iter()
            .chain(d.parts.values())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let rig = base
            .drawn_as(body.as_deref(), &parts)
            .map_err(|e| ApiError::invalid("model", format!("rig '{name}' cannot be drawn as {what}: {e}")))?;
        let rig = Arc::new(rig);
        if kept.len() > 256 {
            kept.clear();
        }
        kept.insert(key, (from, rig.clone()));
        Ok(rig)
    }

    /// Everything wrong with a rig, including part models that do not
    /// exist.
    pub fn rig_problems(&self, rig: &Rig) -> Vec<String> {
        let mut out = rig.check();
        for p in &rig.parts {
            if let Err(e) = self.prefab_object(&p.model) {
                out.push(format!("part '{}': {}", p.name, e.message));
            }
        }
        if let Some(Err(e)) = rig.smooth.as_ref().map(|n| self.smooth_source(n)) {
            out.push(format!("smooth: {}", e.message));
        }
        out
    }

    /// Create or replace a rig. Refused with a list of problems if it
    /// would not work.
    pub fn rig_save(&self, name: &str, rig: &Rig) -> ApiResult<RigInfo> {
        self.writable_root()?;
        voxel_project::validate_name("rig", name)?;
        let problems = self.rig_problems(rig);
        if !problems.is_empty() {
            return Err(rig_problem(name, &problems));
        }
        let mut tidy = rig.clone();
        tidy.tidy();
        let rig = &tidy;
        let text = voxel_anim::to_text(rig).map_err(|e| ApiError::new(ErrorCode::Internal, e))?;
        if text.len() > MAX_RIG_BYTES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a rig file is at most {} KB", MAX_RIG_BYTES / 1024),
            ));
        }
        let dir = self.rigs_dir()?;
        let p = dir.join(format!("{name}.toml"));
        if !p.exists() && self.rig_list()?.iter().filter(|r| !r.builtin).count() >= MAX_RIGS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_RIGS} rigs"),
            ));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        self.rigs.lock().expect("rig cache").remove(&p);
        Ok(RigInfo::of(name, rig, false))
    }

    /// Add or replace one clip of a rig (a built-in rig is copied into
    /// the project first).
    pub fn clip_save(&self, rig_name: &str, clip_name: &str, clip: &Clip) -> ApiResult<RigInfo> {
        voxel_project::validate_name("clip", clip_name)?;
        let mut rig = self.rig_get(rig_name)?;
        rig.clips.insert(clip_name.to_string(), clip.clone());
        self.rig_save(rig_name, &rig)
    }

    /// Delete a project rig file (a built-in rig of that name comes back).
    pub fn rig_delete(&mut self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("rig", name)?;
        let p = self.rigs_dir()?.join(format!("{name}.toml"));
        std::fs::remove_file(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ApiError::new(ErrorCode::NotFound, format!("the project has no rig file '{name}'")),
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })?;
        self.clay_release(name)
    }

    /// The rig in one pose as a single model (for pictures and checks):
    /// the parts' voxels resampled into one grid at the finest part voxel
    /// size. Returns the model, its voxel size, and the position of the
    /// entity origin (feet) in model voxels.
    pub fn rig_pose_model(&self, rig: &Rig, local: &LocalPose) -> ApiResult<(VoxelModel, f64, DVec3)> {
        let mut parts = Vec::with_capacity(rig.parts.len());
        for p in &rig.parts {
            let (_, m, vs) = self.prefab_object(&p.model).map_err(|e| e.with_field("rig"))?;
            parts.push((m, vs));
        }
        pose_model(rig, local, &parts)
    }

    /// [`Session::rig_pose_model`] with the models it carries, as
    /// `game.attach` puts them.
    pub fn rig_pose_carrying(&self, rig: &Rig, local: &LocalPose, carry: &[voxel_sim::Attachment]) -> ApiResult<(VoxelModel, f64, DVec3)> {
        let mut parts = Vec::with_capacity(rig.parts.len() + carry.len());
        for (p, at) in rig.parts.iter().zip(rig.pose(local)) {
            let (_, m, vs) = self.prefab_object(&p.model).map_err(|e| e.with_field("rig"))?;
            parts.push((m, vs, at.centre, at.rot));
        }
        let placed = rig.place(local, DVec3::ZERO, 0.0);
        for a in carry {
            let i = rig.part_index(&a.part).ok_or_else(|| {
                let have: Vec<&str> = rig.parts.iter().map(|p| p.name.as_str()).collect();
                ApiError::invalid("carry", format!("the rig has no part '{}' (it has: {})", a.part, have.join(", ")))
            })?;
            if a.offset.iter().chain(&a.turn).flatten().any(|v| !v.is_finite()) || !(0.05..=10.0).contains(&a.scale.unwrap_or(1.0)) {
                return Err(ApiError::invalid("carry", "scale is 0.05 to 10, offset and turn are numbers"));
            }
            let (_, m, vs) = self.prefab_object(&a.model).map_err(|e| e.with_field("carry"))?;
            let (at, rot) = rig.hold(&placed, i, DVec3::from_array(a.offset.unwrap_or([0.0; 3])));
            let (centre, rot, scale) = a.place(at, rot, DVec3::ZERO, 1.0);
            parts.push((m, vs * scale, centre, rot));
        }
        one_model(&parts)
    }
}

/// A rig posed into one model from its part models (voxels and voxel
/// size, in the rig's part order): see [`Session::rig_pose_model`].
pub fn pose_model(rig: &Rig, local: &LocalPose, parts: &[(Arc<VoxelModel>, f64)]) -> ApiResult<(VoxelModel, f64, DVec3)> {
    let placed: Vec<_> = parts
        .iter()
        .zip(rig.pose(local))
        .map(|((m, vs), p)| (m.clone(), *vs, p.centre, p.rot))
        .collect();
    one_model(&placed)
}

/// Models (with voxel size, centre and turn) resampled into one grid.
fn one_model(parts: &[(Arc<VoxelModel>, f64, DVec3, DQuat)]) -> ApiResult<(VoxelModel, f64, DVec3)> {
    {
        let Some(v) = parts.iter().map(|p| p.1).reduce(f64::min) else {
            return Err(ApiError::invalid("rig", "the rig has no parts"));
        };
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for (m, vs, centre, rot) in parts {
            let e = m.size().as_dvec3() * *vs * 0.5;
            for i in 0..8 {
                let c = DVec3::new(
                    if i & 1 == 0 { -e.x } else { e.x },
                    if i & 2 == 0 { -e.y } else { e.y },
                    if i & 4 == 0 { -e.z } else { e.z },
                );
                let w = *centre + *rot * c;
                lo = lo.min(w);
                hi = hi.max(w);
            }
        }
        lo = lo.min(DVec3::ZERO);
        // A big one is shown in the finest voxels that fit.
        let mut v = v;
        let size = loop {
            let size = ((hi - lo) / v).ceil().max(DVec3::ONE);
            if size.max_element() <= MAX_MODEL_EDGE as f64 && size.element_product() <= MAX_MODEL_VOXELS as f64 {
                break size.as_ivec3();
            }
            if !v.is_finite() || v > 1e3 {
                return Err(ApiError::new(
                    ErrorCode::LimitExceeded,
                    "the posed rig is too large to show as one model",
                ));
            }
            v *= 1.25;
        };
        let mut voxels = vec![0u16; (size.x * size.y * size.z) as usize];
        for (m, vs, centre, rot) in parts {
            let ms = m.size();
            // Unpacked once: a model stored in bricks unpacks whole on
            // every call.
            let cells = m.voxels();
            let e = ms.as_dvec3() * *vs * 0.5;
            let inv = rot.inverse();
            let r = e.length();
            let a = (((*centre - r - lo) / v).floor().as_ivec3()).max(IVec3::ZERO);
            let b = (((*centre + r - lo) / v).ceil().as_ivec3()).min(size);
            for z in a.z..b.z {
                for y in a.y..b.y {
                    for x in a.x..b.x {
                        let w = lo + (IVec3::new(x, y, z).as_dvec3() + 0.5) * v;
                        let l = (inv * (w - *centre) + e) / *vs;
                        let c = l.floor().as_ivec3();
                        if c.min_element() < 0 || c.x >= ms.x || c.y >= ms.y || c.z >= ms.z {
                            continue;
                        }
                        let mat = cells[(c.x + ms.x * (c.y + ms.y * c.z)) as usize];
                        if mat != 0 && mat != voxel_gen::MODEL_KEEP {
                            voxels[(x + size.x * (y + size.y * z)) as usize] = mat;
                        }
                    }
                }
            }
        }
        let model = VoxelModel::new(size, voxels).ok_or_else(|| ApiError::new(ErrorCode::Internal, "posed model size"))?;
        Ok((model, v, -lo / v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dev team issue #125: a part big enough to be stored in bricks is
    /// unpacked once, not once per voxel (that never finished).
    #[test]
    fn big_parts_pose_quickly() {
        let size = IVec3::new(60, 48, 60);
        let voxels = vec![3u16; (size.x * size.y * size.z) as usize];
        let m = Arc::new(VoxelModel::new(size, voxels).unwrap());
        let vs = VOXEL / 4.0;
        let t = std::time::Instant::now();
        let (out, _, _) = one_model(&[(m, vs, DVec3::new(0.0, 1.0, 0.0), DQuat::IDENTITY)]).unwrap();
        assert!(t.elapsed().as_secs_f64() < 20.0, "{:?}", t.elapsed());
        assert!(out.voxels().iter().filter(|v| **v == 3).count() > 100_000);
    }

    /// A character saved before there was swimming swims in a game, its
    /// file stays as it is, and `swims = false` switches it off.
    #[test]
    fn a_saved_person_borrows_the_strokes() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::session::SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        let mut rig = s.rig_get("player").unwrap();
        rig.clips.retain(|n, _| !n.contains("swim") && n != "tread_water");
        s.rig_save("hero", &rig).unwrap();
        let played = s.rig_drawn("hero", None).unwrap();
        assert!(played.clips.contains_key("swim") && played.clips.contains_key("tread_water"));
        assert!(!s.rig_get("hero").unwrap().clips.contains_key("swim"));
        rig.swims = Some(false);
        s.rig_save("rock", &rig).unwrap();
        assert!(!s.rig_drawn("rock", None).unwrap().clips.contains_key("swim"));
    }

    /// Dev team issue #143: a rig written a moment ago is read once for a
    /// tick's figures, not again for each.
    #[test]
    fn a_fresh_rig_is_read_once_for_a_moment() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::session::SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        let rig = s.rig_get("player").unwrap();
        s.rig_save("hero", &rig).unwrap();
        let a = s.rig_shared("hero").unwrap();
        let b = s.rig_shared("hero").unwrap();
        assert!(Arc::ptr_eq(&a, &b), "read again");
        std::thread::sleep(FRESH_KEEP + Duration::from_millis(50));
        let c = s.rig_shared("hero").unwrap();
        assert!(
            !Arc::ptr_eq(&a, &c) || SETTLED < FRESH_KEEP,
            "a fresh file is read again after a moment"
        );
    }
}
