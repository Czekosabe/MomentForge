//! Window capture for the MomentForge recording path (Task 027, Phase 06-B).
//!
//! * [`identity`] - proves that a window is the one we were told about (process id + process creation time + window handle + a random nonce in the
//!   title) and watches that identity while recording. Nothing is captured for a window that does not pass.
//! * [`wgc`] - Windows.Graphics.Capture of exactly that window (`CreateForWindow`), as a [`recording_core::feed::FrameFeed`].
//! * [`source_window`] - the window backend of the common source model (`recording_core::source`, Task 033): candidates of our own test windows, the
//!   policy of this build and the backend that opens [`wgc`] for a granted identity. No `unsafe`.
//!
//! * [`monitor_list`], [`monitor_sys`], [`source_monitor`] (Task 036, Phase 06-H, ADR 0068) - the monitor the user chose: topology and metadata only
//!   (never a picture during listing), the identity model, `UserSelectedMonitorPolicy` and the monitor backend, whose live capture stays BLOCKED until it is
//!   verified on real hardware (`source_monitor::LIVE_MONITOR_CAPTURE_RELEASED`).
//!
//! Source rules (docs/phases/PHASE_06B_PROPOSAL.md, order of Task 027): only a window of a MomentForge test process; never a monitor, the desktop, another
//! application or a game; no fallback to anything else when the window is lost; no audio. The recording itself (queue, fixed rate, session state machine,
//! encoder helper, manifest) is the unchanged `recording-core`, which stays free of `unsafe`.
//!
//! `unsafe` is confined to `identity`, `wgc`, `window_sys`, `monitor_sys` (and to the test window binary); every block has a `SAFETY` comment and is listed in
//! `docs/UNSAFE_INVENTORY.md`. The static source rule is checked by `tests/source_rule.rs`.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod clock;
pub mod identity;
pub mod monitor_list;
pub mod monitor_sys;
pub mod probe;
pub mod reasons;
pub mod source_monitor;
pub mod source_window;
pub mod trace_report;
pub mod wgc;
pub mod window_list;
pub mod window_sys;

/// Parses `--key value` pairs of a tool's command line.
pub fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

/// The measured start-up of a recording (Task 041, ADR 0071) as a JSON object: microseconds since the start of the recording call, `null` = the step
/// never happened; `ordered` and `recording_after_ready` are the contract checks; `prepare_us` is everything before the published time axis (never
/// recorded material); `prime_slots` is the one priming picture the encoder needs to open (slot 0 of the file).
pub fn startup_json(s: &recording_core::startup::StartupReport) -> String {
    let n = |v: Option<u64>| v.map_or("null".to_string(), |x| x.to_string());
    format!(
        concat!(
            "{{\"spawn_us\":{},\"begin_us\":{},\"first_picture_us\":{},\"first_write_done_us\":{},\"helper_ready_us\":{},",
            "\"t0_published_us\":{},\"first_slot_written_us\":{},\"init_us\":{},\"align_us\":{},\"prepare_us\":{},",
            "\"ordered\":{},\"recording_after_ready\":{},\"reached_recording\":{},\"prime_slots\":{}}}"
        ),
        n(s.spawn_us),
        n(s.begin_us),
        n(s.first_picture_us),
        n(s.first_write_done_us),
        n(s.helper_ready_us),
        n(s.t0_published_us),
        n(s.first_slot_written_us),
        n(s.init_us()),
        n(s.align_us()),
        n(s.prepare_us()),
        s.is_ordered(),
        s.recording_after_ready(),
        s.reached_recording(),
        u32::from(s.first_write_done_us.is_some())
    )
}

/// The report of a recording as one line of JSON (no dependencies: the fields are numbers, booleans and short texts).
pub fn report_json(r: &recording_core::pipeline::SyntheticReport) -> String {
    let opt = |v: Option<i32>| v.map_or("null".to_string(), |c| c.to_string());
    format!(
        concat!(
            "{{\"finalized\":{},\"complete\":{},\"degenerate\":{},\"state\":\"{:?}\",\"stop_reason\":{},\"frames_planned\":{},\"frames_written\":{},",
            "\"frames_offered\":{},\"frames_skipped\":{},\"frames_duplicated\":{},\"frames_dropped_in_queue\":{},\"frames_superseded\":{},\"frames_identical_merged\":{},\"frames_pending_at_end\":{},\"frames_refused\":{},",
            "\"warmup_discarded\":{},\"warmup_carried\":{},\"arm_ms\":{},\"startup\":{},\"queue_high_water\":{},\"queue_dropped\":{},",
            "\"feed_delivered\":{},\"feed_coalesced\":{},\"feed_dropped_at_source\":{},\"feed_wrong_size\":{},\"feed_discarded_while_lost\":{},\"feed_copies\":{},",
            "\"feed_copy_us_sum\":{},\"feed_copy_us_max\":{},\"feed_max_in_flight\":{},",
            "\"dedup_compares\":{},\"dedup_collisions\":{},\"dedup_compare_us_sum\":{},\"dedup_compare_us_max\":{},\"dedup_retain_copies\":{},\"dedup_retain_us_sum\":{},\"dedup_retain_us_max\":{},\"dedup_retained_bytes\":{},",
            "\"losses\":{},\"resumes\":{},\"rejected_rebinds\":{},\"encoder_exit\":{},\"mux_exit\":{},\"final_bytes\":{},\"wall_ms\":{},\"fault\":{}}}"
        ),
        r.finalized,
        r.complete(),
        r.is_degenerate(),
        r.final_state,
        r.stop_reason
            .map_or("null".to_string(), |s| format!("\"{s:?}\"")),
        r.frames_planned,
        r.frames_written,
        r.frames_offered,
        r.frames_skipped,
        r.frames_duplicated,
        r.frames_dropped_in_queue,
        r.frames_superseded,
        r.frames_identical_merged,
        r.frames_pending_at_end,
        r.frames_refused,
        r.warmup_discarded,
        r.warmup_carried,
        r.arm_ms,
        startup_json(&r.startup),
        r.queue.high_water,
        r.queue.dropped,
        r.feed.delivered,
        r.feed.coalesced,
        r.feed.dropped_at_source,
        r.feed.wrong_size,
        r.feed.discarded_while_lost,
        r.feed.copies,
        r.feed.copy_us_sum,
        r.feed.copy_us_max,
        r.feed.max_in_flight,
        r.dedup.exact_compares,
        r.dedup.fingerprint_collisions,
        r.dedup.compare_ns_total / 1000,
        r.dedup.compare_ns_max / 1000,
        r.dedup.retain_copies,
        r.dedup.retain_ns_total / 1000,
        r.dedup.retain_ns_max / 1000,
        r.dedup.retained_bytes,
        r.source_stats.losses,
        r.source_stats.resumes,
        r.source_stats.rejected_rebinds,
        opt(r.encoder_exit),
        opt(r.mux_exit),
        r.final_bytes,
        r.wall_ms,
        r.fault
            .as_ref()
            .map_or("null".to_string(), |f| format!("{f:?}")),
    )
}
