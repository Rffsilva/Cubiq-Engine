//! Bloom: glow around bright light. From the upscaled HDR colour (the
//! temporal history) it builds a chain of images at 1/4, 1/8, ... of the
//! output, then adds them back up with a tent filter; the present pass adds
//! the result. `Settings::bloom_levels` sets the chain's length (0 = off;
//! fewer levels = a tighter, cheaper glow on the M1 preset).

use bytemuck::{Pod, Zeroable};

use crate::gpu::GpuContext;
use crate::passes::Image;
use crate::shaders;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// First level: this fraction of the output size, per axis.
const FIRST_DIVISOR: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BloomUniform {
    exposure: f32,
    threshold: f32,
    knee: f32,
    _pad: f32,
}

pub struct BloomPass {
    levels: usize,
    layout: wgpu::BindGroupLayout,
    prefilter: wgpu::ComputePipeline,
    down: wgpu::ComputePipeline,
    up: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// 1x1 black: the `add_in` binding of passes that do not add, and the
    /// result when bloom is off.
    black: Image,
    down_images: Vec<Image>,
    up_images: Vec<Image>,
    /// Per history image: prefilter, then the down passes, then the up
    /// passes (coarsest first).
    binds: [Vec<wgpu::BindGroup>; 2],
}

impl BloomPass {
    pub fn new(ctx: &GpuContext, levels: u32) -> Self {
        let device = &ctx.device;
        // The packed history (an A/B option) cannot be sampled.
        let levels = if shaders::packed_history() { 0 } else { levels.min(8) as usize };
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let tex = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bloom"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, tex),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(3, tex),
                entry(
                    4,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
            ],
        });
        let module = shaders::module(device, "bloom", shaders::BLOOM);
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bloom"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bloom params"),
            size: std::mem::size_of::<BloomUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bloom"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let black = Image::new(device, "bloom off", (1, 1), FORMAT);
        Self {
            levels,
            prefilter: pipe("prefilter"),
            down: pipe("down"),
            up: pipe("up"),
            layout,
            uniform,
            sampler,
            black,
            down_images: Vec::new(),
            up_images: Vec::new(),
            binds: [Vec::new(), Vec::new()],
        }
    }

    pub fn enabled(&self) -> bool {
        self.levels > 0
    }

    /// Chain sizes for an output size: each level half the last, stopping
    /// before a side would drop under 2 pixels.
    fn sizes(&self, output: (u32, u32)) -> Vec<(u32, u32)> {
        let mut v = Vec::new();
        let mut s = (output.0.div_ceil(FIRST_DIVISOR), output.1.div_ceil(FIRST_DIVISOR));
        while v.len() < self.levels && s.0 >= 2 && s.1 >= 2 {
            v.push(s);
            s = (s.0.div_ceil(2), s.1.div_ceil(2));
        }
        v
    }

    /// (Re)create the chain for the output size and bind the two history
    /// images.
    pub fn set_sources(&mut self, ctx: &GpuContext, output: (u32, u32), history: [&wgpu::TextureView; 2]) {
        let device = &ctx.device;
        let sizes = self.sizes(output);
        self.down_images = sizes.iter().map(|&s| Image::new(device, "bloom down", s, FORMAT)).collect();
        // The coarsest level needs no up image: it is its own sum.
        self.up_images = sizes
            .iter()
            .take(sizes.len().saturating_sub(1))
            .map(|&s| Image::new(device, "bloom up", s, FORMAT))
            .collect();
        let bind = |src: &wgpu::TextureView, add: &wgpu::TextureView, dst: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bloom"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(add),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(dst),
                    },
                ],
            })
        };
        let n = self.down_images.len();
        let mut shared = Vec::new();
        for i in 1..n {
            shared.push(bind(&self.down_images[i - 1].view, &self.black.view, &self.down_images[i].view));
        }
        // Up: level i from the coarser sum (up i+1, or the coarsest down).
        for i in (0..n.saturating_sub(1)).rev() {
            let coarser = if i + 1 == n - 1 {
                &self.down_images[i + 1].view
            } else {
                &self.up_images[i + 1].view
            };
            shared.push(bind(coarser, &self.down_images[i].view, &self.up_images[i].view));
        }
        self.binds = [0, 1].map(|h| {
            let mut v = Vec::new();
            if n > 0 {
                v.push(bind(history[h], &self.black.view, &self.down_images[0].view));
            }
            v.extend(shared.iter().cloned());
            v
        });
    }

    /// The image present adds (black when off).
    pub fn result(&self) -> &wgpu::TextureView {
        match (self.up_images.first(), self.down_images.first()) {
            (Some(u), _) => &u.view,
            (None, Some(d)) => &d.view,
            _ => &self.black.view,
        }
    }

    /// Levels the result sums (present divides by it).
    pub fn level_count(&self) -> u32 {
        self.down_images.len() as u32
    }

    pub fn encode(
        &self,
        ctx: &GpuContext,
        enc: &mut wgpu::CommandEncoder,
        history: usize,
        exposure: f32,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let n = self.down_images.len();
        if n == 0 {
            return;
        }
        let u = BloomUniform {
            exposure,
            threshold: 1.0,
            knee: 0.5,
            _pad: 0.0,
        };
        ctx.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bloom"),
            timestamp_writes: tw,
        });
        let groups = |s: (u32, u32)| (s.0.div_ceil(8), s.1.div_ceil(8));
        let binds = &self.binds[history];
        let mut b = binds.iter();
        let mut run = |pipe: &wgpu::ComputePipeline, size: (u32, u32)| {
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, b.next().expect("bloom bind group"), &[]);
            let g = groups(size);
            pass.dispatch_workgroups(g.0, g.1, 1);
        };
        run(&self.prefilter, self.down_images[0].size);
        for i in 1..n {
            run(&self.down, self.down_images[i].size);
        }
        for i in (0..n - 1).rev() {
            run(&self.up, self.up_images[i].size);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn uniform_is_16_bytes() {
        assert_eq!(std::mem::size_of::<super::BloomUniform>(), 16);
    }
}
