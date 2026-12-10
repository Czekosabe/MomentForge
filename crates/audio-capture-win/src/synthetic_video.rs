//! A minimal picture source for audio-only scenarios (Task 029): small numbered pictures at a fixed rate, produced in this process - no window, no screen.

use recording_core::RecError;
use recording_core::feed::{BufferPool, FeedEvent, FeedStats, FrameFeed};
use recording_core::session::SourceBinding;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Delivers `width x height` pictures every `period`, stamped with the moment they were made.
#[derive(Debug)]
pub struct ClockFeed {
    width: usize,
    height: usize,
    period: Duration,
    pool: Option<Arc<BufferPool>>,
    next_at: Option<Instant>,
    index: u32,
    stats: FeedStats,
    binding: SourceBinding,
}

impl ClockFeed {
    #[must_use]
    pub fn new(width: usize, height: usize, fps: u32) -> ClockFeed {
        let me = proc_job::ProcessIdentity::current();
        ClockFeed {
            width,
            height,
            period: Duration::from_nanos(1_000_000_000 / u64::from(fps.max(1))),
            pool: None,
            next_at: None,
            index: 0,
            stats: FeedStats::default(),
            binding: SourceBinding {
                pid: me.pid,
                created: me.start,
                hwnd: 1,
            },
        }
    }
}

impl FrameFeed for ClockFeed {
    fn binding(&self) -> SourceBinding {
        self.binding
    }
    fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), RecError> {
        recording_core::synthetic::check_size(self.width, self.height)?;
        self.pool = Some(pool);
        self.next_at = Some(Instant::now());
        Ok(())
    }
    fn next(&mut self, timeout: Duration) -> FeedEvent {
        let (Some(pool), Some(due)) = (self.pool.as_ref(), self.next_at) else {
            return FeedEvent::End;
        };
        let now = Instant::now();
        if now < due {
            std::thread::sleep((due - now).min(timeout));
            if Instant::now() < due {
                return FeedEvent::Idle;
            }
        }
        let mut data = pool.take();
        recording_core::synthetic::fill_bgra(&mut data, self.width, self.height, self.index);
        self.index = self.index.wrapping_add(1);
        self.stats.delivered += 1;
        self.next_at = Some(due + self.period);
        FeedEvent::Picture {
            data,
            at: Some(Instant::now()),
        }
    }
    fn stats(&self) -> FeedStats {
        self.stats
    }
}
