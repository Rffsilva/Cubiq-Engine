//! Empty-space box hints.
//!
//! An empty child reference inside a stored record (an empty sector in a
//! chunk record, an empty brick in a sector record) is otherwise a wasted
//! word. It carries instead an axis-aligned box of empty bricks around the
//! cell, in chunk brick coordinates (0..32 per axis), clamped to the chunk:
//!
//! - bits 30..31: `11` (never a stored or uniform-solid reference),
//! - bits 0..14: box minimum, 5 bits per axis (x, y, z),
//! - bits 15..29: box maximum (inclusive), 5 bits per axis.
//!
//! The box always contains every aligned empty cell (2^3 or 4^3 bricks, 1^3
//! or 2^3 sectors) the ray walk would otherwise have stepped through at
//! that point, so a ray inside the cell may leave through the box's faces
//! instead of the cell's. Boxes never leave the chunk, so they stay valid
//! whatever the neighbouring chunks hold, and a chunk rebuild (edits)
//! rebuilds them.
//!
//! A uniformly solid brick of a sector record carries a box too: bits 16..27
//! of its reference say how many bricks of the same material lie around it in
//! each direction (all of them in one box), 2 bits per face in face order
//! (+x, -x, +y, -y, +z, -z) counting 0, 1, 3 or 7 bricks. Rays that pass
//! through see-through materials cross a pool in a few steps with it.

use crate::format::*;

/// Bricks per chunk edge.
const N: usize = 32;

pub fn box_hint(lo: [u32; 3], hi: [u32; 3]) -> u32 {
    debug_assert!((0..3).all(|a| lo[a] <= hi[a] && hi[a] < N as u32));
    REF_HINT_BITS | lo[0] | lo[1] << 5 | lo[2] << 10 | hi[0] << 15 | hi[1] << 20 | hi[2] << 25
}

/// The box of a hint reference: (min, max inclusive) in chunk bricks.
pub fn hint_box(r: u32) -> Option<([i32; 3], [i32; 3])> {
    if r & REF_HINT_BITS != REF_HINT_BITS {
        return None;
    }
    let f = |s: u32| (r >> s & 31) as i32;
    Some(([f(0), f(5), f(10)], [f(15), f(20), f(25)]))
}

/// Bricks a solid brick's hint can reach out in one direction, by code.
const REACH: [usize; 4] = [0, 1, 3, 7];
const SOLID_HINT_SHIFT: u32 = 16;

/// The box of a solid brick's hint around brick `b`: (min, max inclusive).
pub fn solid_box(r: u32, b: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    let f = |face: u32| REACH[(r >> (SOLID_HINT_SHIFT + 2 * face) & 3) as usize] as i32;
    ([b[0] - f(1), b[1] - f(3), b[2] - f(5)], [b[0] + f(0), b[1] + f(2), b[2] + f(4)])
}

/// A solid reference whose hint covers as much of [lo, hi) around brick `b`
/// as the codes can say.
fn with_solid_box(r: u32, b: [usize; 3], (lo, hi): Box3) -> u32 {
    let code = |room: usize| REACH.iter().rposition(|&n| n <= room).unwrap_or(0) as u32;
    let mut h = 0;
    for a in 0..3 {
        h |= code(hi[a] - 1 - b[a]) << (4 * a) | code(b[a] - lo[a]) << (4 * a + 2);
    }
    solid_ref(solid_material(r)) | h << SOLID_HINT_SHIFT
}

/// Bricks [lo, hi) per axis.
type Box3 = ([usize; 3], [usize; 3]);

/// Summed-volume table over a chunk's 32^3 brick occupancy.
struct Sums(Vec<u32>);

impl Sums {
    #[inline]
    fn at(&self, x: usize, y: usize, z: usize) -> u32 {
        self.0[x + (N + 1) * (y + (N + 1) * z)]
    }

    /// Non-empty bricks in [lo, hi) per axis.
    #[inline]
    fn count(&self, lo: [usize; 3], hi: [usize; 3]) -> u32 {
        let (a, b) = (lo, hi);
        (self.at(b[0], b[1], b[2]) + self.at(a[0], a[1], b[2]) + self.at(a[0], b[1], a[2]) + self.at(b[0], a[1], a[2]))
            .wrapping_sub(self.at(a[0], a[1], a[2]) + self.at(b[0], b[1], a[2]) + self.at(b[0], a[1], b[2]) + self.at(a[0], b[1], b[2]))
    }

