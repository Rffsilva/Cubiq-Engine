//! The engine's headless GPU renderer, serving render requests from the MCP
//! server. One GPU context and one engine live on their own thread for the
//! whole server lifetime; switching worlds swaps the streamer, and session
//! events invalidate exactly the regions an edit changed.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use glam::DVec3;
use voxel_api::render::{
    FlareShot, Image, PassTime, Profile, ProfileRequest, RendererInfo, SceneObject, ViewRequest, WorldRef, WorldRenderer,
};
use voxel_api::{ApiError, ApiResult, Cancel, ErrorCode, Event};
use voxel_core::{Settings, WorldPos};
use voxel_render::flare::{Backdrop, FlarePass};
use voxel_render::flare_stage::{Stick, shaken, stage};
use voxel_render::{GpuContext, ObjectInstance};

use crate::engine::{Engine, streamer_for};
use crate::headless::FORMAT;

/// Longest the renderer waits for streaming before taking the picture anyway.
const SETTLE_MAX_S: f64 = 120.0;

enum Msg {
    Render {
        world: WorldRef,
        views: Vec<ViewRequest>,
        cancel: Cancel,
        reply: Sender<ApiResult<Vec<Image>>>,
    },
    Over {
        world: WorldRef,
        view: ViewRequest,
        under: Image,
        cancel: Cancel,
        reply: Sender<ApiResult<Vec<Image>>>,
    },
    Flares {
        shots: Vec<FlareShot>,
        cancel: Cancel,
        reply: Sender<ApiResult<Vec<Image>>>,
    },
    Profile {
        world: WorldRef,
        req: ProfileRequest,
        cancel: Cancel,
        reply: Sender<ApiResult<Profile>>,
    },
}

pub struct GpuRenderer {
    tx: Sender<Msg>,
    /// Session events. Their own channel, drained by the render thread
    /// before each request, so the session can send to it directly (see
    /// `WorldRenderer::event_sink`): a render asked for right after an
    /// edit then always sees the edit.
    events: Sender<Event>,
    /// What the last picture left out, in words.
    notes: Arc<std::sync::Mutex<Vec<String>>>,
    info: RendererInfo,
}

struct State {
    ctx: Option<GpuContext>,
    engine: Option<Engine>,
    /// Draws effects without a world; made when first asked for.
    flares: Option<FlarePass>,
    /// World the engine is streaming, by name and source identity.
    current: Option<(String, usize)>,
    /// Material table last uploaded. Held so its address can't be reused
    /// by a newer table.
    palette: Option<Arc<voxel_core::materials::Palette>>,
    settings: Settings,
    pool_scale: f64,
    workers: usize,
    /// Object models on the GPU, by renderer id.
    object_models: HashSet<u64>,
    /// Meshes of smooth people on the GPU, oldest first.
    people_meshes: Vec<u64>,
    /// The edit list last drawn: (identity, version, each edit's box).
    /// Edits made where no event tells the renderer (a running game's
    /// digging and building) are found by comparing.
    seen_edits: Option<SeenEdits>,
    /// What the last picture left out (shared with [`GpuRenderer`]).
    notes: Arc<std::sync::Mutex<Vec<String>>>,
}

/// An edit list by identity, its version and each edit's box.
type SeenEdits = (usize, u64, Vec<(DVec3, DVec3)>);

fn source_id(w: &WorldRef) -> usize {
    Arc::as_ptr(&w.source) as *const () as usize
}

