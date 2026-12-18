//! Running independent pieces of a bake on several cores.
//!
//! Edits must give the same result on every machine, so work is only
//! split where the pieces do not read each other's output, and results
//! are always handed back in piece order: the number of cores changes how
//! long a bake takes and nothing else.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Threads a bake may use: the machine's cores, at most 8. `VOXEL_THREADS`
/// overrides it (1 runs everything on the calling thread).
pub fn threads() -> usize {
    if let Some(n) = std::env::var("VOXEL_THREADS").ok().and_then(|v| v.parse::<usize>().ok()) {
        return n.clamp(1, 64);
    }
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
}

/// `f(0), f(1), .. f(n - 1)`, worked out on up to [`threads`] threads and
/// returned in order.
pub fn map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    map_on(threads(), n, f)
}

/// [`map`] on a given number of threads.
pub fn map_on<T: Send>(threads: usize, n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let workers = threads.min(n);
    if workers <= 1 {
        return (0..n).map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                return done;
            }
            done.push((i, f(i)));
        }
    };
    let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
        let handles: Vec<_> = (1..workers).map(|_| s.spawn(work)).collect();
        let mut all = work();
        for h in handles {
            match h.join() {
                Ok(part) => all.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    });
    all.sort_unstable_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, v)| v).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_back_in_order_on_any_thread_count() {
        let want: Vec<usize> = (0..100).map(|i| i * i).collect();
        for t in [1, 2, 3, 8, 200] {
            assert_eq!(map_on(t, 100, |i| i * i), want);
        }
        assert!(map_on(4, 0, |i| i).is_empty());
    }
}
