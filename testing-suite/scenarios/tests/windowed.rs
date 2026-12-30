//! The windowed proof: lifecycle on a real window. It runs only under
//! ENG_WINDOWED_PROOF=1 — CI sets it under xvfb — and must skip cleanly
//! everywhere else, because window creation needs a main-thread display.

#[test]
fn the_windowed_scenario_skips_cleanly_without_a_display() -> Result<(), String> {
    // ENG_WINDOWED_PROOF is never set in plain `cargo test` runs.
    testing_suite::gpu::windowed_lifecycle()
}

#[test]
fn the_windowed_scenarios_are_registered() -> Result<(), String> {
    for name in [
        "a window survives resize, suspension and a clean close",
        "a game plays in a window at two sizes",
    ] {
        if !testing_suite::ALL
            .iter()
            .any(|scenario| scenario.name == name)
        {
            return Err(format!("{name:?} is not in ALL"));
        }
    }
    Ok(())
}
