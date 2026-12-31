//! The letters of game screens: which fonts, how lines break, where they
//! stand. The window and the pictures agents look at both use this, so a
//! picture shows the lines a player sees.

use std::sync::Arc;

use epaint::text::{FontData, FontDefinitions, FontFamily, FontId, Fonts, LayoutJob, TextOptions};
use epaint::{Color32, Galley};

use crate::{Align, Kind, Placed};

/// The font family game screens are drawn with: the project's own fonts,
/// then the engine's.
pub const GAME_FONTS: &str = "game";

/// Every font: the engine's symbols after egui's own for the editor, and
/// the [`GAME_FONTS`] family with the project's fonts first.
pub fn definitions(own: Vec<Vec<u8>>) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    defs.font_data
        .insert("cubiq-symbols".into(), Arc::new(FontData::from_static(crate::fonts::SYMBOLS)));
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        defs.families.entry(fam).or_default().push("cubiq-symbols".into());
    }
    let mut game: Vec<String> = Vec::new();
    for (i, b) in own.into_iter().enumerate() {
        let name = format!("game-font-{i}");
        defs.font_data.insert(name.clone(), Arc::new(FontData::from_owned(b)));
        game.push(name);
    }
    game.extend(defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    defs.families.insert(FontFamily::Name(GAME_FONTS.into()), game);
    defs
}

/// An element's text, ready to be laid out in a box `width` wide: lines
/// break at "\n" (also written as the two characters \ n) and wrap to the
/// width.
pub fn job(p: &Placed, width: f32, family: FontFamily, color: Color32) -> LayoutJob {
    let font = FontId::new((p.font as f32).max(1.0), family);
    let mut job = LayoutJob::simple(p.text.replace("\\n", "\n"), font, color, (width - 4.0).max(8.0));
    job.halign = match p.align {
        Align::Left => epaint::emath::Align::Min,
        Align::Center => epaint::emath::Align::Center,
        Align::Right => epaint::emath::Align::Max,
    };
    job
}

/// Where the laid out text stands in its box (left, top, width, height):
/// the side it is aligned to, and its top so that it is in the middle.
pub fn place(p: &Placed, [x, y, w, h]: [f32; 4], tall: f32) -> [f32; 2] {
    let x = match p.align {
        Align::Left => x + 2.0,
        Align::Center => x + w * 0.5,
        Align::Right => x + w - 2.0,
    };
    [x, y + h * 0.5 - tall * 0.5]
}

/// Whether an element's text is written out while playing. A panel has none,
/// an icon's is the name of its picture, and a slot's shows only while the
/// slot is empty. Inputs write theirs themselves, in one line.
pub fn written(p: &Placed) -> bool {
    !p.text.is_empty()
        && match p.kind {
            Kind::Panel | Kind::Icon | Kind::Input => false,
            Kind::Slot => p.item.as_ref().is_some_and(|i| i.icon.is_empty()),
            Kind::Text | Kind::Bar | Kind::Button => true,
        }
}

/// How far the shadow under a text of this size is moved.
pub fn shadow(font: f64) -> f32 {
    (font as f32 * 0.06).max(1.0)
}

/// Lay a colour over a pixel as the window does: mixed as light, not as
/// stored bytes (`share` 0 to 1 takes the place of the colour's alpha).
pub fn blend(pixel: &mut [u8], color: [u8; 4], share: f32) {
    static LIGHT: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| match i as f32 / 255.0 {
            v if v < 0.04045 => v / 12.92,
            v => ((v + 0.055) / 1.055).powf(2.4),
        })
    });
    if share <= 0.0 {
        return;
    }
    for (old, new) in pixel.iter_mut().zip(&color[..3]) {
        if share >= 1.0 || old == new {
            *old = *new;
            continue;
        }
        let v = LIGHT[*old as usize] * (1.0 - share) + LIGHT[*new as usize] * share;
        let v = if v < 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        *old = (v * 255.0).round() as u8;
    }
}

/// Lays out and draws the window's letters without a window.
pub struct Letters {
    fonts: Fonts,
}

impl Letters {
    /// `own` are the project's fonts.
    pub fn new(own: Vec<Vec<u8>>) -> Self {
        let fonts = Fonts::new(TextOptions::default(), definitions(own));
        Self { fonts }
    }

