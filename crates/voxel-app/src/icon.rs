//! Cubiq's own icon (the "build block": a white cube of blocks with one
//! lifting out, on an orange tile). The source is `assets/icon/cubiq.svg`;
//! the PNGs next to it are drawn from it.

/// The full app icon, 1024 x 1024 with the macOS margin: for .app bundles.
pub const APP_PNG: &[u8] = include_bytes!("../assets/icon/cubiq-1024.png");

/// The tile without margin, 64 x 64: for window title bars and task bars.
const WINDOW_PNG: &[u8] = include_bytes!("../assets/icon/cubiq-window-64.png");

/// RGBA pixels and size of a PNG.
fn decode(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Some((buf, info.width, info.height))
}

/// The window icon (shown on Windows and Linux; macOS takes the icon of
/// the .app instead).
pub fn window_icon() -> Option<winit::window::Icon> {
    let (rgba, w, h) = decode(WINDOW_PNG)?;
    winit::window::Icon::from_rgba(rgba, w, h).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_decode() {
        let (px, w, h) = decode(APP_PNG).unwrap();
        assert_eq!((w, h), (1024, 1024));
        assert_eq!(px.len(), 1024 * 1024 * 4);
        // The margin is see-through, the tile is opaque orange.
        assert_eq!(px[3], 0);
        let mid = (512 * 1024 + 150) * 4;
        assert_eq!(px[mid + 3], 255);
        assert!(px[mid] > 200 && px[mid + 2] < 120, "{:?}", &px[mid..mid + 4]);
        assert!(window_icon().is_some());
    }
}
