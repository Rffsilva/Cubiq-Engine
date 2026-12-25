//! Glass screens drawn by the GPU look as those drawn without one. Needs a
//! GPU (lavapipe is enough), so it only runs when asked:
//! `WGPU_BACKEND=vulkan cargo test -p voxel-app --test glass_gpu -- --ignored`

use std::sync::Arc;

use voxel_egui::glass::{GlassFrame, GlassPainter};
use voxel_render::GpuContext;
use voxel_ui::glass::lang::{Fonts, Picture, SCREENS, Stage, View, builtin_look, parse};

const W: u32 = 1280;
const H: u32 = 720;

/// Soft hills of colour, so that frosted panels have something behind.
fn world() -> Picture {
    let mut rgba = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let (u, v) = (x as f32 / W as f32, y as f32 / H as f32);
            let c = [0.3 + 0.4 * (u * 9.0).sin().abs(), 0.35 + 0.4 * v, 0.7 - 0.5 * v * u];
            rgba.extend(c.map(|c| (c * 255.0) as u8));
            rgba.push(255);
        }
    }
    Picture {
        width: W as usize,
        height: H as usize,
        rgba,
    }
}

fn on_gpu(ctx: &GpuContext, painter: &mut GlassPainter, stage: &Stage, prims: &[voxel_ui::glass::lang::Prim], back: &Picture) -> Vec<u8> {
    let size = wgpu::Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let row = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(W * 4),
        rows_per_image: Some(H),
    };
    ctx.queue.write_texture(target.as_image_copy(), &back.rgba, row, size);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    painter.paint(
        &ctx.device,
        &ctx.queue,
        &mut enc,
        &target.create_view(&Default::default()),
        &GlassFrame {
            prims,
            letters: &stage.sheet,
            pictures: &stage.pictures,
            size: [W, H],
            origin: [0.0; 2],
            area: [W as f32, H as f32],
            world: Some(&target),
        },
    );
    let buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (W * H * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: row },
        size,
    );
    ctx.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    buf.slice(..).get_mapped_range().unwrap().to_vec()
}

#[test]
#[ignore = "needs a GPU"]
fn screens_look_the_same_with_and_without_a_gpu() {
    let ctx = pollster::block_on(GpuContext::new(&GpuContext::instance(), None)).unwrap();
    let fonts = Arc::new(Fonts::new(vec![], vec![]));
    let mut painter = GlassPainter::new(&ctx.device, wgpu::TextureFormat::Rgba8Unorm);
    let back = world();
    let out = std::env::var("GLASS_OUT").ok();
    let mut wrong = Vec::new();
    // One stage for all: sheets change while the painter keeps its copy.
    let mut stage = Stage::new(fonts);
    for (name, text) in SCREENS {
        let g = parse(text, &|n| builtin_look(n)).unwrap();
        let mut view = View::still(W as f32, H as f32);
        view.time = 3.3;
        stage.draw(&g, &g.preview, &view);
        for n in std::mem::take(&mut stage.pictures.wanted) {
            // A round thing for every item.
            let px = (0..64 * 64).flat_map(|i| {
                let (x, y) = (i % 64 - 32, i / 64 - 32);
                [200, (120 + x * 2) as u8, 60, if x * x + y * y < 900 { 255 } else { 0 }]
            });
            let p = Picture {
                width: 64,
                height: 64,
                rgba: px.collect(),
            };
            stage.pictures.put(&n, Some(&p));
        }
        let prims = stage.draw(&g, &g.preview, &view);
        let gpu = on_gpu(&ctx, &mut painter, &stage, &prims, &back);
        let mut cpu = Picture {
            width: back.width,
            height: back.height,
            rgba: back.rgba.clone(),
        };
        stage.paint(&mut cpu, &prims);
        let far = |a: &[u8], b: &[u8]| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap();
        let all: Vec<u8> = gpu.chunks(4).zip(cpu.rgba.chunks(4)).map(|(a, b)| far(a, b)).collect();
        let off = all.iter().filter(|d| **d > 12).count() as f64 / all.len() as f64;
        println!(
            "{name}: {:.4} % of the pixels differ, at most by {}",
            off * 100.0,
            all.iter().max().unwrap()
        );
        if let Some(dir) = &out {
            let save = |n: String, px: &[u8]| std::fs::write(format!("{dir}/{n}.rgba"), px).unwrap();
            save(format!("{name}-gpu"), &gpu);
            save(format!("{name}-cpu"), &cpu.rgba);
        }
        if off > 0.002 {
            wrong.push(*name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?} look different");
}
