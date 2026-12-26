//! Smooth things: triangle meshes that bend with joints (people, clothes,
//! hair), drawn into the same picture as the voxel world. They are lit by
//! the same sun and sky, and cast and catch the same shadows.
//!
//! The world is still found by rays. After it has been shaded, the meshes
//! are drawn over it where they are nearer: `smooth_draw.wgsl` writes what
//! is seen (colour, normal, distance), `smooth_light.wgsl` lights it. A
//! picture without smooth things runs none of this.
//!
//! Each figure is drawn once more from the sun into its own square of a
//! shadow picture; the world's shadow pass looks figures up there. The
//! rods (round-ended, one or more a bone) are the simple body used where
//! the exact shape does not matter: light that a body keeps from itself
//! and from the ground near it.

use std::collections::HashMap;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::gpu::GpuContext;
use crate::shaders;

/// Side of the shadow picture, texels.
pub const SHADOW_SIDE: u32 = 2048;
/// Figures beyond this many are not drawn (farthest first).
pub const MAX_FIGURES: usize = 256;
/// Squares of the shadow picture; farther figures cast no exact shadow.
const MAX_TILES: usize = 64;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const G_COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub(crate) const G_NORMAL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const G_EXTRA: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const G_DISTANCE: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

pub use voxel_core::smooth::*;

struct PartGpu {
    levels: [Range<u32>; 4],
    bind: wgpu::BindGroup,
    cut: bool,
    glass: bool,
    two_sided: bool,
}

struct MeshGpu {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    parts: Vec<PartGpu>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LookUniform {
    colour: [f32; 3],
    rough: f32,
    metal: f32,
    surface: u32,
    relief_repeat: f32,
    relief_depth: f32,
    cut: u32,
    has_relief: u32,
    glow: f32,
    glass: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    forward: [f32; 3],
    width: f32,
    right: [f32; 3],
    height: f32,
    up: [f32; 3],
    frame: u32,
    jitter: [f32; 2],
    through: f32,
    pad: f32,
}

/// A figure on the GPU (`struct Figure` in smooth_people.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct FigureGpu {
    /// Rows: from metres round the camera to the figure's square (0 to 1)
    /// and depth (0 near the sun to 1).
    to_x: [f32; 4],
    to_y: [f32; 4],
    to_z: [f32; 4],
    ball: [f32; 4],
    /// Corner and side of its square in the shadow picture (0 to 1), one
    /// texel in metres, how deep the square reaches in metres. Side 0: no
    /// square.
    tile: [f32; 4],
    rods: [u32; 2],
    joints: u32,
    probe: u32,
}

/// How finely to draw a figure that looks `tall` pixels high. The finest
/// level has more triangles than such a figure has pixels until it about
/// fills the picture. The third one tears loose hems: only for small ones.
fn level_for(tall: f32) -> usize {
    [700.0, 170.0, 60.0].iter().take_while(|least| tall <= **least).count()
}

/// Whether a ball round `c` (from the camera) reaches into the picture.
/// `basis`: forward, and right and up as long as half the picture at 1 m.
fn in_view(c: Vec3, r: f32, (forward, right, up): (Vec3, Vec3, Vec3)) -> bool {
    let z = c.dot(forward);
    // A little more than the picture: its rays shift inside a pixel.
    let inside = |side: Vec3| {
        let half = side.length() * 1.01;
        c.dot(side.normalize_or_zero()).abs() <= z * half + r * (1.0 + half * half).sqrt()
    };
    z > -r && inside(right) && inside(up)
}

/// Figures ahead of the array in the people buffer: count, 3 spare.
const HEAD: usize = 16;

pub(crate) struct Targets {
    pub colour: wgpu::TextureView,
    pub normal: wgpu::TextureView,
    pub extra: wgpu::TextureView,
    pub distance: wgpu::TextureView,
    /// Distances of the layer of glass drawn last.
    peel: wgpu::TextureView,
    /// Lit figures behind water and glass, for the clear pass; one pixel
    /// when there is no such pass.
    pub behind: wgpu::TextureView,
    depth: wgpu::TextureView,
    size: (u32, u32),
}

struct Draw {
    figure: u32,
    mesh: u64,
    part: usize,
    level: usize,
}

