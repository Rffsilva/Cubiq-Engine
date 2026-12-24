//! Upscale to the output, tonemap and draw the HUD, in one render pass.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::font_data::{FONT, GLYPH_H, GLYPH_W};
use crate::gpu::GpuContext;
use crate::shaders;

pub const HUD_COLS: u32 = 72;
pub const HUD_ROWS: u32 = 30;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct PresentUniform {
    pub uv_scale: [f32; 2],
    pub output_size: [f32; 2],
    pub hud_origin: [f32; 2],
    pub hud_scale: f32,
    pub hud_enabled: u32,
    pub hud_cols: u32,
    pub hud_rows: u32,
    pub exposure: f32,
    /// Bloom added per level of the bloom chain (0 = none).
    pub bloom: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub warmth: f32,
    pub vignette: f32,
    /// 0: colour; 1: black ink on white; 2: white on black.
    pub ink: f32,
    /// 1: what is near `keep`'s hue stays in colour under ink.
    pub keep_on: f32,
    pub _pad0: [f32; 2],
    pub keep: [f32; 3],
    pub _pad1: f32,
}

/// Colour grading and bloom strength (the world's lighting settings).
/// The default changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub bloom: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub warmth: f32,
    pub vignette: f32,
    /// 0: colour; 1: black ink on white; 2: white on black.
    pub ink: f32,
    /// Linear colour whose hue stays in colour under ink.
    pub keep: Option<[f32; 3]>,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            bloom: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            warmth: 0.0,
            vignette: 0.0,
            ink: 0.0,
            keep: None,
        }
    }
}

pub struct PresentPass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    bloom_sampler: wgpu::Sampler,
    /// Packed history source: loaded, so no sampler binding.
    packed: bool,
    font: wgpu::Buffer,
    hud: wgpu::Buffer,
    binds: Vec<wgpu::BindGroup>,
    hud_cache: Vec<u32>,
}

/// What the present pass reads besides the frame: the bloom result.
pub struct PresentExtra<'a> {
    pub bloom: &'a wgpu::TextureView,
}

impl PresentPass {
    pub fn new(ctx: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = &ctx.device;
        let packed = shaders::packed_history();
        let module = shaders::module(device, "present", &shaders::present());
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("present"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(target_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("present params"),
            size: std::mem::size_of::<PresentUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("upscale"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bloom_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bloom"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let font = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("hud font"),
            contents: bytemuck::cast_slice(&FONT),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let hud = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hud text"),
            size: (HUD_COLS * HUD_ROWS * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            uniform,
            sampler,
            bloom_sampler,
            packed,
            font,
            hud,
            binds: Vec::new(),
            hud_cache: Vec::new(),
        }
    }

    /// Rebind after the source images were (re)created. `encode` picks one
    /// of them by index (ping-pong history).
    pub fn set_sources(&mut self, ctx: &GpuContext, views: &[&wgpu::TextureView], extra: &PresentExtra<'_>) {
        self.binds = views.iter().map(|v| self.make_bind(ctx, v, extra)).collect();
    }

    fn make_bind(&self, ctx: &GpuContext, view: &wgpu::TextureView, extra: &PresentExtra<'_>) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: self.font.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: self.hud.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(extra.bloom),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(&self.bloom_sampler),
            },
        ];
        if !self.packed {
            entries.push(wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            });
        }
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present"),
            layout: &self.layout,
            entries: &entries,
        })
    }

    /// Upload HUD lines (ASCII; longer lines and extra rows are cut).
    pub fn set_hud_text(&mut self, ctx: &GpuContext, lines: &[String]) {
        let mut cells = vec![0u32; (HUD_COLS * HUD_ROWS) as usize];
        for (r, line) in lines.iter().take(HUD_ROWS as usize).enumerate() {
            for (c, ch) in line.bytes().take(HUD_COLS as usize).enumerate() {
                cells[r * HUD_COLS as usize + c] = ch as u32;
            }
        }
        if cells != self.hud_cache {
            ctx.queue.write_buffer(&self.hud, 0, bytemuck::cast_slice(&cells));
            self.hud_cache = cells;
        }
    }

    pub fn encode(
        &self,
        ctx: &GpuContext,
        enc: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        params: &PresentUniform,
        source: usize,
        tw: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        ctx.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(params));
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: tw,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.binds[source], &[]);
        pass.draw(0..3, 0..1);
    }
}

/// HUD scale that keeps text readable on Retina displays.
pub fn hud_scale(output_height: u32) -> f32 {
    ((output_height as f32 / 900.0).round()).max(1.0)
}

pub const GLYPH: (u32, u32) = (GLYPH_W, GLYPH_H);

#[cfg(test)]
mod tests {
    #[test]
    fn uniform_layout_matches_wgsl() {
        assert_eq!(std::mem::size_of::<super::PresentUniform>(), 96);
        assert_eq!(std::mem::offset_of!(super::PresentUniform, keep), 80);
    }
}
