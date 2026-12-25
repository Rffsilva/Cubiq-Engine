//! Letters: the fonts that come with the language, the sheet of letter
//! outlines (as distances, so one copy is sharp at any size, can carry an
//! outline and glow), and how wide words are.

use std::collections::HashMap;

macro_rules! fonts { ($($n:literal),* $(,)?) => { &[$(($n, include_bytes!(concat!("../fonts/", $n, ".ttf")))),*] } }

/// Fonts by the name a screen uses.
pub const FONTS: &[(&str, &[u8])] = fonts![
    "barlow",
    "barlow-bold",
    "condensed",
    "condensed-bold",
    "condensed-slant",
    "rajdhani",
    "rajdhani-bold",
    "chakra",
    "chakra-bold",
    "orbitron",
    "tech-mono",
    "bebas",
    "anton",
    "oswald",
    "teko",
    "russo",
    "bangers",
    "cinzel",
    "marcellus",
    "garamond",
    "uncial",
    "almendra",
    "fredoka",
    "lilita",
    "pixelify",
    "silkscreen",
    "press-start",
    "vt323",
    "kreon",
    "alegreya",
];

const ICONS: &[u8] = include_bytes!("../fonts/icons.ttf");
const ICON_NAMES: &str = include_str!("../fonts/icons.txt");

/// Names of the icons, sorted.
pub fn icon_names() -> impl Iterator<Item = &'static str> {
    ICON_NAMES.lines().filter_map(|l| l.split(' ').next())
}

/// The letter an icon is in the icon font.
pub fn icon(name: &str) -> Option<char> {
    static MAP: std::sync::OnceLock<HashMap<&str, char>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| {
        ICON_NAMES
            .lines()
            .filter_map(|l| {
                let (n, c) = l.split_once(' ')?;
                Some((n, char::from_u32(u32::from_str_radix(c, 16).ok()?)?))
            })
            .collect()
    })
    .get(name)
    .copied()
}

/// Letters are kept this many pixels to the em, with this much room round
/// them for outlines and glow.
const EM: f32 = 72.0;
const ROOM: f32 = 14.0;
pub const SHEET: usize = 2048;

/// A font: which, in the order of [`Fonts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Font(pub u16);

struct Face {
    face: ttf_parser::Face<'static>,
    /// Down from the top of a line to the feet of the letters, height of
    /// capitals, in ems.
    ascent: f32,
    descent: f32,
    caps: f32,
    kerning: std::sync::Mutex<HashMap<(u16, u16), f32>>,
}

/// The fonts screens may use: the language's own, then a game's.
pub struct Fonts {
    names: HashMap<String, Font>,
    faces: Vec<Face>,
    /// Tried for letters a font lacks.
    spare: Vec<Font>,
    icons: Font,
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fonts({})", self.faces.len())
    }
}

impl Fonts {
    /// `own`: a game's fonts by name (used before the built-in ones of the
    /// same name). `spare`: fonts to try for letters no other has (symbols).
    pub fn new(own: Vec<(String, Vec<u8>)>, spare: Vec<Vec<u8>>) -> Self {
        let mut f = Self {
            names: HashMap::new(),
            faces: Vec::new(),
            spare: Vec::new(),
            icons: Font(0),
        };
        for (n, b) in FONTS {
            f.add(n, b);
        }
        f.icons = f.add("icons", ICONS).expect("the icon font reads");
        for (n, b) in own {
            // Fonts live as long as the program: a game has a handful.
            if let Some(i) = f.add(&n, Box::leak(b.into_boxed_slice())) {
                f.spare.push(i);
            }
        }
        for b in spare {
            if let Some(i) = f.add("", Box::leak(b.into_boxed_slice())) {
                f.spare.push(i);
            }
        }
        let plain = f.names["barlow"];
        f.spare.push(plain);
        f
    }

    fn add(&mut self, name: &str, bytes: &'static [u8]) -> Option<Font> {
        let mut face = ttf_parser::Face::parse(bytes, 0).ok()?;
        if face.is_variable() {
            // The bundled variable font (Orbitron) is wanted bold.
            face.set_variation(ttf_parser::Tag::from_bytes(b"wght"), 700.0);
        }
        let em = face.units_per_em() as f32;
        let caps = face
            .capital_height()
            .filter(|c| *c > 0)
            .map(|c| c as f32 / em)
            .or_else(|| {
                let b = face.glyph_bounding_box(face.glyph_index('H')?)?;
                Some(b.y_max as f32 / em)
            })
            .unwrap_or(0.7);
        let i = Font(self.faces.len() as u16);
        self.faces.push(Face {
            ascent: face.ascender() as f32 / em,
            descent: -face.descender() as f32 / em,
            caps,
            face,
            kerning: Default::default(),
        });
        if !name.is_empty() {
            self.names.insert(name.to_lowercase(), i);
        }
        Some(i)
    }

