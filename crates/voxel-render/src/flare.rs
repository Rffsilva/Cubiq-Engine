//! Drawn visual effects (voxel-flare) over the finished picture: the shapes
//! into a layer of their own at the output's resolution, then everything
//! that happens to the whole picture, in one last pass.
//!
//! Effects come after the temporal pass and the tonemapping, so their
//! colours are exactly those written and their edges neither smear nor
//! ghost. The world's hit distances hide them behind what stands in front.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use voxel_flare::{Frame, Quad, View};

use crate::gpu::GpuContext;
use crate::shaders;

/// Colour and opacity of the effects, premultiplied, brighter than 1 where
/// light adds up.
const LAYER: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// How far the picture behind is bent, shares of the picture.
const PUSH: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// Shapes may cost at most this much a frame: 1 is a plain shape over a
/// whole picture of 2560 x 1440, a bit over half a millisecond on an M1 by
/// count of operations. Beyond it the farthest are left out: a camera in
/// the middle of a cloud must not cost the frame.
pub const MOST_WORK: f32 = 12.0;

/// The coarsest lifelike effects are drawn to stay within
/// [`FlarePass::lifelike_work`]: a share of the picture's breadth. Smoke,
/// fog and fire up close have no fine edges to lose.
const COARSEST: f32 = 0.3;

/// What a pixel of a shape costs next to a plain one, by its number of
/// noise lookups.
fn work(q: &Quad) -> f32 {
    use voxel_flare::Shape as S;
    let shape = q.shape;
    if lifelike(q) {
        return match shape {
            x if x == S::Smoke as u32 && q.soft > 0.6 => 2.0,
            x if x == S::Curtain as u32 => 7.0,
            x if x == S::Crust as u32 => 6.0,
            x if x == S::Smoke as u32 || x == S::Bolt as u32 => 5.0,
            x if x == S::Flame as u32 || x == S::Disc as u32 || x == S::Pool as u32 || x == S::Spray as u32 => 4.0,
            x if x == S::Orb as u32 || x == S::Shard as u32 => 3.0,
            x if x == S::Glow as u32 => 0.4,
            _ => 1.5,
        };
    }
    match shape {
        x if x == S::Smoke as u32 || x == S::Flame as u32 => 2.0,
        x if x == S::Star as u32 || x == S::Crack as u32 || x == S::Bolt as u32 => 1.5,
        x if x == S::Glow as u32 => 0.4,
        _ => 1.0,
    }
}

/// Drawn as a camera would see it (`has_real` in flare_real.wgsl).
fn lifelike(q: &Quad) -> bool {
    use voxel_flare::Shape as S;
    let drawn = [S::Slash, S::Trail, S::Crack, S::Lines].iter().any(|s| *s as u32 == q.shape);
    q.shape >= S::Spray as u32 || (q.flags & voxel_flare::REAL != 0 && !drawn)
}

/// How the eye looks, for flare_draw.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Look {
    forward: [f32; 3],
    depth_w: f32,
    right: [f32; 3],
    depth_h: f32,
    up: [f32; 3],
    /// Share of the picture's breadth the effects are drawn at.
    coarse: f32,
    jitter: [f32; 2],
    size: [f32; 2],
}

impl Look {
    /// `basis`: as `scaled_basis_rolled` returns it. `depth`: the part of
    /// the depth picture in use; `jitter`: where in its pixels its rays ran.
    pub fn new(basis: (Vec3, Vec3, Vec3), depth: (u32, u32), jitter: [f32; 2]) -> Self {
        Self {
            forward: basis.0.into(),
            depth_w: depth.0 as f32,
            right: basis.1.into(),
            depth_h: depth.1 as f32,
            up: basis.2.into(),
            coarse: 1.0,
            jitter,
            size: [1.0; 2],
        }
    }

