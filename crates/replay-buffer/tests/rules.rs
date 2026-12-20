//! The rules of the buffer model (Task 046 §4): rotation, pins, the Save Clip contract, limits, partial buffers, source changes, faults, restart.

use replay_buffer::{
    Buffer, BufferError, Limits, SaveOutcome, SegmentNo, SegmentState, SessionId, SourceKey,
    SourceKind,
};

const S: u64 = 1_000_000; // one second in microseconds
const MB: u64 = 1_000_000;

fn limits(history_s: u64) -> Limits {
    Limits {
        history: history_s * S,
        max_bytes: 10_000 * MB,
        max_segments: 10_000,
        max_saves: 8,
    }
}

fn src(t: u64) -> SourceKey {
    SourceKey {
        kind: SourceKind::Synthetic,
        token: t,
    }
}

fn new_buf(history_s: u64) -> Buffer {
    let mut b = Buffer::new(limits(history_s)).expect("limits");
    b.begin_session(src(1));
    b
}

/// Writes whole 1-second segments of `bytes` each from second `from` for `secs` seconds; returns the evictions made.
fn fill(b: &mut Buffer, from: u64, secs: u64, bytes: u64) -> usize {
    let mut ev = 0;
    for i in 0..secs {
        let t0 = (from + i) * S;
        ev += b.open_segment(t0).expect("open").1.len();
        ev += b.append(bytes, t0 + S).expect("append").len();
        ev += b.seal(t0 + S).expect("seal").len();
    }
    ev
}

#[test]
fn rotation_keeps_the_history_and_bounds_the_memory() {
    let mut b = new_buf(300);
    let ev = fill(&mut b, 0, 1200, 2_500_000); // 20 minutes at 20 Mb/s
    let h = b.available_history();
    assert!((300 * S..=301 * S).contains(&h), "history {h}");
    assert!(ev > 800, "old segments were handed back for deletion: {ev}");
    assert!(b.stats().bytes <= 302 * 2_500_000);
    b.verify().unwrap();
}

#[test]
fn the_open_segment_is_never_evicted_and_there_is_only_one() {
    let mut b = new_buf(15);
    fill(&mut b, 0, 100, 1000);
    let (no, _) = b.open_segment(100 * S).unwrap();
    assert_eq!(
        b.open_segment(101 * S).unwrap_err(),
        BufferError::OpenSegmentExists
    );
    b.append(10, 100 * S + 500_000).unwrap();
    let segs = b.segments();
    assert!(
        segs.iter()
            .any(|g| g.no == no && g.state == SegmentState::Open)
    );
}

#[test]
fn pinned_segments_survive_rotation_and_are_released_afterwards() {
    let mut b = new_buf(60);
    fill(&mut b, 0, 200, 1000);
    let id = b.request_save(200 * S, 30 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap();
    assert_eq!(t.actual, (170 * S, 200 * S));
    fill(&mut b, 200, 600, 1000); // ten more minutes: the pinned range is far outside the 60 s window
    let segs = b.segments();
    for s in &t.slices {
        let g = segs
            .iter()
            .find(|g| g.no == s.no)
            .expect("pinned segment must still exist");
        assert_eq!(g.pins, 1);
    }
    let before = b.stats().bytes;
    b.release_save(id, SaveOutcome::Completed).unwrap();
    assert!(
        b.stats().bytes < before,
        "released segments are rotated out"
    );
    assert!(b.segments().iter().all(|g| g.pins == 0));
    b.verify().unwrap();
}

#[test]
fn the_clip_is_exactly_the_last_x_before_the_command() {
    // the owner's example: 5 minutes, command at 18:25:00, second command at 18:25:10 (timeline: seconds since 18:00:00)
    let mut b = new_buf(300);
    fill(&mut b, 0, 1500, 1000); // up to 18:25:00
    let first = b.request_save(1500 * S, 300 * S).unwrap();
    let t1 = b.resolve_save(first, false).unwrap();
    assert_eq!(t1.requested, (1200 * S, 1500 * S));
    assert_eq!(t1.actual, (1200 * S, 1500 * S));
    assert!(t1.complete);
    fill(&mut b, 1500, 10, 1000); // 18:25:10
    let second = b.request_save(1510 * S, 300 * S).unwrap();
    let t2 = b.resolve_save(second, false).unwrap();
    assert_eq!(t2.actual, (1210 * S, 1510 * S));
    assert!(t2.complete);
    // the first save was still held while the second was made: its segments survive
    let segs = b.segments();
    for s in &t1.slices {
        assert!(
            segs.iter().any(|g| g.no == s.no),
            "the first clip lost a segment"
        );
    }
    b.release_save(first, SaveOutcome::Completed).unwrap();
    b.release_save(second, SaveOutcome::Completed).unwrap();
    b.verify().unwrap();
}

#[test]
fn material_after_the_command_never_enters_the_clip_and_export_time_does_not_move_the_range() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 100, 1000);
    let id = b.request_save(100 * S, 60 * S).unwrap();
    fill(&mut b, 100, 50, 1000); // the capture continues while the clip is being prepared
    let t = b.resolve_save(id, false).unwrap();
    assert_eq!(t.actual, (40 * S, 100 * S));
    assert!(t.slices.iter().all(|s| s.to <= 100 * S));
    // resolving again (a retry) gives the same clip
    let again = b.resolve_save(id, false).unwrap();
    assert_eq!(again.actual, t.actual);
    assert_eq!(again.slices, t.slices);
}

