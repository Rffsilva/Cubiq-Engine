//! The engine's starter library: props, characters, sounds and particle
//! effects that any game can use, so a first game looks and sounds whole
//! before anyone has made art for it.
//!
//! Everything here is made by code in this crate (boxes, balls and noise
//! for models, oscillators and filtered noise for sounds). No outside art,
//! recording or pack is used, so every item is free to use, change and
//! ship in any game, with no credit needed. The same name always gives
//! exactly the same voxels and samples, on every machine.
//!
//! Theme of this first set: a fantasy village and the nature around it.
//!
//! Models use library colours ([`PALETTE`]); the engine turns those into
//! project materials named `lib_*` when an item is added to a game.

pub mod characters;
pub mod effects;
pub mod grid;
pub mod nature;
pub mod pickups;
pub mod props;
pub mod sounds;

use std::sync::OnceLock;

pub use grid::Grid;

/// Sample rate of library sounds (the engine's rate).
pub const RATE: u32 = 48_000;

/// What kind of thing a library item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// A voxel model: placed in a world (stamp) or used as a prop entity.
    Prop,
    /// A rigged, animated character (parts + clips).
    Character,
    Sound,
    Effect,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Prop, Kind::Character, Kind::Sound, Kind::Effect];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Prop => "prop",
            Kind::Character => "character",
            Kind::Sound => "sound",
            Kind::Effect => "effect",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        let s = s.trim().to_ascii_lowercase();
        let s = s.strip_suffix('s').unwrap_or(&s);
        Kind::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// One item of the library.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Unique across all kinds: a-z, 0-9 and '_'.
    pub name: &'static str,
    pub kind: Kind,
    /// What it is and how to use it, in a sentence.
    pub description: &'static str,
    /// Words to find it by: "container", "tree", "light", "pickup"...
    pub tags: &'static [&'static str],
}

/// A library colour: becomes a project material when an item using it is
/// added to a game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LibMaterial {
    pub name: &'static str,
    /// sRGB 0xRRGGBB.
    pub color: u32,
    /// 0 mirror .. 1 matte.
    pub roughness: f32,
    /// 0 none .. 1 glows brightly.
    pub emission: f32,
    pub metal: bool,
    /// 0 solid .. 1 clear (glass).
    pub transparency: f32,
    pub description: &'static str,
}

const fn mat(name: &'static str, color: u32, roughness: f32, emission: f32, metal: bool, description: &'static str) -> LibMaterial {
    LibMaterial {
        name,
        color,
        roughness,
        emission,
        metal,
        transparency: 0.0,
        description,
    }
}

const fn see_through(mut m: LibMaterial, transparency: f32) -> LibMaterial {
    m.transparency = transparency;
    m
}

