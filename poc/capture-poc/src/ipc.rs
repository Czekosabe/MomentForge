//! Control protocol between the capture supervisor and its capture worker (Task 005, D-022). EXPERIMENTAL.
//!
//! Deliberately tiny: line-oriented text over the worker's standard input/output pipes. No video frames, textures or
//! other bulk data ever travel through it; every line is at most [`MAX_LINE`] bytes (longer input is cut and flagged).
//!
//! Supervisor → worker (stdin): `STOP` = finish the session in a controlled way. End of input = the supervisor is gone,
//! the worker must stop by itself.
//!
//! Worker → supervisor (stdout):
//! * `HELLO pid=<n>` once, right after start;
//! * `HB <progress> <elapsed_ms>` about every [`HEARTBEAT_MS`] ms: `progress` is the capture-loop iteration counter, which
//!   keeps advancing while the loop is alive (at least every 50 ms) and stands still when the loop is hung;
//! * `ERROR <text>` (single line) when the session could not run;
//! * `ENDED reason=<text> live_frames=<n> leased_textures=<n>` exactly once when the session finished and its resources
//!   were released.

/// Maximum accepted line length in bytes.
pub const MAX_LINE: usize = 512;
/// Heartbeat period of the worker in milliseconds.
pub const HEARTBEAT_MS: u64 = 250;

/// A message from the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerMsg {
    /// Process started.
    Hello {
        /// PID reported by the worker itself.
        pid: u32,
    },
    /// Liveness / progress.
    Heartbeat {
        /// Capture-loop iteration counter.
        progress: u64,
        /// Milliseconds since the worker started.
        elapsed_ms: u64,
    },
    /// Failure text.
    Error(String),
    /// Session finished.
    Ended {
        /// Stop reason of the capture session (`duration_elapsed`, `cancelled`, `window_gone`, ...).
        reason: String,
        /// Capture frames still alive when the session ended (must be 0).
        live_frames: i64,
        /// Pool textures still leased when the session ended (must be 0).
        leased_textures: u64,
    },
}

/// Formats a worker message as one line (without the line terminator).
#[must_use]
pub fn format_msg(m: &WorkerMsg) -> String {
    let one_line = |s: &str| {
        let t: String = s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        t.chars().take(300).collect::<String>()
    };
    match m {
        WorkerMsg::Hello { pid } => format!("HELLO pid={pid}"),
        WorkerMsg::Heartbeat {
            progress,
            elapsed_ms,
        } => format!("HB {progress} {elapsed_ms}"),
        WorkerMsg::Error(t) => format!("ERROR {}", one_line(t)),
        WorkerMsg::Ended {
            reason,
            live_frames,
            leased_textures,
        } => format!(
            "ENDED reason={} live_frames={live_frames} leased_textures={leased_textures}",
            one_line(reason).replace(' ', "_")
        ),
    }
}

/// Parses one worker line; `None` for anything that is not a well-formed message (never panics).
#[must_use]
pub fn parse_msg(line: &str) -> Option<WorkerMsg> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.len() > MAX_LINE {
        return None;
    }
    let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
    match head {
        "HELLO" => {
            let pid = rest.strip_prefix("pid=")?.trim().parse().ok()?;
            Some(WorkerMsg::Hello { pid })
        }
        "HB" => {
            let mut it = rest.split_whitespace();
            let progress = it.next()?.parse().ok()?;
            let elapsed_ms = it.next()?.parse().ok()?;
            if it.next().is_some() {
                return None;
            }
            Some(WorkerMsg::Heartbeat {
                progress,
                elapsed_ms,
            })
        }
        "ERROR" => Some(WorkerMsg::Error(rest.to_string())),
        "ENDED" => {
            let field = |k: &str| {
                rest.split_whitespace()
                    .find_map(|w| w.strip_prefix(&format!("{k}=")))
            };
            Some(WorkerMsg::Ended {
                reason: field("reason")?.to_string(),
                live_frames: field("live_frames")?.parse().ok()?,
                leased_textures: field("leased_textures")?.parse().ok()?,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        for m in [
            WorkerMsg::Hello { pid: 4242 },
            WorkerMsg::Heartbeat {
                progress: 7,
                elapsed_ms: 1500,
            },
            WorkerMsg::Error("device creation failed".into()),
            WorkerMsg::Ended {
                reason: "window_gone".into(),
                live_frames: 0,
                leased_textures: 0,
            },
        ] {
            assert_eq!(parse_msg(&format_msg(&m)).as_ref(), Some(&m), "{m:?}");
        }
    }

    #[test]
    fn malformed_and_oversized_lines_are_rejected_without_panicking() {
        for bad in [
            "",
            "HB",
            "HB x y",
            "HB 1",
            "HB 1 2 3",
            "HELLO",
            "HELLO pid=abc",
            "ENDED",
            "ENDED reason=x",
            "ENDED reason=x live_frames=a leased_textures=0",
            "STOP",
            "garbage line",
        ] {
            assert_eq!(parse_msg(bad), None, "{bad:?}");
        }
        let long = format!("ERROR {}", "x".repeat(MAX_LINE + 10));
        assert_eq!(parse_msg(&long), None);
    }

    #[test]
    fn error_text_is_forced_onto_one_bounded_line() {
        let l = format_msg(&WorkerMsg::Error(format!("a\nb\r\n{}", "z".repeat(1000))));
        assert!(!l.contains('\n') && !l.contains('\r'));
        assert!(l.len() <= MAX_LINE, "{}", l.len());
        assert!(parse_msg(&l).is_some());
    }

    #[test]
    fn ended_reason_never_contains_spaces() {
        let l = format_msg(&WorkerMsg::Ended {
            reason: "cancelled during init".into(),
            live_frames: 0,
            leased_textures: 0,
        });
        assert_eq!(
            parse_msg(&l),
            Some(WorkerMsg::Ended {
                reason: "cancelled_during_init".into(),
                live_frames: 0,
                leased_textures: 0
            })
        );
    }
}
