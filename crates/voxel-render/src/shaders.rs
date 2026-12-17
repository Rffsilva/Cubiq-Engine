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

/// world.wgsl with the beam tile and any VOXEL_WGSL_CONSTS overrides applied.
fn world_source() -> String {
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
                    (true, Some(eq)) => format!("{} = {};", l[..eq].trim_end(), value.trim()),
                    _ => l.to_string(),
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    world
}

/// Value of a top-level `const NAME: bool` in world.wgsl as the shaders are
/// built (VOXEL_WGSL_CONSTS applied), for host code that must agree with it.
pub fn world_const_bool(name: &str) -> bool {
    let prefix = format!("const {name}:");
    world_source()
        .lines()
        .find(|l| l.starts_with(&prefix))
        .and_then(|l| l.split_once('='))
        .is_some_and(|(_, v)| v.trim().trim_end_matches(';').trim() == "true")
}

pub fn with_world(body: &str) -> String {
    let mut s = with_common(&world_source());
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

#[cfg(test)]
mod tests {
    #[test]
    fn world_const_bool_reads_world_wgsl() {
        if std::env::var_os("VOXEL_WGSL_CONSTS").is_some() {
            return;
        }
        assert!(super::world_const_bool("OPT_PAIR_SKIP"));
        assert!(!super::world_const_bool("OPT_WORD_CACHE"));
        assert!(!super::world_const_bool("NO_SUCH_CONST"));
    }
}
