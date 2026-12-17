//! Small image toolkit for agent-facing pictures: PNG in and out, scaling,
//! contact sheets, labels, grids, scale bars, image differences and
//! animated GIFs. CPU only, no dependencies beyond `png` and `weezl`.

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
        // Small tiles get small captions, so they fit.
        let s = if tw >= 300 { 2 } else { 1 };
        label(&mut out, cx as i32 + 4 * s, cy as i32 + 4 * s, cap, s, [255, 255, 255]);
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

/// Columns for a contact sheet of `n` tiles: close to square, wider than
/// tall, as the tiles themselves are.
pub fn sheet_columns(n: usize) -> u32 {
    match n {
        0..=1 => 1,
        2..=4 => 2,
        5..=9 => 3,
        10..=16 => 4,
        17..=25 => 5,
        26..=36 => 6,
        _ => 8,
    }
}

/// `img` with a dark title bar on top.
pub fn with_title(img: &Image, title: &str) -> Image {
    let s = if img.width >= 900 { 2 } else { 1 };
    let bar = 14 * s as u32;
    let mut out = blank(img.width, img.height + bar, [24, 24, 28]);
    out.rgba[(bar * img.width * 4) as usize..].copy_from_slice(&img.rgba);
    let max_chars = ((img.width as i32 - 8 * s) / (6 * s)).max(1) as usize;
    let text: String = title.chars().take(max_chars).collect();
    label(&mut out, 4 * s, 4 * s, &text, s, [255, 230, 150]);
    out
}

/// Before, after and difference side by side, each labelled; returns the
/// statistics too. Changed pixels are magenta in the third panel and boxed
/// in the second.
pub fn before_after(before: &Image, after: &Image, threshold: u8) -> ApiResult<(DiffStats, Image)> {
    let (stats, pic) = diff(before, after, threshold)?;
    let mut after = after.clone();
    if let Some([x0, y0, x1, y1]) = stats.changed_box {
        let (x0, y0, x1, y1) = (x0 as i32 - 2, y0 as i32 - 2, x1 as i32 + 2, y1 as i32 + 2);
        for (a, b) in [
            ((x0, y0), (x1, y0)),
            ((x1, y0), (x1, y1)),
            ((x1, y1), (x0, y1)),
            ((x0, y1), (x0, y0)),
        ] {
            line(&mut after, a, b, [255, 0, 255], 1.0);
        }
    }
    let pct = format!("CHANGED {:.2}%", stats.changed_fraction * 100.0);
    let sheet = contact_sheet(&[(before.clone(), "BEFORE".into()), (after, "AFTER".into()), (pic, pct)], 3);
    Ok((stats, sheet))
}

/// One animation frame: the picture and how long it shows.
pub struct GifFrame<'a> {
    pub image: &'a Image,
    /// Hundredths of a second (GIF's unit), at least 2.
    pub delay_cs: u16,
}

/// A 256-colour palette for `images` by median cut over a sample of their
/// pixels.
fn median_cut(images: &[&Image]) -> Vec<[u8; 3]> {
    let total: usize = images.iter().map(|i| (i.width * i.height) as usize).sum();
    let step = (total / 120_000).max(1);
    let mut px: Vec<[u8; 3]> = Vec::with_capacity(total / step + 1);
    let mut k = 0usize;
    for img in images {
        for c in img.rgba.as_chunks::<4>().0 {
            if k.is_multiple_of(step) {
                px.push([c[0], c[1], c[2]]);
            }
            k += 1;
        }
    }
    if px.is_empty() {
        return vec![[0, 0, 0]];
    }
    // Boxes as ranges of `px`; split the one with the widest spread
    // (weighted by its size) at its median until there are 256.
    let spread = |b: &[[u8; 3]]| -> (usize, u32) {
        let mut lo = [255u8; 3];
        let mut hi = [0u8; 3];
        for p in b {
            for c in 0..3 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
            }
        }
        let r = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        let ch = (0..3).max_by_key(|&c| r[c]).unwrap();
        (ch, r[ch] as u32)
    };
    let mut boxes: Vec<(usize, usize)> = vec![(0, px.len())];
    while boxes.len() < 256 {
        let mut best = None;
        let mut best_score = 0u64;
        for (i, &(a, b)) in boxes.iter().enumerate() {
            if b - a < 2 {
                continue;
            }
            let (_, r) = spread(&px[a..b]);
            let score = r as u64 * ((b - a) as f64).sqrt() as u64;
            if r > 0 && score >= best_score {
                best_score = score;
                best = Some(i);
            }
        }
        let Some(i) = best else { break };
        let (a, b) = boxes[i];
        let (ch, _) = spread(&px[a..b]);
        px[a..b].sort_unstable_by_key(|p| p[ch]);
        let m = a + (b - a) / 2;
        boxes[i] = (a, m);
        boxes.push((m, b));
    }
    boxes
        .iter()
        .map(|&(a, b)| {
            let mut acc = [0u64; 3];
            for p in &px[a..b] {
                for c in 0..3 {
                    acc[c] += p[c] as u64;
                }
            }
            let n = (b - a).max(1) as u64;
            [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]
        })
        .collect()
}

