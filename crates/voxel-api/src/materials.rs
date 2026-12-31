//! The material table as agents see it: names, ids and colours. Project
//! materials (M3) extend this; the built-in ids never change.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use voxel_core::materials::{
    DEFAULT_VARIATION, Liquids, MaterialGpu, PROJECT_BASE, Palette, TABLE_SIZE, TEXTURED_VARIATION, from_srgb, id, table,
};

use crate::error::{ApiError, ApiResult};
use crate::strands::StrandSpec;
use crate::textures::Surface;

/// A material given by name (`"rock"`) or numeric id (`3`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum MaterialRef {
    Id(u16),
    Name(String),
}

impl From<&str> for MaterialRef {
    fn from(s: &str) -> Self {
        MaterialRef::Name(s.to_string())
    }
}

const BUILTIN: [(u16, &str, &str); 40] = [
    (id::GRASS, "grass", "grass turf"),
    (id::DIRT, "dirt", "soil under grass"),
    (id::ROCK, "rock", "grey stone"),
    (id::SNOW, "snow", "snow and ice"),
    (id::SAND, "sand", "beach and desert sand"),
    (id::BARK, "bark", "tree trunks, wood"),
    (id::LEAVES, "leaves", "foliage"),
    (id::LEAVES_DARK, "leaves_dark", "darker foliage"),
    (id::UNDERGROWTH, "undergrowth", "bushes and ground cover"),
    (id::CONCRETE, "concrete", "walls, pavements"),
    (id::ASPHALT, "asphalt", "roads"),
    (
        id::WINDOW,
        "window",
        "solid pale window panes, slightly glowing; for glass one sees through use \"glass\"",
    ),
    (id::BRICK_RED, "brick_red", "red brick"),
    (id::ROOF, "roof", "dark roof tiles"),
    (id::LATTICE_A, "lattice_a", "orange test material"),
    (id::LATTICE_B, "lattice_b", "blue test material"),
    (id::MOSS_ROCK, "moss_rock", "mossy stone"),
    (id::PLACED, "placed", "bright yellow, the viewer's place tool"),
    (
        id::WATER,
        "water",
        "liquid: characters swim in it, nothing collides with it; one sees through it, less with depth",
    ),
    (
        id::GLASS,
        "glass",
        "clear window glass: solid, but one sees (and characters look) through it",
    ),
    (id::FIGURE_SKIN, "figure_skin", "skin of the built-in people"),
    (id::FIGURE_HAIR, "figure_hair", "brown hair"),
    (id::FIGURE_HAIR_DARK, "figure_hair_dark", "dark hair"),
    (id::FIGURE_HAIR_WHITE, "figure_hair_white", "white hair"),
    (id::FIGURE_DARK, "figure_dark", "eyes and other near-black details"),
    (id::FIGURE_LEATHER, "figure_leather", "belts and boots"),
    (id::FIGURE_CLOTH_RED, "figure_cloth_red", "red cloth"),
    (id::FIGURE_CLOTH_GREY, "figure_cloth_grey", "grey cloth"),
    (id::FIGURE_CLOTH_GREEN, "figure_cloth_green", "dark green cloth"),
    (id::FIGURE_CLOTH_BROWN, "figure_cloth_brown", "brown cloth"),
    (id::FIGURE_CLOTH_BLACK, "figure_cloth_black", "black cloth"),
    (id::FIGURE_CLOTH_ORANGE, "figure_cloth_orange", "orange cloth"),
    (id::FIGURE_CLOTH_BLUE, "figure_cloth_blue", "blue-grey cloth"),
    (id::FIGURE_CLOTH_SAND, "figure_cloth_sand", "sand-coloured cloth"),
    (id::FIGURE_FUR_GREY, "figure_fur_grey", "grey fur"),
    (id::FIGURE_FUR_DARK, "figure_fur_dark", "dark grey fur"),
    (id::FIGURE_FUR_BROWN, "figure_fur_brown", "brown fur"),
    (id::FIGURE_WHITE, "figure_white", "the white of eyes"),
    (id::FIGURE_IRIS, "figure_iris", "blue eyes"),
    (id::FIGURE_LIP, "figure_lip", "a mouth"),
];

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MaterialInfo {
    pub id: u16,
    pub name: String,
    pub description: String,
    /// sRGB colour, `#rrggbb`.
    pub color: String,
    /// 0 (mirror) to 1 (matte).
    pub roughness: f32,
    pub emissive: bool,
    /// 0 (none) to 1 (glows brightly).
    #[serde(default)]
    pub emission: f32,
    /// Metal: shiny highlights take the material's colour.
    #[serde(default)]
    pub metal: bool,
    /// Per-voxel brightness speckle, 0 (flat) to 1 (strong).
    #[serde(default)]
    pub variation: f32,
    /// Liquid: characters swim in it and nothing collides with it.
    #[serde(default)]
    pub liquid: bool,
    /// 0 (solid) to 1 (clear): the share of light that gets through one
    /// pane of a solid, or through one metre of a liquid.
    #[serde(default)]
    pub transparency: f32,
    /// Texture and rounded light, when it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    /// Grass blades, leaves or fur growing on it, sizes in full.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strands: Option<StrandSpec>,
    /// True for the project's own materials, false for built-ins.
    #[serde(default)]
    pub project: bool,
}

