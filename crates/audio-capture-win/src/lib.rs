//! Independent process audio capture for the MomentForge recording path (Task 029, Phase 06-C).
//!
//! * [`identity`] - proves that a process is the source we were told about (process id + creation time + full executable path + SHA-256 on an allow-list
//!   + started by the controlling process + nothing foreign in its process tree) and watches that identity while recording.
//! * [`loopback`] - WASAPI process loopback (`PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE` only) of exactly that process tree, as a
//!   [`recording_core::audio::AudioFeed`]: one feed = one track.
//! * [`analysis`] - the independent check of a finished recording: every audio track is decoded from the file by FFmpeg and measured (role tones,
//!   foreign signals, markers, A/V offsets) without any code of the recorder.
//! * [`synthetic_video`] - a minimal picture source for audio-only scenarios (no window is captured).
//!
//! Source rules (order of Task 029 §3): only MomentForge's own test generator and its own children; never a microphone or another input, never the whole
//! system output, never device loopback (also not as a fallback), never EXCLUDE mode, never a game, a communicator, a browser or another application; no
//! change of any audio device, volume or routing. The recording itself is the unchanged `recording-core`, which stays free of `unsafe`.
//!
//! `unsafe` is confined to [`identity`] and [`loopback`]; every block has a `SAFETY` comment and is listed in `docs/UNSAFE_INVENTORY.md`. The static source
//! rule is checked by `tests/source_rule.rs`.
#![cfg(windows)]
#![deny(unsafe_code)]

pub mod analysis;
pub mod identity;
pub mod loopback;
pub mod synthetic_video;

/// Parses `--key value` pairs of a tool's command line (the first occurrence).
pub fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

/// Every value of a repeated `--key value` option, in order.
pub fn arg_values(args: &[String], key: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == key)
        .map(|w| w[1].clone())
        .collect()
}

/// A text as a JSON string literal.
pub fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn opt_f(v: Option<f64>) -> String {
    v.filter(|x| x.is_finite())
        .map_or("null".into(), |x| format!("{x:.3}"))
}

