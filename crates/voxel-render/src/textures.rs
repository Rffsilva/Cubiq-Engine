//! Surface textures on the GPU: two texture arrays (tint with roughness,
//! and slope) with a layer per recipe. A layer is baked and uploaded the
//! first time a material uses it.

use std::sync::Arc;

use voxel_core::materials::Palette;
use voxel_grain::Recipe;

use crate::gpu::GpuContext;

/// Layers are added in steps of this many.
const STEP: usize = 8;

pub struct Textures {
    /// Pixels along a tile (0: textures are off).
    side: u32,
    colour: wgpu::Texture,
    slope: wgpu::Texture,
    /// The recipe each layer holds.
    loaded: Vec<Option<Arc<Recipe>>>,
    pub sampler: wgpu::Sampler,
}

fn array(device: &wgpu::Device, label: &str, side: u32, layers: usize, format: wgpu::TextureFormat) -> wgpu::Texture {
    let side = side.max(1);
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers.max(2) as u32,
        },
        mip_level_count: side.ilog2() + 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

impl Textures {
    pub fn new(ctx: &GpuContext, side: u32) -> Self {
        let side = if side == 0 { 0 } else { side.next_power_of_two().clamp(16, 2048) };
        let device = &ctx.device;
        let layers = if side == 0 {
            2
        } else {
            voxel_grain::BUILTIN.len().next_multiple_of(STEP)
        };
        Self {
            side,
            colour: array(device, "texture tint", side, layers, wgpu::TextureFormat::Rgba8Unorm),
            slope: array(device, "texture slope", side, layers, wgpu::TextureFormat::Rg8Snorm),
            loaded: vec![None; layers],
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("texture repeat"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 4,
                ..Default::default()
            }),
        }
    }

    pub fn views(&self) -> [wgpu::TextureView; 2] {
        [&self.colour, &self.slope].map(|t| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        })
    }

    /// GPU memory held, in bytes.
    pub fn bytes(&self) -> u64 {
        (self.side as u64).pow(2) * self.loaded.len() as u64 * 6 * 4 / 3
    }

    /// Load the textures this palette's materials use. True when the
    /// arrays were made anew: bind them again.
    pub fn update(&mut self, ctx: &GpuContext, p: &Palette) -> bool {
        if self.side == 0 {
            return false;
        }
        let mut used = vec![false; p.textures.len()];
        for m in &p.list {
            if let Some(u) = (m.surface[0] as usize).checked_sub(1).and_then(|l| used.get_mut(l)) {
                *u = true;
            }
        }
        let grown = p.textures.len() > self.loaded.len();
        if grown {
            let n = p.textures.len().next_multiple_of(STEP);
            self.colour = array(&ctx.device, "texture tint", self.side, n, wgpu::TextureFormat::Rgba8Unorm);
            self.slope = array(&ctx.device, "texture slope", self.side, n, wgpu::TextureFormat::Rg8Snorm);
            self.loaded = vec![None; n];
        }
        let want: Vec<usize> = (0..used.len())
            .filter(|l| used[*l] && self.loaded[*l].as_ref().is_none_or(|r| *r != p.textures[*l]))
            .collect();
        if want.is_empty() {
            return grown;
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(want.len());
        let baked: Vec<(usize, voxel_grain::Baked)> = std::thread::scope(|s| {
            let work = || {
                let mut out = Vec::new();
                while let Some(l) = want.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    out.push((*l, voxel_grain::bake(&p.textures[*l], self.side)));
                }
                out
            };
            let all: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            all.into_iter().flat_map(|t| t.join().expect("baking a texture")).collect()
        });
        for (l, b) in baked {
            for mip in 0..b.colour.len() {
                let side = self.side >> mip;
                let put = |t: &wgpu::Texture, data: &[u8], bytes: u32| {
                    ctx.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: t,
                            mip_level: mip as u32,
                            origin: wgpu::Origin3d { x: 0, y: 0, z: l as u32 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        data,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(side * bytes),
                            rows_per_image: Some(side),
                        },
                        wgpu::Extent3d {
                            width: side,
                            height: side,
                            depth_or_array_layers: 1,
                        },
                    );
                };
                put(&self.colour, &b.colour[mip], 4);
                put(&self.slope, bytemuck::cast_slice(&b.slope[mip]), 2);
            }
            self.loaded[l] = Some(p.textures[l].clone());
        }
        grown
    }
}
