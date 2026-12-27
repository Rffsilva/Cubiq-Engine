//! How long the GPU was busy with each whole frame, seen from outside.
//!
//! Timestamp queries cannot time render passes on Apple's GPUs, so the sum
//! of the passes misses the last copy to the screen, smooth figures, drawn
//! effects and the game's own screens: 3 ms of every frame on an M1, and
//! more in a crowd. On a Mac this clock takes the moment each frame's last
//! orders are done instead. Frames queue behind each other, so a frame's
//! time runs from the later of its own submission and the end of the frame
//! before.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::gpu::GpuContext;

/// A frame the GPU has finished.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finished {
    /// Which frame, counted from 0.
    pub frame: u64,
    /// When its last orders were done.
    pub done: Instant,
    /// The GPU's time for it, ms.
    pub ms: f64,
}

/// Finished frames kept for a reader that comes late.
const KEEP: usize = 64;

#[derive(Default)]
struct State {
    /// Submitted, not finished: the frame and when it went out.
    waiting: VecDeque<(u64, Instant)>,
    last_done: Option<Instant>,
    finished: VecDeque<Finished>,
}

impl State {
    fn done(&mut self, frame: u64, now: Instant) {
        while let Some(&(f, sent)) = self.waiting.front() {
            if f > frame {
                break;
            }
            self.waiting.pop_front();
            if f < frame {
                continue;
            }
            let from = self.last_done.map_or(sent, |d| d.max(sent));
            self.last_done = Some(now);
            if self.finished.len() == KEEP {
                self.finished.pop_front();
            }
            self.finished.push_back(Finished {
                frame,
                done: now,
                ms: now.saturating_duration_since(from).as_secs_f64() * 1e3,
            });
        }
    }
}

pub struct FrameClock {
    state: Arc<Mutex<State>>,
    frame: u64,
    exact: bool,
}

impl FrameClock {
    pub fn new(adapter: &wgpu::Adapter) -> Self {
        Self {
            state: Arc::default(),
            frame: 0,
            exact: cfg!(target_os = "macos") && adapter.get_info().backend == wgpu::Backend::Metal,
        }
    }

    /// Whether times are right to a fraction of a millisecond however
    /// seldom the device is polled. Elsewhere a frame counts as done when
    /// a poll finds it so.
    pub fn exact(&self) -> bool {
        self.exact
    }

    /// Call right before the frame's first orders are submitted.
    pub fn sent(&mut self) {
        let mut s = self.state.lock().unwrap();
        // One that was never closed says nothing.
        s.waiting.retain(|w| w.0 != self.frame);
        s.waiting.push_back((self.frame, Instant::now()));
    }

    /// Submit the last orders of this frame, `enc` behind those `before`,
    /// and note when they are done.
    pub fn close(
        &mut self,
        ctx: &GpuContext,
        before: Option<wgpu::CommandBuffer>,
        enc: wgpu::CommandEncoder,
    ) -> Option<wgpu::SubmissionIndex> {
        let frame = self.frame;
        self.frame += 1;
        let state = self.state.clone();
        let done = move || state.lock().unwrap().done(frame, Instant::now());
        if self.exact {
            // Orders of its own behind the frame's: wgpu does not let one
            // encoder be used through itself and through Metal.
            let mut after = ctx.device.create_command_encoder(&Default::default());
            on_completed(&mut after, done);
            ctx.queue.submit(before.into_iter().chain([enc.finish(), after.finish()]))
        } else {
            let index = ctx.queue.submit(before.into_iter().chain([enc.finish()]));
            ctx.queue.on_submitted_work_done(done);
            index
        }
    }

    /// Frames finished since the last call, oldest first.
    pub fn take(&mut self) -> Vec<Finished> {
        self.state.lock().unwrap().finished.drain(..).collect()
    }
}

/// Have Metal itself call `done` the moment the orders so far are carried
/// out: wgpu's own callbacks wait for the next poll.
#[cfg(target_os = "macos")]
fn on_completed(enc: &mut wgpu::CommandEncoder, done: impl Fn() + Send + 'static) {
    use objc2_metal::MTLCommandBuffer;
    let block = block2::RcBlock::new(move |_| done());
    // SAFETY: the encoder is only asked for its command buffer, which gets
    // one more completion handler; Metal copies the block.
    unsafe {
        enc.as_hal_mut::<wgpu::hal::api::Metal, _, _>(|e| {
            if let Some(buffer) = e.and_then(|e| e.raw_command_buffer()) {
                buffer.addCompletedHandler(block2::RcBlock::as_ptr(&block));
            }
        });
    }
}

#[cfg(not(target_os = "macos"))]
fn on_completed(_: &mut wgpu::CommandEncoder, _: impl Fn() + Send + 'static) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn queued_frames_are_timed_from_the_end_of_the_one_before() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut s = State::default();
        s.waiting.extend([(0, at(0)), (1, at(5)), (2, at(100))]);
        s.done(0, at(20));
        s.done(1, at(38));
        // The GPU was idle before this one.
        s.done(2, at(107));
        let ms: Vec<f64> = s.finished.iter().map(|f| f.ms).collect();
        assert_eq!(ms, [20.0, 18.0, 7.0]);
        assert!(s.waiting.is_empty());
    }

    #[test]
    fn a_frame_that_never_reports_does_not_block_the_rest() {
        let t = Instant::now();
        let mut s = State::default();
        s.waiting.extend([(0, t), (1, t)]);
        s.done(1, t + Duration::from_millis(9));
        assert_eq!(s.finished.len(), 1);
        assert_eq!(s.finished[0].frame, 1);
    }
}
