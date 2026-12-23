//! Grass, leaves and fur (shaders/strands*.wgsl): finds voxels near the
//! camera whose material has strands, lights them, and draws the strands
//! over the shaded picture. Everything per strand happens on the GPU; the
//! CPU only lists the bricks of moving objects that may have some, and the
//! bodies that press strands down.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use voxel_core::Settings;

use crate::gpu::GpuContext;
use crate::objects::{ObjectsGpu, Placed};
use crate::passes::{Slot, WorldPasses, bind, layout_for};
use crate::shaders;
use crate::world::WorldGpu;

/// Bodies that press strands down, at most (StrandParams::push).
const MAX_PUSHERS: usize = 24;
/// Bricks of moving objects looked at per frame, at most.
const MAX_OBJECT_BRICKS: usize = 16_384;
/// The wind pattern repeats every this many metres (as the water's).
const WIND_PERIOD: f32 = 1024.0;
/// 4 m sectors looked into per frame, at most.
const MAX_SECTORS: u64 = 4096;
/// 8x8 pixel tiles of the largest picture (8192 x 8192).
const MAX_TILES: u64 = 1024 * 1024;
/// Bytes of a `Tuft`.
const TUFT_BYTES: u64 = 48;

/// Wind over grass, leaves and fur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// 0 = still, 1 = a breeze, 3 = a storm.
    pub strength: f32,
    /// Where it blows to, degrees from +x towards +z.
    pub heading: f32,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            strength: 1.0,
            heading: 30.0,
        }
    }
}

/// `StrandParams` in strands.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Params {
    range: f32,
    tuft_cap: u32,
    strand_cap: u32,
    cand_cap: u32,
    wind_dir: [f32; 2],
    wind: f32,
    obj_cands: u32,
    gust_a: [f32; 2],
    gust_b: [f32; 2],
    grid: u32,
    pushers: u32,
    reset: u32,
    density: f32,
    longest: f32,
    _pad0: u32,
    tiles: [u32; 2],
    push: [[f32; 4]; MAX_PUSHERS],
}

/// What a strand quality buys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// Farthest strands, metres.
    pub range: f32,
    pub strands: u32,
    pub tufts: u32,
    pub bricks: u32,
    pub density: f32,
}

impl Budget {
    /// `None`: strands are off.
    pub fn of(quality: u32) -> Option<Self> {
        match quality {
            0 => None,
            1 => Some(Self {
                range: 14.0,
                strands: 28_000,
                tufts: 12_000,
                bricks: 4_000,
                density: 0.7,
            }),
            _ => Some(Self {
                range: 32.0,
                strands: 240_000,
                tufts: 110_000,
                bricks: 20_000,
                density: 1.0,
            }),
        }
    }
}

/// What a frame's strands depend on besides the scene.
#[derive(Clone, Copy, Debug)]
pub struct StrandFrame {
    pub wind: Wind,
    /// The last frame showed about the same view.
    pub history: bool,
    /// The picture's size in pixels.
    pub size: (u32, u32),
}

/// Reads back how many strands the last frames found, without waiting.
struct Found {
    /// State: 0 free, 1 on its way, 2 ready, 3 failed.
    slots: Vec<(wgpu::Buffer, Arc<AtomicU8>)>,
    next: usize,
    copied: bool,
    /// Answers still to come that belong to an earlier view.
    stale: usize,
    /// The newest answer was none.
    none: bool,
}

impl Found {
    fn new(device: &wgpu::Device) -> Self {
        let slot = || {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("strand count readback"),
                size: 4,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            (b, Arc::new(AtomicU8::new(0)))
        };
        Self {
            slots: (0..4).map(|_| slot()).collect(),
            next: 0,
            copied: false,
            stale: 0,
            none: false,
        }
    }

    /// A new view: forget every answer about the old one.
    fn restart(&mut self) {
        self.none = false;
        self.stale = self.slots.iter().filter(|s| s.1.load(Ordering::Acquire) != 0).count();
    }

    fn collect(&mut self) {
        // Oldest first, so that the newest answer stays.
        for k in 0..self.slots.len() {
            let (buffer, state) = &self.slots[(self.next + k) % self.slots.len()];
            let state_now = state.load(Ordering::Acquire);
            let old = self.stale > 0;
            if state_now > 1 && old {
                self.stale -= 1;
            }
            match state_now {
                2 => {
                    if !old && let Ok(v) = buffer.get_mapped_range(..) {
                        self.none = v.iter().all(|b| *b == 0);
                    }
                    buffer.unmap();
                    state.store(0, Ordering::Release);
                }
                3 => state.store(0, Ordering::Release),
                _ => {}
            }
        }
    }

