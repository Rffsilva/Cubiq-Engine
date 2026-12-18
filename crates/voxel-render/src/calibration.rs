//! P0 calibration: raw hierarchy-step throughput of this GPU.
//!
//! Runs `calibrate.wgsl` at a fixed resolution for several step counts and
//! fits time = fixed + steps x pixels / rate. The slope is the steps per
//! millisecond the plan's frame budget depends on (about 10 million on M1).

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use serde::Serialize;
use std::time::Instant;

use crate::gpu::GpuContext;
use crate::shaders;
use crate::volume::CalibVolume;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct CalibUniform {
    pub origin: [f32; 3],
    pub steps: u32,
    pub forward: [f32; 3],
    pub mode: u32,
    pub right: [f32; 3],
    pub width: u32,
    pub up: [f32; 3],
    pub height: u32,
    pub n: i32,
    pub _pad: [u32; 3],
}

impl CalibUniform {
    #[allow(clippy::too_many_arguments)]
    pub fn new(origin: Vec3, forward: Vec3, right: Vec3, up: Vec3, width: u32, height: u32, steps: u32, mode: u32, n: i32) -> Self {
        Self {
            origin: origin.into(),
            steps,
            forward: forward.into(),
            mode,
            right: right.into(),
            width,
            up: up.into(),
            height,
            n,
            _pad: [0; 3],
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CalibPoint {
    pub steps_per_ray: u32,
    pub samples_ms: Vec<f64>,
    pub median_ms: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct CalibResult {
    pub mode: &'static str,
    pub width: u32,
    pub height: u32,
    pub timer: &'static str,
    pub points: Vec<CalibPoint>,
    /// Slope of the fit, in millions of steps per millisecond.
    pub million_steps_per_ms: f64,
    /// Intercept of the fit: fixed cost per dispatch.
    pub fixed_ms: f64,
}

pub struct CalibrationPass {
    pipeline: wgpu::ComputePipeline,
    uniform: wgpu::Buffer,
    pub checksums: wgpu::Buffer,
    bind: wgpu::BindGroup,
    capacity: u64,
    query_set: Option<wgpu::QuerySet>,
    resolve: Option<wgpu::Buffer>,
    readback: wgpu::Buffer,
}

impl CalibrationPass {
    pub fn new(ctx: &GpuContext, volume: &CalibVolume, max_pixels: u64) -> Self {
        let device = &ctx.device;
        let module = shaders::module(device, "calibrate", shaders::CALIBRATE);
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("calibrate"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("calibrate params"),
            size: std::mem::size_of::<CalibUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let capacity = max_pixels * 4;
        let checksums = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("calibrate checksums"),
            size: capacity,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("calibrate"),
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
                    resource: checksums.as_entire_binding(),
                },
            ],
        });
        let (query_set, resolve) = if ctx.timestamps {
            (
                Some(device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("calibrate"),
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                })),
                Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("calibrate resolve"),
                    size: 16,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })),
            )
        } else {
            (None, None)
        };
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("calibrate readback"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            uniform,
            checksums,
            bind,
            capacity,
            query_set,
            resolve,
            readback,
        }
    }

    /// One dispatch, waited on. Returns GPU milliseconds (timestamp queries
    /// when available, otherwise submit-to-idle wall time).
    pub fn dispatch_once(&self, ctx: &GpuContext, params: &CalibUniform) -> f64 {
        assert!((params.width as u64 * params.height as u64 * 4) <= self.capacity);
        ctx.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(params));
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        {
            let tw = self.query_set.as_ref().map(|qs| wgpu::ComputePassTimestampWrites {
                query_set: qs,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            });
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("calibrate"),
                timestamp_writes: tw,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.dispatch_workgroups(params.width.div_ceil(8), params.height.div_ceil(8), 1);
        }
        if let (Some(qs), Some(resolve)) = (&self.query_set, &self.resolve) {
            enc.resolve_query_set(qs, 0..2, resolve, 0);
            enc.copy_buffer_to_buffer(resolve, 0, &self.readback, 0, 16);
        }
        let start = Instant::now();
        ctx.queue.submit([enc.finish()]);
        let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
        let wall_ms = start.elapsed().as_secs_f64() * 1e3;
        if self.query_set.is_none() {
            return wall_ms;
        }
        let ticks = read_buffer_u64(ctx, &self.readback, 2);
        let period = ctx.queue.get_timestamp_period() as f64;
        ticks[1].wrapping_sub(ticks[0]) as f64 * period / 1e6
    }

    /// Measure several step counts and fit the throughput line.
    pub fn measure(&self, ctx: &GpuContext, base: CalibUniform, step_counts: &[u32], repeats: usize) -> CalibResult {
        // Warm up: pipeline compile, caches, clocks.
        for _ in 0..3 {
            self.dispatch_once(
                ctx,
                &CalibUniform {
                    steps: step_counts[0],
                    ..base
                },
            );
        }
        let mut points = Vec::new();
        for &steps in step_counts {
            let p = CalibUniform { steps, ..base };
            let samples: Vec<f64> = (0..repeats).map(|_| self.dispatch_once(ctx, &p)).collect();
            points.push(CalibPoint {
                steps_per_ray: steps,
                median_ms: median(&samples),
                samples_ms: samples,
            });
        }
        let pixels = base.width as f64 * base.height as f64;
        let xs: Vec<f64> = points.iter().map(|p| p.steps_per_ray as f64 * pixels).collect();
        let ys: Vec<f64> = points.iter().map(|p| p.median_ms).collect();
        let (slope, intercept) = fit_line(&xs, &ys);
        CalibResult {
            mode: if base.mode == 0 { "coherent" } else { "incoherent" },
            width: base.width,
            height: base.height,
            timer: if self.query_set.is_some() { "gpu-timestamps" } else { "wall-clock" },
            points,
            million_steps_per_ms: if slope > 0.0 { 1.0 / slope / 1e6 } else { f64::INFINITY },
            fixed_ms: intercept,
        }
    }

    /// Read back the checksums of the last dispatch (for the self test).
    pub fn read_checksums(&self, ctx: &GpuContext, count: u64) -> Vec<u32> {
        read_buffer_u32(ctx, &self.checksums, count)
    }
}

