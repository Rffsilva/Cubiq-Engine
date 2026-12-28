//! How long the scripts have run this tick, and what of that is theirs.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A script is looked at every few hundred steps, which take well under a
/// millisecond. When more than this passed since the last look, ns, the
/// computer stood still (or one of the engine's functions was slow).
const FREEZE: u64 = 10_000_000;
/// Most of such time forgiven in one tick, ns: an endless loop around a
/// slow function must still end.
const FORGIVEN: u64 = 250_000_000;

/// All times in ns: `now` on the wall clock, `cpu` of this thread.
#[derive(Default)]
pub struct Clock {
    /// When the scripts' time is up.
    deadline: AtomicU64,
    /// The thread's processor time then.
    cpu_end: AtomicU64,
    /// The last look.
    seen: AtomicU64,
    /// Freezes that may still be forgiven.
    spare: AtomicU64,
}

impl Clock {
    /// Give the scripts `budget` from now.
    pub fn start(&self, now: u64, cpu: u64, budget: u64) {
        self.deadline.store(now.saturating_add(budget), Relaxed);
        self.cpu_end.store(cpu.saturating_add(budget), Relaxed);
        self.seen.store(now, Relaxed);
        self.spare.store(FORGIVEN, Relaxed);
    }

    /// No scripts run: no limit.
    pub fn stop(&self) {
        self.deadline.store(u64::MAX, Relaxed);
    }

    pub fn left(&self, now: u64) -> u64 {
        self.deadline.load(Relaxed).saturating_sub(now)
    }

    /// This much passed that is not the scripts' time.
    pub fn add(&self, wall: u64, cpu: u64) {
        self.more(wall, cpu);
        // Not a freeze: but one just before it still shows.
        self.seen.store(self.seen.load(Relaxed).saturating_add(wall), Relaxed);
    }

    fn more(&self, wall: u64, cpu: u64) {
        self.deadline.store(self.deadline.load(Relaxed).saturating_add(wall), Relaxed);
        self.cpu_end.store(self.cpu_end.load(Relaxed).saturating_add(cpu), Relaxed);
    }

    /// Look at the clock: is the scripts' time up?
    pub fn is_up(&self, now: u64, cpu: impl Fn() -> u64) -> bool {
        // A rented computer is halted by its host now and then, for 100 ms
        // and more, and counts that as the program's own processor time.
        let gap = now.saturating_sub(self.seen.swap(now, Relaxed));
        if gap > FREEZE {
            let free = gap.min(self.spare.load(Relaxed));
            self.spare.fetch_sub(free, Relaxed);
            self.more(free, free);
        }
        if now <= self.deadline.load(Relaxed) {
            return false;
        }
        // The system may have paused this thread (a game that is just
        // opening its window, a busy computer): not the script's time either.
        let left = self.cpu_end.load(Relaxed).saturating_sub(cpu());
        if left > 0 {
            self.deadline.store(now + left, Relaxed);
        }
        left == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// Run in steps of `step` until the time is up; when that was, in ms.
    fn runs(c: &Clock, from: u64, step: u64) -> u64 {
        let mut t = from;
        while !c.is_up(t, || t) {
            t += step;
        }
        t / MS
    }

    #[test]
    fn a_frozen_computer_is_not_the_scripts_fault() {
        let c = Clock::default();
        c.start(0, 0, 50 * MS);
        assert_eq!(runs(&c, 0, MS / 4), 50, "an endless loop");
        c.start(0, 0, 50 * MS);
        for t in 0..20 {
            assert!(!c.is_up(t * MS, || t * MS));
        }
        // Stands still for 166 ms, all of it counted as processor time.
        assert!(!c.is_up(185 * MS, || 185 * MS));
        assert!((30 * MS..=32 * MS).contains(&c.left(185 * MS)), "{}", c.left(185 * MS));
        assert!((215..=217).contains(&runs(&c, 185 * MS, MS / 4)));
    }

    #[test]
    fn an_endless_loop_of_slow_calls_ends() {
        let c = Clock::default();
        c.start(0, 0, 50 * MS);
        assert!((300..=360).contains(&runs(&c, 0, 20 * MS)));
    }

    #[test]
    fn a_paused_thread_and_untimed_work_do_not_count() {
        let c = Clock::default();
        c.start(0, 0, 50 * MS);
        c.spare.store(0, Relaxed);
        assert!(!c.is_up(80 * MS, || 10 * MS));
        assert_eq!(c.left(80 * MS), 40 * MS);
        c.start(0, 0, 50 * MS);
        c.add(100 * MS, 100 * MS);
        assert!(!c.is_up(140 * MS, || 140 * MS), "40 ms, frozen, right after");
        assert_eq!(c.spare.load(Relaxed), FORGIVEN - 40 * MS);
        c.stop();
        assert!(!c.is_up(u64::MAX - 1, || 0));
    }
}