pub struct SmoothGpu {
    meshes: HashMap<u64, MeshGpu>,
    pictures: HashMap<u64, wgpu::TextureView>,
    white: wgpu::TextureView,
    figures: Vec<SmoothFigure>,
    joints: wgpu::Buffer,
    pub(crate) people: wgpu::Buffer,
    pub(crate) rods: wgpu::Buffer,
    /// Light round about each figure, kept from frame to frame.
    pub(crate) probes: wgpu::Buffer,
    /// Who has which probes: the first mesh and the last place.
    homes: Vec<Option<(u64, DVec3)>>,
    /// Figures of the last frame.
    pub(crate) drawn: u32,
    view: wgpu::Buffer,
    pub(crate) shadow: wgpu::TextureView,
    look_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_bind: wgpu::BindGroup,
    /// By cut and two-sided.
    draw: [wgpu::RenderPipeline; 4],
    cast: [wgpu::RenderPipeline; 2],
    /// Glass, by nearest and two-sided.
    clear: [wgpu::RenderPipeline; 4],
    sampler: wgpu::Sampler,
    targets: Option<Targets>,
    list: Vec<Draw>,
    /// Those of glass, drawn once more over all that is solid.
    glass_list: Vec<Draw>,
    /// The same for the shadow picture.
    shadow_list: Vec<Draw>,
    /// Triangles drawn in the last frame, shadows not counted.
    pub triangles: u64,
    /// Times 64 rays for the light round each figure, each frame.
    pub sky_rays: u32,
}

