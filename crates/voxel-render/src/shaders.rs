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
const MEDIA: &str = include_str!("../shaders/media.wgsl");
const CLEAR_WALK: &str = include_str!("../shaders/clear_walk.wgsl");
const MEDIUM_WALK: &str = include_str!("../shaders/medium_walk.wgsl");
const MATERIAL_AT: &str = include_str!("../shaders/material_at.wgsl");
const MEDIUM: &str = include_str!("../shaders/medium.wgsl");
const CLEAR: &str = include_str!("../shaders/clear.wgsl");
const UNDER: &str = include_str!("../shaders/under.wgsl");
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
const FLARE_DRAW: &str = include_str!("../shaders/flare_draw.wgsl");
const FLARE_SHAPES: &str = include_str!("../shaders/flare_shapes.wgsl");
const FLARE_REAL: &str = include_str!("../shaders/flare_real.wgsl");
const FLARE_SCREEN: &str = include_str!("../shaders/flare_screen.wgsl");
const FLARE_BACKDROP: &str = include_str!("../shaders/flare_backdrop.wgsl");
const FLARE_BODY: &str = include_str!("../shaders/flare_body.wgsl");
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
        return format!("{AO}\n{PRIMARY}");
    }
    let s = swap_block(PRIMARY, "// REUSE {", "// REUSE }", "");
    let s = swap_block(&s, "// MAIN {", "// MAIN }", PRIMARY_PLAIN_MAIN);
    swap_block(&s, "// REUSE CALL {", "// REUSE CALL }", "")
}

/// Replace marker comments (each must be there exactly once). Some marks
/// span lines, and a Windows checkout may end them with CR LF.
fn fill(src: &str, marks: &[(&str, &str)]) -> String {
    let mut s = src.replace("\r\n", "\n");
    for (mark, with) in marks {
        assert_eq!(s.matches(mark).count(), 1, "shader marker '{mark}'");
        s = s.replace(mark, with);
    }
    s
}

/// The walk's steps through a see-through cell: each kind of solid cell
/// notes its size (and a brick its box hint), so the walk can cross it like
/// an empty one.
const CELL_MARKS: [(&str, &str); 6] = [
    ("// CLEAR VARS", "var csize = 1;\nvar cbox = 0u;"),
    ("// CLEAR SIZE 256", "csize = 256;"),
    ("// CLEAR SIZE 64", "csize = 64;"),
    ("// CLEAR SIZE 8", "csize = 8;\ncbox = br;"),
    ("// CLEAR SIZE 1\n", "csize = same_block(brick, vc);\n"),
    (
        "// CLEAR BOX",
        "if (cbox != 0u) {
            lo -= solid_reach(cbox, 1u);
            hi += solid_reach(cbox, 0u);
            cbox = 0u;
        }",
    ),
];

/// world.wgsl with rays that pass through see-through materials, gathering
/// what they do to the light (clear_walk.wgsl), instead of stopping there.
fn through_world() -> String {
    let w = fill(&world_source(), &CELL_MARKS);
    let w = fill(
        &w,
        &[
            (
                "// CLEAR WALK",
                "if (solid && is_clear(mat)) {
            clear_enter(mat, t * vs);
            solid = false;
            size = csize;
            hint = 0u;
        } else if (!solid) {
            clear_enter(0u, t * vs);
        }",
            ),
            ("// CLEAR START", "clear_start();"),
            ("// CLEAR END HIT", "clear_enter(0u, h.t);"),
            ("// CLEAR END MISS", "clear_enter(0u, min(t, t_max));"),
            ("// CLEAR OBJ CELL", "var pane = 0u;"),
            ("// CLEAR OBJ STEP", "clear_enter(pane, t);"),
            ("// CLEAR OBJ END", "clear_enter(0u, min(t, t_end));"),
        ],
    );
    let w = fill(
        &w,
        &[
            (
                "// CLEAR OBJ {",
                "if (is_clear(mat)) {\n pane = mat;\n } else {\n clear_enter(0u, t);",
            ),
            ("// CLEAR OBJ }", "}"),
        ],
    );
    format!("{MEDIA}\n{CLEAR_WALK}\n{w}")
}

