//! Compute passes of the world frame: beam, primary, shadow, the light
//! cache (bounced light), shade and the temporal upscaler, with their
//! textures, buffers and bind groups.
//!
//! Group 0 (world: frame uniform + pools) is shared by every pass; group 1
//! holds each pass's images. Internal images are allocated at the largest
//! dynamic resolution and each frame renders into a sub-rectangle.

use std::sync::OnceLock;

use crate::gpu::GpuContext;
use crate::objects::ObjectsGpu;
use crate::shaders;
use crate::textures::Textures;
use crate::world::WorldGpu;

/// Beam prepass tile edge in pixels (4 or 8). Default 8; the environment
/// variable VOXEL_BEAM_TILE overrides it for A/B profiling.
pub fn beam_tile() -> u32 {
    static T: OnceLock<u32> = OnceLock::new();
    *T.get_or_init(|| match std::env::var("VOXEL_BEAM_TILE").ok().and_then(|v| v.parse().ok()) {
        Some(4) => 4,
        _ => 8,
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Uniform,
    Storage,
    StorageRw,
    Tex(wgpu::TextureSampleType),
    Depth,
    StoreTex(wgpu::TextureFormat),
    Sampler,
    TexArray,
}

/// The temporal history's format (OPT_TEMPORAL_PACKED_HISTORY).
pub fn history_format() -> wgpu::TextureFormat {
    if shaders::packed_history() {
        wgpu::TextureFormat::R32Uint
    } else {
        wgpu::TextureFormat::Rgba16Float
    }
}

fn layout(device: &wgpu::Device, label: &str, slots: &[Slot]) -> wgpu::BindGroupLayout {
    layout_for(device, label, wgpu::ShaderStages::COMPUTE, slots)
}

pub(crate) fn layout_for(device: &wgpu::Device, label: &str, visibility: wgpu::ShaderStages, slots: &[Slot]) -> wgpu::BindGroupLayout {
    let entries: Vec<wgpu::BindGroupLayoutEntry> = slots
        .iter()
        .enumerate()
        .map(|(i, s)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility,
            ty: match *s {
                Slot::Uniform => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                Slot::Storage => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                Slot::StorageRw => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                Slot::Tex(sample_type) => wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                Slot::TexArray => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                Slot::Depth => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                Slot::StoreTex(format) => wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                Slot::Sampler => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            },
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &entries,
    })
}

pub(crate) fn bind(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    res: &[wgpu::BindingResource<'_>],
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry> = res
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &entries,
    })
}

pub struct Image {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: (u32, u32),
}

