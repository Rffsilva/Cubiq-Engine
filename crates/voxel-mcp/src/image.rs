//! Small image toolkit for agent-facing pictures: PNG in and out, scaling,
//! contact sheets, labels, grids, scale bars and image differences. CPU
//! only, no dependencies beyond `png`.

use voxel_api::render::Image;
use voxel_api::{ApiError, ApiResult, ErrorCode};

pub fn encode_png(img: &Image) -> ApiResult<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| ApiError::internal(format!("png: {e}")))?;
        w.write_image_data(&img.rgba).map_err(|e| ApiError::internal(format!("png: {e}")))?;
    }
    Ok(out)
}

pub fn decode_png(bytes: &[u8]) -> ApiResult<Image> {
    let bad = |e: String| ApiError::new(ErrorCode::InvalidArgument, format!("not a readable PNG: {e}"));
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().map_err(|e| bad(e.to_string()))?;
    let mut buf = vec![0; r.output_buffer_size().ok_or_else(|| bad("too large".into()))?];
    let info = r.next_frame(&mut buf).map_err(|e| bad(e.to_string()))?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|&[g, a]| [g, g, g, a]).collect(),
        png::ColorType::Indexed => return Err(bad("indexed colour after expansion".into())),
    };
    Ok(Image { width: w, height: h, rgba })
}

pub fn blank(width: u32, height: u32, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..width * height {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image { width, height, rgba }
}

/// Box-filter downscale so the image fits in `max_w` x `max_h`.
pub fn fit(img: &Image, max_w: u32, max_h: u32) -> Image {
    if img.width <= max_w && img.height <= max_h {
        return img.clone();
    }
    let s = (max_w as f64 / img.width as f64).min(max_h as f64 / img.height as f64);
    let (w, h) = (
        ((img.width as f64 * s).round() as u32).max(1),
        ((img.height as f64 * s).round() as u32).max(1),
    );
    let mut out = blank(w, h, [0, 0, 0]);
    for y in 0..h {
        let y0 = (y as f64 / s) as u32;
        let y1 = (((y + 1) as f64 / s) as u32).clamp(y0 + 1, img.height);
        for x in 0..w {
            let x0 = (x as f64 / s) as u32;
            let x1 = (((x + 1) as f64 / s) as u32).clamp(x0 + 1, img.width);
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
            for (d, a) in out.rgba[o..o + 4].iter_mut().zip(acc) {
                *d = (a / n) as u8;
            }
        }
    }
    out
}

fn put(img: &mut Image, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
    if x < 0 || y < 0 || x >= img.width as i32 || y >= img.height as i32 {
        return;
    }
    let i = ((y as u32 * img.width + x as u32) * 4) as usize;
    for (d, v) in img.rgba[i..i + 3].iter_mut().zip(rgb) {
        *d = (*d as f32 * (1.0 - alpha) + v as f32 * alpha) as u8;
    }
}

pub fn fill_rect(img: &mut Image, x: i32, y: i32, w: i32, h: i32, rgb: [u8; 3], alpha: f32) {
    for yy in y..y + h {
        for xx in x..x + w {
            put(img, xx, yy, rgb, alpha);
        }
    }
}

pub fn line(img: &mut Image, (x0, y0): (i32, i32), (x1, y1): (i32, i32), rgb: [u8; 3], alpha: f32) {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let (mut x, mut y, mut err) = (x0, y0, dx + dy);
    loop {
        put(img, x, y, rgb, alpha);
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// 5x7 glyphs, one byte per row, low 5 bits, MSB on the left.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [31, 2, 4, 2, 1, 17, 14],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 30, 1, 1, 17, 14],
        '6' => [6, 8, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 2, 12],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [28, 18, 17, 17, 17, 18, 28],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 2, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 17, 25, 21, 19, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 17, 10, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        ',' => [0, 0, 0, 0, 12, 4, 8],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '+' => [0, 4, 4, 31, 4, 4, 0],
        '=' => [0, 0, 31, 0, 31, 0, 0],
        '/' => [1, 1, 2, 4, 8, 16, 16],
        '(' => [2, 4, 8, 8, 8, 4, 2],
        ')' => [8, 4, 2, 2, 2, 4, 8],
        '%' => [24, 25, 2, 4, 8, 19, 3],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '#' => [10, 10, 31, 10, 31, 10, 10],
        '<' => [2, 4, 8, 16, 8, 4, 2],
        '>' => [8, 4, 2, 1, 2, 4, 8],
        '?' => [14, 17, 1, 2, 4, 0, 4],
        ' ' => [0; 7],
        _ => [31, 17, 17, 17, 17, 17, 31],
    }
}

/// Width in pixels of `text` drawn at `scale`.
pub fn text_width(text: &str, scale: i32) -> i32 {
    text.chars().count() as i32 * 6 * scale
}

/// Draw text with a dark backing box so it reads on any picture.
pub fn label(img: &mut Image, x: i32, y: i32, s: &str, scale: i32, rgb: [u8; 3]) {
    let pad = scale * 2;
    fill_rect(
        img,
        x - pad,
        y - pad,
        text_width(s, scale) + pad * 2 - scale,
        7 * scale + pad * 2,
        [0, 0, 0],
        0.6,
    );
    text(img, x, y, s, scale, rgb);
}

/// Draw text without a backing box.
pub fn text(img: &mut Image, x: i32, y: i32, s: &str, scale: i32, rgb: [u8; 3]) {
    for (i, c) in s.chars().enumerate() {
        let g = glyph(c);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits >> (4 - col) & 1 == 1 {
                    fill_rect(
                        img,
                        x + (i as i32 * 6 + col) * scale,
                        y + row as i32 * scale,
                        scale,
                        scale,
                        rgb,
                        1.0,
                    );
                }
            }
        }
    }
}

