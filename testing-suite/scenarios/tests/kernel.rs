#[test]
fn every_scenario_passes() {
    let failures: Vec<_> = testing_suite::ALL
        .iter()
        .filter_map(|scenario| (scenario.run)().err().map(|error| (scenario.name, error)))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}
