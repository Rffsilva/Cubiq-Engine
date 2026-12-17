//! WGSL sources. WGSL has no includes, so `common.wgsl` is prepended to each
//! module here, and `world.wgsl` (world bindings and the ray walk) to every
//! world pass.

pub const COMMON: &str = include_str!("../shaders/common.wgsl");
pub const WORLD: &str = include_str!("../shaders/world.wgsl");

pub const VOLUME_INIT: &str = include_str!("../shaders/volume_init.wgsl");
pub const CALIBRATE: &str = include_str!("../shaders/calibrate.wgsl");
pub const BEAM: &str = include_str!("../shaders/beam.wgsl");
pub const PRIMARY: &str = include_str!("../shaders/primary.wgsl");
pub const SHADOW: &str = include_str!("../shaders/shadow.wgsl");
pub const SHADE: &str = include_str!("../shaders/shade.wgsl");
pub const TEMPORAL: &str = include_str!("../shaders/temporal.wgsl");
pub const PRESENT: &str = include_str!("../shaders/present.wgsl");

/// Every module by name and its full source, for validation tests and the
/// Metal translation check.
pub fn all() -> Vec<(&'static str, String)> {
    let mut v = vec![
        ("volume_init", with_common(VOLUME_INIT)),
        ("calibrate", with_common(CALIBRATE)),
        ("present", with_common(PRESENT)),
    ];
    for (name, body) in [
        ("beam", BEAM),
        ("primary", PRIMARY),
        ("shadow", SHADOW),
        ("shade", SHADE),
        ("temporal", TEMPORAL),
    ] {
        v.push((name, with_world(body)));
    }
    v
}

pub fn with_common(body: &str) -> String {
    let mut s = String::with_capacity(COMMON.len() + body.len() + 1);
    s.push_str(COMMON);
    s.push('\n');
    s.push_str(body);
    s
}

pub fn with_world(body: &str) -> String {
    let mut world = WORLD.replace(
        "const BEAM_TILE: u32 = 8u;",
        &format!("const BEAM_TILE: u32 = {}u;", crate::passes::beam_tile()),
    );
    // A/B switches: VOXEL_WGSL_CONSTS="OPT_PAIR_SKIP=false,OPT_WORD_CACHE=false"
    // replaces the value of each named top-level `const` in world.wgsl.
    if let Ok(spec) = std::env::var("VOXEL_WGSL_CONSTS") {
        for kv in spec.split(',').filter(|s| !s.is_empty()) {
            let Some((name, value)) = kv.split_once('=') else { continue };
            let prefix = format!("const {}:", name.trim());
            world = world
                .lines()
                .map(|l| match (l.starts_with(&prefix), l.find('=')) {
                    (true, Some(eq)) => format!("{} = {};", &l[..eq].trim_end(), value.trim()),
                    _ => l.to_string(),
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    let mut s = with_common(&world);
    s.push('\n');
    s.push_str(body);
    s
}

pub fn module(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(with_common(body).into()),
    })
}

pub fn world_module(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(with_world(body).into()),
    })
}
