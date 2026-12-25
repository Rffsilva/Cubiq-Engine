//! Block letters, for signs, labels and number plates.

use glam::{Vec2, Vec3};

/// Each letter in a box from 0,0 to 1,1 for the middle of its strokes: how
/// wide it is against its height, and its strokes, apart by `;`. A stroke
/// that starts with `r` goes round its corners.
const GLYPHS: &[(char, f32, &str)] = &[
    ('A', 0.72, "0,0 .5,1 1,0;.17,.3 .83,.3"),
    ('B', 0.62, "0,0 0,1;r0,1 .94,1 .94,.52 0,.52;r0,.52 1,.52 1,0 0,0"),
    ('C', 0.62, "r1,.74 1,1 0,1 0,0 1,0 1,.26"),
    ('D', 0.64, "0,0 0,1;r0,1 1,1 1,0 0,0"),
    ('E', 0.54, "1,1 0,1 0,0 1,0;0,.52 .86,.52"),
    ('F', 0.52, "1,1 0,1 0,0;0,.5 .86,.5"),
    ('G', 0.64, "r1,.76 1,1 0,1 0,0 1,0 1,.46;1,.46 .52,.46"),
    ('H', 0.64, "0,0 0,1;1,0 1,1;0,.5 1,.5"),
    ('I', 0.0, "0,0 0,1"),
    ('J', 0.52, "r1,1 1,0 0,0 0,.3"),
    ('K', 0.66, "0,0 0,1;1,1 0,.36;.3,.55 1,0"),
    ('L', 0.52, "0,1 0,0 1,0"),
    ('M', 0.82, "0,0 0,1 .5,.2 1,1 1,0"),
    ('N', 0.66, "0,0 0,1 1,0 1,1"),
    ('O', 0.66, "r0,.5 0,1 1,1 1,0 0,0 0,.5"),
    ('P', 0.6, "0,0 0,1;r0,1 1,1 1,.44 0,.44"),
    ('Q', 0.66, "r0,.5 0,1 1,1 1,0 0,0 0,.5;.56,.34 1,-.04"),
    ('R', 0.63, "0,0 0,1;r0,1 .96,1 .96,.46 0,.46;.42,.46 1,0"),
    ('S', 0.6, "r1,.76 1,1 0,1 0,.52 1,.52 1,0 0,0 0,.24"),
    ('T', 0.62, "0,1 1,1;.5,1 .5,0"),
    ('U', 0.64, "r0,1 0,0 1,0 1,1"),
    ('V', 0.7, "0,1 .5,0 1,1"),
    ('W', 1.0, "0,1 .25,0 .5,.85 .75,0 1,1"),
    ('X', 0.68, "0,0 1,1;0,1 1,0"),
    ('Y', 0.68, "0,1 .5,.44 1,1;.5,.44 .5,0"),
    ('Z', 0.6, "0,1 1,1 0,0 1,0"),
    ('0', 0.58, "r0,.5 0,1 1,1 1,0 0,0 0,.5"),
    ('1', 0.36, "0,.74 1,1 1,0"),
    ('2', 0.58, "r0,.74 0,1 1,1 1,.55 0,0;0,0 1,0"),
    ('3', 0.58, "r0,.78 0,1 .96,1 .96,.53 .3,.53;r.3,.53 1,.53 1,0 0,0 0,.22"),
    ('4', 0.64, "1,.27 0,.27 .74,1 .74,0"),
    ('5', 0.58, "1,1 .06,1 .06,.58;r.06,.58 1,.58 1,0 0,0 0,.22"),
    ('6', 0.58, "r.96,.8 .96,1 0,1 0,0 1,0 1,.57 0,.57"),
    ('7', 0.56, "0,1 1,1 .3,0"),
    (
        '8',
        0.58,
        "r.04,.76 .04,1 .96,1 .96,.53 .04,.53 .04,.76;r0,.26 0,.53 1,.53 1,0 0,0 0,.26",
    ),
    ('9', 0.58, "r.04,.2 .04,0 1,0 1,1 0,1 0,.43 1,.43"),
    ('.', 0.0, "0,0 0,0"),
    (',', 0.0, "0,0 0,-.16"),
    (':', 0.0, "0,.1 0,.1;0,.7 0,.7"),
    (';', 0.0, "0,.1 0,-.08;0,.7 0,.7"),
    ('!', 0.0, "0,1 0,.34;0,0 0,0"),
    ('?', 0.54, "r0,.76 0,1 1,1 1,.56 .5,.5 .5,.3;.5,0 .5,0"),
    ('\'', 0.0, "0,1 0,.76"),
    ('-', 0.4, "0,.48 1,.48"),
    ('_', 0.6, "0,0 1,0"),
    ('+', 0.62, ".5,.16 .5,.84;0,.5 1,.5"),
    ('=', 0.54, "0,.32 1,.32;0,.68 1,.68"),
    ('/', 0.5, "0,0 1,1"),
    ('\\', 0.5, "0,1 1,0"),
    ('&', 0.72, "r1,0 .12,.7 .12,1 .74,1 .74,.68 0,.42 0,0 .72,0 1,.44"),
    ('#', 0.76, ".26,0 .36,1;.66,0 .76,1;0,.32 1,.32;0,.68 1,.68"),
    (
        '%',
        0.9,
        ".16,0 .84,1;r0,.8 0,1 .3,1 .3,.6 0,.6 0,.8;r.7,.2 .7,.4 1,.4 1,0 .7,0 .7,.2",
    ),
    ('(', 0.34, "r1,1 0,.8 0,.2 1,0"),
    (')', 0.34, "r0,1 1,.8 1,.2 0,0"),
    ('<', 0.52, "1,.86 0,.5 1,.14"),
    ('>', 0.52, "0,.86 1,.5 0,.14"),
    ('*', 0.5, ".5,1 .5,.5;.05,.88 .95,.62;.05,.62 .95,.88"),
    ('$', 0.6, "r1,.76 1,1 0,1 0,.52 1,.52 1,0 0,0 0,.24;.5,1.12 .5,-.12"),
];

