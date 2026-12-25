//! Everything one frame needs, shared by the windowed viewer, the bench and
//! the headless tools: renderer, streamer, scene, camera, edits.

use std::sync::Arc;

use glam::{DVec3, IVec3, Vec3};
use voxel_core::coords::{chunk_size, voxel_size};
use voxel_core::{Settings, WorldPos};
use voxel_gen::{ChunkSource, Edit, EditList, Scene, make_source};
use voxel_render::renderer::camera_basis;
use voxel_render::{FrameInput, GpuContext, Renderer, Toggles};
use voxel_stream::gpu_layout::{LevelGpu, box_relative_top, level_gpu};
use voxel_stream::{ClipLayout, GpuSink, Streamer, StreamerConfig};

use crate::camera::FlyCamera;

pub const SEED: u32 = 1;

pub const DEBUG_VIEWS: [&str; 10] = [
    "shaded",
    "normals",
    "levels",
    "step heat map",
    "fallback",
    "albedo",
    "ambient occlusion",
    "shadow",
    "distance",
    "bounced light",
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
    /// Picture brightness (the world's lighting exposure).
    pub exposure: f32,
    pub edit_radius: f64,
    pub place_material: u16,
    pub workers: usize,
    pending_edit: Option<EditMode>,
    last_pos: WorldPos,
    pub velocity: Vec3,
    pub reset_history: bool,
    pub edits_applied: usize,
    /// How the drawn effects shake the picture now, and its shape.
    shake: (voxel_flare::Screen, f32),
}

pub fn make_streamer(settings: &Settings, renderer: &Renderer, scene: Scene, edits: &Arc<EditList>, workers: usize) -> Streamer {
    streamer_for(settings, renderer, make_source(scene, SEED, edits.clone()), workers)
}

