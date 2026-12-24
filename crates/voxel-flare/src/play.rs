//! From an effect and a moment to shapes.

use crate::{Flare, Frame, Stage, View};

/// One running effect.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    /// Seconds on the viewer's clock.
    pub start: f64,
    /// When it was told to stop: a looping effect then fades out.
    pub stop: Option<f64>,
    pub seed: u32,
    /// Makes every size and distance bigger.
    pub scale: f32,
    /// Colours that replace the effect's own, by their names, linear.
    pub colors: Vec<(String, [f32; 3])>,
}

impl Default for Play {
    fn default() -> Self {
        Self {
            start: 0.0,
            stop: None,
            seed: 1,
            scale: 1.0,
            colors: Vec::new(),
        }
    }
}

impl Play {
    /// Whether nothing more will show.
    pub fn done(&self, flare: &Flare, now: f64) -> bool {
        match (flare.length(), self.stop) {
            (Some(l), _) => now > self.start + l,
            (None, Some(s)) => now > s + flare.seconds,
            _ => false,
        }
    }
}

/// Adds what `flare` shows at `now` to `out`. Call `out.finish()` after
/// the last effect.
pub fn play(_flare: &Flare, _play: &Play, _now: f64, _view: &View, _stage: &dyn Stage, _out: &mut Frame) {}