impl GpuRenderer {
    /// Starts the render thread and its GPU context. If no GPU is found the
    /// renderer still exists and answers every request with
    /// `gpu_unavailable`, so the rest of the server keeps working.
    pub fn start(settings: Settings, pool_scale: f64, workers: usize) -> Arc<Self> {
        let (tx, rx) = unbounded::<Msg>();
        let (events, events_rx) = unbounded::<Event>();
        let notes: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let notes2 = notes.clone();
        let (itx, irx) = bounded(1);
        std::thread::Builder::new()
            .name("voxel-mcp-render".into())
            .spawn(move || {
                let instance = GpuContext::instance();
                let ctx = pollster::block_on(GpuContext::new(&instance, None));
                let info = match &ctx {
                    Ok(c) => {
                        let s = c.summary();
                        let software = s.device_type.contains("Cpu") || s.name.to_ascii_lowercase().contains("llvmpipe");
                        RendererInfo {
                            kind: "headless GPU".into(),
                            gpu: s.name,
                            backend: s.backend,
                            software,
                        }
                    }
                    Err(e) => {
                        log::warn!("no GPU for rendering: {e}");
                        RendererInfo {
                            kind: "none".into(),
                            gpu: format!("unavailable: {e}"),
                            backend: String::new(),
                            software: false,
                        }
                    }
                };
                let _ = itx.send(info);
                let mut st = State {
                    ctx: ctx.ok(),
                    engine: None,
                    flares: None,
                    current: None,
                    palette: None,
                    settings,
                    pool_scale,
                    workers,
                    object_models: HashSet::new(),
                    people_meshes: Vec::new(),
                    seen_edits: None,
                    notes: notes2,
                };
                let drain = |st: &mut State, events_rx: &Receiver<Event>| {
                    while let Ok(e) = events_rx.try_recv() {
                        st.event(&e);
                    }
                };
                for msg in rx {
                    drain(&mut st, &events_rx);
                    let mut safe = |draw: &mut dyn FnMut(&mut State) -> ApiResult<Vec<Image>>| {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(&mut st))).unwrap_or_else(|_| {
                            // Drop the engine: the next request starts clean.
                            st.forget();
                            Err(ApiError::internal("the renderer hit a bug; it will restart on the next request"))
                        })
                    };
                    match msg {
                        Msg::Render {
                            world,
                            views,
                            cancel,
                            reply,
                        } => {
                            let _ = reply.send(safe(&mut |st| st.render(&world, &views, &cancel)));
                        }
                        Msg::Over {
                            world,
                            view,
                            under,
                            cancel,
                            reply,
                        } => {
                            let mut under = Some(under.rgba);
                            let r = safe(&mut |st| {
                                st.ready(&world, (view.width, view.height))?.renderer.under = under.take();
                                st.render(&world, std::slice::from_ref(&view), &cancel)
                            });
                            if let Some(e) = &mut st.engine {
                                e.renderer.under = None;
                            }
                            let _ = reply.send(r);
                        }
                        Msg::Flares { shots, cancel, reply } => {
                            let _ = reply.send(safe(&mut |st| st.flares(&shots, &cancel)));
                        }
                        Msg::Profile { world, req, cancel, reply } => {
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| st.profile(&world, &req, &cancel)))
                                .unwrap_or_else(|_| {
                                    st.forget();
                                    Err(ApiError::internal("the renderer hit a bug; it will restart on the next request"))
                                });
                            let _ = reply.send(r);
                        }
                    }
                }
            })
            .expect("spawn render thread");
        let info = irx.recv().unwrap_or(RendererInfo {
            kind: "none".into(),
            gpu: "render thread failed to start".into(),
            backend: String::new(),
            software: false,
        });
        Arc::new(Self { tx, events, info, notes })
    }
}

impl WorldRenderer for GpuRenderer {
    fn info(&self) -> RendererInfo {
        self.info.clone()
    }