#[test]
fn a_command_ahead_of_the_encoder_waits_and_then_reports_a_tail_shortfall() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 90, 1000);
    let id = b.request_save(100 * S, 60 * S).unwrap();
    assert_eq!(b.resolve_save(id, false).unwrap_err(), BufferError::NotYet);
    fill(&mut b, 90, 4, 1000); // reaches 94 s, still short of T = 100 s
    assert_eq!(b.resolve_save(id, false).unwrap_err(), BufferError::NotYet);
    let t = b.resolve_save(id, true).unwrap();
    assert_eq!(t.actual.1, 94 * S);
    assert_eq!(t.tail_shortfall, 6 * S);
    assert_eq!(
        t.head_shortfall, 0,
        "the missing 6 s are a tail shortfall only, not counted twice"
    );
    assert!(!t.complete);
    // and the rotation could not have taken the head meanwhile (horizon protection): everything from 40 s is there
    assert_eq!(t.actual.0, 40 * S);
}

#[test]
fn an_incomplete_buffer_gives_an_explicitly_shorter_clip() {
    let mut b = new_buf(300);
    fill(&mut b, 0, 40, 1000);
    let id = b.request_save(40 * S, 120 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap();
    assert_eq!(t.actual_len, 40 * S);
    assert!(!t.complete);
    assert_eq!(t.head_shortfall, 80 * S);
    assert_eq!(t.tail_shortfall, 0);
    assert_eq!(t.requested_len, 120 * S);
}

#[test]
fn one_hundred_consecutive_saves_each_exact_and_the_buffer_stays_bounded() {
    let mut b = new_buf(300);
    fill(&mut b, 0, 320, 1000);
    for k in 0..100u64 {
        let now = (320 + k) * S;
        fill(&mut b, 320 + k, 1, 1000);
        let id = b.request_save(now + S, 60 * S).unwrap();
        let t = b.resolve_save(id, false).unwrap();
        assert_eq!(t.actual, (now + S - 60 * S, now + S), "save {k}");
        assert!(t.complete, "save {k}");
        b.release_save(id, SaveOutcome::Completed).unwrap();
        b.verify().unwrap();
    }
    let h = b.available_history();
    assert!(h <= 301 * S, "the history stays bounded: {h}");
    assert_eq!(b.stats().active_saves, 0);
    assert_eq!(b.stats().pinned_segments, 0);
}

#[test]
fn overlapping_saves_share_segments_and_one_release_never_unpins_another() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 100, 1000);
    let a = b.request_save(100 * S, 60 * S).unwrap();
    let ta = b.resolve_save(a, false).unwrap();
    let c = b.request_save(100 * S, 30 * S).unwrap();
    let tc = b.resolve_save(c, false).unwrap();
    let shared = tc.slices[0].no;
    assert!(ta.slices.iter().any(|s| s.no == shared));
    let pins = |b: &Buffer, no: SegmentNo| b.segments().iter().find(|g| g.no == no).unwrap().pins;
    assert_eq!(pins(&b, shared), 2);
    b.release_save(c, SaveOutcome::Cancelled).unwrap();
    assert_eq!(pins(&b, shared), 1, "the other save still holds it");
    // releasing the same save twice is refused and changes nothing
    assert_eq!(
        b.release_save(c, SaveOutcome::Cancelled).unwrap_err(),
        BufferError::AlreadyReleased
    );
    assert_eq!(pins(&b, shared), 1);
    b.release_save(a, SaveOutcome::Completed).unwrap();
    b.verify().unwrap();
}

