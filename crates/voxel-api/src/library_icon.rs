//! Icons for starter-library items: the item's own picture on a tile with
//! a small badge in the corner that tells its kind (props amber with a
//! crate, characters blue with a head, sounds purple with a speaker,
//! effects red with a sparkle). Props and characters are drawn from their
//! voxels; a sound shows its own waveform; an effect a burst of particles
//! in its own colours.
//!
//! Drawn on the CPU (no GPU needed), so the editor, MCP and tests all get
//! the same picture.

use glam::{IVec3, Vec2};
use voxel_core::materials::MaterialGpu;
use voxel_gen::{MODEL_KEEP, VoxelModel};
use voxel_library::Kind;

use crate::error::{ApiError, ApiResult};
use crate::session::Session;

/// Smallest and largest icon edge, pixels.
pub const MIN_ICON: u32 = 16;
pub const MAX_ICON: u32 = 512;

/// An item's icon: `size` x `size` RGBA pixels (sRGB, straight alpha).
#[derive(Clone, Debug)]
pub struct LibraryIcon {
    pub name: String,
    pub kind: Kind,
    pub size: u32,
    pub rgba: Vec<u8>,
}

/// The badge colour of a kind, sRGB.
pub fn kind_colour(kind: Kind) -> [u8; 3] {
    match kind {
        Kind::Prop => [0xe8, 0xa2, 0x3a],
        Kind::Character => [0x3d, 0x8b, 0xf2],
        Kind::Sound => [0x9b, 0x5d, 0xe5],
        Kind::Effect => [0xef, 0x5b, 0x5b],
    }
}

impl Session {
    /// The icon of a starter-library item, `size` pixels square.
    pub fn library_icon(&self, name: &str, size: u32) -> ApiResult<LibraryIcon> {
        if !(MIN_ICON..=MAX_ICON).contains(&size) {
            return Err(ApiError::invalid(
                "size",
                format!("size must be {MIN_ICON} to {MAX_ICON} pixels, not {size}"),
            ));
        }
        let e = voxel_library::find(name).ok_or_else(|| crate::session::library::not_found(name).with_field("name"))?;
        let mut c = Canvas::new(size * 2);
        match e.kind {
            Kind::Prop | Kind::Character => {
                let pic = self.library_picture(name)?;
                c.tile([0xee, 0xf3, 0xe6], [0xc9, 0xdf, 0xb0]);
                c.voxels(&pic.model, &pic.palette);
            }
            Kind::Sound => {
                c.tile([0x7a, 0x4c, 0xc4], [0x55, 0x2f, 0x96]);
                c.waveform(&voxel_library::sound(name).unwrap_or_default());
            }
            Kind::Effect => {
                c.tile([0x3a, 0x2c, 0x4a], [0x1e, 0x18, 0x2a]);
                let colours: Vec<[u8; 3]> = voxel_library::effect(name)
                    .map(|fx| {
                        fx.materials
                            .iter()
                            .filter_map(|m| voxel_library::colour_named(m))
                            .map(|m| rgb(m.color))
                            .collect()
                    })
                    .unwrap_or_default();
                c.burst(&colours, name);
            }
        }
        c.badge(e.kind);
        Ok(LibraryIcon {
            name: e.name.to_string(),
            kind: e.kind,
            size,
            rgba: c.half(),
        })
    }
}

impl Session {
    /// A picture of a project prefab or a starter-library prop or
    /// character as an item, `size` pixels square on a clear background
    /// (for game screens). Prefabs come first; flat ones (one voxel deep
    /// in z, like a tool) are shown from the front, others as a small
    /// model.
    pub fn item_icon(&self, name: &str, size: u32) -> ApiResult<crate::render::Image> {
        if !(MIN_ICON..=MAX_ICON).contains(&size) {
            return Err(ApiError::invalid(
                "size",
                format!("size must be {MIN_ICON} to {MAX_ICON} pixels, not {size}"),
            ));
        }
        let mut c = Canvas::new(size * 2);
        if let Ok((_, model, _)) = self.prefab_object(name) {
            let s = model.size();
            if s.z * 4 <= s.x.max(s.y) {
                c.front(&model, &self.palette());
            } else {
                c.voxels_in(&model, &self.palette(), 0.96);
            }
        } else if voxel_library::find(name).is_some_and(|e| matches!(e.kind, Kind::Prop | Kind::Character)) {
            let pic = self.library_picture(name)?;
            c.voxels(&pic.model, &pic.palette);
        } else {
            return Err(
                ApiError::invalid("name", format!("no prefab or library prop or character is called '{name}'"))
                    .with_hint("prefab_list and library_list show the names"),
            );
        }
        Ok(crate::render::Image {
            width: size,
            height: size,
            rgba: c.half(),
        })
    }
}

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

