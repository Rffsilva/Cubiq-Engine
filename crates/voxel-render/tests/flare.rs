//! Drawn effects through the whole renderer and alone. Needs a GPU
//! (lavapipe is enough), so it only runs when asked:
//! `WGPU_BACKEND=vulkan cargo test -p voxel-render --test flare -- --ignored`

use glam::{DMat3, DQuat, DVec3, IVec3, Vec3};
use voxel_core::settings::Preset;
use voxel_core::{Settings, WorldPos};
use voxel_flare::{Frame, ON_TOP, Painting, Quad, Screen, Shape, View};
use voxel_render::flare::{Backdrop, picture};
use voxel_render::{FrameInput, GpuContext, ObjectInstance, Renderer, Toggles};

const SIZE: (u32, u32) = (320, 200);
const HFOV: f32 = 1.2;

fn gpu() -> GpuContext {
    let mut f = std::pin::pin!(async { GpuContext::new(&GpuContext::instance(), None).await });
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v.expect("a GPU");
        }
    }
}

/// A hard disc facing the eye, which looks along +x: red paint, `half` big.
fn disc(ahead: f32, side: f32, half: f32) -> Quad {
    let c = |s: f32, u: f32| [ahead, u * half, side + s * half, 1.0];
    let red = [1.0, 0.0, 0.0, 1.0];
    Quad {
        corner: [c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)],
        uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        core: red,
        body: red,
        edge: red,
        aspect: 1.0,
        shape: Shape::Disc as u32,
        depth: ahead,
        ..Default::default()
    }
}

fn reds(img: &[u8]) -> usize {
    img.chunks(4).filter(|p| p[0] == 255 && p[1] == 0 && p[2] == 0).count()
}

