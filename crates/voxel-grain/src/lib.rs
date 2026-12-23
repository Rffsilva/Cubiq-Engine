//! Grain: surface textures as text.
//!
//! A recipe is a few lines, each laying one pattern (noise, cells, bricks,
//! strokes, weave...) over the ones before it. Baking turns it into a
//! square tile that repeats without a seam: a tint that multiplies the
//! material's colour, the slope of the relief, and a roughness change.
//! The average tint is 1, so a texture never changes how a material looks
//! from far away.

mod bake;
mod builtin;
mod lang;
mod report;

pub use bake::{Baked, bake};
pub use builtin::{BUILTIN, builtin};
pub use lang::{Fault, LANGUAGE, Op, Pattern, Recipe, Tint, linear, parse, parse_with};
pub use report::{Report, picture, report};

/// Tints are stored as sqrt(tint / TINT_MAX), so 1 sits in the middle.
pub const TINT_MAX: f32 = 4.0;
/// Slopes (rise over run) are stored divided by this.
pub const SLOPE_MAX: f32 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_bake_level_and_seamless() {
        for r in builtin() {
            let b = bake(r, 128);
            assert_eq!(b.colour.len(), 8, "{}", r.name);
            assert_eq!(b.slope.last().unwrap().len(), 2);
            for c in 0..3 {
                let m = b.tint.iter().map(|t| t[c]).sum::<f32>() / b.tint.len() as f32;
                assert!((m - 1.0).abs() < 0.02, "{}: average tint {m}", r.name);
            }
            // The step across the seam is like any other step.
            let n = b.side as usize;
            let step = |x: usize| {
                (0..n)
                    .map(|y| (b.height[y * n + (x + 1) % n] - b.height[y * n + x]).abs())
                    .sum::<f32>()
            };
            let up = |y: usize| {
                (0..n)
                    .map(|x| (b.height[(y + 1) % n * n + x] - b.height[y * n + x]).abs())
                    .sum::<f32>()
            };
            for f in [&step as &dyn Fn(usize) -> f32, &up] {
                let worst = (0..n - 1).map(f).fold(0.0, f32::max);
                assert!(f(n - 1) <= worst * 1.3 + 1e-4, "{}: seam {} against {worst}", r.name, f(n - 1));
            }
        }
    }

    #[test]
    fn faults_name_the_line_and_the_fix() {
        let e = parse("size 1\nnoise cel=0.1").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.hint.contains("cell"), "{}", e.hint);
        assert!(parse("size 1\nnoize cell=1").unwrap_err().hint.contains("noise"));
        assert!(parse("noise cell=0.1").unwrap_err().message.contains("size"));
        assert!(parse("size 1\nnoise low=#ffffff").unwrap_err().hint.contains("base"));
        assert!(parse("size 1\nnoise height=nan").is_err());
        assert!(parse("size 1\npicture file=x.png").unwrap_err().message.contains("x.png"));
    }

    #[test]
    fn same_text_same_pixels() {
        let r = &builtin()[0];
        assert_eq!(bake(r, 64).colour, bake(r, 64).colour);
    }

    #[test]
    fn report_reads_bricks() {
        let r = &builtin()[9];
        let rep = report(r, &bake(r, 256));
        assert_eq!(rep.drawing.len(), 24);
        assert!(rep.relief_mm > 5.0 && rep.relief_mm < 20.0, "{}", rep.relief_mm);
        assert!(rep.feature_mm[0] > rep.feature_mm[1], "{:?}", rep.feature_mm);
    }
}
