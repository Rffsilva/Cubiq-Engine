//! Draws the shapes of game screens (crate voxel-glass) over the world:
//! one square per shape, the letters and item pictures in two textures,
//! the world behind frosted panels made small and soft first.

use bytemuck::{Pod, Zeroable};
use voxel_glass::scene::Album;
use voxel_glass::{Prim, font};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Locals {
    size: [f32; 2],
    origin: [f32; 2],
    srgb_target: u32,
    behind: u32,
    _pad: [u32; 2],
}

struct Sheet {
    texture: wgpu::Texture,
    /// Version of what it holds.
    seen: u64,
}

/// The world behind, half and an eighth of the size.
struct Behind {
    size: [u32; 2],
    copy: wgpu::Texture,
    steps: Vec<wgpu::Texture>,
}

pub struct GlassPainter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    soft: wgpu::RenderPipeline,
    soft_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    locals: wgpu::Buffer,
    prims: wgpu::Buffer,
    letters: Option<Sheet>,
    pictures: Option<Sheet>,
    none: wgpu::Texture,
    behind: Option<Behind>,
    format: wgpu::TextureFormat,
}

/// What to draw, and on what.
pub struct GlassFrame<'a> {
    pub prims: &'a [Prim],
    pub letters: &'a font::Sheet,
    pub pictures: &'a Album,
    /// Size of the target, pixels.
    pub size: [u32; 2],
    /// Where the screen's top left is in it.
    pub origin: [f32; 2],
    /// How large the screen is; nothing is drawn beside it.
    pub area: [f32; 2],
    /// The target, when it can be copied (`COPY_SRC`): frosted panels show
    /// the world through it.
    pub world: Option<&'a wgpu::Texture>,
}

/// The same bytes read as they are, without sRGB conversion.
fn raw(f: wgpu::TextureFormat) -> wgpu::TextureFormat {
    f.remove_srgb_suffix()
}

fn texture(device: &wgpu::Device, label: &str, size: [u32; 2], format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[raw(format)],
        texture_binding_view_dimension: None,
    })
}

fn shown(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampled(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn buffer(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn raw_view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        format: Some(raw(t.format())),
        ..Default::default()
    })
}

fn pass<'e>(enc: &'e mut wgpu::CommandEncoder, to: &wgpu::TextureView, clear: bool) -> wgpu::RenderPass<'e> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("glass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if clear {
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

const ROOM: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE.union(wgpu::BufferUsages::COPY_DST);

fn room(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("glass shapes"),
        size: bytes.next_power_of_two().max(1 << 16),
        usage: ROOM,
        mapped_at_creation: false,
    })
}