/// Tiles in a grid, each with its caption in the top-left corner.
pub fn contact_sheet(tiles: &[(Image, String)], columns: u32) -> Image {
    let (tw, th) = (tiles[0].0.width, tiles[0].0.height);
    let cols = columns.clamp(1, tiles.len() as u32);
    let rows = (tiles.len() as u32).div_ceil(cols);
    let gap = 4;
    let mut out = blank(cols * tw + (cols - 1) * gap, rows * th + (rows - 1) * gap, [24, 24, 28]);
    for (i, (t, cap)) in tiles.iter().enumerate() {
        let (cx, cy) = ((i as u32 % cols) * (tw + gap), (i as u32 / cols) * (th + gap));
        for y in 0..t.height.min(th) {
            let src = (y * t.width * 4) as usize;
            let dst = (((cy + y) * out.width + cx) * 4) as usize;
            let n = (t.width.min(tw) * 4) as usize;
            out.rgba[dst..dst + n].copy_from_slice(&t.rgba[src..src + n]);
        }
        label(&mut out, cx as i32 + 8, cy as i32 + 8, cap, 2, [255, 255, 255]);
    }
    out
}

#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
pub struct DiffStats {
    pub width: u32,
    pub height: u32,
    /// Share of pixels whose largest channel difference exceeds the threshold.
    pub changed_fraction: f64,
    /// Mean absolute difference per channel, 0 to 255.
    pub mean_abs_diff: f64,
    pub max_abs_diff: u8,
    /// Box around the changed pixels, `[x0, y0, x1, y1]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_box: Option<[u32; 4]>,
}

/// Compare two same-size images. Returns the statistics and a picture:
/// `b` dimmed, with changed pixels in magenta.
pub fn diff(a: &Image, b: &Image, threshold: u8) -> ApiResult<(DiffStats, Image)> {
    if (a.width, a.height) != (b.width, b.height) {
        return Err(ApiError::invalid(
            "b",
            format!("sizes differ: {}x{} and {}x{}", a.width, a.height, b.width, b.height),
        ));
    }
    let mut out = b.clone();
    let (mut changed, mut sum, mut max) = (0u64, 0u64, 0u8);
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..a.height {
        for x in 0..a.width {
            let i = ((y * a.width + x) * 4) as usize;
            let mut m = 0u8;
            for c in 0..3 {
                let d = a.rgba[i + c].abs_diff(b.rgba[i + c]);
                sum += d as u64;
                m = m.max(d);
            }
            max = max.max(m);
            if m > threshold {
                changed += 1;
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                out.rgba[i..i + 3].copy_from_slice(&[255, 0, 255]);
            } else {
                for c in 0..3 {
                    out.rgba[i + c] /= 3;
                }
            }
        }
    }
    let px = (a.width * a.height) as f64;
    Ok((
        DiffStats {
            width: a.width,
            height: a.height,
            changed_fraction: changed as f64 / px,
            mean_abs_diff: sum as f64 / (px * 3.0),
            max_abs_diff: max,
            changed_box: (changed > 0).then_some([x0, y0, x1, y1]),
        },
        out,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip_fit_and_diff() {
        let mut a = blank(64, 32, [10, 20, 30]);
        label(&mut a, 4, 4, "Hi 12m", 1, [255, 255, 255]);
        let b = decode_png(&encode_png(&a).unwrap()).unwrap();
        assert_eq!(a, b);
        let f = fit(&a, 32, 32);
        assert_eq!((f.width, f.height), (32, 16));
        let mut c = a.clone();
        fill_rect(&mut c, 40, 10, 4, 4, [255, 0, 0], 1.0);
        let (s, _) = diff(&a, &c, 8).unwrap();
        assert_eq!(s.changed_box, Some([40, 10, 43, 13]));
        assert!((s.changed_fraction - 16.0 / 2048.0).abs() < 1e-9);
        let sheet = contact_sheet(&[(a.clone(), "A".into()), (c, "B".into()), (b, "C".into())], 2);
        assert_eq!((sheet.width, sheet.height), (64 * 2 + 4, 32 * 2 + 4));
    }
}