    /// Where a corner lies in the picture (-1 to 1), and how far ahead.
    fn project(&self, p: Vec3) -> (f32, f32, f32) {
        let (f, r, u) = (Vec3::from(self.forward), Vec3::from(self.right), Vec3::from(self.up));
        let z = p.dot(f);
        let w = z.max(0.05);
        (p.dot(r) / r.length_squared() / w, p.dot(u) / u.length_squared() / w, z)
    }

    /// The share of the picture a shape's bounds cover (0: out of sight).
    fn cover(&self, q: &Quad) -> f32 {
        let mut lo = [f32::MAX; 2];
        let mut hi = [f32::MIN; 2];
        let mut behind = 0;
        for c in &q.corner {
            let (x, y, z) = self.project(Vec3::new(c[0], c[1], c[2]));
            if z < 0.05 {
                behind += 1;
            }
            for (i, v) in [x, y].into_iter().enumerate() {
                lo[i] = lo[i].min(v);
                hi[i] = hi[i].max(v);
            }
        }
        match behind {
            4 => 0.0,
            0 => {
                let side = |i: usize| (hi[i].min(1.0) - lo[i].max(-1.0)).max(0.0) * 0.5;
                // A sliver seen edge-on has no area but may show a line.
                if lo[0] > 1.0 || lo[1] > 1.0 || hi[0] < -1.0 || hi[1] < -1.0 {
                    0.0
                } else {
                    (side(0) * side(1)).max(1.0e-7)
                }
            }
            _ => 1.0,
        }
    }

    /// How coarse to draw so that lifelike shapes fit into the work of a frame.
    fn coarseness(&self, quads: &[Quad], most: f32) -> f32 {
        let big = self.size[0] * self.size[1] / 3_686_400.0;
        let (mut all, mut real) = (0.0, 0.0);
        for q in quads.iter().filter(|q| q.eaten < 1.0) {
            let w = self.cover(q) * work(q) * big;
            all += w;
            real += if lifelike(q) { w } else { 0.0 };
        }
        // Drawings keep their sharp edges, whatever it takes.
        if real < all * 0.5 {
            return 1.0;
        }
        // By degrees, so that nothing jumps when a cloud comes nearer.
        (most / all.max(1.0e-6)).sqrt().clamp(COARSEST, 1.0)
    }

    /// The shapes worth drawing, in order, and whether any bends the picture.
    fn pick(&self, quads: &[Quad], most: f32) -> (Vec<Quad>, bool) {
        // This picture next to 2560 x 1440.
        let big = self.size[0] * self.size[1] / 3_686_400.0 * self.coarse * self.coarse;
        let mut left = most;
        let mut bends = false;
        let mut out: Vec<Quad> = Vec::with_capacity(quads.len());
        for q in quads.iter().rev() {
            let gone = (q.eaten >= 1.0 && q.warp <= 0.0) || q.corner.iter().all(|c| c[3] <= 0.0);
            if gone || q.corner.iter().flatten().any(|v| !v.is_finite()) {
                continue;
            }
            let cover = self.cover(q);
            let work = cover * work(q) * big;
            if cover <= 0.0 || work > left {
                continue;
            }
            left -= work;
            bends |= q.warp > 0.0;
            out.push(*q);
        }
        out.reverse();
        (out, bends)
    }
}

/// `voxel_flare::Screen` as flare_screen.wgsl reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ScreenGpu {
    flash: [f32; 4],
    ink: [f32; 4],
    paper: [f32; 4],
    lines: [f32; 4],
    size: [f32; 2],
    centre: [f32; 2],
    impact: f32,
    dim: f32,
    blur: f32,
    split: f32,
    hole: f32,
    lines_seed: f32,
    bends: f32,
    count: f32,
    bodies: [f32; 4],
    keep: f32,
    spare: f32,
    coarse: f32,
    _b: f32,
}

