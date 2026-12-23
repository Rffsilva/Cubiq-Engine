//! Surface textures written in Grain (crate voxel-grain): the text is kept
//! in `assets/textures/<name>.grain`, and materials use it by name.
//!
//! Which material has which texture is in `materials.toml`: with the
//! project's own materials, and under `[look.<name>]` for built-in ones.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_grain::Recipe;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::{MaterialInfo, Materials};
use crate::session::Session;

/// Most textures one project keeps.
pub const MAX_TEXTURES: usize = 100;

/// Texture and rounded light of a material.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    /// A built-in texture or one of the project's; none for no texture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Metres one tile covers; left out: as the texture says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// How strong the relief looks: 0 flat, 1 as written, up to 4.
    #[serde(default = "one")]
    pub relief: f32,
    /// Light follows the shape of the voxels around instead of their flat
    /// sides: 0 sharp cubes (walls, furniture), 1 round (bodies, hills).
    #[serde(default)]
    pub round: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            texture: None,
            size: None,
            relief: 1.0,
            round: 0.0,
        }
    }
}

impl Surface {
    /// Rounded light and no texture (models).
    pub fn rounded() -> Self {
        Self {
            round: 1.0,
            ..Self::default()
        }
    }

    pub(crate) fn check(&self) -> ApiResult<()> {
        let range = |f: &str, v: f32, lo: f32, hi: f32| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(ApiError::invalid(f, format!("must be {lo} to {hi}")))
            }
        };
        range("size", self.size.unwrap_or(1.0), 0.05, 64.0)?;
        range("relief", self.relief, 0.0, 4.0)?;
        range("round", self.round, 0.0, 1.0)
    }
}

/// What `material_texture` changes; left-out fields stay as they are.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SurfaceChange {
    /// A texture's name (texture_list), or "none".
    #[serde(default)]
    pub texture: Option<String>,
    /// Metres one tile covers; 0 goes back to what the texture says.
    #[serde(default)]
    pub size: Option<f32>,
    /// 0 flat, 1 as written, up to 4.
    #[serde(default)]
    pub relief: Option<f32>,
    /// 0 sharp cubes (walls, furniture), 1 round (bodies, rocks, hills).
    #[serde(default)]
    pub round: Option<f32>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TextureInfo {
    pub name: String,
    pub description: String,
    /// Metres one tile covers.
    pub size_m: f32,
    /// False for the engine's own.
    pub project: bool,
    /// Materials that use it.
    pub used_by: Vec<String>,
}

/// Reads the project's recipes. A broken one is left out and named in the log.
pub(crate) fn load(root: &Path) -> BTreeMap<String, Arc<Recipe>> {
    let dir = root.join("assets").join("textures");
    let mut out = BTreeMap::new();
    let Ok(rd) = std::fs::read_dir(&dir) else { return out };
    for e in rd.flatten() {
        let file = e.file_name();
        let Some(name) = file.to_str().and_then(|n| n.strip_suffix(".grain")) else {
            continue;
        };
        let read = voxel_project::fsutil::read_to_string(&e.path())
            .map_err(|e| e.to_string())
            .and_then(|t| voxel_grain::parse_with(&t, &mut |f| picture(&dir, f)).map_err(|e| e.to_string()));
        match read {
            Ok(r) => {
                out.insert(name.to_string(), Arc::new(r));
            }
            Err(e) => log::warn!("texture {name}: {e}; materials that use it are drawn without"),
        }
    }
    out
}

/// A picture kept next to the recipes.
fn picture(dir: &Path, file: &str) -> Result<Vec<u8>, String> {
    if file.contains(['/', '\\', ':']) || file.starts_with('.') {
        return Err("pictures of a saved texture lie beside it in assets/textures".into());
    }
    std::fs::read(dir.join(file)).map_err(|e| e.to_string())
}

fn from_fault(e: voxel_grain::Fault) -> ApiError {
    ApiError::invalid("source", e.to_string()).with_hint(format!("{}. texture_language has the whole language; nothing was saved", e.hint))
}

/// Pictures a text names, as it names them, with their bytes.
type Pictures = Vec<(String, Vec<u8>)>;