/// The report of one captured track as JSON.
pub fn track_json(t: &recording_core::audio::AudioTrackReport) -> String {
    let c = &t.counters;
    let f = &t.feed;
    let base = format!(
        concat!(
            "{{\"label\":{},\"accounted\":{},\"file_frames\":{},\"delivered_packets\":{},\"delivered_frames\":{},\"placed_frames\":{},\"silent_frames\":{},",
            "\"warmup_frames\":{},\"lead_silence_frames\":{},\"gap_events\":{},\"gap_silence_frames\":{},\"overlap_events\":{},\"overlap_dropped_frames\":{},",
            "\"after_end_frames\":{},\"tail_pad_frames\":{},\"trimmed_frames\":{},\"untimed_packets\":{},\"discontinuities\":{},\"timestamp_errors\":{},\"max_absorbed_error_frames\":{},",
            "\"drift_ppm\":{},\"drift_points\":{},\"timestamp_rms_us\":{},\"first_at_ms\":{},\"lost_at_ms\":{},\"lost_reason\":{},\"max_held_frames\":{},\"fault\":{},",
            "\"feed\":{{\"packets\":{},\"frames\":{},\"silent_packets\":{},\"null_data_packets\":{},\"untimed_packets\":{},\"overflow_packets\":{},\"overflow_frames\":{},",
            "\"max_queued\":{},\"identity_checks\":{},\"activation_ms\":{},\"buffer_frames\":{},\"max_packet_frames\":{},\"wakeups\":{},\"max_handover_us\":{},\"lag_min_us\":{},\"lag_max_us\":{},\"unverified_dropped_packets\":{},\"unverified_dropped_frames\":{},\"format\":{}}}}}"
        ),
        json_str(&t.label),
        c.accounted(),
        c.file_frames,
        c.delivered_packets,
        c.delivered_frames,
        c.placed_frames,
        c.silent_frames,
        c.warmup_frames,
        c.lead_silence_frames,
        c.gap_events,
        c.gap_silence_frames,
        c.overlap_events,
        c.overlap_dropped_frames,
        c.after_end_frames,
        c.tail_pad_frames,
        c.trimmed_frames,
        c.untimed_packets,
        c.discontinuities,
        c.timestamp_errors,
        c.max_absorbed_error_frames,
        opt_f(t.drift_ppm),
        t.drift_points,
        opt_f(t.timestamp_rms_us),
        t.first_at_ms.map_or("null".into(), |v| v.to_string()),
        t.lost_at_ms.map_or("null".into(), |v| v.to_string()),
        t.lost_reason.as_deref().map_or("null".into(), json_str),
        t.max_held_frames,
        t.fault.as_deref().map_or("null".into(), json_str),
        f.packets,
        f.frames,
        f.silent_packets,
        f.null_data_packets,
        f.untimed_packets,
        f.overflow_packets,
        f.overflow_frames,
        f.max_queued,
        f.identity_checks,
        f.activation_ms,
        f.buffer_frames,
        f.max_packet_frames,
        f.wakeups,
        f.max_handover_us,
        f.lag_min_us,
        f.lag_max_us,
        f.unverified_dropped_packets,
        f.unverified_dropped_frames,
        json_str(&f.format),
    );
    // Task 030: drift correction, identity failures, the level of the received samples (L-232) and the clock observation (L-230)
    let rms_dbfs = if f.sample_count > 0 && f.sample_sumsq > 0 {
        format!(
            "{:.3}",
            10.0 * (f.sample_sumsq as f64 / f.sample_count as f64 / (32768.0f64 * 32768.0)).log10()
        )
    } else {
        "null".into()
    };
    let peak_dbfs = if f.sample_peak > 0 {
        format!("{:.3}", 20.0 * (f.sample_peak as f64 / 32768.0).log10())
    } else {
        "null".into()
    };
    let extra = format!(
        concat!(
            "\"correction\":{{\"added_frames\":{},\"removed_frames\":{},\"packets\":{},\"engagements\":{},\"resets\":{},\"out_of_range_packets\":{},",
            "\"max_abs_ppm\":{:.3},\"last_ppm\":{:.3},\"clipped_samples\":{},\"outliers\":{},\"release_packets\":{}}},\"identity_failures\":{},\"received\":{{\"peak_dbfs\":{},\"rms_dbfs\":{},",
            "\"samples\":{}}},\"clock\":{}"
        ),
        c.correction_added_frames,
        c.correction_removed_frames,
        c.correction_packets,
        c.correction_engagements,
        c.correction_resets,
        c.correction_out_of_range_packets,
        c.correction_max_abs_mppm as f64 / 1000.0,
        c.correction_last_mppm as f64 / 1000.0,
        c.correction_clipped_samples,
        c.correction_outliers,
        c.correction_release_packets,
        f.identity_failures,
        peak_dbfs,
        rms_dbfs,
        f.sample_count,
        if f.clock.is_empty() { "null" } else { &f.clock },
    );
    // Task 031 (L-240): placement smoothing and the bounded placement event log (frame positions on the track timeline)
    let events: Vec<String> = t
        .placement_events
        .iter()
        .map(|e| {
            format!(
                "{{\"kind\":\"{}\",\"at_frame\":{},\"frames\":{},\"smoothed\":{}}}",
                match e.kind {
                    recording_core::audio::PlacementEventKind::Gap => "gap",
                    recording_core::audio::PlacementEventKind::Overlap => "overlap",
                    recording_core::audio::PlacementEventKind::Loss => "loss",
                },
                e.at_frame,
                e.frames,
                e.smoothed_frames
            )
        })
        .collect();
    let smooth = format!(
        "\"smoothing\":{{\"fade_outs\":{},\"fade_ins\":{},\"crossfades\":{},\"frames\":{},\"short\":{},\"events_dropped\":{}}},\"placement_events\":[{}]",
        c.smoothing_fade_outs,
        c.smoothing_fade_ins,
        c.smoothing_crossfades,
        c.smoothing_frames,
        c.smoothing_short,
        c.placement_events_dropped,
        events.join(",")
    );
    format!("{},{extra},{smooth}}}", &base[..base.len() - 1])
}
