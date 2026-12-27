//! Frame orchestration: beam, primary, shadow, shade, temporal upscale, then
//! tonemap + HUD + present, each wrapped in GPU timers. Also dynamic
//! resolution, the edit pick readback and image readbacks for tests.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use glam::{DVec3, Vec3};
use voxel_core::{Settings, WorldPos};
use voxel_stream::gpu_layout::{LevelGpu, MAX_LEVELS};

use crate::bloom::BloomPass;
use crate::frame::*;
use crate::frame_clock::FrameClock;
use crate::gpu::GpuContext;
use crate::objects::ObjectsGpu;
use crate::passes::WorldPasses;
use crate::present::{self, Grade, HUD_COLS, HUD_ROWS, PresentExtra, PresentPass, PresentUniform};
use crate::strands::{StrandFrame, StrandPass, Wind};
use crate::textures::Textures;
use crate::timers::{GpuTimers, PassTiming};
use crate::world::WorldGpu;

/// Water waves repeat every this many metres (shade.wgsl WATER_PERIOD).
const WATER_PERIOD_M: f64 = 1024.0;

/// Layers of smooth glass that show behind each other. Where there are more,
/// the farthest and the nearest show.
const GLASS_LAYERS: usize = 4;

/// Light cache rays per tile on a frame that starts from scratch
/// (teleports, MCP pictures), so the first pictures are not grainy.
const GI_WARMUP_RAYS: u32 = 48;

/// Feature switches (debug keys, benchmark A/B runs, the self test).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Toggles {
    pub beam: bool,
    pub shadows: bool,
    pub temporal: bool,
    pub ao: bool,
    pub crossfade: bool,
    pub cone_lod: bool,
    pub jitter: bool,
    /// Off by default: on the M5 it saved nothing in normal scenes and cost
    /// ~1 ms in lattice. Start primary rays from last frame's depth where that is provably
    /// safe (FLAG_REUSE).
    pub reuse: bool,
    /// Sun shadows: tiles of shadow rays trace on alternate frames and
    /// reproject last frame's result otherwise (FLAG_SHADOW_REUSE). Only
    /// while the sun is still and the world change list is known.
    pub shadow_reuse: bool,
    /// Bounced light from the light cache (FLAG_GI); needs
    /// Settings::gi_quality > 0.
    pub gi: bool,
    /// Surface textures (FLAG_TEXTURES); needs Settings::texture_size > 0.
    pub textures: bool,
    /// Rounded light (FLAG_ROUND); needs Settings::round_light > 0.
    pub round: bool,
    /// Grass blades, leaves and fur; needs Settings::strand_quality > 0.
    pub strands: bool,
}

impl Default for Toggles {
    fn default() -> Self {
        Self {
            beam: true,
            shadows: true,
            temporal: true,
            ao: true,
            crossfade: true,
            cone_lod: true,
            jitter: true,
            reuse: false,
            shadow_reuse: false,
            gi: true,
            textures: true,
            round: true,
            strands: true,
        }
    }
}

impl Toggles {
    fn flags(&self) -> u32 {
        let mut f = 0;
        for (on, bit) in [
            (self.crossfade, FLAG_CROSSFADE),
            (self.cone_lod, FLAG_CONE_LOD),
            (self.beam, FLAG_BEAM),
            (self.shadows, FLAG_SHADOWS),
            (self.temporal, FLAG_TEMPORAL),
            (self.ao, FLAG_AO),
            (self.reuse, FLAG_REUSE),
            (self.shadow_reuse, FLAG_SHADOW_REUSE),
            (self.gi, FLAG_GI),
            (self.textures, FLAG_TEXTURES),
            (self.round, FLAG_ROUND),
        ] {
            if on {
                f |= bit;
            }
        }
        f
    }
}

/// What the app hands the renderer each frame.
#[derive(Clone, Debug)]
pub struct FrameInput {
    pub camera: WorldPos,
    pub yaw: f32,
    pub pitch: f32,
    /// Horizontal field of view in radians.
    pub hfov: f32,
    /// Camera tilt round the view direction, radians (positive leans right).
    pub roll: f32,
    pub sun: Vec3,
    pub debug_view: u32,
    pub max_steps: u32,
    pub shadow_steps: u32,
    pub time: f32,
    pub hud_enabled: bool,
    pub exposure: f32,
    pub toggles: Toggles,
    /// One entry per clipmap level, from the streamer's boxes.
    pub levels: Vec<LevelGpu>,
    /// Drop temporal history (teleports, scene changes).
    pub reset_history: bool,
    /// World-space boxes whose contents changed since the last frame
    /// (streaming uploads and evictions, edits), as (min, max) in metres
    /// relative to the camera. Rays through them may not reuse last
    /// frame's depth. None = too many to list: no reuse this frame.
    pub changed: Option<Vec<[Vec3; 2]>>,
}

/// Result of a centre-pixel pick (world editing).
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    /// Hit point in world metres, or None on sky.
    pub point: Option<DVec3>,
    /// Surface normal of the hit face.
    pub normal: Vec3,
    pub level: u32,
}

