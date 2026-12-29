#[test]
fn every_scenario_passes() {
    let failures: Vec<_> = testing_suite::ALL
        .iter()
        .filter_map(|scenario| (scenario.run)().err().map(|error| (scenario.name, error)))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn a_missing_adapter_exits_nonzero_with_no_success_payload() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .arg("--offscreen-check")
        .env("ENG_GPU_ADAPTER", "none")
        .output();
    let Ok(output) = output else {
        assert!(output.is_ok(), "failed to run testing-suite binary");
        return;
    };
    assert!(
        !output.status.success(),
        "missing adapter must exit nonzero, got {:?}",
        output.status
    );
    assert!(
        output.stdout.is_empty(),
        "missing adapter must emit no success payload on stdout, got {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("\"code\":\"platform.no_adapter\"") && stderr.contains("\"hint\":"),
        "missing adapter stderr did not carry platform.no_adapter diagnostic: {stderr}"
    );
}
