//! Textures every game has.

use std::sync::{Arc, OnceLock};

use crate::lang::{Recipe, parse};

/// Name and text of each built-in texture. The order is part of the
/// engine's material table (a texture's place is its number): add at the end.
pub const BUILTIN: [(&str, &str); 20] = [
    ("turf", include_str!("../textures/turf.grain")),
    ("soil", include_str!("../textures/soil.grain")),
    ("rock", include_str!("../textures/rock.grain")),
    ("snow", include_str!("../textures/snow.grain")),
    ("sand", include_str!("../textures/sand.grain")),
    ("bark", include_str!("../textures/bark.grain")),
    ("foliage", include_str!("../textures/foliage.grain")),
    ("concrete", include_str!("../textures/concrete.grain")),
    ("asphalt", include_str!("../textures/asphalt.grain")),
    ("brick", include_str!("../textures/brick.grain")),
    ("roof_tiles", include_str!("../textures/roof_tiles.grain")),
    ("mossy_rock", include_str!("../textures/mossy_rock.grain")),
    ("planks", include_str!("../textures/planks.grain")),
    ("stone_blocks", include_str!("../textures/stone_blocks.grain")),
    ("skin", include_str!("../textures/skin.grain")),
    ("leather", include_str!("../textures/leather.grain")),
    ("fur", include_str!("../textures/fur.grain")),
    ("scales", include_str!("../textures/scales.grain")),
    ("cloth", include_str!("../textures/cloth.grain")),
    ("worn_metal", include_str!("../textures/worn_metal.grain")),
];

/// The built-in recipes, read once.
pub fn builtin() -> &'static [Arc<Recipe>] {
    static ALL: OnceLock<Vec<Arc<Recipe>>> = OnceLock::new();
    ALL.get_or_init(|| {
        BUILTIN
            .iter()
            .map(|(n, t)| Arc::new(parse(t).unwrap_or_else(|e| panic!("built-in texture {n}: {e}"))))
            .collect()
    })
}