struct PrevCam {
    pos: WorldPos,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    size: (u32, u32),
    output: (u32, u32),
    sun: Vec3,
    /// Whether the frame traced shadows: with them off its shadow image
    /// holds `lit = 1` everywhere, which shadow reuse must not take.
    shadows: bool,
    /// Level 0's box (min chunk, size in chunks): depth reuse compares
    /// level 0 between frames and needs it unchanged.
    box0: Option<([i32; 3], i32)>,
}

const PICK_IDLE: u8 = 0;
const PICK_MAPPING: u8 = 1;
const PICK_READY: u8 = 2;

pub struct Renderer {
    pub ctx: GpuContext,
    pub settings: Settings,
    pub world: WorldGpu,
    /// Moving voxel objects drawn with the world.
    pub objects: ObjectsGpu,
    textures: Textures,
    /// Smooth, jointed figures: people, clothes, hair.
    pub smooth: crate::smooth::SmoothGpu,
    pub passes: WorldPasses,
    pub present: PresentPass,
    pub bloom: BloomPass,
    /// Visual effects of the next frames: shapes measured from the eye,
    /// farthest first (`voxel_flare::Frame::finish`), and what happens to
    /// the whole picture. Its lamps and its shake are the caller's to apply.
    /// A plain frame costs nothing and changes nothing.
    pub flare: voxel_flare::Frame,
    /// A picture (RGBA8, as big as the output) the effects are drawn over
    /// in place of the world's own, which only hides them where it stands
    /// in front: motion blur under sharp effects. For `Rgba8UnormSrgb`
    /// outputs; without effects it does nothing.
    pub under: Option<Vec<u8>>,
    flares: crate::flare::FlarePass,
    /// The last frame showed a backdrop in the world's place.
    alone: bool,
    /// Colour grading and bloom strength (the world's lighting).
    pub grade: Grade,
    pub timers: GpuTimers,
    /// The GPU's time for whole frames, where the passes cannot all be timed.
    pub clock: FrameClock,
    /// The caller submits more for each frame after [`Renderer::render`]
    /// (screens over the world) and closes [`Renderer::clock`] itself.
    pub more_orders: bool,
    smooth_bound: bool,
    pub output_format: wgpu::TextureFormat,
    pub frame_index: u32,
    /// Sun, sky, ambient, bounce, fog and glow for the shade pass; the
    /// sun's direction comes with each [`FrameInput`].
    pub light: crate::frame::LightUniform,
    /// Lamps that light what is near them; the nearest few are shaded.
    pub lamps: Vec<crate::frame::Lamp>,
    /// Wind over grass, leaves and fur (the world's lighting settings).
    pub wind: Wind,
    /// Grass, leaves and fur; none when the quality is 0.
    pub strands: Option<StrandPass>,
    /// The last frame drew strands (temporal reads its distances).
    strands_drawn: bool,
    /// Internal size as a share of the output, per axis (start value, then
    /// whatever the dynamic resolution controller last chose).
    pub scale: f32,
    /// Dynamic resolution controller (`settings.dynamic_res`). Textures are
    /// allocated at its largest size; smaller frames render into the
    /// top-left sub-rect and the upscaler reads them by UV.
    pub dynres: Option<voxel_core::DynRes>,
    /// Fixed scale (bench A/B runs, tests): disables the controller.
    pub fixed_scale: Option<f32>,
    /// Time every pass by itself on GPUs without timestamp queries (GitHub's
    /// Macs): each pass is submitted alone and waited for. Slower than a real
    /// frame, so only for measuring; read the times with `split_times`.
    pub split_passes: bool,
    split_times: Vec<PassTiming>,
    in_flight: std::collections::VecDeque<wgpu::SubmissionIndex>,
    pub render_size: (u32, u32),
    pub last_parity: usize,
    /// Which reach image the last frame wrote (the next one reads it). Kept
    /// apart from the frame parity, which tests rewind.
    reach_slot: usize,
    /// Whether the last frame's primary rays could reuse depth (stats).
    pub reuse_active: bool,
    /// Primary was compiled with the reach reduction (OPT_REUSE_TILES):
    /// without it depth reuse stays off whatever the toggle says.
    reuse_tiles: bool,
    prev: Option<PrevCam>,
    pick_buf: wgpu::Buffer,
    pick_state: Arc<AtomicU8>,
    pick_requested: bool,
    pick_ray: (WorldPos, Vec3),
}

pub fn camera_basis(yaw: f32, pitch: f32) -> (Vec3, Vec3, Vec3) {
    let forward = Vec3::new(yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos()).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    (forward, right, up)
}

/// Scaled basis as the shaders use it: `forward + right * ndc.x + up * ndc.y`.
pub fn scaled_basis(yaw: f32, pitch: f32, hfov: f32, size: (u32, u32)) -> (Vec3, Vec3, Vec3) {
    scaled_basis_rolled(yaw, pitch, 0.0, hfov, size)
}

/// [`camera_basis`] tilted round the view direction by `roll` radians
/// (positive leans right).
pub fn rolled_basis(yaw: f32, pitch: f32, roll: f32) -> (Vec3, Vec3, Vec3) {
    let (f, r, u) = camera_basis(yaw, pitch);
    rolled_basis_of(f, r, u, roll)
}

