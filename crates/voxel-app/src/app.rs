//! Windowed viewer and the windowed benchmark.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use voxel_core::Settings;
use voxel_render::calibration::CalibResult;
use voxel_render::{FrameInput, GpuContext, Renderer};

use crate::camera::{FlyCamera, MoveInput};
use crate::headless::{self, START_METRES};
use crate::machine::{self, MachineInfo};
use crate::results::{BenchResults, DisplayInfo, FrameStats, now_utc};
use crate::stats::{Percentiles, Rolling};
use crate::{BenchArgs, Common};

const DEBUG_VIEWS: [&str; 3] = ["shaded", "normals", "step heat map"];
const WARMUP_S: f64 = 3.0;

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
    renderer: Renderer,
}

struct BenchState {
    args: BenchArgs,
    calibration: Vec<CalibResult>,
    started: Instant,
    measuring_since: Option<Instant>,
    cpu_ms: Vec<f64>,
    gpu_total: Vec<f64>,
    passes: BTreeMap<String, Vec<f64>>,
    mem: Vec<f64>,
    last_mem: Instant,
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
    camera: FlyCamera,
    keys: Keys,
    grabbed: bool,
    hud: bool,
    debug_view: u32,
    started: Instant,
    last_frame: Option<Instant>,
    frame_ms: Rolling,
    last_hud: Instant,
    bench: Option<BenchState>,
    exit_code: i32,
}

impl App {
    fn new(common: Common, bench: Option<BenchArgs>) -> Self {
        let mut settings = Settings::preset(common.preset);
        if common.no_vsync && bench.is_none() {
            settings.vsync = false;
        }
        Self {
            settings,
            gfx: None,
            camera: FlyCamera::new(START_METRES),
            keys: Keys::default(),
            grabbed: false,
            hud: true,
            debug_view: 0,
            started: Instant::now(),
            last_frame: None,
            frame_ms: Rolling::new(240),
            last_hud: Instant::now(),
            bench: bench.map(|args| BenchState {
                args,
                calibration: Vec::new(),
                started: Instant::now(),
                measuring_since: None,
                cpu_ms: Vec::new(),
                gpu_total: Vec::new(),
                passes: BTreeMap::new(),
                mem: Vec::new(),
                last_mem: Instant::now(),
            }),
            common,
            exit_code: 0,
        }
    }