/// The letters there are.
pub fn known() -> String {
    GLYPHS.iter().map(|g| g.0).collect()
}

#[derive(Clone, Debug)]
struct Stroke {
    mid: Vec2,
    way: Vec2,
    /// Half its length.
    long: f32,
}

#[derive(Clone, Debug)]
struct Glyph {
    lo: Vec2,
    hi: Vec2,
    strokes: Vec<Stroke>,
}

/// A line of letters around 0: read along x, up is y, towards the reader z.
#[derive(Clone, Debug)]
pub struct Letters {
    glyphs: Vec<Glyph>,
    /// Half as wide as a stroke, half as deep as the letters.
    pub half: f32,
    pub deep: f32,
    bevel: f32,
    lo: Vec2,
    hi: Vec2,
    words: String,
    /// Height of a letter.
    pub height: f32,
}

/// Letters of small squares, five high, for signs with few voxels: rows from
/// the top, the bits of each digit from left to right.
const SQUARES: &[(char, u8, &str)] = &[
    ('A', 3, "25755"),
    ('B', 3, "65656"),
    ('C', 3, "34443"),
    ('D', 3, "65556"),
    ('E', 3, "74647"),
    ('F', 3, "74644"),
    ('G', 3, "34553"),
    ('H', 3, "55755"),
    ('I', 1, "11111"),
    ('J', 3, "11152"),
    ('K', 3, "55655"),
    ('L', 3, "44447"),
    ('M', 3, "57755"),
    ('N', 3, "65555"),
    ('O', 3, "25552"),
    ('P', 3, "65644"),
    ('Q', 3, "25573"),
    ('R', 3, "65655"),
    ('S', 3, "34216"),
    ('T', 3, "72222"),
    ('U', 3, "55557"),
    ('V', 3, "55552"),
    ('W', 3, "55775"),
    ('X', 3, "55255"),
    ('Y', 3, "55222"),
    ('Z', 3, "71247"),
    ('0', 3, "75557"),
    ('1', 3, "26227"),
    ('2', 3, "71747"),
    ('3', 3, "71317"),
    ('4', 3, "55711"),
    ('5', 3, "74717"),
    ('6', 3, "74757"),
    ('7', 3, "71122"),
    ('8', 3, "75757"),
    ('9', 3, "75717"),
    ('.', 1, "00001"),
    (',', 1, "00011"),
    (':', 1, "01010"),
    (';', 1, "01011"),
    ('!', 1, "11101"),
    ('?', 3, "71202"),
    ('\'', 1, "11000"),
    ('-', 3, "00700"),
    ('_', 3, "00007"),
    ('+', 3, "02720"),
    ('=', 3, "07070"),
    ('/', 3, "11244"),
    ('\\', 3, "44211"),
    ('&', 3, "25253"),
    ('#', 3, "57575"),
    ('%', 3, "51245"),
    ('(', 2, "12221"),
    (')', 2, "21112"),
    ('<', 3, "12421"),
    ('>', 3, "42124"),
    ('*', 3, "52500"),
    ('$', 3, "36236"),
];