    fn render(&self, world: &WorldRef, views: &[ViewRequest], cancel: &Cancel) -> ApiResult<Vec<Image>> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Msg::Render {
                world: world.clone(),
                views: views.to_vec(),
                cancel: cancel.clone(),
                reply,
            })
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread has stopped"))?;
        rx.recv()
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread stopped"))?
    }

    fn render_over(&self, world: &WorldRef, view: &ViewRequest, under: Image, cancel: &Cancel) -> ApiResult<Image> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Msg::Over {
                world: world.clone(),
                view: view.clone(),
                under,
                cancel: cancel.clone(),
                reply,
            })
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread has stopped"))?;
        let mut all = rx
            .recv()
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread stopped"))??;
        Ok(all.remove(0))
    }

    fn flares(&self, shots: Vec<FlareShot>, cancel: &Cancel) -> ApiResult<Vec<Image>> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Msg::Flares {
                shots,
                cancel: cancel.clone(),
                reply,
            })
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread has stopped"))?;
        rx.recv()
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread stopped"))?
    }

    fn profile(&self, world: &WorldRef, req: &ProfileRequest, cancel: &Cancel) -> ApiResult<Profile> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(Msg::Profile {
                world: world.clone(),
                req: req.clone(),
                cancel: cancel.clone(),
                reply,
            })
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread has stopped"))?;
        rx.recv()
            .map_err(|_| ApiError::new(ErrorCode::GpuUnavailable, "the render thread stopped"))?
    }

    fn on_event(&self, event: &Event) {
        let _ = self.events.send(event.clone());
    }

    fn last_notes(&self) -> Vec<String> {
        self.notes.lock().map(|n| n.clone()).unwrap_or_default()
    }

    fn event_sink(&self) -> Option<Sender<Event>> {
        Some(self.events.clone())
    }
}

impl State {
    /// Effects over sticks on a floor, without the engine.
    fn flares(&mut self, shots: &[FlareShot], cancel: &Cancel) -> ApiResult<Vec<Image>> {
        let ctx = match (&self.engine, &self.ctx) {
            (Some(e), _) => &e.renderer.ctx,
            (None, Some(c)) => c,
            _ => {
                return Err(ApiError::new(ErrorCode::GpuUnavailable, "no GPU is available to this server")
                    .with_hint("the report in words still works without one"));
            }
        };
        let pass = self.flares.get_or_insert_with(|| FlarePass::new(ctx, FORMAT));
        let draw = |s: &FlareShot| {
            cancel.check()?;
            let size = (s.width, s.height);
            let view = shaken(&s.view, s.frame.screen.shake);
            let sticks: Vec<Stick> = s
                .sticks
                .iter()
                .map(|(limb, c)| Stick {
                    limb: *limb,
                    color: (*c).into(),
                })
                .collect();
            let (mut px, far) = stage(
                &view,
                size,
                &sticks,
                &s.frame.lamps,
                s.light,
                s.frame.screen.backdrop.is_some_and(|b| b.full),
            );
            if let Some([r, g, b]) = s.plain {
                px.as_chunks_mut::<4>().0.fill([r, g, b, 255]);
            }
            Ok(Image {
                width: s.width,
                height: s.height,
                rgba: pass.picture(ctx, &s.frame, &view, size, Backdrop::Scene(&px, &far)),
            })
        };
        shots.iter().map(draw).collect()
    }

    /// Drop the engine (after a bug): the next request starts clean.
    fn forget(&mut self) {
        self.engine = None;
        self.flares = None;
        self.current = None;
        self.object_models.clear();
        self.people_meshes.clear();
        self.seen_edits = None;
    }

    /// The engine, ready to draw `world` as it is now: its voxels (with
    /// edits made since the last picture) and its objects.
    fn ready(&mut self, world: &WorldRef, output: (u32, u32)) -> ApiResult<&mut Engine> {
        self.engine_for(world, output)?;
        self.sync_edits(world);
        self.set_objects(&world.objects);
        self.set_people(&world.people);
        Ok(self.engine.as_mut().expect("made above"))
    }

