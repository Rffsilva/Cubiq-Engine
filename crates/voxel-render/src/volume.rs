//! The P0 calibration volume: N^3 bits on the GPU (1024^3 = 128 MB),
//! filled by a compute pass.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::shaders;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InitParams {
    n: i32,
    words: u32,
    _pad: [u32; 2],
}

pub struct CalibVolume {
    pub n: i32,
    pub buffer: wgpu::Buffer,
}

impl CalibVolume {
    pub fn bytes_for(n: i32) -> u64 {
        (n as u64).pow(3) / 8
    }

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, n: i32) -> Self {
        assert!(n >= 32 && (n as u32).is_power_of_two(), "volume size must be a power of two >= 32");
        let words = (n as u64).pow(3) / 32;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("calibration volume"),
            size: words * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("volume init params"),
            contents: bytemuck::bytes_of(&InitParams {
                n,
                words: words as u32,
                _pad: [0; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let module = shaders::module(device, "volume_init", shaders::VOLUME_INIT);
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("volume init"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("volume init"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        let groups = words.div_ceil(64) as u32;
        let gx = groups.min(32768);
        let gy = groups.div_ceil(gx);
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(gx, gy, 1);
        }
        queue.submit([enc.finish()]);
        Self { n, buffer }
    }
}