/// A basis tilted round its forward direction by `roll` radians.
pub fn rolled_basis_of(f: Vec3, r: Vec3, u: Vec3, roll: f32) -> (Vec3, Vec3, Vec3) {
    if roll == 0.0 {
        return (f, r, u);
    }
    let (s, c) = roll.sin_cos();
    (f, r * c - u * s, u * c + r * s)
}

/// [`scaled_basis`] with a camera tilt.
pub fn scaled_basis_rolled(yaw: f32, pitch: f32, roll: f32, hfov: f32, size: (u32, u32)) -> (Vec3, Vec3, Vec3) {
    let (f, r, u) = rolled_basis(yaw, pitch, roll);
    let half = (hfov * 0.5).tan();
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    (f, r * half, u * half / aspect)
}

/// Ray direction for internal pixel coordinate `px` (pixel centre = i + 0.5),
/// as `camera_dir` in world.wgsl computes it.
pub fn pixel_dir(basis: (Vec3, Vec3, Vec3), px: (f32, f32), size: (u32, u32)) -> Vec3 {
    let ndc = (px.0 / size.0 as f32 * 2.0 - 1.0, 1.0 - px.1 / size.1 as f32 * 2.0);
    (basis.0 + basis.1 * ndc.0 + basis.2 * ndc.1).normalize()
}

/// Frames the CPU may queue ahead of the GPU.
const MAX_FRAMES_IN_FLIGHT: usize = 2;

/// Cross-fade threshold (one per 8x8 pixel tile), as `pixel_noise` in
/// world.wgsl.
pub fn pixel_noise(x: u32, y: u32, frame: u32) -> f32 {
    (voxel_core::hash::hash2((x >> 3) as i32, (y >> 3) as i32, frame) >> 8) as f32 / 16_777_216.0
}

/// The dynamic resolution controller and the allocation size for `output`.
fn dynres_for(settings: &Settings, output: (u32, u32)) -> (Option<voxel_core::DynRes>, (u32, u32), f32) {
    let base = settings.internal_size(output);
    let start = base.1 as f32 / output.1.max(1) as f32;
    if settings.dynamic_res {
        let ctl = voxel_core::DynRes::new(settings.dynres_config(), base, output);
        let alloc = ctl.max_size();
        (Some(ctl), alloc, start)
    } else {
        (None, base, start)
    }
}

fn scaled(output: (u32, u32), s: f32) -> (u32, u32) {
    (
        ((output.0 as f32 * s).round() as u32).max(8),
        ((output.1 as f32 * s).round() as u32).max(8),
    )
}

/// The copy to the screen and the uploads, which the timers do not see.
const UNTIMED_MS: f64 = 1.0;

/// Submits and waits for each pass by itself (`Renderer::split_passes`).
struct SplitClock<'a> {
    on: bool,
    ctx: &'a GpuContext,
    times: Vec<PassTiming>,
}

impl SplitClock<'_> {
    /// Run what is recorded so far, time it as `name` and start afresh.
    fn cut(&mut self, enc: &mut wgpu::CommandEncoder, name: &'static str) {
        if !self.on {
            return;
        }
        let fresh = self.ctx.device.create_command_encoder(&Default::default());
        let done = std::mem::replace(enc, fresh).finish();
        let start = std::time::Instant::now();
        self.ctx.queue.submit([done]);
        let _ = self.ctx.device.poll(wgpu::PollType::wait_indefinitely());
        self.times.push(PassTiming {
            name,
            ms: start.elapsed().as_secs_f64() * 1e3,
        });
    }
}