    fn family() -> FontFamily {
        FontFamily::Name(GAME_FONTS.into())
    }

    /// An element's text as the window breaks it.
    pub fn element(&mut self, p: &Placed) -> Arc<Galley> {
        self.lay(job(p, p.rect[2] as f32, Self::family(), Color32::WHITE))
    }

    /// One line, not wrapped.
    pub fn line(&mut self, text: &str, size: f32) -> Arc<Galley> {
        let font = FontId::new(size.max(1.0), Self::family());
        self.lay(LayoutJob::simple(text.to_string(), font, Color32::WHITE, f32::INFINITY))
    }

    /// The widest word of a text. One wider than its box is cut in two.
    pub fn widest_word(&mut self, text: &str, size: f32) -> f32 {
        let text = text.replace("\\n", "\n");
        text.split_whitespace().map(|w| self.line(w, size).size().x).fold(0.0, f32::max)
    }

    fn lay(&mut self, job: LayoutJob) -> Arc<Galley> {
        self.fonts.with_pixels_per_point(1.0).layout_job(job)
    }

    /// Draw laid out letters onto RGBA pixels `width` wide, once for every
    /// place and colour given (the shadow first).
    pub fn paint(&self, rgba: &mut [u8], width: usize, g: &Galley, copies: &[([f32; 2], [u8; 4])]) {
        let atlas = self.fonts.image();
        let height = rgba.len() / 4 / width.max(1);
        for ([ax, ay], color) in copies {
            for row in &g.rows {
                let mesh = &row.visuals.mesh;
                // Every letter is a rectangle of four corners, the first its
                // top left and the last its bottom right.
                for q in mesh.vertices[row.visuals.glyph_vertex_range.clone()].as_chunks::<4>().0 {
                    let x0 = (ax + row.pos.x + q[0].pos.x).round() as i64;
                    let y0 = (ay + row.pos.y + q[0].pos.y).round() as i64;
                    let (u0, v0) = (q[0].uv.x as usize, q[0].uv.y as usize);
                    let (u1, v1) = (q[3].uv.x as usize, q[3].uv.y as usize);
                    for (v, u) in (v0..v1).flat_map(|v| (u0..u1).map(move |u| (v, u))) {
                        let (x, y) = (x0 + (u - u0) as i64, y0 + (v - v0) as i64);
                        if x < 0 || y < 0 || x >= width as i64 || y >= height as i64 {
                            continue;
                        }
                        let a = atlas[(u, v)].a() as f32 / 255.0 * color[3] as f32 / 255.0;
                        let d = (y as usize * width + x as usize) * 4;
                        blend(&mut rgba[d..d + 3], *color, a);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layout;

    /// Dev team issue #284: the picture broke text differently.
    #[test]
    fn text_breaks_and_wraps() {
        let mut l = Layout::default();
        let i = l.add(Kind::Text);
        l.elements[i].size = [300.0, 200.0];
        let mut lines = |t: &str| {
            l.elements[i].text = t.into();
            let p = l.place(1920.0, 1080.0, &Default::default());
            let mut own = Letters::new(vec![]);
            own.element(&p[0]).rows.len()
        };
        assert_eq!(lines("First line\nSecond line"), 2);
        assert_eq!(lines("First line\\nSecond line"), 2);
        assert_eq!(lines("Short"), 1);
        assert!(lines("A long sentence that cannot stand in one line of a box this narrow") > 1);
    }

    #[test]
    fn letters_are_painted_where_they_stand() {
        let mut l = Letters::new(vec![]);
        let g = l.line("Hi", 40.0);
        let mut px = vec![0u8; 100 * 60 * 4];
        l.paint(&mut px, 100, &g, &[([20.0, 5.0], [255, 0, 0, 255])]);
        let lit = |x: usize, y: usize| px[(y * 100 + x) * 4] > 128;
        let xs: Vec<usize> = (0..100).filter(|x| (0..60).any(|y| lit(*x, y))).collect();
        assert!(xs[0] >= 20 && *xs.last().unwrap() as f32 <= 20.0 + g.size().x, "{xs:?}");
        // Off the edge is cut, not a crash.
        l.paint(&mut px, 100, &g, &[([-15.0, 50.0], [255; 4])]);
    }
}