impl GlassPainter {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass"),
            source: wgpu::ShaderSource::Wgsl(include_str!("glass.wgsl").into()),
        });
        let group = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let layout = group(
            "glass",
            &[
                buffer(0, wgpu::BufferBindingType::Uniform),
                buffer(1, wgpu::BufferBindingType::Storage { read_only: true }),
                shown(2),
                shown(3),
                shown(4),
                sampled(5),
            ],
        );
        let soft_layout = group("glass behind", &[shown(0), sampled(1)]);
        let blend = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = |label: &str, l: &wgpu::BindGroupLayout, vs: &str, fs: &str, strip: bool, format| {
            let l = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&l),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: strip.then_some(wgpu::BlendState {
                            color: blend,
                            alpha: blend,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            pipeline: pipeline("glass", &layout, "vs_main", "fs_main", true, format),
            soft: pipeline("glass behind", &soft_layout, "vs_full", "fs_soft", false, raw(format)),
            layout,
            soft_layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("glass"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            locals: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glass"),
                size: std::mem::size_of::<Locals>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            prims: room(device, 0),
            letters: None,
            pictures: None,
            none: texture(
                device,
                "glass none",
                [1, 1],
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::COPY_DST,
            ),
            behind: None,
            format,
        }
    }

    /// Draw a screen over what `target` shows. `target` is a view of the
    /// format this painter was made for.
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        f: &GlassFrame,
    ) {
        if f.prims.is_empty() {
            return;
        }
        let side = font::SHEET as u32;
        upload(device, queue, &mut self.letters, side, 1, &f.letters.px, f.letters.version);
        if !f.pictures.is_empty() {
            let p = &f.pictures.sheet;
            upload(device, queue, &mut self.pictures, p.width as u32, 4, &p.rgba, f.pictures.version);
        }
        let frost = f.prims.iter().any(|p| p.more[1] > 0.0);
        let world = f.world.filter(|_| frost);
        if let Some(w) = world {
            self.soften(device, enc, w, f.size);
        }
        let locals = Locals {
            size: f.size.map(|v| v as f32),
            origin: f.origin,
            srgb_target: (raw(self.format) != self.format) as u32,
            behind: world.is_some() as u32,
            _pad: [0; 2],
        };
        queue.write_buffer(&self.locals, 0, bytemuck::bytes_of(&locals));
        let bytes: &[u8] = bytemuck::cast_slice(f.prims);
        if self.prims.size() < bytes.len() as u64 {
            self.prims = room(device, bytes.len() as u64);
        }
        queue.write_buffer(&self.prims, 0, bytes);
        let none = self.none.create_view(&Default::default());
        let view = |s: &Option<Sheet>| s.as_ref().map_or(none.clone(), |s| s.texture.create_view(&Default::default()));
        let (letters, pictures) = (view(&self.letters), view(&self.pictures));
        let behind = self
            .behind
            .as_ref()
            .filter(|_| world.is_some())
            .and_then(|b| b.steps.last())
            .map_or(none.clone(), raw_view);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass"),
            layout: &self.layout,
            entries: &[
                entry(0, self.locals.as_entire_binding()),
                entry(1, self.prims.as_entire_binding()),
                entry(2, wgpu::BindingResource::TextureView(&letters)),
                entry(3, wgpu::BindingResource::TextureView(&pictures)),
                entry(4, wgpu::BindingResource::TextureView(&behind)),
                entry(5, wgpu::BindingResource::Sampler(&self.sampler)),
            ],
        });
        let edge = |i: usize| {
            let from = f.origin[i].clamp(0.0, f.size[i] as f32);
            let to = (f.origin[i] + f.area[i]).clamp(from, f.size[i] as f32);
            (from as u32, (to - from) as u32)
        };
        let ((x, w), (y, h)) = (edge(0), edge(1));
        if w == 0 || h == 0 {
            return;
        }
        let mut pass = pass(enc, target, false);
        pass.set_scissor_rect(x, y, w, h);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..4, 0..f.prims.len() as u32);
    }

    /// Copy the world and make it small and soft.
    fn soften(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, world: &wgpu::Texture, size: [u32; 2]) {
        if self.behind.as_ref().is_none_or(|b| b.size != size) {
            let step = |d: u32| {
                texture(
                    device,
                    "glass behind",
                    [size[0] / d, size[1] / d],
                    raw(self.format),
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                )
            };
            self.behind = Some(Behind {
                size,
                copy: texture(device, "glass world", size, world.format(), wgpu::TextureUsages::COPY_DST),
                steps: vec![step(4), step(8), step(8), step(8)],
            });
        }
        let b = self.behind.as_ref().unwrap();
        enc.copy_texture_to_texture(world.as_image_copy(), b.copy.as_image_copy(), b.copy.size());
        let mut from = &b.copy;
        for to in &b.steps {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("glass behind"),
                layout: &self.soft_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&raw_view(from)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut p = pass(enc, &raw_view(to), true);
            p.set_pipeline(&self.soft);
            p.set_bind_group(0, &bind, &[]);
            p.draw(0..3, 0..1);
            drop(p);
            from = to;
        }
    }
}

/// Bring a sheet to the GPU when it changed.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, to: &mut Option<Sheet>, side: u32, wide: u32, px: &[u8], version: u64) {
    let format = if wide == 1 {
        wgpu::TextureFormat::R8Unorm
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let sheet = to.get_or_insert_with(|| Sheet {
        texture: texture(device, "glass sheet", [side, side], format, wgpu::TextureUsages::COPY_DST),
        seen: 0,
    });
    if sheet.seen == version {
        return;
    }
    sheet.seen = version;
    queue.write_texture(
        sheet.texture.as_image_copy(),
        px,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * wide),
            rows_per_image: Some(side),
        },
        sheet.texture.size(),
    );
}