#[test]
fn the_number_of_saves_is_limited_and_an_overload_is_refused() {
    let mut b = Buffer::new(Limits {
        max_saves: 2,
        ..limits(60)
    })
    .unwrap();
    b.begin_session(src(1));
    fill(&mut b, 0, 60, 1000);
    let _a = b.request_save(60 * S, 30 * S).unwrap();
    let _c = b.request_save(60 * S, 30 * S).unwrap();
    assert_eq!(
        b.request_save(60 * S, 30 * S).unwrap_err(),
        BufferError::ResourceLimit("saves")
    );
    assert_eq!(b.stats().rejected, 1);
}

#[test]
fn when_a_limit_binds_the_oldest_unpinned_material_goes_first_and_pins_are_kept() {
    let mut b = Buffer::new(Limits {
        history: 60 * S,
        max_bytes: 100 * 1000,
        max_segments: 1000,
        max_saves: 4,
    })
    .unwrap();
    b.begin_session(src(1));
    fill(&mut b, 0, 90, 1000); // 90 kB of the 100 kB limit
    let id = b.request_save(90 * S, 60 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap(); // 60 kB pinned
    fill(&mut b, 90, 200, 1000); // the capture goes on for 200 more seconds
    assert!(b.stats().bytes <= 100 * 1000, "the limit is a hard limit");
    for s in &t.slices {
        assert!(
            b.segments().iter().any(|g| g.no == s.no),
            "pinned segment evicted"
        );
    }
    let st = b.stats();
    assert!(
        st.history_shortened > 0,
        "the shorter history is counted, not hidden: {st:?}"
    );
    assert_eq!(
        st.rejected, 0,
        "material could still be rotated out, so nothing is refused"
    );
    // the usable live history is what is left after the pins: 40 kB = 40 s, shorter than the configured 60 s
    assert!(b.available_history() <= 41 * S);
    b.verify().unwrap();
}

#[test]
fn when_nothing_can_be_rotated_out_the_operation_is_refused_explicitly() {
    let mut b = Buffer::new(Limits {
        history: 60 * S,
        max_bytes: 60 * 1000 + 500,
        max_segments: 1000,
        max_saves: 4,
    })
    .unwrap();
    b.begin_session(src(1));
    fill(&mut b, 0, 60, 1000);
    let id = b.request_save(60 * S, 60 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap(); // everything held is pinned
    b.open_segment(60 * S).unwrap();
    assert_eq!(
        b.append(1000, 61 * S).unwrap_err(),
        BufferError::ResourceLimit("bytes")
    );
    assert_eq!(b.stats().rejected, 1);
    assert_eq!(
        b.stats().bytes,
        60 * 1000,
        "nothing was added and nothing pinned was deleted"
    );
    for s in &t.slices {
        assert!(b.segments().iter().any(|g| g.no == s.no));
    }
    // a segment limit behaves the same way
    let mut c = Buffer::new(Limits {
        history: 60 * S,
        max_bytes: 1_000_000,
        max_segments: 20,
        max_saves: 4,
    })
    .unwrap();
    c.begin_session(src(1));
    fill(&mut c, 0, 20, 10);
    let id = c.request_save(20 * S, 20 * S).unwrap();
    c.resolve_save(id, false).unwrap();
    assert_eq!(
        c.open_segment(20 * S).unwrap_err(),
        BufferError::ResourceLimit("segments")
    );
    c.release_save(id, SaveOutcome::Completed).unwrap();
    assert!(
        c.open_segment(20 * S).is_ok(),
        "after the release there is room again"
    );
}

#[test]
fn lowering_the_limit_below_what_pins_hold_deletes_nothing_and_says_so() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 100, 1000);
    let id = b.request_save(100 * S, 100 * S).unwrap();
    b.resolve_save(id, false).unwrap();
    let ev = b
        .set_limits(Limits {
            max_bytes: 10_000,
            ..limits(120)
        })
        .unwrap();
    assert!(ev.is_empty(), "pinned segments are never deleted");
    assert!(b.over_budget());
    b.release_save(id, SaveOutcome::Completed).unwrap();
    assert!(
        !b.over_budget(),
        "after the release the buffer is back inside the limit"
    );
}