fn view_of(ctx: &GpuContext, label: &str, size: (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::TextureView {
    ctx.device
        .create_texture(&wgpu::TextureDescriptor {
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
        .create_view(&Default::default())
}

fn buffer(ctx: &GpuContext, label: &str, bytes: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

fn buf(kind: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: kind,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn tex(filterable: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

const JOINT_ROWS: usize = 3;

impl SmoothGpu {
    pub fn new(ctx: &GpuContext) -> Self {
        use wgpu::{BufferBindingType as B, BufferUsages as U, ShaderStages as S};
        let d = &ctx.device;
        let read = buf(B::Storage { read_only: true });
        let look_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smooth look"),
            entries: &[
                entry(0, S::FRAGMENT, buf(B::Uniform)),
                entry(1, S::FRAGMENT, tex(true)),
                entry(2, S::FRAGMENT, tex(true)),
                entry(3, S::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let draw_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smooth draw"),
            entries: &[
                entry(0, S::VERTEX_FRAGMENT, buf(B::Uniform)),
                entry(1, S::VERTEX, read),
                entry(2, S::VERTEX, read),
                entry(3, S::FRAGMENT, tex(false)),
                entry(4, S::FRAGMENT, tex(false)),
            ],
        });
        let shadow_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smooth cast"),
            entries: &[
                entry(0, S::VERTEX_FRAGMENT, buf(B::Uniform)),
                entry(1, S::VERTEX, read),
                entry(2, S::VERTEX, read),
            ],
        });
        let vertex = Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SmoothVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2,
                4 => Uint8x4, 5 => Unorm8x4, 6 => Unorm8x4
            ],
        });
        let module = |name: &str, body: String| {
            d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(body.into()),
            })
        };
        let draw_module = module("smooth draw", shaders::smooth_draw());
        let cast_module = module("smooth cast", shaders::smooth_cast());
        let pipe = |label: &str,
                    (module, fs): (&wgpu::ShaderModule, &str),
                    layout: &wgpu::BindGroupLayout,
                    cut: bool,
                    two_sided: bool,
                    targets: &[Option<wgpu::ColorTargetState>],
                    compare: wgpu::CompareFunction| {
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout), Some(&look_layout)],
                immediate_size: 0,
            });
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: std::slice::from_ref(&vertex),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: (!two_sided).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: (cut || !targets.is_empty()).then_some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let g: [Option<wgpu::ColorTargetState>; 4] = [G_COLOUR, G_NORMAL, G_EXTRA, G_DISTANCE].map(|f| Some(f.into()));
        let draw = [(false, false), (false, true), (true, false), (true, true)].map(|(c, t)| {
            pipe(
                "smooth draw",
                (&draw_module, "fs"),
                &draw_layout,
                c,
                t,
                &g,
                wgpu::CompareFunction::Greater,
            )
        });
        let clear = [(false, false), (false, true), (true, false), (true, true)].map(|(near, t)| {
            pipe(
                "smooth glass",
                (&draw_module, "fs_glass"),
                &draw_layout,
                true,
                t,
                &g,
                if near {
                    wgpu::CompareFunction::Greater
                } else {
                    wgpu::CompareFunction::Less
                },
            )
        });
        // Both sides cast: clothes are open shells.
        let cast = [false, true].map(|c| {
            pipe(
                "smooth cast",
                (&cast_module, "fs"),
                &shadow_layout,
                c,
                true,
                &[],
                wgpu::CompareFunction::Less,
            )
        });
        let joints = buffer(ctx, "smooth joints", 48 * 64 * MAX_FIGURES, U::STORAGE);
        let people = buffer(
            ctx,
            "smooth people",
            HEAD + MAX_FIGURES * std::mem::size_of::<FigureGpu>(),
            U::STORAGE,
        );
        let rods = buffer(ctx, "smooth rods", 32 * 24 * MAX_FIGURES, U::STORAGE);
        let probes = buffer(ctx, "smooth probes", 16 * 18 * MAX_FIGURES, U::STORAGE);
        let view = buffer(ctx, "smooth view", std::mem::size_of::<ViewUniform>(), U::UNIFORM);
        let shadow = view_of(
            ctx,
            "smooth shadow",
            (SHADOW_SIDE, SHADOW_SIDE),
            DEPTH,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let shadow_bind = Self::cast_bind(ctx, &shadow_layout, &view, &joints, &people);
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("smooth"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let white = picture(ctx, (1, 1), &[255; 4], true);
        Self {
            meshes: HashMap::new(),
            pictures: HashMap::new(),
            white,
            figures: Vec::new(),
            joints,
            people,
            rods,
            probes,
            homes: vec![None; MAX_FIGURES],
            drawn: 0,
            view,
            shadow,
            look_layout,
            draw_layout,
            shadow_layout,
            shadow_bind,
            draw,
            cast,
            clear,
            sampler,
            targets: None,
            list: Vec::new(),
            glass_list: Vec::new(),
            shadow_list: Vec::new(),
            triangles: 0,
            sky_rays: 1,
        }
    }

    fn cast_bind(
        ctx: &GpuContext,
        layout: &wgpu::BindGroupLayout,
        view: &wgpu::Buffer,
        joints: &wgpu::Buffer,
        people: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("smooth cast"),
            layout,
            entries: &[view, joints, people]
                .into_iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>(),
        })
    }

    /// Upload a picture (RGBA, 8 bits, rows from the top) with its smaller
    /// copies. `colour`: sRGB; otherwise plain numbers.
    pub fn set_picture(&mut self, ctx: &GpuContext, id: u64, size: (u32, u32), rgba: &[u8], colour: bool) -> Result<(), String> {
        if rgba.len() != size.0 as usize * size.1 as usize * 4 || size.0 == 0 || size.1 == 0 {
            return Err("the picture's bytes do not match its size".into());
        }
        self.pictures.insert(id, picture(ctx, size, rgba, colour));
        Ok(())
    }

    pub fn has_picture(&self, id: u64) -> bool {
        self.pictures.contains_key(&id)
    }

    /// Upload a mesh under `id`, replacing one with that id. Its pictures
    /// must be there first.
    pub fn set_mesh(&mut self, ctx: &GpuContext, id: u64, m: &SmoothMesh) -> Result<(), String> {
        let n = m.vertices.len() as u32;
        if n == 0 || m.parts.iter().flat_map(|p| &p.levels).flatten().flatten().any(|i| *i >= n) {
            return Err("a smooth mesh needs corners, and triangles that use only those".into());
        }
        let d = &ctx.device;
        let vertices = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("smooth corners"),
            contents: bytemuck::cast_slice(&m.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut all: Vec<u32> = Vec::new();
        let mut parts = Vec::new();
        for p in &m.parts {
            let levels = [0, 1, 2, 3].map(|l| {
                let from = all.len() as u32;
                all.extend(p.levels[l].iter().flatten());
                from..all.len() as u32
            });
            let l = &p.look;
            let find = |id: Option<u64>| match id {
                Some(i) => self.pictures.get(&i).ok_or("a look names a picture that is not there"),
                None => Ok(&self.white),
            };
            let look = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("smooth look"),
                contents: bytemuck::bytes_of(&LookUniform {
                    colour: l.colour,
                    rough: l.rough,
                    metal: l.metal,
                    surface: l.surface as u32,
                    relief_repeat: l.relief_repeat,
                    relief_depth: l.relief_depth,
                    cut: (l.cut || l.glass > 0.0) as u32,
                    has_relief: l.relief.is_some() as u32,
                    glow: l.glow,
                    glass: l.glass,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            use wgpu::BindingResource as R;
            let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("smooth look"),
                layout: &self.look_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: look.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: R::TextureView(find(l.picture)?),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: R::TextureView(find(l.relief)?),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: R::Sampler(&self.sampler),
                    },
                ],
            });
            parts.push(PartGpu {
                levels,
                bind,
                cut: l.cut || l.glass > 0.0,
                glass: l.glass > 0.0,
                two_sided: l.two_sided,
            });
        }
        if all.is_empty() {
            return Err("a smooth mesh needs triangles".into());
        }
        let indices = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("smooth triangles"),
            contents: bytemuck::cast_slice(&all),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.meshes.insert(id, MeshGpu { vertices, indices, parts });
        Ok(())
    }

    pub fn has_mesh(&self, id: u64) -> bool {
        self.meshes.contains_key(&id)
    }

    pub fn remove_mesh(&mut self, id: u64) {
        self.meshes.remove(&id);
    }

    /// What to draw from now on.
    pub fn set_figures(&mut self, figures: Vec<SmoothFigure>) {
        self.figures = figures;
    }

    pub fn active(&self) -> bool {
        !self.figures.is_empty()
    }

    /// Where the figures nearest `camera` stand, for the soft shadow under
    /// their feet (`contacts` in light.wgsl): feet metres from the camera
    /// and how far round them it reaches.
    pub fn contacts(&self, camera: DVec3) -> ([[f32; 4]; crate::frame::MAX_CONTACTS], u32) {
        let mut list: Vec<(f64, [f32; 4])> = self
            .figures
            .iter()
            .map(|f| {
                let feet = f.place.translation;
                let size = f.place.matrix3.x_axis.length();
                let mid = f.place.transform_point3(f.ball.0.as_dvec3());
                let reach = f.ball.1 as f64 * size * 0.55;
                let at = DVec3::new(mid.x, feet.y, mid.z) - camera;
                (at.length_squared(), [at.x as f32, at.y as f32, at.z as f32, reach as f32])
            })
            .collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = [[0.0; 4]; crate::frame::MAX_CONTACTS];
        let n = list.len().min(out.len());
        for (o, (_, c)) in out.iter_mut().zip(list) {
            *o = c;
        }
        (out, n as u32)
    }

    pub(crate) fn targets(&self) -> Option<&Targets> {
        self.targets.as_ref()
    }

    /// Makes the pictures for `alloc` pixels; `through`: see-through
    /// materials are on. True if they are new.
    pub(crate) fn fit(&mut self, ctx: &GpuContext, alloc: (u32, u32), through: bool) -> bool {
        if self.targets.as_ref().is_some_and(|t| t.size == alloc) {
            return false;
        }
        let u = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        self.targets = Some(Targets {
            colour: view_of(ctx, "smooth colour", alloc, G_COLOUR, u),
            normal: view_of(ctx, "smooth normal", alloc, G_NORMAL, u),
            extra: view_of(ctx, "smooth extra", alloc, G_EXTRA, u),
            distance: view_of(ctx, "smooth distance", alloc, G_DISTANCE, u | wgpu::TextureUsages::COPY_SRC),
            peel: view_of(ctx, "smooth peel", alloc, G_DISTANCE, u | wgpu::TextureUsages::COPY_DST),
            behind: view_of(
                ctx,
                "smooth behind",
                if through { alloc } else { (1, 1) },
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            ),
            depth: view_of(ctx, "smooth depth", alloc, DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT),
            size: alloc,
        });
        true
    }

    /// Probes for each figure drawn: its own of the last frame, or free
    /// ones, marked as new.
    fn probes_for(&mut self, order: &[(f32, usize, Mat4)]) -> Vec<u32> {
        let mut taken = [false; MAX_FIGURES];
        let who: Vec<(u64, DVec3)> = order
            .iter()
            .map(|(_, i, _)| {
                let f = &self.figures[*i];
                (
                    f.meshes.first().copied().unwrap_or(0),
                    f.place.transform_point3(f.ball.0.as_dvec3()),
                )
            })
            .collect();
        let mut out: Vec<Option<u32>> = who
            .iter()
            .map(|(mesh, at)| {
                let near = |h: &Option<(u64, DVec3)>| h.filter(|h| h.0 == *mesh).map(|h| (h.1 - *at).length());
                let best = (0..MAX_FIGURES)
                    .filter(|k| !taken[*k])
                    .filter_map(|k| near(&self.homes[k]).map(|d| (d, k)))
                    .filter(|d| d.0 < 1.5)
                    .min_by(|a, b| a.0.total_cmp(&b.0))?;
                taken[best.1] = true;
                Some(best.1 as u32)
            })
            .collect();
        for o in out.iter_mut().filter(|o| o.is_none()) {
            let k = taken.iter().position(|t| !t).unwrap_or(0);
            taken[k] = true;
            *o = Some(k as u32 | 1 << 16);
        }
        let out: Vec<u32> = out.into_iter().flatten().collect();
        self.homes.fill(None);
        for (k, w) in out.iter().zip(who) {
            self.homes[(k & 0xffff) as usize] = Some(w);
        }
        out
    }

    /// Works out what is drawn this frame and uploads poses, shadow squares
    /// and rods. `through`: something see-through may be in view.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        ctx: &GpuContext,
        camera: DVec3,
        basis: (Vec3, Vec3, Vec3),
        sun: Vec3,
        size: (u32, u32),
        jitter: [f32; 2],
        frame: u32,
        through: bool,
    ) {
        let (forward, right, up) = basis;
        ctx.queue.write_buffer(
            &self.view,
            0,
            bytemuck::bytes_of(&ViewUniform {
                forward: forward.into(),
                width: size.0 as f32,
                right: right.into(),
                height: size.1 as f32,
                up: up.into(),
                frame,
                jitter,
                through: through as u32 as f32,
                pad: 0.0,
            }),
        );
        let mut order: Vec<(f32, usize, Mat4)> = self
            .figures
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let mut p = f.place;
                p.translation -= camera;
                let m = Mat4::from(p.as_affine3a());
                (m.transform_point3(f.ball.0).length(), i, m)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        order.truncate(MAX_FIGURES);
        let probe = self.probes_for(&order);
        self.drawn = order.len() as u32;
        let tiles = order.len().min(MAX_TILES);
        let across = (1..).find(|n| n * n >= tiles.max(1)).unwrap_or(1);
        let side = 1.0 / across as f32;
        let sx = sun.any_orthonormal_vector();
        let sy = sun.cross(sx);
        let px = 2.0 * right.length() / size.0 as f32;
        let mut people = Vec::with_capacity(order.len());
        let mut joints: Vec<[Vec4; JOINT_ROWS]> = Vec::new();
        let mut rods: Vec<[Vec4; 2]> = Vec::new();
        self.list.clear();
        self.glass_list.clear();
        self.shadow_list.clear();
        self.triangles = 0;
        for (slot, (far, i, m)) in order.iter().enumerate() {
            let f = &self.figures[*i];
            let stretch = m.transform_vector3(Vec3::X).length();
            let (c, r) = (m.transform_point3(f.ball.0), f.ball.1 * stretch);
            let row = |a: Vec3, k: f32, add: f32| (a * k).extend(add - a.dot(c) * k).to_array();
            let rods_from = rods.len() as u32;
            rods.extend(
                f.rods
                    .iter()
                    .map(|q| [m.transform_point3(q.a).extend(q.r * stretch), m.transform_point3(q.b).extend(0.0)]),
            );
            let mut g = FigureGpu {
                to_x: row(sx, 0.5 / r, 0.5),
                to_y: row(sy, 0.5 / r, 0.5),
                to_z: row(sun, -0.5 / r, 0.5),
                ball: c.extend(r).to_array(),
                tile: [0.0, 0.0, 0.0, r],
                rods: [rods_from, f.rods.len() as u32],
                joints: joints.len() as u32,
                probe: probe[slot],
            };
            if slot < tiles {
                g.tile = [
                    (slot % across) as f32 * side,
                    (slot / across) as f32 * side,
                    side,
                    2.0 * r / (side * SHADOW_SIDE as f32),
                ];
            }
            joints.extend(f.joints.iter().map(|j| {
                let t = (*m * *j).transpose();
                [t.x_axis, t.y_axis, t.z_axis]
            }));
            people.push(g);
            let level = level_for(2.0 * r / (far.max(0.05) * px));
            // Its square of the shadow picture may be small, however near
            // the figure stands.
            let shadow_level = level.max(level_for(g.tile[2] * SHADOW_SIDE as f32));
            let seen = in_view(c, r, (forward, right, up));
            for id in &f.meshes {
                let Some(g) = self.meshes.get(id) else { continue };
                for (k, p) in g.parts.iter().enumerate() {
                    let one = |level| Draw {
                        figure: slot as u32,
                        mesh: *id,
                        part: k,
                        level,
                    };
                    if seen && !p.levels[level].is_empty() {
                        if p.glass {
                            self.glass_list.push(one(level));
                        }
                        // Glass that stands behind the world's own glass is
                        // drawn with the solid things there.
                        if !p.glass || through {
                            self.list.push(one(level));
                        }
                        self.triangles += p.levels[level].len() as u64 / 3;
                    }
                    // Light goes through glass.
                    if slot < tiles && !p.glass && !p.levels[shadow_level].is_empty() {
                        self.shadow_list.push(one(shadow_level));
                    }
                }
            }
        }
        // Same meshes one after another draw as one.
        for list in [&mut self.list, &mut self.glass_list, &mut self.shadow_list] {
            list.sort_by_key(|d| (d.mesh, d.part, d.level, d.figure));
        }
        let need = |b: &wgpu::Buffer, n: usize| (n as u64) > b.size();
        if need(&self.joints, joints.len() * 48) {
            self.joints = buffer(ctx, "smooth joints", joints.len() * 72, wgpu::BufferUsages::STORAGE);
            self.shadow_bind = Self::cast_bind(ctx, &self.shadow_layout, &self.view, &self.joints, &self.people);
        }
        rods.truncate((self.rods.size() / 32) as usize);
        ctx.queue
            .write_buffer(&self.people, 0, bytemuck::cast_slice(&[people.len() as u32, self.sky_rays, 0, 0]));
        ctx.queue.write_buffer(&self.people, HEAD as u64, bytemuck::cast_slice(&people));
        ctx.queue.write_buffer(&self.joints, 0, bytemuck::cast_slice(&joints));
        ctx.queue.write_buffer(&self.rods, 0, bytemuck::cast_slice(&rods));
    }

    fn draws(&self, pass: &mut wgpu::RenderPass<'_>, list: &[Draw], pick: impl Fn(&PartGpu) -> usize, pipes: &[wgpu::RenderPipeline]) {
        let mut set = usize::MAX;
        let mut i = 0;
        while i < list.len() {
            let d = &list[i];
            let same = |o: &Draw| (o.mesh, o.part, o.level) == (d.mesh, d.part, d.level);
            let run = list[i..]
                .iter()
                .enumerate()
                .take_while(|(k, o)| same(o) && o.figure == d.figure + *k as u32)
                .count() as u32;
            i += run as usize;
            let m = &self.meshes[&d.mesh];
            let p = &m.parts[d.part];
            let want = pick(p);
            if want != set {
                pass.set_pipeline(&pipes[want]);
                set = want;
            }
            pass.set_bind_group(1, &p.bind, &[]);
            pass.set_vertex_buffer(0, m.vertices.slice(..));
            pass.set_index_buffer(m.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(p.levels[d.level].clone(), 0, d.figure..d.figure + run);
        }
    }

    /// The figures as the sun sees them.
    pub(crate) fn cast(&self, enc: &mut wgpu::CommandEncoder) {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("smooth cast"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.shadow,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.shadow_bind, &[]);
        self.draws(&mut pass, &self.shadow_list, |p| p.cut as usize, &self.cast);
    }

    /// Whether glass is drawn this frame.
    pub(crate) fn has_glass(&self) -> bool {
        !self.glass_list.is_empty()
    }

    /// Before the first layer of glass: nothing is drawn yet.
    pub(crate) fn unpeel(&self, enc: &mut wgpu::CommandEncoder) {
        let Some(t) = &self.targets else { return };
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("smooth unpeel"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.peel,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 1e9,
                        ..wgpu::Color::TRANSPARENT
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    /// What is seen of the figures in front of the world (`depth`);
    /// `glass`: a layer of their glass alone, the farthest that is nearer
    /// than the layer before, or the nearest of all if that is true.
    pub(crate) fn see(
        &self,
        ctx: &GpuContext,
        enc: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        size: (u32, u32),
        glass: Option<bool>,
    ) {
        let Some(t) = &self.targets else { return };
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("smooth draw"),
            layout: &self.draw_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.view.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.joints.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.people.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&t.peel),
                },
            ],
        });
        let into = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("smooth draw"),
            color_attachments: &[into(&t.colour), into(&t.normal), into(&t.extra), into(&t.distance)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if glass == Some(false) { 1.0 } else { 0.0 }),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, size.0, size.1);
        pass.set_bind_group(0, &bind, &[]);
        if let Some(near) = glass {
            let pick = |p: &PartGpu| near as usize * 2 + p.two_sided as usize;
            self.draws(&mut pass, &self.glass_list, pick, &self.clear);
            drop(pass);
            let all = wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            };
            if !near {
                enc.copy_texture_to_texture(t.distance.texture().as_image_copy(), t.peel.texture().as_image_copy(), all);
            }
        } else {
            self.draws(&mut pass, &self.list, |p| p.cut as usize * 2 + p.two_sided as usize, &self.draw);
        }
    }
}