pub(crate) fn to_srgb(x: f32) -> u8 {
    let s = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn list() -> Vec<MaterialInfo> {
    let t = table();
    BUILTIN
        .iter()
        .map(|&(i, name, desc)| {
            let m = t[i as usize];
            MaterialInfo {
                id: i,
                name: name.to_string(),
                description: desc.to_string(),
                color: format!(
                    "#{:02x}{:02x}{:02x}",
                    to_srgb(m.albedo[0]),
                    to_srgb(m.albedo[1]),
                    to_srgb(m.albedo[2])
                ),
                roughness: (m.packed & 255) as f32 / 255.0,
                emissive: (m.packed >> 8 & 255) > 0,
                emission: (m.packed >> 8 & 255) as f32 / 255.0,
                metal: m.packed & voxel_core::materials::FLAG_METAL != 0,
                variation: (m.packed >> 24) as f32 / 255.0,
                liquid: i == id::WATER,
                transparency: voxel_core::materials::transparency(m.packed),
                surface: default_surface(i),
                strands: m.strands.as_ref().map(StrandSpec::describe),
                project: false,
            }
        })
        .collect()
}

/// The texture and light a built-in material starts with.
fn default_surface(i: u16) -> Option<Surface> {
    let (texture, round) = voxel_core::materials::default_look(i);
    texture.map(|t| Surface {
        texture: Some(t.into()),
        round,
        ..Default::default()
    })
}

pub fn name_of(i: u16) -> Option<&'static str> {
    if i == id::AIR {
        return Some("air");
    }
    BUILTIN.iter().find(|b| b.0 == i).map(|b| b.1)
}

/// Resolve to a solid material id (air is refused: use a carve instead).
pub fn resolve(field: &str, m: &MaterialRef) -> ApiResult<u16> {
    let names = || BUILTIN.iter().map(|b| b.1).collect::<Vec<_>>().join(", ");
    match m {
        MaterialRef::Id(0) => Err(ApiError::invalid(field, "material 0 is air").with_hint("use a carve to remove voxels")),
        MaterialRef::Id(i) if BUILTIN.iter().any(|b| b.0 == *i) => Ok(*i),
        MaterialRef::Id(i) => {
            Err(ApiError::invalid(field, format!("no material with id {i}")).with_hint(format!("materials: {}", names())))
        }
        MaterialRef::Name(n) => {
            let n = n.trim().to_ascii_lowercase();
            if n == "air" {
                return Err(ApiError::invalid(field, "air is not a material you can place").with_hint("use a carve to remove voxels"));
            }
            BUILTIN
                .iter()
                .find(|b| b.1 == n)
                .map(|b| b.0)
                .ok_or_else(|| ApiError::invalid(field, format!("unknown material '{n}'")).with_hint(format!("materials: {}", names())))
        }
    }
}

// ------------------------------------------------------- project materials

/// Most materials one project can define.
pub const MAX_PROJECT_MATERIALS: usize = TABLE_SIZE - PROJECT_BASE as usize;
const MAKE_ROOM: &str = "project_clean lists the ones nothing uses, and with share: true also merges colours of Clay models that look nearly the same; apply: true does it";
const AFTER_MERGE: &str =
    "after a git merge of two branches, project_merge (or `cubiq merge-materials`) puts both sides' materials together";
