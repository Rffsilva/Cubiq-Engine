//! The editor's viewport as an MCP live view: an agent connected to the
//! editor sees exactly what the person sees (world, gizmos and panels) and
//! can move the shared camera.
//!
//! MCP calls arrive on other threads; the window and GPU belong to the main
//! thread. Requests are queued here and answered during the next frame.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use voxel_api::render::{CameraPose, Image, LiveView};
use voxel_api::{ApiError, ApiResult};

pub enum LiveRequest {
    Capture {
        max_w: u32,
        max_h: u32,
        reply: Sender<ApiResult<Image>>,
    },
    SetCamera(CameraPose),
}

#[derive(Default)]
pub struct LiveShared {
    pub requests: Mutex<Vec<LiveRequest>>,
    pub camera: Mutex<Option<CameraPose>>,
}

#[derive(Clone)]
pub struct EditorLiveView {
    pub shared: Arc<LiveShared>,
}

impl LiveView for EditorLiveView {
    fn capture(&self, max_width: u32, max_height: u32) -> ApiResult<Image> {
        if max_width == 0 || max_height == 0 {
            return Err(ApiError::invalid("size", "width and height must be at least 1"));
        }
        let (tx, rx) = bounded(1);
        self.shared.requests.lock().unwrap().push(LiveRequest::Capture {
            max_w: max_width,
            max_h: max_height,
            reply: tx,
        });
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| ApiError::internal("the editor window did not draw a frame within 10 s (minimised or busy?)"))?
    }

    fn camera(&self) -> ApiResult<CameraPose> {
        self.shared
            .camera
            .lock()
            .unwrap()
            .ok_or_else(|| ApiError::precondition("the editor has not drawn its first frame yet"))
    }

    fn set_camera(&self, pose: CameraPose) -> ApiResult<()> {
        self.shared.requests.lock().unwrap().push(LiveRequest::SetCamera(pose));
        Ok(())
    }
}

/// Copy a texture (the frame just drawn) to CPU memory as RGBA8.
pub fn read_rgba(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Image {
    let (w, h) = (texture.width(), texture.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("live view capture"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    buf.map_async(wgpu::MapMode::Read, .., |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = buf.get_mapped_range(..).expect("capture mapped");
    let bgra = matches!(
        texture.format(),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let line = &data[(y * row) as usize..(y * row + w * 4) as usize];
        for px in line.as_chunks::<4>().0 {
            if bgra {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            } else {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
    }
    drop(data);
    buf.unmap();
    Image { width: w, height: h, rgba }
}

/// Box-filter down so the image fits inside `max_w` x `max_h`, aspect kept.
pub fn fit(img: Image, max_w: u32, max_h: u32) -> Image {
    let s = (max_w as f64 / img.width as f64).min(max_h as f64 / img.height as f64);
    if s >= 1.0 {
        return img;
    }
    let (w, h) = (
        ((img.width as f64 * s).round() as u32).max(1),
        ((img.height as f64 * s).round() as u32).max(1),
    );
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let (y0, y1) = (y * img.height / h, ((y + 1) * img.height / h).max(y * img.height / h + 1));
        for x in 0..w {
            let (x0, x1) = (x * img.width / w, ((x + 1) * img.width / w).max(x * img.width / w + 1));
            let mut acc = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * img.width + sx) * 4) as usize;
                    for (a, &v) in acc.iter_mut().zip(&img.rgba[i..i + 4]) {
                        *a += v as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y * w + x) * 4) as usize;
            for (dst, a) in out[o..o + 4].iter_mut().zip(acc) {
                *dst = (a / n) as u8;
            }
        }
    }
    Image {
        width: w,
        height: h,
        rgba: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect_and_averages() {
        let img = Image {
            width: 4,
            height: 2,
            rgba: [[255u8, 0, 0, 255], [0, 0, 255, 255]].repeat(4).concat(),
        };
        let out = fit(img, 2, 2);
        assert_eq!((out.width, out.height), (2, 1));
        assert_eq!(&out.rgba[0..4], &[127, 0, 127, 255]);
    }
}