fn to_srgb(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

fn shade(c: [u8; 3], f: f32) -> [u8; 3] {
    [
        (c[0] as f32 * f).min(255.0) as u8,
        (c[1] as f32 * f).min(255.0) as u8,
        (c[2] as f32 * f).min(255.0) as u8,
    ]
}

/// A square RGBA picture drawn at twice the icon size, then halved (that
/// smooths the edges).
struct Canvas {
    n: u32,
    px: Vec<[u8; 4]>,
}

impl Canvas {
    fn new(n: u32) -> Self {
        Self {
            n,
            px: vec![[0; 4]; (n * n) as usize],
        }
    }

    fn f(&self, v: f32) -> f32 {
        v * self.n as f32
    }

    fn put(&mut self, x: i32, y: i32, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as u32) < self.n && (y as u32) < self.n {
            self.px[(y as u32 * self.n + x as u32) as usize] = [c[0], c[1], c[2], 255];
        }
    }

    /// Inside the rounded tile (fractions of the edge)?
    fn in_round_rect((x, y): (f32, f32), (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32) -> bool {
        if x < x0 || x >= x1 || y < y0 || y >= y1 {
            return false;
        }
        let r = r.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5).max(0.0);
        let cx = x.clamp(x0 + r, x1 - r);
        let cy = y.clamp(y0 + r, y1 - r);
        (x - cx).powi(2) + (y - cy).powi(2) <= r * r
    }

    fn round_rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, c: [u8; 3]) {
        let (a, b, e, d, r) = (self.f(x0), self.f(y0), self.f(x1), self.f(y1), self.f(r));
        for y in b.floor() as i32..d.ceil() as i32 {
            for x in a.floor() as i32..e.ceil() as i32 {
                if Self::in_round_rect((x as f32 + 0.5, y as f32 + 0.5), (a, b, e, d), r) {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// The background tile: a soft vertical gradient.
    fn tile(&mut self, top: [u8; 3], bottom: [u8; 3]) {
        let n = self.n as f32;
        let r = n * 0.18;
        for y in 0..self.n as i32 {
            let c = mix(top, bottom, y as f32 / n);
            for x in 0..self.n as i32 {
                if Self::in_round_rect((x as f32 + 0.5, y as f32 + 0.5), (0.0, 0.0, n, n), r) {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// Fill a convex polygon (pixel coordinates).
    fn polygon(&mut self, pts: &[Vec2], c: [u8; 3]) {
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for p in pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let area: f32 = (0..pts.len()).map(|i| pts[i].perp_dot(pts[(i + 1) % pts.len()])).sum();
        let sign = area.signum();
        for y in lo.y.floor() as i32..hi.y.ceil() as i32 {
            for x in lo.x.floor() as i32..hi.x.ceil() as i32 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let inside = (0..pts.len()).all(|i| {
                    let a = pts[i];
                    let b = pts[(i + 1) % pts.len()];
                    (b - a).perp_dot(p - a) * sign >= -1e-4
                });
                if inside {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// The model in an isometric view from the front-right (+x and +z,
    /// y up), scaled to fill the tile, back to front.
    fn voxels(&mut self, m: &VoxelModel, palette: &[MaterialGpu]) {
        self.voxels_in(m, palette, 0.78);
    }

    /// A flat model from the front (+z), x to the right and y up.
    fn front(&mut self, m: &VoxelModel, palette: &[MaterialGpu]) {
        let (s, m) = (m.size(), m.open());
        let n = self.n as f32;
        let k = n * 0.94 / s.x.max(s.y) as f32;
        let (x0, y0) = ((n - s.x as f32 * k) * 0.5, (n - s.y as f32 * k) * 0.5);
        for y in 0..s.y {
            for x in 0..s.x {
                let front = (0..s.z)
                    .rev()
                    .find_map(|z| m.get(IVec3::new(x, y, z)).filter(|v| *v != 0 && *v != MODEL_KEEP));
                let Some(g) = front.and_then(|v| palette.get(v as usize)) else {
                    continue;
                };
                let c = [to_srgb(g.albedo[0]), to_srgb(g.albedo[1]), to_srgb(g.albedo[2])];
                let edge = |i: i32, o: f32| (o + i as f32 * k).round() as i32;
                let top = s.y - 1 - y;
                for py in edge(top, y0)..edge(top + 1, y0) {
                    for px in edge(x, x0)..edge(x + 1, x0) {
                        self.put(px, py, c);
                    }
                }
            }
        }
    }

    fn voxels_in(&mut self, m: &VoxelModel, palette: &[MaterialGpu], share: f32) {
        let (s, m) = (m.size(), m.open());
        let solid = |v: IVec3| m.get(v).is_some_and(|x| x != 0 && x != MODEL_KEEP);
        let c30 = (std::f32::consts::PI / 6.0).cos();
        let proj = |x: f32, y: f32, z: f32| Vec2::new((x - z) * c30, (x + z) * 0.5 - y);
        // Bounds of the model's box.
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for &(x, y, z) in &[
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (0, 0, 1),
            (1, 1, 0),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ] {
            let p = proj((x * s.x) as f32, (y * s.y) as f32, (z * s.z) as f32);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let n = self.n as f32;
        let room = n * share;
        let k = room / (hi - lo).max_element().max(1.0);
        let off = Vec2::new(n * 0.5, n * 0.5) - (lo + hi) * 0.5 * k;
        let to_px = |x: f32, y: f32, z: f32| proj(x, y, z) * k + off;

        let colour = |i: u16| -> [u8; 3] {
            palette
                .get(i as usize)
                .map(|g| [to_srgb(g.albedo[0]), to_srgb(g.albedo[1]), to_srgb(g.albedo[2])])
                .unwrap_or([200, 200, 200])
        };
        // Back to front: smaller x + y + z first.
        let mut cells = Vec::new();
        for z in 0..s.z {
            for y in 0..s.y {
                for x in 0..s.x {
                    let v = IVec3::new(x, y, z);
                    if solid(v) && !(solid(v + IVec3::X) && solid(v + IVec3::Y) && solid(v + IVec3::Z)) {
                        cells.push(v);
                    }
                }
            }
        }
        cells.sort_by_key(|v| (v.x + v.y + v.z, v.y));
        for v in cells {
            // A little grain, as the world's voxels have.
            let grain = (voxel_gen::noise::rand01(voxel_gen::noise::cell_hash3(v.x, v.y, v.z, 3)) - 0.5) * 0.12;
            let base = shade(colour(m.get(v).unwrap_or(0)), 1.0 + grain);
            let (x, y, z) = (v.x as f32, v.y as f32, v.z as f32);
            if !solid(v + IVec3::Y) {
                let q = [
                    to_px(x, y + 1.0, z),
                    to_px(x + 1.0, y + 1.0, z),
                    to_px(x + 1.0, y + 1.0, z + 1.0),
                    to_px(x, y + 1.0, z + 1.0),
                ];
                self.polygon(&q, mix(base, [255; 3], 0.12));
            }
            if !solid(v + IVec3::X) {
                let q = [
                    to_px(x + 1.0, y, z),
                    to_px(x + 1.0, y, z + 1.0),
                    to_px(x + 1.0, y + 1.0, z + 1.0),
                    to_px(x + 1.0, y + 1.0, z),
                ];
                self.polygon(&q, shade(base, 0.84));
            }
            if !solid(v + IVec3::Z) {
                let q = [
                    to_px(x, y, z + 1.0),
                    to_px(x + 1.0, y, z + 1.0),
                    to_px(x + 1.0, y + 1.0, z + 1.0),
                    to_px(x, y + 1.0, z + 1.0),
                ];
                self.polygon(&q, shade(base, 0.66));
            }
        }
    }

    /// Bars of the sound's loudness over time, mirrored around the middle.
    fn waveform(&mut self, samples: &[f32]) {
        const BARS: usize = 15;
        let mut peaks = [0f32; BARS];
        if !samples.is_empty() {
            for (i, p) in peaks.iter_mut().enumerate() {
                let a = i * samples.len() / BARS;
                let b = ((i + 1) * samples.len() / BARS).max(a + 1).min(samples.len());
                *p = samples[a..b].iter().fold(0.0, |m, s| m.max(s.abs()));
            }
        }
        let top = peaks.iter().cloned().fold(1e-6, f32::max);
        let (x0, w) = (0.14, 0.72 / BARS as f32);
        for (i, p) in peaks.iter().enumerate() {
            let h = (0.06 + 0.52 * (p / top)).min(0.6);
            let x = x0 + i as f32 * w;
            self.round_rect(x + w * 0.18, 0.45 - h / 2.0, x + w * 0.82, 0.45 + h / 2.0, w * 0.32, [255; 3]);
        }
    }

    /// Square particles flying out from below the middle, in the effect's
    /// colours (birth colours nearer the centre).
    fn burst(&mut self, colours: &[[u8; 3]], seed: &str) {
        let colours: Vec<[u8; 3]> = if colours.is_empty() {
            vec![[255, 200, 90], [255, 120, 60]]
        } else {
            colours.to_vec()
        };
        let mut h = seed.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
        let mut rnd = || {
            h ^= h << 13;
            h ^= h >> 17;
            h ^= h << 5;
            (h % 10_000) as f32 / 10_000.0
        };
        let centre = Vec2::new(0.5, 0.52);
        for i in 0..26 {
            let a = rnd() * std::f32::consts::TAU;
            let d = 0.06 + rnd() * 0.3;
            let p = centre + Vec2::new(a.cos(), a.sin() * 0.85) * d;
            let r = 0.035 * (1.0 - d * 1.6).max(0.35);
            let t = (d / 0.36 * (colours.len() as f32 - 0.01)).floor() as usize;
            let c = colours[t.min(colours.len() - 1)];
            let c = if i % 3 == 0 { mix(c, [255; 3], 0.35) } else { c };
            self.round_rect(p.x - r, p.y - r, p.x + r, p.y + r, r * 0.25, c);
        }
    }

    /// The kind badge in the bottom-right corner, with a white symbol.
    fn badge(&mut self, kind: Kind) {
        let col = kind_colour(kind);
        let (x0, y0, x1) = (0.62, 0.62, 0.98);
        self.round_rect(x0 - 0.025, y0 - 0.025, x1 + 0.025, x1 + 0.025, 0.1, [255; 3]);
        self.round_rect(x0, y0, x1, x1, 0.08, col);
        let w = x1 - x0;
        let n = self.n as f32;
        let f = |u: f32, v: f32| Vec2::new((x0 + u * w) * n, (y0 + v * w) * n);
        let white = [255; 3];
        match kind {
            Kind::Prop => {
                // A little cube: top, left and right faces.
                let (t, l, r, b, m) = (f(0.5, 0.2), f(0.2, 0.37), f(0.8, 0.37), f(0.5, 0.82), f(0.5, 0.54));
                self.polygon(&[t, r, m, l], white);
                self.polygon(&[l, m, b, f(0.2, 0.65)], shade(white, 0.86));
                self.polygon(&[m, r, f(0.8, 0.65), b], shade(white, 0.94));
            }
            Kind::Character => {
                self.round_rect(x0 + 0.33 * w, y0 + 0.16 * w, x0 + 0.67 * w, y0 + 0.5 * w, 0.02, white);
                self.round_rect(x0 + 0.2 * w, y0 + 0.58 * w, x0 + 0.8 * w, y0 + 0.86 * w, 0.03, white);
                self.round_rect(x0 + 0.41 * w, y0 + 0.3 * w, x0 + 0.46 * w, y0 + 0.36 * w, 0.0, col);
                self.round_rect(x0 + 0.54 * w, y0 + 0.3 * w, x0 + 0.59 * w, y0 + 0.36 * w, 0.0, col);
            }
            Kind::Sound => {
                self.polygon(&[f(0.18, 0.38), f(0.34, 0.38), f(0.34, 0.62), f(0.18, 0.62)], white);
                self.polygon(&[f(0.34, 0.38), f(0.56, 0.2), f(0.56, 0.8), f(0.34, 0.62)], white);
                self.round_rect(x0 + 0.64 * w, y0 + 0.38 * w, x0 + 0.71 * w, y0 + 0.62 * w, 0.01, white);
                self.round_rect(x0 + 0.76 * w, y0 + 0.28 * w, x0 + 0.83 * w, y0 + 0.72 * w, 0.01, white);
            }
            Kind::Effect => {
                let c = f(0.5, 0.5);
                let (r, k) = (0.34 * w * n, 0.09 * w * n);
                let pt = |dx: f32, dy: f32| c + Vec2::new(dx, dy);
                self.polygon(&[pt(0.0, -r), pt(k, -k), pt(0.0, 0.0), pt(-k, -k)], white);
                self.polygon(&[pt(r, 0.0), pt(k, k), pt(0.0, 0.0), pt(k, -k)], white);
                self.polygon(&[pt(0.0, r), pt(-k, k), pt(0.0, 0.0), pt(k, k)], white);
                self.polygon(&[pt(-r, 0.0), pt(-k, -k), pt(0.0, 0.0), pt(-k, k)], white);
            }
        }
    }

    /// Halve the picture (2 x 2 average, alpha-weighted), as RGBA bytes.
    fn half(&self) -> Vec<u8> {
        let h = self.n / 2;
        let mut out = Vec::with_capacity((h * h * 4) as usize);
        for y in 0..h {
            for x in 0..h {
                let mut acc = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let p = self.px[((y * 2 + dy) * self.n + x * 2 + dx) as usize];
                    let a = p[3] as u32;
                    for i in 0..3 {
                        acc[i] += p[i] as u32 * a;
                    }
                    acc[3] += a;
                }
                let ch = |c: u32| c.checked_div(acc[3]).unwrap_or(0) as u8;
                out.extend_from_slice(&[ch(acc[0]), ch(acc[1]), ch(acc[2]), (acc[3] / 4) as u8]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (tempfile::TempDir, Session) {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::session::SessionConfig {
            projects_root: Some(d.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        (d, s)
    }

    #[test]
    fn every_kind_has_an_icon_with_its_badge() {
        let (_d, s) = session();
        let mut dump = Vec::new();
        for kind in Kind::ALL {
            let e = voxel_library::catalog().iter().find(|e| e.kind == kind).unwrap();
            let icon = s.library_icon(e.name, 96).unwrap();
            assert_eq!(icon.rgba.len(), 96 * 96 * 4);
            // The badge's colour sits inside the bottom-right corner.
            let p = ((96 * 90 + 70) * 4) as usize;
            assert_eq!(&icon.rgba[p..p + 3], &kind_colour(kind), "{}", e.name);
            // Corners are see-through (rounded tile).
            assert_eq!(icon.rgba[3], 0);
            dump.push(icon);
        }
        if let Ok(dir) = std::env::var("CUBIQ_ICON_DUMP") {
            for i in voxel_library::catalog() {
                let icon = s.library_icon(i.name, 128).unwrap();
                std::fs::write(format!("{dir}/{}.rgba", i.name), &icon.rgba).unwrap();
            }
        }
    }

    #[test]
    fn bad_sizes_and_names_are_refused() {
        let (_d, s) = session();
        let name = voxel_library::catalog()[0].name;
        assert!(s.library_icon(name, 8).is_err());
        assert!(s.library_icon(name, 4096).is_err());
        assert!(s.library_icon("no_such_thing", 64).is_err());
    }

    #[test]
    fn item_icons_draw_library_props_on_a_clear_background() {
        let (_d, s) = session();
        let prop = voxel_library::catalog().iter().find(|e| e.kind == Kind::Prop).unwrap().name;
        let px = s.item_icon(prop, 64).unwrap().rgba;
        assert_eq!(px.len(), 64 * 64 * 4);
        assert_eq!(px[3], 0, "the corner is see-through");
        assert!(px.chunks(4).any(|p| p[3] == 255), "the prop is drawn");
        let e = s.item_icon("no_such_thing", 64).unwrap_err();
        assert!(e.message.contains("no prefab or library"), "{}", e.message);
    }
}
