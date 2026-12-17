//! The P0 test-image pass: first-hit traversal of the calibration volume
//! into an `rgba16float` image at internal resolution.

use bytemuck::{Pod, Zeroable};

use crate::gpu::GpuContext;
use crate::shaders;
use crate::volume::CalibVolume;

pub const INTERNAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct SceneUniform {
    pub origin: [f32; 3],
    pub max_steps: u32,
    pub forward: [f32; 3],
    pub debug_view: u32,
    pub right: [f32; 3],
    pub width: u32,
    pub up: [f32; 3],
    pub height: u32,
    pub sun: [f32; 3],
    pub n: i32,
    pub jitter: [f32; 2],
    pub time: f32,
    pub _pad: u32,
}

pub struct ScenePass {
    pipeline: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    pub size: (u32, u32),
}

impl ScenePass {
    pub fn new(ctx: &GpuContext, volume: &CalibVolume, size: (u32, u32)) -> Self {
        let device = &ctx.device;
        let module = shaders::module(device, "scene", shaders::SCENE);
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("scene"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene params"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (texture, view) = Self::make_target(device, size);
        let bind = Self::make_bind(device, &pipeline, &uniform, volume, &view);
        Self {
            pipeline,
            uniform,
            texture,
            view,
            bind,
            size,
        }
    }

    fn make_target(device: &wgpu::Device, size: (u32, u32)) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("internal colour"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: INTERNAL_FORMAT,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        (texture, view)
    }

    fn make_bind(
        device: &wgpu::Device,
        pipeline: &wgpu::ComputePipeline,
        uniform: &wgpu::Buffer,
        volume: &CalibVolume,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: volume.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(view),
                },
            ],
        })
    }

    pub fn resize(&mut self, ctx: &GpuContext, volume: &CalibVolume, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        let (t, v) = Self::make_target(&ctx.device, size);
        self.bind = Self::make_bind(&ctx.device, &self.pipeline, &self.uniform, volume, &v);
        self.texture = t;
        self.view = v;
        self.size = size;
    }

    pub fn encode(
        &self,
        ctx: &GpuContext,
        enc: &mut wgpu::CommandEncoder,
        params: &SceneUniform,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        ctx.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(params));
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("primary"),
            timestamp_writes: tw,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.dispatch_workgroups(params.width.div_ceil(8), params.height.div_ceil(8), 1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn uniform_layout_matches_wgsl() {
        assert_eq!(std::mem::size_of::<super::SceneUniform>(), 96);
    }
}
