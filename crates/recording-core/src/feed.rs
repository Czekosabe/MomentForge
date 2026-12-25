//! The seam between a picture source and the recorder (Task 027, Phase 06-B).
//!
//! The recorder never knows where pictures come from: it asks a [`FrameFeed`] for the next event. The synthetic generator of Task 026 stays a built-in
//! source of the pipeline; a real capture (`crates/capture-win`, the only crate with `unsafe`) implements this trait for ONE verified window. Everything
//! that makes the recording safe - the bounded queue, fixed-rate gap filling, the identity-bound session state machine, the encoder helper, the manifest -
//! stays in this crate and is shared by every source. A feed reports the loss of its source and the return of a source; it never decides what to do
//! about either: the session compares the reported [`SourceBinding`] with the recorded one and refuses anything else.

use crate::RecError;
use crate::session::SourceBinding;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One thing a live source has to say.
#[derive(Debug)]
pub enum FeedEvent {
    /// A BGRA picture (`width * height * 4` bytes) of the recorded window. `at` is the moment the capture mechanism produced it (taken in the capture
    /// callback, before any queueing or copying); the recorder assigns the picture to its time slot by `at`, so that delays of its own thread do not move a
    /// picture into a neighbouring slot. `None` (synthetic sources): the picture belongs to the slot that is open when it is received.
    Picture { data: Vec<u8>, at: Option<Instant> },
    /// The source is gone (closed, another process, another window): no further pictures belong to the recording until it returns.
    Lost,
    /// A source is visible again; the session accepts it only when it equals the recorded binding.
    Returned(SourceBinding),
    /// Nothing happened within the timeout (a silent source is not a lost source).
    Idle,
    /// The recording was asked to stop (or the feed ended on its own).
    End,
}

/// What a live source counts about its own stage. Together with the recorder's counters these let every stage be told apart:
/// delivered by the source -> accepted by the recorder -> written -> duplicated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FeedStats {
    /// Pictures the capture mechanism handed to the feed (callbacks that arrived).
    pub delivered: u64,
    /// Pictures the feed could not take (its own bounded queue was full, or no buffer was free) and gave back at once.
    pub dropped_at_source: u64,
    /// Pictures closed WITHOUT a copy because a newer one was already waiting (the recorder takes the newest of a slot anyway).
    pub coalesced: u64,
    /// Pictures taken from the capture while the source was lost, minimised or hidden: never recorded.
    pub discarded_while_lost: u64,
    /// Pictures with a size other than the recorded one (the window was resized): never mixed into the recording.
    pub wrong_size: u64,
    /// GPU -> CPU copies made (one per picture handed on).
    pub copies: u64,
    pub copy_us_sum: u64,
    pub copy_us_max: u64,
    /// The most pictures the source held at one moment (its own queue plus the one being copied).
    pub max_in_flight: u64,
}

/// A bounded pool of picture buffers handed back and forth between the source and the writer: no allocation per picture once warm, and the number of
/// buffers that can exist is limited (a buffer returned to a full pool is simply freed).
#[derive(Debug)]
pub struct BufferPool {
    free: Mutex<Vec<Vec<u8>>>,
    capacity: usize,
    frame_bytes: usize,
}

impl BufferPool {
    pub fn new(capacity: usize, frame_bytes: usize) -> Arc<Self> {
        Arc::new(BufferPool {
            free: Mutex::new(Vec::new()),
            capacity,
            frame_bytes,
        })
    }

    pub fn frame_bytes(&self) -> usize {
        self.frame_bytes
    }

    /// A buffer of exactly `frame_bytes` bytes (contents unspecified): a recycled one when available.
    pub fn take(&self) -> Vec<u8> {
        let recycled = self.free.lock().ok().and_then(|mut f| f.pop());
        match recycled {
            Some(mut b) => {
                b.resize(self.frame_bytes, 0);
                b
            }
            None => vec![0u8; self.frame_bytes],
        }
    }

    /// Gives a buffer back; ignored (freed) when the pool is full or the buffer has the wrong size.
    pub fn put(&self, buf: Vec<u8>) {
        if buf.len() != self.frame_bytes {
            return;
        }
        if let Ok(mut f) = self.free.lock()
            && f.len() < self.capacity
        {
            f.push(buf);
        }
    }

    pub fn idle(&self) -> usize {
        self.free.lock().map(|f| f.len()).unwrap_or(0)
    }
}

/// A source of pictures for one recording. Methods are called from ONE thread (the recorder's producer thread).
pub trait FrameFeed: Send {
    /// The identity this feed is bound to (process id, process creation time, window handle); fully verified before the feed was created.
    fn binding(&self) -> SourceBinding;
    /// Starts delivering. Called once, when the recorder is ready to take pictures. Buffers come from `pool`.
    fn begin(&mut self, pool: Arc<BufferPool>) -> Result<(), RecError>;
    /// The next event, waiting at most `timeout`.
    fn next(&mut self, timeout: Duration) -> FeedEvent;
    fn stats(&self) -> FeedStats;
    /// The size of the pictures (width, height) when the feed knows it before [`FrameFeed::begin`] (a live capture does; the recording is set up with it).
    fn picture_size(&self) -> Option<(u32, u32)> {
        None
    }
    /// The recorder tells the source how far the start-up has got (Task 041, ADR 0071); `since_start_us` is the time since the start of the recording
    /// call. The default does nothing: only the supervisor-facing worker turns the phases into protocol lines. Called from the producer thread, never blocks.
    fn phase(&mut self, _phase: crate::startup::StartupPhase, _since_start_us: u64) {}
    /// Test seam (L-384): the recorder is about to take this step of the start-up; the answer is how much longer the disk work of the step takes (a slow
    /// disk). The default answers zero and no product source overrides it. Called from the producer thread, never after `Recording` was announced.
    fn start_step(&mut self, _step: crate::startup::StartStep) -> Duration {
        Duration::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pool_recycles_and_never_grows_past_its_capacity() {
        let pool = BufferPool::new(2, 16);
        let a = pool.take();
        let b = pool.take();
        let c = pool.take();
        assert_eq!((a.len(), b.len(), c.len()), (16, 16, 16));
        pool.put(a);
        pool.put(b);
        pool.put(c); // freed: the pool holds at most 2
        assert_eq!(pool.idle(), 2);
        let _ = pool.take();
        assert_eq!(pool.idle(), 1);
    }

    #[test]
    fn a_buffer_of_the_wrong_size_is_not_recycled() {
        let pool = BufferPool::new(4, 16);
        pool.put(vec![0u8; 15]);
        assert_eq!(pool.idle(), 0);
    }
}
