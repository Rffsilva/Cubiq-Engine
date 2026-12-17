//! Every WGSL module parses, validates, and translates to Metal Shading
//! Language with naga (the same translator wgpu uses on macOS). Catches
//! shader errors before they reach a Mac.

use voxel_render::shaders;

fn validate(name: &str, src: &str) -> (naga::Module, naga::valid::ModuleInfo) {
    let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
    (module, info)
}

#[test]
fn all_shaders_validate() {
    for (name, src) in shaders::all() {
        validate(name, &src);
    }
}

#[test]
fn all_shaders_translate_to_metal() {
    for (name, src) in shaders::all() {
        let (module, info) = validate(name, &src);
        let options = naga::back::msl::Options {
            lang_version: (2, 4),
            ..Default::default()
        };
        let msl = naga::back::msl::write_string(&module, &info, &options, &naga::back::msl::PipelineOptions::default())
            .unwrap_or_else(|e| panic!("{name}: MSL translation failed: {e:?}"));
        assert!(msl.0.contains("metal_stdlib"), "{name}: unexpected MSL output");
    }
}