    /// Regenerate what changed in the world's edit list since the last
    /// picture of it.
    fn sync_edits(&mut self, world: &WorldRef) {
        let Some(eng) = self.engine.as_mut() else { return };
        let id = Arc::as_ptr(&world.edits) as usize;
        let version = world.edits.version();
        if let Some((seen, v, _)) = &self.seen_edits
            && *seen == id
            && *v == version
        {
            return;
        }
        let now = world.edits.bounds();
        if let Some((seen, _, before)) = &self.seen_edits
            && *seen == id
        {
            // Edits are replaced as a whole only by undo and redo; most
            // changes add to the end. Everything after the first
            // difference changed.
            let same = before.iter().zip(&now).take_while(|(a, b)| a == b).count();
            let changed = voxel_gen::union_bounds(before[same..].iter().chain(&now[same..]).copied());
            if let Some((lo, hi)) = changed {
                let pad = DVec3::splat(0.5);
                eng.invalidate(lo - pad, hi + pad);
            }
        }
        self.seen_edits = Some((id, version, now));
    }

    /// Draw these smooth people from now on.
    fn set_people(&mut self, people: &[voxel_api::people::ScenePerson]) {
        let Some(eng) = self.engine.as_mut() else { return };
        // Pictures are looked at closely: less noise in the light.
        eng.renderer.smooth.sky_rays = 8;
        crate::people_draw::show(&mut eng.renderer, people, &mut self.people_meshes);
    }

    /// Draw `objects` from now on, uploading models the GPU lacks. When the
    /// model pool is full, models this picture does not use are dropped.
    fn set_objects(&mut self, objects: &[SceneObject]) {
        let Some(eng) = self.engine.as_mut() else { return };
        let r = &mut eng.renderer;
        let mut inst = Vec::with_capacity(objects.len());
        let (mut left_out, mut coarser) = (std::collections::BTreeSet::new(), 0usize);
        let wanted: HashSet<u64> = objects.iter().map(|o| crate::object_models::model_id(&o.key)).collect();
        for o in objects {
            let id = crate::object_models::model_id(&o.key);
            let (size, voxels) = (o.model.size(), o.model.voxels());
            let mut up = crate::object_models::upload(&mut r.objects, &r.ctx.queue, id, size, &voxels);
            if up.is_err() {
                for old in self.object_models.iter().filter(|m| !wanted.contains(m)) {
                    r.objects.remove_model(*old);
                }
                self.object_models.retain(|m| wanted.contains(m));
                up = crate::object_models::upload_what_fits(&mut r.objects, &r.ctx.queue, id, size, &voxels).map(|left_out| {
                    if left_out > 0 {
                        coarser += 1;
                        log::warn!("render: no room for the finest detail of object model {}", o.key);
                    }
                });
            }
            if let Err(e) = up {
                log::warn!("render: object model {}: {e}", o.key);
                left_out.insert(id);
                continue;
            }
            self.object_models.insert(id);
            if o.colours.is_some() {
                r.objects.set_colour_names(id, crate::object_models::colour_names(&o.names));
            }
            inst.push(ObjectInstance {
                model: id,
                position: o.position,
                rotation: o.rotation,
                voxel_size: o.voxel_size,
                warp: o.warp,
                colours: o.colours.clone(),
            });
        }
        let mut notes = Vec::new();
        if !left_out.is_empty() {
            let n = objects
                .iter()
                .filter(|o| left_out.contains(&crate::object_models::model_id(&o.key)))
                .count();
            notes.push(format!(
                "{n} figures or objects ({} different models) did not fit in the renderer's model pool and are left out of the picture; the game is not at fault (a bigger --pool-scale holds more)",
                left_out.len()
            ));
        }
        if coarser > 0 {
            notes.push(format!(
                "{coarser} models are drawn without their finest detail (the model pool is nearly full)"
            ));
        }
        if inst.len() > voxel_render::objects::MAX_INSTANCES {
            notes.push(format!(
                "only the nearest {} of {} objects are drawn",
                voxel_render::objects::MAX_INSTANCES,
                inst.len()
            ));
        }
        if let Ok(mut n) = self.notes.lock() {
            *n = notes;
        }
        r.objects.set_instances(inst);
    }

