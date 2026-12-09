//! A bounded queue between a producer (capture) and a consumer (writer/encoder). Capacity and the overflow policy are explicit and every drop is counted:
//! a recorder must never grow memory without limit and must never lose frames silently.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What happens when the queue is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowPolicy {
    /// The oldest queued item is evicted (live capture: the newest picture is the most useful one).
    DropOldest,
    /// The new item is refused and returned to the producer.
    RejectNew,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueStats {
    pub pushed: u64,
    pub popped: u64,
    /// Items evicted or refused because the queue was full.
    pub dropped: u64,
    pub high_water: usize,
}

#[derive(Debug)]
pub enum PushResult<T> {
    Accepted,
    /// `DropOldest`: the new item was accepted and this old one was evicted.
    Evicted(T),
    /// `RejectNew`: the queue was full, the item comes back.
    Rejected(T),
    /// The queue is closed, the item comes back.
    Closed(T),
}

#[derive(Debug)]
pub enum PopResult<T> {
    Item(T),
    Timeout,
    /// Closed and drained.
    Closed,
}

#[derive(Debug)]
struct Inner<T> {
    items: VecDeque<T>,
    closed: bool,
    stats: QueueStats,
}

#[derive(Debug)]
pub struct BoundedQueue<T> {
    inner: Mutex<Inner<T>>,
    cv: Condvar,
    capacity: usize,
    policy: OverflowPolicy,
}

impl<T> BoundedQueue<T> {
    /// `capacity` is clamped to at least 1.
    pub fn new(capacity: usize, policy: OverflowPolicy) -> Self {
        let capacity = capacity.max(1);
        BoundedQueue {
            inner: Mutex::new(Inner {
                items: VecDeque::with_capacity(capacity),
                closed: false,
                stats: QueueStats::default(),
            }),
            cv: Condvar::new(),
            capacity,
            policy,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.lock().items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn stats(&self) -> QueueStats {
        self.lock().stats
    }

    pub fn push(&self, item: T) -> PushResult<T> {
        let mut g = self.lock();
        if g.closed {
            return PushResult::Closed(item);
        }
        let mut evicted = None;
        if g.items.len() >= self.capacity {
            match self.policy {
                OverflowPolicy::RejectNew => {
                    g.stats.dropped += 1;
                    return PushResult::Rejected(item);
                }
                OverflowPolicy::DropOldest => {
                    evicted = g.items.pop_front();
                    g.stats.dropped += 1;
                }
            }
        }
        g.items.push_back(item);
        g.stats.pushed += 1;
        let len = g.items.len();
        g.stats.high_water = g.stats.high_water.max(len);
        drop(g);
        self.cv.notify_one();
        match evicted {
            Some(old) => PushResult::Evicted(old),
            None => PushResult::Accepted,
        }
    }

    /// Waits up to `timeout` for an item. After `close` the remaining items are still delivered, then `Closed` is returned.
    pub fn pop_timeout(&self, timeout: Duration) -> PopResult<T> {
        let deadline = Instant::now() + timeout;
        let mut g = self.lock();
        loop {
            if let Some(item) = g.items.pop_front() {
                g.stats.popped += 1;
                return PopResult::Item(item);
            }
            if g.closed {
                return PopResult::Closed;
            }
            let now = Instant::now();
            if now >= deadline {
                return PopResult::Timeout;
            }
            let (ng, _) = self
                .cv
                .wait_timeout(g, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            g = ng;
        }
    }

    /// No more pushes are accepted; waiting consumers wake up.
    pub fn close(&self) {
        self.lock().closed = true;
        self.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn drop_oldest_keeps_the_newest_and_counts() {
        let q = BoundedQueue::new(3, OverflowPolicy::DropOldest);
        for i in 0..5u32 {
            let r = q.push(i);
            if i >= 3 {
                assert!(matches!(r, PushResult::Evicted(v) if v == i - 3));
            }
        }
        assert_eq!(q.len(), 3);
        let s = q.stats();
        assert_eq!((s.pushed, s.dropped, s.high_water), (5, 2, 3));
        let got: Vec<u32> = (0..3)
            .filter_map(|_| match q.pop_timeout(Duration::from_millis(10)) {
                PopResult::Item(v) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(got, vec![2, 3, 4]);
    }

    #[test]
    fn reject_new_returns_the_item_and_counts() {
        let q = BoundedQueue::new(1, OverflowPolicy::RejectNew);
        assert!(matches!(q.push(1u8), PushResult::Accepted));
        assert!(matches!(q.push(2u8), PushResult::Rejected(2)));
        assert_eq!(q.stats().dropped, 1);
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn capacity_zero_is_clamped_to_one() {
        let q: BoundedQueue<u8> = BoundedQueue::new(0, OverflowPolicy::RejectNew);
        assert_eq!(q.capacity(), 1);
    }

    #[test]
    fn close_drains_then_reports_closed_and_refuses_pushes() {
        let q = BoundedQueue::new(4, OverflowPolicy::RejectNew);
        assert!(matches!(q.push(7u8), PushResult::Accepted));
        q.close();
        assert!(matches!(q.push(8u8), PushResult::Closed(8)));
        assert!(matches!(
            q.pop_timeout(Duration::from_millis(5)),
            PopResult::Item(7)
        ));
        assert!(matches!(
            q.pop_timeout(Duration::from_millis(5)),
            PopResult::Closed
        ));
    }

    #[test]
    fn pop_times_out_on_an_empty_open_queue() {
        let q: BoundedQueue<u8> = BoundedQueue::new(2, OverflowPolicy::DropOldest);
        let t = Instant::now();
        assert!(matches!(
            q.pop_timeout(Duration::from_millis(30)),
            PopResult::Timeout
        ));
        assert!(t.elapsed() >= Duration::from_millis(25));
    }

    #[test]
    fn a_blocked_consumer_wakes_on_push_and_on_close() {
        let q = Arc::new(BoundedQueue::new(2, OverflowPolicy::DropOldest));
        let q2 = Arc::clone(&q);
        let h = std::thread::spawn(move || q2.pop_timeout(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(30));
        let _ = q.push(42u32);
        assert!(matches!(h.join().map_err(|_| ()), Ok(PopResult::Item(42))));
        let q3 = Arc::clone(&q);
        let h = std::thread::spawn(move || q3.pop_timeout(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(30));
        q.close();
        assert!(matches!(h.join().map_err(|_| ()), Ok(PopResult::Closed)));
    }

    #[test]
    fn concurrent_producers_never_exceed_capacity() {
        let q = Arc::new(BoundedQueue::new(8, OverflowPolicy::DropOldest));
        let mut hs = Vec::new();
        for t in 0..4u32 {
            let q = Arc::clone(&q);
            hs.push(std::thread::spawn(move || {
                for i in 0..1000u32 {
                    let _ = q.push(t * 10_000 + i);
                    assert!(q.len() <= 8);
                }
            }));
        }
        for h in hs {
            assert!(h.join().is_ok());
        }
        let s = q.stats();
        assert_eq!(s.pushed, 4000);
        assert_eq!(s.dropped, 4000 - q.len() as u64);
        assert!(s.high_water <= 8);
    }
}
