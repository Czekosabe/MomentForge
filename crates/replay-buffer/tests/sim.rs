//! Deterministic simulations (Task 046 §4.5). They do not replace the real 8-hour stability test of Phase 07 closure.

use replay_buffer::sim::{SimConfig, run};

fn assert_clean(rep: &replay_buffer::sim::SimReport) {
    assert!(
        rep.violations.is_empty(),
        "violations: {:#?}",
        rep.violations
    );
}

#[test]
fn eight_hours_of_the_default_scenario() {
    let cfg = SimConfig::default_v1(8, 1);
    let rep = run(&cfg);
    assert_clean(&rep);
    assert!(rep.segments_written >= 8 * 3600 - 2, "{rep:?}");
    assert!(rep.saves_ok > 250, "{rep:?}");
    assert_eq!(
        rep.appends_rejected, 0,
        "the default limits are sized for the scenario: {rep:?}"
    );
    assert!(rep.peak_bytes <= cfg.limits.max_bytes);
    assert!(rep.peak_segments < 800, "{rep:?}");
    assert!(rep.peak_saves <= cfg.limits.max_saves);
    assert_eq!(rep.history_shortened, 0);
}

#[test]
fn eight_hours_with_damaged_and_missing_segments_source_changes_and_restarts() {
    let mut cfg = SimConfig::default_v1(8, 7);
    cfg.damage_one_in = 400;
    cfg.missing_one_in = 700;
    cfg.source_change_every_s = 1800;
    cfg.restart_every_s = 5400;
    cfg.save_every_s = 40;
    let rep = run(&cfg);
    assert_clean(&rep);
    assert!(rep.source_changes >= 5, "{rep:?}");
    assert!(rep.restarts >= 2, "{rep:?}");
    assert!(
        rep.saves_shorter > 0,
        "faults must show up as explicit shortfalls: {rep:?}"
    );
    assert!(rep.peak_bytes <= cfg.limits.max_bytes);
}

#[test]
fn a_tight_byte_limit_is_refused_explicitly_never_exceeded() {
    let mut cfg = SimConfig::default_v1(2, 3);
    cfg.limits.max_bytes = cfg.bitrate_bps / 8 * 330; // barely more than the history
    cfg.save_every_s = 20;
    cfg.lengths = vec![300_000_000];
    let rep = run(&cfg);
    assert_clean(&rep);
    assert!(rep.peak_bytes <= cfg.limits.max_bytes, "{rep:?}");
}

#[test]
fn several_seeds_hold_the_invariants() {
    for seed in 10..16 {
        let mut cfg = SimConfig::default_v1(2, seed);
        cfg.damage_one_in = 150;
        cfg.source_change_every_s = 900;
        cfg.save_every_s = 25;
        cfg.restart_every_s = 2400;
        let rep = run(&cfg);
        assert_clean(&rep);
    }
}

/// Prints the numbers of the two 8-hour scenarios (run with `--nocapture`; the evidence of the Task 046 report). The assertions are the same invariants.
#[test]
fn the_numbers_of_the_eight_hour_scenarios() {
    let a = run(&SimConfig::default_v1(8, 1));
    println!("SIM default_v1 seed 1: {a:?}");
    assert_clean(&a);
    let mut cfg = SimConfig::default_v1(8, 7);
    cfg.damage_one_in = 400;
    cfg.missing_one_in = 700;
    cfg.source_change_every_s = 1800;
    cfg.restart_every_s = 5400;
    cfg.save_every_s = 40;
    let b = run(&cfg);
    println!("SIM faults seed 7: {b:?}");
    assert_clean(&b);
}