    pub fn find(&self, name: &str) -> Option<Font> {
        self.names.get(name).copied()
    }

    pub fn icons(&self) -> Font {
        self.icons
    }

    /// Height of capitals, share of the size.
    pub fn caps(&self, f: Font) -> f32 {
        self.faces[f.0 as usize].caps
    }

    /// The font and glyph a letter is drawn with.
    pub fn glyph(&self, f: Font, c: char) -> Option<(Font, u16)> {
        std::iter::once(f)
            .chain(self.spare.iter().copied())
            .find_map(|f| self.faces[f.0 as usize].face.glyph_index(c).map(|g| (f, g.0)))
    }

    fn advance(&self, f: Font, g: u16) -> f32 {
        let face = &self.faces[f.0 as usize].face;
        face.glyph_hor_advance(ttf_parser::GlyphId(g)).unwrap_or(0) as f32 / face.units_per_em() as f32
    }

    /// How much closer two letters stand, in ems.
    fn kern(&self, f: Font, a: u16, b: u16) -> f32 {
        let face = &self.faces[f.0 as usize];
        if let Some(k) = face.kerning.lock().unwrap().get(&(a, b)) {
            return *k;
        }
        let k = pair_kerning(&face.face, a, b) / face.face.units_per_em() as f32;
        face.kerning.lock().unwrap().insert((a, b), k);
        k
    }

    /// Break text into lines no wider than `width` and place its letters.
    /// `track`: extra room between letters, in ems; `lead`: line height, in
    /// sizes.
    pub fn lay(&self, text: &str, f: Font, size: f32, track: f32, lead: f32, width: f32) -> Words {
        let mut out = Words {
            size,
            line: size * lead,
            ..Default::default()
        };
        let face = &self.faces[f.0 as usize];
        // Capitals sit in the middle of their line.
        let base = size * lead * 0.5 + size * face.caps * 0.5;
        let _ = (face.ascent, face.descent);
        let mut n = 0;
        for para in text.split('\n') {
            let mut line: Vec<Letter> = Vec::new();
            let mut x = 0.0f32;
            let mut last: Option<(Font, u16)> = None;
            let mut word = 0usize; // where the current word starts in `line`
            let mut chars = para.chars().peekable();
            while let Some(c) = chars.next() {
                n += 1;
                let Some((gf, g)) = self
                    .glyph(f, c)
                    .or_else(|| self.glyph(f, '\u{25A1}'))
                    .or_else(|| self.glyph(f, '?'))
                else {
                    continue;
                };
                if let Some((lf, lg)) = last
                    && lf == gf
                {
                    x += self.kern(gf, lg, g) * size;
                }
                let adv = (self.advance(gf, g) + track) * size;
                if c == ' ' {
                    x += adv;
                    word = line.len();
                    last = Some((gf, g));
                    continue;
                }
                if x + adv - track * size > width && !line.is_empty() {
                    // Break before the word, or inside one that fills a line
                    // by itself (and anywhere in scripts without spaces).
                    let at = if word > 0 && !wide(c) { word } else { line.len() };
                    let rest = line.split_off(at);
                    out.push(line, base);
                    let from = rest.first().map_or(x, |l| l.x);
                    line = rest.into_iter().map(|l| Letter { x: l.x - from, ..l }).collect();
                    x -= from;
                    word = 0;
                }
                line.push(Letter {
                    font: gf,
                    glyph: g,
                    x,
                    y: 0.0,
                    end: x + adv - track * size,
                    n: n - 1,
                });
                x += adv;
                last = Some((gf, g));
            }
            out.push(line, base);
            // The line break.
            n += 1;
        }
        out.height = out.lines.len() as f32 * out.line;
        out
    }
}

fn wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFF60)
}