/// Reads a text whose pictures are anywhere in the project. Also gives
/// the pictures it names.
fn read_in(root: &Path, source: &str) -> ApiResult<(Recipe, Pictures)> {
    let top = root.canonicalize().map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
    let mut seen = Vec::new();
    let r = voxel_grain::parse_with(source, &mut |f| {
        let p = Path::new(f);
        let p = if p.components().count() == 1 && !top.join(p).exists() {
            top.join("assets").join("textures").join(p)
        } else {
            top.join(p)
        };
        let p = p.canonicalize().map_err(|e| e.to_string())?;
        if !p.starts_with(&top) {
            return Err("it is outside the project".into());
        }
        if std::fs::metadata(&p).map_err(|e| e.to_string())?.len() > 64 << 20 {
            return Err("it is over 64 MB".into());
        }
        let b = std::fs::read(&p).map_err(|e| e.to_string())?;
        seen.push((f.to_string(), b.clone()));
        Ok(b)
    })
    .map_err(from_fault)?;
    Ok((r, seen))
}

impl Session {
    fn texture_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("textures"))
    }

    /// Reads a recipe without saving it.
    pub fn texture_read(&self, source: &str) -> ApiResult<Recipe> {
        Ok(read_in(&self.project_root()?, source)?.0)
    }

    /// The text of a built-in or saved texture.
    pub fn texture_source(&self, name: &str) -> ApiResult<String> {
        if let Some(t) = voxel_grain::BUILTIN.iter().find(|b| b.0 == name) {
            return Ok(t.1.to_string());
        }
        voxel_project::validate_name("texture", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.texture_dir()?.join(format!("{name}.grain"));
        if !p.is_file() {
            return Err(self.materials().no_texture("name", name));
        }
        Ok(voxel_project::fsutil::read_to_string(&p)?)
    }

    /// Saves a texture; materials that use its name take the new look.
    pub fn texture_write(&mut self, name: &str, source: &str, overwrite: bool) -> ApiResult<Arc<Recipe>> {
        self.writable_check()?;
        voxel_project::validate_name("texture", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if voxel_grain::BUILTIN.iter().any(|b| b.0 == name) || name == "none" {
            return Err(ApiError::invalid("name", format!("'{name}' is a built-in texture"))
                .with_hint("save your version under another name and give that to the material"));
        }
        let dir = self.texture_dir()?;
        let file = dir.join(format!("{name}.grain"));
        let have = self.materials().textures.len();
        if file.exists() && !overwrite {
            return Err(
                ApiError::new(ErrorCode::AlreadyExists, format!("a texture '{name}' already exists"))
                    .with_field("name")
                    .with_hint("pass overwrite: true to replace it"),
            );
        }
        if !file.exists() && have >= MAX_TEXTURES {
            return Err(
                ApiError::new(ErrorCode::LimitExceeded, format!("a project keeps at most {MAX_TEXTURES} textures"))
                    .with_hint("delete unused ones with texture_delete"),
            );
        }
        let (recipe, pictures) = read_in(&self.project_root()?, source)?;
        std::fs::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        // Pictures are kept beside the text, so that joining players and
        // packaged games have them.
        let mut text = source.to_string();
        for (i, (from, bytes)) in pictures.iter().enumerate() {
            let ext = Path::new(from)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let kept = format!("{name}_{}.{ext}", i + 1);
            if *from != kept {
                voxel_project::fsutil::atomic_write(&dir.join(&kept), bytes)?;
                text = text.replace(&format!("file={from}"), &format!("file={kept}"));
            }
        }
        voxel_project::fsutil::atomic_write(&file, text.as_bytes())?;
        let recipe = Arc::new(recipe);
        let mut m = self.materials().clone();
        m.textures.insert(name.to_string(), recipe.clone());
        self.commit_materials(m)?;
        Ok(recipe)
    }

    /// Deletes a project texture that no material uses.
    pub fn texture_delete(&mut self, name: &str) -> ApiResult<()> {
        self.writable_check()?;
        let mut m = self.materials().clone();
        if !m.textures.contains_key(name) {
            // Also one that no longer reads.
            voxel_project::validate_name("texture", name).map_err(|e| ApiError::from(e).with_field("name"))?;
            if !self.texture_dir()?.join(format!("{name}.grain")).is_file() {
                return Err(m.no_texture("name", name));
            }
        }
        let users = m.users_of(name);
        if !users.is_empty() {
            return Err(ApiError::precondition(format!("'{name}' is used by {}", users.join(", ")))
                .with_hint("give them another texture first (material_texture)"));
        }
        let dir = self.texture_dir()?;
        std::fs::remove_file(dir.join(format!("{name}.grain"))).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        // Its pictures: <name>_1.png and so on.
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let f = e.file_name().to_string_lossy().to_string();
            let own = f
                .strip_prefix(&format!("{name}_"))
                .and_then(|r| r.split_once('.'))
                .is_some_and(|(n, ext)| n.parse::<u32>().is_ok() && ext != "grain");
            if own {
                let _ = std::fs::remove_file(e.path());
            }
        }
        m.textures.remove(name);
        self.commit_materials(m)
    }

    pub fn texture_list(&self) -> Vec<TextureInfo> {
        let m = self.materials();
        let info = |name: &str, r: &Recipe, project: bool| TextureInfo {
            name: name.into(),
            description: r.about.clone(),
            size_m: r.size,
            project,
            used_by: m.users_of(name),
        };
        let own = m.textures.iter().map(|(n, r)| info(n, r, true));
        own.chain(voxel_grain::builtin().iter().map(|r| info(&r.name, r, false))).collect()
    }

    /// Changes texture and light of materials, built-in ones too. A name
    /// may end in `*`: `demon_*`; one that starts with `!` is left out.
    pub fn material_texture(&mut self, materials: &[String], change: &SurfaceChange) -> ApiResult<Vec<MaterialInfo>> {
        let mut m = self.materials().clone();
        let names = m.matching(materials)?;
        for n in &names {
            let mut s = m.surface_of(n);
            if let Some(t) = &change.texture {
                s.texture = (t != "none").then(|| t.clone());
                if let Some(t) = &s.texture
                    && m.texture(t).is_none()
                {
                    return Err(m.no_texture("texture", t));
                }
            }
            if let Some(v) = change.size {
                s.size = (v != 0.0).then_some(v);
            }
            s.relief = change.relief.unwrap_or(s.relief);
            s.round = change.round.unwrap_or(s.round);
            s.check()?;
            m.set_surface(n, s);
        }
        self.commit_materials(m)?;
        Ok(self.materials().list().into_iter().filter(|i| names.contains(&i.name)).collect())
    }
}

