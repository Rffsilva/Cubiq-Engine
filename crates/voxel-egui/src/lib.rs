//! egui on the engine's pinned wgpu.
//!
//! egui-wgpu follows wgpu releases a version behind, so this crate carries a
//! small painter of its own: one pipeline, one vertex and index buffer that
//! grow as needed, and one texture per egui texture id. Input goes through
//! egui-winit, which does not depend on wgpu.

pub mod glass;

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use egui::epaint::{ImageDelta, Primitive, Vertex};
use egui::{ClippedPrimitive, TextureId, TexturesDelta};

pub use egui;
pub use egui_winit;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Locals {
    screen_size: [f32; 2],
    srgb_target: u32,
    _pad: u32,
}

struct Tex {
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
}

/// Screen description for one paint call.
#[derive(Clone, Copy, Debug)]
pub struct ScreenDesc {
    /// Size of the render target in physical pixels.
    pub size_px: [u32; 2],
    pub pixels_per_point: f32,
}

pub struct Painter {
    pipeline: wgpu::RenderPipeline,
    locals_buf: wgpu::Buffer,
    locals_bind: wgpu::BindGroup,
    tex_layout: wgpu::BindGroupLayout,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    textures: HashMap<TextureId, Tex>,
    srgb: bool,
    /// User textures registered with `register_native`.
    next_user: u64,
}

fn grow(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages, need: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: need.next_power_of_two().max(1 << 16),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Painter {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("egui"),
            source: wgpu::ShaderSource::Wgsl(include_str!("egui.wgsl").into()),
        });
        let locals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui locals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("egui"),
            bind_group_layouts: &[Some(&locals_layout), Some(&tex_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("egui"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Uint32],
                })],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let locals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("egui locals"),
            size: std::mem::size_of::<Locals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let locals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui locals"),
            layout: &locals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: locals_buf.as_entire_binding(),
            }],
        });
        let sampler = |f: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("egui"),
                mag_filter: f,
                min_filter: f,
                ..Default::default()
            })
        };
        Self {
            pipeline,
            locals_buf,
            locals_bind,
            tex_layout,
            linear: sampler(wgpu::FilterMode::Linear),
            nearest: sampler(wgpu::FilterMode::Nearest),
            vbuf: grow(device, "egui vertices", wgpu::BufferUsages::VERTEX, 0),
            ibuf: grow(device, "egui indices", wgpu::BufferUsages::INDEX, 0),
            textures: HashMap::new(),
            srgb: target_format.remove_srgb_suffix() != target_format,
            next_user: 0,
        }
    }

    fn bind_for(&self, device: &wgpu::Device, view: &wgpu::TextureView, nearest: bool) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui texture"),
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(if nearest { &self.nearest } else { &self.linear }),
                },
            ],
        })
    }

    /// Apply texture uploads; call before `paint`.
    pub fn update_textures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, delta: &TexturesDelta) {
        for (id, ds) in &delta.set {
            for d in ds.iter() {
                self.set_texture(device, queue, *id, d);
            }
        }
    }

    /// Free textures egui no longer uses; call after `paint`.
    pub fn free_textures(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    fn set_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, id: TextureId, d: &ImageDelta) {
        let egui::ImageData::Color(img) = &d.image;
        let [w, h] = d.image.resolution();
        let bytes: &[u8] = img.as_raw();
        let nearest = d.options.magnification == egui::TextureFilter::Nearest;
        let size = wgpu::Extent3d {
            width: w as u32,
            height: h as u32,
            depth_or_array_layers: 1,
        };
        let origin = match d.pos {
            Some([x, y]) => {
                let Some(t) = self.textures.get(&id) else { return };
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &t.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: x as u32,
                            y: y as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * w as u32),
                        rows_per_image: Some(h as u32),
                    },
                    size,
                );
                return;
            }
            None => wgpu::Origin3d::ZERO,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("egui texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Gamma-space bytes, read as-is; the shader converts.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w as u32),
                rows_per_image: Some(h as u32),
            },
            size,
        );
        let view = texture.create_view(&Default::default());
        let bind = self.bind_for(device, &view, nearest);
        self.textures.insert(id, Tex { texture, bind });
    }

    /// Register a texture the app renders into (e.g. a model preview) and
    /// get an id egui images can use.
    pub fn register_native(&mut self, device: &wgpu::Device, texture: wgpu::Texture, nearest: bool) -> TextureId {
        let view = texture.create_view(&Default::default());
        let bind = self.bind_for(device, &view, nearest);
        let id = TextureId::User(self.next_user);
        self.next_user += 1;
        self.textures.insert(id, Tex { texture, bind });
        id
    }

    /// Draw on top of whatever `target` holds (load, not clear).
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        prims: &[ClippedPrimitive],
        screen: ScreenDesc,
    ) {
        let ppp = screen.pixels_per_point;
        let locals = Locals {
            screen_size: [screen.size_px[0] as f32 / ppp, screen.size_px[1] as f32 / ppp],
            srgb_target: self.srgb as u32,
            _pad: 0,
        };
        queue.write_buffer(&self.locals_buf, 0, bytemuck::bytes_of(&locals));

        // Gather all meshes into one vertex and one index buffer.
        let mut verts: Vec<Vertex> = Vec::new();
        let mut idx: Vec<u32> = Vec::new();
        let mut draws = Vec::new();
        for p in prims {
            let Primitive::Mesh(mesh) = &p.primitive else { continue };
            if mesh.indices.is_empty() {
                continue;
            }
            let base = verts.len() as u32;
            let first = idx.len() as u32;
            verts.extend_from_slice(&mesh.vertices);
            idx.extend(mesh.indices.iter().map(|i| i + base));
            draws.push((p.clip_rect, mesh.texture_id, first, idx.len() as u32));
        }
        if draws.is_empty() {
            return;
        }
        let vbytes: &[u8] = bytemuck::cast_slice(&verts);
        let ibytes: &[u8] = bytemuck::cast_slice(&idx);
        if self.vbuf.size() < vbytes.len() as u64 {
            self.vbuf = grow(device, "egui vertices", wgpu::BufferUsages::VERTEX, vbytes.len() as u64);
        }
        if self.ibuf.size() < ibytes.len() as u64 {
            self.ibuf = grow(device, "egui indices", wgpu::BufferUsages::INDEX, ibytes.len() as u64);
        }
        queue.write_buffer(&self.vbuf, 0, vbytes);
        queue.write_buffer(&self.ibuf, 0, ibytes);

        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.locals_bind, &[]);
        pass.set_vertex_buffer(0, self.vbuf.slice(..vbytes.len() as u64));
        pass.set_index_buffer(self.ibuf.slice(..ibytes.len() as u64), wgpu::IndexFormat::Uint32);
        let [sw, sh] = screen.size_px;
        for (clip, tex, first, end) in draws {
            let Some(t) = self.textures.get(&tex) else { continue };
            let x0 = (clip.min.x * ppp).round().clamp(0.0, sw as f32) as u32;
            let y0 = (clip.min.y * ppp).round().clamp(0.0, sh as f32) as u32;
            let x1 = (clip.max.x * ppp).round().clamp(0.0, sw as f32) as u32;
            let y1 = (clip.max.y * ppp).round().clamp(0.0, sh as f32) as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_bind_group(1, &t.bind, &[]);
            pass.draw_indexed(first..end, 0, 0..1);
        }
    }
}