#[test]
fn a_source_change_never_mixes_history_and_an_accepted_save_keeps_its_session() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 100, 1000);
    let id = b.request_save(100 * S, 60 * S).unwrap(); // accepted, not resolved yet
    let (s2, ev) = b.begin_session(src(2));
    // only material the accepted save cannot need (ending at or before T - X = 40 s) is handed back; the rest is protected
    assert!(!ev.is_empty() && ev.iter().all(|e| e.no.0 <= 40), "{ev:?}");
    assert_eq!(
        b.available_history(),
        0,
        "the new session has no history of its own"
    );
    // a save in the new session sees none of the old material
    fill(&mut b, 0, 20, 1000);
    let id2 = b.request_save(20 * S, 60 * S).unwrap();
    let t2 = b.resolve_save(id2, false).unwrap();
    assert_eq!(t2.session, s2);
    assert_eq!(t2.actual, (0, 20 * S));
    assert!(!t2.complete);
    // the first save resolves against the old session, from the old material only
    let t1 = b.resolve_save(id, true).unwrap();
    assert_ne!(t1.session, s2);
    assert_eq!(t1.actual, (40 * S, 100 * S));
    b.release_save(id, SaveOutcome::Completed).unwrap();
    b.release_save(id2, SaveOutcome::Completed).unwrap();
    // with both released the stale data of the old session is gone
    assert!(b.segments().iter().all(|g| g.session == s2));
    b.verify().unwrap();
}