/// world.wgsl for a camera inside a see-through material: rays pass
/// through that material until they first leave it (medium_walk.wgsl).
fn submerged_world() -> String {
    let w = fill(&world_source(), &CELL_MARKS);
    let w = fill(
        &w,
        &[
            (
                "// CLEAR WALK",
                "if (solid && medium_pass(mat)) {
            solid = false;
            size = csize;
            hint = 0u;
        } else if (!solid) {
            medium_leave(t * vs);
        }",
            ),
            ("// CLEAR START", "clear_start();"),
        ],
    );
    format!("{MEDIA}\n{MEDIUM_WALK}\n{w}")
}

/// See-through voxels do not darken the corners next to them.
const AO_MARK: (&str, &str) = (
    "// CLEAR AO",
    // Shade needs not ask while nothing of the kind is in view (words of
    // medium.wgsl: the camera's own medium, and what the last frame saw).
    "if (s && (medium[6] | medium[7]) != 0u) {
        var m = 0u;
        if (b.state == 3u || any((ip >> vec3<u32>(3u)) != b.cell)) {
            m = material_at(level, ip);
        } else if (b.state == 2u) {
            m = material_of(b.index, cell512(ip & vec3<i32>(7)));
        } else {
            m = b.index;
        }
        s = !is_clear(m);
    }",
);

/// Full source of the primary pass for a submerged camera.
pub fn primary_submerged() -> String {
    let body = fill(
        &primary(),
        &[(
            "// SUBMERGED STEPS",
            "steps = pack2x16float(vec2<f32>(min(cl_exit, 65000.0), 0.0)) & 0xffffu;",
        )],
    );
    source(&submerged_world(), &body)
}

/// Full source of the pass that tells whether the camera is inside a
/// see-through material (medium.wgsl).
pub fn medium() -> String {
    with_world(&format!("{MATERIAL_AT}\n{MEDIUM}"))
}

/// Full source of the shadow pass; with `see_through`, sunlight passes
/// through water and glass. The lookup of smooth figures is in the text only
/// when there are `people`, because unused code slows the walk.
pub fn shadow(see_through: bool, people: bool) -> String {
    let body = with_people(SHADOW, people);
    if !see_through {
        return with_world(&body);
    }
    source(
        &through_world(),
        &fill(&body, &[("// CLEAR SHADOW\n    return 1.0;", "return shadow_pack(cl_through);")]),
    )
}

/// `body` with its lookups of smooth figures, or without them.
fn with_people(body: &str, people: bool) -> String {
    if people {
        format!("{SMOOTH_PEOPLE}\n{SMOOTH_SHADOW}\n{body}")
    } else {
        swap_all(body, "// PEOPLE {", "// PEOPLE }", "")
    }
}

/// Full source of the clear pass: shade.wgsl's functions with clear.wgsl's
/// main; `people`: with smooth figures.
pub fn clear(settings: &voxel_core::Settings, people: bool) -> String {
    let (water_quality, gi_quality) = (settings.water_quality, settings.gi_quality);
    let body = shade_body(&voxel_core::Settings {
        water_quality: water_quality.min(1),
        ..settings.clone()
    });
    let mut c = CLEAR.replace(
        "const CLEAR_REFLECT: bool = true;",
        &format!("const CLEAR_REFLECT: bool = {};", water_quality >= 2),
    );
    if gi_quality == 0 {
        c = swap_all(&c, "// GI {", "// GI }", "");
    }
    let body = round_past_clear(settings, &swap_block(&body, "// MAIN {", "// MAIN }", &c));
    let body = with_people(&fill(&body, &[AO_MARK]), people);
    source(&through_world(), &format!("{MATERIAL_AT}\n{UNDER}\n{body}"))
}

