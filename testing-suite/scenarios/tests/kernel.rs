#[test]
fn every_scenario_passes() {
    let failures: Vec<_> = testing_suite::ALL
        .iter()
        .filter(|scenario| (scenario.skip_reason)().is_none())
        .filter_map(|scenario| (scenario.run)().err().map(|error| (scenario.name, error)))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}