fn pair_kerning(face: &ttf_parser::Face<'static>, a: u16, b: u16) -> f32 {
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
    let (a, b) = (ttf_parser::GlyphId(a), ttf_parser::GlyphId(b));
    let Some(gpos) = face.tables().gpos else {
        let Some(kern) = face.tables().kern else { return 0.0 };
        return kern
            .subtables
            .into_iter()
            .filter(|t| t.horizontal && !t.variable)
            .find_map(|t| t.glyphs_kerning(a, b))
            .unwrap_or(0) as f32;
    };
    // Only the lookups the "kern" feature names.
    let mut sum = 0.0;
    for feature in gpos.features {
        if feature.tag != ttf_parser::Tag::from_bytes(b"kern") {
            continue;
        }
        for i in feature.lookup_indices {
            let Some(l) = gpos.lookups.get(i) else { continue };
            for s in 0..l.subtables.len() {
                let Some(PositioningSubtable::Pair(p)) = l.subtables.get::<PositioningSubtable>(s) else {
                    continue;
                };
                let Some(first) = p.coverage().get(a) else { continue };
                match p {
                    PairAdjustment::Format1 { sets, .. } => {
                        if let Some((v, _)) = sets.get(first).and_then(|s| s.get(b)) {
                            sum += v.x_advance as f32;
                            break;
                        }
                    }
                    PairAdjustment::Format2 { classes, matrix, .. } => {
                        if let Some((v, _)) = matrix.get((classes.0.get(a), classes.1.get(b))) {
                            sum += v.x_advance as f32;
                        }
                        break;
                    }
                }
            }
        }
        // Every script lists the same lookups.
        break;
    }
    sum
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    pub font: Font,
    pub glyph: u16,
    /// From the start of its line, and the feet of the letters from the top.
    pub x: f32,
    pub y: f32,
    /// Where it ends.
    pub end: f32,
    /// Which character of the text it is.
    pub n: usize,
}

/// Text broken into lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub lines: Vec<(f32, Vec<Letter>)>,
    pub width: f32,
    pub height: f32,
    pub line: f32,
    pub size: f32,
}

impl Words {
    fn push(&mut self, mut letters: Vec<Letter>, base: f32) {
        let y = self.lines.len() as f32 * self.line + base;
        letters.iter_mut().for_each(|l| l.y = y);
        let w = letters.last().map_or(0.0, |l| l.end);
        self.width = self.width.max(w);
        self.lines.push((w, letters));
    }

    pub fn letters(&self) -> usize {
        self.lines.iter().map(|l| l.1.len()).sum()
    }
}

/// Where a letter is in the sheet.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// Left, top, right, bottom, pixels of the sheet.
    pub uv: [f32; 4],
    /// Left and top from the letter's origin, width and height, in ems.
    pub at: [f32; 4],
}

/// The sheet of letters drawn so far, one byte a pixel: 128 on the outline,
/// more inside.
pub struct Sheet {
    pub px: Vec<u8>,
    cells: HashMap<(Font, u16), Option<Cell>>,
    /// Next free place and the height of this row.
    pen: [usize; 3],
    /// Goes up when anything was added.
    pub version: u64,
}

impl std::fmt::Debug for Sheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sheet({} letters)", self.cells.len())
    }
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            px: vec![0; SHEET * SHEET],
            cells: HashMap::new(),
            pen: [0; 3],
            version: 1,
        }
    }
}

/// Room round letters, in ems: outlines and glows can be this wide.
pub const REACH: f32 = ROOM / EM;

impl Sheet {
    /// Forget everything when the sheet is nearly full: call between frames.
    pub fn tidy(&mut self) {
        if self.pen[1] > SHEET - 300 {
            *self = Self {
                version: self.version + 1,
                ..Default::default()
            };
        }
    }

    pub fn cell(&mut self, fonts: &Fonts, font: Font, glyph: u16) -> Option<Cell> {
        if let Some(c) = self.cells.get(&(font, glyph)) {
            return *c;
        }
        let c = self.make(fonts, font, glyph);
        self.cells.insert((font, glyph), c);
        c
    }

