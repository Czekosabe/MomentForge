//! Source identity of the previewed window (REQ-PRV-04, L-252). A window handle alone is NOT an identity: the number can be reused after the window closed.
//! The chosen window is the same one only when ALL of these facts hold: the window exists, its owner is the chosen process id, that process was created at
//! the chosen time, and the application-supplied facts (window class and process image, folded into one token by [`facts_token`]) are the chosen ones.
//! Any fact that cannot be read (access denied, process gone) makes the answer [`Identity::Unconfirmed`], never "confirmed": ambiguity means no preview.
//! Not provable here: a window destroyed and re-created by the SAME process with the SAME class under the SAME handle value between two checks (L-252);
//! the checks run before and right after the registration and on every frame, which narrows that window to one frame but cannot close it.

use crate::controller::PreviewTarget;

/// The verdict of one identity check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Identity {
    /// Every fact matches the chosen window.
    Confirmed,
    /// A fact differs: the handle now names another window (another process, another creation time, another class or image).
    Mismatch,
    /// A fact could not be read or the choice itself is incomplete: nothing is shown.
    Unconfirmed,
}

/// What the system reports for the chosen handle right now (`None` = could not be read).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveFacts {
    pub window_exists: bool,
    pub owner_pid: Option<u32>,
    /// Creation time (FILETIME) of the CHOSEN process id, `None` when that process is not running or cannot be opened.
    pub process_start: Option<u64>,
    /// [`facts_token`] of the live window class and process image.
    pub facts: Option<u64>,
}

/// The judgement of a choice against the live facts. Pure: the same inputs always give the same verdict.
pub fn judge(target: &PreviewTarget, live: &LiveFacts) -> Identity {
    // an incomplete choice can never be confirmed (the same rule as the recorder's `verify_user_window`)
    if target.pid == 0 || target.hwnd == 0 || target.created == 0 || target.facts == 0 {
        return Identity::Unconfirmed;
    }
    if !live.window_exists {
        return Identity::Mismatch;
    }
    match live.owner_pid {
        None => return Identity::Unconfirmed,
        Some(p) if p != target.pid => return Identity::Mismatch,
        Some(_) => {}
    }
    match live.process_start {
        None => return Identity::Unconfirmed,
        Some(s) if s != target.created => return Identity::Mismatch,
        Some(_) => {}
    }
    match live.facts {
        None => Identity::Unconfirmed,
        Some(f) if f != target.facts => Identity::Mismatch,
        Some(_) => Identity::Confirmed,
    }
}

/// Folds the window class and the process image token into one non-zero 64-bit token (FNV-1a; not a secret, not a security boundary: both sides of the
/// comparison compute it the same way). An empty class or image gives 0, which [`judge`] treats as an incomplete choice.
pub fn facts_token(class: &str, image: &str) -> u64 {
    if class.is_empty() || image.is_empty() {
        return 0;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in class.bytes().chain(std::iter::once(0)).chain(image.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> PreviewTarget {
        PreviewTarget {
            hwnd: 0x1234,
            pid: 4242,
            created: 0xAAAA_BBBB,
            facts: facts_token("Notepad", "img:abc"),
        }
    }

    fn live() -> LiveFacts {
        LiveFacts {
            window_exists: true,
            owner_pid: Some(4242),
            process_start: Some(0xAAAA_BBBB),
            facts: Some(facts_token("Notepad", "img:abc")),
        }
    }

    #[test]
    fn every_fact_matching_confirms() {
        assert_eq!(judge(&target(), &live()), Identity::Confirmed);
    }

    #[test]
    fn the_same_handle_owned_by_another_process_is_a_mismatch() {
        let l = LiveFacts {
            owner_pid: Some(777),
            ..live()
        };
        assert_eq!(judge(&target(), &l), Identity::Mismatch);
    }

    #[test]
    fn the_same_process_id_with_another_creation_time_is_a_mismatch() {
        // a recycled process id: same pid, a process created later
        let l = LiveFacts {
            process_start: Some(0xAAAA_BBBC),
            ..live()
        };
        assert_eq!(judge(&target(), &l), Identity::Mismatch);
    }

    #[test]
    fn another_class_or_image_is_a_mismatch() {
        let l = LiveFacts {
            facts: Some(facts_token("Chrome_WidgetWin_1", "img:abc")),
            ..live()
        };
        assert_eq!(judge(&target(), &l), Identity::Mismatch);
        let l = LiveFacts {
            facts: Some(facts_token("Notepad", "img:other")),
            ..live()
        };
        assert_eq!(judge(&target(), &l), Identity::Mismatch);
    }

    #[test]
    fn a_window_that_no_longer_exists_is_a_mismatch() {
        let l = LiveFacts {
            window_exists: false,
            ..live()
        };
        assert_eq!(judge(&target(), &l), Identity::Mismatch);
    }

    #[test]
    fn an_unreadable_fact_is_unconfirmed_never_confirmed() {
        for l in [
            LiveFacts {
                owner_pid: None,
                ..live()
            },
            LiveFacts {
                process_start: None,
                ..live()
            },
            LiveFacts {
                facts: None,
                ..live()
            },
        ] {
            assert_eq!(judge(&target(), &l), Identity::Unconfirmed, "{l:?}");
        }
    }

    #[test]
    fn an_incomplete_choice_is_never_confirmed() {
        for t in [
            PreviewTarget {
                created: 0,
                ..target()
            },
            PreviewTarget {
                facts: 0,
                ..target()
            },
            PreviewTarget { pid: 0, ..target() },
            PreviewTarget {
                hwnd: 0,
                ..target()
            },
        ] {
            assert_eq!(judge(&t, &live()), Identity::Unconfirmed, "{t:?}");
        }
    }

    #[test]
    fn a_mismatch_wins_over_an_unreadable_later_fact() {
        // the owner differs AND the start could not be read: the answer is still "not this window"
        let l = LiveFacts {
            owner_pid: Some(1),
            process_start: None,
            facts: None,
            ..live()
        };
        assert_eq!(judge(&target(), &l), Identity::Mismatch);
    }

    #[test]
    fn the_facts_token_is_stable_nonzero_and_separates_class_from_image() {
        assert_eq!(facts_token("A", "b"), facts_token("A", "b"));
        assert_ne!(facts_token("A", "b"), facts_token("Ab", ""));
        assert_ne!(facts_token("A", "bc"), facts_token("Ab", "c"));
        assert_eq!(facts_token("", "x"), 0);
        assert_eq!(facts_token("x", ""), 0);
        assert_ne!(facts_token("x", "y"), 0);
    }
}
