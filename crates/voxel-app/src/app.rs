//! Windowed viewer and the windowed benchmark.

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use voxel_core::Settings;
use voxel_gen::Scene;
use voxel_render::GpuContext;
use voxel_render::calibration::CalibResult;

use crate::bench::BenchRunner;
use crate::camera::MoveInput;
use crate::engine::{DEBUG_VIEWS, EditMode, Engine};
use crate::headless;
use crate::machine::{self, MachineInfo};
use crate::results::{BenchResults, DisplayInfo, FrameStats, now_utc};
use crate::stats::Rolling;
use crate::{BenchArgs, Common};

pub fn run(common: Common, bench: Option<BenchArgs>) -> i32 {
    let event_loop = match EventLoop::new() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("cannot open a window: {e}");
            return 2;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(common, bench);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("event loop error: {e}");
        return 1;
    }
    app.exit_code
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    eng: Engine,
}

struct BenchState {
    args: BenchArgs,
    calibration: Vec<CalibResult>,
    runner: BenchRunner,
    mem_peak: Option<f64>,
}

#[derive(Default)]
struct Keys {
    w: bool,
    a: bool,
    s: bool,
    d: bool,
    up: bool,
    down: bool,
    shift: bool,
}

struct App {
    common: Common,
    settings: Settings,
    gfx: Option<Gfx>,
    keys: Keys,
    grabbed: bool,
    hud: bool,
    started: Instant,
    last_frame: Option<Instant>,
    frame_ms: Rolling,
    last_hud: Instant,
    bench: Option<BenchState>,
    exit_code: i32,
}

impl App {
    fn new(common: Common, bench: Option<BenchArgs>) -> Self {
        let mut settings = common.viewer_settings(bench.is_some());
        if common.no_vsync {
            settings.vsync = false;
        }
        Self {
            settings,
            gfx: None,
            keys: Keys::default(),
            grabbed: false,
            hud: true,
            started: Instant::now(),
            last_frame: None,
            frame_ms: Rolling::new(240),
            last_hud: Instant::now(),
            bench: bench.map(|args| BenchState {
                runner: BenchRunner::new(args.plan()),
                args,
                calibration: Vec::new(),
                mem_peak: None,
            }),
            common,
            exit_code: 0,
        }
    }

    fn init(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let mut attrs = Window::default_attributes()
            .with_title("Cubiq")
            .with_window_icon(crate::icon::window_icon());
        if self.common.windowed {
            attrs = attrs.with_inner_size(winit::dpi::LogicalSize::new(1440.0, 900.0));
        } else {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = GpuContext::instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let ctx = pollster::block_on(GpuContext::new(&instance, Some(&surface)))?;
        let caps = surface.get_capabilities(&ctx.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.remove_srgb_suffix() != *f)
            .unwrap_or(caps.formats[0]);
        let present_mode = if self.settings.vsync {
            wgpu::PresentMode::Fifo
        } else if caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
            wgpu::PresentMode::Immediate
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&ctx.device, &config);
        let summary = ctx.summary();
        println!(
            "{} via {} | timestamps {} | output {}x{} | preset {}",
            summary.name, summary.backend, summary.timestamp_queries, config.width, config.height, self.settings.preset
        );
        if let Some(b) = &mut self.bench {
            println!("calibrating...");
            b.calibration = headless::run_calibration(&ctx, self.common.volume, &b.args);
        }
        let workers = self.common.workers(&self.settings);
        let first = match &self.bench {
            Some(b) => b.runner.plan.scenes.first().copied().unwrap_or(self.common.scene),
            None => self.common.scene,
        };
        let mut eng = Engine::new(
            ctx,
            self.settings.clone(),
            first,
            self.common.pool_scale,
            format,
            (config.width, config.height),
            workers,
        );
        println!(
            "world pools {:.0} MB (scale {:.2}), {} generation threads",
            eng.renderer.world.bytes() as f64 / 1e6,
            eng.renderer.world.scale,
            workers
        );
        if self.bench.is_some() {
            // Fixed resolution (unless --dynres): comparable numbers across
            // runs and the M1/M4 estimates.
            if !self.settings.dynamic_res {
                eng.renderer.fixed_scale = Some(eng.renderer.scale);
            }
            println!("benchmark running; hands off the keyboard and trackpad (Esc cancels)");
        }
        self.gfx = Some(Gfx {
            window,
            surface,
            config,
            eng,
        });
        self.last_frame = None;
        Ok(())
    }