    fn make(&mut self, fonts: &Fonts, font: Font, glyph: u16) -> Option<Cell> {
        let face = &fonts.faces[font.0 as usize].face;
        let k = EM / face.units_per_em() as f32;
        let mut o = Outline::default();
        o.k = k;
        face.outline_glyph(ttf_parser::GlyphId(glyph), &mut o)?;
        if o.lines.is_empty() {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for l in &o.lines {
            x0 = x0.min(l[0]).min(l[2]);
            x1 = x1.max(l[0]).max(l[2]);
            y0 = y0.min(l[1]).min(l[3]);
            y1 = y1.max(l[1]).max(l[3]);
        }
        let (x0, y0) = ((x0 - ROOM).floor(), (y0 - ROOM).floor());
        let (w, h) = ((x1 + ROOM - x0).ceil() as usize, (y1 + ROOM - y0).ceil() as usize);
        if w + 2 > SHEET {
            return None;
        }
        if self.pen[0] + w + 1 > SHEET {
            self.pen = [0, self.pen[1] + self.pen[2] + 1, 0];
        }
        if self.pen[1] + h + 1 > SHEET {
            return None;
        }
        let (px, py) = (self.pen[0], self.pen[1]);
        for y in 0..h {
            for x in 0..w {
                let (qx, qy) = (x0 + x as f32 + 0.5, y0 + y as f32 + 0.5);
                let (mut best, mut wind) = (f32::MAX, 0i32);
                for l in &o.lines {
                    let (ex, ey, vx, vy) = (l[2] - l[0], l[3] - l[1], qx - l[0], qy - l[1]);
                    let t = ((vx * ex + vy * ey) / (ex * ex + ey * ey).max(1e-9)).clamp(0.0, 1.0);
                    let (dx, dy) = (vx - ex * t, vy - ey * t);
                    best = best.min(dx * dx + dy * dy);
                    if (l[1] <= qy) != (l[3] <= qy) {
                        let side = ex * vy - ey * vx;
                        if l[1] <= qy && side > 0.0 {
                            wind += 1;
                        } else if l[1] > qy && side < 0.0 {
                            wind -= 1;
                        }
                    }
                }
                let d = best.sqrt() * if wind != 0 { 1.0 } else { -1.0 };
                self.px[(py + y) * SHEET + px + x] = ((d / ROOM * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        self.pen[0] += w + 1;
        self.pen[2] = self.pen[2].max(h);
        self.version += 1;
        Some(Cell {
            uv: [px as f32, py as f32, (px + w) as f32, (py + h) as f32],
            at: [x0 / EM, y0 / EM, w as f32 / EM, h as f32 / EM],
        })
    }

    /// Smoothly between the four pixels round a place, 0 to 1.
    pub fn read(&self, u: f32, v: f32) -> f32 {
        let (u, v) = ((u - 0.5).clamp(0.0, SHEET as f32 - 1.0), (v - 0.5).clamp(0.0, SHEET as f32 - 1.0));
        let (x, y) = (u as usize, v as usize);
        let (fx, fy) = (u - x as f32, v - y as f32);
        let g = |x: usize, y: usize| self.px[y.min(SHEET - 1) * SHEET + x.min(SHEET - 1)] as f32 / 255.0;
        (g(x, y) * (1.0 - fx) + g(x + 1, y) * fx) * (1.0 - fy) + (g(x, y + 1) * (1.0 - fx) + g(x + 1, y + 1) * fx) * fy
    }
}

/// Outline as short straight lines, y down.
#[derive(Default)]
struct Outline {
    k: f32,
    lines: Vec<[f32; 4]>,
    start: [f32; 2],
    at: [f32; 2],
}

impl Outline {
    fn to(&mut self, x: f32, y: f32) {
        if self.at != [x, y] {
            self.lines.push([self.at[0], self.at[1], x, y]);
        }
        self.at = [x, y];
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = [x * self.k, -y * self.k];
        self.at = self.start;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to(x * self.k, -y * self.k);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at, [x1 * self.k, -y1 * self.k], [x * self.k, -y * self.k]);
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            self.to(
                a[0] * u * u + b[0] * 2.0 * u * t + c[0] * t * t,
                a[1] * u * u + b[1] * 2.0 * u * t + c[1] * t * t,
            );
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let k = self.k;
        let (a, b, c, d) = (self.at, [x1 * k, -y1 * k], [x2 * k, -y2 * k], [x * k, -y * k]);
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let u = 1.0 - t;
            let f = |i: usize| a[i] * u * u * u + b[i] * 3.0 * u * u * t + c[i] * 3.0 * u * t * t + d[i] * t * t * t;
            self.to(f(0), f(1));
        }
    }
    fn close(&mut self) {
        let [x, y] = self.start;
        self.to(x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_and_icon_reads() {
        let f = Fonts::new(vec![], vec![]);
        for (n, _) in FONTS {
            let font = f.find(n).unwrap();
            assert_eq!(f.glyph(font, 'A').unwrap().0, font, "{n}");
            assert!((0.4..1.2).contains(&f.caps(font)), "{n} {}", f.caps(font));
        }
        for n in icon_names() {
            assert_eq!(f.glyph(f.icons(), icon(n).unwrap()).unwrap().0, f.icons(), "{n}");
        }
    }

    #[test]
    fn words_break_and_kern() {
        let f = Fonts::new(vec![], vec![]);
        let b = f.find("barlow").unwrap();
        let one = f.lay("hello big world", b, 20.0, 0.0, 1.2, 1e9);
        assert_eq!(one.lines.len(), 1);
        let two = f.lay("hello big world", b, 20.0, 0.0, 1.2, one.width * 0.7);
        assert_eq!(two.lines.len(), 2);
        assert!(two.width <= one.width * 0.7);
        assert_eq!(two.letters(), one.letters());
        assert_eq!(f.lay("a\nb", b, 20.0, 0.0, 1.2, 1e9).lines.len(), 2);
        let (av, a, v) = (
            f.lay("AV", b, 100.0, 0.0, 1.2, 1e9).width,
            f.lay("A", b, 100.0, 0.0, 1.2, 1e9).width,
            f.lay("V", b, 100.0, 0.0, 1.2, 1e9).width,
        );
        assert!(av < a + v - 1.0, "{av} {a} {v}");
    }
}