    /// Grow the empty box [lo, hi) one layer per face in turn until every
    /// face is blocked by a non-empty brick or the chunk boundary.
    fn grow(&self, mut lo: [usize; 3], mut hi: [usize; 3]) -> Box3 {
        debug_assert_eq!(self.count(lo, hi), 0);
        let mut open = [true; 6];
        let mut left = 6;
        while left > 0 {
            // Horizontal faces first: views are mostly along the ground.
            for f in [0usize, 1, 4, 5, 2, 3] {
                if !open[f] {
                    continue;
                }
                let a = f >> 1;
                let (mut slo, mut shi) = (lo, hi);
                let ok = if f & 1 == 0 {
                    lo[a] > 0 && {
                        slo[a] = lo[a] - 1;
                        shi[a] = lo[a];
                        self.count(slo, shi) == 0
                    }
                } else {
                    hi[a] < N && {
                        slo[a] = hi[a];
                        shi[a] = hi[a] + 1;
                        self.count(slo, shi) == 0
                    }
                };
                if !ok {
                    open[f] = false;
                    left -= 1;
                } else if f & 1 == 0 {
                    lo[a] -= 1;
                } else {
                    hi[a] += 1;
                }
            }
        }
        (lo, hi)
    }

    /// The grown box as an empty cell's hint.
    fn hint(&self, lo: [usize; 3], hi: [usize; 3]) -> u32 {
        let (lo, hi) = self.grow(lo, hi);
        box_hint(lo.map(|v| v as u32), hi.map(|v| v as u32 - 1))
    }

    fn new(occ: &[u8]) -> Self {
        let m = N + 1;
        let mut s = vec![0u32; m * m * m];
        for z in 0..N {
            for y in 0..N {
                let mut row = 0u32;
                for x in 0..N {
                    row += occ[x + N * (y + N * z)] as u32;
                    // S(x+1, y+1, z+1) = row + S(x+1, y, z+1) + S(x+1, y+1, z) - S(x+1, y, z)
                    let up = s[(x + 1) + m * (y + m * (z + 1))];
                    let back = s[(x + 1) + m * ((y + 1) + m * z)];
                    let both = s[(x + 1) + m * (y + m * z)];
                    s[(x + 1) + m * ((y + 1) + m * (z + 1))] = row + up + back - both;
                }
            }
        }
        Self(s)
    }
}

impl ChunkPayload {
    fn brick_sums(&self) -> Sums {
        let mut occ = vec![0u8; N * N * N];
        for si in 0..64usize {
            let r = self.chunk[2 + si];
            if is_empty_ref(r) {
                continue;
            }
            let s0 = [(si & 3) * 8, (si >> 2 & 3) * 8, (si >> 4) * 8];
            let mask = (!is_solid_ref(r)).then(|| {
                let base = ref_index(r) as usize * SECTOR_WORDS;
                &self.sectors[base..base + 16]
            });
            for bi in 0..512usize {
                let full = mask.is_none_or(|m| m[bi >> 5] >> (bi & 31) & 1 != 0);
                if full {
                    let (x, y, z) = (s0[0] + (bi & 7), s0[1] + (bi >> 3 & 7), s0[2] + (bi >> 6));
                    occ[x + N * (y + N * z)] = 1;
                }
            }
        }
        Sums::new(&occ)
    }