    fn copy(&mut self, enc: &mut wgpu::CommandEncoder, ctl: &wgpu::Buffer) {
        let (buffer, state) = &self.slots[self.next];
        self.copied = state.load(Ordering::Acquire) == 0;
        if self.copied {
            enc.copy_buffer_to_buffer(ctl, 8, buffer, 0, 4);
        }
    }

    fn after_submit(&mut self) {
        if !std::mem::take(&mut self.copied) {
            return;
        }
        let (buffer, state) = &self.slots[self.next];
        state.store(1, Ordering::Release);
        let state = state.clone();
        buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            state.store(if r.is_ok() { 2 } else { 3 }, Ordering::Release);
        });
        self.next = (self.next + 1) % self.slots.len();
    }
}

struct Compute {
    cull: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    gather_objects: wgpu::ComputePipeline,
    light: wgpu::ComputePipeline,
    /// `light` with sunlight through water and glass (Settings::see_through).
    light_through: Option<wgpu::ComputePipeline>,
    tile_far: wgpu::ComputePipeline,
    cull_bricks: wgpu::ComputePipeline,
    begin: wgpu::ComputePipeline,
    size_cull: wgpu::ComputePipeline,
    size_gather: wgpu::ComputePipeline,
    size_rest: wgpu::ComputePipeline,
}

pub struct StrandPass {
    budget: Budget,
    compute: Compute,
    seed: wgpu::RenderPipeline,
    draw: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    ctl: wgpu::Buffer,
    args: wgpu::Buffer,
    cands: wgpu::Buffer,
    tufts: wgpu::Buffer,
    strands: wgpu::Buffer,
    obj_cands: wgpu::Buffer,
    gather_layout: wgpu::BindGroupLayout,
    seed_layout: wgpu::BindGroupLayout,
    args_bind: wgpu::BindGroup,
    draw_bind: wgpu::BindGroup,
    /// Made for the current images, by frame parity.
    gather_binds: Vec<wgpu::BindGroup>,
    seed_binds: Vec<wgpu::BindGroup>,
    depth: Option<wgpu::TextureView>,
    sized: (u32, u32),
    /// Bricks with strands of each model and level, for one material table.
    model_bricks: std::collections::HashMap<(u64, u32), Vec<u32>>,
    table_version: u64,
    was_on: bool,
    found: Found,
    /// Nothing to draw this frame.
    idle: bool,
    /// Idle frames in a row.
    idle_frames: u32,
    /// 8x8 pixel tiles of this frame.
    tiles: [u32; 2],
    /// Cull workgroups per axis, object bricks.
    groups: (u32, u32),
}

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// A wave vector along `dir` turned by `turn`, `cycles` per WIND_PERIOD,
/// rounded to whole cycles so the pattern has no seam.
fn gust(dir: Vec2, turn: f32, cycles: f32) -> [f32; 2] {
    let v = (Vec2::from_angle(turn).rotate(dir) * cycles).round() * (std::f32::consts::TAU / WIND_PERIOD);
    v.into()
}

/// Bodies near the camera, as balls (centre, radius): the parts of one
/// figure merge into one ball.
pub fn pushers(placed: &[Placed], range: f32) -> Vec<[f32; 4]> {
    let mut list: Vec<(f32, Vec3, Vec3)> = placed
        .iter()
        .filter(|p| {
            let e = p.hi - p.lo;
            // Not houses or trees, and nothing tiny such as sparks.
            e.max_element() < 3.0 && e.max_element() > 0.12
        })
        .map(|p| (((p.lo + p.hi) * 0.5).length(), p.lo, p.hi))
        .filter(|p| p.0 < range.min(25.0))
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(Vec3, Vec3)> = Vec::new();
    for (_, lo, hi) in list {
        let c = (lo + hi) * 0.5;
        let near = merged.iter().position(|(a, b)| {
            let m = (*a + *b) * 0.5;
            let (nlo, nhi) = (a.min(lo), b.max(hi));
            (m - c).with_y(0.0).length() < 0.6 && (nhi - nlo).with_y(0.0).max_element() < 2.0 && lo.y < b.y + 0.3 && hi.y > a.y - 0.3
        });
        match near {
            Some(i) => merged[i] = (merged[i].0.min(lo), merged[i].1.max(hi)),
            None if merged.len() < MAX_PUSHERS => merged.push((lo, hi)),
            None => {}
        }
    }
    merged
        .into_iter()
        .map(|(lo, hi)| {
            let c = (lo + hi) * 0.5;
            let e = hi - lo;
            let r = 0.5 * e.x.max(e.z);
            // The ball sits at the body's foot, where the ground is.
            [c.x, lo.y + r.min(e.y * 0.5), c.z, r + 0.05]
        })
        .collect()
}