impl Image {
    pub(crate) fn new(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | if format == wgpu::TextureFormat::Rgba16Float || format == wgpu::TextureFormat::R32Float {
                    // The strand passes draw into the colour and distance.
                    wgpu::TextureUsages::RENDER_ATTACHMENT
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        Self { texture, view, size }
    }
}

/// Images at internal (allocation) and output resolution.
pub struct Images {
    pub alloc: (u32, u32),
    pub output: (u32, u32),
    pub beam: Image,
    pub depth: [Image; 2],
    /// `depth` with grass, leaves and fur in front of it: what temporal
    /// reads on frames that draw strands.
    pub strand_depth: [Image; 2],
    pub id: Image,
    pub steps: Image,
    /// Ping-pong by frame parity: each frame reads the other (reuse).
    pub shadow: [Image; 2],
    pub colour: Image,
    pub history: [Image; 2],
    /// Per 8x8 pixel tile: the stretch its primary rays walked and found
    /// clear (x = smallest reach, y = largest start). Written by one frame,
    /// read by the next (depth reuse).
    pub reach: [Image; 2],
    /// Per 8x8 pixel tile: non-zero where the world may have changed since
    /// the last frame (R8Uint, written from the CPU).
    pub change_mask: Image,
}

/// Edge of the tiles of `Images::reach` and `Images::change_mask`, pixels
/// (one primary workgroup).
pub const REUSE_TILE: u32 = 8;

impl Images {
    fn new(device: &wgpu::Device, alloc: (u32, u32), output: (u32, u32)) -> Self {
        use wgpu::TextureFormat as F;
        let tiles = (alloc.0.div_ceil(beam_tile()), alloc.1.div_ceil(beam_tile()));
        let reuse_tiles = (alloc.0.div_ceil(REUSE_TILE), alloc.1.div_ceil(REUSE_TILE));
        let mask_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("change mask"),
            size: wgpu::Extent3d {
                width: reuse_tiles.0.max(1),
                height: reuse_tiles.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: F::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let mask_view = mask_texture.create_view(&Default::default());
        Self {
            alloc,
            output,
            beam: Image::new(device, "beam", tiles, F::R32Float),
            depth: [
                Image::new(device, "depth a", alloc, F::R32Float),
                Image::new(device, "depth b", alloc, F::R32Float),
            ],
            strand_depth: [
                Image::new(device, "strand depth a", alloc, F::R32Float),
                Image::new(device, "strand depth b", alloc, F::R32Float),
            ],
            id: Image::new(device, "surface id", alloc, F::R32Uint),
            steps: Image::new(device, "steps", alloc, F::R32Uint),
            shadow: [
                Image::new(device, "shadow a", (alloc.0.div_ceil(2), alloc.1.div_ceil(2)), F::Rg32Float),
                Image::new(device, "shadow b", (alloc.0.div_ceil(2), alloc.1.div_ceil(2)), F::Rg32Float),
            ],
            colour: Image::new(device, "colour", alloc, F::Rgba16Float),
            history: [
                Image::new(device, "history a", output, history_format()),
                Image::new(device, "history b", output, history_format()),
            ],
            reach: [
                Image::new(device, "reach a", reuse_tiles, F::Rg32Float),
                Image::new(device, "reach b", reuse_tiles, F::Rg32Float),
            ],
            change_mask: Image {
                texture: mask_texture,
                view: mask_view,
                size: reuse_tiles,
            },
        }
    }
}

struct Pass {
    pipeline: wgpu::ComputePipeline,
    layout1: wgpu::BindGroupLayout,
    /// One bind group per ping-pong parity.
    binds: Vec<wgpu::BindGroup>,
    /// Binds the light cache as group 2.
    gi: bool,
}

/// What lighting smooth figures reads and writes, in group 1.
fn smooth_light_slots() -> Vec<Slot> {
    let float = wgpu::TextureSampleType::Float { filterable: false };
    vec![
        Slot::Tex(float),
        Slot::Tex(float),
        Slot::Tex(float),
        Slot::Tex(float),
        Slot::Depth,
        Slot::Storage,
        Slot::Storage,
        Slot::Uniform,
        Slot::StoreTex(wgpu::TextureFormat::Rgba16Float),
        Slot::StoreTex(wgpu::TextureFormat::R32Float),
        Slot::Storage,
    ]
}

/// The glass of smooth figures: lit into a layer, laid over the picture.
struct SmoothGlass {
    light: wgpu::ComputePipeline,
    light_layout: wgpu::BindGroupLayout,
    lay: wgpu::RenderPipeline,
    lay_layout: wgpu::BindGroupLayout,
    layer: std::cell::RefCell<Image>,
}

/// What see-through materials need besides the usual passes.
struct SeeThrough {
    /// Draws the pixels whose first surface is see-through (clear.wgsl).
    clear: Pass,
    /// The same with smooth figures.
    clear_people: Pass,
    /// Finds out whether the camera is inside such a material.
    medium: Pass,
    /// Primary for a camera that is.
    submerged: wgpu::ComputePipeline,
    /// The passes for scenes without any (primary has one anyway).
    plain_shade: wgpu::ComputePipeline,
    plain_shade_lean: wgpu::ComputePipeline,
    plain_shadow: wgpu::ComputePipeline,
    plain_shadow_people: wgpu::ComputePipeline,
    plain_smooth_probe: wgpu::ComputePipeline,
    plain_smooth_light: wgpu::ComputePipeline,
    plain_gi: wgpu::ComputePipeline,
    /// medium.wgsl's answer: which primary pipeline runs, and the material.
    args: wgpu::Buffer,
}

/// The light cache's buffers (shaders/gi.wgsl): a hash table of
/// `shaders::GI_SLOTS` cell faces.
pub struct GiCache {
    keys: wgpu::Buffer,
    accum: wgpu::Buffer,
    vals: wgpu::Buffer,
    /// Emitter table and list (gi.wgsl emit_*).
    emit: [wgpu::Buffer; 4],
    pub(crate) layout: wgpu::BindGroupLayout,
    pub(crate) bind: wgpu::BindGroup,
    /// Settings::gi_quality: 0 = off (no passes, tiny buffers).
    pub quality: u32,
}

impl GiCache {
    fn new(device: &wgpu::Device, quality: u32) -> Self {
        let slots = if quality == 0 { 64 } else { shaders::GI_SLOTS as u64 };
        let buf = |label: &str, bytes: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let keys = buf("gi keys", slots * 4);
        let accum = buf("gi accum", slots * 16);
        let vals = buf("gi values", slots * 8);
        let es = shaders::GI_EMIT_SLOTS as u64;
        let emit = [
            buf("gi emitter keys", es * 4),
            buf("gi emitter data", es * 16),
            buf("gi emitter meta", es * 4),
            buf("gi emitter list", (shaders::GI_EMIT_LIST as u64 + 1) * 4),
        ];
        let layout = layout(device, "gi", &[Slot::StorageRw; 7]);
        let bind = bind(
            device,
            "gi",
            &layout,
            &[
                keys.as_entire_binding(),
                accum.as_entire_binding(),
                vals.as_entire_binding(),
                emit[0].as_entire_binding(),
                emit[1].as_entire_binding(),
                emit[2].as_entire_binding(),
                emit[3].as_entire_binding(),
            ],
        );
        Self {
            keys,
            accum,
            vals,
            emit,
            layout,
            bind,
            quality,
        }
    }