#[test]
fn a_damaged_segment_is_a_gap_and_the_clip_is_the_contiguous_run_nearest_t() {
    let mut b = new_buf(300);
    fill(&mut b, 0, 100, 1000);
    let sid = b.session().unwrap();
    // damage the segment that covers 60..61 s (number 61)
    b.mark_damaged(sid, SegmentNo(61)).unwrap();
    let id = b.request_save(100 * S, 90 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap();
    assert_eq!(t.actual, (61 * S, 100 * S));
    assert!(!t.complete);
    assert_eq!(t.head_shortfall, 51 * S);
    // nothing usable at all: never an empty clip
    let mut c = new_buf(300);
    fill(&mut c, 0, 3, 1000);
    let sid = c.session().unwrap();
    for n in 1..=3 {
        c.mark_missing(sid, SegmentNo(n)).unwrap();
    }
    let id = c.request_save(3 * S, 15 * S).unwrap();
    assert_eq!(
        c.resolve_save(id, false).unwrap_err(),
        BufferError::NothingToSave
    );
}

#[test]
fn after_a_restart_found_segments_are_never_a_clip_and_are_handed_back_for_deletion() {
    let mut b = Buffer::new(limits(300)).unwrap();
    // an unclean end: the files of 10 segments are found, the index is lost
    let found: Vec<(u64, u64, u64, u64)> =
        (1..=10).map(|n| (n, (n - 1) * S, n * S, 1000)).collect();
    let ev = b.adopt_stale(&found);
    assert_eq!(ev.len(), 10);
    assert_eq!(b.stats().bytes, 0);
    b.begin_session(src(9));
    assert_eq!(b.available_history(), 0);
    let id = b.request_save(10 * S, 15 * S).unwrap();
    assert_eq!(
        b.resolve_save(id, true).unwrap_err(),
        BufferError::NothingToSave
    );
}

#[test]
fn sessions_are_independent_pins_of_one_do_not_hold_the_other() {
    let mut b = new_buf(60);
    fill(&mut b, 0, 100, 1000);
    let id = b.request_save(100 * S, 30 * S).unwrap();
    let t1 = b.resolve_save(id, false).unwrap();
    b.begin_session(src(2));
    fill(&mut b, 0, 500, 1000); // the new session rotates freely
    let h = b.available_history();
    assert!(h <= 61 * S);
    let old = b
        .segments()
        .iter()
        .filter(|g| g.session == t1.session)
        .count();
    assert_eq!(
        old,
        t1.slices.len(),
        "only the pinned segments of the old session remain"
    );
}

#[test]
fn history_changes_shorten_at_once_and_never_bring_data_back() {
    let mut b = new_buf(300);
    fill(&mut b, 0, 400, 1000);
    assert!(b.available_history() >= 300 * S);
    b.set_history(60 * S).unwrap();
    let h = b.available_history();
    assert!(h <= 61 * S, "{h}");
    b.set_history(300 * S).unwrap();
    assert_eq!(
        b.available_history(),
        h,
        "a longer setting does not resurrect rotated material"
    );
    fill(&mut b, 400, 100, 1000);
    assert!(
        b.available_history() >= 160 * S,
        "and it grows again as new material arrives"
    );
    assert_eq!(b.set_history(1).unwrap_err(), BufferError::InvalidLength);
}

#[test]
fn invalid_requests_are_refused() {
    let mut b = new_buf(60);
    fill(&mut b, 0, 30, 1000);
    assert_eq!(
        b.request_save(30 * S, 0).unwrap_err(),
        BufferError::InvalidLength
    );
    assert_eq!(
        b.request_save(30 * S, 61 * S).unwrap_err(),
        BufferError::InvalidLength
    );
    assert_eq!(
        b.open_segment(10 * S).unwrap_err(),
        BufferError::NonMonotonic
    );
    b.open_segment(30 * S).unwrap();
    b.append(10, 31 * S).unwrap();
    assert_eq!(b.append(10, 30 * S).unwrap_err(), BufferError::NonMonotonic);
    assert_eq!(
        b.release_save(replay_buffer::SaveId(999), SaveOutcome::Failed)
            .unwrap_err(),
        BufferError::UnknownSave
    );
    assert_eq!(
        b.mark_damaged(SessionId(77), SegmentNo(1)).unwrap_err(),
        BufferError::UnknownSegment
    );
    let mut empty = Buffer::new(limits(60)).unwrap();
    assert_eq!(empty.open_segment(0).unwrap_err(), BufferError::NoSession);
    assert_eq!(
        empty.request_save(1, 1).unwrap_err(),
        BufferError::NoSession
    );
}

#[test]
fn a_copy_error_marks_the_segment_damaged_and_the_next_clip_does_not_use_it() {
    let mut b = new_buf(300);
    fill(&mut b, 0, 100, 1000);
    let sid = b.session().unwrap();
    let first = b.request_save(100 * S, 100 * S).unwrap();
    let t1 = b.resolve_save(first, false).unwrap();
    assert_eq!(t1.actual, (0, 100 * S));
    // the export of the first clip fails on segment 50 (a read error): the pipeline reports it and releases the save as failed
    b.mark_damaged(sid, SegmentNo(50)).unwrap();
    b.release_save(first, SaveOutcome::Failed).unwrap();
    // the damaged segment is a gap now, a second save gets only the contiguous run after it
    let second = b.request_save(100 * S, 100 * S).unwrap();
    let t2 = b.resolve_save(second, false).unwrap();
    assert_eq!(t2.actual, (50 * S, 100 * S));
    assert!(!t2.complete);
    assert_eq!(t2.head_shortfall, 50 * S);
    b.verify().unwrap();
}

#[test]
fn ending_the_session_keeps_only_what_a_running_save_holds_until_it_is_released() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 100, 1000);
    let id = b.request_save(100 * S, 30 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap();
    // capture stops (the application is closing during the save, or the source is lost for good)
    let ev = b.end_session();
    assert_eq!(
        ev.len(),
        100 - t.slices.len(),
        "everything but the pinned clip goes"
    );
    assert_eq!(b.available_history(), 0);
    assert!(
        b.request_save(100 * S, 30 * S).is_err(),
        "no session, no new save"
    );
    b.release_save(id, SaveOutcome::Cancelled).unwrap();
    assert_eq!(
        b.stats().segments,
        0,
        "the cancelled save leaves nothing behind"
    );
    assert_eq!(b.stats().bytes, 0);
}

