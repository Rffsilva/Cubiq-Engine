//! The fonts game screens are drawn with, so tools can tell which letters
//! a screen shows as empty boxes.
//!
//! The window draws with egui's Ubuntu Light and its icon font, then
//! [`SYMBOLS`] (arrows, shapes, check marks, dingbats, box drawing, maths:
//! the symbol blocks of DejaVu Sans). A project's own fonts
//! (`assets/fonts/*.ttf` or `.otf`) come first.

/// Arrows, shapes, check marks and other symbols (DejaVu Sans, cut to its
/// symbol blocks; licence in `fonts/symbols-LICENSE.txt`).
pub const SYMBOLS: &[u8] = include_bytes!("../fonts/symbols.ttf");

/// The engine's own fonts, in the order the window tries them.
pub fn engine_fonts() -> [&'static [u8]; 3] {
    [epaint_default_fonts::UBUNTU_LIGHT, epaint_default_fonts::EGUI_ICONS, SYMBOLS]
}

/// Can a font file be read as one?
pub fn readable(bytes: &[u8]) -> bool {
    ttf_parser::Face::parse(bytes, 0).is_ok()
}

/// The letters of `text` no font has (in order, each once): the window
/// shows them as empty boxes. `own` are the project's fonts.
pub fn missing(text: &str, own: &[Vec<u8>]) -> Vec<char> {
    let faces: Vec<ttf_parser::Face> = own
        .iter()
        .map(|b| b.as_slice())
        .chain(engine_fonts())
        .filter_map(|b| ttf_parser::Face::parse(b, 0).ok())
        .collect();
    let mut out = Vec::new();
    for c in text.chars() {
        // Spaces, line breaks and the joiners emoji use draw nothing anyway.
        if c.is_whitespace() || c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FE0E}' | '\u{FE0F}') {
            continue;
        }
        if out.contains(&c) {
            continue;
        }
        if !faces.iter().any(|f| f.glyph_index(c).is_some()) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dev team issue #149: the arrows and marks that showed as boxes.
    #[test]
    fn usual_symbols_have_letters() {
        let all = "← → ↑ ↓ ✓ ▲ ▼ ◆ ● ⬅ ➡ ⬆ ⬇ ✔ ◀ ▶ ★ • Héllo €";
        assert_eq!(missing(all, &[]), Vec::<char>::new());
        assert_eq!(missing("a🦀b🦀", &[]), vec!['🦀']);
    }
}