/// Nearest palette entry for each 5-bit-per-channel colour, filled lazily.
struct Mapper<'a> {
    palette: &'a [[u8; 3]],
    cache: Vec<u16>,
}

impl Mapper<'_> {
    fn index(&mut self, r: u8, g: u8, b: u8) -> u8 {
        let key = ((r as usize >> 3) << 10) | ((g as usize >> 3) << 5) | (b as usize >> 3);
        if self.cache[key] == u16::MAX {
            let mut best = (u32::MAX, 0usize);
            for (i, p) in self.palette.iter().enumerate() {
                let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2) as u32;
                let e = d(p[0], r) * 3 + d(p[1], g) * 4 + d(p[2], b) * 2;
                if e < best.0 {
                    best = (e, i);
                }
            }
            self.cache[key] = best.1 as u16;
        }
        self.cache[key] as u8
    }
}

/// Encode an animated GIF that loops forever. All frames must be the same
/// size. One palette for the whole animation (median cut), light ordered
/// dithering against banding, and only the changed rectangle of each frame
/// is stored, so a mostly still recording stays small.
pub fn encode_gif(frames: &[GifFrame]) -> ApiResult<Vec<u8>> {
    let Some(first) = frames.first() else {
        return Err(ApiError::invalid("frames", "no frames to encode"));
    };
    let (w, h) = (first.image.width, first.image.height);
    if w == 0 || h == 0 || w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err(ApiError::invalid("frames", format!("cannot encode a {w}x{h} GIF")));
    }
    if let Some(f) = frames.iter().find(|f| (f.image.width, f.image.height) != (w, h)) {
        return Err(ApiError::invalid(
            "frames",
            format!("frames differ in size: {w}x{h} and {}x{}", f.image.width, f.image.height),
        ));
    }
    let mut palette = median_cut(&frames.iter().map(|f| f.image).collect::<Vec<_>>());
    palette.resize(256, [0, 0, 0]);
    let mut mapper = Mapper {
        palette: &palette,
        cache: vec![u16::MAX; 1 << 15],
    };
    const BAYER: [i32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let indexed: Vec<Vec<u8>> = frames
        .iter()
        .map(|f| {
            let mut out = Vec::with_capacity((w * h) as usize);
            for (i, c) in f.image.rgba.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let d = (BAYER[((y & 3) * 4 + (x & 3)) as usize] - 8) / 2;
                let ch = |v: u8| (v as i32 + d).clamp(0, 255) as u8;
                out.push(mapper.index(ch(c[0]), ch(c[1]), ch(c[2])));
            }
            out
        })
        .collect();

    let mut g = Vec::with_capacity(indexed.len() * (w * h) as usize / 3);
    g.extend_from_slice(b"GIF89a");
    g.extend_from_slice(&(w as u16).to_le_bytes());
    g.extend_from_slice(&(h as u16).to_le_bytes());
    g.extend_from_slice(&[0xF7, 0, 0]); // global table of 256 colours
    for p in &palette {
        g.extend_from_slice(p);
    }
    // Loop forever.
    g.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    g.extend_from_slice(b"NETSCAPE2.0");
    g.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    for (k, (f, idx)) in frames.iter().zip(&indexed).enumerate() {
        // The rectangle that differs from the previous frame.
        let (mut x0, mut y0, mut x1, mut y1) = (0, 0, w - 1, h - 1);
        if k > 0 {
            let prev = &indexed[k - 1];
            (x0, y0, x1, y1) = (u32::MAX, u32::MAX, 0, 0);
            for y in 0..h {
                let row = (y * w) as usize..((y + 1) * w) as usize;
                if idx[row.clone()] == prev[row.clone()] {
                    continue;
                }
                for x in 0..w {
                    let i = (y * w + x) as usize;
                    if idx[i] != prev[i] {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                }
            }
            if x0 == u32::MAX {
                (x0, y0, x1, y1) = (0, 0, 0, 0);
            }
        }
        let (rw, rh) = (x1 - x0 + 1, y1 - y0 + 1);
        // Graphic control: keep the previous frame underneath, delay.
        g.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04]);
        g.extend_from_slice(&f.delay_cs.max(2).to_le_bytes());
        g.extend_from_slice(&[0, 0]);
        g.push(0x2C);
        for v in [x0, y0, rw, rh] {
            g.extend_from_slice(&(v as u16).to_le_bytes());
        }
        g.push(0);
        let mut data = Vec::with_capacity((rw * rh) as usize);
        for y in y0..=y1 {
            data.extend_from_slice(&idx[(y * w + x0) as usize..=(y * w + x1) as usize]);
        }
        let lzw = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 8)
            .encode(&data)
            .map_err(|e| ApiError::internal(format!("gif: {e}")))?;
        g.push(8);
        for chunk in lzw.chunks(255) {
            g.push(chunk.len() as u8);
            g.extend_from_slice(chunk);
        }
        g.push(0);
    }
    g.push(0x3B);
    Ok(g)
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

    /// Decode our own GIFs: (width, height, palette, frames as full
    /// index buffers with each frame's rectangle applied).
    /// Each frame's delay and its full index buffer.
    type GifFrames = Vec<(u16, Vec<u8>)>;

    fn read_gif(g: &[u8]) -> (u32, u32, Vec<[u8; 3]>, GifFrames) {
        assert_eq!(&g[..6], b"GIF89a");
        let w = u16::from_le_bytes([g[6], g[7]]) as u32;
        let h = u16::from_le_bytes([g[8], g[9]]) as u32;
        assert_eq!(g[10], 0xF7);
        let pal: Vec<[u8; 3]> = g[13..13 + 768].as_chunks::<3>().0.to_vec();
        let mut i = 13 + 768;
        let mut canvas = vec![0u8; (w * h) as usize];
        let mut frames = Vec::new();
        let mut delay = 0;
        let sub_blocks = |i: &mut usize| -> Vec<u8> {
            let mut out = Vec::new();
            loop {
                let n = g[*i] as usize;
                *i += 1;
                if n == 0 {
                    return out;
                }
                out.extend_from_slice(&g[*i..*i + n]);
                *i += n;
            }
        };
        loop {
            match g[i] {
                0x21 => {
                    let label = g[i + 1];
                    i += 2;
                    let body = sub_blocks(&mut i);
                    if label == 0xF9 {
                        delay = u16::from_le_bytes([body[1], body[2]]);
                    }
                }
                0x2C => {
                    let r = |k: usize| u16::from_le_bytes([g[i + k], g[i + k + 1]]) as u32;
                    let (x0, y0, rw, rh) = (r(1), r(3), r(5), r(7));
                    i += 10;
                    assert_eq!(g[i], 8);
                    i += 1;
                    let lzw = sub_blocks(&mut i);
                    let data = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, 8).decode(&lzw).unwrap();
                    assert_eq!(data.len(), (rw * rh) as usize);
                    for y in 0..rh {
                        for x in 0..rw {
                            canvas[((y0 + y) * w + x0 + x) as usize] = data[(y * rw + x) as usize];
                        }
                    }
                    frames.push((delay, canvas.clone()));
                }
                0x3B => return (w, h, pal, frames),
                b => panic!("unexpected block {b:#x} at {i}"),
            }
        }
    }

    #[test]
    fn gif_round_trips_frames_and_stores_only_changes() {
        let mut frames = Vec::new();
        for k in 0..5 {
            let mut img = blank(80, 50, [40, 90, 200]);
            fill_rect(&mut img, 0, 30, 80, 20, [60, 160, 60], 1.0);
            fill_rect(&mut img, 10 + k * 12, 20, 8, 8, [250, 40, 40], 1.0);
            frames.push(img);
        }
        let gf: Vec<GifFrame> = frames.iter().map(|i| GifFrame { image: i, delay_cs: 10 }).collect();
        let bytes = encode_gif(&gf).unwrap();
        let (w, h, pal, got) = read_gif(&bytes);
        assert_eq!((w, h, got.len()), (80, 50, 5));
        for ((delay, idx), img) in got.iter().zip(&frames) {
            assert_eq!(*delay, 10);
            for (p, c) in idx.iter().zip(img.rgba.as_chunks::<4>().0) {
                let q = pal[*p as usize];
                for ch in 0..3 {
                    assert!(q[ch].abs_diff(c[ch]) <= 12, "colour {q:?} for {c:?}");
                }
            }
        }
        // A still animation stores a 1x1 change per later frame: tiny.
        let still: Vec<GifFrame> = (0..10)
            .map(|_| GifFrame {
                image: &frames[0],
                delay_cs: 5,
            })
            .collect();
        let one = encode_gif(&still[..1]).unwrap().len();
        assert!(encode_gif(&still).unwrap().len() < one + 9 * 40);
        assert!(encode_gif(&[]).is_err());
    }

    #[test]
    fn sheet_layout_title_and_before_after() {
        assert_eq!(sheet_columns(1), 1);
        assert_eq!(sheet_columns(4), 2);
        assert_eq!(sheet_columns(12), 4);
        assert_eq!(sheet_columns(48), 8);
        for n in 1..=48 {
            let c = sheet_columns(n) as usize;
            assert!(c * c >= n || c == 8, "{n} tiles in {c} columns is too tall");
        }
        let a = blank(100, 60, [10, 10, 10]);
        let t = with_title(&a, "PLAY_RECORD BOT1 TICKS 0-300 AND A LONG TAIL THAT IS CUT");
        assert_eq!((t.width, t.height), (100, 74));
        let mut b = a.clone();
        fill_rect(&mut b, 60, 40, 10, 5, [200, 200, 0], 1.0);
        let (s, pic) = before_after(&a, &b, 8).unwrap();
        assert_eq!(s.changed_box, Some([60, 40, 69, 44]));
        assert!((s.changed_fraction - 50.0 / 6000.0).abs() < 1e-9);
        assert_eq!((pic.width, pic.height), (3 * 100 + 2 * 4, 60));
        // The after panel boxes the change in magenta.
        let i = ((38 * pic.width + 104 + 65) * 4) as usize;
        assert_eq!(&pic.rgba[i..i + 3], &[255, 0, 255]);
    }
}