/// `voxel_flare::Painting` as flare_backdrop.wgsl reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct PaintGpu {
    core: [f32; 4],
    body: [f32; 4],
    edge: [f32; 4],
    size: [f32; 2],
    centre: [f32; 2],
    way: [f32; 2],
    eaten: f32,
    fade: f32,
    time: f32,
    seed: f32,
    points: f32,
    rough: f32,
    hole: f32,
    count: f32,
    _b: [f32; 2],
}

/// Most sticks of bodies the screen looks at.
const STICKS: usize = 160;

struct Targets {
    size: (u32, u32),
    picture: wgpu::TextureView,
    layer: wgpu::TextureView,
    push: wgpu::TextureView,
}

pub struct FlarePass {
    /// Shapes alone, and shapes that also bend the picture.
    draw: [wgpu::RenderPipeline; 2],
    draw_layout: wgpu::BindGroupLayout,
    screen: wgpu::RenderPipeline,
    screen_layout: wgpu::BindGroupLayout,
    backdrop: wgpu::RenderPipeline,
    backdrop_layout: wgpu::BindGroupLayout,
    paint: wgpu::Buffer,
    stay: wgpu::Buffer,
    look: wgpu::Buffer,
    screen_params: wgpu::Buffer,
    quads: wgpu::Buffer,
    sticks: wgpu::Buffer,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    /// Lifelike shapes are drawn coarser rather than cost more than this,
    /// counted as [`MOST_WORK`] is (`Settings::effects_work`).
    pub lifelike_work: f32,
    /// Made when the first effect shows.
    targets: Option<Targets>,
}

/// One frame's effects, ready to draw.
pub struct Shown<'a> {
    pass: &'a FlarePass,
    targets: &'a Targets,
    draw_bind: wgpu::BindGroup,
    screen_bind: wgpu::BindGroup,
    backdrop_bind: Option<wgpu::BindGroup>,
    count: u32,
    bends: bool,
    /// Pixels the effects are drawn at.
    size: [f32; 2],
}