/// Library colours. Colour number `n` in a [`Grid`] is `PALETTE[n - 1]`.
pub const PALETTE: &[LibMaterial] = &[
    mat("lib_wood", 0x8a5a32, 0.8, 0.0, false, "oak planks"),
    mat("lib_wood_dark", 0x5e3b1f, 0.8, 0.0, false, "dark stained wood, beams"),
    mat("lib_wood_light", 0xb98b52, 0.8, 0.0, false, "light pine wood"),
    mat("lib_iron", 0x5b5f66, 0.45, 0.0, true, "iron fittings"),
    mat("lib_gold", 0xd8a92c, 0.3, 0.0, true, "polished gold"),
    mat("lib_stone", 0x8e8e88, 0.9, 0.0, false, "cut grey stone"),
    mat("lib_stone_dark", 0x5f605c, 0.9, 0.0, false, "dark stone"),
    mat("lib_thatch", 0xc9a648, 0.95, 0.0, false, "straw thatch"),
    mat("lib_cloth_red", 0xa3302a, 0.9, 0.0, false, "red cloth"),
    mat("lib_cloth_blue", 0x33558f, 0.9, 0.0, false, "blue cloth"),
    mat("lib_cloth_green", 0x4f7a35, 0.9, 0.0, false, "green cloth"),
    mat("lib_plaster", 0xe6dcc8, 0.9, 0.0, false, "whitewashed plaster"),
    mat("lib_leaf", 0x4d8c35, 0.85, 0.0, false, "leaves"),
    mat("lib_leaf_dark", 0x2f6128, 0.85, 0.0, false, "dark leaves and needles"),
    mat("lib_leaf_autumn", 0xc8762a, 0.85, 0.0, false, "autumn leaves"),
    mat("lib_bark", 0x6b4a2e, 0.95, 0.0, false, "tree bark"),
    mat("lib_flame", 0xffb43a, 0.9, 1.0, false, "fire, glows"),
    mat("lib_ember", 0xff5a1f, 0.9, 0.8, false, "embers, glows"),
    mat("lib_lamp", 0xffe9a8, 0.6, 0.9, false, "lamp light, glows"),
    see_through(mat("lib_glass", 0xa8d8e8, 0.05, 0.0, false, "window glass, see-through"), 0.8),
    mat("lib_skin", 0xe0b48c, 0.8, 0.0, false, "light skin"),
    mat("lib_skin_dark", 0x8d5a3b, 0.8, 0.0, false, "dark skin"),
    mat("lib_hair", 0x4a2f1a, 0.9, 0.0, false, "brown hair"),
    mat("lib_hair_blond", 0xd8b45a, 0.9, 0.0, false, "blond hair"),
    mat("lib_white", 0xf2f2ee, 0.85, 0.0, false, "white"),
    mat("lib_black", 0x1f1f22, 0.85, 0.0, false, "black"),
    mat("lib_pink", 0xe89aa8, 0.85, 0.0, false, "pink"),
    mat("lib_magic", 0x9a5cff, 0.5, 0.8, false, "magic violet, glows"),
    mat("lib_red", 0xc0392b, 0.7, 0.0, false, "bright red: mushroom caps, apples"),
    mat("lib_rope", 0xb8a070, 0.95, 0.0, false, "rope and sacking"),
    mat("lib_hay", 0xd9c06a, 0.95, 0.0, false, "hay"),
    mat("lib_fur_grey", 0x7d7d7d, 0.95, 0.0, false, "grey fur"),
    mat("lib_fur_brown", 0x7a5634, 0.95, 0.0, false, "brown fur"),
    mat("lib_slime", 0x6fd34f, 0.25, 0.1, false, "shiny green slime"),
    mat("lib_moss", 0x5d7a3a, 0.95, 0.0, false, "moss"),
    mat("lib_flower_yellow", 0xf2c230, 0.8, 0.0, false, "yellow petals"),
    mat("lib_flower_blue", 0x5a7be0, 0.8, 0.0, false, "blue petals"),
    mat("lib_crystal", 0x6ad8ff, 0.1, 0.5, false, "crystal, glows softly"),
    mat("lib_bone", 0xe8e0c8, 0.8, 0.0, false, "bone"),
    mat("lib_tile", 0xb5603a, 0.85, 0.0, false, "clay roof tiles and pots"),
    mat("lib_paper", 0xefe4c4, 0.9, 0.0, false, "paper and parchment"),
    mat("lib_cloth_purple", 0x5b3a8c, 0.9, 0.0, false, "purple cloth"),
    mat("lib_heal", 0x6dff8a, 0.6, 0.8, false, "healing green, glows"),
    mat("lib_smoke", 0x9a9a9a, 0.95, 0.0, false, "smoke"),
    mat("lib_water_blue", 0x3d7fbf, 0.1, 0.0, false, "still water colour (not a liquid)"),
    mat("lib_leaf_light", 0x7fb446, 0.85, 0.0, false, "young bright leaves"),
    mat("lib_orange", 0xe07b28, 0.8, 0.0, false, "orange: beaks, carrots"),
    mat("lib_snow", 0xf4f8fb, 0.9, 0.0, false, "snow"),
    mat("lib_spark", 0xfff2b0, 0.5, 1.0, false, "bright sparkle, glows"),
    mat("lib_wool", 0xefeae0, 0.95, 0.0, false, "sheep's wool"),
    mat("lib_fur_white", 0xe6e2da, 0.95, 0.0, false, "white fur: bellies, muzzles"),
    mat("lib_fur_dark", 0x3a3836, 0.95, 0.0, false, "dark grey fur"),
    mat("lib_leaf_red", 0xb03a22, 0.85, 0.0, false, "red autumn leaves"),
    mat("lib_leaf_yellow", 0xd9a92c, 0.85, 0.0, false, "yellow autumn leaves"),
    mat("lib_cloth_green_dark", 0x2f6128, 0.9, 0.0, false, "dark green cloth"),
    mat("lib_cloth_brown", 0x7a5634, 0.9, 0.0, false, "brown cloth"),
    mat("lib_slime_light", 0x9fe07a, 0.25, 0.1, false, "light spots on slime"),
];

