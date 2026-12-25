//! The small pictures on the things, also in half, quarter... size.

use glam::{Vec2, Vec3};

use crate::Look;

#[derive(Debug)]
struct Level {
    wide: usize,
    high: usize,
    /// Colour, roughness and metal, 0 to 255.
    dots: Vec<[u8; 5]>,
}

#[derive(Debug)]
pub struct Picture {
    levels: Vec<Level>,
    /// How much of the thing's longest side one dot covers.
    pub(crate) dot: f32,
}

impl Picture {
    pub(crate) fn new(wide: usize, high: usize, dots: Vec<[u8; 5]>) -> Picture {
        let mut levels = vec![Level { wide, high, dots }];
        while let Some(l) = levels.last().filter(|l| l.wide > 1 && l.high > 1) {
            let (w, h) = (l.wide / 2, l.high / 2);
            let half = |i: usize| {
                let (x, y) = (i % w * 2, i / w * 2);
                let four = [y * l.wide + x, y * l.wide + x + 1, (y + 1) * l.wide + x, (y + 1) * l.wide + x + 1];
                std::array::from_fn(|k| (four.iter().map(|d| l.dots[*d][k] as u32).sum::<u32>() / 4) as u8)
            };
            let dots = (0..w * h).map(half).collect();
            levels.push(Level { wide: w, high: h, dots });
        }
        Picture { levels, dot: 0.0 }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.levels[0].wide, self.levels[0].high)
    }

    /// What it shows at `uv`, no finer than `dot`.
    pub fn at(&self, uv: Vec2, dot: f32) -> Look {
        let level = (dot / self.dot.max(1e-9)).max(1.0).log2().round() as usize;
        let l = &self.levels[level.min(self.levels.len() - 1)];
        let (x, y) = (uv.x * l.wide as f32 - 0.5, uv.y * l.high as f32 - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let wrap = |v: f32, n: usize, more: i64| (v.floor() as i64 + more).rem_euclid(n as i64) as usize;
        let mut sum = [0.0f32; 5];
        for (i, w) in [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy]
            .into_iter()
            .enumerate()
        {
            let d = l.dots[wrap(y, l.high, i as i64 / 2) * l.wide + wrap(x, l.wide, i as i64 % 2)];
            for k in 0..5 {
                sum[k] += d[k] as f32 * w / 255.0;
            }
        }
        Look {
            rgb: Vec3::new(sum[0], sum[1], sum[2]),
            rough: sum[3],
            metal: sum[4],
        }
    }
}
