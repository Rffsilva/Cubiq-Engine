//! Built-in sounds from real recordings (CC0, see `recordings/README.md`).
//! A sound and surface plays one of several takes; sounds and surfaces
//! with no recording (`beep`, `goal`, `whoosh`, anything on water) are
//! made by [`crate::synth`] instead.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::synth::Surface;

/// Every recording, by file name (without .ogg).
static FILES: &[(&str, &[u8])] = &[
    ("cloth_1", include_bytes!("../recordings/cloth_1.ogg")),
    ("cloth_2", include_bytes!("../recordings/cloth_2.ogg")),
    ("cloth_3", include_bytes!("../recordings/cloth_3.ogg")),
    ("cloth_4", include_bytes!("../recordings/cloth_4.ogg")),
    ("footstep_0", include_bytes!("../recordings/footstep_0.ogg")),
    ("footstep_1", include_bytes!("../recordings/footstep_1.ogg")),
    ("footstep_2", include_bytes!("../recordings/footstep_2.ogg")),
    ("footstep_3", include_bytes!("../recordings/footstep_3.ogg")),
    ("footstep_4", include_bytes!("../recordings/footstep_4.ogg")),
    ("footstep_concrete_000", include_bytes!("../recordings/footstep_concrete_000.ogg")),
    ("footstep_concrete_001", include_bytes!("../recordings/footstep_concrete_001.ogg")),
    ("footstep_concrete_002", include_bytes!("../recordings/footstep_concrete_002.ogg")),
    ("footstep_concrete_003", include_bytes!("../recordings/footstep_concrete_003.ogg")),
    ("footstep_concrete_004", include_bytes!("../recordings/footstep_concrete_004.ogg")),
    ("footstep_grass_000", include_bytes!("../recordings/footstep_grass_000.ogg")),
    ("footstep_grass_001", include_bytes!("../recordings/footstep_grass_001.ogg")),
    ("footstep_grass_002", include_bytes!("../recordings/footstep_grass_002.ogg")),
    ("footstep_grass_003", include_bytes!("../recordings/footstep_grass_003.ogg")),
    ("footstep_grass_004", include_bytes!("../recordings/footstep_grass_004.ogg")),
    ("footstep_snow_000", include_bytes!("../recordings/footstep_snow_000.ogg")),
    ("footstep_snow_001", include_bytes!("../recordings/footstep_snow_001.ogg")),
    ("footstep_snow_002", include_bytes!("../recordings/footstep_snow_002.ogg")),
    ("footstep_snow_003", include_bytes!("../recordings/footstep_snow_003.ogg")),
    ("footstep_snow_004", include_bytes!("../recordings/footstep_snow_004.ogg")),
    ("footstep_wood_000", include_bytes!("../recordings/footstep_wood_000.ogg")),
    ("footstep_wood_001", include_bytes!("../recordings/footstep_wood_001.ogg")),
    ("footstep_wood_002", include_bytes!("../recordings/footstep_wood_002.ogg")),
    ("footstep_wood_003", include_bytes!("../recordings/footstep_wood_003.ogg")),
    ("footstep_wood_004", include_bytes!("../recordings/footstep_wood_004.ogg")),
    ("handle_coins", include_bytes!("../recordings/handle_coins.ogg")),
    ("handle_coins_2", include_bytes!("../recordings/handle_coins_2.ogg")),
    (
        "impact_generic_light_000",
        include_bytes!("../recordings/impact_generic_light_000.ogg"),
    ),
    (
        "impact_generic_light_001",
        include_bytes!("../recordings/impact_generic_light_001.ogg"),
    ),
    (
        "impact_generic_light_002",
        include_bytes!("../recordings/impact_generic_light_002.ogg"),
    ),
    (
        "impact_generic_light_003",
        include_bytes!("../recordings/impact_generic_light_003.ogg"),
    ),
    (
        "impact_generic_light_004",
        include_bytes!("../recordings/impact_generic_light_004.ogg"),
    ),
    ("impact_glass_heavy_000", include_bytes!("../recordings/impact_glass_heavy_000.ogg")),
    ("impact_glass_heavy_001", include_bytes!("../recordings/impact_glass_heavy_001.ogg")),
    ("impact_glass_heavy_002", include_bytes!("../recordings/impact_glass_heavy_002.ogg")),
    ("impact_glass_heavy_003", include_bytes!("../recordings/impact_glass_heavy_003.ogg")),
    ("impact_glass_heavy_004", include_bytes!("../recordings/impact_glass_heavy_004.ogg")),
    ("impact_glass_light_000", include_bytes!("../recordings/impact_glass_light_000.ogg")),
    ("impact_glass_light_001", include_bytes!("../recordings/impact_glass_light_001.ogg")),
    ("impact_glass_light_002", include_bytes!("../recordings/impact_glass_light_002.ogg")),
    ("impact_glass_light_003", include_bytes!("../recordings/impact_glass_light_003.ogg")),
    ("impact_glass_light_004", include_bytes!("../recordings/impact_glass_light_004.ogg")),
    ("impact_metal_heavy_000", include_bytes!("../recordings/impact_metal_heavy_000.ogg")),
    ("impact_metal_heavy_001", include_bytes!("../recordings/impact_metal_heavy_001.ogg")),
    ("impact_metal_heavy_002", include_bytes!("../recordings/impact_metal_heavy_002.ogg")),
    ("impact_metal_heavy_003", include_bytes!("../recordings/impact_metal_heavy_003.ogg")),
    ("impact_metal_heavy_004", include_bytes!("../recordings/impact_metal_heavy_004.ogg")),
    ("impact_metal_light_000", include_bytes!("../recordings/impact_metal_light_000.ogg")),
    ("impact_metal_light_001", include_bytes!("../recordings/impact_metal_light_001.ogg")),
    ("impact_metal_light_002", include_bytes!("../recordings/impact_metal_light_002.ogg")),
    ("impact_metal_light_003", include_bytes!("../recordings/impact_metal_light_003.ogg")),
    ("impact_metal_light_004", include_bytes!("../recordings/impact_metal_light_004.ogg")),
    ("impact_mining_000", include_bytes!("../recordings/impact_mining_000.ogg")),
    ("impact_mining_001", include_bytes!("../recordings/impact_mining_001.ogg")),
    ("impact_mining_002", include_bytes!("../recordings/impact_mining_002.ogg")),
    ("impact_mining_003", include_bytes!("../recordings/impact_mining_003.ogg")),
    ("impact_mining_004", include_bytes!("../recordings/impact_mining_004.ogg")),
    (
        "impact_plank_medium_000",
        include_bytes!("../recordings/impact_plank_medium_000.ogg"),
    ),
    (
        "impact_plank_medium_001",
        include_bytes!("../recordings/impact_plank_medium_001.ogg"),
    ),
    (
        "impact_plank_medium_002",
        include_bytes!("../recordings/impact_plank_medium_002.ogg"),
    ),
    (
        "impact_plank_medium_003",
        include_bytes!("../recordings/impact_plank_medium_003.ogg"),
    ),
    (
        "impact_plank_medium_004",
        include_bytes!("../recordings/impact_plank_medium_004.ogg"),
    ),
    ("impact_plate_light_000", include_bytes!("../recordings/impact_plate_light_000.ogg")),
    ("impact_plate_light_001", include_bytes!("../recordings/impact_plate_light_001.ogg")),
    ("impact_plate_light_002", include_bytes!("../recordings/impact_plate_light_002.ogg")),
    ("impact_plate_light_003", include_bytes!("../recordings/impact_plate_light_003.ogg")),
    ("impact_plate_light_004", include_bytes!("../recordings/impact_plate_light_004.ogg")),
    (
        "impact_plate_medium_000",
        include_bytes!("../recordings/impact_plate_medium_000.ogg"),
    ),
    (
        "impact_plate_medium_001",
        include_bytes!("../recordings/impact_plate_medium_001.ogg"),
    ),
    (
        "impact_plate_medium_002",
        include_bytes!("../recordings/impact_plate_medium_002.ogg"),
    ),
    (
        "impact_plate_medium_003",
        include_bytes!("../recordings/impact_plate_medium_003.ogg"),
    ),
    (
        "impact_plate_medium_004",
        include_bytes!("../recordings/impact_plate_medium_004.ogg"),
    ),
    (
        "impact_punch_medium_000",
        include_bytes!("../recordings/impact_punch_medium_000.ogg"),
    ),
    (
        "impact_punch_medium_001",
        include_bytes!("../recordings/impact_punch_medium_001.ogg"),
    ),
    (
        "impact_punch_medium_002",
        include_bytes!("../recordings/impact_punch_medium_002.ogg"),
    ),
    (
        "impact_punch_medium_003",
        include_bytes!("../recordings/impact_punch_medium_003.ogg"),
    ),
    (
        "impact_punch_medium_004",
        include_bytes!("../recordings/impact_punch_medium_004.ogg"),
    ),
    ("impact_soft_heavy_000", include_bytes!("../recordings/impact_soft_heavy_000.ogg")),
    ("impact_soft_heavy_001", include_bytes!("../recordings/impact_soft_heavy_001.ogg")),
    ("impact_soft_heavy_002", include_bytes!("../recordings/impact_soft_heavy_002.ogg")),
    ("impact_soft_heavy_003", include_bytes!("../recordings/impact_soft_heavy_003.ogg")),
    ("impact_soft_heavy_004", include_bytes!("../recordings/impact_soft_heavy_004.ogg")),
    ("impact_soft_medium_000", include_bytes!("../recordings/impact_soft_medium_000.ogg")),
    ("impact_soft_medium_001", include_bytes!("../recordings/impact_soft_medium_001.ogg")),
    ("impact_soft_medium_002", include_bytes!("../recordings/impact_soft_medium_002.ogg")),
    ("impact_soft_medium_003", include_bytes!("../recordings/impact_soft_medium_003.ogg")),
    ("impact_soft_medium_004", include_bytes!("../recordings/impact_soft_medium_004.ogg")),
    ("impact_wood_heavy_000", include_bytes!("../recordings/impact_wood_heavy_000.ogg")),
    ("impact_wood_heavy_001", include_bytes!("../recordings/impact_wood_heavy_001.ogg")),
    ("impact_wood_heavy_002", include_bytes!("../recordings/impact_wood_heavy_002.ogg")),
    ("impact_wood_heavy_003", include_bytes!("../recordings/impact_wood_heavy_003.ogg")),
    ("impact_wood_heavy_004", include_bytes!("../recordings/impact_wood_heavy_004.ogg")),
    ("impact_wood_light_000", include_bytes!("../recordings/impact_wood_light_000.ogg")),
    ("impact_wood_light_001", include_bytes!("../recordings/impact_wood_light_001.ogg")),
    ("impact_wood_light_002", include_bytes!("../recordings/impact_wood_light_002.ogg")),
    ("impact_wood_light_003", include_bytes!("../recordings/impact_wood_light_003.ogg")),
    ("impact_wood_light_004", include_bytes!("../recordings/impact_wood_light_004.ogg")),
];

