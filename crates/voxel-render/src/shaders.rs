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
pub const SURFACE: &str = include_str!("../shaders/surface.wgsl");
pub const TEMPORAL: &str = include_str!("../shaders/temporal.wgsl");
pub const PRESENT: &str = include_str!("../shaders/present.wgsl");
pub const BLOOM: &str = include_str!("../shaders/bloom.wgsl");
const AO: &str = include_str!("../shaders/ao.wgsl");
const LIGHT: &str = include_str!("../shaders/light.wgsl");
const GI: &str = include_str!("../shaders/gi.wgsl");
const GI_UPDATE: &str = include_str!("../shaders/gi_update.wgsl");
const GI_RESOLVE: &str = include_str!("../shaders/gi_resolve.wgsl");
const GI_EMITTERS: &str = include_str!("../shaders/gi_emitters.wgsl");
const SMOOTH_PEOPLE: &str = include_str!("../shaders/smooth_people.wgsl");
const SMOOTH_SHADOW: &str = include_str!("../shaders/smooth_shadow.wgsl");
const SMOOTH_DRAW: &str = include_str!("../shaders/smooth_draw.wgsl");
const SMOOTH_CAST: &str = include_str!("../shaders/smooth_cast.wgsl");
const SMOOTH_PROBE: &str = include_str!("../shaders/smooth_probe.wgsl");
const SMOOTH_LIGHT: &str = include_str!("../shaders/smooth_light.wgsl");
const TEMPORAL_PACKED_IO: &str = include_str!("../shaders/temporal_packed_io.wgsl");
const STRANDS: &str = include_str!("../shaders/strands.wgsl");
const STRANDS_GATHER: &str = include_str!("../shaders/strands_gather.wgsl");
pub const STRANDS_ARGS: &str = include_str!("../shaders/strands_args.wgsl");
const STRANDS_DRAW: &str = include_str!("../shaders/strands_draw.wgsl");
pub const STRANDS_SEED: &str = include_str!("../shaders/strands_seed.wgsl");
const PRESENT_PACKED_IO: &str = include_str!("../shaders/present_packed_io.wgsl");

/// OPT_TEMPORAL_PACKED_HISTORY: the temporal history is one u32 per pixel
/// (shared-exponent colour and an age code) instead of rgba16float.
pub fn packed_history() -> bool {
    world_const_bool("OPT_TEMPORAL_PACKED_HISTORY")
}

/// Replace the text from `start` through `end` (marker comments) with `with`.
fn swap_block(src: &str, start: &str, end: &str, with: &str) -> String {
    let a = src.find(start).expect("block start");
    let b = src[a..].find(end).expect("block end") + a + end.len();
    format!("{}{}{}", &src[..a], with, &src[b..])
}

/// temporal.wgsl with the history IO matching the history format.
pub fn temporal() -> String {
    temporal_variant(packed_history())
}

fn temporal_variant(packed: bool) -> String {
    if packed {
        swap_block(TEMPORAL, "// HISTORY IO {", "// HISTORY IO }", TEMPORAL_PACKED_IO)
    } else {
        TEMPORAL.to_string()
    }
}

/// present.wgsl with the source matching the history format.
pub fn present() -> String {
    present_variant(packed_history())
}

fn present_variant(packed: bool) -> String {
    if packed {
        swap_block(PRESENT, "// SOURCE IO {", "// SOURCE IO }", PRESENT_PACKED_IO)
    } else {
        PRESENT.to_string()
    }
}

/// primary.wgsl as built: with OPT_REUSE_TILES off, the depth reuse code
/// (workgroup memory, barrier, reach bindings) is left out of the text, not
/// just behind a false constant.
pub fn primary() -> String {
    primary_variant(world_const_bool("OPT_REUSE_TILES"))
}

const PRIMARY_PLAIN_MAIN: &str = "@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x < frame.width && gid.y < frame.height) {
        _ = shade_pixel(gid.xy);
    }
}
";