/// 2: textures. Files without any are still written as 1, for older engines.
pub const FILE_FORMAT: u32 = 2;

/// A game's own material, saved in the project's `materials.toml`. An id
/// stays with its material while anything in the project uses it (see
/// [`crate::clean`]), so journals stay valid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectMaterial {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// sRGB `#rrggbb`.
    pub color: String,
    /// 0 (mirror) to 1 (matte).
    pub roughness: f32,
    /// 0 (none) to 1 (glows).
    #[serde(default)]
    pub emission: f32,
    /// Shiny highlights take the material's colour (gold, copper, steel).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub metal: bool,
    /// Per-voxel brightness speckle, 0 (flat) to 1 (strong).
    #[serde(default = "default_variation")]
    pub variation: f32,
    /// A liquid (lava, swamp, acid): characters swim in it, and collision,
    /// path finding, rays and ground queries pass through it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub liquid: bool,
    /// 0 (solid) to 1 (clear): see [`MaterialSpec::transparency`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub transparency: f32,
    /// Texture and rounded light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    /// Grass blades, leaves or fur growing on it, moved by the wind. Left
    /// out: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strands: Option<StrandSpec>,
}

impl ProjectMaterial {
    pub(crate) fn rgb(&self) -> Option<[u8; 3]> {
        let [_, r, g, b] = parse_color("color", &self.color).ok()?.to_be_bytes();
        Some([r, g, b])
    }
}

fn is_zero(x: &f32) -> bool {
    *x == 0.0
}

/// Built-in names a project may have used for its own material before they
/// were built in: the project's keeps working and wins by name.
fn late_builtin(name: &str) -> bool {
    BUILTIN.iter().any(|b| b.1 == name && b.0 >= id::WATER)
}

pub fn default_variation() -> f32 {
    voxel_core::materials::DEFAULT_VARIATION as f32 / 255.0
}

/// Everything about a material, for [`Materials::define_full`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialSpec {
    /// Lowercase name, e.g. "lava".
    pub name: String,
    /// sRGB `#rrggbb`.
    pub color: String,
    /// 0 (mirror-smooth, sharp highlights) to 1 (matte). Default 0.8.
    #[serde(default = "rough_default")]
    pub roughness: f32,
    /// 0 (none) to 1 (glows brightly, also at night).
    #[serde(default)]
    pub emission: f32,
    /// Metal: highlights take the material's colour (gold, copper, steel).
    #[serde(default)]
    pub metal: bool,
    /// Per-voxel brightness speckle, 0 (flat, plastic) to 1 (strong).
    /// Default 0.2.
    #[serde(default = "default_variation")]
    pub variation: f32,
    /// A liquid (lava, swamp, acid): characters swim in it and nothing
    /// collides with it. Give it a transparency to see into it.
    #[serde(default)]
    pub liquid: bool,
    /// How see-through it is, 0 (solid, the default) to 1 (clear). For a
    /// solid (glass, ice, crystal): the share of light that gets through
    /// one pane, tinted by the colour. For a liquid: the share that gets
    /// through one metre of it, so deep water hides its bed.
    #[serde(default)]
    pub transparency: f32,
    /// Texture and rounded light. Left out: none for a new material,
    /// unchanged for one that exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    /// Grass blades, leaves or fur growing on it, moved by the wind. Left
    /// out: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strands: Option<StrandSpec>,
    #[serde(default)]
    pub description: String,
}

fn rough_default() -> f32 {
    0.8
}

/// `materials.toml`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialsFile {
    format: u32,
    /// Built-in materials that look different in this game.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    look: BTreeMap<String, Surface>,
    #[serde(default, rename = "material")]
    materials: Vec<ProjectMaterial>,
    /// Built-in materials whose strands this project changed.
    #[serde(default, rename = "builtin_strands", skip_serializing_if = "Vec::is_empty")]
    builtin: Vec<BuiltinStrands>,
}

/// A built-in material's strands as a project wants them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuiltinStrands {
    pub(crate) material: String,
    pub(crate) strands: StrandSpec,
}

pub fn parse_color(field: &str, c: &str) -> ApiResult<u32> {
    let h = c.trim().trim_start_matches('#');
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::invalid(field, format!("'{c}' is not a #rrggbb colour")));
    }
    Ok(u32::from_str_radix(h, 16).unwrap())
}