    /// Forget everything (new world, teleport, a picture that must not
    /// depend on earlier ones). Buffers start zeroed too.
    pub fn clear(&self, enc: &mut wgpu::CommandEncoder) {
        for b in [&self.keys, &self.accum, &self.vals].into_iter().chain(&self.emit) {
            enc.clear_buffer(b, 0, None);
        }
    }
}

pub struct WorldPasses {
    pub world_layout: wgpu::BindGroupLayout,
    pub world_bind: wgpu::BindGroup,
    pub frame_buffer: wgpu::Buffer,
    /// [`crate::frame::LightUniform`] for the shade pass.
    pub light_buffer: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// Surface textures: tint, slope, and how to read them.
    textures: ([wgpu::TextureView; 2], wgpu::Sampler),
    beam: Pass,
    primary: Pass,
    shadow: Pass,
    /// The shadow pass and the lighting for smooth figures.
    shadow_people: Pass,
    smooth_probe: Pass,
    smooth_light: Pass,
    /// Made when glass is first seen.
    smooth_glass: std::cell::OnceCell<SmoothGlass>,
    shade: Pass,
    /// Shade without the debug views and the drawn look.
    shade_lean: wgpu::ComputePipeline,
    /// Water and glass (Settings::see_through).
    see: Option<SeeThrough>,
    /// See [`Self::set_all_solid`].
    all_solid: bool,
    gi_update: Pass,
    /// Its pipelines for worlds with dark rooms, built when one is drawn:
    /// without and with the see-through walk.
    dark_gi: [OnceLock<wgpu::ComputePipeline>; 2],
    gi_resolve: Pass,
    gi_emitters: Pass,
    pub gi: GiCache,
    temporal: Pass,
    temporal_quad: bool,
    pub images: Images,
}

fn pipeline(
    ctx: &GpuContext,
    name: &str,
    source: String,
    world: &wgpu::BindGroupLayout,
    layout1: &wgpu::BindGroupLayout,
    gi: Option<&wgpu::BindGroupLayout>,
) -> wgpu::ComputePipeline {
    let device = &ctx.device;
    let module = shaders::full_module(device, name, source);
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(name),
        bind_group_layouts: &[Some(world), Some(layout1), gi],
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions {
            // clear.wgsl sets its own.
            zero_initialize_workgroup_memory: name != "clear",
            ..Default::default()
        },
        cache: None,
    })
}

