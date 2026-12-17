//! Compute passes of the world frame: beam, primary, shadow, shade and the
//! temporal upscaler, with their textures and bind groups.
//!
//! Group 0 (world: frame uniform + pools) is shared by every pass; group 1
//! holds each pass's images. Internal images are allocated at the largest
//! dynamic resolution and each frame renders into a sub-rectangle.

use crate::gpu::GpuContext;
use crate::objects::ObjectsGpu;
use crate::shaders;
use crate::world::WorldGpu;

pub const BEAM_TILE: u32 = 8;

#[derive(Clone, Copy)]
enum Slot {
    Uniform,
    Storage,
    Tex(wgpu::TextureSampleType),
    StoreTex(wgpu::TextureFormat),
    Sampler,
}

fn layout(device: &wgpu::Device, label: &str, slots: &[Slot]) -> wgpu::BindGroupLayout {
    let entries: Vec<wgpu::BindGroupLayoutEntry> = slots
        .iter()
        .enumerate()
        .map(|(i, s)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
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
                Slot::Tex(sample_type) => wgpu::BindingType::Texture {
                    sample_type,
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

fn bind(device: &wgpu::Device, label: &str, layout: &wgpu::BindGroupLayout, res: &[wgpu::BindingResource<'_>]) -> wgpu::BindGroup {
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
    fn new(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat) -> Self {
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
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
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
    pub id: Image,
    pub steps: Image,
    pub shadow: Image,
    pub colour: Image,
    pub history: [Image; 2],
}

impl Images {
    fn new(device: &wgpu::Device, alloc: (u32, u32), output: (u32, u32)) -> Self {
        use wgpu::TextureFormat as F;
        let tiles = (alloc.0.div_ceil(BEAM_TILE), alloc.1.div_ceil(BEAM_TILE));
        Self {
            alloc,
            output,
            beam: Image::new(device, "beam", tiles, F::R32Float),
            depth: [
                Image::new(device, "depth a", alloc, F::R32Float),
                Image::new(device, "depth b", alloc, F::R32Float),
            ],
            id: Image::new(device, "surface id", alloc, F::R32Uint),
            steps: Image::new(device, "steps", alloc, F::R32Uint),
            shadow: Image::new(device, "shadow", alloc, F::R32Float),
            colour: Image::new(device, "colour", alloc, F::Rgba16Float),
            history: [
                Image::new(device, "history a", output, F::Rgba16Float),
                Image::new(device, "history b", output, F::Rgba16Float),
            ],
        }
    }
}

struct Pass {
    pipeline: wgpu::ComputePipeline,
    layout1: wgpu::BindGroupLayout,
    /// One bind group per ping-pong parity.
    binds: Vec<wgpu::BindGroup>,
}

pub struct WorldPasses {
    pub world_layout: wgpu::BindGroupLayout,
    pub world_bind: wgpu::BindGroup,
    pub frame_buffer: wgpu::Buffer,
    /// [`crate::frame::LightUniform`] for the shade pass.
    pub light_buffer: wgpu::Buffer,
    sampler: wgpu::Sampler,
    beam: Pass,
    primary: Pass,
    shadow: Pass,
    shade: Pass,
    temporal: Pass,
    pub images: Images,
}

fn pipeline(
    ctx: &GpuContext,
    name: &str,
    body: &str,
    world: &wgpu::BindGroupLayout,
    layout1: &wgpu::BindGroupLayout,
) -> wgpu::ComputePipeline {
    let device = &ctx.device;
    let module = shaders::world_module(device, name, body);
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(name),
        bind_group_layouts: &[Some(world), Some(layout1)],
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl WorldPasses {
    pub fn new(ctx: &GpuContext, world: &WorldGpu, objects: &ObjectsGpu, alloc: (u32, u32), output: (u32, u32)) -> Self {
        use wgpu::TextureFormat as F;
        use wgpu::TextureSampleType as T;
        let device = &ctx.device;
        let world_layout = layout(
            device,
            "world",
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
        let float = T::Float { filterable: false };
        let float_f = T::Float { filterable: true };
        let mk = |name: &str, body: &str, slots: &[Slot]| {
            let layout1 = layout(device, name, slots);
            Pass {
                pipeline: pipeline(ctx, name, body, &world_layout, &layout1),
                layout1,
                binds: Vec::new(),
            }
        };
        let beam = mk("beam", shaders::BEAM, &[Slot::StoreTex(F::R32Float)]);
        let primary = mk(
            "primary",
            shaders::PRIMARY,
            &[
                Slot::StoreTex(F::R32Float),
                Slot::StoreTex(F::R32Uint),
                Slot::StoreTex(F::R32Uint),
                Slot::Tex(float),
            ],
        );
        let shadow = mk(
            "shadow",
            shaders::SHADOW,
            &[
                Slot::Tex(float),
                Slot::Tex(T::Uint),
                Slot::StoreTex(F::R32Float),
                Slot::Tex(T::Uint),
            ],
        );
        let shade = mk(
            "shade",
            shaders::SHADE,
            &[
                Slot::Tex(float),
                Slot::Tex(T::Uint),
                Slot::Tex(T::Uint),
                Slot::Tex(float),
                Slot::StoreTex(F::Rgba16Float),
                Slot::Uniform,
            ],
        );
        let temporal = mk(
            "temporal",
            shaders::TEMPORAL,
            &[
                Slot::Tex(float_f),
                Slot::Tex(float),
                Slot::Tex(float),
                Slot::Tex(float_f),
                Slot::Sampler,
                Slot::StoreTex(F::Rgba16Float),
            ],
        );
        let mut s = Self {
            world_layout,
            world_bind,
            frame_buffer,
            light_buffer,
            sampler,
            beam,
            primary,
            shadow,
            shade,
            temporal,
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

    fn rebind(&mut self, ctx: &GpuContext) {
        use wgpu::BindingResource::{Sampler, TextureView as V};
        let d = &ctx.device;
        let im = &self.images;
        self.beam.binds = vec![bind(d, "beam", &self.beam.layout1, &[V(&im.beam.view)])];
        self.primary.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "primary",
                    &self.primary.layout1,
                    &[V(&im.depth[i].view), V(&im.id.view), V(&im.steps.view), V(&im.beam.view)],
                )
            })
            .collect();
        self.shadow.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "shadow",
                    &self.shadow.layout1,
                    &[V(&im.depth[i].view), V(&im.id.view), V(&im.shadow.view), V(&im.steps.view)],
                )
            })
            .collect();
        self.shade.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "shade",
                    &self.shade.layout1,
                    &[
                        V(&im.depth[i].view),
                        V(&im.id.view),
                        V(&im.steps.view),
                        V(&im.shadow.view),
                        V(&im.colour.view),
                        self.light_buffer.as_entire_binding(),
                    ],
                )
            })
            .collect();
        self.temporal.binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "temporal",
                    &self.temporal.layout1,
                    &[
                        V(&im.colour.view),
                        V(&im.depth[i].view),
                        V(&im.depth[1 - i].view),
                        V(&im.history[1 - i].view),
                        Sampler(&self.sampler),
                        V(&im.history[i].view),
                    ],
                )
            })
            .collect();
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
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(name),
            timestamp_writes: tw,
        });
        cp.set_pipeline(&pass.pipeline);
        cp.set_bind_group(0, &self.world_bind, &[]);
        cp.set_bind_group(1, &pass.binds[parity.min(pass.binds.len() - 1)], &[]);
        cp.dispatch_workgroups(groups.0.max(1), groups.1.max(1), 1);
    }

    pub fn beam(&self, enc: &mut wgpu::CommandEncoder, size: (u32, u32), tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        let tiles = (size.0.div_ceil(BEAM_TILE), size.1.div_ceil(BEAM_TILE));
        self.run(enc, &self.beam, 0, (tiles.0.div_ceil(8), tiles.1.div_ceil(8)), "beam", tw);
    }

    pub fn primary(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        size: (u32, u32),
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        self.run(enc, &self.primary, parity, (size.0.div_ceil(8), size.1.div_ceil(8)), "primary", tw);
    }

    pub fn shadow(
        &self,
        enc: &mut wgpu::CommandEncoder,
        parity: usize,
        size: (u32, u32),
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        self.run(enc, &self.shadow, parity, (size.0.div_ceil(8), size.1.div_ceil(8)), "shadow", tw);
    }

    pub fn shade(&self, enc: &mut wgpu::CommandEncoder, parity: usize, size: (u32, u32), tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        self.run(enc, &self.shade, parity, (size.0.div_ceil(8), size.1.div_ceil(8)), "shade", tw);
    }

    pub fn temporal(&self, enc: &mut wgpu::CommandEncoder, parity: usize, tw: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        let o = self.images.output;
        self.run(enc, &self.temporal, parity, (o.0.div_ceil(8), o.1.div_ceil(8)), "temporal", tw);
    }
}