fn input() -> FrameInput {
    FrameInput {
        camera: WorldPos::from_metres(DVec3::new(0.0, 50.0, 0.0)),
        yaw: 0.0,
        pitch: 0.0,
        hfov: HFOV,
        roll: 0.0,
        sun: Vec3::new(0.4, 0.7, 0.3).normalize(),
        debug_view: 0,
        max_steps: 256,
        shadow_steps: 128,
        time: 0.0,
        hud_enabled: false,
        exposure: 1.0,
        toggles: Toggles::default(),
        levels: Vec::new(),
        reset_history: true,
        changed: None,
    }
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn effects_hide_behind_walls_and_cost_nothing_when_absent() {
    let settings = Settings::preset(Preset::M1);
    let mut r = Renderer::new(gpu(), settings, 0.1, wgpu::TextureFormat::Rgba8UnormSrgb, SIZE);
    // A wall five metres ahead, over the left half of the picture.
    let dims = IVec3::new(4, 64, 64);
    let rock = voxel_core::materials::id::PLACED;
    let queue = r.ctx.queue.clone();
    r.objects.set_model(&queue, 1, dims, &vec![rock; (4 * 64 * 64) as usize]).unwrap();
    r.objects.set_instances(vec![ObjectInstance {
        model: 1,
        position: DVec3::new(5.0, 50.0, -4.0),
        rotation: DQuat::IDENTITY,
        voxel_size: 0.125,
        warp: glam::DMat3::IDENTITY,
        colours: None,
    }]);
    let mut draw = |flare: Frame| {
        r.frame_index = 0;
        r.flare = flare;
        r.render_to_image(SIZE, &input())
    };
    let frame = |quads: Vec<Quad>, screen: Screen| {
        let mut f = Frame {
            quads,
            screen,
            ..Default::default()
        };
        f.finish();
        f
    };
    let before = draw(Frame::default());
    assert_eq!(reds(&before), 0);
    let wall = before[(100 * 320 + 40) * 4..][..3].to_vec();
    assert_ne!(wall, before[(100 * 320 + 280) * 4..][..3].to_vec(), "the wall shows");

    // Half behind the wall, all in front of it, behind it but on top.
    let behind = draw(frame(vec![disc(8.0, 0.0, 1.5)], Screen::default()));
    let mut on_top = disc(8.0, 0.0, 1.5);
    on_top.flags = ON_TOP;
    let on_top = reds(&draw(frame(vec![on_top], Screen::default())));
    let front = reds(&draw(frame(vec![disc(4.0, 0.0, 0.75)], Screen::default())));
    assert!(on_top > 2000, "{on_top}");
    assert!((front as i64 - on_top as i64).abs() < 60, "{front} {on_top}");
    let half = reds(&behind);
    assert!(
        (half as f64 / on_top as f64 - 0.5).abs() < 0.06,
        "half of it shows: {half} of {on_top}"
    );
    // Everywhere else the picture is the one without effects, bit for bit.
    let far: Vec<usize> = (0..before.len() / 4).filter(|i| (i % 320) < 90 || (i % 320) > 230).collect();
    assert!(far.iter().all(|i| before[i * 4..i * 4 + 4] == behind[i * 4..i * 4 + 4]));
    // The wall's edge cuts it cleanly: hardly any half-red pixels.
    let mixed = behind.chunks(4).filter(|p| p[0] > 200 && p[1] < 120 && p[1] > 0).count();
    assert!(mixed < 400, "{mixed}");

    // The same picture again once effects are over, and a shake alone.
    assert!(draw(Frame::default()) == before);
    let shake = Screen {
        shake: [0.1, 0.0, 0.0],
        ..Default::default()
    };
    assert!(draw(frame(Vec::new(), shake)) == before);
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn a_picture_without_a_world() {
    let ctx = gpu();
    let view = View {
        eye: DVec3::new(0.0, 2.0, 0.0),
        forward: Vec3::X,
        right: Vec3::Z,
        up: Vec3::Y,
        hfov: HFOV,
        aspect: 1.6,
    };
    let grey = Backdrop::Plain([0.2; 3]);
    let mut f = Frame {
        quads: vec![disc(5.0, 0.0, 1.0)],
        ..Default::default()
    };
    let img = picture(&ctx, &f, &view, SIZE, grey);
    // Exactly the written colour, where `View::project` says, and one pixel
    // of edge.
    let red = reds(&img);
    let radius = 0.95 / (5.0 * (HFOV * 0.5).tan()) * 160.0;
    let area = std::f32::consts::PI * radius * radius;
    assert!((red as f32 / area - 1.0).abs() < 0.05, "{red} of {area}");
    let mixed = img.chunks(4).filter(|p| p[0] != 255 && p[0] != p[1]).count();
    assert!((mixed as f32) < 2.0 * std::f32::consts::TAU * radius, "{mixed}");
    // A floor hides what is below it.
    let floor = reds(&picture(&ctx, &f, &view, SIZE, Backdrop::Floor(1.99)));
    assert!((floor as f32 / red as f32 - 0.5).abs() < 0.05, "{floor} of {red}");
    // Dimming leaves effects alone and darkens the rest.
    f.screen.dim = 1.0;
    let dim = picture(&ctx, &f, &view, SIZE, grey);
    assert_eq!(reds(&dim), red);
    assert!(dim[0] < img[0] / 2);
    // An impact frame has two tones only (and the pixels between them).
    f.screen = Screen {
        impact: 1.0,
        ink: [0.0; 3],
        paper: [1.0; 3],
        cut: 0.3,
        ..Default::default()
    };
    let two = picture(&ctx, &f, &view, SIZE, grey);
    let flat = two.chunks(4).filter(|p| p[..3] == [0; 3] || p[..3] == [255; 3]).count();
    assert!(flat > 320 * 200 * 98 / 100, "{flat}");
}

#[test]
#[ignore = "needs a GPU; run with --ignored"]
fn a_backdrop_hides_the_sky_but_not_who_stays() {
    let settings = Settings::preset(Preset::M1);
    let mut r = Renderer::new(gpu(), settings, 0.1, wgpu::TextureFormat::Rgba8UnormSrgb, SIZE);
    let rock = voxel_core::materials::id::PLACED;
    let queue = r.ctx.queue.clone();
    let dims = IVec3::splat(16);
    r.objects.set_model(&queue, 1, dims, &vec![rock; 16 * 16 * 16]).unwrap();
    r.objects.set_instances(vec![ObjectInstance {
        model: 1,
        position: DVec3::new(5.0, 50.0, 0.0),
        rotation: DQuat::IDENTITY,
        voxel_size: 0.125,
        warp: DMat3::IDENTITY,
        colours: None,
    }]);
    let mut draw = |backdrop: Option<Painting>| {
        r.frame_index = 0;
        r.flare = Frame {
            screen: Screen {
                backdrop,
                ..Default::default()
            },
            ..Default::default()
        };
        // As a window does: one frame after the other.
        let next = FrameInput {
            reset_history: false,
            changed: Some(Vec::new()),
            ..input()
        };
        r.render_to_image(SIZE, &next)
    };
    let px = |img: &[u8], x: usize, y: usize| -> [u8; 3] { img[(y * 320 + x) * 4..][..3].try_into().unwrap() };
    let before = draw(None);
    let red = Painting {
        kind: voxel_flare::Paint::Plain as u32,
        full: true,
        core: [1.0; 3],
        body: [1.0, 0.0, 0.0],
        edge: [0.0; 3],
        reach: 1.0,
        eaten: 0.0,
        fade: 1.0,
        centre: [0.5; 2],
        way: [1.0, 0.0],
        time: 0.0,
        seed: 1.0,
        points: 0.0,
        rough: 0.0,
        hole: 0.3,
    };
    let alone = draw(Some(red));
    let middle = px(&alone, 160, 100);
    assert!(middle[1] > 20, "the block stays: {middle:?}");
    let body = alone.chunks(4).filter(|p| p[1] > 0 || p[2] > 0).count();
    let gone = reds(&alone);
    assert!(
        gone + body > 320 * 200 - 700,
        "all else is the backdrop, but a thin rim: {gone} {body}"
    );
    assert!(body > 5000 && gone > 40000, "{gone} {body}");
    // Half open: the sky still shows at the rim of the picture.
    let half = draw(Some(Painting {
        full: false,
        reach: 0.5,
        ..red
    }));
    assert_eq!(px(&half, 160, 20), [255, 0, 0]);
    assert_eq!(px(&half, 2, 2), px(&before, 2, 2));
    // And everything is back afterwards.
    let after = draw(None);
    let off = |i: usize| before[i].abs_diff(after[i]);
    assert!(
        (0..before.len()).all(|i| off(i) < 12),
        "{}",
        (0..before.len()).map(off).max().unwrap()
    );
}
