//! Fixed-tick pacing: 60 ticks per game second, clock injected as elapsed
//! durations so no wall-clock read ever happens in a test.

use std::time::Duration;

use eng_platform::pacing::{MAX_CATCHUP, Pacer, TICK};

#[test]
fn zero_elapsed_means_zero_ticks() {
    let mut pacer = Pacer::new();
    let turn = pacer.turn(Duration::ZERO);
    assert_eq!(turn.ticks, 0);
    assert!(!turn.redraw, "nothing changed, nothing to show");
}

#[test]
fn exactly_one_tick_of_time_is_one_tick() {
    let mut pacer = Pacer::new();
    let turn = pacer.turn(TICK);
    assert_eq!(turn.ticks, 1);
    assert!(turn.redraw);
}

#[test]
fn a_fractional_turn_carries_the_remainder_forward() {
    let mut pacer = Pacer::new();
    let half = TICK / 2;
    assert_eq!(pacer.turn(half).ticks, 0, "half a tick is not a tick");
    assert_eq!(pacer.turn(half).ticks, 1, "two halves make a tick");
    assert_eq!(pacer.turn(Duration::ZERO).ticks, 0);
}

#[test]
fn a_burst_catches_up_capped_per_turn() {
    let mut pacer = Pacer::new();
    let stalled = TICK * 600;
    let turn = pacer.turn(stalled);
    assert_eq!(turn.ticks, MAX_CATCHUP, "a stall must not starve the loop");
    assert!(turn.redraw);
    let next = pacer.turn(Duration::ZERO);
    assert_eq!(next.ticks, 0, "catch-up does not spill into later turns");
}

#[test]
fn credit_never_drifts_across_turns() {
    let mut pacer = Pacer::new();
    let half = TICK / 2;
    let mut total = 0u32;
    for _ in 0..120 {
        total += pacer.turn(half).ticks;
    }
    assert_eq!(total, 60, "120 half-tick turns must give exactly 60 ticks");
}

#[test]
fn sub_tick_time_accumulates_without_firing() {
    let mut pacer = Pacer::new();
    let half = TICK / 2;
    for expected in [0, 1, 0, 1] {
        assert_eq!(pacer.turn(half).ticks, expected);
    }
}

#[test]
fn until_next_returns_remaining_time_after_partial_credit() {
    let mut pacer = Pacer::new();
    assert_eq!(pacer.until_next(), TICK);
    let quarter = TICK / 4;
    assert_eq!(pacer.turn(quarter).ticks, 0);
    assert_eq!(pacer.until_next(), TICK - quarter);
    assert_eq!(pacer.turn(TICK - quarter).ticks, 1);
    assert_eq!(pacer.until_next(), TICK);
}
