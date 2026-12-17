//! Frame orchestration for P0: primary (test image) pass, then upscale +
//! HUD + present, each wrapped in GPU timers.

use glam::Vec3;
use voxel_core::Settings;

use crate::gpu::GpuContext;
use crate::present::{self, HUD_COLS, HUD_ROWS, PresentPass, PresentUniform};
use crate::scene::{ScenePass, SceneUniform};
use crate::timers::GpuTimers;
use crate::volume::CalibVolume;

/// What the app hands the renderer each frame.
#[derive(Clone, Debug)]
pub struct FrameInput {
    /// Camera position in volume voxels (wrapped into [0, N) by the caller).
    pub camera_voxels: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Horizontal field of view in radians.
    pub hfov: f32,
    pub debug_view: u32,
    pub max_steps: u32,
    pub time: f32,
    pub hud_enabled: bool,
}

pub struct Renderer {
    pub ctx: GpuContext,
    pub settings: Settings,
    pub volume: CalibVolume,
    pub scene: ScenePass,
    pub present: PresentPass,
    pub timers: GpuTimers,
    pub output_format: wgpu::TextureFormat,
}

pub fn camera_basis(yaw: f32, pitch: f32) -> (Vec3, Vec3, Vec3) {
    let forward = Vec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos()).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    (forward, right, up)
}

impl Renderer {
    pub fn new(ctx: GpuContext, settings: Settings, volume_n: i32, output_format: wgpu::TextureFormat, output_size: (u32, u32)) -> Self {
        let volume = CalibVolume::new(&ctx.device, &ctx.queue, volume_n);
        let internal = settings.internal_size(output_size);
        let scene = ScenePass::new(&ctx, &volume, internal);
        let mut present = PresentPass::new(&ctx, output_format);
        present.set_source(&ctx, &scene.view);
        let timers = GpuTimers::new(&ctx.device, &ctx.queue, ctx.timestamps);
        Self {
            ctx,
            settings,
            volume,
            scene,
            present,
            timers,
            output_format,
        }
    }

    pub fn internal_size(&self) -> (u32, u32) {
        self.scene.size
    }

    pub fn set_hud(&mut self, lines: &[String]) {
        self.present.set_hud_text(&self.ctx, lines);
    }

    /// Encode and submit one frame into `target`.
    pub fn render(&mut self, target: &wgpu::TextureView, output_size: (u32, u32), input: &FrameInput) {
        let internal = self.settings.internal_size(output_size);
        if internal != self.scene.size {
            self.scene.resize(&self.ctx, &self.volume, internal);
            self.present.set_source(&self.ctx, &self.scene.view);
        }
        let (forward, right, up) = camera_basis(input.yaw, input.pitch);
        let half = (input.hfov * 0.5).tan();
        let aspect = internal.0 as f32 / internal.1 as f32;
        let sun = Vec3::new(0.45, 0.8, 0.35).normalize();
        let scene_params = SceneUniform {
            origin: input.camera_voxels.into(),
            max_steps: input.max_steps,
            forward: forward.into(),
            debug_view: input.debug_view,
            right: (right * half).into(),
            width: internal.0,
            up: (up * half / aspect).into(),
            height: internal.1,
            sun: sun.into(),
            n: self.volume.n,
            jitter: [0.0, 0.0],
            time: input.time,
            _pad: 0,
        };
        let scale = present::hud_scale(output_size.1);
        let present_params = PresentUniform {
            uv_scale: [1.0, 1.0],
            output_size: [output_size.0 as f32, output_size.1 as f32],
            hud_origin: [12.0 * scale, 12.0 * scale],
            hud_scale: scale,
            hud_enabled: input.hud_enabled as u32,
            hud_cols: HUD_COLS,
            hud_rows: HUD_ROWS,
            _pad: [0; 2],
        };

        let mut enc = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        self.timers.begin_frame();
        let t_primary = self.timers.pass("primary");
        self.scene
            .encode(&self.ctx, &mut enc, &scene_params, self.timers.compute_writes(t_primary));
        let t_present = self.timers.pass("upscale+hud");
        self.present
            .encode(&self.ctx, &mut enc, target, &present_params, self.timers.render_writes(t_present));
        self.timers.resolve(&mut enc);
        self.ctx.queue.submit([enc.finish()]);
        self.timers.after_submit();
    }

    /// Poll for finished GPU work and timer results. Non-blocking.
    pub fn poll(&mut self) -> bool {
        let _ = self.ctx.device.poll(wgpu::PollType::Poll);
        self.timers.collect()
    }

    /// Render one frame into an offscreen RGBA8 sRGB image and read it back
    /// (headless runs and screenshots). Requires `output_format` to be
    /// `Rgba8UnormSrgb`.
    pub fn render_to_image(&mut self, size: (u32, u32), input: &FrameInput) -> Vec<u8> {
        assert_eq!(self.output_format, wgpu::TextureFormat::Rgba8UnormSrgb);
        let texture = self.ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen output"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.output_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        self.render(&view, size, input);
        read_texture_rgba8(&self.ctx, &texture, size)
    }
}

pub fn read_texture_rgba8(ctx: &GpuContext, texture: &wgpu::Texture, size: (u32, u32)) -> Vec<u8> {
    let row = size.0 * 4;
    let padded = row.div_ceil(256) * 256;
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("image readback"),
        size: (padded * size.1) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(size.1),
            },
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );
    ctx.queue.submit([enc.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let data = buffer.get_mapped_range(..).expect("mapped").to_vec();
    buffer.unmap();
    let mut out = Vec::with_capacity((row * size.1) as usize);
    for y in 0..size.1 as usize {
        let start = y * padded as usize;
        out.extend_from_slice(&data[start..start + row as usize]);
    }
    out
}