/// Strands as saved, which were checked before (none if they are bad).
fn built(s: &Option<StrandSpec>) -> Option<voxel_core::strands::Strands> {
    s.as_ref().and_then(|s| s.build().ok().flatten())
}

/// Built-in materials plus one project's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Materials {
    pub(crate) project: Vec<ProjectMaterial>,
    /// Built-in materials the project gave another texture or light.
    pub(crate) look: BTreeMap<String, Surface>,
    /// The project's own textures.
    pub(crate) textures: BTreeMap<String, Arc<voxel_grain::Recipe>>,
    pub(crate) builtin: Vec<BuiltinStrands>,
}

impl Materials {
    /// Read `materials.toml` (missing file = no project materials).
    pub fn load(project_root: &Path) -> ApiResult<Self> {
        let p = project_root.join("materials.toml");
        if !p.exists() {
            return Ok(Self {
                textures: crate::textures::load(project_root),
                ..Self::default()
            });
        }
        let text = voxel_project::fsutil::read_to_string(&p)?;
        let mut m = Self::parse(&text, &p.display().to_string())?;
        m.textures = crate::textures::load(project_root);
        Ok(m)
    }

    /// The text of a `materials.toml`, without the project's textures.
    /// `from`: what errors call it.
    pub(crate) fn parse(text: &str, from: &str) -> ApiResult<Self> {
        let bad = |e: String| ApiError::new(crate::ErrorCode::Corrupt, format!("{from}: {e}")).with_hint(AFTER_MERGE);
        let f: MaterialsFile = toml::from_str(text).map_err(|e| bad(e.to_string()))?;
        if f.format > FILE_FORMAT {
            return Err(ApiError::new(crate::ErrorCode::TooNew, format!("{from} is from a newer engine")));
        }
        let m = Self {
            project: f.materials,
            look: f.look,
            textures: BTreeMap::new(),
            builtin: f.builtin,
        };
        m.check().map_err(bad)?;
        Ok(m)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for m in &self.project {
            if m.id < PROJECT_BASE || m.id as usize >= TABLE_SIZE || !ids.insert(m.id) {
                return Err(format!("material '{}' has a bad or repeated id {}", m.name, m.id));
            }
            let builtin = BUILTIN.iter().any(|b| b.1 == m.name) && !late_builtin(&m.name);
            if voxel_project::validate_name("material", &m.name).is_err() || builtin || !names.insert(&m.name) {
                return Err(format!("bad or repeated material name '{}'", m.name));
            }
            parse_color("color", &m.color).map_err(|e| e.message)?;
            if !(0.0..=1.0).contains(&m.roughness) || !(0.0..=1.0).contains(&m.emission) {
                return Err(format!("material '{}': roughness and emission must be 0 to 1", m.name));
            }
            if !(0.0..=1.0).contains(&m.transparency) {
                return Err(format!("material '{}': transparency must be 0 to 1", m.name));
            }
            if let Some(s) = &m.surface {
                s.check().map_err(|e| format!("material '{}': {e}", m.name))?;
            }
        }
        for (n, s) in &self.look {
            s.check().map_err(|e| format!("look '{n}': {e}"))?;
        }
        for m in &self.project {
            if let Some(s) = &m.strands {
                s.build().map_err(|e| format!("material '{}': {}", m.name, e.message))?;
            }
        }
        for b in &self.builtin {
            resolve("material", &b.material.as_str().into()).map_err(|e| e.message)?;
            b.strands.build().map_err(|e| format!("material '{}': {}", b.material, e.message))?;
        }
        Ok(())
    }

    pub fn save(&self, project_root: &Path) -> ApiResult<()> {
        let f = MaterialsFile {
            format: if self.look.is_empty() && self.project.iter().all(|m| m.surface.is_none()) {
                1
            } else {
                FILE_FORMAT
            },
            look: self.look.clone(),
            materials: self.project.clone(),
            builtin: self.builtin.clone(),
        };
        let text = format!(
            "# Project materials: ids are permanent, names and colours can change.\n{}",
            toml::to_string(&f).map_err(|e| ApiError::internal(e.to_string()))?
        );
        voxel_project::fsutil::atomic_write(&project_root.join("materials.toml"), text.as_bytes())?;
        Ok(())
    }

    pub fn project(&self) -> &[ProjectMaterial] {
        &self.project
    }