    /// Write a box hint into every empty sector reference of the chunk
    /// record and every empty brick reference of the sector records.
    /// Idempotent; call after the payload's masks and references are final.
    pub fn add_box_hints(&mut self) {
        let sums = self.brick_sums();
        let cube = |lo: [usize; 3], n: usize| (lo, [lo[0] + n, lo[1] + n, lo[2] + n]);
        // Empty sectors: seed with the 2^3 sector group when that is empty.
        for g in 0..8usize {
            let g0 = [(g & 1) * 16, (g >> 1 & 1) * 16, (g >> 2) * 16];
            let (lo, hi) = cube(g0, 16);
            let group = (sums.count(lo, hi) == 0).then(|| sums.hint(lo, hi));
            for k in 0..8usize {
                let s = [(g & 1) * 2 + (k & 1), (g >> 1 & 1) * 2 + (k >> 1 & 1), (g >> 2) * 2 + (k >> 2)];
                let si = s[0] + 4 * s[1] + 16 * s[2];
                if !is_empty_ref(self.chunk[2 + si]) {
                    continue;
                }
                let (lo, hi) = cube([s[0] * 8, s[1] * 8, s[2] * 8], 8);
                self.chunk[2 + si] = group.unwrap_or_else(|| sums.hint(lo, hi));
            }
        }
        // Empty bricks of stored sectors: seed with the 4^3 block, else the
        // 2^3 pair, else the brick.
        for si in 0..64usize {
            let r = self.chunk[2 + si];
            if !is_stored_ref(r) {
                continue;
            }
            let base = ref_index(r) as usize * SECTOR_WORDS;
            let s0 = [(si & 3) * 8, (si >> 2 & 3) * 8, (si >> 4) * 8];
            for h in 0..8usize {
                let h0 = [s0[0] + (h & 1) * 4, s0[1] + (h >> 1 & 1) * 4, s0[2] + (h >> 2) * 4];
                let (lo, hi) = cube(h0, 4);
                let block = (sums.count(lo, hi) == 0).then(|| sums.hint(lo, hi));
                for q in 0..8usize {
                    let q0 = [h0[0] + (q & 1) * 2, h0[1] + (q >> 1 & 1) * 2, h0[2] + (q >> 2) * 2];
                    let (lo, hi) = cube(q0, 2);
                    let pair = block.or_else(|| (sums.count(lo, hi) == 0).then(|| sums.hint(lo, hi)));
                    for k in 0..8usize {
                        let b = [q0[0] + (k & 1), q0[1] + (k >> 1 & 1), q0[2] + (k >> 2)];
                        let bi = (b[0] & 7) + 8 * (b[1] & 7) + 64 * (b[2] & 7);
                        if self.sectors[base + (bi >> 5)] >> (bi & 31) & 1 != 0 {
                            continue;
                        }
                        let (lo, hi) = cube(b, 1);
                        self.sectors[base + 16 + bi] = pair.unwrap_or_else(|| sums.hint(lo, hi));
                    }
                }
            }
        }
        self.add_solid_boxes();
    }