    fn engine_for(&mut self, world: &WorldRef, output: (u32, u32)) -> ApiResult<&mut Engine> {
        if self.engine.is_none() {
            let Some(ctx) = self.ctx.take() else {
                return Err(ApiError::new(ErrorCode::GpuUnavailable, "no GPU is available to this server")
                    .with_hint("queries (voxel_get, raycast, region_stats) still work without one"));
            };
            let mut e = Engine::with_source(
                ctx,
                self.settings.clone(),
                world.source.clone(),
                world.edits.clone(),
                self.pool_scale,
                FORMAT,
                output,
                self.workers,
            );
            // Pictures, not a frame-rate target: full internal resolution.
            e.renderer.fixed_scale = Some(1.0);
            self.engine = Some(e);
            self.current = Some((world.name.clone(), source_id(world)));
        }
        let want = (world.name.clone(), source_id(world));
        let eng = self.engine.as_mut().unwrap();
        if self.current.as_ref() != Some(&want) {
            {
                let mut sink = eng.renderer.world.sink();
                eng.streamer.reset(&mut sink);
            }
            eng.streamer = streamer_for(&self.settings, &eng.renderer, world.source.clone(), self.workers);
            eng.renderer.world.clear_clip();
            eng.edits = world.edits.clone();
            self.current = Some(want);
        }
        // Project materials: colours are looked up while shading, so a new
        // table needs only an upload.
        if !self.palette.as_ref().is_some_and(|p| Arc::ptr_eq(p, &world.palette)) {
            eng.renderer.set_palette(&world.palette);
            self.palette = Some(world.palette.clone());
        }
        eng.set_light(&world.light);
        eng.set_lamps(world.lamps.iter().copied());
        Ok(eng)
    }

    fn render(&mut self, world: &WorldRef, views: &[ViewRequest], cancel: &Cancel) -> ApiResult<Vec<Image>> {
        let mut out = Vec::with_capacity(views.len());
        for v in views {
            cancel.check()?;
            let size = (v.width, v.height);
            let eng = self.ready(world, size)?;
            let c = &v.camera;
            eng.camera.pos = WorldPos::from_metres(DVec3::from_array(c.position));
            eng.camera.yaw = c.yaw_deg.to_radians();
            eng.camera.pitch = c.pitch_deg.to_radians();
            eng.camera.hfov = c.fov_deg.to_radians();
            eng.set_flares(&world.flares, size.0 as f32 / size.1.max(1) as f32);
            eng.debug_view = v.view.index();
            // dt 0: the camera jumped; don't read it as a velocity.
            eng.update(0.0);
            settle(eng, cancel)?;
            // Same jitter and noise sequence every time: identical scenes give
            // identical pictures, which golden checks rely on.
            eng.renderer.frame_index = 0;
            let mut img = Vec::new();
            // The temporal upscaler converges in about 16 frames, as in
            // `cubiq screenshot`; a film may take fewer.
            let frames = v.frames.unwrap_or(voxel_api::render::PICTURE_FRAMES).max(1);
            for i in 0..frames {
                let mut input = eng.frame_input(i as f32 / 60.0, false);
                input.reset_history = i == 0;
                img = eng.renderer.render_to_image(size, &input);
                eng.renderer.poll();
            }
            out.push(Image {
                width: v.width,
                height: v.height,
                rgba: img,
            });
        }
        Ok(out)
    }

