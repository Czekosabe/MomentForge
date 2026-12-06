//! Process identity for the registry of unfinished saves (Task 014, L-81): who runs a job now, and is the owner of an old entry still running.

use edit_core::recovery::{CleanupReport, Finding, Owner, Registry, cleanup, scan};
use proc_job::ProcessIdentity;

/// The owner record of this process (id and creation time).
#[must_use]
pub fn current_owner() -> Owner {
    let id = ProcessIdentity::current();
    Owner {
        pid: id.pid,
        start: id.start,
    }
}

/// True when the process an entry belongs to is running now (same id AND same creation time).
#[must_use]
pub fn owner_alive(o: Owner) -> bool {
    ProcessIdentity {
        pid: o.pid,
        start: o.start,
    }
    .is_alive()
}

/// Looks for unfinished saves of earlier sessions.
#[must_use]
pub fn find_unfinished(reg: &Registry) -> Vec<Finding> {
    scan(reg, &owner_alive)
}

/// Acts on [`find_unfinished`]'s result; leftover files are removed only when `remove_abandoned` is true.
#[must_use]
pub fn clean_unfinished(
    reg: &Registry,
    findings: &[Finding],
    remove_abandoned: bool,
) -> CleanupReport {
    cleanup(reg, findings, remove_abandoned)
}

/// One-line, plain-language description of a finding for the user.
#[must_use]
pub fn describe(f: &Finding) -> String {
    match f {
        Finding::Active(e) => format!(
            "a save to \"{}\" is still running (process {})",
            e.target.display(),
            e.owner.pid
        ),
        Finding::Stale(e) => format!(
            "an interrupted save to \"{}\" left nothing behind",
            e.target.display()
        ),
        Finding::Abandoned { entry, bytes } => format!(
            "an interrupted save to \"{}\" left an unfinished file of {bytes} bytes (\"{}\"); it is not a usable clip",
            entry.target.display(),
            entry.temp.display()
        ),
        Finding::Ambiguous { path, why } => {
            format!("\"{}\" was left alone: {why}", path.display())
        }
    }
}