/// Letters that read better wider, where there is room: rows from the top.
const WIDER: &[(char, u8, [u8; 5])] = &[
    ('M', 5, [17, 27, 21, 17, 17]),
    ('W', 5, [17, 17, 21, 27, 17]),
    ('N', 4, [9, 13, 11, 9, 9]),
];

/// How letters are drawn. Lengths in metres.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    pub height: f32,
    pub thick: f32,
    /// Width of a stroke, and the gap between letters, as a share of the height.
    pub bold: f32,
    pub space: f32,
    /// Squeezes or stretches the line to this length.
    pub width: Option<f32>,
    pub bevel: f32,
}

/// Rounds the corners of a line, as far as its pieces are long.
fn bend(p: &[Vec2]) -> Vec<Vec2> {
    let mut out = vec![p[0]];
    let last = p.len() - 1;
    for i in 1..last {
        let (a, b, c) = (p[i - 1], p[i], p[i + 1]);
        let share = |other: usize, d: f32| if other == 0 || other == last { d * 0.92 } else { d * 0.5 };
        let r = share(i - 1, a.distance(b)).min(share(i + 1, b.distance(c)));
        let (from, to) = (b + (a - b).normalize_or_zero() * r, b + (c - b).normalize_or_zero() * r);
        let (f, t) = (from.lerp(b, 0.552), to.lerp(b, 0.552));
        for k in 0..=6 {
            let k = k as f32 / 6.0;
            let u = 1.0 - k;
            out.push(from * (u * u * u) + f * (3.0 * u * u * k) + t * (3.0 * u * k * k) + to * (k * k * k));
        }
    }
    out.push(p[last]);
    out.dedup_by(|a, b| a.distance(*b) < 1e-5);
    out
}

impl Letters {
    pub fn new(text: &str, hand: Hand) -> Result<Letters, String> {
        let b = hand.bold;
        let mut found = Vec::new();
        for c in text.chars() {
            let c = c.to_uppercase().next().unwrap_or(c);
            let g = GLYPHS.iter().find(|g| g.0 == c);
            if g.is_none() && c != ' ' {
                return Err(format!("there is no letter '{c}'; there are: {} and space", known()));
            }
            found.push(g);
        }
        if found.iter().all(|g| g.is_none()) {
            return Err("there is nothing to write".into());
        }
        let wide = |g: &Option<&(char, f32, &str)>, k: f32| g.map_or(0.36 * k, |g| (g.1 * k).max(b));
        let gaps = found.len() as f32 - 1.0;
        let total = |k: f32| found.iter().map(|g| wide(g, k)).sum::<f32>() + gaps * hand.space * k;
        let mut k = 1.0;
        if let Some(w) = hand.width {
            let want = w / hand.height;
            if total(0.25) > want {
                return Err(format!(
                    "\"{text}\" does not fit in {w} m at this height: give more width, or less height"
                ));
            }
            let (mut lo, mut hi) = (0.25, 100.0);
            for _ in 0..40 {
                k = (lo + hi) * 0.5;
                if total(k) > want { hi = k } else { lo = k }
            }
        }
        let h = hand.height;
        let mut x = -total(k) * 0.5;
        let mut glyphs: Vec<Glyph> = Vec::new();
        for g in &found {
            let w = wide(g, k);
            if let Some(g) = g {
                let at = |p: Vec2| Vec2::new(x + b * 0.5 + p.x * (w - b), b * 0.5 + p.y * (1.0 - b) - 0.5) * h;
                glyphs.push(glyph(g.2, at, b * h * 0.5));
            }
            x += w + hand.space * k;
        }
        let ends = |a: (Vec2, Vec2), g: &Glyph| (a.0.min(g.lo), a.1.max(g.hi));
        let (lo, hi) = glyphs.iter().fold((Vec2::MAX, Vec2::MIN), ends);
        Ok(Letters {
            glyphs,
            half: b * h * 0.5,
            deep: hand.thick * 0.5,
            bevel: hand.bevel.clamp(0.0, (hand.thick * 0.5).min(b * h * 0.4)),
            lo,
            hi,
            words: text.to_uppercase(),
            height: h,
        })
    }