fn uniform(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn quad_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("flare quads"),
        size: (count.max(1) * std::mem::size_of::<Quad>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn image(device: &wgpu::Device, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Fills a texture of four bytes a pixel.
fn write(ctx: &GpuContext, texture: &wgpu::Texture, data: &[u8]) {
    ctx.queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
}

fn onto(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })
}

impl FlarePass {
    /// `format`: of the picture effects are laid over and written to.
    pub fn new(ctx: &GpuContext, format: wgpu::TextureFormat) -> Self {
        let device = &ctx.device;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = |filterable| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flare draw"),
            entries: &[
                entry(0, both, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, both, buffer(wgpu::BufferBindingType::Storage { read_only: true })),
                entry(2, fragment, texture(false)),
            ],
        });
        let screen_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flare screen"),
            entries: &[
                entry(0, both, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, both, texture(true)),
                entry(2, fragment, texture(true)),
                entry(3, fragment, texture(true)),
                entry(4, both, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(5, fragment, texture(false)),
                entry(6, fragment, buffer(wgpu::BufferBindingType::Uniform)),
                entry(7, fragment, buffer(wgpu::BufferBindingType::Storage { read_only: true })),
            ],
        });
        let backdrop_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flare backdrop"),
            entries: &[
                entry(0, fragment, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, fragment, buffer(wgpu::BufferBindingType::Uniform)),
                entry(2, fragment, buffer(wgpu::BufferBindingType::Storage { read_only: true })),
                entry(3, fragment, texture(false)),
            ],
        });
        let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let target = |format, blend| {
            Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let pipeline =
            |label, layout: &wgpu::BindGroupLayout, module: &wgpu::ShaderModule, entry, targets: &[Option<wgpu::ColorTargetState>]| {
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(label),
                    bind_group_layouts: &[Some(layout)],
                    immediate_size: 0,
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some("vs_main"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let shapes = shaders::module(device, "flare draw", &shaders::flare_draw());
        let whole = shaders::module(device, "flare screen", &shaders::flare_screen());
        let painted = shaders::module(device, "flare backdrop", &shaders::flare_backdrop());
        let sticks = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (STICKS * std::mem::size_of::<voxel_flare::Stick>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let push = Some(wgpu::BlendState { color: add, alpha: add });
        Self {
            draw: [
                pipeline("flare draw", &draw_layout, &shapes, "fs_main", &[target(LAYER, Some(over))]),
                pipeline(
                    "flare draw and bend",
                    &draw_layout,
                    &shapes,
                    "fs_warp",
                    &[target(LAYER, Some(over)), target(PUSH, push)],
                ),
            ],
            screen: pipeline("flare screen", &screen_layout, &whole, "fs_main", &[target(format, None)]),
            backdrop: pipeline(
                "flare backdrop",
                &backdrop_layout,
                &painted,
                "fs_main",
                &[target(format, Some(over))],
            ),
            draw_layout,
            screen_layout,
            backdrop_layout,
            paint: uniform(device, "flare backdrop", std::mem::size_of::<PaintGpu>()),
            stay: sticks("flare who stays"),
            look: uniform(device, "flare look", std::mem::size_of::<Look>()),
            screen_params: uniform(device, "flare screen", std::mem::size_of::<ScreenGpu>()),
            quads: quad_buffer(device, 256),
            sticks: sticks("flare sticks"),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("flare picture"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            format,
            lifelike_work: MOST_WORK,
            targets: None,
        }
    }

    /// Upload one frame's effects for a picture of `output` pixels. `depth`:
    /// hit distances in metres along each pixel's ray, as `look` says.
    pub fn prepare(&mut self, ctx: &GpuContext, frame: &Frame, look: Look, output: (u32, u32), depth: &wgpu::TextureView) -> Shown<'_> {
        let device = &ctx.device;
        let mut look = Look {
            size: [output.0 as f32, output.1 as f32],
            ..look
        };
        look.coarse = look.coarseness(&frame.quads, self.lifelike_work);
        if self.targets.as_ref().is_none_or(|t| t.size != output) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            let view = |label, format, usage| image(device, label, output, format, usage).create_view(&Default::default());
            self.targets = Some(Targets {
                size: output,
                picture: view("flare picture", self.format, usage | wgpu::TextureUsages::COPY_DST),
                layer: view("flare layer", LAYER, usage),
                push: view("flare push", PUSH, usage),
            });
        }
        let (quads, bends) = look.pick(&frame.quads, self.lifelike_work.max(MOST_WORK));
        let bytes: &[u8] = bytemuck::cast_slice(&quads);
        if self.quads.size() < bytes.len() as u64 {
            self.quads = quad_buffer(device, quads.len().next_power_of_two());
        }
        ctx.queue.write_buffer(&self.quads, 0, bytes);
        ctx.queue.write_buffer(&self.look, 0, bytemuck::bytes_of(&look));
        let s = &frame.screen;
        let wanted = (s.impact > 0.0 && s.bodies[3] > 0.0) || (s.dim > 0.0 && s.spare > 0.0);
        let sticks = if wanted {
            &frame.bodies[..frame.bodies.len().min(STICKS)]
        } else {
            &[]
        };
        ctx.queue.write_buffer(&self.sticks, 0, bytemuck::cast_slice(sticks));
        let four = |c: [f32; 3], a| [c[0], c[1], c[2], a];
        let screen = ScreenGpu {
            flash: s.flash,
            ink: four(s.ink, 1.0),
            paper: four(s.paper, s.cut),
            lines: s.lines,
            size: look.size,
            centre: s.centre,
            impact: s.impact.clamp(0.0, 1.0),
            dim: s.dim.clamp(0.0, 1.0),
            blur: s.blur.clamp(0.0, 1.0),
            split: s.split.clamp(0.0, 0.5),
            hole: s.hole,
            lines_seed: s.lines_seed,
            bends: bends as u32 as f32,
            count: sticks.len() as f32,
            bodies: s.bodies,
            keep: s.keep.clamp(0.0, 1.0),
            spare: s.spare.clamp(0.0, 1.0),
            coarse: look.coarse,
            _b: 0.0,
        };
        ctx.queue.write_buffer(&self.screen_params, 0, bytemuck::bytes_of(&screen));
        if let Some(p) = &s.backdrop {
            let stay = &frame.stay[..frame.stay.len().min(STICKS)];
            ctx.queue.write_buffer(&self.stay, 0, bytemuck::cast_slice(stay));
            let paint = PaintGpu {
                core: four(p.core, p.kind as f32),
                body: four(p.body, p.full as u32 as f32),
                edge: four(p.edge, p.reach),
                size: look.size,
                centre: p.centre,
                way: p.way,
                eaten: p.eaten,
                fade: p.fade.clamp(0.0, 1.0),
                time: p.time,
                seed: p.seed,
                points: p.points,
                rough: p.rough,
                hole: p.hole,
                count: stay.len() as f32,
                _b: [0.0; 2],
            };
            ctx.queue.write_buffer(&self.paint, 0, bytemuck::bytes_of(&paint));
        }
        let this = &*self;
        let targets = this.targets.as_ref().expect("made above");
        let view = wgpu::BindingResource::TextureView;
        let bind = |label, layout, resources: Vec<wgpu::BindingResource<'_>>| {
            let entries: Vec<_> = resources
                .into_iter()
                .enumerate()
                .map(|(i, resource)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &entries,
            })
        };
        Shown {
            draw_bind: bind(
                "flare draw",
                &this.draw_layout,
                vec![this.look.as_entire_binding(), this.quads.as_entire_binding(), view(depth)],
            ),
            screen_bind: bind(
                "flare screen",
                &this.screen_layout,
                vec![
                    this.screen_params.as_entire_binding(),
                    view(&targets.picture),
                    view(&targets.layer),
                    view(&targets.push),
                    wgpu::BindingResource::Sampler(&this.sampler),
                    view(depth),
                    this.look.as_entire_binding(),
                    this.sticks.as_entire_binding(),
                ],
            ),
            backdrop_bind: s.backdrop.map(|_| {
                bind(
                    "flare backdrop",
                    &this.backdrop_layout,
                    vec![
                        this.paint.as_entire_binding(),
                        this.look.as_entire_binding(),
                        this.stay.as_entire_binding(),
                        view(depth),
                    ],
                )
            }),
            pass: this,
            targets,
            count: quads.len() as u32,
            bends,
            size: look.size.map(|s| (s * look.coarse).round()),
        }
    }
}