impl Renderer {
    /// `pool_scale` shrinks the world pools (software GPUs, CI).
    pub fn new(ctx: GpuContext, settings: Settings, pool_scale: f64, output_format: wgpu::TextureFormat, output: (u32, u32)) -> Self {
        let world = WorldGpu::new(&ctx, &settings, pool_scale);
        let (dynres, alloc, start) = dynres_for(&settings, output);
        // Model pool: a quarter of the world pools' scale, at least 16 MB.
        let objects = ObjectsGpu::new(&ctx, ((128.0 * pool_scale) as u32).max(16));
        let palette = voxel_core::materials::Palette::new(voxel_core::materials::table());
        let mut textures = Textures::new(&ctx, settings.texture_size);
        textures.update(&ctx, &palette);
        let passes = WorldPasses::new(&ctx, &world, &objects, &textures, (alloc, output), &settings);
        let smooth = crate::smooth::SmoothGpu::new(&ctx);
        let strands = StrandPass::new(&ctx, &settings, &world, &passes);
        let mut present = PresentPass::new(&ctx, output_format);
        let mut bloom = BloomPass::new(&ctx, settings.bloom_levels);
        {
            let h = &passes.images.history;
            bloom.set_sources(&ctx, passes.images.output, [&h[0].view, &h[1].view]);
            present.set_sources(&ctx, &[&h[0].view, &h[1].view], &PresentExtra { bloom: bloom.result() });
        }
        let mut flares = crate::flare::FlarePass::new(&ctx, output_format);
        flares.lifelike_work = settings.effects_work;
        let clock = FrameClock::new(&ctx.adapter);
        let timers = GpuTimers::new(&ctx.device, &ctx.queue, ctx.timestamps);
        let pick_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pick readback"),
            size: 512,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            ctx,
            settings,
            world,
            objects,
            textures,
            smooth,
            passes,
            present,
            bloom,
            flare: Default::default(),
            under: None,
            flares,
            alone: false,
            grade: Grade::default(),
            timers,
            clock,
            more_orders: false,
            smooth_bound: false,
            output_format,
            frame_index: 0,
            light: Default::default(),
            lamps: Vec::new(),
            wind: Wind::default(),
            strands,
            strands_drawn: false,
            scale: start,
            dynres,
            fixed_scale: None,
            split_passes: false,
            split_times: Vec::new(),
            in_flight: std::collections::VecDeque::new(),
            render_size: scaled(output, start),
            last_parity: 0,
            reach_slot: 0,
            reuse_active: false,
            reuse_tiles: crate::shaders::world_const_bool("OPT_REUSE_TILES"),
            prev: None,
            pick_buf,
            pick_state: Arc::new(AtomicU8::new(PICK_IDLE)),
            pick_requested: false,
            pick_ray: (WorldPos::default(), Vec3::Z),
        }
    }

    /// The materials to draw with, and their textures. Voxels already on
    /// the GPU take the new look.
    pub fn set_palette(&mut self, p: &voxel_core::materials::Palette) {
        self.world.set_materials(&self.ctx.queue, &p.list);
        if self.textures.update(&self.ctx, p) {
            self.passes.set_textures(&self.ctx, &self.textures);
            self.smooth_bound = false;
        }
    }

    pub fn internal_size(&self) -> (u32, u32) {
        self.render_size
    }

    pub fn set_hud(&mut self, lines: &[String]) {
        self.present.set_hud_text(&self.ctx, lines);
    }

    fn ensure_output(&mut self, output: (u32, u32)) {
        if self.passes.images.output == output {
            return;
        }
        let (dynres, alloc, start) = dynres_for(&self.settings, output);
        self.dynres = dynres;
        self.scale = start;
        self.passes.resize(&self.ctx, alloc, output);
        self.smooth_bound = false;
        let h = &self.passes.images.history;
        self.bloom.set_sources(&self.ctx, output, [&h[0].view, &h[1].view]);
        self.present.set_sources(
            &self.ctx,
            &[&h[0].view, &h[1].view],
            &PresentExtra {
                bloom: self.bloom.result(),
            },
        );
        self.prev = None;
    }

    /// Dynamic resolution: call with each finished frame's total GPU time
    /// (the timestamps arrive a few frames late; the controller accounts for
    /// that). No effect when off or while `fixed_scale` is set.
    pub fn update_scale(&mut self, gpu_ms: f64) {
        if self.fixed_scale.is_some() {
            return;
        }
        if let Some(ctl) = &mut self.dynres {
            if ctl.update(gpu_ms) {
                self.scale = ctl.size().1 as f32 / self.passes.images.output.1.max(1) as f32;
            }
            self.flares.lifelike_work = self.settings.effects_work * ctl.relief();
        }
    }

    /// Dynamic resolution from what the GPU has finished: call once a frame
    /// after [`Renderer::poll`], with what it returned. Follows the whole
    /// frame's time where that is known, else the sum of the timed passes.
    pub fn steer(&mut self, new_timings: bool) {
        let finished = self.clock.take();
        if self.clock.exact() {
            for f in finished {
                self.update_scale(f.ms);
            }
        } else if new_timings {
            let total: f64 = self.timers.latest().iter().map(|p| p.ms).sum();
            self.update_scale(total + UNTIMED_MS);
        }
    }

    /// Controller scale relative to the preset's internal size (1.0 = the
    /// preset), `None` when dynamic resolution is off.
    pub fn dynres_scale(&self) -> Option<f32> {
        self.dynres.as_ref().map(|c| c.scale())
    }

    /// Ask for the centre pixel's surface next frame (world editing).
    pub fn request_pick(&mut self) {
        if self.pick_state.load(Ordering::Acquire) == PICK_IDLE {
            self.pick_requested = true;
        }
    }

    /// The pick result, once the GPU has finished it.
    pub fn take_pick(&mut self) -> Option<Pick> {
        if self.pick_state.load(Ordering::Acquire) != PICK_READY {
            return None;
        }
        let words: Vec<u32> = {
            let data = self.pick_buf.get_mapped_range(..).expect("pick mapped");
            bytemuck::cast_slice(&data).to_vec()
        };
        self.pick_buf.unmap();
        self.pick_state.store(PICK_IDLE, Ordering::Release);
        let t = f32::from_bits(words[0]);
        let id = words[64];
        let face = id & 7;
        let (cam, dir) = self.pick_ray;
        let normal = if face < 6 {
            let mut n = Vec3::ZERO;
            n[(face / 2) as usize] = if face & 1 == 1 { -1.0 } else { 1.0 };
            n
        } else {
            Vec3::ZERO
        };
        Some(Pick {
            point: (face < 6 && t < 1.0e8).then(|| cam.to_metres() + dir.as_dvec3() * t as f64),
            normal,
            level: (id >> 3) & 7,
        })
    }

    /// Encode and submit one frame into `target`.
    pub fn render(&mut self, target: &wgpu::TextureView, output: (u32, u32), input: &FrameInput) {
        self.ensure_output(output);
        // Timed pass by pass, uploads are a step of their own.
        let uploads = self.world.uploads();
        let alloc = self.passes.images.alloc;
        let size = match (&self.dynres, self.fixed_scale) {
            // Controller sizes are already multiples of 8 and inside alloc.
            (Some(ctl), None) => ctl.size(),
            _ => {
                let scale = self.fixed_scale.unwrap_or(self.scale).clamp(0.05, 1.0);
                let s = scaled(output, scale);
                (s.0.min(alloc.0), s.1.min(alloc.1))
            }
        };
        self.render_size = size;
        let parity = (self.frame_index % 2) as usize;
        // Shadow reuse reads the other shadow image, which must hold the
        // last frame's (tests rewind frame_index).
        let shadow_prev_ok = self.last_parity != parity;
        self.last_parity = parity;
        let (forward, right, up) = scaled_basis_rolled(input.yaw, input.pitch, input.roll, input.hfov, size);
        let pixel_angle = 2.0 * (input.hfov * 0.5).tan() / size.0 as f32;
        self.objects.prepare(&self.ctx.queue, input.camera.to_metres(), pixel_angle as f64);
        let clear = &self.world.clear;
        self.passes
            .set_all_solid(&self.ctx.queue, !self.world.seen.meets(clear) && !self.objects.seen.meets(clear));
        let history_valid = !input.reset_history && self.prev.as_ref().is_some_and(|p| p.output == output);
        let prev = self.prev.as_ref();
        let prev_delta = prev
            .map(|p| (p.pos.to_metres() - input.camera.to_metres()).as_vec3())
            .unwrap_or(Vec3::ZERO);
        let mut levels = [LevelGpu::default(); MAX_LEVELS];
        for (dst, l) in levels.iter_mut().zip(&input.levels) {
            *dst = *l;
        }
        // Depth reuse needs last frame's reach image to belong to the frame
        // `prev` describes (true whenever `prev` is set: every frame writes
        // one), an unchanged level 0 box and a change list.
        let box0 = input.levels.first().map(|l| (l.box_min, l.box_chunks));
        let reuse = input.toggles.reuse
            && self.reuse_tiles
            && history_valid
            && input.changed.is_some()
            && box0.is_some()
            && prev.is_some_and(|p| p.box0 == box0);
        // A painted backdrop over everything: the world is not drawn, and the
        // picture before the cut is no part of the one after it.
        let alone = self.flare.screen.backdrop.is_some_and(|b| b.full);
        let cut = std::mem::replace(&mut self.alone, alone) != alone;
        let reuse = reuse && !alone && !cut;
        self.reuse_active = reuse;
        if reuse {
            let mask = crate::reuse_mask::build_tile_mask(input.changed.as_deref(), forward, right, up, size.0, size.1);
            self.passes.write_change_mask(&self.ctx.queue, size, &mask);
        }
        let reach_write = 1 - self.reach_slot;
        let jitter = if input.toggles.jitter {
            halton_jitter(self.frame_index)
        } else {
            [0.0, 0.0]
        };
        let fu = FrameUniform {
            forward: forward.into(),
            width: size.0,
            right: right.into(),
            height: size.1,
            up: up.into(),
            frame_index: self.frame_index,
            sun: input.sun.normalize().into(),
            num_levels: input.levels.len().min(MAX_LEVELS) as u32,
            jitter,
            cone_slope: pixel_angle,
            cone0: 0.0,
            table: self.world.table as i32,
            max_steps: if alone { 0 } else { input.max_steps },
            flags: {
                let mut f = input.toggles.flags();
                if self.smooth.active() {
                    f |= crate::frame::FLAG_PEOPLE;
                }
                if alone {
                    f |= crate::frame::FLAG_ALONE;
                }
                if !reuse {
                    f &= !FLAG_REUSE;
                }
                if self.passes.gi.quality == 0 {
                    f &= !FLAG_GI;
                }
                // Last frame's shadows are only reusable from the same sun.
                // Edits and streaming lag at most SHADOW_REUSE_MAX_AGE frames.
                if !(history_valid
                    && !cut
                    && shadow_prev_ok
                    && input.changed.is_some()
                    && prev.is_some_and(|p| p.sun == input.sun && p.shadows))
                {
                    f &= !FLAG_SHADOW_REUSE;
                }
                f
            },
            debug_view: input.debug_view,
            prev_forward: prev.map(|p| p.forward).unwrap_or(forward).into(),
            out_width: output.0,
            prev_right: prev.map(|p| p.right).unwrap_or(right).into(),
            out_height: output.1,
            prev_up: prev.map(|p| p.up).unwrap_or(up).into(),
            time: input.time,
            prev_delta: prev_delta.into(),
            history_valid: (history_valid && !cut) as u32,
            mat_base: self.world.mat_bases(),
            shadow_steps: input.shadow_steps,
            alloc_size: [alloc.0, alloc.1],
            prev_size: prev.map(|p| [p.size.0, p.size.1]).unwrap_or([size.0, size.1]),
            levels,
        };
        self.ctx.queue.write_buffer(&self.passes.frame_buffer, 0, bytemuck::bytes_of(&fu));
        let mut light = self.light;
        let cam = input.camera.to_metres();
        light.camera_y = cam.y as f32;
        (light.lamps, light.lamp_count) = crate::frame::nearest_lamps(&self.lamps, cam);
        if light.contact > 0.0 {
            (light.contacts, light.contact_count) = self.smooth.contacts(cam);
        }
        light.water_origin = [cam.x.rem_euclid(WATER_PERIOD_M) as f32, cam.z.rem_euclid(WATER_PERIOD_M) as f32];
        if !self.settings.height_fog {
            light.fog_height = 0.0;
        }
        self.ctx
            .queue
            .write_buffer(&self.passes.light_buffer, 0, bytemuck::bytes_of(&light));
        let grade = if self.settings.grading {
            self.grade
        } else {
            // Ink is the game's look, not a grade: it stays.
            Grade {
                bloom: self.grade.bloom,
                ink: self.grade.ink,
                keep: self.grade.keep,
                ..Grade::default()
            }
        };
        let bloom_on = grade.bloom > 0.0 && self.bloom.enabled();
        let scale_hud = present::hud_scale(output.1);
        let present_params = PresentUniform {
            uv_scale: [1.0, 1.0],
            output_size: [output.0 as f32, output.1 as f32],
            hud_origin: [12.0 * scale_hud, 12.0 * scale_hud],
            hud_scale: scale_hud,
            hud_enabled: input.hud_enabled as u32,
            hud_cols: HUD_COLS,
            hud_rows: HUD_ROWS,
            exposure: input.exposure,
            bloom: if bloom_on {
                grade.bloom / self.bloom.level_count().max(1) as f32
            } else {
                0.0
            },
            saturation: grade.saturation,
            contrast: grade.contrast,
            warmth: grade.warmth,
            vignette: grade.vignette,
            ink: grade.ink,
            keep_on: if grade.keep.is_some() { 1.0 } else { 0.0 },
            _pad0: [0.0; 2],
            keep: grade.keep.unwrap_or_default(),
            _pad1: 0.0,
        };

        let people = self.smooth.active();
        if people {
            let sun = input.sun.normalize();
            let camera = input.camera.to_metres();
            self.smooth.prepare(
                &self.ctx,
                camera,
                (forward, right, up),
                sun,
                size,
                jitter,
                self.frame_index,
                self.passes.see_through(),
            );
            if self.smooth.fit(&self.ctx, alloc, self.passes.medium_buffer().is_some()) || !self.smooth_bound {
                self.passes.bind_smooth(&self.ctx, &self.smooth);
                self.smooth_bound = true;
            }
        }
        // Strands belong to the picture, not to the debug views.
        let strands_on = input.toggles.strands
            && !alone
            && input.debug_view == 0
            && self.strands.as_mut().is_some_and(|s| {
                s.prepare(
                    &self.ctx,
                    &self.world,
                    &self.objects,
                    &self.passes,
                    StrandFrame {
                        wind: self.wind,
                        history: history_valid && !cut,
                        size,
                    },
                )
            });
        let draw_strands = strands_on && self.strands.as_ref().is_some_and(|s| s.draws());
        let strands_drawn = [draw_strands, std::mem::replace(&mut self.strands_drawn, draw_strands)];

        let mut enc = self
            .ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        self.timers.begin_frame();
        let mut split = SplitClock {
            on: self.split_passes,
            ctx: &self.ctx,
            times: Vec::new(),
        };
        // This frame's uploads, then nothing at all: what one submission
        // costs by itself, to take off every pass.
        let mut uploads = uploads;
        if split.on {
            self.ctx.queue.submit(uploads.take());
        }
        split.cut(&mut enc, "upload");
        split.cut(&mut enc, "submit");
        let p = &self.passes;
        if input.toggles.beam {
            let t = self.timers.pass("beam");
            p.beam(&mut enc, size, self.timers.compute_writes(t));
            split.cut(&mut enc, "beam");
        }
        let t = self.timers.pass("primary");
        p.primary(&mut enc, parity, reach_write, size, self.timers.compute_writes(t));
        split.cut(&mut enc, "primary");
        if people {
            self.smooth.cast(&mut enc);
            split.cut(&mut enc, "smooth cast");
        }
        let t = self.timers.pass("shadow");
        p.shadow(&mut enc, parity, size, people, self.timers.compute_writes(t));
        split.cut(&mut enc, "shadow");
        let gi_on = input.toggles.gi && p.gi.quality > 0;
        if gi_on {
            // Pictures that start from scratch (teleports, MCP renders)
            // must not depend on what was drawn before.
            // Such a frame also warms the empty cache up with extra rays.
            let layers = if history_valid { 1 } else { GI_WARMUP_RAYS };
            if !history_valid {
                p.gi.clear(&mut enc);
            }
            let t = self.timers.pass("gi");
            let dark = (self.light.room_light < 1.0).then_some(&self.ctx);
            p.gi_update(dark, &mut enc, parity, size, layers, self.timers.compute_writes(t));
            split.cut(&mut enc, "gi");
            let t = self.timers.pass("gi resolve");
            p.gi_resolve(&mut enc, self.timers.compute_writes(t));
            split.cut(&mut enc, "gi resolve");
        }
        let t = self.timers.pass("shade");
        p.shade(&mut enc, parity, size, self.timers.compute_writes(t));
        split.cut(&mut enc, "shade");
        if people {
            let t = self.timers.pass("smooth probe");
            p.smooth_probe(&mut enc, self.smooth.drawn, self.timers.compute_writes(t));
            split.cut(&mut enc, "smooth probe");
            self.smooth.see(&self.ctx, &mut enc, &p.images.depth[parity].view, size, None);
            split.cut(&mut enc, "smooth draw");
            let t = self.timers.pass("smooth");
            p.smooth_light(&mut enc, parity, size, self.timers.compute_writes(t));
            split.cut(&mut enc, "smooth light");
        }
        // After people, who may stand behind glass or in water.
        if p.see_through() {
            let t = self.timers.pass("clear");
            p.clear(&mut enc, parity, people, self.timers.compute_writes(t));
            split.cut(&mut enc, "clear");
        }
        // Glass of figures goes over all of that.
        if people && self.smooth.has_glass() {
            // A bottle, what is in it, and the bottle's far side: from the
            // farthest to the nearest, each laid over those before.
            self.smooth.unpeel(&mut enc);
            for layer in 1..=GLASS_LAYERS {
                let near = layer == GLASS_LAYERS;
                self.smooth.see(&self.ctx, &mut enc, &p.images.depth[parity].view, size, Some(near));
                p.smooth_glass(&self.ctx, &mut enc, &self.smooth, parity, size);
            }
            split.cut(&mut enc, "smooth glass");
        }
        // After people, so that grass stands in front of their feet.
        if strands_on && let Some(s) = &mut self.strands {
            let t = self.timers.pass(crate::timers::STRANDS);
            s.gather(&mut enc, p, parity, self.timers.compute_writes(t));
            if draw_strands {
                s.draw(&mut enc, p, parity, size);
            }
            split.cut(&mut enc, "strands");
        }
        let t = self.timers.pass("temporal");
        p.temporal(&mut enc, parity, strands_drawn, self.timers.compute_writes(t));
        split.cut(&mut enc, "temporal");
        if bloom_on {
            let t = self.timers.pass("bloom");
            self.bloom
                .encode(&self.ctx, &mut enc, parity, input.exposure, self.timers.compute_writes(t));
            split.cut(&mut enc, "bloom");
        }
        // Not timed: render-pass timestamps on Apple's tile-based GPUs
        // report nonsense (seen on an M5), which poisoned the GPU totals.
        // The pass is a fullscreen blit plus HUD, well under 0.5 ms.
        let shown = if self.flare.is_plain() {
            None
        } else {
            let look = crate::flare::Look::new((forward, right, up), size, jitter);
            Some(
                self.flares
                    .prepare(&self.ctx, &self.flare, look, output, &self.passes.images.depth[parity].view),
            )
        };
        let under = self
            .under
            .as_ref()
            .filter(|u| u.len() as u64 == 4 * output.0 as u64 * output.1 as u64);
        match (&shown, under) {
            (Some(s), Some(u)) => s.lay(&self.ctx, u),
            _ => {
                let onto = shown.as_ref().map_or(target, |s| s.picture());
                self.present.encode(&self.ctx, &mut enc, onto, &present_params, parity, None);
            }
        }
        split.cut(&mut enc, "present");
        // Not timed either, for the same reason (`cubiq speed` splits it).
        if let Some(s) = &shown {
            s.encode(&mut enc, target);
            split.cut(&mut enc, "flare");
        }
        let split_times = split.times;
        let picking = self.pick_requested;
        if picking {
            let c = (size.0 / 2, size.1 / 2);
            let im = &self.passes.images;
            for (tex, offset) in [(&im.depth[parity].texture, 0u64), (&im.id.texture, 256)] {
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: tex,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: c.0, y: c.1, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &self.pick_buf,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset,
                            bytes_per_row: None,
                            rows_per_image: None,
                        },
                    },
                    wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
            }
            let (f, r, u) = (forward, right, up);
            let px = (c.0 as f32 + 0.5 + jitter[0], c.1 as f32 + 0.5 + jitter[1]);
            self.pick_ray = (input.camera, pixel_dir((f, r, u), px, size));
        }
        self.timers.resolve(&mut enc);
        self.clock.sent();
        let index = if self.more_orders {
            self.ctx.queue.submit(uploads.into_iter().chain([enc.finish()]))
        } else {
            self.clock.close(&self.ctx, uploads, enc)
        };
        self.timers.after_submit();
        if let Some(s) = &mut self.strands {
            s.after_submit();
        }
        self.split_times = split_times;
        // At most MAX_FRAMES_IN_FLIGHT frames queued on the GPU: without
        // vsync, presenting does not block on Metal, and the CPU would run
        // ahead by seconds (stalls, unbounded memory).
        self.in_flight.extend(index);
        while self.in_flight.len() > MAX_FRAMES_IN_FLIGHT {
            let oldest = self.in_flight.pop_front();
            let _ = self.ctx.device.poll(wgpu::PollType::Wait {
                submission_index: oldest,
                timeout: None,
            });
        }
        if picking {
            self.pick_requested = false;
            self.pick_state.store(PICK_MAPPING, Ordering::Release);
            let state = self.pick_state.clone();
            self.pick_buf.map_async(wgpu::MapMode::Read, .., move |r| {
                state.store(if r.is_ok() { PICK_READY } else { PICK_IDLE }, Ordering::Release);
            });
        }
        self.world.begin_frame();
        let (cf, cr, cu) = (forward, right, up);
        self.prev = Some(PrevCam {
            pos: input.camera,
            forward: cf,
            right: cr,
            up: cu,
            size,
            output,
            sun: input.sun,
            shadows: input.toggles.shadows,
            box0,
        });
        self.reach_slot = reach_write;
        self.frame_index = self.frame_index.wrapping_add(1);
    }

    /// Last frame's time per pass, with `split_passes` on. "upload" is the
    /// frame's buffer writes and "submit" an empty submission: every other
    /// entry includes one of those too.
    pub fn split_times(&self) -> &[PassTiming] {
        &self.split_times
    }

    /// Poll for finished GPU work and timer results. Non-blocking.
    pub fn poll(&mut self) -> bool {
        let _ = self.ctx.device.poll(wgpu::PollType::Poll);
        self.timers.collect()
    }

    /// Wait for all submitted work. True if new timer results arrived.
    pub fn wait(&mut self) -> bool {
        let _ = self.ctx.device.poll(wgpu::PollType::wait_indefinitely());
        self.timers.collect()
    }

    /// Render one frame into an offscreen RGBA8 sRGB image and read it back
    /// (headless runs and screenshots). Requires `output_format` to be
    /// `Rgba8UnormSrgb`.
    pub fn render_to_image(&mut self, size: (u32, u32), input: &FrameInput) -> Vec<u8> {
        let texture = self.offscreen_target(size);
        let view = texture.create_view(&Default::default());
        self.render(&view, size, input);
        read_texture_words(&self.ctx, &texture, size)
            .into_iter()
            .flat_map(|w| w.to_le_bytes())
            .collect()
    }

    pub fn offscreen_target(&self, size: (u32, u32)) -> wgpu::Texture {
        assert_eq!(self.output_format, wgpu::TextureFormat::Rgba8UnormSrgb);
        self.ctx.device.create_texture(&wgpu::TextureDescriptor {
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
        })
    }

    /// Last frame's hit distances (metres; >= 1e8 = sky), render size.
    pub fn read_depth(&self) -> Vec<f32> {
        let t = &self.passes.images.depth[self.last_parity].texture;
        read_texture_words(&self.ctx, t, self.render_size)
            .into_iter()
            .map(f32::from_bits)
            .collect()
    }

    /// Last frame's half-resolution shadow image: per texel (lit + 2 * age,
    /// distance of the traced pixel), see shadow.wgsl.
    pub fn read_shadow(&self) -> Vec<[f32; 2]> {
        let half = (self.render_size.0.div_ceil(2), self.render_size.1.div_ceil(2));
        let t = &self.passes.images.shadow[self.last_parity].texture;
        let w = read_texels(&self.ctx, t, half, 8);
        (0..w.len() / 2)
            .map(|i| [f32::from_bits(w[2 * i]), f32::from_bits(w[2 * i + 1])])
            .collect()
    }

    /// Last frame's packed surface ids, render size.
    pub fn read_ids(&self) -> Vec<u32> {
        read_texture_words(&self.ctx, &self.passes.images.id.texture, self.render_size)
    }

    /// Last frame's step counts, render size.
    pub fn read_steps(&self) -> Vec<u32> {
        let mut v = read_texture_words(&self.ctx, &self.passes.images.steps.texture, self.render_size);
        // The high half holds moving-object indices.
        v.iter_mut().for_each(|s| *s &= 0xffff);
        v
    }
}

/// Read the top-left `size` texels of a 4-byte-per-texel texture.
pub fn read_texture_words(ctx: &GpuContext, texture: &wgpu::Texture, size: (u32, u32)) -> Vec<u32> {
    read_texels(ctx, texture, size, 4)
}

/// Read the top-left `size` texels of a texture of `texel_bytes` (a
/// multiple of 4) per texel, as u32 words, row-major.
pub(crate) fn read_texels(ctx: &GpuContext, texture: &wgpu::Texture, size: (u32, u32), texel_bytes: u32) -> Vec<u32> {
    let row = size.0 * texel_bytes;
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
    let mut out = Vec::with_capacity((size.0 * size.1 * texel_bytes / 4) as usize);
    for y in 0..size.1 as usize {
        let start = y * padded as usize;
        out.extend(bytemuck::pod_collect_to_vec::<u8, u32>(&data[start..start + row as usize]));
    }
    out
}

/// RGBA8 bytes of a texture (screenshots).
pub fn read_texture_rgba8(ctx: &GpuContext, texture: &wgpu::Texture, size: (u32, u32)) -> Vec<u8> {
    read_texture_words(ctx, texture, size)
        .into_iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}
