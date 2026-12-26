//! Clay: a text language for 3D models, made for AI.
//!
//! An agent writes a model as named parts with joints, built from a few
//! plain shapes, in an art style. The crate builds it (as faces and as
//! voxels), draws it, and reads any model back as words and numbers.
//! Places are `forward,up,right` in metres, as in Kata.

// Many loops here walk several lists by one number: parts, corners, axes.
#![allow(clippy::needless_range_loop, clippy::type_complexity)]

pub mod bake;
pub mod blocks;
pub mod body;
pub mod branch;
pub mod camo;
pub mod cli;
mod coat;
pub mod compare;
pub mod deep;
pub mod draw;
pub mod dress;
mod exact;
pub mod expr;
pub mod field;
mod fin;
pub mod glb;
pub mod grain;
pub mod joints;
pub mod lang;
pub mod letters;
mod limbs;
pub mod loft;
pub mod matcher;
pub mod mesh;
pub mod model;
pub mod noise;
pub mod original;
pub mod picture;
pub mod report;
pub mod rock;
mod rope;
pub mod score;
pub mod shape;
pub mod skin;
pub mod smooth;
mod stance;
pub mod style;
pub mod tidy;
pub mod typical;
pub mod voxels;
pub mod weather;
pub mod web;

pub use field::{Field, Paint};
pub use lang::{Fault, parse, parse_with};
pub use mesh::{Fine, Mesh, mesh};
pub use model::Model;
pub use style::{Style, style, styles};

/// Whole models to learn from: name, text.
pub const EXAMPLES: &[(&str, &str)] = &[
    ("basket", include_str!("examples/basket.clay")),
    ("cherry", include_str!("examples/cherry.clay")),
    ("demon", include_str!("examples/demon.clay")),
    ("demon_real", include_str!("examples/demon_real.clay")),
    ("demon_low", include_str!("examples/demon_low.clay")),
    ("demon_bible", include_str!("examples/demon_bible.clay")),
    ("demon_toon", include_str!("examples/demon_toon.clay")),
    ("demon_stone", include_str!("examples/demon_stone.clay")),
    ("demon_block", include_str!("examples/demon_block.clay")),
    ("dragon", include_str!("examples/dragon.clay")),
    ("elephant", include_str!("examples/elephant.clay")),
    ("girl", include_str!("examples/girl.clay")),
    ("helicopter", include_str!("examples/helicopter.clay")),
    ("man", include_str!("examples/man.clay")),
    ("nightstand", include_str!("examples/nightstand.clay")),
    ("pickup_truck", include_str!("examples/pickup_truck.clay")),
    ("poppy", include_str!("examples/poppy.clay")),
    ("ranger", include_str!("examples/ranger.clay")),
    ("robot_soldier", include_str!("examples/robot_soldier.clay")),
    ("samurai", include_str!("examples/samurai.clay")),
    ("temple", include_str!("examples/temple.clay")),
    ("tractor", include_str!("examples/tractor.clay")),
    ("wasp", include_str!("examples/wasp.clay")),
    ("wizard", include_str!("examples/wizard.clay")),
];

/// Every animal, pose and setting of the `animal` line.
pub fn animal_words() -> String {
    lang::animal::words()
}

/// The real things (`real sofa_02`): the guide and all their names, or the ones
/// that fit some words best.
pub fn real_words(find: Option<&str>) -> String {
    lang::real::words(find)
}

/// Every word of a `person` line, with a small example.
pub fn person_words() -> String {
    let short: Vec<String> = voxel_human::person::SHORT.iter().map(|k| format!("`{}`", k.0)).collect();
    let mut groups: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for (n, k) in voxel_human::changes() {
        let plus = if k.down.is_empty() { "+" } else { "" };
        groups.entry(&k.group).or_default().push(format!("{n}{plus}"));
    }
    let groups: Vec<String> = groups.into_iter().map(|(g, l)| format!("- {g}: {}", l.join(", "))).collect();
    include_str!("PERSON.md")
        .replace("SHORT_NAMES", &short.join(", "))
        .replace("ALL_CHANGES", &groups.join("\n"))
}

/// The guide to the language, with its styles and ready-made pieces.
pub fn language() -> String {
    let settings: Vec<String> = style::KEYS.iter().map(|k| format!("`{}` {}", k.0, k.2)).collect();
    let styles: Vec<String> = styles().iter().map(|s| format!("- `{}`: {}", s.name, s.about)).collect();
    // A piece without a description only helps another one.
    let kit: Vec<String> = lang::kit()
        .iter()
        .filter(|d| !d.about.is_empty())
        .map(|d| {
            let set: Vec<String> = d.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("- `{}`: {}. Settings: `{}`", d.name, d.about, set.join(" "))
        })
        .collect();
    include_str!("LANGUAGE.md")
        .replace("STYLES_TABLE", &styles.join("\n"))
        .replace("STYLE_KEYS", &settings.join("; "))
        .replace("KIT_TABLE", &kit.join("\n"))
}