impl Shown<'_> {
    /// Where the picture without effects must be drawn first.
    pub fn picture(&self) -> &wgpu::TextureView {
        &self.targets.picture
    }

    /// Another picture (as many RGBA8 pixels) in place of the world's own,
    /// put there before anything of this frame is drawn: then leave
    /// [`Shown::picture`] alone.
    pub fn lay(&self, ctx: &GpuContext, rgba: &[u8]) {
        write(ctx, self.targets.picture.texture(), rgba);
    }

    /// Draw the effects and write the finished picture into `target`.
    pub fn encode(&self, enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        if let Some(bind) = &self.backdrop_bind {
            // Into the world's own picture, so that all the rest is laid
            // over it as over the world.
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("flare backdrop"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.picture,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pass.backdrop);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
        let layer = onto(&self.targets.layer);
        let with_push = [layer.clone(), onto(&self.targets.push)];
        let passes: [(&str, &[_]); 2] = [
            ("flare draw", if self.bends { &with_push } else { &with_push[..1] }),
            ("flare screen", &[onto(target)]),
        ];
        for (i, (label, attachments)) in passes.into_iter().enumerate() {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: attachments,
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if i == 0 {
                pass.set_pipeline(&self.pass.draw[self.bends as usize]);
                pass.set_bind_group(0, &self.draw_bind, &[]);
                // A corner of the layer; the screen pass spreads it out again.
                pass.set_viewport(0.0, 0.0, self.size[0], self.size[1], 0.0, 1.0);
                pass.draw(0..6, 0..self.count);
            } else {
                pass.set_pipeline(&self.pass.screen);
                pass.set_bind_group(0, &self.screen_bind, &[]);
                pass.draw(0..3, 0..1);
            }
        }
    }
}