/// A texture with smaller copies made by averaging in linear light.
fn picture(ctx: &GpuContext, size: (u32, u32), rgba: &[u8], colour: bool) -> wgpu::TextureView {
    let levels = 32 - size.0.max(size.1).leading_zeros();
    let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("smooth picture"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if colour {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let up: Vec<f32> = (0..256)
        .map(|v| if colour { (v as f32 / 255.0).powf(2.2) } else { v as f32 / 255.0 })
        .collect();
    let down = |v: f32| ((if colour { v.powf(1.0 / 2.2) } else { v }) * 255.0).round() as u8;
    let (mut w, mut h) = size;
    let mut now = rgba.to_vec();
    for level in 0..levels {
        ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &now,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0.0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let q = (((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4) as usize;
                    for k in 0..3 {
                        sum[k] += up[now[q + k] as usize];
                    }
                    sum[3] += now[q + 3] as f32 / 255.0;
                }
                let o = ((y * nw + x) * 4) as usize;
                for k in 0..3 {
                    next[o + k] = down(sum[k] / 4.0);
                }
                next[o + 3] = (sum[3] / 4.0 * 255.0).round() as u8;
            }
        }
        (w, h, now) = (nw, nh, next);
    }
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::{in_view, level_for};
    use glam::Vec3;

    #[test]
    fn detail_follows_the_size_seen() {
        let levels = [1500.0, 701.0, 700.0, 410.0, 170.0, 60.0, 5.0].map(level_for);
        assert_eq!(levels, [0, 0, 1, 1, 2, 3, 3]);
    }

    #[test]
    fn figures_outside_the_picture_are_left_out() {
        // 90 degrees wide, half as high.
        let basis = (Vec3::X, Vec3::Z, Vec3::Y * 0.5);
        let seen = |x, y, z| in_view(Vec3::new(x, y, z), 1.0, basis);
        assert!(seen(5.0, 0.0, 0.0) && seen(5.0, 0.0, 6.0) && seen(5.0, 3.0, 0.0));
        assert!(seen(0.0, 0.0, 0.0) && seen(-0.5, 0.0, 0.0), "the camera is inside");
        assert!(!seen(-5.0, 0.0, 0.0) && !seen(5.0, 0.0, 7.0) && !seen(5.0, 0.0, -7.0) && !seen(5.0, 4.0, 0.0));
    }

    #[test]
    fn sizes_match_the_shaders() {
        assert_eq!(std::mem::size_of::<super::FigureGpu>(), 96);
        assert_eq!(std::mem::size_of::<super::SmoothVertex>(), 60);
        assert_eq!(std::mem::size_of::<super::LookUniform>(), 48);
    }
}
