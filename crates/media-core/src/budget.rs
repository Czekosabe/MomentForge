//! Cooperative cancellation and a wall-clock deadline for long-running, bounded work (probing, scanning).
//!
//! Std file I/O cannot be interrupted inside a system call; the budget is checked between reads, which bounds the work done on a slow but
//! responding file. A read that never returns (dead network share) cannot be cancelled by this mechanism (documented limitation).

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Shared flag set by whoever wants the work to stop.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// New, not cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Why the work was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The cancel token was set.
    Cancelled,
    /// The deadline passed.
    TimedOut,
}

/// A deadline plus an optional cancel token; single-threaded use per operation.
#[derive(Debug)]
pub struct Budget {
    deadline: Option<Instant>,
    cancel: Option<CancelToken>,
    tick: Cell<u32>,
}

impl Budget {
    /// No limits (tests, trusted callers).
    #[must_use]
    pub fn unlimited() -> Self {
        Self {
            deadline: None,
            cancel: None,
            tick: Cell::new(0),
        }
    }
    /// Deadline `timeout` from now and an optional cancel token.
    #[must_use]
    pub fn new(timeout: Duration, cancel: Option<CancelToken>) -> Self {
        Self {
            deadline: Instant::now().checked_add(timeout),
            cancel,
            tick: Cell::new(0),
        }
    }
    /// Cheap check meant to be called in loops (reads the clock every 32nd call; the cancel flag every call).
    ///
    /// # Errors
    /// `Stop` when cancelled or past the deadline.
    pub fn check(&self) -> Result<(), Stop> {
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            return Err(Stop::Cancelled);
        }
        let t = self.tick.get().wrapping_add(1);
        self.tick.set(t);
        if t.is_multiple_of(32)
            && let Some(d) = self.deadline
            && Instant::now() >= d
        {
            return Err(Stop::TimedOut);
        }
        Ok(())
    }
}
