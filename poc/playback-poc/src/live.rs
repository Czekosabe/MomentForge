//! Live-object counters of the playback PoC (Task 008, L-38): how many sources, presenters, frames, device handles and worker threads exist
//! right now. A leak of application objects shows up here independently of process memory, which also contains driver allocations.
//! EXPERIMENTAL; safe code only.

use std::sync::atomic::{AtomicI64, Ordering};

/// Live video sources (Source Reader + decoder).
pub static VIDEO_SOURCES: AtomicI64 = AtomicI64::new(0);
/// Live audio sources (one Source Reader per track).
pub static AUDIO_SOURCES: AtomicI64 = AtomicI64::new(0);
/// Live presenters (video processor + off-screen target).
pub static PRESENTERS: AtomicI64 = AtomicI64::new(0);
/// Live decoded frames (each pins a decoder surface).
pub static FRAMES: AtomicI64 = AtomicI64::new(0);
/// Live `Gpu` handles (clones of the device wrapper; the underlying device is counted by the COM reference probe instead).
pub static GPU_HANDLES: AtomicI64 = AtomicI64::new(0);
/// Running worker threads of the player (video, audio readers, mixer).
pub static THREADS: AtomicI64 = AtomicI64::new(0);

/// RAII counter: +1 while it exists.
#[derive(Debug)]
pub struct Guard(&'static AtomicI64);

impl Guard {
    /// Increments `counter` until the guard is dropped.
    #[must_use]
    pub fn new(counter: &'static AtomicI64) -> Self {
        counter.fetch_add(1, Ordering::Relaxed);
        Self(counter)
    }
}

impl Clone for Guard {
    fn clone(&self) -> Self {
        Self::new(self.0)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Current values, in a fixed order, for reports.
#[must_use]
pub fn snapshot() -> [(&'static str, i64); 6] {
    [
        ("video_sources", VIDEO_SOURCES.load(Ordering::Relaxed)),
        ("audio_sources", AUDIO_SOURCES.load(Ordering::Relaxed)),
        ("presenters", PRESENTERS.load(Ordering::Relaxed)),
        ("frames", FRAMES.load(Ordering::Relaxed)),
        ("gpu_handles", GPU_HANDLES.load(Ordering::Relaxed)),
        ("threads", THREADS.load(Ordering::Relaxed)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_COUNTER: AtomicI64 = AtomicI64::new(0);

    #[test]
    fn guard_counts_creation_clone_and_drop() {
        let g = Guard::new(&TEST_COUNTER);
        assert_eq!(TEST_COUNTER.load(Ordering::Relaxed), 1);
        let g2 = g.clone();
        assert_eq!(TEST_COUNTER.load(Ordering::Relaxed), 2);
        drop(g);
        assert_eq!(TEST_COUNTER.load(Ordering::Relaxed), 1);
        drop(g2);
        assert_eq!(TEST_COUNTER.load(Ordering::Relaxed), 0);
    }
}