    fn init(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let mut attrs = Window::default_attributes().with_title("Voxel engine P0");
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
        let renderer = Renderer::new(
            ctx,
            self.settings.clone(),
            self.common.volume,
            format,
            (config.width, config.height),
        );
        if let Some(b) = &mut self.bench {
            println!("calibrating...");
            b.calibration = headless::run_calibration(&renderer, &b.args);
            b.started = Instant::now();
            println!(
                "measuring frames for {:.0} s after {:.0} s warm-up; hands off the keyboard and trackpad",
                b.args.seconds, WARMUP_S
            );
        }
        self.gfx = Some(Gfx {
            window,
            surface,
            config,
            renderer,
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
        match code {
            KeyCode::KeyW => self.keys.w = down,
            KeyCode::KeyA => self.keys.a = down,
            KeyCode::KeyS => self.keys.s = down,
            KeyCode::KeyD => self.keys.d = down,
            KeyCode::Space | KeyCode::KeyE => self.keys.up = down,
            KeyCode::ControlLeft | KeyCode::KeyQ => self.keys.down = down,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => self.keys.shift = down,
            _ if !down || ev.repeat => {}
            KeyCode::Digit1 => self.camera.speed = 6.0,
            KeyCode::Digit2 => self.camera.speed = 20.0,
            KeyCode::Digit3 => self.camera.speed = 60.0,
            KeyCode::F1 => self.hud = !self.hud,
            KeyCode::F2 => self.debug_view = (self.debug_view + 1) % DEBUG_VIEWS.len() as u32,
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
            g.surface.configure(&g.renderer.ctx.device, &g.config);
        }
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = self.last_frame.map(|l| (now - l).as_secs_f64()).unwrap_or(1.0 / 60.0);
        self.last_frame = Some(now);
        self.frame_ms.push(dt * 1e3);

        // Camera: scripted in the bench, keyboard otherwise.
        let mut finished = false;
        if let Some(b) = &mut self.bench {
            let t = b.started.elapsed().as_secs_f64();
            let half = WARMUP_S + b.args.seconds / 2.0;
            if t < half {
                // Spin: 180 degrees per second in place.
                self.camera.yaw += std::f32::consts::PI * dt as f32;
            } else {
                // Ride: 20 m/s forward with a gentle turn.
                self.camera.speed = 20.0;
                self.camera.yaw += 0.2 * dt as f32;
                self.camera.update(
                    MoveInput {
                        forward: 1.0,
                        ..Default::default()
                    },
                    dt as f32,
                );
            }
            if t >= WARMUP_S {
                let since = *b.measuring_since.get_or_insert(now);
                if (now - since).as_secs_f64() > 0.0 {
                    b.cpu_ms.push(dt * 1e3);
                }
            }
            finished = t >= WARMUP_S + b.args.seconds;
        } else {
            let k = &self.keys;
            let axis = |p: bool, n: bool| (p as i32 - n as i32) as f32;
            let input = MoveInput {
                forward: axis(k.w, k.s),
                right: axis(k.d, k.a),
                up: axis(k.up, k.down),
                boost: k.shift,
            };
            self.camera.update(input, dt as f32);
        }

        let Some(g) = &mut self.gfx else { return };
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.reconfigure();
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let input = FrameInput {
            camera_voxels: self.camera.volume_voxels(g.renderer.volume.n),
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            hfov: self.camera.hfov,
            debug_view: self.debug_view,
            max_steps: self.settings.max_ray_steps,
            time: self.started.elapsed().as_secs_f32(),
            hud_enabled: self.hud,
        };
        let size = (g.config.width, g.config.height);
        g.renderer.render(&view, size, &input);
        g.renderer.ctx.queue.present(frame);
        if g.renderer.poll()
            && let Some(b) = &mut self.bench
            && b.measuring_since.is_some()
        {
            let l = g.renderer.timers.latest();
            b.gpu_total.push(l.iter().map(|p| p.ms).sum());
            for p in l {
                b.passes.entry(p.name.to_string()).or_default().push(p.ms);
            }
        }
        if let Some(b) = &mut self.bench
            && b.last_mem.elapsed().as_secs_f64() >= 1.0
        {
            b.last_mem = Instant::now();
            if let Some(m) = machine::footprint_mb() {
                b.mem.push(m);
            }
        }

        if self.last_hud.elapsed().as_secs_f64() > 0.25 {
            self.last_hud = Instant::now();
            let lines = self.hud_lines();
            if let Some(g) = &mut self.gfx {
                g.renderer.set_hud(&lines);
            }
        }

        if finished {
            self.finish_bench();
            el.exit();
        }
    }

    fn hud_lines(&self) -> Vec<String> {
        let Some(g) = &self.gfx else { return vec![] };
        let s = self.frame_ms.stats();
        let timers = g.renderer.timers.latest();
        let gpu: String = if timers.is_empty() {
            if g.renderer.ctx.timestamps {
                "waiting".into()
            } else {
                "n/a (no timestamp queries)".into()
            }
        } else {
            let total: f64 = timers.iter().map(|t| t.ms).sum();
            let parts: Vec<String> = timers.iter().map(|t| format!("{} {:.2}", t.name, t.ms)).collect();
            format!("{}  total {:.2} ms", parts.join("  "), total)
        };
        let p = self.camera.pos.to_metres();
        let internal = g.renderer.internal_size();
        let mut lines = vec![
            format!(
                "VOXEL P0   preset {}   {}",
                self.settings.preset,
                g.renderer.ctx.adapter.get_info().name
            ),
            format!(
                "frame {:6.2} ms  p95 {:6.2}  max {:6.2}  ({:.0} fps)",
                s.mean,
                s.p95,
                s.max,
                1000.0 / s.mean.max(0.001)
            ),
            format!("gpu   {gpu}"),
            format!(
                "res   {}x{} -> {}x{}  vsync {}",
                internal.0, internal.1, g.config.width, g.config.height, self.settings.vsync
            ),
            format!("cam   {:9.1} {:7.1} {:9.1} m   speed {} m/s", p.x, p.y, p.z, self.camera.speed),
            format!(
                "mem   {}",
                machine::footprint_mb().map(|m| format!("{m:.0} MB")).unwrap_or("?".into())
            ),
            format!("view  {} [F2]", DEBUG_VIEWS[self.debug_view as usize]),
        ];
        if let Some(b) = &self.bench {
            let t = b.started.elapsed().as_secs_f64();
            lines.push(if t < WARMUP_S {
                "BENCH warm-up".to_string()
            } else {
                format!("BENCH measuring {:.0} / {:.0} s", t - WARMUP_S, b.args.seconds)
            });
        } else {
            lines.push(String::new());
            lines.push("click: mouse look  WASD/Space/Ctrl: move  Shift: x4".into());
            lines.push("1/2/3: 6/20/60 m/s  F1: HUD  F2: view  Esc: release/quit".into());
        }
        lines
    }

    fn finish_bench(&mut self) {
        let (Some(b), Some(g)) = (self.bench.take(), &self.gfx) else {
            return;
        };
        let monitor = g.window.current_monitor();
        let internal = g.renderer.internal_size();
        let cpu = &b.cpu_ms;
        let frames = FrameStats {
            path: format!("spin 180 deg/s then ride 20 m/s, {:.0} s", b.args.seconds),
            duration_s: b.measuring_since.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0),
            cpu_frame_ms: Percentiles::of(cpu),
            gpu_total_ms: Percentiles::of(&b.gpu_total),
            passes_ms: b.passes.iter().map(|(k, v)| (k.clone(), Percentiles::of(v))).collect(),
            frames_over_16_6ms: cpu.iter().filter(|&&x| x > 16.6).count(),
            frames_over_25ms: cpu.iter().filter(|&&x| x > 25.0).count(),
        };
        let mut results = BenchResults {
            schema: 1,
            phase: "P0",
            created_utc: now_utc(),
            commit: crate::results::COMMIT,
            release_build: !cfg!(debug_assertions),
            machine: MachineInfo::gather(),
            adapter: g.renderer.ctx.summary(),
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
            frames,
            memory_peak_mb: b.mem.iter().copied().reduce(f64::max),
            memory_mb_samples: b.mem,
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
                button: MouseButton::Left,
                ..
            } if self.bench.is_none() => self.set_grab(true),
            WindowEvent::Focused(false) => self.set_grab(false),
            WindowEvent::RedrawRequested => self.frame(el),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.grabbed
        {
            self.camera.look(delta.0 as f32, delta.1 as f32);
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }
}