impl StrandPass {
    pub fn new(ctx: &GpuContext, settings: &Settings, world: &WorldGpu, passes: &WorldPasses) -> Option<Self> {
        let budget = Budget::of(settings.strand_quality)?;
        let device = &ctx.device;
        let limits = device.limits();
        // World (10) + light cache (7) + this pass's own (6).
        if limits.max_storage_buffers_per_shader_stage < 23 {
            log::warn!("grass, leaves and fur are off: this GPU binds too few buffers");
            return None;
        }
        use wgpu::BufferUsages as U;
        let buf = |label: &str, bytes: u64, usage: U| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = buf("strand params", std::mem::size_of::<Params>() as u64, U::UNIFORM | U::COPY_DST);
        let ctl = buf("strand counters", 32 + MAX_TILES * 4, U::STORAGE | U::COPY_SRC);
        let args = buf("strand indirect", 64, U::STORAGE | U::INDIRECT);
        let cands = buf("strand bricks", (budget.bricks as u64 + MAX_SECTORS) * 8, U::STORAGE);
        let tufts = buf("strand tufts", budget.tufts as u64 * TUFT_BYTES, U::STORAGE);
        let strands = buf("strands", budget.strands as u64 * 4, U::STORAGE);
        let obj_cands = buf("strand object bricks", MAX_OBJECT_BRICKS as u64 * 8, U::STORAGE | U::COPY_DST);

        let cs = wgpu::ShaderStages::COMPUTE;
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let gather_layout = layout_for(
            device,
            "strand gather",
            cs,
            &[
                Slot::Uniform,
                Slot::Uniform,
                Slot::Storage,
                Slot::StorageRw,
                Slot::StorageRw,
                Slot::StorageRw,
                Slot::StorageRw,
                Slot::Storage,
                Slot::Tex(float),
                Slot::Tex(float),
            ],
        );
        let args_layout = layout_for(
            device,
            "strand args",
            cs,
            &[Slot::StorageRw, Slot::StorageRw, Slot::Uniform, Slot::Storage],
        );
        let seed_layout = layout_for(device, "strand seed", wgpu::ShaderStages::FRAGMENT, &[Slot::Tex(float)]);
        let draw_layout = layout_for(
            device,
            "strand draw",
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            &[
                Slot::Uniform,
                Slot::Uniform,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
                Slot::Storage,
            ],
        );
        // Without see-through materials the camera is in none: all zero.
        let medium = passes.medium_buffer().cloned().unwrap_or_else(|| buf("no medium", 48, U::STORAGE));
        let args_bind = bind(
            device,
            "strand args",
            &args_layout,
            &[
                ctl.as_entire_binding(),
                args.as_entire_binding(),
                params.as_entire_binding(),
                medium.as_entire_binding(),
            ],
        );
        let draw_bind = bind(
            device,
            "strand draw",
            &draw_layout,
            &[
                passes.light_buffer.as_entire_binding(),
                params.as_entire_binding(),
                world.strand_table.as_entire_binding(),
                tufts.as_entire_binding(),
                strands.as_entire_binding(),
                ctl.as_entire_binding(),
            ],
        );

        let pl = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("strands"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let gather_mod = shaders::full_module(
            device,
            "strands gather",
            shaders::with_world(&shaders::strands_gather(passes.gi.quality)),
        );
        let args_mod = shaders::module(device, "strands args", shaders::STRANDS_ARGS);
        let gather_pl = if passes.gi.quality > 0 {
            pl(&[Some(&passes.world_layout), Some(&gather_layout), Some(&passes.gi.layout)])
        } else {
            pl(&[Some(&passes.world_layout), Some(&gather_layout)])
        };
        let args_pl = pl(&[Some(&args_layout)]);
        let cp = |layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let compute = Compute {
            cull: cp(&gather_pl, &gather_mod, "cull"),
            gather: cp(&gather_pl, &gather_mod, "gather"),
            gather_objects: cp(&gather_pl, &gather_mod, "gather_objects"),
            light: cp(&gather_pl, &gather_mod, "light_tufts"),
            light_through: settings.see_through.then(|| {
                let source = shaders::strands_gather_through(passes.gi.quality);
                cp(&gather_pl, &shaders::full_module(device, "strands light", source), "light_tufts")
            }),
            tile_far: cp(&gather_pl, &gather_mod, "tile_far"),
            cull_bricks: cp(&gather_pl, &gather_mod, "cull_bricks"),
            size_cull: cp(&args_pl, &args_mod, "size_cull"),
            begin: cp(&args_pl, &args_mod, "begin"),
            size_gather: cp(&args_pl, &args_mod, "size_gather"),
            size_rest: cp(&args_pl, &args_mod, "size_rest"),
        };

        let rp = |label: &str, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, entries: [&str; 2], strip: bool| {
            let target = |format, write_mask| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask,
                })
            };
            // The seed leaves the picture as it is.
            let colour = if strip {
                wgpu::ColorWrites::ALL
            } else {
                wgpu::ColorWrites::empty()
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(entries[0]),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(if strip {
                        wgpu::CompareFunction::Greater
                    } else {
                        wgpu::CompareFunction::Always
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(entries[1]),
                    compilation_options: Default::default(),
                    targets: &[
                        target(wgpu::TextureFormat::Rgba16Float, colour),
                        target(wgpu::TextureFormat::R32Float, wgpu::ColorWrites::ALL),
                    ],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let seed_mod = shaders::full_module(device, "strands seed", shaders::with_world(shaders::STRANDS_SEED));
        let draw_mod = shaders::full_module(device, "strands draw", shaders::with_world(&shaders::strands_draw()));
        let seed = rp(
            "strands seed",
            &pl(&[Some(&passes.world_layout), Some(&seed_layout)]),
            &seed_mod,
            ["vs_seed", "fs_seed"],
            false,
        );
        let draw = rp(
            "strands draw",
            &pl(&[Some(&passes.world_layout), Some(&draw_layout)]),
            &draw_mod,
            ["vs_strand", "fs_strand"],
            true,
        );
        Some(Self {
            budget,
            compute,
            seed,
            draw,
            params,
            ctl,
            args,
            cands,
            tufts,
            strands,
            obj_cands,
            gather_layout,
            seed_layout,
            args_bind,
            draw_bind,
            gather_binds: Vec::new(),
            seed_binds: Vec::new(),
            depth: None,
            sized: (0, 0),
            model_bricks: Default::default(),
            table_version: 0,
            was_on: false,
            found: Found::new(device),
            idle: false,
            idle_frames: 0,
            tiles: [0, 0],
            groups: (0, 0),
        })
    }

    /// Follow new images (window resize).
    fn fit(&mut self, ctx: &GpuContext, world: &WorldGpu, passes: &WorldPasses) {
        let im = &passes.images;
        if self.sized == im.alloc && !self.gather_binds.is_empty() {
            return;
        }
        self.sized = im.alloc;
        let d = &ctx.device;
        let tex = d.create_texture(&wgpu::TextureDescriptor {
            label: Some("strand z"),
            size: wgpu::Extent3d {
                width: im.alloc.0.max(1),
                height: im.alloc.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.depth = Some(tex.create_view(&Default::default()));
        let view = |i: usize| wgpu::BindingResource::TextureView(&im.depth[i].view);
        self.gather_binds = (0..2)
            .map(|i| {
                bind(
                    d,
                    "strand gather",
                    &self.gather_layout,
                    &[
                        passes.light_buffer.as_entire_binding(),
                        self.params.as_entire_binding(),
                        world.strand_table.as_entire_binding(),
                        self.ctl.as_entire_binding(),
                        self.cands.as_entire_binding(),
                        self.tufts.as_entire_binding(),
                        self.strands.as_entire_binding(),
                        self.obj_cands.as_entire_binding(),
                        view(i),
                        wgpu::BindingResource::TextureView(&im.shadow[i].view),
                    ],
                )
            })
            .collect();
        self.seed_binds = (0..2).map(|i| bind(d, "strand seed", &self.seed_layout, &[view(i)])).collect();
    }

    /// Bricks with strands of the objects in range: (instance, brick cell).
    fn object_bricks(&mut self, world: &WorldGpu, objects: &ObjectsGpu) -> Vec<[u32; 2]> {
        if self.table_version != world.strand_version {
            self.table_version = world.strand_version;
            self.model_bricks.clear();
        }
        self.model_bricks.retain(|k, _| objects.has_model(k.0));
        let mut near: Vec<(f32, usize)> = objects
            .placed()
            .iter()
            .enumerate()
            // Distance to the nearest point of the box.
            .map(|(i, p)| (Vec3::ZERO.clamp(p.lo, p.hi).length(), i))
            .filter(|p| p.0 < self.budget.range)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        for (_, i) in near {
            let Placed { model, level, .. } = objects.placed()[i];
            let cells = self.model_bricks.entry((model, level)).or_insert_with(|| {
                let hairy = |m: &u16| world.strand_mats.get(*m as usize).copied().unwrap_or(false);
                objects
                    .model_bricks(model, level)
                    .iter()
                    .filter(|b| b.1.iter().any(hairy))
                    .map(|b| b.0)
                    .collect()
            });
            out.extend(cells.iter().map(|&c| [i as u32, c]));
            if out.len() >= MAX_OBJECT_BRICKS {
                out.truncate(MAX_OBJECT_BRICKS);
                break;
            }
        }
        out
    }

    /// Upload this frame's parameters. False when no material has strands, or
    /// none were found lately and this frame need not look again:
    /// there is nothing to encode.
    pub fn prepare(&mut self, ctx: &GpuContext, world: &WorldGpu, objects: &ObjectsGpu, passes: &WorldPasses, now: StrandFrame) -> bool {
        let StrandFrame { wind, history, size } = now;
        if !world.strand_mats.contains(&true) {
            self.was_on = false;
            return false;
        }
        self.fit(ctx, world, passes);
        let bricks = self.object_bricks(world, objects);
        if !bricks.is_empty() {
            ctx.queue.write_buffer(&self.obj_cands, 0, bytemuck::cast_slice(&bricks));
        }
        let push = pushers(objects.placed(), self.budget.range);
        let dir = Vec2::from_angle(wind.heading.to_radians());
        let mut p = Params {
            range: self.budget.range,
            tuft_cap: self.budget.tufts,
            strand_cap: self.budget.strands,
            cand_cap: self.budget.bricks,
            wind_dir: dir.into(),
            wind: wind.strength,
            obj_cands: bricks.len() as u32,
            gust_a: gust(dir, 0.0, 74.0),
            gust_b: gust(dir, 1.2, 31.0),
            // 4 m sectors, one more each way.
            grid: 2 * (self.budget.range / 4.0).ceil() as u32 + 3,
            pushers: push.len() as u32,
            reset: (!history || !self.was_on) as u32,
            density: self.budget.density,
            longest: world.strand_longest,
            _pad0: 0,
            tiles: [size.0.div_ceil(8), size.1.div_ceil(8)],
            push: [[0.0; 4]; MAX_PUSHERS],
        };
        p.push[..push.len()].copy_from_slice(&push);
        ctx.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&p));
        self.tiles = p.tiles;
        self.groups = (p.grid.div_ceil(4), bricks.len() as u32);
        self.was_on = true;
        // Strands come into range at length zero, so drawing them a few
        // frames after they are found loses nothing. A new view and moving
        // objects do not wait for the count.
        self.found.collect();
        if !history {
            self.found.restart();
        }
        self.idle = history && bricks.is_empty() && self.found.none;
        self.idle_frames = if self.idle { self.idle_frames + 1 } else { 0 };
        // With none about, looking every fourth frame is enough.
        self.idle_frames.is_multiple_of(4)
    }

    /// Find and light the strands (after shadow and the light cache).
    pub fn gather(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        passes: &WorldPasses,
        parity: usize,
        tw: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("strands"),
            timestamp_writes: tw,
        });
        let c = &self.compute;
        let args = |cp: &mut wgpu::ComputePass<'_>, pipe: &wgpu::ComputePipeline| {
            cp.set_pipeline(pipe);
            cp.set_bind_group(0, &self.args_bind, &[]);
            cp.dispatch_workgroups(1, 1, 1);
        };
        let world = |cp: &mut wgpu::ComputePass<'_>, pipe: &wgpu::ComputePipeline| {
            cp.set_pipeline(pipe);
            cp.set_bind_group(0, &passes.world_bind, &[]);
            cp.set_bind_group(1, &self.gather_binds[parity], &[]);
            if passes.gi.quality > 0 {
                cp.set_bind_group(2, &passes.gi.bind, &[]);
            }
        };
        let (g, bricks) = self.groups;
        args(&mut cp, &c.begin);
        world(&mut cp, &c.tile_far);
        cp.dispatch_workgroups(self.tiles[0], self.tiles[1], 1);
        world(&mut cp, &c.cull);
        cp.dispatch_workgroups(g, g, g);
        args(&mut cp, &c.size_cull);
        world(&mut cp, &c.cull_bricks);
        cp.dispatch_workgroups_indirect(&self.args, 48);
        args(&mut cp, &c.size_gather);
        world(&mut cp, &c.gather);
        cp.dispatch_workgroups_indirect(&self.args, 0);
        if bricks > 0 {
            world(&mut cp, &c.gather_objects);
            cp.dispatch_workgroups(bricks, 1, 1);
        }
        args(&mut cp, &c.size_rest);
        let light = c.light_through.as_ref().filter(|_| passes.see_through()).unwrap_or(&c.light);
        world(&mut cp, light);
        cp.dispatch_workgroups_indirect(&self.args, 32);
        drop(cp);
        self.found.copy(enc, &self.ctl);
    }

    /// Whether `draw` has anything to do: scenes without strands near the
    /// camera pay only for looking.
    pub fn draws(&self) -> bool {
        !self.idle
    }

    /// Call after `queue.submit`.
    pub fn after_submit(&mut self) {
        self.found.after_submit();
    }

    /// Draw them into the shaded picture (just before temporal).
    pub fn draw(&self, enc: &mut wgpu::CommandEncoder, passes: &WorldPasses, parity: usize, size: (u32, u32)) {
        let im = &passes.images;
        let attach = |view, load| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("strands draw"),
            color_attachments: &[
                attach(&im.colour.view, wgpu::LoadOp::Load),
                attach(&im.strand_depth[parity].view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: self.depth.as_ref().expect("made by fit"),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // Dynamic resolution renders into the top-left part.
        rp.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
        rp.set_scissor_rect(0, 0, size.0, size.1);
        rp.set_bind_group(0, &passes.world_bind, &[]);
        rp.set_pipeline(&self.seed);
        rp.set_bind_group(1, &self.seed_binds[parity], &[]);
        rp.draw(0..3, 0..1);
        rp.set_pipeline(&self.draw);
        rp.set_bind_group(1, &self.draw_bind, &[]);
        rp.draw_indirect(&self.args, 16);
    }

    /// Bricks, tufts and strands the last frame found, and how much its
    /// density was cut to fit (1 = not at all). Waits for the GPU.
    pub fn read_counts(&self, ctx: &GpuContext) -> StrandCounts {
        let w = crate::calibration::read_buffer_u32(ctx, &self.ctl, 4);
        StrandCounts {
            bricks: w[0],
            tufts: w[1],
            strands: w[2],
            scale: f32::from_bits(w[3]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StrandCounts {
    pub bricks: u32,
    pub tufts: u32,
    pub strands: u32,
    pub scale: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(c: Vec3, half: Vec3) -> Placed {
        Placed {
            model: 1,
            level: 0,
            lo: c - half,
            hi: c + half,
        }
    }

    #[test]
    fn one_figure_is_one_pusher() {
        let parts = [
            placed(Vec3::new(3.0, -1.5, 0.1), Vec3::new(0.1, 0.3, 0.1)),
            placed(Vec3::new(3.0, -1.5, -0.1), Vec3::new(0.1, 0.3, 0.1)),
            placed(Vec3::new(3.0, -0.9, 0.0), Vec3::new(0.15, 0.3, 0.25)),
            // A house and a spark push nothing; a far body is out of range.
            placed(Vec3::new(6.0, 0.0, 0.0), Vec3::splat(4.0)),
            placed(Vec3::new(2.0, 0.0, 0.0), Vec3::splat(0.03)),
            placed(Vec3::new(90.0, 0.0, 0.0), Vec3::splat(0.5)),
        ];
        let p = pushers(&parts, 24.0);
        assert_eq!(p.len(), 1);
        assert!((p[0][0] - 3.0).abs() < 0.1 && p[0][1] < -1.3, "{p:?}");
        assert!(p[0][3] > 0.2 && p[0][3] < 0.6);
    }

    #[test]
    fn params_match_the_shader() {
        assert_eq!(std::mem::offset_of!(Params, push), 80);
        assert_eq!(std::mem::offset_of!(Params, grid), 48);
        assert_eq!(std::mem::size_of::<Params>(), 80 + 16 * MAX_PUSHERS);
    }

    #[test]
    fn gusts_have_no_seam() {
        let g = gust(Vec2::from_angle(0.7), 1.2, 31.0);
        let cycles = g[0] * WIND_PERIOD / std::f32::consts::TAU;
        assert!((cycles - cycles.round()).abs() < 1e-3);
    }
}