    /// Write the hints of the uniformly solid bricks (see the module
    /// comment), one material at a time.
    fn add_solid_boxes(&mut self) {
        // Material + 1 of every uniformly solid brick, 0 for the rest.
        let mut grid = vec![0u32; N * N * N];
        let mut mats: Vec<u32> = Vec::new();
        for si in 0..64usize {
            let r = self.chunk[2 + si];
            if is_empty_ref(r) {
                continue;
            }
            let s0 = [(si & 3) * 8, (si >> 2 & 3) * 8, (si >> 4) * 8];
            for bi in 0..512usize {
                let br = if is_solid_ref(r) {
                    r
                } else {
                    self.sectors[ref_index(r) as usize * SECTOR_WORDS + 16 + bi]
                };
                if is_solid_ref(br) {
                    let m = solid_material(br) as u32 + 1;
                    grid[s0[0] + (bi & 7) + N * (s0[1] + (bi >> 3 & 7) + N * (s0[2] + (bi >> 6)))] = m;
                    if is_stored_ref(r) && !mats.contains(&m) {
                        mats.push(m);
                    }
                }
            }
        }
        for m in mats {
            let sums = Sums::new(&grid.iter().map(|&g| (g != m) as u8).collect::<Vec<_>>());
            for si in 0..64usize {
                let r = self.chunk[2 + si];
                if !is_stored_ref(r) {
                    continue;
                }
                let base = ref_index(r) as usize * SECTOR_WORDS + 16;
                let s0 = [(si & 3) * 8, (si >> 2 & 3) * 8, (si >> 4) * 8];
                // Bricks of one 2^3 group share a box where all are of m.
                for g in 0..64usize {
                    let g0 = [s0[0] + (g & 3) * 2, s0[1] + (g >> 2 & 3) * 2, s0[2] + (g >> 4) * 2];
                    let g1 = g0.map(|v| v + 2);
                    let shared = (sums.count(g0, g1) == 0).then(|| sums.grow(g0, g1));
                    for k in 0..8usize {
                        let b = [g0[0] + (k & 1), g0[1] + (k >> 1 & 1), g0[2] + (k >> 2)];
                        if grid[b[0] + N * (b[1] + N * b[2])] != m {
                            continue;
                        }
                        let w = base + (b[0] & 7) + 8 * (b[1] & 7) + 64 * (b[2] & 7);
                        let bx = shared.unwrap_or_else(|| sums.grow(b, b.map(|v| v + 1)));
                        self.sectors[w] = with_solid_box(self.sectors[w], b, bx);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(s: &mut u64) -> u32 {
        *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*s >> 33) as u32
    }

    /// A payload of random sparse sectors; returns it with its brick grid.
    fn random_payload(seed: u64, fill: u32) -> (ChunkPayload, Vec<bool>) {
        let mut s = seed;
        let mut p = ChunkPayload {
            chunk: vec![0; CHUNK_WORDS],
            ..Default::default()
        };
        let mut grid = vec![false; N * N * N];
        for si in 0..64usize {
            let s0 = [(si & 3) * 8, (si >> 2 & 3) * 8, (si >> 4) * 8];
            let kind = rng(&mut s) % 4;
            if kind == 0 {
                continue;
            }
            p.chunk[si >> 5] |= 1 << (si & 31);
            let mut mask = [0u32; 16];
            for bi in 0..512usize {
                if kind == 1 || rng(&mut s) % 100 < fill {
                    mask[bi >> 5] |= 1 << (bi & 31);
                    grid[s0[0] + (bi & 7) + N * (s0[1] + (bi >> 3 & 7) + N * (s0[2] + (bi >> 6)))] = true;
                }
            }
            if kind == 1 {
                p.chunk[2 + si] = solid_ref(3);
                continue;
            }
            let local = p.sector_count() as u32;
            p.sectors.extend_from_slice(&mask);
            // Non-empty bricks as uniform solids: no brick pool needed.
            p.sectors.extend((0..512usize).map(|bi| {
                if mask[bi >> 5] >> (bi & 31) & 1 != 0 {
                    solid_ref(1)
                } else {
                    REF_EMPTY
                }
            }));
            p.chunk[2 + si] = child_ref(local + 1, mask_summary(&mask));
        }
        (p, grid)
    }

    fn check_box(grid: &[bool], r: u32, cell_lo: [usize; 3], cell_n: usize) {
        let (lo, hi) = hint_box(r).expect("empty cell without a hint");
        for a in 0..3 {
            assert!(
                lo[a] as usize <= cell_lo[a] && hi[a] as usize >= cell_lo[a] + cell_n - 1,
                "box misses its cell"
            );
        }
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    assert!(!grid[x as usize + N * (y as usize + N * z as usize)], "box holds a non-empty brick");
                }
            }
        }
    }

    #[test]
    fn boxes_are_empty_and_cover_aligned_cells() {
        for (seed, fill) in [(1u64, 2u32), (2, 10), (3, 40), (4, 0)] {
            let (mut p, grid) = random_payload(seed, fill);
            let before = p.clone();
            p.add_box_hints();
            let empty = |lo: [usize; 3], n: usize| {
                (0..n * n * n).all(|i| !grid[lo[0] + i % n + N * (lo[1] + i / n % n + N * (lo[2] + i / (n * n)))])
            };
            // Material of a uniformly solid brick.
            let material = |b: [usize; 3]| {
                let r = before.chunk[2 + b[0] / 8 + 4 * (b[1] / 8) + 16 * (b[2] / 8)];
                let r = if is_stored_ref(r) {
                    before.sectors[ref_index(r) as usize * SECTOR_WORDS + 16 + (b[0] & 7) + 8 * (b[1] & 7) + 64 * (b[2] & 7)]
                } else {
                    r
                };
                is_solid_ref(r).then(|| solid_material(r))
            };
            for si in 0..64usize {
                let s = [si & 3, si >> 2 & 3, si >> 4];
                let r = p.chunk[2 + si];
                let old = before.chunk[2 + si];
                if old == REF_EMPTY {
                    assert!(is_empty_ref(r) && !is_solid_ref(r) && !is_stored_ref(r));
                    let g0 = [(s[0] & !1) * 8, (s[1] & !1) * 8, (s[2] & !1) * 8];
                    if empty(g0, 16) {
                        check_box(&grid, r, g0, 16);
                    } else {
                        check_box(&grid, r, [s[0] * 8, s[1] * 8, s[2] * 8], 8);
                    }
                    continue;
                }
                assert_eq!(r, old);
                if !is_stored_ref(r) {
                    continue;
                }
                let base = ref_index(r) as usize * SECTOR_WORDS;
                assert_eq!(p.sectors[base..base + 16], before.sectors[base..base + 16]);
                for bi in 0..512usize {
                    let b = [s[0] * 8 + (bi & 7), s[1] * 8 + (bi >> 3 & 7), s[2] * 8 + (bi >> 6)];
                    let br = p.sectors[base + 16 + bi];
                    let old = before.sectors[base + 16 + bi];
                    if old != REF_EMPTY {
                        assert_eq!(solid_ref(solid_material(br)), old);
                        // Its box holds only bricks of its own material.
                        let (lo, hi) = solid_box(br, b.map(|v| v as i32));
                        for i in 0..3 {
                            assert!(lo[i] >= 0 && hi[i] < N as i32);
                        }
                        for z in lo[2]..=hi[2] {
                            for y in lo[1]..=hi[1] {
                                for x in lo[0]..=hi[0] {
                                    assert_eq!(material([x as usize, y as usize, z as usize]), Some(solid_material(old)));
                                }
                            }
                        }
                        continue;
                    }
                    assert!(is_empty_ref(br));
                    let b4 = [b[0] & !3, b[1] & !3, b[2] & !3];
                    let b2 = [b[0] & !1, b[1] & !1, b[2] & !1];
                    if empty(b4, 4) {
                        check_box(&grid, br, b4, 4);
                    } else if empty(b2, 2) {
                        check_box(&grid, br, b2, 2);
                    } else {
                        check_box(&grid, br, b, 1);
                    }
                }
            }
            // Idempotent.
            let once = p.clone();
            p.add_box_hints();
            assert_eq!(p.chunk, once.chunk);
            assert_eq!(p.sectors, once.sectors);
        }
    }

    #[test]
    fn open_space_above_a_floor_is_one_box() {
        // Bottom sector layer: bricks below y = 3 solid. Everything else empty.
        let mut p = ChunkPayload {
            chunk: vec![0; CHUNK_WORDS],
            ..Default::default()
        };
        for si in 0..64usize {
            if si >> 2 & 3 != 0 {
                continue;
            }
            p.chunk[si >> 5] |= 1 << (si & 31);
            let mut mask = [0u32; 16];
            for bi in 0..512usize {
                if bi >> 3 & 7 < 3 {
                    mask[bi >> 5] |= 1 << (bi & 31);
                }
            }
            let local = p.sector_count() as u32;
            p.sectors.extend_from_slice(&mask);
            p.sectors
                .extend((0..512usize).map(|bi| if bi >> 3 & 7 < 3 { solid_ref(1) } else { REF_EMPTY }));
            p.chunk[2 + si] = child_ref(local + 1, mask_summary(&mask));
        }
        p.add_box_hints();
        let want = box_hint([0, 3, 0], [31, 31, 31]);
        assert_eq!(p.chunk[2 + 4], want);
        assert_eq!(p.sectors[16 + 8 * 3], want);
        assert_eq!(p.sectors[16 + 511], want);
        // The floor's bricks reach as far as the codes say: 7 of the 31
        // bricks to the side, 2 up is said as 1.
        let (lo, hi) = solid_box(p.sectors[16], [0, 0, 0]);
        assert_eq!((lo, hi), ([0, 0, 0], [7, 1, 7]));
    }
}