/// A streamer over any chunk source (a project world, a test scene).
pub fn streamer_for(settings: &Settings, renderer: &Renderer, source: Arc<dyn ChunkSource>, workers: usize) -> Streamer {
    let layout = ClipLayout::new(settings.levels, settings.level_box_chunks, settings.clip_table_chunks);
    let cfg = StreamerConfig {
        layout,
        pools: renderer.world.layout.clone(),
        workers,
        upload_budget_bytes: settings.upload_budget_bytes_per_frame,
        backlog_bytes: settings.payload_backlog_bytes,
    };
    Streamer::new(cfg, source)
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
            exposure: 1.0,
            edit_radius: 1.5,
            place_material: voxel_core::materials::id::PLACED,
            workers,
            pending_edit: None,
            last_pos,
            velocity: Vec3::ZERO,
            reset_history: true,
            edits_applied: 0,
            shake: Default::default(),
        }
    }

    /// Render a world that something else owns, such as a `voxel_api`
    /// session: `edits` must be the list `source` reads, so edits made
    /// through the session show up after `invalidate`. `scene` only labels
    /// the HUD; do not call `set_scene` on such an engine.
    #[allow(clippy::too_many_arguments)]
    pub fn with_source(
        ctx: GpuContext,
        settings: Settings,
        source: Arc<dyn ChunkSource>,
        edits: Arc<EditList>,
        pool_scale: f64,
        format: wgpu::TextureFormat,
        output: (u32, u32),
        workers: usize,
    ) -> Self {
        let mut eng = Self::new(ctx, settings, Scene::Terrain, pool_scale, format, output, 0);
        eng.workers = workers;
        eng.set_source(source, edits);
        eng.camera = spawn_camera(&eng.streamer);
        eng.last_pos = eng.camera.pos;
        eng
    }

    /// Show another world (or a preview): fresh streamer and pools, camera
    /// kept where it is.
    pub fn set_source(&mut self, source: Arc<dyn ChunkSource>, edits: Arc<EditList>) {
        {
            let mut sink = self.renderer.world.sink(&self.renderer.ctx.queue);
            self.streamer.reset(&mut sink);
        }
        self.renderer.world.clear_clip();
        self.streamer = streamer_for(&self.settings, &self.renderer, source, self.workers);
        self.edits = edits;
        self.last_pos = self.camera.pos;
        self.reset_history = true;
    }

    /// Regenerate everything inside a box (metres) after the world changed
    /// underneath the engine, e.g. a session `WorldChanged` event.
    pub fn invalidate(&mut self, lo: DVec3, hi: DVec3) {
        let mut s = self.renderer.world.sink(&self.renderer.ctx.queue);
        self.streamer.invalidate(lo, hi, &mut s);
    }

    /// Switch scene: new streamer, fresh pools, camera at the spawn point.
    pub fn set_scene(&mut self, scene: Scene) {
        self.edits.clear();
        // The old streamer is dropped (not reset): every clip entry is
        // cleared below in one go, so evicting chunk by chunk is wasted work.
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
        self.edits.push(Edit::sphere(center, r, material));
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
        // Drained every frame we render; frames without a drawable leave the
        // list in the streamer, so nothing is lost.
        let changed = self.streamer.take_changed();
        let changed = if reset {
            None
        } else {
            changed.and_then(|c| changed_boxes(&c, cam_m))
        };
        let shake = voxel_api::flare_run::shake(&self.shake.0, self.camera.hfov, self.shake.1);
        FrameInput {
            camera: self.camera.pos,
            yaw: self.camera.yaw + shake[0],
            pitch: self.camera.pitch + shake[1],
            hfov: self.camera.hfov,
            roll: self.camera.roll + shake[2],
            sun: self.sun,
            debug_view: self.debug_view,
            max_steps: self.settings.max_ray_steps,
            shadow_steps: (self.settings.max_ray_steps / 2).max(64),
            time,
            hud_enabled: hud,
            exposure: self.exposure,
            toggles: self.toggles,
            levels,
            reset_history: reset,
            changed,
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

fn lamp(l: voxel_api::render::Lamp) -> voxel_render::frame::Lamp {
    voxel_render::frame::Lamp {
        at: l.at,
        radius: l.radius,
        colour: l.colour,
    }
}

impl Engine {
    /// Lamps that light what is near them, from now on.
    pub fn set_lamps(&mut self, lamps: impl IntoIterator<Item = voxel_api::render::Lamp>) {
        self.renderer.lamps.clear();
        self.renderer.lamps.extend(lamps.into_iter().map(lamp));
    }

    /// More lamps for this frame, with those of [`Engine::set_lamps`].
    pub fn add_lamps(&mut self, lamps: impl IntoIterator<Item = voxel_api::render::Lamp>) {
        self.renderer.lamps.extend(lamps.into_iter().map(lamp));
    }

    /// What effects written in Flare show from now on, for the camera as it
    /// is now; their lamps go in with the world's (see
    /// `voxel_api::flare_run`). `aspect`: width by height of the picture.
    pub fn set_flares(&mut self, frame: &voxel_flare::Frame, aspect: f32) {
        // The shake turns the camera; the shapes are measured in the world's
        // directions from the eye, so they shake with everything else.
        self.shake = (frame.screen, aspect);
        self.renderer.flare.clone_from(frame);
    }

    /// Use a world's light: sun direction, colours and exposure.
    pub fn set_light(&mut self, p: &voxel_api::lighting::LightParams) {
        self.sun = Vec3::from_array(p.sun_dir);
        self.exposure = p.exposure;
        let l = &mut self.renderer.light;
        l.sun_colour = p.sun_colour;
        l.sun_disc = p.sun_disc;
        l.zenith = p.zenith;
        l.horizon = p.horizon;
        l.ambient_sky = p.ambient_sky;
        l.ambient_ground = p.ambient_ground;
        l.fog_distance = p.fog_m;
        l.glow = p.glow;
        l.fog_height = p.fog_height;
        l.fog_base = p.fog_base;
        l.fog_sun = p.fog_sun;
        l.water_waves = p.water_waves;
        l.room_light = p.room_light;
        l.toon = if p.toon { 1.0 } else { 0.0 };
        l.outline_width = p.outline_width;
        l.toon_shadow = p.toon_shadow;
        l.outline_own = if p.outline_colour.is_some() { 0.0 } else { 1.0 };
        l.outline_colour = p.outline_colour.unwrap_or_default();
        l.rim_on = if p.rim_colour.is_some() { 1.0 } else { 0.0 };
        l.rim_colour = p.rim_colour.unwrap_or_default();
        l.toon_tones = p.toon_tones;
        l.line_swell = p.line_swell;
        l.contact = p.contact_shadow;
        l.ink = p.ink;
        self.renderer.wind = voxel_render::strands::Wind {
            strength: p.wind,
            heading: p.wind_heading,
        };
        self.renderer.grade = voxel_render::present::Grade {
            bloom: p.bloom,
            saturation: p.saturation,
            contrast: p.contrast,
            warmth: p.warmth,
            vignette: p.vignette,
            ink: p.ink,
            keep: p.ink_keep,
        };
    }
}

/// Most boxes handed to the renderer.
const MAX_CHANGED_BOXES: usize = 64;

/// Chunk-grid box (inclusive min, exclusive max) on one level.
type CBox = (u32, IVec3, IVec3);

/// Merge chunks into boxes: runs along x, then y, then z.
fn coalesce(list: &[(u32, IVec3)]) -> Vec<CBox> {
    let mut v: Vec<(u32, [i32; 3])> = list.iter().map(|&(l, c)| (l, [c.z, c.y, c.x])).collect();
    v.sort_unstable();
    v.dedup();
    // x runs
    let mut boxes: Vec<CBox> = Vec::new();
    for (l, [z, y, x]) in v {
        if let Some(b) = boxes.last_mut()
            && b.0 == l
            && b.1.z == z
            && b.1.y == y
            && b.2.x == x
        {
            b.2.x += 1;
        } else {
            boxes.push((l, IVec3::new(x, y, z), IVec3::new(x + 1, y + 1, z + 1)));
        }
    }
    // Merge along y (same level, z, x range, adjacent y), then along z.
    for axis in [1usize, 2] {
        boxes.sort_unstable_by_key(|b| {
            let (c, e) = (b.1.to_array(), b.2.to_array());
            let (a0, a1) = if axis == 1 { (0, 2) } else { (0, 1) };
            (b.0, [c[a0], e[a0], c[a1], e[a1]], c[axis])
        });
        let mut out: Vec<CBox> = Vec::new();
        for b in boxes {
            if let Some(m) = out.last_mut() {
                let same = m.0 == b.0 && (0..3).all(|a| a == axis || (m.1[a] == b.1[a] && m.2[a] == b.2[a]));
                if same && m.2[axis] == b.1[axis] {
                    m.2[axis] = b.2[axis];
                    continue;
                }
            }
            out.push(b);
        }
        boxes = out;
    }
    boxes
}

/// Convert changed (level, chunk) pairs to camera-relative world boxes in
/// metres, padded by one voxel of their level. None: too many to be useful.
pub fn changed_boxes(list: &[(u32, IVec3)], cam: DVec3) -> Option<Vec<[Vec3; 2]>> {
    if list.is_empty() {
        return Some(Vec::new());
    }
    let mut boxes = coalesce(list);
    let volume = |b: &CBox| {
        let d = b.2 - b.1;
        d.x as i64 * d.y as i64 * d.z as i64
    };
    if boxes.len() > MAX_CHANGED_BOXES {
        // One bounding box per level, if that does not blow the volume up.
        let before: i64 = boxes.iter().map(volume).sum();
        let mut per: Vec<CBox> = Vec::new();
        for b in &boxes {
            match per.iter_mut().find(|p| p.0 == b.0) {
                Some(p) => {
                    p.1 = p.1.min(b.1);
                    p.2 = p.2.max(b.2);
                }
                None => per.push(*b),
            }
        }
        let after: i64 = per.iter().map(volume).sum();
        if per.len() > MAX_CHANGED_BOXES || after > before * 4 {
            return None;
        }
        boxes = per;
    }
    Some(
        boxes
            .iter()
            .map(|&(l, lo, hi)| {
                let (size, pad) = (chunk_size(l as i8), voxel_size(l as i8));
                let min = lo.as_dvec3() * size - DVec3::splat(pad) - cam;
                let max = hi.as_dvec3() * size + DVec3::splat(pad) - cam;
                [min.as_vec3(), max.as_vec3()]
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_cover_chunks_and_merge() {
        let cam = DVec3::new(100.0, 5.0, -20.0);
        let mut list = Vec::new();
        for y in 0..4 {
            for z in 0..4 {
                list.push((0u32, IVec3::new(3, y, z)));
            }
        }
        let b = changed_boxes(&list, cam).unwrap();
        assert_eq!(b.len(), 1);
        let s = chunk_size(0);
        let p = voxel_size(0);
        let want_min = Vec3::new((3.0 * s - p - cam.x) as f32, (-p - cam.y) as f32, (-p - cam.z) as f32);
        assert!((b[0][0] - want_min).abs().max_element() < 1e-4);
        assert!(changed_boxes(&[], cam).unwrap().is_empty());
        // Scattered chunks beyond the cap: bounding box blows up, so None.
        let sparse: Vec<_> = (0..200).map(|i| (0u32, IVec3::new(i * 5, 0, (i * 7) % 50))).collect();
        assert!(changed_boxes(&sparse, cam).is_none());
        // Every input chunk stays covered after merging.
        let some: Vec<_> = (0..30).map(|i| (1u32, IVec3::new(i * 2, i % 3, 0))).collect();
        let b = changed_boxes(&some, cam).unwrap();
        for &(l, c) in &some {
            let (lo, hi) = (
                c.as_dvec3() * chunk_size(l as i8) - cam,
                (c + IVec3::ONE).as_dvec3() * chunk_size(l as i8) - cam,
            );
            assert!(b.iter().any(|x| x[0].as_dvec3().cmple(lo).all() && x[1].as_dvec3().cmpge(hi).all()));
        }
    }
}