fn primary_variant(reuse: bool) -> String {
    if reuse {
        return PRIMARY.to_string();
    }
    let s = swap_block(PRIMARY, "// REUSE {", "// REUSE }", "");
    let s = swap_block(&s, "// MAIN {", "// MAIN }", PRIMARY_PLAIN_MAIN);
    swap_block(&s, "// REUSE CALL {", "// REUSE CALL }", "")
}

/// shadow.wgsl; the lookup of smooth figures is in the text only when
/// there are some, because unused code slows the walk.
pub fn shadow(people: bool) -> String {
    if people {
        format!("{SMOOTH_PEOPLE}\n{SMOOTH_SHADOW}\n{SHADOW}")
    } else {
        swap_all(SHADOW, "// PEOPLE {", "// PEOPLE }", "")
    }
}

/// Draws smooth figures as they are seen (a whole module).
pub fn smooth_draw() -> String {
    format!("{SMOOTH_PEOPLE}\n{SMOOTH_DRAW}")
}

/// Draws smooth figures as the sun sees them (a whole module).
pub fn smooth_cast() -> String {
    format!(
        "{SMOOTH_PEOPLE}\n{}",
        swap_block(SMOOTH_DRAW, "// CAST {", "// CAST }", SMOOTH_CAST)
    )
}

/// Lights smooth figures.
pub fn smooth_light() -> String {
    let from = SHADE.find("// SKY {").expect("sky start");
    let to = SHADE.find("// SKY }").expect("sky end");
    let sky = &SHADE[from..to];
    let gi = gi_lib_ambient_only();
    format!("{LIGHT}\n{gi}\n{SMOOTH_PEOPLE}\n{sky}\n{SMOOTH_SHADOW}\n{SMOOTH_LIGHT}")
}

/// Light round about each smooth figure.
pub fn smooth_probe(gi_quality: u32) -> String {
    let (gi, body) = if gi_quality == 0 {
        let from = GI.find("fn gi_sky(").expect("gi sky");
        let to = from + GI[from..].find("\n}").expect("its end") + 2;
        let lib = format!("{}\n{}", gi_lib_ambient_only(), &GI[from..to]);
        (lib, swap_all(SMOOTH_PROBE, "// GI {", "// GI }", ""))
    } else {
        (gi_lib(), SMOOTH_PROBE.to_string())
    };
    format!("{LIGHT}\n{gi}\n{SMOOTH_PEOPLE}\n{body}")
}

/// Every `start`..`end` block replaced by `with`.
fn swap_all(src: &str, start: &str, end: &str, with: &str) -> String {
    let mut s = src.to_string();
    while s.contains(start) {
        s = swap_block(&s, start, end, with);
    }
    s
}

/// Slots in the light cache's hash table (a power of two). 2^18 slots
/// hold the cells of about a quarter of a million surface patches: 9 MB.
pub const GI_SLOTS: u32 = 1 << 18;

/// The light cache library (gi.wgsl) with its table size.
fn gi_lib() -> String {
    GI.replace(
        "const GI_SLOT_MASK: u32 = 262143u;",
        &format!("const GI_SLOT_MASK: u32 = {}u;", GI_SLOTS - 1),
    )
}

/// Light cache update tile edge in pixels for a GI quality
/// (Settings::gi_quality): one ray per tile per frame.
pub fn gi_tile(gi_quality: u32) -> u32 {
    if gi_quality >= 2 { 4 } else { 8 }
}

/// Light cache lookups per shaded pixel for a GI quality. Each lookup
/// lands in a jittered neighbouring cell; more taps blur the cells
/// together sooner, at the cost of hash probes in the shading pass.
pub fn gi_taps(gi_quality: u32) -> u32 {
    if gi_quality >= 2 { 2 } else { 1 }
}

