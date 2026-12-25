//! Bounded local export queue (Task 016, Phase 05-B, EXP-QUEUE-01). Pure model: it decides what runs next and what a cancel means; it starts nothing itself.
//!
//! Rules (REQ-EXP-QUEUE):
//! - at most [`MAX_JOBS`] entries in total (waiting, running and finished history together); a finished entry is dropped to make room, a waiting or running one never;
//! - at most ONE job is active (one encode at a time: the encoder, the disk and the memory budget of the application are sized for one);
//! - statuses: pending → active → done / failed / cancelled; a pending job can be cancelled (it is only removed from the line), an active one is asked to stop
//!   (the executor's cancel token) and is marked cancelled when the executor reports it;
//! - the source of a pending job is validated immediately BEFORE it starts; a job whose source disappeared or changed becomes `Failed` without any temporary file;
//! - nothing is written for a job that has not started (the queue holds descriptions, not files);
//! - closing the application: every pending job becomes cancelled, the active one is asked to stop (its own save protocol removes the unfinished temporary file).
//!
//! The queue is in memory only (a persistent queue is a separate requirement; the crash-recovery registry of Task 014 already covers an interrupted active job).
use crate::lang::MsgLang;

/// Most entries (waiting + running + finished history) the queue holds.
pub const MAX_JOBS: usize = 16;

/// Where a job is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    /// Waiting for its turn.
    Pending,
    /// Being encoded now.
    Active,
    /// Finished with files published.
    Done,
    /// Stopped by the person (waiting job removed from the line, or the active one stopped).
    Cancelled,
    /// Could not be done (the reason, ready to show).
    Failed(String),
}

impl JobStatus {
    /// Pending or active.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self, JobStatus::Pending | JobStatus::Active)
    }

    /// Short label for a list.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            JobStatus::Pending => "oczekuje",
            JobStatus::Active => "w toku",
            JobStatus::Done => "gotowe",
            JobStatus::Cancelled => "anulowano",
            JobStatus::Failed(_) => "błąd",
        }
    }

    /// [`JobStatus::label`] in the language the caller names.
    #[must_use]
    pub fn label_in(&self, lang: MsgLang) -> &'static str {
        match (lang, self) {
            (MsgLang::Pl, s) => s.label(),
            (MsgLang::En, JobStatus::Pending) => "waiting",
            (MsgLang::En, JobStatus::Active) => "running",
            (MsgLang::En, JobStatus::Done) => "done",
            (MsgLang::En, JobStatus::Cancelled) => "cancelled",
            (MsgLang::En, JobStatus::Failed(_)) => "failed",
        }
    }
}

/// One entry.
#[derive(Debug, Clone)]
pub struct QueuedJob<T> {
    /// Identity (never reused within one queue).
    pub id: u64,
    /// What the person sees in the list.
    pub label: String,
    /// What the executor needs (the request, the ranges, the paths).
    pub payload: T,
    /// Where it is.
    pub status: JobStatus,
}

/// Why a job could not be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    /// The queue holds [`MAX_JOBS`] open jobs.
    Full,
}

/// What a cancel request meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    /// A waiting job was removed from the line; nothing had been written.
    Removed,
    /// The job is running: the caller must trip its cancel token; [`ExportQueue::finish`] closes the entry.
    StopActive,
    /// No such job, or it already ended.
    Nothing,
}

/// The queue.
#[derive(Debug, Clone)]
pub struct ExportQueue<T> {
    jobs: Vec<QueuedJob<T>>,
    next_id: u64,
}

impl<T> Default for ExportQueue<T> {
    fn default() -> Self {
        ExportQueue {
            jobs: Vec::new(),
            next_id: 1,
        }
    }
}

impl<T> ExportQueue<T> {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// All entries in order of adding.
    #[must_use]
    pub fn jobs(&self) -> &[QueuedJob<T>] {
        &self.jobs
    }

    /// The running job, if any.
    #[must_use]
    pub fn active(&self) -> Option<&QueuedJob<T>> {
        self.jobs.iter().find(|j| j.status == JobStatus::Active)
    }

