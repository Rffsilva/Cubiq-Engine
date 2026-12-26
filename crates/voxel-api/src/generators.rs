//! World generators with typed, documented settings.

use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use voxel_gen::blocks::BlocksSpec;
use voxel_gen::flat::Flat;
use voxel_gen::layered::LayeredSpec;
use voxel_gen::places::PlacesSpec;
use voxel_gen::{Generator, VoxelModel};

use crate::error::{ApiError, ApiResult};
use crate::materials::{MaterialRef, Materials};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlatParams {
    /// Ground level in metres.
    #[serde(default)]
    pub height: f64,
    /// Surface material.
    #[serde(default = "grass")]
    pub top: MaterialRef,
    /// Material below the surface layer.
    #[serde(default = "dirt")]
    pub under: MaterialRef,
    /// Thickness of the surface layer, metres.
    #[serde(default = "quarter")]
    pub top_depth: f64,
    /// Villages, roads, rivers and dungeons, put into the land by rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<PlacesSpec<MaterialRef>>,
}

fn grass() -> MaterialRef {
    "grass".into()
}
fn dirt() -> MaterialRef {
    "dirt".into()
}
fn quarter() -> f64 {
    0.25
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerrainStyle {
    /// Ridged mountains with overhangs, valleys and snow.
    Mountains,
    /// Rolling hills (the default: easy ground to build and play on).
    #[default]
    Gentle,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TerrainParams {
    #[serde(default)]
    pub style: TerrainStyle,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct GeneratorInfo {
    pub id: String,
    pub description: String,
    /// JSON Schema of the `params` object for `world_create`.
    pub params_schema: serde_json::Value,
}

pub fn list() -> Vec<GeneratorInfo> {
    let info = |id: &str, d: &str, s: schemars::Schema| GeneratorInfo {
        id: id.into(),
        description: d.into(),
        params_schema: s.to_value(),
    };
    vec![
        info(
            "flat",
            "Level ground, the usual start for a hand-built level. Unlimited in every direction.",
            schema_for!(FlatParams),
        ),
        info(
            "empty",
            "Nothing at all: build everything with edits (sky islands, space).",
            schema_for!(NoParams),
        ),
        info(
            "terrain",
            "Procedural open-world terrain about 6 km across. style \"gentle\" (default): rolling hills, easy to build and play on; \"mountains\": ridged peaks, valleys, rock, sand and snow.",
            schema_for!(TerrainParams),
        ),
        info(
            "forest",
            "Gentle hills covered in trees and undergrowth (a dense, heavy scene).",
            schema_for!(NoParams),
        ),
        info(
            "city",
            "A grid of streets and buildings with windows (a dense, heavy scene).",
            schema_for!(NoParams),
        ),
        info(
            "layered",
            "A world described entirely by settings: height layers (hills, ridged mountains, terraces), biomes on a climate map with their own surface, soil, rock, cliff and snow materials, caves, beaches, scattered trees, rocks and prefabs, and `places`: villages, roads with bridges, rivers, lakes and dungeons by rules, without edits (places_set changes them later). Omit params for a ready-made example with five biomes, then change what you need. Bit-identical on every machine.",
            schema_for!(LayeredSpec<MaterialRef>),
        ),
        info(
            "blocks",
            "A world of whole 1 m blocks, for mining and building games: `land` gives heights, biomes and caves as in `layered`, then every block is one material, with block trees, a sea, veins of ore (`ores`) and a floor. Blocks sit on whole metres, so scripts dig and place with game.box({x,y,z}, {x+1,y+1,z+1}). Small and quick to draw. Omit params for a ready-made example.",
            schema_for!(BlocksSpec<MaterialRef>),
        ),
        info(
            "lattice",
            "Floating cubes with no ground: a renderer stress test, rarely useful for games.",
            schema_for!(NoParams),
        ),
    ]
}

fn parse<T: for<'de> Deserialize<'de>>(params: &serde_json::Value) -> ApiResult<T> {
    let v = if params.is_null() { serde_json::json!({}) } else { params.clone() };
    serde_path_to_error::deserialize(v).map_err(|e| {
        let at = match e.path().to_string() {
            p if p == "." => "params".to_string(),
            p => format!("params.{p}"),
        };
        ApiError::invalid(at, e.inner().to_string()).with_hint("generator_list shows each generator's params schema")
    })
}

/// Finds a prefab's voxels by its name.
pub type FindPrefab<'a> = &'a dyn Fn(&str) -> ApiResult<Arc<VoxelModel>>;

/// [`build_with`] where no prefabs are at hand: settings that name any are
/// refused.
pub fn build(id: &str, params: &serde_json::Value, materials: &Materials) -> ApiResult<(Generator, serde_json::Value)> {
    build_with(id, params, materials, &|_| {
        Err(ApiError::invalid(
            "prefab",
            "this world names prefabs, which only an open project has",
        ))
    })
}

/// Check the land and find its prefabs. `at` is where it lies in params.
fn finish(mut land: LayeredSpec<u16>, at: &str, find: FindPrefab) -> ApiResult<LayeredSpec<u16>> {
    let mut models = std::collections::BTreeMap::new();
    for (field, name) in land.prefabs() {
        if models.contains_key(name) {
            continue;
        }
        let m = find(name).map_err(|e| {
            let mut e = e;
            e.message = format!("prefab '{name}': {}", e.message);
            e.with_field(format!("{at}{field}"))
                .with_hint("prefab_list shows the project's prefabs; library_list and library_add bring ready ones (houses, wells, trees)")
        })?;
        models.insert(name.to_string(), m);
    }
    land.models.0 = models;
    Ok(land)
}

/// Check the settings and build the engine generator. Returns the settings
/// with defaults filled in, which is what gets saved in world.toml.
/// Materials may be the project's own.
pub fn build_with(
    id: &str,
    params: &serde_json::Value,
    materials: &Materials,
    find: FindPrefab,
) -> ApiResult<(Generator, serde_json::Value)> {
    let g = match id {
        "flat" => {
            let p: FlatParams = parse(params)?;
            if !p.height.is_finite() || p.height.abs() > crate::limits::MAX_COORD {
                return Err(ApiError::invalid(
                    "params.height",
                    "must be a finite height within the world limits",
                ));
            }
            if !p.top_depth.is_finite() || p.top_depth < 0.0 {
                return Err(ApiError::invalid("params.top_depth", "must be 0 or more"));
            }
            let f = Flat {
                height: p.height,
                top: materials.resolve("params.top", &p.top)?,
                under: materials.resolve("params.under", &p.under)?,
                top_depth: p.top_depth,
            };
            let saved = serde_json::to_value(&p).map_err(|e| ApiError::internal(e.to_string()))?;
            let Some(places) = p.places else {
                return Ok((Generator::Flat(f), saved));
            };
            // Places need land that can be shaped: the same ground, as a
            // layered world without layers.
            let land = serde_json::json!({
                "base_height_m": f.height,
                "layers": [],
                "biomes": [{
                    "name": "flat", "climate": [0.0, 0.0],
                    "surface": f.top, "surface_depth_m": f.top_depth, "soil": f.under, "rock": f.under,
                }],
            });
            let mut land: LayeredSpec<u16> = serde_json::from_value(land).map_err(|e| ApiError::internal(e.to_string()))?;
            land.places = Some(places.map_materials(|field, m| materials.resolve(&format!("params.places.{field}"), &m))?);
            land.check()
                .map_err(|(field, msg)| ApiError::invalid(format!("params.{field}"), msg))?;
            return Ok((Generator::Layered(Box::new(finish(land, "params.", find)?)), saved));
        }
        "empty" => {
            parse::<NoParams>(params)?;
            Generator::Empty
        }
        "terrain" => {
            let p: TerrainParams = parse(params)?;
            let g = Generator::Terrain {
                gentle: p.style == TerrainStyle::Gentle,
            };
            return Ok((g, serde_json::to_value(p).unwrap()));
        }
        "layered" => {
            let named: LayeredSpec<MaterialRef> = if params.is_null() || params.as_object().is_some_and(|o| o.is_empty()) {
                voxel_gen::layered::example().map_materials(|_, m| {
                    Ok::<_, ApiError>(MaterialRef::Name(crate::materials::name_of(m).unwrap_or("rock").to_string()))
                })?
            } else {
                parse(params)?
            };
            let saved = serde_json::to_value(&named).map_err(|e| ApiError::internal(e.to_string()))?;
            let spec = named.map_materials(|field, m| materials.resolve(&format!("params.{field}"), &m))?;
            spec.check()
                .map_err(|(field, msg)| ApiError::invalid(format!("params.{field}"), msg))?;
            return Ok((Generator::Layered(Box::new(finish(spec, "params.", find)?)), saved));
        }
        "blocks" => {
            let named: BlocksSpec<MaterialRef> = if params.is_null() || params.as_object().is_some_and(|o| o.is_empty()) {
                voxel_gen::blocks::example().map_materials(|_, m| {
                    Ok::<_, ApiError>(MaterialRef::Name(crate::materials::name_of(m).unwrap_or("rock").to_string()))
                })?
            } else {
                parse(params)?
            };
            let saved = serde_json::to_value(&named).map_err(|e| ApiError::internal(e.to_string()))?;
            let mut spec = named.map_materials(|field, m| materials.resolve(&format!("params.{field}"), &m))?;
            spec.check()
                .map_err(|(field, msg)| ApiError::invalid(format!("params.{field}"), msg))?;
            spec.land = finish(spec.land, "params.land.", find)?;
            return Ok((Generator::Blocks(Box::new(spec)), saved));
        }
        "forest" | "city" | "lattice" => {
            parse::<NoParams>(params)?;
            match id {
                "forest" => Generator::Forest,
                "city" => Generator::City,
                _ => Generator::Lattice,
            }
        }
        other => {
            let ids = list().into_iter().map(|g| g.id).collect::<Vec<_>>().join(", ");
            return Err(ApiError::invalid("generator", format!("unknown generator '{other}'")).with_hint(format!("generators: {ids}")));
        }
    };
    Ok((g, serde_json::json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(id: &str, params: &serde_json::Value) -> ApiResult<(Generator, serde_json::Value)> {
        super::build(id, params, &Materials::default())
    }

    #[test]
    fn flat_defaults_and_errors() {
        let (g, saved) = build("flat", &serde_json::json!({"height": 4})).unwrap();
        assert!(matches!(g, Generator::Flat(Flat { top: 1, under: 2, .. })));
        assert_eq!(saved["top"], "grass");
        assert!(
            build("flat", &serde_json::json!({"hieght": 4}))
                .unwrap_err()
                .message
                .contains("hieght")
        );
        assert_eq!(
            build("flat", &serde_json::json!({"top": "lava"})).unwrap_err().field.as_deref(),
            Some("params.top")
        );
        assert!(build("moon", &serde_json::Value::Null).is_err());
        assert!(build("terrain", &serde_json::json!({"style": "gentle"})).is_ok());
        for g in list() {
            assert!(build(&g.id, &serde_json::Value::Null).is_ok(), "{}", g.id);
        }
        // The saved example reads back to the same world.
        let (g, saved) = build("layered", &serde_json::Value::Null).unwrap();
        let (g2, _) = build("layered", &saved).unwrap();
        assert_eq!(g, g2);
        assert_eq!(saved["biomes"][0]["surface"], "grass");
        let mut bad = saved.clone();
        bad["layers"][0]["octaves"] = serde_json::json!(40);
        assert_eq!(
            build("layered", &bad).unwrap_err().field.as_deref(),
            Some("params.layers[0].octaves")
        );
    }
}