    /// Frames of one view at the preset's own internal resolution, as the
    /// game would draw them.
    fn profile(&mut self, world: &WorldRef, req: &ProfileRequest, cancel: &Cancel) -> ApiResult<Profile> {
        let size = (req.width, req.height);
        let internal = self.settings.internal_size(size);
        let eng = self.ready(world, size)?;
        let c = &req.camera;
        eng.camera.pos = WorldPos::from_metres(DVec3::from_array(c.position));
        eng.camera.yaw = c.yaw_deg.to_radians();
        eng.camera.pitch = c.pitch_deg.to_radians();
        eng.camera.hfov = c.fov_deg.to_radians();
        eng.set_flares(&world.flares, size.0 as f32 / size.1.max(1) as f32);
        eng.debug_view = 0;
        eng.update(0.0);
        let t0 = Instant::now();
        settle(eng, cancel)?;
        let stream_settle_s = t0.elapsed().as_secs_f64();
        let saved = eng.renderer.fixed_scale;
        eng.renderer.fixed_scale = Some(internal.1 as f32 / size.1 as f32);
        let target = eng.renderer.offscreen_target(size);
        let view = target.create_view(&Default::default());
        let timestamps = eng.renderer.ctx.timestamps;
        let mut frame_ms = Vec::with_capacity(req.frames as usize);
        let mut passes: Vec<(&'static str, Vec<f64>)> = Vec::new();
        let warmup = 8;
        let result = (|| {
            for i in 0..req.frames + warmup {
                cancel.check()?;
                eng.update(1.0 / 60.0);
                let input = eng.frame_input(i as f32 / 60.0, false);
                let t = Instant::now();
                eng.renderer.render(&view, size, &input);
                let got = eng.renderer.wait();
                let wall = t.elapsed().as_secs_f64() * 1e3;
                if i < warmup {
                    continue;
                }
                if timestamps && got {
                    let l = eng.renderer.timers.latest();
                    frame_ms.push(l.iter().map(|p| p.ms).sum());
                    for p in l {
                        match passes.iter_mut().find(|(n, _)| *n == p.name) {
                            Some((_, v)) => v.push(p.ms),
                            None => passes.push((p.name, vec![p.ms])),
                        }
                    }
                } else {
                    frame_ms.push(wall);
                }
            }
            Ok::<_, ApiError>(())
        })();
        eng.renderer.fixed_scale = saved;
        result?;
        let st = eng.streamer.stats();
        let (med, p95, max) = stats(&mut frame_ms);
        Ok(Profile {
            frames: req.frames,
            output: [size.0, size.1],
            internal: [internal.0, internal.1],
            timing_source: if timestamps { "gpu timestamps" } else { "wall clock" }.into(),
            frame_ms_median: med,
            frame_ms_p95: p95,
            frame_ms_max: max,
            passes: passes
                .into_iter()
                .map(|(n, mut v)| {
                    let (m, p, _) = stats(&mut v);
                    PassTime {
                        name: n.into(),
                        ms_median: m,
                        ms_p95: p,
                    }
                })
                .collect(),
            stream_settle_s,
            chunks_mixed: st.chunks_mixed,
            chunks_uniform: st.chunks_empty_or_solid,
            gpu_pools_mb: eng.renderer.world.bytes() as f64 / 1e6,
            pool_fill: eng.streamer.pools().fill(),
        })
    }

    fn event(&mut self, e: &Event) {
        match e {
            Event::WorldChanged { world, min, max, .. } => {
                if let (Some(eng), Some((name, _))) = (self.engine.as_mut(), self.current.as_ref())
                    && name == world
                {
                    let pad = DVec3::splat(0.5);
                    eng.invalidate(DVec3::from_array(*min) - pad, DVec3::from_array(*max) + pad);
                }
            }
            // A world reopened from disk is a new source: the next render
            // notices by identity and restreams.
            // New colours arrive with the next WorldRef's palette.
            Event::WorldOpened { .. }
            | Event::ProjectOpened { .. }
            | Event::ProjectClosed
            | Event::MaterialsChanged
            | Event::LightingChanged { .. }
            | Event::EntitiesChanged { .. }
            | Event::PinsChanged { .. } => {}
        }
    }
}

/// Median, 95th percentile and maximum.
fn stats(v: &mut [f64]) -> (f64, f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (at(0.5), at(0.95), v[v.len() - 1])
}

/// Stream until every wanted chunk is loaded, polling for cancellation.
fn settle(eng: &mut Engine, cancel: &Cancel) -> ApiResult<()> {
    let start = std::time::Instant::now();
    loop {
        cancel.check()?;
        if eng.settle(0.25).is_some() {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs_f64(SETTLE_MAX_S) {
            log::warn!("render: streaming did not finish in {SETTLE_MAX_S} s; taking the picture anyway");
            return Ok(());
        }
    }
}
