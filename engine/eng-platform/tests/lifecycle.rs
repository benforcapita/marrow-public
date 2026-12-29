//! The window lifecycle state machine: pure, fed host window facts.

use eng_platform::lifecycle::{Lifecycle, Presentation, SurfaceAction, WindowFact};

fn resize(width: u32, height: u32) -> WindowFact {
    WindowFact::Resized { width, height }
}

#[test]
fn a_fresh_window_is_suspended() {
    let mut lifecycle = Lifecycle::new();
    let decision = lifecycle.apply(WindowFact::Focused(true));
    assert_eq!(decision.presentation, Presentation::Suspended);
    assert_eq!(
        decision.surface, None,
        "nothing to reconfigure before a size"
    );
}

#[test]
fn a_positive_resize_presents_and_reconfigures() {
    let mut lifecycle = Lifecycle::new();
    let decision = lifecycle.apply(resize(640, 360));
    assert_eq!(decision.presentation, Presentation::Present);
    assert_eq!(
        decision.surface,
        Some(SurfaceAction::Reconfigure {
            width: 640,
            height: 360
        })
    );
}

#[test]
fn a_zero_resize_suspends_but_still_reconfigures() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(640, 360));
    let decision = lifecycle.apply(resize(0, 0));
    assert_eq!(decision.presentation, Presentation::Suspended);
    assert_eq!(
        decision.surface,
        Some(SurfaceAction::Reconfigure {
            width: 0,
            height: 0
        }),
        "eng-gpu must learn the zero size so frame scopes no-op"
    );
}

#[test]
fn a_resize_storm_ending_at_zero_is_suspended() {
    let mut lifecycle = Lifecycle::new();
    for (width, height) in [(640, 360), (320, 180), (800, 450), (0, 0)] {
        lifecycle.apply(resize(width, height));
    }
    let decision = lifecycle.apply(WindowFact::Focused(true));
    assert_eq!(decision.presentation, Presentation::Suspended);
}

#[test]
fn a_resize_storm_ending_positive_presents() {
    let mut lifecycle = Lifecycle::new();
    for (width, height) in [(0, 0), (320, 180), (640, 360)] {
        lifecycle.apply(resize(width, height));
    }
    let decision = lifecycle.apply(WindowFact::Focused(true));
    assert_eq!(decision.presentation, Presentation::Present);
    assert_eq!(
        decision.surface,
        Some(SurfaceAction::Reconfigure {
            width: 640,
            height: 360
        })
    );
}

#[test]
fn re_showing_after_suspension_presents_again() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(640, 360));
    lifecycle.apply(resize(0, 0));
    let decision = lifecycle.apply(resize(640, 360));
    assert_eq!(decision.presentation, Presentation::Present);
    assert_eq!(
        decision.surface,
        Some(SurfaceAction::Reconfigure {
            width: 640,
            height: 360
        })
    );
}

#[test]
fn minimizing_suspends_and_restoring_reconfigures() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(640, 360));
    let minimized = lifecycle.apply(WindowFact::Minimized(true));
    assert_eq!(minimized.presentation, Presentation::Suspended);
    let restored = lifecycle.apply(WindowFact::Minimized(false));
    assert_eq!(restored.presentation, Presentation::Present);
    assert_eq!(
        restored.surface,
        Some(SurfaceAction::Reconfigure {
            width: 640,
            height: 360
        })
    );
}

#[test]
fn a_close_request_closes_and_drops_the_surface() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(640, 360));
    let decision = lifecycle.apply(WindowFact::CloseRequested);
    assert_eq!(decision.presentation, Presentation::Closing);
    assert_eq!(decision.surface, Some(SurfaceAction::Drop));
}

#[test]
fn closing_while_suspended_still_drops() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(0, 0));
    let decision = lifecycle.apply(WindowFact::CloseRequested);
    assert_eq!(decision.presentation, Presentation::Closing);
    assert_eq!(decision.surface, Some(SurfaceAction::Drop));
}

#[test]
fn facts_after_close_are_ignored() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(640, 360));
    lifecycle.apply(WindowFact::CloseRequested);
    for fact in [
        resize(800, 450),
        WindowFact::Focused(true),
        WindowFact::Minimized(false),
    ] {
        let decision = lifecycle.apply(fact);
        assert_eq!(decision.presentation, Presentation::Closing);
        assert_eq!(decision.surface, None, "a closed window touches nothing");
    }
}

#[test]
fn presentation_is_a_pure_query_that_changes_nothing() {
    let mut lifecycle = Lifecycle::new();
    lifecycle.apply(resize(640, 360));
    assert_eq!(lifecycle.presentation(), Presentation::Present);
    assert_eq!(lifecycle.presentation(), Presentation::Present);
    // A query never mutates: a following fact sees the same machine.
    let decision = lifecycle.apply(resize(0, 0));
    assert_eq!(decision.presentation, Presentation::Suspended);
    assert_eq!(lifecycle.presentation(), Presentation::Suspended);
    lifecycle.apply(WindowFact::CloseRequested);
    assert_eq!(lifecycle.presentation(), Presentation::Closing);
}
