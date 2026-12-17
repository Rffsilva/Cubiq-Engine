//! WGSL sources. WGSL has no includes, so `common.wgsl` is prepended to each
//! module here.

pub const COMMON: &str = include_str!("../shaders/common.wgsl");

pub const VOLUME_INIT: &str = include_str!("../shaders/volume_init.wgsl");
pub const CALIBRATE: &str = include_str!("../shaders/calibrate.wgsl");
pub const SCENE: &str = include_str!("../shaders/scene.wgsl");
pub const PRESENT: &str = include_str!("../shaders/present.wgsl");

/// Every module by name, for validation tests and the Metal translation
/// check.
pub const ALL: &[(&str, &str)] = &[
    ("volume_init", VOLUME_INIT),
    ("calibrate", CALIBRATE),
    ("scene", SCENE),
    ("present", PRESENT),
];

pub fn with_common(body: &str) -> String {
    let mut s = String::with_capacity(COMMON.len() + body.len() + 1);
    s.push_str(COMMON);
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