/// The file names (without the take number) a sound plays on a surface.
fn takes_of(name: &str, s: Surface) -> &'static [&'static str] {
    use Surface::*;
    let soft = matches!(s, Dirt | Grass | Sand | Snow);
    match (name, s) {
        (_, Water) => &[],
        ("step", Stone | Glass) => &[
            "footstep_concrete_000",
            "footstep_concrete_001",
            "footstep_concrete_002",
            "footstep_concrete_003",
            "footstep_concrete_004",
        ],
        ("step", Dirt | Sand) => &["footstep_0", "footstep_1", "footstep_2", "footstep_3", "footstep_4"],
        ("step", Grass) => &[
            "footstep_grass_000",
            "footstep_grass_001",
            "footstep_grass_002",
            "footstep_grass_003",
            "footstep_grass_004",
        ],
        ("step", Snow) => &[
            "footstep_snow_000",
            "footstep_snow_001",
            "footstep_snow_002",
            "footstep_snow_003",
            "footstep_snow_004",
        ],
        ("step", Wood) => &[
            "footstep_wood_000",
            "footstep_wood_001",
            "footstep_wood_002",
            "footstep_wood_003",
            "footstep_wood_004",
        ],
        ("step", Metal) => &[
            "impact_plate_light_000",
            "impact_plate_light_001",
            "impact_plate_light_002",
            "impact_plate_light_003",
            "impact_plate_light_004",
        ],
        ("jump", _) => &["cloth_1", "cloth_2", "cloth_3", "cloth_4"],
        ("land" | "dig" | "build", _) if soft => &[
            "impact_soft_medium_000",
            "impact_soft_medium_001",
            "impact_soft_medium_002",
            "impact_soft_medium_003",
            "impact_soft_medium_004",
        ],
        ("land" | "build", Stone) => &[
            "impact_generic_light_000",
            "impact_generic_light_001",
            "impact_generic_light_002",
            "impact_generic_light_003",
            "impact_generic_light_004",
        ],
        ("land" | "dig", Wood) => &[
            "impact_wood_light_000",
            "impact_wood_light_001",
            "impact_wood_light_002",
            "impact_wood_light_003",
            "impact_wood_light_004",
        ],
        ("land", Metal) => &[
            "impact_plate_medium_000",
            "impact_plate_medium_001",
            "impact_plate_medium_002",
            "impact_plate_medium_003",
            "impact_plate_medium_004",
        ],
        ("land" | "dig" | "build", Glass) => &[
            "impact_glass_light_000",
            "impact_glass_light_001",
            "impact_glass_light_002",
            "impact_glass_light_003",
            "impact_glass_light_004",
        ],
        ("dig" | "break", Stone) => &[
            "impact_mining_000",
            "impact_mining_001",
            "impact_mining_002",
            "impact_mining_003",
            "impact_mining_004",
        ],
        ("dig" | "build", Metal) => &[
            "impact_metal_light_000",
            "impact_metal_light_001",
            "impact_metal_light_002",
            "impact_metal_light_003",
            "impact_metal_light_004",
        ],
        ("build", Wood) => &[
            "impact_plank_medium_000",
            "impact_plank_medium_001",
            "impact_plank_medium_002",
            "impact_plank_medium_003",
            "impact_plank_medium_004",
        ],
        ("break" | "impact", _) if soft => &[
            "impact_soft_heavy_000",
            "impact_soft_heavy_001",
            "impact_soft_heavy_002",
            "impact_soft_heavy_003",
            "impact_soft_heavy_004",
        ],
        ("impact", Stone) => &[
            "impact_soft_heavy_000",
            "impact_soft_heavy_001",
            "impact_soft_heavy_002",
            "impact_soft_heavy_003",
            "impact_soft_heavy_004",
        ],
        ("break" | "impact", Wood) => &[
            "impact_wood_heavy_000",
            "impact_wood_heavy_001",
            "impact_wood_heavy_002",
            "impact_wood_heavy_003",
            "impact_wood_heavy_004",
        ],
        ("break" | "impact", Metal) => &[
            "impact_metal_heavy_000",
            "impact_metal_heavy_001",
            "impact_metal_heavy_002",
            "impact_metal_heavy_003",
            "impact_metal_heavy_004",
        ],
        ("break" | "impact", Glass) => &[
            "impact_glass_heavy_000",
            "impact_glass_heavy_001",
            "impact_glass_heavy_002",
            "impact_glass_heavy_003",
            "impact_glass_heavy_004",
        ],
        ("coin", _) => &["handle_coins", "handle_coins_2"],
        ("hurt", _) => &[
            "impact_punch_medium_000",
            "impact_punch_medium_001",
            "impact_punch_medium_002",
            "impact_punch_medium_003",
            "impact_punch_medium_004",
        ],
        _ => &[],
    }
}