    /// The same words for few voxels of size `unit`: letters five squares
    /// high where they fit in `room` times the width, else a bar for each
    /// word, as small print is drawn. `deep` is half their thickness. Also
    /// gives how many squares wide and high it is.
    pub fn squares(&self, unit: f32, room: f32, deep: f32) -> (Letters, [i32; 2]) {
        let wide = (self.hi.x - self.lo.x) / unit;
        let shape = |c: char, wider: bool| -> Option<(i32, [u8; 5])> {
            if let Some(g) = WIDER.iter().find(|g| wider && g.0 == c) {
                return Some((g.1 as i32, g.2));
            }
            let g = SQUARES.iter().find(|g| g.0 == c)?;
            let mut rows = [0; 5];
            for (r, b) in rows.iter_mut().zip(g.2.bytes()) {
                *r = b - b'0';
            }
            Some((g.1 as i32, rows))
        };
        let long = |wider: bool| self.words.chars().map(|c| shape(c, wider).map_or(2, |g| g.0) + 1).sum::<i32>() - 1;
        let fits = |wider: bool| long(wider) as f32 <= wide * room * if wider { 1.1 } else { 1.0 } + 0.5;
        let mut runs: Vec<(i32, i32, i32)> = Vec::new();
        let size = if room > 0.0 && fits(false) {
            let wider = fits(true);
            let mut x = 0;
            for c in self.words.chars() {
                let Some((n, rows)) = shape(c, wider) else {
                    x += 3;
                    continue;
                };
                for (y, row) in rows.iter().enumerate() {
                    let on = |i: i32| i < n && row >> (n - 1 - i) & 1 == 1;
                    let mut i = 0;
                    while i < n {
                        let from = i;
                        while on(i) {
                            i += 1;
                        }
                        if i > from {
                            runs.push((x + from, 4 - y as i32, i - from));
                        }
                        i += 1;
                    }
                }
                x += n + 1;
            }
            [long(wider), 5]
        } else {
            // Each word as long as it is, at least a square, with a gap.
            let all = self.words.chars().count().max(1) as f32;
            let mut x = 0.0;
            for w in self.words.split(' ') {
                let n = w.chars().count() as f32;
                let (a, b) = ((x / all * wide).round() as i32, ((x + n) / all * wide).round() as i32);
                let from = runs.last().map_or(a, |r: &(i32, i32, i32)| a.max(r.0 + r.2 + 1));
                if n > 0.0 && (from == 0 || from < b) {
                    runs.push((from, 0, (b - from).max(1)));
                }
                x += n + 1.0;
            }
            [runs.last().map_or(1, |r| r.0 + r.2), 1]
        };
        let half = Vec2::new(size[0] as f32, size[1] as f32) * unit * 0.5;
        let glyphs = runs
            .iter()
            .map(|(x, y, n)| {
                let lo = Vec2::new(*x as f32, *y as f32) * unit - half;
                let hi = lo + Vec2::new(*n as f32, 1.0) * unit;
                Glyph {
                    lo,
                    hi,
                    strokes: vec![Stroke {
                        mid: (lo + hi) * 0.5,
                        way: Vec2::X,
                        long: *n as f32 * unit * 0.5,
                    }],
                }
            })
            .collect();
        let made = Letters {
            glyphs,
            half: unit * 0.5,
            deep,
            bevel: 0.0,
            lo: -half,
            hi: half,
            ..self.clone()
        };
        (made, size)
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.lo.extend(-self.deep), self.hi.extend(self.deep))
    }

    /// The distance, or something no nearer than `most`.
    pub fn distance(&self, p: Vec3, most: f32) -> f32 {
        let q = p.truncate();
        let z = p.z.abs() - self.deep;
        let far = |lo: Vec2, hi: Vec2| (lo - q).max(q - hi).max_element();
        if far(self.lo, self.hi).max(z) >= most {
            return far(self.lo, self.hi).max(z);
        }
        let mut d = f32::MAX;
        for g in &self.glyphs {
            let out = far(g.lo, g.hi);
            if out >= d {
                continue;
            }
            for s in &g.strokes {
                let v = q - s.mid;
                let e = Vec2::new(v.dot(s.way).abs() - s.long, v.perp_dot(s.way).abs() - self.half);
                let e = e.max(Vec2::ZERO).length() + e.max_element().min(0.0);
                d = d.min(e.max(out));
            }
        }
        let (a, b) = (d + self.bevel, z + self.bevel);
        a.max(b).min(0.0) + Vec2::new(a.max(0.0), b.max(0.0)).length() - self.bevel
    }
}