/// Colour numbers, for readable model code.
pub mod c {
    pub const WOOD: u8 = 1;
    pub const WOOD_D: u8 = 2;
    pub const WOOD_L: u8 = 3;
    pub const IRON: u8 = 4;
    pub const GOLD: u8 = 5;
    pub const STONE: u8 = 6;
    pub const STONE_D: u8 = 7;
    pub const THATCH: u8 = 8;
    pub const RED: u8 = 9;
    pub const BLUE: u8 = 10;
    pub const GREEN: u8 = 11;
    pub const PLASTER: u8 = 12;
    pub const LEAF: u8 = 13;
    pub const LEAF_D: u8 = 14;
    pub const LEAF_A: u8 = 15;
    pub const BARK: u8 = 16;
    pub const FLAME: u8 = 17;
    pub const EMBER: u8 = 18;
    pub const LAMP: u8 = 19;
    pub const GLASS: u8 = 20;
    pub const SKIN: u8 = 21;
    pub const SKIN_D: u8 = 22;
    pub const HAIR: u8 = 23;
    pub const HAIR_B: u8 = 24;
    pub const WHITE: u8 = 25;
    pub const BLACK: u8 = 26;
    pub const PINK: u8 = 27;
    pub const MAGIC: u8 = 28;
    pub const BRIGHT_RED: u8 = 29;
    pub const ROPE: u8 = 30;
    pub const HAY: u8 = 31;
    pub const FUR_G: u8 = 32;
    pub const FUR_B: u8 = 33;
    pub const SLIME: u8 = 34;
    pub const MOSS: u8 = 35;
    pub const YELLOW: u8 = 36;
    pub const FLOWER_B: u8 = 37;
    pub const CRYSTAL: u8 = 38;
    pub const BONE: u8 = 39;
    pub const TILE: u8 = 40;
    pub const PAPER: u8 = 41;
    pub const PURPLE: u8 = 42;
    pub const HEAL: u8 = 43;
    pub const SMOKE: u8 = 44;
    pub const WATER: u8 = 45;
    pub const LEAF_L: u8 = 46;
    pub const ORANGE: u8 = 47;
    pub const SNOW: u8 = 48;
    pub const SPARK: u8 = 49;
    pub const WOOL: u8 = 50;
    pub const FUR_W: u8 = 51;
    pub const FUR_D: u8 = 52;
    pub const LEAF_R: u8 = 53;
    pub const LEAF_Y: u8 = 54;
    pub const GREEN_D: u8 = 55;
    pub const BROWN: u8 = 56;
    pub const SLIME_L: u8 = 57;
}

/// A library colour by number.
pub fn colour(n: u8) -> Option<&'static LibMaterial> {
    PALETTE.get((n as usize).checked_sub(1)?)
}

/// Leaves, fur and hair growing on a library colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LibStrands {
    /// "grass", "leaves" or "fur".
    pub kind: &'static str,
    /// Metres.
    pub length: f64,
    pub width: f64,
    /// 1 = the kind's usual.
    pub density: f64,
    /// 0 stiff to 1 limp.
    pub bend: f64,
}

/// What grows on a library colour, by material name.
pub fn strands(name: &str) -> Option<LibStrands> {
    let s = |kind, length, width, density, bend| {
        Some(LibStrands {
            kind,
            length,
            width,
            density,
            bend,
        })
    };
    match name {
        "lib_leaf" | "lib_leaf_autumn" | "lib_leaf_light" | "lib_leaf_red" | "lib_leaf_yellow" => s("leaves", 0.1, 0.05, 1.0, 0.4),
        "lib_leaf_dark" => s("leaves", 0.12, 0.03, 1.4, 0.3),
        "lib_wool" => s("fur", 0.03, 0.006, 0.8, 0.2),
        "lib_fur_grey" | "lib_fur_brown" | "lib_fur_white" | "lib_fur_dark" => s("fur", 0.03, 0.0028, 1.2, 0.8),
        "lib_hair" | "lib_hair_blond" => s("fur", 0.05, 0.0025, 1.2, 0.9),
        "lib_hay" => s("fur", 0.07, 0.005, 0.25, 0.3),
        "lib_moss" => s("fur", 0.02, 0.005, 0.5, 0.3),
        _ => None,
    }
}