/// Water and glass do not round the ground next to them (surface.wgsl);
/// where a brick holds both, faces there stay flat. Only looked at while
/// something see-through is in view (as of the last frame), so scenes without
/// any do not pay.
fn round_past_clear(settings: &voxel_core::Settings, body: &str) -> String {
    if settings.round_light < 2 {
        return body.to_string();
    }
    let s = fill(
        body,
        &[
            (
                "// CLEAR SPOT",
                "var part = 0u;
    if (medium[7] != 0u) {
        part = clear_part(r);
    }
    if (part == 1u) {
        return 0u;
    }
    spot_flat = spot_flat || part == 2u;",
            ),
            // Start afresh for the next spot (clear.wgsl looks up two, which
            // may be on different levels).
            (
                "// CLEAR FLAT",
                "spot_sector_at = vec3<i32>(2147483647);
    if (spot_flat) {
        spot_flat = false;
        return s.face;
    }",
            ),
        ],
    );
    format!("var<private> spot_flat: bool = false;\n{s}")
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

/// Lights smooth figures (a whole module). With `see_through` it also
/// writes down for the clear pass which stand behind water or glass and
/// which in front, sunlight comes through both, and a camera under water
/// sees them through it.
pub fn smooth_light(see_through: bool) -> String {
    let from = SHADE.find("// SKY {").expect("sky start");
    let to = SHADE.find("// SKY }").expect("sky end");
    let sky = &SHADE[from..to];
    let gi = gi_lib_ambient_only();
    let lib = format!("{LIGHT}\n{gi}\n{SMOOTH_PEOPLE}\n{sky}\n{SMOOTH_SHADOW}");
    if !see_through {
        return with_world(&format!("{lib}\n{SMOOTH_LIGHT}"));
    }
    let from = SHADE.find("fn wave_slope(").expect("waves");
    let to = from + SHADE[from..].find("\n}").expect("their end") + 2;
    let waves = &SHADE[from..to];
    let under = fill(UNDER, &[("@binding(9)", "@binding(14)")]);
    let body = fill(
        SMOOTH_LIGHT,
        &[
            (
                "// SEE-THROUGH FIGURE",
                "var back = false;
    if (gid.x < frame.width && gid.y < frame.height) {
        if (t < 0.0 && frame.debug_view == 0u) {
            let id = textureLoad(id_in, c, 0).x;
            back = id_face(id) < 6u && (bitcast<u32>(mat_table[id_material(id)].base.w) & MAT_SEE_THROUGH) != 0u;
        }
        textureStore(figures_out, c, vec4<f32>(0.0, 0.0, 0.0, select(0.0, -1.0, t > 0.0)));
        if (back) {
            t = -t;
        }
    }",
            ),
            ("// CLEAR FIGURE SUN", "lit *= clear_grey(cl_through);"),
            (
                "// SEE-THROUGH OUT",
                "if (back) {
        textureStore(figures_out, c, vec4<f32>(col, min(t, 65504.0)));
        return;
    }
    if (medium[6] != 0u && frame.debug_view == 0u) {
        col = under(col, d, t, textureLoad(steps_in, c, 0).x);
    }",
            ),
        ],
    );
    let slots = "@group(1) @binding(11) var id_in: texture_2d<u32>;
@group(1) @binding(12) var steps_in: texture_2d<u32>;
@group(1) @binding(13) var figures_out: texture_storage_2d<rgba16float, write>;";
    source(&through_world(), &format!("{lib}\n{waves}\n{slots}\n{under}\n{body}"))
}

/// Lights the glass of smooth figures (a whole module) into a layer of its
/// own, to be laid over the picture: what it mirrors in full, its own
/// colour as far as it is solid.
pub fn smooth_glass() -> String {
    let body = fill(
        SMOOTH_LIGHT,
        &[
            ("// SEE-THROUGH FIGURE", "textureStore(colour_out, c, vec4<f32>(0.0));"),
            ("    // DENT\n    let dent = ex.w;", "    let dent = 1.0;\n    let solid = ex.w;"),
            (
                "// GLASS",
                "let own_light = select(albedo * (light.sun_colour * (max(nl, 0.0) * lit) + amb), col, drawn);
    let mirrored = max(col - own_light, vec3<f32>(0.0));
    let cover = solid + (1.0 - solid) * sheen_all(vec3<f32>(0.04), rough, nv).x;
    let haze = fog_amount(t, d);
    // Clear glass scatters next to nothing: it tints and darkens.
    let scattered = solid * mix(0.3, 1.0, smoothstep(0.35, 0.85, solid));
    let laid = mix(own_light * scattered + mirrored, fog_colour(d, haze.y) * cover, haze.x);
    if (frame.debug_view == 0u) {
        textureStore(colour_out, c, vec4<f32>(laid, cover));
    }
    if (t > 0.0) {
        return;
    }",
            ),
        ],
    );
    let from = SHADE.find("// SKY {").expect("sky start");
    let to = SHADE.find("// SKY }").expect("sky end");
    let gi = gi_lib_ambient_only();
    let sky = &SHADE[from..to];
    with_world(&format!("{LIGHT}\n{gi}\n{SMOOTH_PEOPLE}\n{sky}\n{SMOOTH_SHADOW}\n{body}"))
}