    fn set_grab(&mut self, grab: bool) {
        let Some(g) = &self.gfx else { return };
        if grab {
            let ok = g
                .window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| g.window.set_cursor_grab(CursorGrabMode::Confined));
            if ok.is_err() {
                return;
            }
        } else {
            let _ = g.window.set_cursor_grab(CursorGrabMode::None);
        }
        g.window.set_cursor_visible(!grab);
        self.grabbed = grab;
    }

    fn key(&mut self, el: &ActiveEventLoop, ev: &KeyEvent) {
        let down = ev.state == ElementState::Pressed;
        let PhysicalKey::Code(code) = ev.physical_key else { return };
        let Some(g) = &mut self.gfx else { return };
        let eng = &mut g.eng;
        match code {
            KeyCode::KeyW => self.keys.w = down,
            KeyCode::KeyA => self.keys.a = down,
            KeyCode::KeyS => self.keys.s = down,
            KeyCode::KeyD => self.keys.d = down,
            KeyCode::Space | KeyCode::KeyE => self.keys.up = down,
            KeyCode::ControlLeft | KeyCode::KeyQ => self.keys.down = down,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => self.keys.shift = down,
            _ if !down || ev.repeat => {}
            KeyCode::Digit1 => eng.camera.speed = 6.0,
            KeyCode::Digit2 => eng.camera.speed = 20.0,
            KeyCode::Digit3 => eng.camera.speed = 60.0,
            KeyCode::Digit4 => eng.camera.speed = 250.0,
            KeyCode::F1 => self.hud = !self.hud,
            KeyCode::F2 => eng.debug_view = (eng.debug_view + 1) % DEBUG_VIEWS.len() as u32,
            KeyCode::F3 => eng.toggles.beam = !eng.toggles.beam,
            KeyCode::F4 => eng.toggles.shadows = !eng.toggles.shadows,
            KeyCode::F5 => eng.toggles.temporal = !eng.toggles.temporal,
            KeyCode::F6 => eng.toggles.ao = !eng.toggles.ao,
            KeyCode::F7 => eng.toggles.crossfade = !eng.toggles.crossfade,
            KeyCode::F9 => eng.toggles.gi = !eng.toggles.gi,
            KeyCode::F8 => {
                let r = &mut eng.renderer;
                r.fixed_scale = if r.fixed_scale.is_some() { None } else { Some(r.scale) };
            }
            KeyCode::Tab => {
                let i = Scene::ALL.iter().position(|&s| s == eng.scene).unwrap_or(0);
                eng.set_scene(Scene::ALL[(i + 1) % Scene::ALL.len()]);
            }
            KeyCode::KeyT => {
                let p = eng.camera.pos.to_metres();
                let (f, _, _) = voxel_render::renderer::camera_basis(eng.camera.yaw, 0.0);
                eng.teleport((p.x + f.x as f64 * 5000.0, p.z + f.z as f64 * 5000.0));
            }
            KeyCode::KeyR => {
                let p = eng.streamer.source().spawn_point();
                eng.camera.pos = voxel_core::WorldPos::from_metres(p);
            }
            KeyCode::BracketLeft => eng.edit_radius = (eng.edit_radius / 1.25).max(0.25),
            KeyCode::BracketRight => eng.edit_radius = (eng.edit_radius * 1.25).min(12.0),
            KeyCode::KeyO | KeyCode::KeyP => {
                let a = if code == KeyCode::KeyO { 0.05f32 } else { -0.05 };
                let (s, c) = a.sin_cos();
                let v = eng.sun;
                eng.sun = glam::Vec3::new(v.x * c - v.z * s, v.y, v.x * s + v.z * c);
            }
            KeyCode::Escape => {
                if self.grabbed {
                    self.set_grab(false);
                } else {
                    el.exit();
                }
            }
            _ => {}
        }
    }

    fn reconfigure(&mut self) {
        if let Some(g) = &mut self.gfx {
            let size = g.window.inner_size();
            g.config.width = size.width.max(1);
            g.config.height = size.height.max(1);
            g.surface.configure(&g.eng.renderer.ctx.device, &g.config);
        }
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = self.last_frame.map(|l| (now - l).as_secs_f64()).unwrap_or(1.0 / 60.0);
        self.last_frame = Some(now);
        self.frame_ms.push(dt * 1e3);
        let Some(g) = &mut self.gfx else { return };
        let eng = &mut g.eng;

        // Camera: scripted in the bench, keyboard otherwise.
        if let Some(b) = &mut self.bench {
            // Scripted motion uses real time, clamped so a hitch does not
            // teleport the camera.
            b.runner.before_frame(eng, dt.min(0.05));
        } else {
            let k = &self.keys;
            let axis = |p: bool, n: bool| (p as i32 - n as i32) as f32;
            let input = MoveInput {
                forward: axis(k.w, k.s),
                right: axis(k.d, k.a),
                up: axis(k.up, k.down),
                boost: k.shift,
            };
            eng.camera.update(input, dt.min(0.1) as f32);
        }
        eng.update(dt);

        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                eng.flush_world();
                self.reconfigure();
                return;
            }
            _ => {
                // No drawable (window hidden, occluded or the screen is
                // locked): still hand this frame's streaming writes to the
                // GPU, or they pile up in memory.
                eng.flush_world();
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let input = eng.frame_input(self.started.elapsed().as_secs_f32(), self.hud);
        let size = (g.config.width, g.config.height);
        eng.renderer.render(&view, size, &input);
        eng.renderer.ctx.queue.present(frame);
        let got = eng.renderer.poll();
        if got {
            let total: f64 = eng.renderer.timers.latest().iter().map(|p| p.ms).sum();
            eng.renderer.update_scale(total);
        }
        if let Some(b) = &mut self.bench {
            let latest = eng.renderer.timers.latest().to_vec();
            let peak = &mut b.mem_peak;
            b.runner.after_frame(eng, dt * 1e3, got.then_some(&latest[..]), || {
                let m = machine::footprint_mb();
                if let Some(v) = m {
                    *peak = Some(peak.map_or(v, |p: f64| p.max(v)));
                }
                m
            });
        }

        if self.last_hud.elapsed().as_secs_f64() > 0.25 {
            self.last_hud = Instant::now();
            let lines = self.hud_lines();
            if let Some(g) = &mut self.gfx {
                g.eng.renderer.set_hud(&lines);
            }
        }

        if self.bench.as_ref().is_some_and(|b| b.runner.finished) {
            self.finish_bench();
            el.exit();
        }
    }

    fn hud_lines(&self) -> Vec<String> {
        let Some(g) = &self.gfx else { return vec![] };
        let eng = &g.eng;
        let r = &eng.renderer;
        let s = self.frame_ms.stats();
        let timers = r.timers.latest();
        let gpu: String = if timers.is_empty() {
            if r.ctx.timestamps {
                "waiting".into()
            } else {
                "n/a (no timestamp queries)".into()
            }
        } else {
            let total: f64 = timers.iter().map(|t| t.ms).sum();
            format!("total {:.2} ms", total)
        };
        let passes: String = timers
            .iter()
            .map(|t| format!("{} {:.2}", t.name, t.ms))
            .collect::<Vec<_>>()
            .join("  ");
        let p = eng.camera.pos.to_metres();
        let internal = r.internal_size();
        let st = eng.streamer.stats();
        let pu = &st.pools;
        let on = |b: bool| if b { "on" } else { "off" };
        let pct = |u: (u32, u32, u32)| u.0 as f64 / u.2.max(1) as f64 * 100.0;
        let t = &eng.toggles;
        let mut lines = vec![
            format!(
                "VOXEL   preset {}   scene {}   {}",
                self.settings.preset,
                eng.scene,
                r.ctx.adapter.get_info().name
            ),
            format!(
                "frame {:6.2} ms  p95 {:6.2}  max {:6.2}  ({:.0} fps)",
                s.mean,
                s.p95,
                s.max,
                1000.0 / s.mean.max(0.001)
            ),
            format!("gpu   {gpu}"),
            format!("      {passes}"),
            format!(
                "res   {}x{} -> {}x{}  scale {:.2}{}  vsync {}",
                internal.0,
                internal.1,
                g.config.width,
                g.config.height,
                r.dynres_scale().unwrap_or(r.fixed_scale.unwrap_or(r.scale)),
                if r.fixed_scale.is_some() {
                    " fixed"
                } else if r.dynres.is_some() {
                    " dyn"
                } else {
                    " static"
                },
                self.settings.vsync
            ),
            format!("cam   {:9.1} {:7.1} {:9.1} m   {} m/s", p.x, p.y, p.z, eng.camera.speed),
            format!(
                "strm  queue {:4}  ready {:3}  up {:5.0} KB/f  L0 24m {:3.0}%  shrink {}",
                st.queued,
                st.waiting_upload,
                st.uploaded_bytes_frame as f64 / 1024.0,
                st.level0_coverage_24m * 100.0,
                st.level0_shrink
            ),
            format!(
                "pools bricks {:4.1}%  sectors {:4.1}%  chunks {:4.1}%  mats {:4.1}%",
                pct(pu.bricks),
                pct(pu.sectors),
                pct(pu.chunks),
                pu.mat_blocks.iter().map(|&m| pct(m)).fold(0.0, f64::max)
            ),
            format!(
                "mem   {}   GPU pools {:.0} MB",
                machine::footprint_mb().map(|m| format!("{m:.0} MB")).unwrap_or("?".into()),
                r.world.bytes() as f64 / 1e6
            ),
            format!("view  {} [F2]", DEBUG_VIEWS[eng.debug_view as usize]),
            format!(
                "F3 beam {}  F4 shadow {}  F5 temporal {}  F6 AO {}  F7 xfade {}  F9 GI {}",
                on(t.beam),
                on(t.shadows),
                on(t.temporal),
                on(t.ao),
                on(t.crossfade),
                on(t.gi)
            ),
            format!("edit  radius {:.2} m  [ ]   edits {}", eng.edit_radius, eng.edits.len()),
        ];
        if let Some(b) = &self.bench {
            lines.push(b.runner.status());
        } else {
            lines.push(String::new());
            lines.push("click: grab mouse, then left carve / right place   WASD Space Ctrl Shift".into());
            lines.push("1/2/3/4: 6/20/60/250 m/s  Tab: scene  T: teleport 5 km  R: spawn".into());
            lines.push("O/P: sun  F1: HUD  F8: fixed res  Esc: release/quit".into());
        }
        lines
    }

    fn finish_bench(&mut self) {
        let (Some(mut b), Some(g)) = (self.bench.take(), &self.gfx) else {
            return;
        };
        let monitor = g.window.current_monitor();
        let internal = g.eng.renderer.internal_size();
        let mut results = BenchResults {
            schema: 2,
            phase: "P1-P7",
            created_utc: now_utc(),
            commit: crate::results::COMMIT,
            release_build: !cfg!(debug_assertions),
            machine: MachineInfo::gather(),
            adapter: g.eng.renderer.ctx.summary(),
            settings: self.settings.clone(),
            display: DisplayInfo {
                output: [g.config.width, g.config.height],
                internal: [internal.0, internal.1],
                scale_factor: g.window.scale_factor(),
                refresh_hz: monitor.and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f64 / 1000.0),
                vsync: self.settings.vsync,
                fullscreen: !self.common.windowed,
                headless: false,
            },
            volume_voxels: self.common.volume,
            calibration: b.calibration,
            frames: FrameStats::default(),
            plan: Some(b.runner.plan.clone()),
            scenes: std::mem::take(&mut b.runner.results),
            gpu_pools_mb: g.eng.renderer.world.bytes() as f64 / 1e6,
            pool_scale: g.eng.renderer.world.scale,
            memory_mb_samples: Vec::new(),
            memory_peak_mb: b.mem_peak,
            estimates: None,
            checks: Vec::new(),
            notes: Vec::new(),
        };
        self.exit_code = headless::finish(&mut results, &b.args.out);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_none()
            && let Err(e) = self.init(el)
        {
            eprintln!("startup failed: {e}");
            self.exit_code = 2;
            el.exit();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.reconfigure(),
            WindowEvent::KeyboardInput { event, .. } if self.bench.is_none() => self.key(el, &event),
            WindowEvent::KeyboardInput { event, .. } if event.physical_key == PhysicalKey::Code(KeyCode::Escape) => {
                eprintln!("benchmark cancelled");
                self.exit_code = 1;
                el.exit();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } if self.bench.is_none() => {
                if !self.grabbed {
                    if button == MouseButton::Left {
                        self.set_grab(true);
                    }
                } else if let Some(g) = &mut self.gfx {
                    match button {
                        MouseButton::Left => g.eng.request_edit(EditMode::Carve),
                        MouseButton::Right => g.eng.request_edit(EditMode::Place),
                        _ => {}
                    }
                }
            }
            WindowEvent::Focused(false) => self.set_grab(false),
            WindowEvent::RedrawRequested => self.frame(el),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.grabbed
            && let Some(g) = &mut self.gfx
        {
            g.eng.camera.look(delta.0 as f32, delta.1 as f32);
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }
}