/// A library colour by material name.
pub fn colour_named(name: &str) -> Option<&'static LibMaterial> {
    PALETTE.iter().find(|m| m.name == name)
}

/// A prop's voxels: `detail` model voxels per 6.25 cm world voxel edge
/// (1, or 2 for small things that need 3.125 cm voxels).
#[derive(Clone, Debug)]
pub struct PropModel {
    pub detail: u8,
    pub grid: Grid,
}

/// A character: its rig (part models named `<character>_<part>`), the
/// part models, and their detail.
#[derive(Clone, Debug)]
pub struct CharacterAsset {
    pub rig: voxel_anim::Rig,
    /// Part model name and voxels.
    pub parts: Vec<(String, Grid)>,
    pub detail: u8,
}

/// Every item, sorted by kind then name.
pub fn catalog() -> &'static [Entry] {
    static C: OnceLock<Vec<Entry>> = OnceLock::new();
    C.get_or_init(|| {
        let mut v: Vec<Entry> = Vec::new();
        for (name, description, tags, _) in props::PROPS.iter().chain(nature::NATURE).chain(pickups::PICKUPS) {
            v.push(Entry {
                name,
                kind: Kind::Prop,
                description,
                tags,
            });
        }
        for (name, description, tags) in characters::LIST {
            v.push(Entry {
                name,
                kind: Kind::Character,
                description,
                tags,
            });
        }
        for (name, description, tags, _) in sounds::SOUNDS {
            v.push(Entry {
                name,
                kind: Kind::Sound,
                description,
                tags,
            });
        }
        for (name, description, tags) in effects::LIST {
            v.push(Entry {
                name,
                kind: Kind::Effect,
                description,
                tags,
            });
        }
        v.sort_by(|a, b| a.kind.cmp(&b.kind).then(a.name.cmp(b.name)));
        v
    })
}

/// One item by name.
pub fn find(name: &str) -> Option<&'static Entry> {
    catalog().iter().find(|e| e.name == name)
}

/// Items matching a kind, a tag and words (all optional). Words match
/// the name, the description or a tag, ignoring case.
pub fn search(kind: Option<Kind>, tag: Option<&str>, words: Option<&str>) -> Vec<&'static Entry> {
    let words: Vec<String> = words.unwrap_or("").split_whitespace().map(|w| w.to_ascii_lowercase()).collect();
    catalog()
        .iter()
        .filter(|e| kind.is_none_or(|k| e.kind == k))
        .filter(|e| tag.is_none_or(|t| e.tags.iter().any(|x| x.eq_ignore_ascii_case(t))))
        .filter(|e| {
            words.iter().all(|w| {
                e.name.contains(w.as_str())
                    || e.description.to_ascii_lowercase().contains(w.as_str())
                    || e.tags.iter().any(|t| t.contains(w.as_str()))
            })
        })
        .collect()
}

/// Every tag in use, sorted.
pub fn tags() -> Vec<&'static str> {
    let mut t: Vec<&'static str> = catalog().iter().flat_map(|e| e.tags.iter().copied()).collect();
    t.sort_unstable();
    t.dedup();
    t
}

/// A prop's voxels.
pub fn prop(name: &str) -> Option<PropModel> {
    props::PROPS
        .iter()
        .chain(nature::NATURE)
        .chain(pickups::PICKUPS)
        .find(|p| p.0 == name)
        .map(|p| (p.3)())
}

/// A character's rig and part models.
pub fn character(name: &str) -> Option<CharacterAsset> {
    characters::make(name)
}

/// A sound's samples: mono, [`RATE`] Hz, -1..1.
pub fn sound(name: &str) -> Option<Vec<f32>> {
    sounds::SOUNDS.iter().find(|s| s.0 == name).map(|s| (s.3)())
}

/// A particle effect.
pub fn effect(name: &str) -> Option<voxel_fx::Effect> {
    effects::make(name)
}