/// How many recorded takes a built-in sound has on a surface (0: it is
/// synthesized).
pub fn take_count(name: &str, surface: Surface) -> usize {
    takes_of(name, surface).len()
}

/// Which recordings a sound plays on a surface (file names), for tools
/// that explain the built-in sounds.
pub fn recording_names(name: &str, surface: Surface) -> &'static [&'static str] {
    takes_of(name, surface)
}

/// The built-in recordings' names (file names without .ogg).
pub fn file_names() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|f| f.0)
}

/// A built-in recording's Ogg Vorbis bytes.
pub fn file_bytes(name: &str) -> Option<&'static [u8]> {
    FILES.iter().find(|f| f.0 == name).map(|f| f.1)
}

type Cache = Mutex<HashMap<&'static str, Arc<[f32]>>>;

/// One take of a recorded built-in sound (mono, [`crate::RATE`]), decoded
/// once and kept. `variant` picks the take. None: no recording.
pub fn recorded(name: &str, surface: Surface, variant: u32) -> Option<Arc<[f32]>> {
    let takes = takes_of(name, surface);
    if takes.is_empty() {
        return None;
    }
    let file = takes[variant as usize % takes.len()];
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(s) = cache.lock().ok()?.get(file) {
        return Some(s.clone());
    }
    let bytes = FILES.iter().find(|f| f.0 == file)?.1;
    let mut s = crate::decode_ogg(bytes).ok()?;
    level(&mut s, name);
    let s: Arc<[f32]> = s.into();
    if let Ok(mut c) = cache.lock() {
        c.insert(file, s.clone());
    }
    Some(s)
}

