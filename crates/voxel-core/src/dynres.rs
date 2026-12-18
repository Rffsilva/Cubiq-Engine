//! Dynamic internal resolution controller.
//!
//! Pure logic (no GPU): feed it the GPU frame time of each finished frame
//! (a few frames late, as the timestamp queries come back) and it returns
//! the internal height to trace the next frame at. Heights move in multiples
//! of 8 px between a floor and a ceiling given relative to the preset's
//! internal size; the width follows the aspect ratio.
//!
//! * Down: model based. GPU time is close to proportional to pixel count, so
//!   one step jumps to `h * sqrt(target / ms)` instead of creeping. Samples
//!   that were rendered before the last change are ignored (`latency`), so a
//!   spike is corrected once, within `latency + 2` frames.
//! * Up: slow and conditional. Needs `up_samples` consecutive samples under
//!   `raise_below * target`, and the predicted time at the new size must stay
//!   under `up_headroom * target`. If an increase is followed by a decrease
//!   soon after, the next increase waits twice as long (up to a cap): this is
//!   what stops oscillation at a size that is just too expensive.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynResConfig {
    /// GPU time (ms) the controller aims to stay under.
    pub target_ms: f32,
    /// Smallest and largest size relative to the base internal size.
    pub floor: f32,
    pub ceil: f32,
    /// Frames between a change and the first timing that reflects it.
    pub latency: u32,
}

impl Default for DynResConfig {
    fn default() -> Self {
        Self {
            target_ms: 14.0,
            floor: 0.6,
            ceil: 1.0,
            latency: 3,
        }
    }
}

const STEP: u32 = 8;
/// Decrease when the smoothed time exceeds this share of the target.
const LOWER_ABOVE: f64 = 1.03;
/// Aim a decrease at this share of the target.
const LOWER_AIM: f64 = 0.92;
/// Count towards an increase below this share of the target.
const RAISE_BELOW: f64 = 0.86;
/// An increase must be predicted to land under this share.
const UP_HEADROOM: f64 = 0.93;
const UP_SAMPLES: u32 = 20;
const UP_SAMPLES_MAX: u32 = 320;
const MAX_UP_PX: u32 = 24;
/// A decrease this soon after an increase counts as an oscillation.
const OSC_WINDOW: u32 = 90;

fn round_step(v: f64) -> u32 {
    (((v / STEP as f64).round() as u32) * STEP).max(STEP)
}

#[derive(Clone, Debug)]
pub struct DynRes {
    cfg: DynResConfig,
    base: (u32, u32),
    min_h: u32,
    max_h: u32,
    h: u32,
    ema: f64,
    fresh: bool,
    cooldown: u32,
    up_count: u32,
    up_need: u32,
    since_up: u32,
}

impl DynRes {
    /// `base` is the preset's internal size, `output` the window size (the
    /// ceiling never goes past native resolution).
    pub fn new(cfg: DynResConfig, base: (u32, u32), output: (u32, u32)) -> Self {
        let base = (base.0.max(STEP), base.1.max(STEP));
        let cap = (output.0 as f32 / base.0 as f32).min(output.1 as f32 / base.1 as f32).max(1.0);
        let ceil = cfg.ceil.clamp(1.0, cap);
        let floor = cfg.floor.clamp(0.1, 1.0);
        let max_h = if ceil > 1.0 {
            ((base.1 as f32 * ceil) as u32 / STEP * STEP).max(base.1)
        } else {
            base.1
        };
        let min_h = (((base.1 as f32 * floor) / STEP as f32 - 1e-3).ceil() as u32 * STEP).clamp(STEP, base.1);
        Self {
            cfg,
            base,
            min_h,
            max_h,
            h: base.1,
            ema: 0.0,
            fresh: true,
            cooldown: 0,
            up_count: 0,
            up_need: UP_SAMPLES,
            since_up: u32::MAX / 2,
        }
    }

    fn size_for(base: (u32, u32), h: u32) -> (u32, u32) {
        if h == base.1 {
            base
        } else {
            let w = (h as f64 * base.0 as f64 / base.1 as f64 / STEP as f64).round() as u32 * STEP;
            (w.max(STEP), h)
        }
    }

