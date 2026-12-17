//! The material table as agents see it: names, ids and colours. Project
//! materials (M3) extend this; the built-in ids never change.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::materials::{id, table};

use crate::error::{ApiError, ApiResult};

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

const BUILTIN: [(u16, &str, &str); 18] = [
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
    (id::WINDOW, "window", "glass, slightly emissive"),
    (id::BRICK_RED, "brick_red", "red brick"),
    (id::ROOF, "roof", "dark roof tiles"),
    (id::LATTICE_A, "lattice_a", "orange test material"),
    (id::LATTICE_B, "lattice_b", "blue test material"),
    (id::MOSS_ROCK, "moss_rock", "mossy stone"),
    (id::PLACED, "placed", "bright yellow, the viewer's place tool"),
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
}

fn to_srgb(x: f32) -> u8 {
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
            }
        })
        .collect()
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
        assert_eq!(list().len(), 18);
        assert_eq!(list()[0].color, "#5a8a3a");
    }
}