/// shade.wgsl for a water quality (Settings::water_quality) and a GI
/// quality (Settings::gi_quality): the traced reflection, below water
/// quality 1 all water shading, and at GI quality 0 the light cache are
/// cut out of the text so they cost nothing when off.
///
/// The surface library (surface.wgsl) comes first.
pub fn shade(settings: &voxel_core::Settings) -> String {
    let (water_quality, gi_quality) = (settings.water_quality, settings.gi_quality);
    let mut s = SHADE.replace(
        "const WATER_ON: bool = true;",
        &format!("const WATER_ON: bool = {};", water_quality >= 1),
    );
    if water_quality < 2 {
        s = swap_block(&s, "// WATER TRACE {", "// WATER TRACE }", "");
    }
    let mut out = format!("{LIGHT}\n{}\n", surface(settings));
    if gi_quality == 0 {
        s = swap_all(&s, "// GI {", "// GI }", "");
        // gi_ambient is still used by the debug view.
        out.push_str(&gi_lib_ambient_only());
    } else {
        out.push_str(&gi_lib().replace(
            "const GI_TAPS: u32 = 2u;",
            &format!("const GI_TAPS: u32 = {}u;", gi_taps(gi_quality)),
        ));
    }
    out.push('\n');
    out.push_str(AO);
    out.push('\n');
    out.push_str(&s);
    out
}

/// Without the light cache: only its constant-ambient helper, and no
/// bindings in group 2.
fn gi_lib_ambient_only() -> String {
    "fn gi_ambient(n: vec3<f32>) -> vec3<f32> {\n    return light.ambient_sky * (0.65 + 0.35 * n.y) + light.ambient_ground * (0.5 - 0.5 * n.y);\n}\n".to_string()
}

/// The surface library (surface.wgsl): `surface_at`, with textures and
/// rounded light cut out of the text when the settings turn them off.
pub fn surface(settings: &voxel_core::Settings) -> String {
    let mut s = SURFACE.to_string();
    if settings.texture_size == 0 {
        s = swap_all(&s, "// TEX {", "// TEX }", "");
    }
    if settings.round_light < 2 {
        s = swap_all(&s, "// ROUND WORLD {", "// ROUND WORLD }", "    return 0u;");
        s = s.replace("const ROUND_WORLD: bool = true;", "const ROUND_WORLD: bool = false;");
    }
    if settings.round_light == 0 {
        s = swap_all(&s, "// ROUND {", "// ROUND }", "");
    }
    s
}

/// The light cache update pass (gi_update.wgsl) for a GI quality.
pub fn gi_update(gi_quality: u32) -> String {
    let body = GI_UPDATE.replace(
        "const GI_TILE: u32 = 8u;",
        &format!("const GI_TILE: u32 = {}u;", gi_tile(gi_quality)),
    );
    format!("{LIGHT}\n{}\n{body}", gi_lib())
}

/// The light cache resolve pass (gi_resolve.wgsl).
pub fn gi_resolve() -> String {
    format!("{LIGHT}\n{}\n{GI_RESOLVE}", gi_lib())
}

/// The emitter list pass (gi_emitters.wgsl).
pub fn gi_emitters() -> String {
    format!("{LIGHT}\n{}\n{GI_EMITTERS}", gi_lib())
}

/// Finding and lighting strands (strands_gather.wgsl) for a GI quality.
pub fn strands_gather(gi_quality: u32) -> String {
    if gi_quality == 0 {
        let body = swap_all(STRANDS_GATHER, "// GI {", "// GI }", "");
        return format!("{LIGHT}\n{STRANDS}\n{body}");
    }
    format!("{LIGHT}\n{}\n{STRANDS}\n{STRANDS_GATHER}", gi_lib())
}

/// Drawing strands (strands_draw.wgsl), with the sky and fog of shade.wgsl.
pub fn strands_draw() -> String {
    let a = SHADE.find("// SKY {").expect("sky block");
    let b = SHADE.find("// SKY }").expect("sky block end");
    format!("{LIGHT}\n{}\n{STRANDS}\n{STRANDS_DRAW}", &SHADE[a..b])
}

/// Emitter table slots and list capacity (gi.wgsl GI_EMIT_SLOTS,
/// GI_EMIT_LIST), for the buffer sizes.
pub const GI_EMIT_SLOTS: u32 = 4096;
pub const GI_EMIT_LIST: u32 = 1024;