/// Library colours a list of voxels uses, as material names.
pub fn colours_used(grid: &Grid) -> Vec<&'static str> {
    let mut seen = [false; 256];
    for &v in &grid.voxels {
        seen[v as usize] = true;
    }
    (1..256)
        .filter(|&i| seen[i])
        .filter_map(|i| colour(i as u8).map(|m| m.name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_valid() {
        let mut names: Vec<&str> = catalog().iter().map(|e| e.name).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate library names");
        for e in catalog() {
            assert!(
                e.name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "{}",
                e.name
            );
            assert!(e.name.len() <= 40 && !e.description.is_empty() && !e.tags.is_empty(), "{}", e.name);
        }
        for m in PALETTE {
            assert!(m.name.starts_with("lib_") && m.name.len() <= 63);
        }
        assert!(PALETTE.len() < 255);
    }

    #[test]
    fn every_item_builds() {
        for e in catalog() {
            match e.kind {
                Kind::Prop => {
                    let p = prop(e.name).unwrap();
                    assert!(p.grid.count() > 0, "{} is empty", e.name);
                    assert!(p.detail == 1 || p.detail == 2);
                    assert!(p.grid.voxels.iter().all(|&v| v == 0 || colour(v).is_some()), "{}", e.name);
                    assert!(p.grid.size.max_element() <= 256, "{} is too big", e.name);
                    // Sits on its base: something in the bottom layer.
                    let s = p.grid.size;
                    let bottom = (0..s.z).any(|z| (0..s.x).any(|x| p.grid.get(x, 0, z) != 0));
                    assert!(bottom, "{} floats", e.name);
                }
                Kind::Character => {
                    let ch = character(e.name).unwrap();
                    assert!(ch.rig.check().is_empty(), "{}: {:?}", e.name, ch.rig.check());
                    for part in &ch.rig.parts {
                        assert!(ch.parts.iter().any(|p| p.0 == part.model), "{}: {}", e.name, part.model);
                    }
                    for (n, g) in &ch.parts {
                        assert!(g.count() > 0, "{n}");
                        assert!(g.voxels.iter().all(|&v| v == 0 || colour(v).is_some()), "{n}");
                    }
                    // Hair and fur may grow on a character, leaves may
                    // not; and people's trousers are no fur.
                    let person = ch.parts.iter().any(|p| p.0.ends_with("_arm_l"));
                    for (n, g) in &ch.parts {
                        for m in g.voxels.iter().filter_map(|v| colour(*v)) {
                            let grows = strands(m.name);
                            assert!(grows.is_none_or(|s| s.kind == "fur"), "{n} wears {}", m.name);
                            assert!(
                                grows.is_none() || !person || !["_leg", "_knee", "_foot"].iter().any(|l| n.contains(l)),
                                "{n} wears {}",
                                m.name
                            );
                        }
                    }
                    assert!(ch.rig.clips.contains_key("idle") && ch.rig.clips.contains_key("walk"), "{}", e.name);
                }
                Kind::Sound => {
                    let s = sound(e.name).unwrap();
                    assert!(!s.is_empty() && s.len() <= 20 * RATE as usize, "{}", e.name);
                    let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                    assert!(s.iter().all(|x| x.is_finite()), "{}", e.name);
                    assert!(peak > 0.05 && peak <= 1.0, "{}: peak {peak}", e.name);
                }
                Kind::Effect => {
                    let fx = effect(e.name).unwrap();
                    assert!(fx.problems().is_empty(), "{}: {:?}", e.name, fx.problems());
                    for m in &fx.materials {
                        assert!(m == "surface" || colour_named(m).is_some(), "{}: {m}", e.name);
                    }
                }
            }
        }
        assert!(catalog().len() >= 80, "only {} items", catalog().len());
    }

    #[test]
    fn same_name_same_result() {
        assert_eq!(prop("barrel").unwrap().grid, prop("barrel").unwrap().grid);
        assert_eq!(sound("bell").unwrap(), sound("bell").unwrap());
    }

    #[test]
    fn search_finds_by_words_tags_and_kind() {
        assert!(search(Some(Kind::Prop), Some("tree"), None).len() >= 4);
        assert!(search(None, None, Some("barrel")).iter().any(|e| e.name == "barrel"));
        assert!(search(Some(Kind::Sound), None, None).iter().all(|e| e.kind == Kind::Sound));
        assert_eq!(Kind::parse("Props"), Some(Kind::Prop));
        assert!(tags().contains(&"tree"));
    }
}
