//! Terrain stress world: rolling hills and mountains to about 600 m, with
//! 3D-noise overhangs on steep ground, layered materials and a fine surface
//! octave so the 6.25 cm grid has something to show.

use glam::{DVec3, IVec3};
use voxel_core::coords::{CHUNK_VOXELS, voxel_size};
use voxel_core::format::cell512;
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use crate::noise::{Cell2, GRAD_BOUND, Noise2Row, noise2, noise2_cached, noise3};
use crate::{BoundsCache, Field, Region, VoxelBox};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainStyle {
    /// Hills, ridged mountains, overhangs.
    Mountains,
    /// Gentle hills for the forest scene.
    Gentle,
}

/// One noise term of the height function.
#[derive(Clone, Copy, Debug)]
struct Term {
    amp: f32,
    wavelength: f32,
    seed: u32,
    ridged: bool,
}

impl Term {
    /// Height added by this term for noise value `n`.
    #[inline]
    fn contribution(&self, n: f32) -> f32 {
        if self.ridged {
            let r = 1.0 - n.abs() * 1.4;
            self.amp * (r.max(0.0).powi(2) - 0.35)
        } else {
            self.amp * n
        }
    }
}

pub struct Terrain {
    seed: u32,
    style: TerrainStyle,
    terms: Vec<Term>,
    /// Lipschitz bound of the height function (metres per metre).
    lipschitz: f32,
    overhang_amp: f32,
    base: f32,
    /// Height bounds asked for without a chunk context (world queries).
    bounds: BoundsCache,
}

/// Per-chunk context: height and slope over the chunk footprint at the
/// level's voxel resolution, plus their range.
pub struct TerrainCtx {
    pub origin: IVec3,
    pub heights: Vec<f32>,
    pub slopes: Vec<f32>,
    /// `material_noise` per column.
    pub mat_noise: Vec<f32>,
    pub hmin: f32,
    pub hmax: f32,
}

impl TerrainCtx {
    #[inline]
    pub fn at(&self, x: i32, z: i32) -> (f32, f32, f32) {
        let i = (z - self.origin.z) as usize * CHUNK_VOXELS as usize + (x - self.origin.x) as usize;
        (self.heights[i], self.slopes[i], self.mat_noise[i])
    }