    /// Number of jobs that wait or run.
    #[must_use]
    pub fn open_count(&self) -> usize {
        self.jobs.iter().filter(|j| j.status.is_open()).count()
    }

    /// Adds a job at the end of the line. When the queue is full of open jobs this is refused; otherwise the oldest finished entry makes room.
    pub fn push(&mut self, label: impl Into<String>, payload: T) -> Result<u64, QueueError> {
        if self.jobs.len() >= MAX_JOBS {
            let Some(pos) = self.jobs.iter().position(|j| !j.status.is_open()) else {
                return Err(QueueError::Full);
            };
            self.jobs.remove(pos);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.jobs.push(QueuedJob {
            id,
            label: label.into(),
            payload,
            status: JobStatus::Pending,
        });
        Ok(id)
    }

    /// Starts the next waiting job unless one is already running. `validate` is called for each waiting job right before it would start; a job it rejects
    /// becomes `Failed` (with the reason) and the next one is tried. Returns the index of the job now active.
    pub fn start_next(&mut self, validate: impl Fn(&T) -> Result<(), String>) -> Option<usize> {
        if self.active().is_some() {
            return None;
        }
        for i in 0..self.jobs.len() {
            if self.jobs[i].status != JobStatus::Pending {
                continue;
            }
            match validate(&self.jobs[i].payload) {
                Ok(()) => {
                    self.jobs[i].status = JobStatus::Active;
                    return Some(i);
                }
                Err(why) => self.jobs[i].status = JobStatus::Failed(why),
            }
        }
        None
    }

    /// The executor ended the active job `id`: `Ok` = files published, `Err(reason)` = failed; `cancelled` = it stopped because it was asked to.
    /// Returns `false` when `id` is not the active job.
    pub fn finish(&mut self, id: u64, result: Result<(), String>, cancelled: bool) -> bool {
        let Some(j) = self
            .jobs
            .iter_mut()
            .find(|j| j.id == id && j.status == JobStatus::Active)
        else {
            return false;
        };
        j.status = match (cancelled, result) {
            (true, _) => JobStatus::Cancelled,
            (false, Ok(())) => JobStatus::Done,
            (false, Err(e)) => JobStatus::Failed(e),
        };
        true
    }

    /// The person cancels job `id`.
    pub fn cancel(&mut self, id: u64) -> CancelOutcome {
        match self.jobs.iter_mut().find(|j| j.id == id) {
            Some(j) if j.status == JobStatus::Pending => {
                j.status = JobStatus::Cancelled;
                CancelOutcome::Removed
            }
            Some(j) if j.status == JobStatus::Active => CancelOutcome::StopActive,
            _ => CancelOutcome::Nothing,
        }
    }

    /// The application closes: every waiting job is cancelled; returns the id of the job that must be stopped (the running one), if any.
    pub fn close_all(&mut self) -> Option<u64> {
        let mut running = None;
        for j in &mut self.jobs {
            match j.status {
                JobStatus::Pending => j.status = JobStatus::Cancelled,
                JobStatus::Active => running = Some(j.id),
                _ => {}
            }
        }
        running
    }

    /// Removes the finished entries (the list is cleared by the person).
    pub fn clear_finished(&mut self) {
        self.jobs.retain(|j| j.status.is_open());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(_: &u32) -> Result<(), String> {
        Ok(())
    }

    #[test]
    fn only_one_job_is_active_and_the_order_is_kept() {
        let mut q = ExportQueue::new();
        let a = q.push("a", 1u32).unwrap();
        let b = q.push("b", 2u32).unwrap();
        assert_eq!(q.start_next(ok), Some(0));
        assert_eq!(q.start_next(ok), None, "a second encode must not start");
        assert!(q.finish(a, Ok(()), false));
        assert_eq!(q.start_next(ok), Some(1));
        assert_eq!(q.active().map(|j| j.id), Some(b));
        assert!(q.finish(b, Err("koder się zawiesił".into()), false));
        assert_eq!(q.jobs()[0].status, JobStatus::Done);
        assert_eq!(
            q.jobs()[1].status,
            JobStatus::Failed("koder się zawiesił".into())
        );
        assert_eq!(q.start_next(ok), None);
    }

    #[test]
    fn the_queue_is_bounded_and_makes_room_only_from_finished_entries() {
        let mut q = ExportQueue::new();
        for i in 0..MAX_JOBS {
            q.push(format!("j{i}"), i as u32).unwrap();
        }
        assert_eq!(q.push("one too many", 99), Err(QueueError::Full));
        assert_eq!(q.jobs().len(), MAX_JOBS);
        // finish the first one: its entry may be dropped for a new job
        q.start_next(ok);
        let first = q.jobs()[0].id;
        q.finish(first, Ok(()), false);
        assert!(q.push("fits now", 100).is_ok());
        assert_eq!(q.jobs().len(), MAX_JOBS);
        assert!(q.jobs().iter().all(|j| j.id != first));
        // a running job is never dropped for room
        let mut q = ExportQueue::new();
        for i in 0..MAX_JOBS {
            q.push("x", i as u32).unwrap();
        }
        q.start_next(ok);
        assert_eq!(q.push("y", 0), Err(QueueError::Full));
        assert!(q.active().is_some());
    }

    #[test]
    fn cancelling_a_waiting_job_removes_it_from_the_line_and_it_never_runs() {
        let mut q = ExportQueue::new();
        let a = q.push("a", 1u32).unwrap();
        let b = q.push("b", 2u32).unwrap();
        let c = q.push("c", 3u32).unwrap();
        assert_eq!(q.cancel(b), CancelOutcome::Removed);
        assert_eq!(q.start_next(ok), Some(0));
        q.finish(a, Ok(()), false);
        assert_eq!(q.start_next(ok), Some(2), "the cancelled job is skipped");
        assert_eq!(q.active().map(|j| j.id), Some(c));
        assert_eq!(q.cancel(b), CancelOutcome::Nothing, "already ended");
        assert_eq!(q.cancel(999), CancelOutcome::Nothing);
    }

    #[test]
    fn cancelling_the_active_job_asks_the_executor_and_closes_on_its_report() {
        let mut q = ExportQueue::new();
        let a = q.push("a", 1u32).unwrap();
        q.start_next(ok);
        assert_eq!(q.cancel(a), CancelOutcome::StopActive);
        assert_eq!(
            q.active().map(|j| j.id),
            Some(a),
            "still running until the executor reports"
        );
        assert!(q.finish(a, Err("przerwano".into()), true));
        assert_eq!(q.jobs()[0].status, JobStatus::Cancelled);
        assert!(
            !q.finish(a, Ok(()), false),
            "a finished job cannot finish again"
        );
    }

    #[test]
    fn a_source_that_is_gone_fails_the_job_before_it_starts_and_the_next_one_runs() {
        let mut q = ExportQueue::new();
        q.push("missing", 0u32).unwrap();
        q.push("fine", 5u32).unwrap();
        let started = q.start_next(|p| {
            if *p == 0 {
                Err("plik źródłowy zniknął".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(started, Some(1));
        assert_eq!(
            q.jobs()[0].status,
            JobStatus::Failed("plik źródłowy zniknął".into())
        );
    }

    #[test]
    fn closing_cancels_everything_waiting_and_names_the_running_job() {
        let mut q = ExportQueue::new();
        let a = q.push("a", 1u32).unwrap();
        q.push("b", 2u32).unwrap();
        q.push("c", 3u32).unwrap();
        q.start_next(ok);
        assert_eq!(q.close_all(), Some(a));
        assert_eq!(q.jobs()[1].status, JobStatus::Cancelled);
        assert_eq!(q.jobs()[2].status, JobStatus::Cancelled);
        assert_eq!(q.open_count(), 1, "only the running job is still open");
        assert_eq!(q.start_next(ok), None);
        q.finish(a, Err("zamknięcie".into()), true);
        assert_eq!(q.open_count(), 0);
        q.clear_finished();
        assert!(q.jobs().is_empty());
    }

    #[test]
    fn ids_are_never_reused() {
        let mut q = ExportQueue::new();
        let a = q.push("a", 1u32).unwrap();
        q.cancel(a);
        q.clear_finished();
        let b = q.push("b", 2u32).unwrap();
        assert_ne!(a, b);
    }
}