impl Materials {
    /// A project texture or a built-in one.
    pub fn texture(&self, name: &str) -> Option<Arc<Recipe>> {
        self.textures
            .get(name)
            .cloned()
            .or_else(|| voxel_core::materials::builtin_layer(name).map(|l| voxel_grain::builtin()[l].clone()))
    }

    pub(crate) fn no_texture(&self, field: &str, name: &str) -> ApiError {
        let all: Vec<&str> = self
            .textures
            .keys()
            .map(String::as_str)
            .chain(voxel_grain::BUILTIN.iter().map(|b| b.0))
            .collect();
        ApiError::new(ErrorCode::NotFound, format!("there is no texture '{name}'"))
            .with_field(field)
            .with_hint(format!("textures: {}; write a new one with texture_write", all.join(", ")))
    }

    fn users_of(&self, texture: &str) -> Vec<String> {
        self.list()
            .into_iter()
            .filter(|i| i.surface.as_ref().and_then(|s| s.texture.as_deref()) == Some(texture))
            .map(|i| i.name)
            .collect()
    }

    fn matching(&self, wanted: &[String]) -> ApiResult<Vec<String>> {
        if wanted.is_empty() {
            return Err(ApiError::invalid("materials", "name at least one material").with_hint("for example [\"rock\", \"demon_*\"]"));
        }
        let all: Vec<String> = self.list().into_iter().map(|i| i.name).collect();
        let mut out: Vec<String> = Vec::new();
        // Names that start with '!' are left out again, wherever they stand.
        let (without, with): (Vec<_>, Vec<_>) = wanted.iter().enumerate().partition(|(_, w)| w.starts_with('!'));
        let without: Vec<&str> = without.iter().map(|(_, w)| w[1..].trim()).collect();
        let left_out = |n: &str| without.iter().any(|w| w.strip_suffix('*').map_or(n == *w, |s| n.starts_with(s)));
        for (i, w) in with {
            let field = format!("materials[{i}]");
            let hits: Vec<&String> = match w.strip_suffix('*') {
                Some(start) => all.iter().filter(|n| n.starts_with(start)).collect(),
                None => {
                    let id = self.resolve(&field, &w.as_str().into())?;
                    let name = self.label(id);
                    all.iter().filter(|n| **n == name).collect()
                }
            };
            if hits.is_empty() {
                return Err(ApiError::invalid(field, format!("no material matches '{w}'")).with_hint("material_list shows them"));
            }
            for h in hits {
                if !out.contains(h) && !left_out(h) {
                    out.push(h.clone());
                }
            }
        }
        if out.is_empty() {
            return Err(ApiError::invalid("materials", "no material is left to change"));
        }
        Ok(out)
    }
}