impl WorldPasses {
    pub fn new(
        ctx: &GpuContext,
        world: &WorldGpu,
        objects: &ObjectsGpu,
        textures: &Textures,
        (alloc, output): ((u32, u32), (u32, u32)),
        settings: &voxel_core::Settings,
    ) -> Self {
        let (gi_quality, see_through) = (settings.gi_quality, settings.see_through);
        use wgpu::TextureFormat as F;
        use wgpu::TextureSampleType as T;
        let device = &ctx.device;
        // The strand passes read the world while drawing.
        let world_layout = layout_for(
            device,
            "world",
            wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::VERTEX_FRAGMENT,
            &[
                Slot::Uniform,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
                // Moving objects: instances + hierarchy, model bricks.
                Slot::Storage,
                Slot::Storage,
            ],
        );
        let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame uniform"),
            size: std::mem::size_of::<crate::frame::FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let light_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light uniform"),
            size: std::mem::size_of::<crate::frame::LightUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let world_bind = bind(
            device,
            "world",
            &world_layout,
            &[
                frame_buffer.as_entire_binding(),
                world.clip.as_entire_binding(),
                world.chunks.as_entire_binding(),
                world.sectors.as_entire_binding(),
                world.bricks.as_entire_binding(),
                world.brick_mats.as_entire_binding(),
                world.materials.as_entire_binding(),
                world.mat_table.as_entire_binding(),
                objects.meta.as_entire_binding(),
                objects.vox.as_entire_binding(),
            ],
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let packed = shaders::packed_history();
        let float = T::Float { filterable: false };
        let float_f = T::Float { filterable: true };
        let gi = GiCache::new(device, gi_quality);
        let mk_gi = |name: &str, source: String, slots: &[Slot], with_gi: bool| {
            let layout1 = layout(device, name, slots);
            Pass {
                pipeline: pipeline(ctx, name, source, &world_layout, &layout1, with_gi.then_some(&gi.layout)),
                layout1,
                binds: Vec::new(),
                gi: with_gi,
            }
        };
        let mk = |name: &str, body: &str, slots: &[Slot]| mk_gi(name, shaders::with_world(body), slots, false);
        let beam = mk("beam", shaders::BEAM, &[Slot::StoreTex(F::R32Float)]);
        let primary = mk(
            "primary",
            &shaders::primary(),
            &[
                Slot::StoreTex(F::R32Float),
                Slot::StoreTex(F::R32Uint),
                Slot::StoreTex(F::R32Uint),
                Slot::Tex(float),
                Slot::StoreTex(F::Rg32Float),
                Slot::Tex(float),
                Slot::Tex(T::Uint),
            ],
        );
        let shadow = mk_gi(
            "shadow",
            shaders::shadow(see_through, false),
            &[
                Slot::Tex(float),
                Slot::Tex(T::Uint),
                Slot::StoreTex(F::Rg32Float),
                Slot::Tex(T::Uint),
                Slot::Tex(float),
            ],
            false,
        );
        let shadow_people = mk_gi(
            "shadow with figures",
            shaders::shadow(see_through, true),
            &[
                Slot::Tex(float),
                Slot::Tex(T::Uint),
                Slot::StoreTex(F::Rg32Float),
                Slot::Tex(T::Uint),
                Slot::Tex(float),
                Slot::Depth,
                Slot::Storage,
            ],
            false,
        );
        let smooth_probe = mk_gi(
            "smooth probe",
            shaders::smooth_probe(gi_quality, see_through),
            &[Slot::Storage, Slot::Uniform, Slot::StorageRw],
            gi_quality > 0,
        );
        let mut light_slots = smooth_light_slots();
        if see_through {
            light_slots.extend([
                Slot::Tex(T::Uint),
                Slot::Tex(T::Uint),
                Slot::StoreTex(F::Rgba16Float),
                Slot::Storage,
            ]);
        }
        let smooth_light = mk_gi("smooth light", shaders::smooth_light(see_through), &light_slots, false);
        let mut shade_slots = vec![
            Slot::Tex(float),
            Slot::Tex(T::Uint),
            Slot::Tex(T::Uint),
            Slot::Tex(float),
            Slot::StoreTex(F::Rgba16Float),
            Slot::Uniform,
            Slot::TexArray,
            Slot::TexArray,
            Slot::Sampler,
        ];
        // The medium buffer, which shade also writes to.
        let mut clear_slots = shade_slots.clone();
        clear_slots.push(Slot::Storage);
        if see_through {
            shade_slots.push(Slot::StorageRw);
        }
        let shade = mk_gi("shade", shaders::shade(settings), &shade_slots, gi_quality > 0);
        let shade_as = |source: String| {
            let gi = (gi_quality > 0).then_some(&gi.layout);
            pipeline(ctx, "shade", source, &world_layout, &shade.layout1, gi)
        };
        let shade_lean = shade_as(shaders::shade_lean(settings));
        let no_clear = voxel_core::Settings {
            see_through: false,
            water_quality: 0,
            ..settings.clone()
        };
        // With GI off these two never run; build them anyway (cheap) so the
        // struct stays simple.
        let gi_update = mk_gi(
            "gi update",
            shaders::gi_update(gi_quality.max(1), see_through, false),
            &[Slot::Tex(float), Slot::Tex(T::Uint), Slot::Tex(T::Uint), Slot::Uniform],
            true,
        );
        let see = see_through.then(|| SeeThrough {
            clear: mk_gi("clear", shaders::clear(settings, false), &clear_slots, gi_quality > 0),
            clear_people: mk_gi(
                "clear",
                shaders::clear(settings, true),
                &[clear_slots.as_slice(), &[Slot::Tex(float), Slot::Depth, Slot::Storage]].concat(),
                gi_quality > 0,
            ),
            medium: mk_gi("medium", shaders::medium(), &[Slot::StorageRw], false),
            submerged: pipeline(
                ctx,
                "primary submerged",
                shaders::primary_submerged(),
                &world_layout,
                &primary.layout1,
                None,
            ),
            plain_shade: shade_as(shaders::shade(&no_clear)),
            plain_shade_lean: shade_as(shaders::shade_lean(&no_clear)),
            plain_shadow: pipeline(ctx, "shadow", shaders::shadow(false, false), &world_layout, &shadow.layout1, None),
            plain_shadow_people: pipeline(
                ctx,
                "shadow with figures",
                shaders::shadow(false, true),
                &world_layout,
                &shadow_people.layout1,
                None,
            ),
            plain_smooth_probe: pipeline(
                ctx,
                "smooth probe",
                shaders::smooth_probe(gi_quality, false),
                &world_layout,
                &smooth_probe.layout1,
                (gi_quality > 0).then_some(&gi.layout),
            ),
            plain_smooth_light: pipeline(
                ctx,
                "smooth light",
                shaders::smooth_light(false),
                &world_layout,
                &smooth_light.layout1,
                None,
            ),
            plain_gi: pipeline(
                ctx,
                "gi update",
                shaders::gi_update(gi_quality.max(1), false, false),
                &world_layout,
                &gi_update.layout1,
                Some(&gi.layout),
            ),
            args: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("medium"),
                size: 48,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        });
        let gi_resolve = mk_gi("gi resolve", shaders::with_world(&shaders::gi_resolve()), &[Slot::Uniform], true);
        let gi_emitters = mk_gi("gi emitters", shaders::with_world(&shaders::gi_emitters()), &[Slot::Uniform], true);
        let temporal = mk(
            "temporal",
            &shaders::temporal(),
            &[
                Slot::Tex(float_f),
                Slot::Tex(float),
                Slot::Tex(float),
                if packed { Slot::Tex(T::Uint) } else { Slot::Tex(float_f) },
                Slot::Sampler,
                Slot::StoreTex(history_format()),
            ],
        );
        let mut s = Self {
            world_layout,
            world_bind,
            frame_buffer,
            light_buffer,
            sampler,
            textures: (textures.views(), textures.sampler.clone()),
            beam,
            primary,
            shadow,
            shadow_people,
            smooth_probe,
            smooth_light,
            smooth_glass: Default::default(),
            shade,
            shade_lean,
            see,
            all_solid: false,
            gi_update,
            dark_gi: Default::default(),
            gi_resolve,
            gi_emitters,
            gi,
            temporal,
            temporal_quad: shaders::world_const_bool("OPT_TEMPORAL_QUAD"),
            images: Images::new(device, alloc, output),
        };
        s.rebind(ctx);
        s
    }

    /// Reallocate images (window resize or a new dynamic-resolution ceiling).
    pub fn resize(&mut self, ctx: &GpuContext, alloc: (u32, u32), output: (u32, u32)) {
        if alloc == self.images.alloc && output == self.images.output {
            return;
        }
        self.images = Images::new(&ctx.device, alloc, output);
        self.rebind(ctx);
    }

    /// Bind texture arrays that were made anew.
    pub fn set_textures(&mut self, ctx: &GpuContext, t: &Textures) {
        self.textures = (t.views(), t.sampler.clone());
        self.rebind(ctx);
    }

    fn rebind(&mut self, ctx: &GpuContext) {
        use wgpu::BindingResource::{Sampler, TextureView as V};
        let d = &ctx.device;
        let im = &self.images;
        self.beam.binds = vec![bind(d, "beam", &self.beam.layout1, &[V(&im.beam.view)])];
        // Index: depth parity + 2 * the reach image written.
        self.primary.binds = (0..4)
            .map(|i| {
                let (parity, reach) = (i % 2, i / 2);
                bind(
                    d,
                    "primary",
                    &self.primary.layout1,
                    &[
                        V(&im.depth[parity].view),
                        V(&im.id.view),
                        V(&im.steps.view),
                        V(&im.beam.view),
                        V(&im.reach[reach].view),
                        V(&im.reach[1 - reach].view),
                        V(&im.change_mask.view),
                    ],
                )
            })
            .collect();
        self.shadow.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "shadow",
                    &self.shadow.layout1,
                    &[
                        V(&im.depth[i].view),
                        V(&im.id.view),
                        V(&im.shadow[i].view),
                        V(&im.steps.view),
                        V(&im.shadow[1 - i].view),
                    ],
                )
            })
            .collect();
        let shade_binds = |layout: &wgpu::BindGroupLayout| {
            (0..2)
                .map(|i| bind(d, "shade", layout, &self.shade_resources(i)))
                .collect::<Vec<_>>()
        };
        let binds = shade_binds(&self.shade.layout1);
        let clear_binds = self.see.as_ref().map(|s| shade_binds(&s.clear.layout1));
        self.shade.binds = binds;
        if let Some(s) = &mut self.see {
            s.clear.binds = clear_binds.unwrap_or_default();
            s.medium.binds = vec![bind(d, "medium", &s.medium.layout1, &[s.args.as_entire_binding()])];
        }
        self.gi_update.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "gi update",
                    &self.gi_update.layout1,
                    &[
                        V(&im.depth[i].view),
                        V(&im.id.view),
                        V(&im.steps.view),
                        self.light_buffer.as_entire_binding(),
                    ],
                )
            })
            .collect();
        self.gi_resolve.binds = vec![bind(
            d,
            "gi resolve",
            &self.gi_resolve.layout1,
            &[self.light_buffer.as_entire_binding()],
        )];
        self.gi_emitters.binds = vec![bind(
            d,
            "gi emitters",
            &self.gi_emitters.layout1,
            &[self.light_buffer.as_entire_binding()],
        )];
        self.temporal.binds = (0..8)
            .map(|k| {
                // Bit 0: parity; bits 1 and 2: this and the last frame drew
                // strands.
                let i = k & 1;
                let now = if k & 2 != 0 { &im.strand_depth } else { &im.depth };
                let last = if k & 4 != 0 { &im.strand_depth } else { &im.depth };
                bind(
                    d,
                    "temporal",
                    &self.temporal.layout1,
                    &[
                        V(&im.colour.view),
                        V(&now[i].view),
                        V(&last[1 - i].view),
                        V(&im.history[1 - i].view),
                        Sampler(&self.sampler),
                        V(&im.history[i].view),
                    ],
                )
            })
            .collect();
    }

    /// What shade and clear read and write, by frame parity.
    fn shade_resources(&self, i: usize) -> Vec<wgpu::BindingResource<'_>> {
        use wgpu::BindingResource::{Sampler, TextureView as V};
        let im = &self.images;
        let mut res = vec![
            V(&im.depth[i].view),
            V(&im.id.view),
            V(&im.steps.view),
            V(&im.shadow[i].view),
            V(&im.colour.view),
            self.light_buffer.as_entire_binding(),
            V(&self.textures.0[0]),
            V(&self.textures.0[1]),
            Sampler(&self.textures.1),
        ];
        res.extend(self.medium_buffer().map(|a| a.as_entire_binding()));
        res
    }

    /// Bind the figures' pictures and buffers: after any resize, and when
    /// the figures' own pictures are new.
    pub fn bind_smooth(&mut self, ctx: &GpuContext, s: &crate::smooth::SmoothGpu) {
        use wgpu::BindingResource::TextureView as V;
        let Some(g) = s.targets() else { return };
        let (d, im) = (&ctx.device, &self.images);
        self.shadow_people.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "shadow with figures",
                    &self.shadow_people.layout1,
                    &[
                        V(&im.depth[i].view),
                        V(&im.id.view),
                        V(&im.shadow[i].view),
                        V(&im.steps.view),
                        V(&im.shadow[1 - i].view),
                        V(&s.shadow),
                        s.people.as_entire_binding(),
                    ],
                )
            })
            .collect();
        self.smooth_probe.binds = vec![bind(
            d,
            "smooth probe",
            &self.smooth_probe.layout1,
            &[
                s.people.as_entire_binding(),
                self.light_buffer.as_entire_binding(),
                s.probes.as_entire_binding(),
            ],
        )];
        self.smooth_light.binds = (0..2)
            .map(|i| {
                let mut list = vec![
                    V(&g.colour),
                    V(&g.normal),
                    V(&g.extra),
                    V(&g.distance),
                    V(&s.shadow),
                    s.people.as_entire_binding(),
                    s.rods.as_entire_binding(),
                    self.light_buffer.as_entire_binding(),
                    V(&im.colour.view),
                    V(&im.depth[i].view),
                    s.probes.as_entire_binding(),
                ];
                if let Some(see) = &self.see {
                    list.extend([V(&im.id.view), V(&im.steps.view), V(&g.behind), see.args.as_entire_binding()]);
                }
                bind(d, "smooth light", &self.smooth_light.layout1, &list)
            })
            .collect();
        let clear = self.see.as_ref().map(|see| {
            (0..2)
                .map(|i| {
                    let mut list = self.shade_resources(i);
                    list.extend([V(&g.behind), V(&s.shadow), s.people.as_entire_binding()]);
                    bind(d, "clear", &see.clear_people.layout1, &list)
                })
                .collect()
        });
        if let (Some(see), Some(binds)) = (&mut self.see, clear) {
            see.clear_people.binds = binds;
        }
    }

    /// Gathers the light round about `figures` smooth figures.
    pub fn smooth_probe(&self, enc: &mut wgpu::CommandEncoder, figures: u32, tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        let pipeline = self.plain().map_or(&self.smooth_probe.pipeline, |s| &s.plain_smooth_probe);
        self.run_layers(enc, (&self.smooth_probe, pipeline), 0, (figures, 3, 1), "smooth probe", tw);
    }

    /// Lights the smooth figures over the shaded world.
    pub fn smooth_light(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        size: (u32, u32),
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let pipeline = self.plain().map_or(&self.smooth_light.pipeline, |s| &s.plain_smooth_light);
        let groups = (size.0.div_ceil(8), size.1.div_ceil(8), 1);
        self.run_layers(enc, (&self.smooth_light, pipeline), parity, groups, "smooth light", tw);
    }

    fn new_glass(&self, ctx: &GpuContext) -> SmoothGlass {
        let d = &ctx.device;
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let light_layout = layout(d, "smooth glass", &smooth_light_slots());
        let lay_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smooth lay"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: float,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("smooth lay"),
            source: wgpu::ShaderSource::Wgsl(shaders::SMOOTH_LAY.into()),
        });
        let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let lay = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("smooth lay"),
            layout: Some(&d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("smooth lay"),
                bind_group_layouts: &[Some(&lay_layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                // The picture's alpha is a distance: it stays.
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: Some(over),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        SmoothGlass {
            light: pipeline(
                ctx,
                "smooth glass",
                shaders::smooth_glass(),
                &self.world_layout,
                &light_layout,
                None,
            ),
            light_layout,
            lay,
            lay_layout,
            layer: std::cell::RefCell::new(Image::new(d, "smooth glass", self.images.alloc, wgpu::TextureFormat::Rgba16Float)),
        }
    }

    /// Lights the glass that `s` has just drawn and lays it over the picture.
    pub fn smooth_glass(
        &self,
        ctx: &GpuContext,
        enc: &mut wgpu::CommandEncoder,
        s: &crate::smooth::SmoothGpu,
        parity: usize,
        size: (u32, u32),
    ) {
        use wgpu::BindingResource::TextureView as V;
        let Some(g) = s.targets() else { return };
        let (d, im) = (&ctx.device, &self.images);
        let own = self.smooth_glass.get_or_init(|| self.new_glass(ctx));
        if own.layer.borrow().size != im.alloc {
            *own.layer.borrow_mut() = Image::new(d, "smooth glass", im.alloc, wgpu::TextureFormat::Rgba16Float);
        }
        let layer = own.layer.borrow();
        let light = bind(
            d,
            "smooth glass",
            &own.light_layout,
            &[
                V(&g.colour),
                V(&g.normal),
                V(&g.extra),
                V(&g.distance),
                V(&s.shadow),
                s.people.as_entire_binding(),
                s.rods.as_entire_binding(),
                self.light_buffer.as_entire_binding(),
                V(&layer.view),
                V(&im.depth[parity].view),
                s.probes.as_entire_binding(),
            ],
        );
        {
            let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("smooth glass"),
                timestamp_writes: None,
            });
            cp.set_pipeline(&own.light);
            cp.set_bind_group(0, &self.world_bind, &[]);
            cp.set_bind_group(1, &light, &[]);
            cp.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
        }
        let lay = bind(d, "smooth lay", &own.lay_layout, &[V(&layer.view)]);
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("smooth lay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &im.colour.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_scissor_rect(0, 0, size.0, size.1);
        rp.set_pipeline(&own.lay);
        rp.set_bind_group(0, &lay, &[]);
        rp.draw(0..3, 0..1);
    }

    fn run(
        &self,
        enc: &mut wgpu::CommandEncoder,
        pass: &Pass,
        parity: usize,
        groups: (u32, u32),
        name: &str,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        self.run_layers(enc, (pass, &pass.pipeline), parity, (groups.0, groups.1, 1), name, tw);
    }

    fn run_layers(
        &self,
        enc: &mut wgpu::CommandEncoder,
        (pass, pipeline): (&Pass, &wgpu::ComputePipeline),
        parity: usize,
        groups: (u32, u32, u32),
        name: &str,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(name),
            timestamp_writes: tw,
        });
        cp.set_pipeline(pipeline);
        cp.set_bind_group(0, &self.world_bind, &[]);
        cp.set_bind_group(1, &pass.binds[parity.min(pass.binds.len() - 1)], &[]);
        if pass.gi {
            cp.set_bind_group(2, &self.gi.bind, &[]);
        }
        cp.dispatch_workgroups(groups.0.max(1), groups.1.max(1), groups.2.max(1));
    }

    /// Set before a frame when nothing see-through is loaded, so that no
    /// ray needs to look for any.
    pub fn set_all_solid(&mut self, queue: &wgpu::Queue, solid: bool) {
        if let Some(see) = &self.see
            && solid
            && !self.all_solid
        {
            // The camera is in no medium, and none was in view.
            queue.write_buffer(&see.args, 0, &[0; 48]);
        }
        self.all_solid = solid;
    }

    /// The pipelines without the see-through walk, when they will do.
    fn plain(&self) -> Option<&SeeThrough> {
        self.see.as_ref().filter(|_| self.all_solid)
    }

    /// Light cache update from this frame's pixels: `layers` independent
    /// rays per tile (1 normally, more to warm up an empty cache). Runs
    /// between shadow and shade when GI is on, followed by `gi_resolve`.
    /// `dark`: set when the light asks for dark rooms
    /// (`LightUniform::room_light`), to build their pipeline with.
    pub fn gi_update(
        &self,
        dark: Option<&GpuContext>,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        size: (u32, u32),
        layers: u32,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let tile = shaders::gi_tile(self.gi.quality);
        let tiles = (size.0.div_ceil(tile), size.1.div_ceil(tile));
        let through = self.see.is_some() && self.plain().is_none();
        let pipe = if let Some(ctx) = dark {
            self.dark_gi[through as usize].get_or_init(|| {
                pipeline(
                    ctx,
                    "gi update, dark rooms",
                    shaders::gi_update(self.gi.quality.max(1), through, true),
                    &self.world_layout,
                    &self.gi_update.layout1,
                    Some(&self.gi.layout),
                )
            })
        } else {
            self.plain().map_or(&self.gi_update.pipeline, |s| &s.plain_gi)
        };
        self.run_layers(
            enc,
            (&self.gi_update, pipe),
            parity,
            (tiles.0.div_ceil(8), tiles.1.div_ceil(8), layers),
            "gi update",
            tw,
        );
    }

    /// Fold the update's samples into the cache (one thread per slot),
    /// then rebuild the emitter list for the next frame.
    pub fn gi_resolve(&self, enc: &mut wgpu::CommandEncoder, tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        self.run(enc, &self.gi_resolve, 0, (shaders::GI_SLOTS.div_ceil(64), 1), "gi resolve", tw);
        self.run(enc, &self.gi_emitters, 0, (1, 1), "gi emitters", None);
    }

    pub fn beam(&self, enc: &mut wgpu::CommandEncoder, size: (u32, u32), tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        let tiles = (size.0.div_ceil(beam_tile()), size.1.div_ceil(beam_tile()));
        self.run(enc, &self.beam, 0, (tiles.0.div_ceil(8), tiles.1.div_ceil(8)), "beam", tw);
    }

    /// `reach`: which of `Images::reach` this frame writes; it reads the
    /// other one.
    pub fn primary(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        reach: usize,
        size: (u32, u32),
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let Some(see) = self.see.as_ref().filter(|_| !self.all_solid) else {
            self.run(
                enc,
                &self.primary,
                parity + 2 * reach,
                (size.0.div_ceil(8), size.1.div_ceil(8)),
                "primary",
                tw,
            );
            return;
        };
        // medium.wgsl sizes the two dispatches: one of them is empty.
        self.run(enc, &see.medium, 0, (1, 1), "medium", None);
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("primary"),
            timestamp_writes: tw,
        });
        cp.set_bind_group(0, &self.world_bind, &[]);
        cp.set_bind_group(1, &self.primary.binds[parity + 2 * reach], &[]);
        for (pipeline, offset) in [(&self.primary.pipeline, 0), (&see.submerged, 12)] {
            cp.set_pipeline(pipeline);
            cp.dispatch_workgroups_indirect(&see.args, offset);
        }
    }

    /// medium.wgsl's answer (word 6: the material the camera is in), if
    /// see-through materials are on.
    pub(crate) fn medium_buffer(&self) -> Option<&wgpu::Buffer> {
        self.see.as_ref().map(|s| &s.args)
    }

    /// Whether [`Self::clear`] may have anything to do.
    pub fn see_through(&self) -> bool {
        self.see.is_some() && !self.all_solid
    }

    /// Water, glass and what lies behind them, after shade and, with
    /// `people`, after the smooth figures.
    pub fn clear(&self, enc: &mut wgpu::CommandEncoder, parity: usize, people: bool, tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        if let Some(see) = &self.see {
            let pass = if people { &see.clear_people } else { &see.clear };
            let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("clear"),
                timestamp_writes: tw,
            });
            cp.set_pipeline(&pass.pipeline);
            cp.set_bind_group(0, &self.world_bind, &[]);
            cp.set_bind_group(1, &pass.binds[parity], &[]);
            if pass.gi {
                cp.set_bind_group(2, &self.gi.bind, &[]);
            }
            // Empty unless shade met a see-through pixel (medium.wgsl).
            cp.dispatch_workgroups_indirect(&see.args, 32);
        }
    }

    /// Upload the change mask for a frame of `size` pixels: one byte per
    /// 8x8 tile, row-major (`reuse_mask::build_tile_mask`).
    pub fn write_change_mask(&self, queue: &wgpu::Queue, size: (u32, u32), mask: &[u8]) {
        let tiles = (size.0.div_ceil(REUSE_TILE), size.1.div_ceil(REUSE_TILE));
        assert_eq!(mask.len(), (tiles.0 * tiles.1) as usize, "change mask size");
        let m = &self.images.change_mask;
        assert!(tiles.0 <= m.size.0 && tiles.1 <= m.size.1);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &m.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            mask,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(tiles.0),
                rows_per_image: Some(tiles.1),
            },
            wgpu::Extent3d {
                width: tiles.0,
                height: tiles.1,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn shadow(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        size: (u32, u32),
        people: bool,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        // One thread per 2x2 pixel block.
        let half = (size.0.div_ceil(2), size.1.div_ceil(2));
        let pass = if people { &self.shadow_people } else { &self.shadow };
        let pipeline = self
            .plain()
            .map_or(&pass.pipeline, |s| if people { &s.plain_shadow_people } else { &s.plain_shadow });
        let groups = (half.0.div_ceil(8), half.1.div_ceil(8), 1);
        self.run_layers(enc, (pass, pipeline), parity, groups, "shadow", tw);
    }

    /// `lean`: neither a debug view nor the drawn look is on.
    pub fn shade(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        size: (u32, u32),
        lean: bool,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let pipeline = match (self.plain(), lean) {
            (Some(s), true) => &s.plain_shade_lean,
            (Some(s), false) => &s.plain_shade,
            (None, true) => &self.shade_lean,
            (None, false) => &self.shade.pipeline,
        };
        let groups = (size.0.div_ceil(8), size.1.div_ceil(8), 1);
        self.run_layers(enc, (&self.shade, pipeline), parity, groups, "shade", tw);
    }

    /// `strands`: whether this and the last frame drew grass, leaves or fur.
    pub fn temporal(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        strands: [bool; 2],
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let o = self.images.output;
        // OPT_TEMPORAL_QUAD: one thread per 2x2 output pixels.
        let px = if self.temporal_quad { 16 } else { 8 };
        let set = parity + 2 * strands[0] as usize + 4 * strands[1] as usize;
        self.run(enc, &self.temporal, set, (o.0.div_ceil(px), o.1.div_ceil(px)), "temporal", tw);
    }
}
