//! Pictures scripts paint cell by cell for one player's screen
//! (`game.canvas`, `game.paint`): maps that fill in as a player explores,
//! minimaps, banners, graphs. A screen shows one with a Glass `canvas`
//! element. Only what changed goes to the player.

use std::collections::BTreeMap;

use base64::Engine;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Most cells on a side.
pub const MAX_SIDE: usize = 1024;
/// Most canvases one player may have.
pub const MAX_CANVASES: usize = 16;

/// One canvas: colours as 0xRRGGBBAA, row by row from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Canvas {
    pub w: usize,
    pub h: usize,
    /// Drawn smooth (blended between cells) rather than sharp squares.
    pub smooth: bool,
    pub cells: Vec<u32>,
    /// Cells changed since the player was last told, or None: tell it all.
    changed: Option<Vec<u32>>,
}

impl Canvas {
    pub fn new(w: usize, h: usize, fill: u32, smooth: bool) -> Self {
        Self {
            w,
            h,
            smooth,
            cells: vec![fill; w * h],
            changed: None,
        }
    }

    /// Set one cell; false when it is outside.
    pub fn set(&mut self, x: i64, y: i64, c: u32) -> bool {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return false;
        }
        let i = y as usize * self.w + x as usize;
        if self.cells[i] != c {
            self.cells[i] = c;
            if let Some(ch) = &mut self.changed {
                ch.push(i as u32);
                // Past a quarter of the cells, all of it costs less.
                if ch.len() > self.cells.len() / 4 {
                    self.changed = None;
                }
            }
        }
        true
    }

    /// Whether there is news for the player.
    pub fn dirty(&self) -> bool {
        self.changed.as_ref().is_none_or(|c| !c.is_empty())
    }

    /// What the player is told, and from now on nothing until it changes.
    pub fn news(&mut self, name: &str) -> CanvasNews {
        let out = match self.changed.take() {
            None => CanvasNews {
                name: name.into(),
                size: Some([self.w as u32, self.h as u32]),
                smooth: self.smooth,
                all: Some(pack(&self.cells)),
                cells: Vec::new(),
                gone: false,
            },
            Some(mut ch) => {
                ch.sort_unstable();
                ch.dedup();
                CanvasNews {
                    name: name.into(),
                    size: None,
                    smooth: self.smooth,
                    all: None,
                    cells: ch.into_iter().map(|i| [i, self.cells[i as usize]]).collect(),
                    gone: false,
                }
            }
        };
        self.changed = Some(Vec::new());
        out
    }

    /// Tell it all again (a player who joined again).
    pub fn resend(&mut self) {
        self.changed = None;
    }
}

/// Colours as base64 of their bytes, R G B A each.
fn pack(cells: &[u32]) -> String {
    let bytes: Vec<u8> = cells.iter().flat_map(|c| c.to_be_bytes()).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// What changed on a canvas since the player was last told.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CanvasNews {
    pub name: String,
    /// Width and height in cells, when it is new or changed size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[u32; 2]>,
    #[serde(default)]
    pub smooth: bool,
    /// Every cell, as base64 of R G B A bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<String>,
    /// Cells that changed: [index, 0xRRGGBBAA].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<[u32; 2]>,
    /// It was removed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// A canvas as a player's program keeps it: RGBA bytes to draw, and a
/// count that goes up when they change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub w: usize,
    pub h: usize,
    pub smooth: bool,
    pub rgba: Vec<u8>,
    pub version: u64,
}

/// Apply what the server said to the canvases a player has.
pub fn apply(have: &mut BTreeMap<String, Shown>, news: &[CanvasNews]) {
    for n in news {
        if n.gone {
            have.remove(&n.name);
            continue;
        }
        let c = have.entry(n.name.clone()).or_default();
        if let Some([w, h]) = n.size {
            c.w = (w as usize).min(MAX_SIDE);
            c.h = (h as usize).min(MAX_SIDE);
            c.rgba = vec![0; c.w * c.h * 4];
        }
        c.smooth = n.smooth;
        if let Some(all) = &n.all
            && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(all)
            && bytes.len() == c.rgba.len()
        {
            c.rgba = bytes;
        }
        for &[i, colour] in &n.cells {
            let i = i as usize * 4;
            if i + 4 <= c.rgba.len() {
                c.rgba[i..i + 4].copy_from_slice(&colour.to_be_bytes());
            }
        }
        c.version += 1;
    }
}

/// The name a screen's pictures know a canvas by.
pub fn picture_name(name: &str) -> String {
    format!("canvas:{name}")
}

/// A canvas as a picture: sharp ones are blown up so that each cell
/// stays a crisp square when drawn bigger (up to 1024 pixels a side).
pub fn picture(c: &Shown) -> (u32, u32, Vec<u8>) {
    if c.smooth || c.w == 0 || c.h == 0 {
        return (c.w as u32, c.h as u32, c.rgba.clone());
    }
    let k = (1024 / c.w.max(c.h)).clamp(1, 8);
    let (w, h) = (c.w * k, c.h * k);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let s = ((y / k) * c.w + x / k) * 4;
            let d = (y * w + x) * 4;
            out[d..d + 4].copy_from_slice(&c.rgba[s..s + 4]);
        }
    }
    (w as u32, h as u32, out)
}

/// A grey checker standing in for a canvas a preview has not got.
pub fn checker() -> Shown {
    let (w, h) = (16, 16);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let v = if (x / 4 + y / 4) % 2 == 0 { 90 } else { 130 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Shown {
        w,
        h,
        smooth: false,
        rgba,
        version: 1,
    }
}

/// "#rrggbb" or "#rrggbbaa" as 0xRRGGBBAA.
pub fn colour(s: &str) -> Option<u32> {
    let c = crate::marks::parse_color(s)?;
    Some(u32::from_be_bytes(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_are_sent() {
        let mut c = Canvas::new(256, 256, 0x000000ff, false);
        let first = c.news("map");
        assert_eq!(first.size, Some([256, 256]));
        let mut shown = BTreeMap::new();
        apply(&mut shown, &[first]);
        assert!(!c.dirty());
        assert!(c.set(3, 2, 0xff0000ff));
        assert!(!c.set(256, 0, 0));
        let n = c.news("map");
        assert_eq!((n.all.is_none(), n.cells.clone()), (true, vec![[2 * 256 + 3, 0xff0000ff]]));
        let bytes = serde_json::to_vec(&n).unwrap().len();
        assert!(bytes < 100, "{bytes} bytes for one cell");
        apply(&mut shown, &[n]);
        let s = &shown["map"];
        assert_eq!(&s.rgba[(2 * 256 + 3) * 4..(2 * 256 + 3) * 4 + 4], &[255, 0, 0, 255]);
        assert_eq!(s.version, 2);
        let (w, h, px) = picture(s);
        assert_eq!((w, h), (1024, 1024));
        assert_eq!(&px[((2 * 4 + 1) * 1024 + 3 * 4 + 2) * 4..][..4], &[255, 0, 0, 255]);
    }
}