/// `at`: from the letter's box to its place; `half`: of a stroke.
fn glyph(text: &str, at: impl Fn(Vec2) -> Vec2, half: f32) -> Glyph {
    let mut strokes = Vec::new();
    let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
    for s in text.split(';') {
        let (round, s) = s.strip_prefix('r').map_or((false, s), |s| (true, s));
        let raw: Vec<Vec2> = s
            .split(' ')
            .filter_map(|p| p.split_once(','))
            .filter_map(|(x, y)| Some(Vec2::new(x.parse().ok()?, y.parse().ok()?)))
            .collect();
        for p in &raw {
            lo = lo.min(at(*p) - half);
            hi = hi.max(at(*p) + half);
        }
        let p: Vec<Vec2> = raw.iter().map(|p| at(*p)).collect();
        let line = if round { bend(&p) } else { p };
        let ways: Vec<Vec2> = line.windows(2).map(|w| (w[1] - w[0]).normalize_or(Vec2::X)).collect();
        // An open end reaches the edge of the letter's box, and no farther
        // when it stops inside it.
        let end = |p: Vec2, way: Vec2| {
            let edge = |v: f32, w: f32| w > 0.3 && v >= 0.999 || w < -0.3 && v <= 0.001;
            if edge(p.x, way.x) || edge(p.y, way.y) { half } else { 0.0 }
        };
        // Pieces meet in a corner, at most as long as a square one.
        let meet = |a: Vec2, b: Vec2| (a.angle_to(b).abs() * 0.5).min(0.785).tan() * half;
        for (i, w) in line.windows(2).enumerate() {
            let dot = raw[0] == raw[raw.len() - 1] && raw.len() == 2;
            let from = match i {
                _ if dot => half,
                0 => end(raw[0], -ways[0]),
                _ => meet(ways[i - 1], ways[i]),
            };
            let to = match ways.get(i + 1) {
                _ if dot => half,
                None => end(raw[raw.len() - 1], ways[i]),
                Some(n) => meet(ways[i], *n),
            };
            let (a, b) = (w[0] - ways[i] * from, w[1] + ways[i] * to);
            strokes.push(Stroke {
                mid: (a + b) * 0.5,
                way: ways[i],
                long: a.distance(b) * 0.5,
            });
        }
    }
    Glyph { lo, hi, strokes }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hand() -> Hand {
        Hand {
            height: 1.0,
            thick: 0.2,
            bold: 0.18,
            space: 0.15,
            width: None,
            bevel: 0.0,
        }
    }

    #[test]
    fn every_letter_fills_its_height_and_an_l_is_an_l() {
        for g in GLYPHS {
            let l = Letters::new(&g.0.to_string(), hand()).unwrap();
            assert!(!l.glyphs[0].strokes.is_empty(), "{}", g.0);
            let at = |x: f32, y: f32| l.distance(Vec3::new(x, y, 0.0), f32::MAX);
            if g.0.is_ascii_alphanumeric() {
                assert!((l.hi.y - 0.5).abs() < 1e-4 && l.lo.y < -0.499, "{}", g.0);
                // Ink right at the top.
                assert!((0..100).any(|i| at(i as f32 * 0.012 - 0.6, 0.49) < 0.0), "{}", g.0);
            }
        }
        let l = Letters::new("L", hand()).unwrap();
        let at = |x: f32, y: f32| l.distance(Vec3::new(x, y, 0.0), f32::MAX);
        assert!(at(-0.2, 0.3) < 0.0 && at(0.2, -0.45) < 0.0 && at(0.1, 0.3) > 0.1);
    }

    #[test]
    fn a_line_fits_the_width_it_is_given() {
        let fit = |w: f32| Letters::new("FIRST AID", Hand { width: Some(w), ..hand() });
        let l = fit(4.0).unwrap();
        assert!((l.hi.x - l.lo.x - 4.0).abs() < 1e-3);
        assert!(fit(0.5).is_err());
        assert!(Letters::new("ñ", hand()).unwrap_err().contains("no letter 'Ñ'"));
    }
}