/// Every module by name and its full source, for validation tests and the
/// Metal translation check.
pub fn all() -> Vec<(&'static str, String)> {
    let with = |water_quality, gi_quality| voxel_core::Settings {
        water_quality,
        gi_quality,
        ..voxel_core::Settings::preset(voxel_core::settings::Preset::M1)
    };
    let mut v = vec![
        ("volume_init", with_common(VOLUME_INIT)),
        ("calibrate", with_common(CALIBRATE)),
        // Both history formats, whichever OPT_TEMPORAL_PACKED_HISTORY picks.
        ("present", with_common(&present_variant(false))),
        ("present packed", with_common(&present_variant(true))),
        ("bloom", with_common(BLOOM)),
    ];
    v.push(("beam", with_world(BEAM)));
    v.push(("shadow", with_world(&shadow(false))));
    v.push(("shadow with figures", with_world(&shadow(true))));
    v.push(("smooth draw", smooth_draw()));
    v.push(("smooth cast", smooth_cast()));
    v.push(("smooth light", with_world(&smooth_light())));
    v.push(("smooth probe", with_world(&smooth_probe(1))));
    v.push(("smooth probe gi 0", with_world(&smooth_probe(0))));
    v.push(("primary", with_world(&primary_variant(false))));
    v.push(("primary reuse", with_world(&primary_variant(true))));
    for q in 0..3 {
        v.push((
            ["shade water 0", "shade water 1", "shade water 2"][q as usize],
            with_world(&shade(&with(q, 1))),
        ));
    }
    v.push(("shade gi 0", with_world(&shade(&with(1, 0)))));
    v.push(("shade gi 2", with_world(&shade(&with(2, 2)))));
    v.push((
        "shade round world",
        with_world(&shade(&voxel_core::Settings {
            round_light: 2,
            ..with(1, 1)
        })),
    ));
    v.push((
        "shade plain surfaces",
        with_world(&shade(&voxel_core::Settings {
            texture_size: 0,
            round_light: 0,
            ..with(1, 1)
        })),
    ));
    v.push(("gi update", with_world(&gi_update(1))));
    v.push(("gi resolve", with_world(&gi_resolve())));
    v.push(("gi emitters", with_world(&gi_emitters())));
    v.push(("strands gather", with_world(&strands_gather(1))));
    v.push(("strands gather gi 0", with_world(&strands_gather(0))));
    v.push(("strands args", with_common(STRANDS_ARGS)));
    v.push(("strands draw", with_world(&strands_draw())));
    v.push(("strands seed", with_world(STRANDS_SEED)));
    v.push(("temporal", with_world(&temporal_variant(false))));
    v.push(("temporal packed", with_world(&temporal_variant(true))));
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

/// Safety code wgpu adds to every shader. The engine keeps the index clamps
/// and leaves out the loop counters and division guards, which took 1 to
/// 2 ms a frame on an M1. VOXEL_SHADER_CHECKS=all or =none compares.
fn runtime_checks() -> wgpu::ShaderRuntimeChecks {
    match std::env::var("VOXEL_SHADER_CHECKS").as_deref() {
        Ok("none") => wgpu::ShaderRuntimeChecks::unchecked(),
        Ok("all") => wgpu::ShaderRuntimeChecks::checked(),
        _ => wgpu::ShaderRuntimeChecks {
            bounds_checks: true,
            ..wgpu::ShaderRuntimeChecks::unchecked()
        },
    }
}

fn build(device: &wgpu::Device, label: &str, source: String) -> wgpu::ShaderModule {
    let desc = wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    };
    // SAFETY: only the engine's own shaders come through here. Every loop
    // in them ends (step limits, fixed counts), no divisor can be zero and
    // indices are clamped.
    unsafe { device.create_shader_module_trusted(desc, runtime_checks()) }
}

pub fn module(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    build(device, label, with_common(body))
}

pub fn world_module(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    build(device, label, with_world(body))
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

    #[test]
    fn packed_history_io_blocks_swap() {
        use super::*;
        for (src, start, end, with) in [
            (TEMPORAL, "// HISTORY IO {", "// HISTORY IO }", TEMPORAL_PACKED_IO),
            (PRESENT, "// SOURCE IO {", "// SOURCE IO }", PRESENT_PACKED_IO),
        ] {
            let s = swap_block(src, start, end, with);
            assert!(s.contains(with) && !s.contains(start) && !s.contains(end));
        }
    }
}