    /// Create a material, or change the one with that name. Returns its id.
    /// A changed material keeps its metal, variation, liquid, transparency and strands
    /// settings.
    pub fn define(&mut self, name: &str, color: &str, roughness: f32, emission: f32, description: &str) -> ApiResult<u16> {
        let old = self.project.iter().find(|m| m.name == name);
        let spec = MaterialSpec {
            name: name.into(),
            color: color.into(),
            roughness,
            emission,
            metal: old.is_some_and(|m| m.metal),
            variation: old.map_or_else(default_variation, |m| m.variation),
            liquid: old.is_some_and(|m| m.liquid),
            transparency: old.map_or(0.0, |m| m.transparency),
            surface: None,
            strands: old.and_then(|m| m.strands.clone()),
            description: description.into(),
        };
        self.define_full(&spec)
    }

    /// Create or change a material with every setting.
    pub fn define_full(&mut self, spec: &MaterialSpec) -> ApiResult<u16> {
        let MaterialSpec {
            name,
            color,
            roughness,
            emission,
            metal,
            variation,
            liquid,
            transparency,
            surface,
            strands,
            description,
        } = spec;
        let (name, color, roughness, emission, metal, variation, liquid) =
            (name.as_str(), color.as_str(), *roughness, *emission, *metal, *variation, *liquid);
        if !(variation.is_finite() && (0.0..=1.0).contains(&variation)) {
            return Err(ApiError::invalid("variation", "must be 0 to 1"));
        }
        let transparency = *transparency;
        if !(transparency.is_finite() && (0.0..=1.0).contains(&transparency)) {
            return Err(ApiError::invalid("transparency", "must be 0 (solid) to 1 (clear)"));
        }
        if transparency > 0.0 && metal {
            return Err(
                ApiError::invalid("transparency", "metal cannot be see-through").with_hint("leave out metal, or set transparency to 0")
            );
        }
        voxel_project::validate_name("material", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let own_late = late_builtin(name) && self.project.iter().any(|m| m.name == name);
        if (BUILTIN.iter().any(|b| b.1 == name) || name == "air") && !own_late {
            let hint = if name == "water" {
                "water is built in; for a different liquid define another name with liquid = true (for example \"lava\" or \"swamp_water\")"
            } else if name == "glass" {
                "clear glass is built in; for another kind define another name with transparency (for example \"green_glass\", transparency 0.7)"
            } else {
                "pick another name"
            };
            return Err(ApiError::invalid("name", format!("'{name}' is a built-in material")).with_hint(hint));
        }
        parse_color("color", color)?;
        if !(roughness.is_finite() && (0.0..=1.0).contains(&roughness)) {
            return Err(ApiError::invalid("roughness", "must be 0 to 1"));
        }
        if !(emission.is_finite() && (0.0..=1.0).contains(&emission)) {
            return Err(ApiError::invalid("emission", "must be 0 to 1"));
        }
        if let Some(s) = surface {
            s.check()?;
            if let Some(t) = &s.texture
                && self.texture(t).is_none()
            {
                return Err(self.no_texture("texture", t));
            }
        }
        if description.chars().count() > 200 {
            return Err(ApiError::invalid("description", "at most 200 characters"));
        }
        // "none" is the same as not having any.
        let strands = match strands {
            Some(s) if s.build()?.is_some() => Some(s.clone()),
            _ => None,
        };
        let color = format!("#{:06x}", parse_color("color", color)?);
        if let Some(m) = self.project.iter_mut().find(|m| m.name == name) {
            m.color = color;
            m.roughness = roughness;
            m.emission = emission;
            m.metal = metal;
            m.variation = variation;
            m.liquid = liquid;
            m.transparency = transparency;
            if surface.is_some() {
                m.surface = surface.clone();
            }
            m.strands = strands;
            m.description = description.as_str().into();
            return Ok(m.id);
        }
        if self.project.len() >= MAX_PROJECT_MATERIALS {
            return Err(ApiError::new(
                crate::ErrorCode::LimitExceeded,
                format!("a project can define {MAX_PROJECT_MATERIALS} materials"),
            )
            .with_hint(MAKE_ROOM));
        }
        let id = self
            .project
            .iter()
            .map(|m| m.id + 1)
            .max()
            .unwrap_or(PROJECT_BASE)
            .max(PROJECT_BASE);
        // At the end of the table: the gaps removed ones left.
        let id = if (id as usize) < TABLE_SIZE {
            id
        } else {
            let taken: std::collections::HashSet<u16> = self.project.iter().map(|m| m.id).collect();
            (PROJECT_BASE..TABLE_SIZE as u16)
                .find(|i| !taken.contains(i))
                .ok_or_else(|| ApiError::internal("no free material id"))?
        };
        self.project.push(ProjectMaterial {
            id,
            name: name.into(),
            description: description.as_str().into(),
            color,
            roughness,
            emission,
            metal,
            variation,
            liquid,
            transparency,
            surface: surface.clone(),
            strands,
        });
        Ok(id)
    }

    /// Texture and light of a material, by name.
    pub fn surface_of(&self, name: &str) -> Surface {
        if let Some(m) = self.project.iter().find(|m| m.name == name) {
            return m.surface.clone().unwrap_or_default();
        }
        let builtin = || BUILTIN.iter().find(|b| b.1 == name).and_then(|b| default_surface(b.0));
        self.look.get(name).cloned().or_else(builtin).unwrap_or_default()
    }

    pub(crate) fn set_surface(&mut self, name: &str, s: Surface) {
        if let Some(m) = self.project.iter_mut().find(|m| m.name == name) {
            m.surface = Some(s);
            return;
        }
        let usual = BUILTIN
            .iter()
            .find(|b| b.1 == name)
            .and_then(|b| default_surface(b.0))
            .unwrap_or_default();
        if s == usual {
            self.look.remove(name);
        } else {
            self.look.insert(name.to_string(), s);
        }
    }

    /// Give a material strands, change them, or take them away (kind
    /// "none"); built-in materials too. `None` puts a built-in material
    /// back as it comes and takes a project material's strands away.
    pub fn set_strands(&mut self, field: &str, material: &MaterialRef, strands: Option<&StrandSpec>) -> ApiResult<u16> {
        let id = self.resolve(field, material)?;
        let none = match strands {
            Some(s) => s.build()?.is_none(),
            None => true,
        };
        if let Some(m) = self.project.iter_mut().find(|m| m.id == id) {
            m.strands = strands.filter(|_| !none).cloned();
            return Ok(id);
        }
        let name = name_of(id).expect("resolved").to_string();
        self.builtin.retain(|b| b.material != name);
        if let Some(s) = strands {
            self.builtin.push(BuiltinStrands {
                material: name,
                strands: s.clone(),
            });
        }
        Ok(id)
    }

    /// A built-in material's strands in this project, if it changed them.
    fn builtin_strands(&self) -> impl Iterator<Item = (u16, Option<voxel_core::strands::Strands>)> {
        self.builtin.iter().filter_map(|b| {
            let id = BUILTIN.iter().find(|m| m.1 == b.material)?.0;
            Some((id, b.strands.build().ok()?))
        })
    }

    /// Whether a project material has this name.
    pub(crate) fn set_roughness(&mut self, id: u16, roughness: f32) {
        if let Some(m) = self.project.iter_mut().find(|m| m.id == id) {
            m.roughness = roughness;
        }
    }

    /// Removes materials. Only for ones nothing uses.
    /// Says so when three quarters of the materials a project can have are
    /// taken.
    pub fn nearly_full(&self) -> Option<String> {
        let n = self.project.len();
        (n * 4 >= MAX_PROJECT_MATERIALS * 3)
            .then(|| format!("the project has {n} of the {MAX_PROJECT_MATERIALS} materials it can have. {MAKE_ROOM}"))
    }

    pub(crate) fn remove(&mut self, ids: &std::collections::HashSet<u16>) {
        self.project.retain(|m| !ids.contains(&m.id));
    }

    pub fn name_of_str(&self, name: &str) -> bool {
        self.project.iter().any(|m| m.name == name)
    }

    /// Project material with exactly this colour, if any.
    pub fn by_color(&self, rgb: u32) -> Option<u16> {
        let c = format!("#{rgb:06x}");
        self.project.iter().find(|m| m.color == c).map(|m| m.id)
    }

    pub fn name_of(&self, i: u16) -> Option<String> {
        name_of(i)
            .map(str::to_string)
            .or_else(|| self.project.iter().find(|m| m.id == i).map(|m| m.name.clone()))
    }

    /// Name for reports: unknown ids are named by number.
    pub fn label(&self, i: u16) -> String {
        self.name_of(i).unwrap_or_else(|| format!("material {i}"))
    }

    pub fn resolve(&self, field: &str, m: &MaterialRef) -> ApiResult<u16> {
        let found = match m {
            MaterialRef::Id(i) if *i >= PROJECT_BASE => self.project.iter().find(|p| p.id == *i).map(|p| p.id),
            MaterialRef::Name(n) => {
                let n = n.trim().to_ascii_lowercase();
                self.project.iter().find(|p| p.name == n).map(|p| p.id)
            }
            _ => None,
        };
        if let Some(i) = found {
            return Ok(i);
        }
        resolve(field, m).map_err(|e| {
            if self.project.is_empty() {
                e
            } else {
                let own: Vec<&str> = self.project.iter().take(30).map(|p| p.name.as_str()).collect();
                let hint = e.hint.clone().unwrap_or_default();
                e.with_hint(format!("{hint}; project materials: {}", own.join(", ")))
            }
        })
    }

    pub fn list(&self) -> Vec<MaterialInfo> {
        let mut v = list();
        for i in &mut v {
            if let Some(l) = self.look.get(&i.name) {
                i.surface = Some(l.clone());
            }
        }
        for (id, s) in self.builtin_strands() {
            if let Some(m) = v.iter_mut().find(|m| m.id == id) {
                m.strands = s.as_ref().map(StrandSpec::describe);
            }
        }
        v.extend(self.project.iter().map(|m| MaterialInfo {
            surface: m.surface.clone(),
            id: m.id,
            name: m.name.clone(),
            description: m.description.clone(),
            color: m.color.clone(),
            roughness: m.roughness,
            emissive: m.emission > 0.0,
            emission: m.emission,
            metal: m.metal,
            variation: m.variation,
            liquid: m.liquid || m.name == "water",
            transparency: m.transparency,
            strands: built(&m.strands).as_ref().map(StrandSpec::describe),
            project: true,
        }));
        v
    }

    /// The liquid materials: built-in water and the project's own; and the
    /// see-through solids.
    pub fn liquids(&self) -> Liquids {
        let mut l = Liquids::default();
        for m in self.project.iter().filter(|m| m.liquid || m.name == "water") {
            l.set(m.id);
        }
        for m in &self.project {
            if m.transparency >= voxel_core::materials::SEE_THROUGH && !l.is(m.id) {
                l.set_clear(m.id);
            }
        }
        l
    }

    /// True if the material is a liquid.
    pub fn is_liquid(&self, id: u16) -> bool {
        id == id::WATER || self.project.iter().any(|m| m.id == id && (m.liquid || m.name == "water"))
    }

    /// The GPU table: built-ins, then project materials at their ids, with
    /// the textures they use.
    pub fn gpu_table(&self) -> Palette {
        let mut p = Palette::new(table());
        p.textures.extend(self.textures.values().cloned());
        let t = &mut p.list;
        let top = self.project.iter().map(|m| m.id as usize + 1).max().unwrap_or(0);
        if t.len() < top {
            t.resize(top, MaterialGpu::plain([1.0, 0.0, 1.0], 0));
        }
        let first = voxel_grain::BUILTIN.len();
        let gpu = |s: &Surface| {
            let layer = s.texture.as_ref().and_then(|n| {
                let own = self.textures.keys().position(|k| k == n).map(|i| i + first);
                own.or_else(|| voxel_core::materials::builtin_layer(n))
            });
            let tile = s.size.or_else(|| s.texture.as_ref().and_then(|n| self.texture(n)).map(|r| r.size));
            (layer, voxel_core::materials::surface(layer, tile.unwrap_or(1.0), s.relief, s.round))
        };
        for (n, s) in &self.look {
            let Some(b) = BUILTIN.iter().find(|b| b.1 == n) else { continue };
            let m = &mut t[b.0 as usize];
            let (layer, look) = gpu(s);
            m.surface = look;
            if b.0 != id::WATER {
                let speckle = if layer.is_some() { TEXTURED_VARIATION } else { DEFAULT_VARIATION };
                m.packed = m.packed & 0x00ff_ffff | (speckle as u32) << 24;
            }
        }
        for (id, s) in self.builtin_strands() {
            t[id as usize].strands = s;
        }
        for m in &self.project {
            let rgb = parse_color("color", &m.color).unwrap_or(0xff00ff);
            let mut g = from_srgb(rgb, (m.roughness * 255.0).round() as u8, (m.emission * 255.0).round() as u8);
            g.packed = voxel_core::materials::pack(
                (m.roughness * 255.0).round() as u8,
                (m.emission * 255.0).round() as u8,
                m.metal,
                (m.variation * 255.0).round() as u8,
            );
            if m.liquid || m.name == "water" {
                g.packed |= voxel_core::materials::FLAG_LIQUID;
            }
            g.packed |= voxel_core::materials::clear_bits(m.transparency);
            if let Some(s) = &m.surface {
                g.surface = gpu(s).1;
            }
            g.strands = built(&m.strands);
            t[m.id as usize] = g;
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_names_and_ids() {
        assert_eq!(resolve("m", &"Rock".into()).unwrap(), id::ROCK);
        assert_eq!(resolve("m", &MaterialRef::Id(id::SAND)).unwrap(), id::SAND);
        assert!(resolve("m", &"air".into()).is_err());
        assert!(resolve("m", &MaterialRef::Id(0)).is_err());
        let e = resolve("ops[0].material", &"lava".into()).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("ops[0].material"));
        assert!(e.hint.unwrap().contains("grass"));
        assert_eq!(list().len(), id::COUNT - 1);
        assert_eq!(list()[0].color, "#5a8a3a");
    }

    #[test]
    fn project_materials() {
        let d = tempfile::tempdir().unwrap();
        let mut m = Materials::default();
        let a = m.define("lava", "#FF4010", 0.3, 1.0, "hot").unwrap();
        let b = m.define("teal_tile", "#108080", 0.5, 0.0, "").unwrap();
        assert_eq!((a, b), (PROJECT_BASE, PROJECT_BASE + 1));
        // Redefining keeps the id.
        assert_eq!(m.define("lava", "#ff5010", 0.3, 1.0, "").unwrap(), a);
        assert_eq!(m.resolve("m", &"lava".into()).unwrap(), a);
        assert_eq!(m.resolve("m", &MaterialRef::Id(b)).unwrap(), b);
        assert_eq!(m.resolve("m", &"rock".into()).unwrap(), id::ROCK);
        assert!(m.resolve("m", &"nope".into()).unwrap_err().hint.unwrap().contains("lava"));
        assert!(m.define("rock", "#000000", 0.5, 0.0, "").is_err());
        assert!(m.define("x", "red", 0.5, 0.0, "").is_err());
        assert_eq!(m.by_color(0x108080), Some(b));
        assert_eq!(m.gpu_table().len(), b as usize + 1);
        // Strands: on a project's material, off a built-in one.
        m.set_strands("m", &"teal_tile".into(), Some(&StrandSpec::of("fur"))).unwrap();
        m.set_strands("m", &"grass".into(), Some(&StrandSpec::of("none"))).unwrap();
        let t = m.gpu_table();
        assert!(t[b as usize].strands.is_some() && t[id::GRASS as usize].strands.is_none());
        assert!(t[id::LEAVES as usize].strands.is_some());
        // A new colour keeps them.
        m.define("teal_tile", "#108080", 0.4, 0.0, "").unwrap();
        assert!(m.gpu_table()[b as usize].strands.is_some());
        m.save(d.path()).unwrap();
        assert_eq!(Materials::load(d.path()).unwrap(), m);
        assert_eq!(m.list().len(), id::COUNT - 1 + 2);
    }

    /// A game that named a material before the engine did keeps its own.
    #[test]
    fn older_games_keep_their_names() {
        let d = tempfile::tempdir().unwrap();
        let mut m = Materials::default();
        let own = m.define("my_skin", "#112233", 0.5, 0.0, "").unwrap();
        m.project[0].name = "figure_skin".into();
        m.save(d.path()).unwrap();
        let mut m = Materials::load(d.path()).unwrap();
        assert_eq!(m.resolve("m", &"figure_skin".into()).unwrap(), own);
        assert_eq!(m.define("figure_skin", "#445566", 0.5, 0.0, "").unwrap(), own);
        assert!(m.define("figure_hair", "#445566", 0.5, 0.0, "").is_err());
    }
}