    /// Largest size this controller will ask for (allocate textures at it).
    pub fn max_size(&self) -> (u32, u32) {
        Self::size_for(self.base, self.max_h)
    }

    pub fn size_range(&self) -> ((u32, u32), (u32, u32)) {
        (Self::size_for(self.base, self.min_h), self.max_size())
    }

    /// Current internal size.
    pub fn size(&self) -> (u32, u32) {
        Self::size_for(self.base, self.h)
    }

    /// Current size relative to the base (1.0 = the preset's internal size).
    pub fn scale(&self) -> f32 {
        self.h as f32 / self.base.1 as f32
    }

    pub fn target_ms(&self) -> f32 {
        self.cfg.target_ms
    }

    fn set_h(&mut self, h: u32) {
        self.h = h.clamp(self.min_h, self.max_h);
        self.cooldown = self.cfg.latency;
        self.fresh = true;
        self.up_count = 0;
    }

    /// Feed one finished frame's GPU time. Returns true if the size changed.
    pub fn update(&mut self, gpu_ms: f64) -> bool {
        self.since_up = self.since_up.saturating_add(1);
        if !gpu_ms.is_finite() || gpu_ms <= 0.0 {
            return false;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return false;
        }
        self.ema = if self.fresh { gpu_ms } else { 0.6 * gpu_ms + 0.4 * self.ema };
        self.fresh = false;
        let target = self.cfg.target_ms as f64;
        let ema = self.ema;
        let h = self.h as f64;

        if ema > target * LOWER_ABOVE && self.h > self.min_h {
            let factor = (target * LOWER_AIM / ema).sqrt().clamp(0.5, 1.0);
            let mut new_h = round_step(h * factor);
            if new_h >= self.h {
                new_h = self.h - STEP.min(self.h - STEP);
            }
            if self.since_up < OSC_WINDOW {
                self.up_need = (self.up_need * 2).min(UP_SAMPLES_MAX);
            }
            let before = self.h;
            self.set_h(new_h);
            return self.h != before;
        }
        if ema < target * RAISE_BELOW && self.h < self.max_h {
            self.up_count += 1;
            if self.up_count >= self.up_need {
                let want = (target * UP_HEADROOM / ema).sqrt();
                let max_px = h * want - h;
                let step_px = (max_px / STEP as f64).floor() as u32 * STEP;
                if step_px >= STEP {
                    let before = self.h;
                    self.set_h(self.h + step_px.min(MAX_UP_PX));
                    self.since_up = 0;
                    return self.h != before;
                }
                self.up_count = 0;
            }
        } else {
            self.up_count = 0;
            if ema <= target && self.since_up > OSC_WINDOW * 4 {
                // Stable for a long time: forgive past oscillations.
                self.up_need = UP_SAMPLES;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GPU time model: fixed cost plus a part proportional to pixels.
    struct Gpu {
        ms_at_base: f64,
        fixed: f64,
    }
    impl Gpu {
        fn ms(&self, ctl: &DynRes) -> f64 {
            let s = ctl.scale() as f64;
            self.fixed + (self.ms_at_base - self.fixed) * s * s
        }
    }

    /// Run `frames` frames with the timing arriving `delay` frames late.
    fn run(ctl: &mut DynRes, gpu: &Gpu, frames: usize, delay: usize, trace: &mut Vec<f32>) {
        let mut pending = std::collections::VecDeque::new();
        for _ in 0..frames {
            pending.push_back(gpu.ms(ctl));
            trace.push(ctl.scale());
            if pending.len() > delay {
                let ms = pending.pop_front().unwrap();
                ctl.update(ms);
            }
        }
    }

    fn ctl() -> DynRes {
        DynRes::new(DynResConfig::default(), (1280, 800), (2560, 1600))
    }

    #[test]
    fn sizes_are_multiples_of_eight() {
        let c = DynRes::new(
            DynResConfig {
                ceil: 1.25,
                ..Default::default()
            },
            (1280, 800),
            (2560, 1600),
        );
        let (lo, hi) = c.size_range();
        assert_eq!(lo, (768, 480));
        assert_eq!(hi, (1600, 1000));
        let mut c = ctl();
        for _ in 0..40 {
            c.update(30.0);
            let s = c.size();
            assert!(s.0.is_multiple_of(8) && s.1.is_multiple_of(8), "{s:?}");
        }
        assert_eq!(c.size(), (768, 480), "pinned at the floor");
    }

    #[test]
    fn ceiling_never_exceeds_native() {
        let c = DynRes::new(
            DynResConfig {
                ceil: 2.0,
                ..Default::default()
            },
            (640, 400),
            (640, 400),
        );
        assert_eq!(c.max_size(), (640, 400));
        let c = DynRes::new(
            DynResConfig {
                ceil: 2.0,
                ..Default::default()
            },
            (1280, 800),
            (1920, 1200),
        );
        assert_eq!(c.max_size().1, 1200);
    }

    #[test]
    fn reacts_to_spike_within_five_frames() {
        let mut c = ctl();
        let gpu = Gpu {
            ms_at_base: 24.0,
            fixed: 1.0,
        };
        let mut trace = vec![];
        run(&mut c, &gpu, 5, 2, &mut trace);
        assert!(c.scale() < 1.0, "scale {} after 5 frames", c.scale());
    }

    #[test]
    fn settles_under_target_without_oscillating() {
        let mut c = ctl();
        let gpu = Gpu {
            ms_at_base: 24.0,
            fixed: 1.0,
        };
        let mut trace = vec![];
        run(&mut c, &gpu, 600, 2, &mut trace);
        let tail = &trace[300..];
        let changes = tail.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes <= 4, "{changes} changes in steady state");
        assert!(gpu.ms(&c) <= 14.0 * 1.04, "ms {}", gpu.ms(&c));
        assert!(gpu.ms(&c) > 14.0 * 0.7, "too conservative: {}", gpu.ms(&c));
    }

    #[test]
    fn recovers_after_the_spike_passes() {
        let mut c = ctl();
        let heavy = Gpu {
            ms_at_base: 24.0,
            fixed: 1.0,
        };
        let light = Gpu {
            ms_at_base: 9.0,
            fixed: 1.0,
        };
        let mut trace = vec![];
        run(&mut c, &heavy, 200, 2, &mut trace);
        let low = c.scale();
        assert!(low < 0.85);
        run(&mut c, &light, 1500, 2, &mut trace);
        assert!(c.scale() > 0.99, "scale {}", c.scale());
    }

    #[test]
    fn headroom_raises_above_one_with_a_ceiling() {
        let mut c = DynRes::new(
            DynResConfig {
                ceil: 1.25,
                ..Default::default()
            },
            (1280, 800),
            (2560, 1600),
        );
        let light = Gpu {
            ms_at_base: 6.0,
            fixed: 0.5,
        };
        let mut trace = vec![];
        run(&mut c, &light, 2000, 2, &mut trace);
        assert!(c.scale() > 1.15, "scale {}", c.scale());
        assert!(c.size().1 <= 1000);
    }

    #[test]
    fn expensive_fixed_cost_does_not_oscillate() {
        // Time barely depends on resolution: the model over-promises, so
        // increases get backed off instead of cycling every few frames.
        let mut c = ctl();
        let gpu = Gpu {
            ms_at_base: 14.8,
            fixed: 12.0,
        };
        let mut trace = vec![];
        run(&mut c, &gpu, 3000, 2, &mut trace);
        let changes = trace[1500..].windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes < 30, "{changes} changes in 1500 frames");
    }

    #[test]
    fn single_hitch_costs_little() {
        let mut c = ctl();
        c.update(10.0);
        c.update(10.0);
        c.update(10.0);
        c.update(40.0);
        assert!(c.scale() >= 0.6);
        let mut trace = vec![];
        run(
            &mut c,
            &Gpu {
                ms_at_base: 10.0,
                fixed: 1.0,
            },
            1200,
            2,
            &mut trace,
        );
        assert!(c.scale() > 0.99);
    }
}
