//! Stable reason codes of the window and monitor lists (Task 037, LOC-1, ADR 0069 §6).
//!
//! The lists say WHY a source cannot be chosen with these language-independent codes (in `Availability`, `MonitorList::problem` and the topology
//! problems of `monitor_sys`); the application shows them in the interface language through its translation resources (`avail.<code>`), so this
//! crate holds no sentence of any language. A code may carry a diagnostic detail after `": "` (an error number, a limit, a nested code); the
//! detail is shown as it is. [`ALL`] lists every code (the application's tests require a translation of each).

/// The image of the window's process cannot be read (its identity cannot be established).
pub const PROCESS_IDENTITY_UNKNOWN: &str = "process-identity-unknown";
/// The window is protected against capture (display affinity).
pub const CAPTURE_PROTECTED: &str = "capture-protected";
/// The window is minimised.
pub const MINIMISED: &str = "minimised";
/// The window is hidden by the system (cloaked).
pub const CLOAKED: &str = "cloaked";
/// No CCD topology data for this desktop area (incomplete identification).
pub const NO_TOPOLOGY_DATA: &str = "no-topology-data";
/// An image source without a physical monitor.
pub const NO_PHYSICAL_MONITOR: &str = "no-physical-monitor";
/// The monitor is disconnected.
pub const DISCONNECTED: &str = "disconnected";
/// The monitor has no display mode.
pub const NO_DISPLAY_MODE: &str = "no-display-mode";
/// Clone mode: one image on several physical monitors (ambiguous identity).
pub const CLONE_MODE: &str = "clone-mode";
/// The device name appears more than once in the topology.
pub const AMBIGUOUS_DEVICE_NAME: &str = "ambiguous-device-name";
/// Another entry of the topology has the same identifiers.
pub const AMBIGUOUS_IDENTITY: &str = "ambiguous-identity";
/// The topology could not be read; detail: the problem code.
pub const TOPOLOGY_UNREADABLE: &str = "topology-unreadable";
/// Only the first monitors are listed; detail: the limit.
pub const LIST_TRUNCATED: &str = "list-truncated";
/// The topology kept changing while it was read.
pub const TOPOLOGY_CHANGING: &str = "topology-changing";
/// More image paths than the list holds; detail: the limit.
pub const TOO_MANY_PATHS: &str = "too-many-paths";
/// The topology reading failed; detail: the system error code.
pub const TOPOLOGY_READ_FAILED: &str = "topology-read-failed";

/// Every reason code.
pub const ALL: &[&str] = &[
    PROCESS_IDENTITY_UNKNOWN,
    CAPTURE_PROTECTED,
    MINIMISED,
    CLOAKED,
    NO_TOPOLOGY_DATA,
    NO_PHYSICAL_MONITOR,
    DISCONNECTED,
    NO_DISPLAY_MODE,
    CLONE_MODE,
    AMBIGUOUS_DEVICE_NAME,
    AMBIGUOUS_IDENTITY,
    TOPOLOGY_UNREADABLE,
    LIST_TRUNCATED,
    TOPOLOGY_CHANGING,
    TOO_MANY_PATHS,
    TOPOLOGY_READ_FAILED,
];

/// A code with a diagnostic detail.
pub fn with_detail(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{code}: {detail}")
}

/// Splits `code: detail` (the detail is `None` for a plain code).
pub fn split(reason: &str) -> (&str, Option<&str>) {
    match reason.split_once(": ") {
        Some((c, d)) => (c, Some(d)),
        None => (reason, None),
    }
}

/// Connection kinds without a product name (the others - VGA, DVI, HDMI, DisplayPort, UDI, Miracast - are names and stay as they are).
pub const CONNECTION_INTERNAL: &str = "internal";
pub const CONNECTION_INDIRECT: &str = "indirect";
pub const CONNECTION_OTHER: &str = "other";
pub const CONNECTION_UNKNOWN: &str = "unknown";
/// Every connection code that the application translates.
pub const CONNECTION_CODES: &[&str] = &[
    CONNECTION_INTERNAL,
    CONNECTION_INDIRECT,
    CONNECTION_OTHER,
    CONNECTION_UNKNOWN,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_language_independent_and_split_from_their_detail() {
        let mut v: Vec<&str> = ALL.to_vec();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), ALL.len());
        for c in ALL.iter().chain(CONNECTION_CODES) {
            assert!(c.chars().all(|x| x.is_ascii_lowercase() || x == '-'), "{c}");
        }
        assert_eq!(
            split(&with_detail(TOPOLOGY_READ_FAILED, 87)),
            (TOPOLOGY_READ_FAILED, Some("87"))
        );
        assert_eq!(split(MINIMISED), (MINIMISED, None));
        let nested = with_detail(TOPOLOGY_UNREADABLE, with_detail(TOPOLOGY_READ_FAILED, 5));
        assert_eq!(
            split(&nested),
            (TOPOLOGY_UNREADABLE, Some("topology-read-failed: 5"))
        );
    }
}