/// Lays that layer over the picture (a whole module).
pub const SMOOTH_LAY: &str = "@group(0) @binding(0) var layer: texture_2d<f32>;
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1), 0.0, 1.0);
}
@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(layer, vec2<i32>(at.xy), 0);
}
";

/// Light round about each smooth figure (a whole module); with
/// `see_through` it comes through water and glass.
pub fn smooth_probe(gi_quality: u32, see_through: bool) -> String {
    let (gi, body) = if gi_quality == 0 {
        let from = GI.find("fn gi_sky(").expect("gi sky");
        let to = from + GI[from..].find("\n}").expect("its end") + 2;
        let lib = format!("{}\n{}", gi_lib_ambient_only(), &GI[from..to]);
        (lib, swap_all(SMOOTH_PROBE, "// GI {", "// GI }", ""))
    } else {
        (gi_lib(), SMOOTH_PROBE.to_string())
    };
    let lib = format!("{LIGHT}\n{gi}\n{SMOOTH_PEOPLE}");
    if !see_through {
        return with_world(&format!("{lib}\n{body}"));
    }
    let mut marks = vec![
        (
            "// CLEAR PROBE SUN\n    return select(1.0, 0.0, h.hit);",
            "return select(clear_grey(cl_through), 0.0, h.hit);",
        ),
        ("// CLEAR PROBE RAY", "let through = cl_through;\n let media = cl_body;"),
        ("// CLEAR PROBE THROUGH", "c = c * through + media * light.ambient_sky;"),
    ];
    if gi_quality > 0 {
        marks.push((
            "// CLEAR PROBE LAMP\n                    shine = min(e.glow",
            "shine = min(e.glow * cl_through",
        ));
    }
    source(&through_world(), &format!("{lib}\n{}", fill(&body, &marks)))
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
/// cut out of the text so they cost nothing when off. With `see_through`
/// liquids and see-through solids are left to the clear pass.
pub fn shade(settings: &voxel_core::Settings) -> String {
    if !settings.see_through {
        return with_world(&format!("{MEDIA}\n{}", shade_body(settings)));
    }
    let settings = &voxel_core::Settings {
        water_quality: 0,
        ..settings.clone()
    };
    let body = fill(
        &round_past_clear(settings, &shade_body(settings)),
        &[
            AO_MARK,
            (
                "// SEE-THROUGH SKIP",
                // Any such pixel sizes the clear pass's dispatch (all write the
                // same number).
                "if ((packed & MAT_SEE_THROUGH) != 0u && frame.debug_view == 0u) {
            medium[8] = (frame.width + 15u) / 16u;
            return;
        }",
            ),
            (
                "// SEE-THROUGH MEDIUM",
                "if (medium[6] != 0u && frame.debug_view == 0u) {\n col = under(col, d, t, steps_obj);\n }",
            ),
        ],
    );
    let under = fill(UNDER, &[("var<storage, read> medium", "var<storage, read_write> medium")]);
    with_world(&format!("{MEDIA}\n{MATERIAL_AT}\n{under}\n{body}"))
}

/// [`shade`] for ordinary frames: without the debug views and the drawn
/// look.
pub fn shade_lean(settings: &voxel_core::Settings) -> String {
    swap_all(&shade(settings), "// EXTRA {", "// EXTRA }", "")
}