pub fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    if s.is_empty() {
        return f64::NAN;
    }
    s[s.len() / 2]
}

/// Least-squares line y = slope * x + intercept.
pub fn fit_line(xs: &[f64], ys: &[f64]) -> (f64, f64) {
    let n = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let sxy: f64 = xs.iter().zip(ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    (slope, my - slope * mx)
}

fn read_buffer_bytes(ctx: &GpuContext, src: &wgpu::Buffer, bytes: u64) -> Vec<u8> {
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(src, 0, &staging, 0, bytes);
    ctx.queue.submit([enc.finish()]);
    map_and_read(ctx, &staging, bytes)
}

fn map_and_read(ctx: &GpuContext, buffer: &wgpu::Buffer, bytes: u64) -> Vec<u8> {
    buffer.map_async(wgpu::MapMode::Read, 0..bytes, |_| {});
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let out = buffer.get_mapped_range(0..bytes).expect("buffer mapped").to_vec();
    buffer.unmap();
    out
}

pub fn read_buffer_u32(ctx: &GpuContext, src: &wgpu::Buffer, count: u64) -> Vec<u32> {
    bytemuck::cast_slice(&read_buffer_bytes(ctx, src, count * 4)).to_vec()
}

fn read_buffer_u64(ctx: &GpuContext, mapped_src: &wgpu::Buffer, count: u64) -> Vec<u64> {
    bytemuck::pod_collect_to_vec(&map_and_read(ctx, mapped_src, count * 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_recovers_line() {
        let xs = [1.0, 2.0, 4.0, 8.0];
        let ys: Vec<f64> = xs.iter().map(|x| 0.5 * x + 0.25).collect();
        let (s, i) = fit_line(&xs, &ys);
        assert!((s - 0.5).abs() < 1e-12 && (i - 0.25).abs() < 1e-12);
    }

    #[test]
    fn uniform_layout_matches_wgsl() {
        // CalibParams in calibrate.wgsl: 4 x vec3+u32 (64 B) + i32 + 3 pad.
        assert_eq!(std::mem::size_of::<CalibUniform>(), 80);
    }
}