/// Bring a recording to the level the built-in sounds share, quieter for
/// the sounds heard all the time (footsteps).
fn level(s: &mut [f32], name: &str) {
    let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak <= 1e-4 {
        return;
    }
    let target = match name {
        "step" | "jump" => 0.45,
        "land" | "dig" | "build" => 0.6,
        _ => 0.75,
    };
    let k = target / peak;
    s.iter_mut().for_each(|v| *v *= k);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_recording_exists_and_decodes() {
        for (name, _) in crate::SOUNDS {
            for s in Surface::ALL {
                for f in takes_of(name, s) {
                    assert!(FILES.iter().any(|x| x.0 == *f), "{name} on {s:?}: no file {f}");
                }
                for v in 0..takes_of(name, s).len() as u32 {
                    let x = recorded(name, s, v).expect("decodes");
                    let secs = x.len() as f32 / crate::RATE as f32;
                    assert!((0.05..3.0).contains(&secs), "{name} {s:?} take {v}: {secs} s");
                }
            }
        }
        // Every file is used.
        for (f, _) in FILES {
            let used = crate::SOUNDS
                .iter()
                .any(|(n, _)| Surface::ALL.iter().any(|s| takes_of(n, *s).contains(f)));
            assert!(used, "{f} is not used");
        }
    }

    #[test]
    fn footsteps_are_recorded_and_interface_sounds_are_not() {
        assert_eq!(take_count("step", Surface::Grass), 5);
        assert_eq!(take_count("beep", Surface::Stone), 0);
        assert_eq!(take_count("step", Surface::Water), 0);
    }
}