    /// Height range over a square footprint (voxel coordinates).
    pub fn range(&self, x0: i32, z0: i32, size: i32) -> (f32, f32) {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        let n = CHUNK_VOXELS as usize;
        for z in (z0 - self.origin.z) as usize..(z0 - self.origin.z + size) as usize {
            let row = &self.heights[z * n + (x0 - self.origin.x) as usize..][..size as usize];
            for &h in row {
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        (lo, hi)
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Terrain {
    pub fn new(seed: u32, style: TerrainStyle) -> Self {
        let mut terms = Vec::new();
        let mut add = |amp, wavelength, ridged| {
            let s = seed.wrapping_add(terms.len() as u32 * 7919);
            terms.push(Term {
                amp,
                wavelength,
                seed: s,
                ridged,
            });
        };
        let (overhang_amp, base) = match style {
            TerrainStyle::Mountains => {
                add(160.0, 3200.0, false);
                add(70.0, 1100.0, false);
                add(380.0, 1400.0, true);
                add(110.0, 520.0, true);
                add(28.0, 160.0, false);
                add(9.0, 55.0, false);
                add(2.5, 17.0, false);
                add(0.7, 5.3, false);
                add(0.16, 1.4, false);
                add(0.07, 0.55, false);
                (3.0, 60.0)
            }
            TerrainStyle::Gentle => {
                add(60.0, 2600.0, false);
                add(22.0, 700.0, false);
                add(8.0, 140.0, false);
                add(2.0, 37.0, false);
                add(0.6, 9.0, false);
                add(0.15, 1.6, false);
                add(0.06, 0.6, false);
                (0.0, 40.0)
            }
        };
        let lipschitz = terms
            .iter()
            .map(|t| t.amp * GRAD_BOUND * if t.ridged { 2.0 } else { 1.0 } / t.wavelength)
            .sum();
        Self {
            seed,
            style,
            terms,
            lipschitz,
            overhang_amp,
            base,
            bounds: BoundsCache::default(),
        }
    }

    /// Terms shorter than two voxels would alias; they are dropped at that
    /// level (their mean is zero).
    fn min_wavelength(level: LevelIndex) -> f32 {
        2.0 * voxel_size(level) as f32
    }

    /// Ground height in metres at (x, z) metres.
    pub fn height(&self, x: f32, z: f32, level: LevelIndex) -> f32 {
        let cut = Self::min_wavelength(level);
        let mut h = self.base;
        for t in &self.terms {
            if t.wavelength < cut {
                break;
            }
            h += t.contribution(noise2(x / t.wavelength, z / t.wavelength, t.seed));
        }
        h
    }

    /// [`Self::height`] at every `xs` for one `z`, a term at a time: the
    /// same sums in the same order, with the noise worked out a row at a
    /// time (see [`Noise2Row`]).
    fn height_row(&self, xs: &[f32], z: f32, level: LevelIndex, out: &mut [f32]) {
        let cut = Self::min_wavelength(level);
        out.fill(self.base);
        for t in &self.terms {
            if t.wavelength < cut {
                break;
            }
            let mut row = Noise2Row::new(z / t.wavelength, t.seed);
            for (h, x) in out.iter_mut().zip(xs) {
                let n = row.at(x / t.wavelength);
                if t.ridged {
                    let r = 1.0 - n.abs() * 1.4;
                    *h += t.amp * (r.max(0.0).powi(2) - 0.35);
                } else {
                    *h += t.amp * n;
                }
            }
        }
    }

    /// Overhang weight for a column: only steep ground, only fine levels.
    fn overhang_weight(&self, slope: f32, level: LevelIndex) -> f32 {
        if self.overhang_amp == 0.0 || level >= 5 {
            return 0.0;
        }
        smoothstep(0.7, 1.4, slope)
    }

    /// Overhang noise at the 8 corners of a brick; interpolated per voxel.
    /// The noise wavelength (5-7 m) is far above a brick at the levels that
    /// use it, so trilinear interpolation loses nothing visible.
    fn overhang_corners(&self, level: LevelIndex, min: IVec3) -> [f32; 8] {
        let vs = voxel_size(level) as f32;
        let mut c = [0f32; 8];
        for (i, v) in c.iter_mut().enumerate() {
            let p = (min + IVec3::new((i & 1) as i32 * 8, (i >> 1 & 1) as i32 * 8, (i >> 2) as i32 * 8)).as_vec3() * vs;
            *v = noise3(p.x / 7.0, p.y / 5.0, p.z / 7.0, self.seed ^ 0x51ed);
        }
        c
    }

    /// Bounds of the height over a square of metres, from a sampled grid
    /// and the Lipschitz bound.
    fn height_bounds(&self, x0: f32, z0: f32, size: f32, level: LevelIndex) -> (f32, f32) {
        let n = 16;
        let s = size / n as f32;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        let mut xs = [0f32; 17];
        for (i, x) in xs.iter_mut().enumerate() {
            *x = x0 + i as f32 * s;
        }
        let mut row = [0f32; 17];
        for j in 0..=n {
            self.height_row(&xs, z0 + j as f32 * s, level, &mut row);
            for &h in &row {
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        let margin = self.lipschitz * s * 0.71 + 0.25;
        (lo - margin, hi + margin)
    }

    /// Per-column variation used by `ground_material`.
    pub fn material_noise(&self, wx: f32, wz: f32) -> f32 {
        noise2(wx / 13.0, wz / 13.0, self.seed ^ 0x77)
    }

    pub fn ground_material(&self, y: f32, h: f32, slope: f32, vs: f32, n: f32) -> u16 {
        let depth = h - y;
        let top = depth < vs.max(0.12);
        if slope > 1.05 + 0.25 * n {
            return if n > 0.2 && slope < 1.5 { id::MOSS_ROCK } else { id::ROCK };
        }
        if h > 470.0 + 40.0 * n {
            return if depth < 0.6_f32.max(vs) { id::SNOW } else { id::ROCK };
        }
        if h < self.base - 85.0 + 6.0 * n {
            return if depth < 1.5_f32.max(vs) { id::SAND } else { id::ROCK };
        }
        if top {
            id::GRASS
        } else if depth < 1.8 + n {
            id::DIRT
        } else {
            id::ROCK
        }
    }

    /// Height field context for a chunk.
    pub fn build_ctx(&self, level: LevelIndex, chunk: ChunkCoord) -> TerrainCtx {
        let vs = voxel_size(level) as f32;
        let n = CHUNK_VOXELS as usize;
        let origin = chunk.as_ivec3() * CHUNK_VOXELS;
        // One extra row and column for the slope.
        let m = n + 1;
        let mut h1 = vec![0f32; m * m];
        let wxs: Vec<f32> = (0..m).map(|x| (origin.x + x as i32) as f32 * vs + 0.5 * vs).collect();
        for (z, row) in h1.chunks_exact_mut(m).enumerate() {
            let wz = (origin.z + z as i32) as f32 * vs + 0.5 * vs;
            self.height_row(&wxs, wz, level, row);
        }
        let mut heights = vec![0f32; n * n];
        let mut slopes = vec![0f32; n * n];
        let mut mat_noise = vec![0f32; n * n];
        let mut mcell = Cell2::new();
        let (mut hmin, mut hmax) = (f32::MAX, f32::MIN);
        for z in 0..n {
            for x in 0..n {
                let h = h1[z * m + x];
                let dx = h1[z * m + x + 1] - h;
                let dz = h1[(z + 1) * m + x] - h;
                heights[z * n + x] = h;
                slopes[z * n + x] = (dx * dx + dz * dz).sqrt() / vs;
                let wx = (origin.x + x as i32) as f32 * vs + 0.5 * vs;
                let wz = (origin.z + z as i32) as f32 * vs + 0.5 * vs;
                mat_noise[z * n + x] = noise2_cached(wx / 13.0, wz / 13.0, self.seed ^ 0x77, &mut mcell);
                hmin = hmin.min(h);
                hmax = hmax.max(h);
            }
        }
        TerrainCtx {
            origin,
            heights,
            slopes,
            mat_noise,
            hmin,
            hmax,
        }
    }

    pub fn classify_terrain(&self, ctx: Option<&TerrainCtx>, level: LevelIndex, b: VoxelBox) -> Region {
        let vs = voxel_size(level) as f32;
        let y0 = b.min.y as f32 * vs;
        let y1 = (b.min.y + b.size) as f32 * vs;
        let (lo, hi) = match ctx {
            Some(c) => c.range(b.min.x, b.min.z, b.size),
            None => self.bounds.get(level, b, || {
                self.height_bounds(b.min.x as f32 * vs, b.min.z as f32 * vs, b.size as f32 * vs, level)
            }),
        };
        let band = self.overhang_amp + 0.25 * vs;
        if y0 > hi + band {
            return Region::Empty;
        }
        // Deep enough that every voxel is plain rock, overhangs included.
        if y1 < lo - band - 2.5 - vs {
            return Region::Solid(id::ROCK);
        }
        Region::Mixed
    }

    pub fn fill_terrain(&self, ctx: &TerrainCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        let vs = voxel_size(level) as f32;
        let dil = 0.25 * vs;
        let mut corners: Option<[f32; 8]> = None;
        for z in 0..8 {
            for x in 0..8 {
                let (h, slope, n) = ctx.at(min.x + x, min.z + z);
                let w = self.overhang_weight(slope, level) * self.overhang_amp;
                if (min.y as f32) * vs > h + w + dil {
                    continue;
                }
                let (fx, fz) = ((x as f32 + 0.5) / 8.0, (z as f32 + 0.5) / 8.0);
                for y in 0..8 {
                    let wy = (min.y + y) as f32 * vs + 0.5 * vs;
                    if wy > h + w + dil {
                        break;
                    }
                    let surface = if w > 0.0 {
                        let c = *corners.get_or_insert_with(|| self.overhang_corners(level, min));
                        let fy = (y as f32 + 0.5) / 8.0;
                        let lx = |a: f32, b: f32| a + (b - a) * fx;
                        let y0 = lx(c[0], c[1]) + (lx(c[4], c[5]) - lx(c[0], c[1])) * fz;
                        let y1 = lx(c[2], c[3]) + (lx(c[6], c[7]) - lx(c[2], c[3])) * fz;
                        h + w * (y0 + (y1 - y0) * fy)
                    } else {
                        h
                    };
                    if wy - surface <= dil {
                        let m = self.ground_material(wy, surface, slope, vs, n);
                        out[cell512(x as u32, y as u32, z as u32) as usize] = m;
                    }
                }
            }
        }
    }

    pub fn spawn(&self) -> DVec3 {
        let h = self.height(0.0, 0.0, 0);
        DVec3::new(0.0, h as f64 + 12.0, 0.0)
    }

    pub fn style(&self) -> TerrainStyle {
        self.style
    }
}

impl Field for Terrain {
    type Ctx = TerrainCtx;

    fn context(&self, level: LevelIndex, chunk: ChunkCoord) -> TerrainCtx {
        self.build_ctx(level, chunk)
    }

    /// The height map is the same for every chunk of a column.
    fn context_key(&self, chunk: ChunkCoord) -> [i32; 3] {
        [chunk.0[0], 0, chunk.0[2]]
    }

    fn classify(&self, ctx: Option<&TerrainCtx>, level: LevelIndex, b: VoxelBox) -> Region {
        self.classify_terrain(ctx, level, b)
    }

    fn fill(&self, ctx: &TerrainCtx, level: LevelIndex, min: IVec3, out: &mut [u16; 512]) {
        self.fill_terrain(ctx, level, min, out)
    }

    fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.height(x as f32, z as f32, 0) as f64
    }

    fn spawn_point(&self) -> DVec3 {
        self.spawn()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_bounds_are_conservative() {
        let t = Terrain::new(1, TerrainStyle::Mountains);
        for level in [0i8, 3, 6] {
            for c in [[0, 0], [3, -2], [-7, 11]] {
                let chunk = ChunkCoord([c[0], 0, c[1]]);
                let b = crate::builder::chunk_box(chunk);
                let vs = voxel_size(level) as f32;
                let (lo, hi) = t.height_bounds(b.min.x as f32 * vs, b.min.z as f32 * vs, b.size as f32 * vs, level);
                let ctx = t.build_ctx(level, chunk);
                assert!(
                    ctx.hmin >= lo && ctx.hmax <= hi,
                    "level {level} chunk {c:?}: [{}, {}] not in [{lo}, {hi}]",
                    ctx.hmin,
                    ctx.hmax
                );
            }
        }
    }

    #[test]
    fn height_maps_match_point_heights_bit_for_bit() {
        for style in [TerrainStyle::Mountains, TerrainStyle::Gentle] {
            let t = Terrain::new(5, style);
            for (level, c) in [(0i8, [0, 0]), (0, [-3, 7]), (2, [11, -4]), (6, [1, 1])] {
                let chunk = ChunkCoord([c[0], 2, c[1]]);
                let ctx = t.build_ctx(level, chunk);
                let vs = voxel_size(level) as f32;
                let n = CHUNK_VOXELS;
                for (x, z) in [(0, 0), (1, 0), (17, 200), (n - 1, n - 1), (100, 3), (255, 128)] {
                    let wx = (ctx.origin.x + x) as f32 * vs + 0.5 * vs;
                    let wz = (ctx.origin.z + z) as f32 * vs + 0.5 * vs;
                    let (h, _, _) = ctx.at(ctx.origin.x + x, ctx.origin.z + z);
                    assert_eq!(
                        h.to_bits(),
                        t.height(wx, wz, level).to_bits(),
                        "level {level} chunk {c:?} at {x}, {z}"
                    );
                }
            }
        }
    }

    #[test]
    fn heights_span_mountains() {
        let t = Terrain::new(1, TerrainStyle::Mountains);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for i in 0..400 {
            for j in 0..400 {
                let h = t.height(i as f32 * 50.0 - 10_000.0, j as f32 * 50.0 - 10_000.0, 6);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        assert!(hi > 300.0 && lo < 0.0, "range {lo}..{hi}");
    }
}