/// The surface library (surface.wgsl), light and shade.wgsl.
fn shade_body(settings: &voxel_core::Settings) -> String {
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
    "fn gi_ambient(n: vec3<f32>) -> vec3<f32> {\n    return light.ambient_sky * (0.65 + 0.35 * n.y) + light.ambient_ground * (0.5 - 0.5 * n.y);\n}\nfn gi_rand3(a: u32, b: u32, seed: u32) -> vec3<f32> {\n    return vec3<f32>(0.5);\n}\n".to_string()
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

/// Full source of the light cache update pass (gi_update.wgsl) for a GI
/// quality; with `see_through`, light passes through water and glass and
/// the cache also learns the surfaces seen behind them. `dark`: closed
/// rooms get only the light that finds its way in (`Lighting::room_light`).
pub fn gi_update(gi_quality: u32, see_through: bool, dark: bool) -> String {
    let body = GI_UPDATE.replace(
        "const GI_TILE: u32 = 8u;",
        &format!("const GI_TILE: u32 = {}u;", gi_tile(gi_quality)),
    );
    let body = if dark {
        let two = body.replace("const GI_RAYS: u32 = 1u;", "const GI_RAYS: u32 = 2u;");
        assert_ne!(two, body, "gi_update.wgsl's GI_RAYS");
        two
    } else {
        body
    };
    let body = format!("{LIGHT}\n{}\n{body}", gi_lib());
    if !see_through {
        return with_world(&body);
    }
    let body = fill(
        &body,
        &[
            (
                "// CLEAR GI SUN\n    return select(1.0, 0.0, h.hit);",
                "return select(clear_grey(cl_through), 0.0, h.hit);",
            ),
            ("// CLEAR GI EMITTER\n", "let through = cl_through;\n"),
            (
                "return e.glow * (1.5 * e.radius * e.radius / d2 * cosn * e.weight);",
                "return e.glow * through * (1.5 * e.radius * e.radius / d2 * cosn * e.weight);",
            ),
            (
                "// CLEAR GI PIXEL",
                "let m1 = bitcast<u32>(mat_table[material].base.w);
    // The cache learns the surface behind; a glowing pane counts as the
    // lamp it is.
    if (is_clear(material) && ((m1 >> 8u) & 255u) == 0u) {
        var bp: RayParams;
        bp.cone0 = frame.cone0 + frame.cone_slope * t;
        bp.cone_slope = frame.cone_slope;
        bp.noise = 0.0;
        bp.max_steps = 128u;
        bp.crossfade = false;
        bp.cone_lod = true;
        bp.beam = false;
        bp.bias = 0.0;
        let b = trace(d * t, d, 0.0, MISS_T, level, bp);
        if (!b.hit) {
            return;
        }
        t += b.t;
        level = b.level;
        face = b.face;
        material = b.material;
    }",
            ),
            ("// CLEAR GI RAY", "let through = cl_through;\n    let media_body = cl_body;"),
            (
                "// CLEAR GI THROUGH",
                "radiance = radiance * through + media_body * light.ambient_sky;",
            ),
            ("// CLEAR GI SHARE", "share *= through;"),
        ],
    );
    source(&through_world(), &body)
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

/// [`strands_gather`] with sunlight that passes through water and glass.
pub fn strands_gather_through(gi_quality: u32) -> String {
    let body = fill(
        &strands_gather(gi_quality),
        &[("// CLEAR STRANDS\n    return 1.0;", "return clear_grey(cl_through);")],
    );
    source(&through_world(), &body)
}

/// Drawing strands (strands_draw.wgsl), with the sky and fog of shade.wgsl.
pub fn strands_draw() -> String {
    let a = SHADE.find("// SKY {").expect("sky block");
    let b = SHADE.find("// SKY }").expect("sky block end");
    format!("{LIGHT}\n{}\n{STRANDS}\n{STRANDS_DRAW}", &SHADE[a..b])
}

/// Drawing effects' shapes (flare_draw.wgsl, flare_shapes.wgsl and, for the
/// lifelike look, flare_real.wgsl).
pub fn flare_draw() -> String {
    format!("{FLARE_DRAW}\n{FLARE_SHAPES}\n{FLARE_REAL}")
}

/// What effects do to the whole picture (flare_screen.wgsl).
pub fn flare_screen() -> String {
    format!("{FLARE_SCREEN}\n{FLARE_BODY}")
}

/// A painted picture in the world's place (flare_backdrop.wgsl).
pub fn flare_backdrop() -> String {
    format!("{FLARE_BACKDROP}\n{FLARE_BODY}")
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
    let solid = |water_quality, gi_quality| voxel_core::Settings {
        see_through: false,
        ..with(water_quality, gi_quality)
    };
    let mut v = vec![
        ("volume_init", with_common(VOLUME_INIT)),
        ("calibrate", with_common(CALIBRATE)),
        // Both history formats, whichever OPT_TEMPORAL_PACKED_HISTORY picks.
        ("present", with_common(&present_variant(false))),
        ("present packed", with_common(&present_variant(true))),
        ("bloom", with_common(BLOOM)),
        ("flare draw", with_common(&flare_draw())),
        ("flare screen", with_common(&flare_screen())),
        ("flare backdrop", with_common(&flare_backdrop())),
    ];
    v.push(("beam", with_world(BEAM)));
    v.push(("shadow", shadow(false, false)));
    v.push(("shadow through", shadow(true, false)));
    v.push(("medium", medium()));
    v.push(("primary submerged", primary_submerged()));
    v.push(("clear 1", clear(&with(1, 1), false)));
    v.push(("clear 2", clear(&with(2, 2), false)));
    v.push(("clear gi 0", clear(&with(2, 0), false)));
    v.push(("shade see-through", shade(&with(2, 2))));
    v.push(("shade see-through gi 0", shade(&with(1, 0))));
    v.push(("gi update through", gi_update(1, true, false)));
    v.push(("gi update through, dark rooms", gi_update(1, true, true)));
    v.push(("clear with figures", clear(&with(2, 2), true)));
    v.push(("clear with figures gi 0", clear(&with(1, 0), true)));
    v.push(("shadow with figures", shadow(false, true)));
    v.push(("shadow with figures through", shadow(true, true)));
    v.push(("smooth draw", smooth_draw()));
    v.push(("smooth cast", smooth_cast()));
    v.push(("smooth light", smooth_light(false)));
    v.push(("smooth light through", smooth_light(true)));
    v.push(("smooth glass", smooth_glass()));
    v.push(("smooth lay", SMOOTH_LAY.into()));
    v.push(("smooth probe", smooth_probe(1, false)));
    v.push(("smooth probe gi 0", smooth_probe(0, false)));
    v.push(("smooth probe through", smooth_probe(1, true)));
    v.push(("smooth probe through gi 0", smooth_probe(0, true)));
    v.push(("primary", with_world(&primary_variant(false))));
    v.push(("primary reuse", with_world(&primary_variant(true))));
    for q in 0..3 {
        v.push((["shade water 0", "shade water 1", "shade water 2"][q as usize], shade(&solid(q, 1))));
    }
    v.push(("shade lean", shade_lean(&solid(1, 1))));
    v.push(("shade lean gi 0", shade_lean(&solid(1, 0))));
    v.push(("shade lean see-through", shade_lean(&with(1, 1))));
    v.push(("shade gi 0", shade(&solid(1, 0))));
    v.push(("shade gi 2", shade(&solid(2, 2))));
    v.push((
        "shade round world",
        shade(&voxel_core::Settings {
            round_light: 2,
            ..solid(1, 1)
        }),
    ));
    v.push((
        "shade see-through round world",
        shade(&voxel_core::Settings {
            round_light: 2,
            ..with(1, 1)
        }),
    ));
    v.push((
        "clear round world",
        clear(
            &voxel_core::Settings {
                round_light: 2,
                ..with(2, 2)
            },
            false,
        ),
    ));
    v.push((
        "shade plain surfaces",
        shade(&voxel_core::Settings {
            texture_size: 0,
            round_light: 0,
            ..solid(1, 1)
        }),
    ));
    v.push(("gi update", gi_update(1, false, false)));
    v.push(("gi update, dark rooms", gi_update(1, false, true)));
    v.push(("gi resolve", with_world(&gi_resolve())));
    v.push(("gi emitters", with_world(&gi_emitters())));
    v.push(("strands gather", with_world(&strands_gather(1))));
    v.push(("strands gather gi 0", with_world(&strands_gather(0))));
    v.push(("strands gather through", strands_gather_through(1)));
    v.push(("strands gather through gi 0", strands_gather_through(0)));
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
    source(&world_source(), body)
}

/// A whole module: common.wgsl, a version of world.wgsl and the pass.
fn source(world: &str, body: &str) -> String {
    let mut s = with_common(world);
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

/// A module from its full source ([`with_world`] or one of the passes
/// above that build their own).
pub fn full_module(device: &wgpu::Device, label: &str, source: String) -> wgpu::ShaderModule {
    build(device, label, source)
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
