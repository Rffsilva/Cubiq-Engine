//! Everything one frame needs, shared by the windowed viewer, the bench and
//! the headless tools: renderer, streamer, scene, camera, edits.

use std::sync::Arc;

use glam::{DVec3, Vec3};
use voxel_core::{Settings, WorldPos};
use voxel_gen::{Edit, EditList, Scene, make_source};
use voxel_render::renderer::camera_basis;
use voxel_render::{FrameInput, GpuContext, Renderer, Toggles};
use voxel_stream::gpu_layout::{LevelGpu, box_relative_top, level_gpu};
use voxel_stream::{ClipLayout, GpuSink, Streamer, StreamerConfig};

use crate::camera::FlyCamera;

pub const SEED: u32 = 1;

pub const DEBUG_VIEWS: [&str; 9] = [
    "shaded",
    "normals",
    "levels",
    "step heat map",
    "fallback",
    "albedo",
    "ambient occlusion",
    "shadow",
    "distance",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    Carve,
    Place,
}

pub struct Engine {
    pub renderer: Renderer,
    pub streamer: Streamer,
    pub edits: Arc<EditList>,
    pub scene: Scene,
    pub camera: FlyCamera,
    pub settings: Settings,
    pub toggles: Toggles,
    pub debug_view: u32,
    pub sun: Vec3,
    pub edit_radius: f64,
    pub place_material: u16,
    pub workers: usize,
    pending_edit: Option<EditMode>,
    last_pos: WorldPos,
    pub velocity: Vec3,
    pub reset_history: bool,
    pub edits_applied: usize,
}

pub fn make_streamer(settings: &Settings, renderer: &Renderer, scene: Scene, edits: &Arc<EditList>, workers: usize) -> Streamer {
    let layout = ClipLayout::new(settings.levels, settings.level_box_chunks, settings.clip_table_chunks);
    let cfg = StreamerConfig {
        layout,
        pools: renderer.world.layout.clone(),
        workers,
        upload_budget_bytes: settings.upload_budget_bytes_per_frame,
        backlog_bytes: settings.payload_backlog_bytes,
    };
    Streamer::new(cfg, make_source(scene, SEED, edits.clone()))
}

/// Camera start for a scene: spawn point, looking along +x a little down.
pub fn spawn_camera(streamer: &Streamer) -> FlyCamera {
    FlyCamera::new(streamer.source().spawn_point())
}

impl Engine {
    /// `workers`: generation threads (0 = inline, for tests).
    pub fn new(
        ctx: GpuContext,
        settings: Settings,
        scene: Scene,
        pool_scale: f64,
        format: wgpu::TextureFormat,
        output: (u32, u32),
        workers: usize,
    ) -> Self {
        let renderer = Renderer::new(ctx, settings.clone(), pool_scale, format, output);
        let edits = Arc::new(EditList::default());
        let streamer = make_streamer(&settings, &renderer, scene, &edits, workers);
        let camera = spawn_camera(&streamer);
        let last_pos = camera.pos;
        Self {
            renderer,
            streamer,
            edits,
            scene,
            camera,
            settings,
            toggles: Toggles::default(),
            debug_view: 0,
            sun: Vec3::new(0.48, 0.72, 0.30).normalize(),
            edit_radius: 1.5,
            place_material: voxel_core::materials::id::PLACED,
            workers,
            pending_edit: None,
            last_pos,
            velocity: Vec3::ZERO,
            reset_history: true,
            edits_applied: 0,
        }
    }

    /// Switch scene: new streamer, fresh pools, camera at the spawn point.
    pub fn set_scene(&mut self, scene: Scene) {
        self.edits.clear();
        {
            let mut sink = self.renderer.world.sink(&self.renderer.ctx.queue);
            self.streamer.reset(&mut sink);
        }
        self.streamer = make_streamer(&self.settings, &self.renderer, scene, &self.edits, self.workers);
        self.renderer.world.clear_clip();
        self.scene = scene;
        self.camera = spawn_camera(&self.streamer);
        self.last_pos = self.camera.pos;
        self.reset_history = true;
    }

    /// Jump the camera, keeping height above ground.
    pub fn teleport(&mut self, to_xz: (f64, f64)) {
        let here = self.camera.pos.to_metres();
        let src = self.streamer.source().clone();
        let above = here.y - src.ground_height(here.x, here.z);
        let y = src.ground_height(to_xz.0, to_xz.1) + above.max(1.8);
        self.camera.pos = WorldPos::from_metres(DVec3::new(to_xz.0, y, to_xz.1));
        self.last_pos = self.camera.pos;
        self.velocity = Vec3::ZERO;
        self.reset_history = true;
    }