#[test]
fn a_repeated_command_is_two_saves_never_one_clip_and_never_an_empty_one() {
    // the hotkey layer drops key repeats (Task 048); two real commands in a row are two independent saves
    let mut b = new_buf(120);
    fill(&mut b, 0, 60, 1000);
    let a = b.request_save(60 * S, 30 * S).unwrap();
    let c = b.request_save(60 * S, 30 * S).unwrap();
    assert_ne!(a, c);
    let ta = b.resolve_save(a, false).unwrap();
    let tc = b.resolve_save(c, false).unwrap();
    assert_eq!(ta.actual, tc.actual);
    assert!(ta.actual_len > 0);
    // a command before any material exists is refused as nothing to save, not turned into an empty clip
    let mut e = new_buf(120);
    let id = e.request_save(5 * S, 15 * S).unwrap();
    assert_eq!(
        e.resolve_save(id, true).unwrap_err(),
        BufferError::NothingToSave
    );
    assert_eq!(e.stats().segments, 0);
}

#[test]
fn evictions_made_by_a_refused_operation_are_still_reported() {
    let mut b = Buffer::new(Limits {
        history: 60 * S,
        max_bytes: 10_000,
        max_segments: 1000,
        max_saves: 4,
    })
    .unwrap();
    b.begin_session(src(1));
    fill(&mut b, 0, 8, 1000); // 8 kB
    let id = b.request_save(8 * S, 6 * S).unwrap();
    b.resolve_save(id, false).unwrap(); // segments 3..=8 are pinned (6 kB); 1 and 2 are not
    b.open_segment(8 * S).unwrap();
    let err = b.append(5000, 9 * S).unwrap_err();
    assert_eq!(err, BufferError::ResourceLimit("bytes"));
    // the two old segments were taken to make room, but the room was not enough: the operation was refused AND the caller must still delete their files
    let gone: Vec<u64> = b.take_evicted().iter().map(|e| e.no.0).collect();
    assert_eq!(gone, vec![1, 2]);
    assert_eq!(b.stats().bytes, 6000, "the accounting matches what is left");
    b.verify().unwrap();
    // evictions that were not drained arrive with the next operation that returns them
    let mut c = Buffer::new(Limits {
        history: 60 * S,
        max_bytes: 10_000,
        max_segments: 1000,
        max_saves: 4,
    })
    .unwrap();
    c.begin_session(src(1));
    fill(&mut c, 0, 8, 1000);
    let id = c.request_save(8 * S, 6 * S).unwrap();
    c.resolve_save(id, false).unwrap();
    c.open_segment(8 * S).unwrap();
    c.append(5000, 9 * S).unwrap_err();
    let ev = c.release_save(id, SaveOutcome::Completed).unwrap();
    assert!(ev.iter().any(|e| e.no.0 == 1) && ev.iter().any(|e| e.no.0 == 2));
}