/// What stands behind the effects in a [`picture`].
#[derive(Clone, Copy, Debug)]
pub enum Backdrop<'a> {
    /// One colour, linear.
    Plain([f32; 3]),
    /// An evening sky over a floor of one-metre squares at this height
    /// (world metres). The floor hides what is under it.
    Floor(f64),
    /// RGBA8 (sRGB) pixels, as many as the picture has.
    Image(&'a [u8]),
    /// The same with how far each pixel's surface is from the eye, metres
    /// (1e9: sky), so that it hides effects.
    Scene(&'a [u8], &'a [f32]),
}

/// Draws effects alone, without a world: RGBA8 (sRGB) pixels, rows from the
/// top. For quick previews; sorts nothing, so call `Frame::finish` first.
/// `frame.quads` are measured from `view.eye`, as `voxel_flare::play` makes them.
/// `view.aspect` is ignored: the picture's own size counts.
pub fn picture(ctx: &GpuContext, frame: &Frame, view: &View, size: (u32, u32), backdrop: Backdrop<'_>) -> Vec<u8> {
    FlarePass::new(ctx, wgpu::TextureFormat::Rgba8UnormSrgb).picture(ctx, frame, view, size, backdrop)
}

fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0 + 0.5) as u8
}

impl FlarePass {
    /// As the free function [`picture`], for many pictures in a row (making
    /// the pass takes longer than drawing). The pass's format must be
    /// `Rgba8UnormSrgb`.
    pub fn picture(&mut self, ctx: &GpuContext, frame: &Frame, view: &View, size: (u32, u32), backdrop: Backdrop<'_>) -> Vec<u8> {
        assert_eq!(self.format, wgpu::TextureFormat::Rgba8UnormSrgb);
        let half = (view.hfov * 0.5).tan();
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let basis = (view.forward, view.right * half, view.up * half / aspect);
        let count = (size.0 * size.1) as usize;
        let mut depth = vec![1.0e9f32; count];
        let mut pixels = vec![255u8; count * 4];
        let mut put = |i: usize, c: [f32; 3]| {
            for k in 0..3 {
                pixels[i * 4 + k] = to_srgb(c[k]);
            }
        };
        match backdrop {
            Backdrop::Plain(c) => (0..count).for_each(|i| put(i, c)),
            Backdrop::Image(rgba) => {
                assert_eq!(rgba.len(), pixels.len(), "the backdrop has as many pixels as the picture");
                pixels.copy_from_slice(rgba);
            }
            Backdrop::Scene(rgba, far) => {
                assert_eq!(
                    (rgba.len(), far.len()),
                    (pixels.len(), count),
                    "one colour and distance for each pixel"
                );
                pixels.copy_from_slice(rgba);
                depth.copy_from_slice(far);
            }
            Backdrop::Floor(y) => {
                let drop = (view.eye.y - y) as f32;
                for (i, depth) in depth.iter_mut().enumerate() {
                    let px = ((i % size.0 as usize) as f32 + 0.5, (i / size.0 as usize) as f32 + 0.5);
                    let d = crate::renderer::pixel_dir(basis, px, size);
                    let up = d.y.max(0.0);
                    let mut c = Vec3::new(0.34, 0.25, 0.27).lerp(Vec3::new(0.045, 0.06, 0.16), (up * 2.2).min(1.0));
                    let t = -drop / d.y;
                    if t > 0.0 && t < 400.0 {
                        *depth = t;
                        let (x, z) = (view.eye.x + (d.x * t) as f64, view.eye.z + (d.z * t) as f64);
                        let odd = (x.floor() + z.floor()).rem_euclid(2.0) as f32;
                        // Squares blur into one tone where they get tiny.
                        let near = (1.0 - t / 40.0).clamp(0.0, 1.0);
                        let tone = 0.1 + 0.035 * (odd - 0.5) * near;
                        c = Vec3::new(tone * 0.95, tone * 0.95, tone).lerp(c, (t / 90.0).min(1.0));
                    }
                    put(i, c.into());
                }
            }
        }
        let depth_image = image(
            &ctx.device,
            "flare preview depth",
            size,
            wgpu::TextureFormat::R32Float,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let out = image(
            &ctx.device,
            "flare preview",
            size,
            self.format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        write(ctx, &depth_image, bytemuck::cast_slice(&depth));
        let depth_view = depth_image.create_view(&Default::default());
        let shown = self.prepare(ctx, frame, Look::new(basis, size, [0.0; 2]), size, &depth_view);
        shown.lay(ctx, &pixels);
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        shown.encode(&mut enc, &out.create_view(&Default::default()));
        ctx.queue.submit([enc.finish()]);
        crate::renderer::read_texture_rgba8(ctx, &out, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Look {
        Look {
            size: [2560.0, 1440.0],
            ..Look::new((Vec3::NEG_Z, Vec3::X, Vec3::Y), (64, 64), [0.0; 2])
        }
    }

    fn at(x: f32, z: f32, size: f32) -> Quad {
        let c = |sx: f32, sy: f32| [x + sx * size, sy * size, z, 1.0];
        Quad {
            corner: [c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)],
            depth: -z,
            shape: voxel_flare::Shape::Disc as u32,
            ..Default::default()
        }
    }

    #[test]
    fn layouts_match_wgsl() {
        assert_eq!(std::mem::size_of::<Look>(), 64);
        assert_eq!(std::mem::size_of::<ScreenGpu>(), 144);
        assert_eq!(std::mem::size_of::<PaintGpu>(), 112);
        assert_eq!(std::mem::size_of::<Quad>(), 208);
    }

    #[test]
    fn unseen_shapes_are_left_out() {
        let l = look();
        let mut gone = at(0.0, -5.0, 1.0);
        gone.eaten = 1.0;
        let quads = [at(0.0, -5.0, 1.0), at(0.0, 5.0, 1.0), at(50.0, -5.0, 1.0), gone];
        assert_eq!(l.pick(&quads, MOST_WORK).0, vec![quads[0]]);
    }

    #[test]
    fn the_nearest_stay_when_too_much_covers_the_picture() {
        let l = look();
        let quads: Vec<Quad> = (0..40).map(|i| at(0.0, -40.0 + i as f32 * 0.5, 50.0)).collect();
        let (kept, bends) = l.pick(&quads, MOST_WORK);
        assert_eq!(kept.len(), MOST_WORK as usize);
        assert_eq!(kept.last(), quads.last());
        assert!(!bends);
    }

    #[test]
    fn much_smoke_is_drawn_coarser_and_drawings_never_are() {
        let l = look();
        let smoke = |n: usize, flags| {
            let puff = |i: usize| Quad {
                shape: voxel_flare::Shape::Smoke as u32,
                flags,
                ..at(0.0, -40.0 + i as f32 * 0.5, 50.0)
            };
            (0..n).map(puff).collect::<Vec<Quad>>()
        };
        assert_eq!(l.coarseness(&smoke(2, voxel_flare::REAL), 12.0), 1.0);
        assert_eq!(l.coarseness(&smoke(8, voxel_flare::REAL), 10.0), 0.5);
        assert_eq!(l.coarseness(&smoke(8, 0), 4.0), 1.0);
        assert_eq!(l.coarseness(&smoke(80, voxel_flare::REAL), 4.0), COARSEST);
        let c = Look { coarse: 0.5, ..l };
        assert_eq!(c.pick(&smoke(8, voxel_flare::REAL), MOST_WORK).0.len(), 8);
    }
}