    pub fn request_edit(&mut self, mode: EditMode) {
        self.pending_edit = Some(mode);
        self.renderer.request_pick();
    }

    /// Apply a sphere edit at a world point (also used by the bench).
    pub fn apply_edit(&mut self, mode: EditMode, point: DVec3, normal: Vec3, sink: Option<&mut dyn GpuSink>) {
        let r = self.edit_radius;
        let (center, material) = match mode {
            EditMode::Carve => (point - normal.as_dvec3() * (r * 0.3), 0),
            EditMode::Place => (point + normal.as_dvec3() * (r * 0.8), self.place_material),
        };
        self.edits.push(Edit {
            center,
            radius: r,
            material,
        });
        let lo = center - DVec3::splat(r + 0.5);
        let hi = center + DVec3::splat(r + 0.5);
        match sink {
            Some(s) => self.streamer.invalidate(lo, hi, s),
            None => {
                let mut s = self.renderer.world.sink(&self.renderer.ctx.queue);
                self.streamer.invalidate(lo, hi, &mut s);
            }
        }
        self.edits_applied += 1;
    }

    /// Streaming and edits for one frame. Call before `frame_input`.
    pub fn update(&mut self, dt: f64) {
        self.update_with(dt, None);
    }

    /// As `update`, writing through an extra sink as well (self test mirror).
    pub fn update_with(&mut self, dt: f64, mirror: Option<&mut dyn GpuSink>) {
        if dt > 0.0 {
            let moved = (self.camera.pos.to_metres() - self.last_pos.to_metres()).as_vec3();
            let v = moved / dt as f32;
            // Smooth: a single long frame should not spike the prediction.
            self.velocity = self.velocity.lerp(v, 0.3);
        }
        self.last_pos = self.camera.pos;
        if let Some(p) = self.renderer.take_pick()
            && let Some(mode) = self.pending_edit.take()
            && let Some(point) = p.point
        {
            self.apply_edit(mode, point, p.normal, None);
        }
        let (forward, _, _) = camera_basis(self.camera.yaw, self.camera.pitch);
        let renderer = &mut self.renderer;
        let mut sink = renderer.world.sink(&renderer.ctx.queue);
        match mirror {
            Some(m) => {
                let mut tee = voxel_stream::TeeSink { a: &mut sink, b: m };
                self.streamer.update(self.camera.pos, self.velocity, forward, dt, &mut tee);
            }
            None => self.streamer.update(self.camera.pos, self.velocity, forward, dt, &mut sink),
        }
    }

    pub fn frame_input(&mut self, time: f32, hud: bool) -> FrameInput {
        let cam_m = self.camera.pos.to_metres();
        let table = self.streamer.layout().table;
        let tops = self.streamer.level_tops();
        let levels = self
            .streamer
            .boxes()
            .iter()
            .zip(tops)
            .map(|(b, top)| LevelGpu {
                top: box_relative_top(b, top),
                ..level_gpu(b, cam_m, table)
            })
            .collect();
        let reset = std::mem::take(&mut self.reset_history);
        FrameInput {
            camera: self.camera.pos,
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            hfov: self.camera.hfov,
            sun: self.sun,
            debug_view: self.debug_view,
            max_steps: self.settings.max_ray_steps,
            shadow_steps: (self.settings.max_ray_steps / 2).max(64),
            time,
            hud_enabled: hud,
            exposure: 1.0,
            toggles: self.toggles,
            levels,
            reset_history: reset,
            changed: None,
        }
    }

    /// Upload pending world writes without rendering (no drawable this
    /// frame), so they do not accumulate.
    pub fn flush_world(&mut self) {
        self.renderer.world.flush(&self.renderer.ctx.queue);
        self.renderer.world.begin_frame();
        self.renderer.ctx.queue.submit([]);
        let _ = self.renderer.ctx.device.poll(wgpu::PollType::Poll);
    }

    /// Headless: stream (and render nothing) until every wanted chunk is
    /// loaded, or `max_s` passes. Returns seconds taken, or None on timeout.
    pub fn settle(&mut self, max_s: f64) -> Option<f64> {
        let start = std::time::Instant::now();
        loop {
            self.update(1.0 / 60.0);
            self.renderer.world.flush(&self.renderer.ctx.queue);
            self.renderer.world.begin_frame();
            if self.streamer.idle() {
                let _ = self.renderer.ctx.device.poll(wgpu::PollType::wait_indefinitely());
                return Some(start.elapsed().as_secs_f64());
            }
            if start.elapsed().as_secs_f64() > max_s {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}