#[test]
fn the_open_segment_that_breaks_is_a_gap_and_the_writer_is_told_to_start_a_new_one() {
    let mut b = new_buf(120);
    fill(&mut b, 0, 50, 1000);
    let sid = b.session().unwrap();
    let (no, _) = b.open_segment(50 * S).unwrap();
    b.append(500, 50 * S + 500_000).unwrap();
    b.mark_missing(sid, no).unwrap(); // its file vanished while being written
    assert_eq!(
        b.append(500, 51 * S).unwrap_err(),
        BufferError::SegmentNotOpen
    );
    assert_eq!(b.seal(51 * S).unwrap_err(), BufferError::SegmentNotOpen);
    b.open_segment(51 * S).unwrap(); // the writer starts a new one
    b.append(1000, 52 * S).unwrap();
    b.seal(52 * S).unwrap();
    // a clip contains only the contiguous run after the gap
    let id = b.request_save(52 * S, 60 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap();
    assert_eq!(t.actual, (51 * S, 52 * S));
    assert!(!t.complete);
    b.verify().unwrap();
}

#[test]
fn two_files_with_one_segment_number_after_a_restart_are_both_handed_back() {
    let mut b = Buffer::new(limits(300)).unwrap();
    let found = vec![(1, 0, S, 1000), (2, S, 2 * S, 1000), (2, S, 2 * S, 700)];
    let ev = b.adopt_stale(&found);
    assert_eq!(ev.len(), 3, "the duplicate is handed back too: {ev:?}");
    assert_eq!(b.stats().bytes, 0);
    assert_eq!(b.stats().segments, 0);
    b.verify().unwrap();
}

#[test]
fn a_clip_early_in_a_session_says_the_missing_part_was_never_there() {
    let mut b = new_buf(300);
    fill(&mut b, 0, 20, 1000);
    let id = b.request_save(20 * S, 60 * S).unwrap();
    let t = b.resolve_save(id, false).unwrap();
    assert_eq!(t.actual_len, 20 * S);
    assert!(!t.complete, "not presented as a full 60 s clip");
    assert_eq!(t.head_shortfall, 40 * S);
    assert_eq!(t.before_session, 40 * S, "nothing was lost or rotated out");
    // a clip short because of a rotated-out gap is NOT before the session
    let mut c = new_buf(300);
    fill(&mut c, 0, 100, 1000);
    let sid = c.session().unwrap();
    c.mark_damaged(sid, SegmentNo(50)).unwrap();
    let id = c.request_save(100 * S, 90 * S).unwrap();
    let t = c.resolve_save(id, false).unwrap();
    assert_eq!(t.before_session, 0);
    assert!(t.head_shortfall > 0);
}

#[test]
fn a_save_with_nothing_to_save_frees_its_slot_and_its_protection() {
    let mut b = Buffer::new(Limits {
        max_saves: 1,
        ..limits(120)
    })
    .unwrap();
    b.begin_session(src(1));
    let id = b.request_save(5 * S, 15 * S).unwrap();
    assert_eq!(
        b.resolve_save(id, true).unwrap_err(),
        BufferError::NothingToSave
    );
    assert_eq!(b.stats().active_saves, 0);
    assert!(
        b.request_save(5 * S, 15 * S).is_ok(),
        "the slot is free again"
    );
    assert_eq!(
        b.release_save(id, SaveOutcome::Failed).unwrap_err(),
        BufferError::AlreadyReleased
    );
}

#[test]
fn a_limit_eviction_that_leaves_a_pinned_older_segment_is_counted_as_a_split() {
    let mut b = Buffer::new(Limits {
        history: 600 * S,
        max_bytes: 10_000,
        max_segments: 1000,
        max_saves: 4,
    })
    .unwrap();
    b.begin_session(src(1));
    fill(&mut b, 0, 3, 1000);
    let id = b.request_save(3 * S, 3 * S).unwrap();
    b.resolve_save(id, false).unwrap(); // segments 1..=3 pinned
    fill(&mut b, 3, 40, 1000); // the limit binds while the oldest segments are pinned
    let st = b.stats();
    assert!(st.history_split > 0, "{st:?}");
    assert!(st.bytes <= 10_000);
    assert!(
        b.available_history() < 40 * S,
        "only the run after the hole is a clip"
    );
    b.verify().unwrap();
}

/// Task 049: logical availability of the history is not readiness of the files. A command inside the segment that is still being written resolves (the
/// data up to `T` exists logically) but the ticket is NOT ready for an export until every segment of it is sealed.
#[test]
fn a_ticket_is_ready_only_when_every_segment_of_it_is_sealed() {
    let mut b = new_buf(30);
    fill(&mut b, 0, 3, MB);
    // the fourth segment is open: 0.5 s of it exists
    b.open_segment(3 * S).expect("open");
    b.append(MB / 2, 3 * S + S / 2).expect("append");
    assert_eq!(
        b.available_history(),
        3 * S + S / 2,
        "the open segment counts for the logical history"
    );
    let id = b.request_save(3 * S + S / 2, 3 * S).expect("save");
    let t = b
        .resolve_save(id, false)
        .expect("resolves: the data up to T exists");
    assert_eq!(t.slices.len(), 4);
    assert!(t.slices[..3].iter().all(|s| s.sealed) && !t.slices[3].sealed);
    assert!(
        !t.ready(),
        "an open segment must not be read as a finished file"
    );
    b.seal(4 * S).expect("seal");
    // the same save resolved again (idempotent) now sees the sealed segment
    let again = b.resolve_save(id, false).expect("again");
    assert!(again.slices.iter().all(|s| s.sealed));
    assert!(again.ready());
    b.release_save(id, SaveOutcome::Completed).expect("release");
}
