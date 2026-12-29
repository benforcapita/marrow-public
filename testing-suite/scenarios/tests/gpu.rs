//! Subprocess proofs for GPU adapter override parsing and fail-closed exits.

#[test]
fn a_missing_adapter_exits_nonzero_with_no_success_payload() -> Result<(), String> {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .arg("--offscreen-check")
        .env("ENG_GPU_ADAPTER", "none")
        .output()
        .map_err(|error| format!("failed to run testing-suite binary: {error}"))?;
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
    let value: serde_json::Value = serde_json::from_str(stderr.trim())
        .map_err(|error| format!("stderr was not valid JSON ({error}): {stderr}"))?;
    assert_eq!(value["code"], "platform.no_adapter");
    assert!(value["hint"].as_str().is_some_and(|h| !h.is_empty()));
    Ok(())
}

/// The setting is refused before any window opens, so this needs no display.
#[test]
fn the_manual_keyboard_pass_reports_a_failure_as_json() -> Result<(), String> {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .arg("--manual-keyboard")
        .env("ENG_GPU_ADAPTER", "")
        .output()
        .map_err(|error| format!("failed to run testing-suite binary: {error}"))?;
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let value: serde_json::Value = serde_json::from_str(stderr.trim())
        .map_err(|error| format!("stderr was not valid JSON ({error}): {stderr}"))?;
    assert_eq!(value["code"], "platform.invalid_adapter_override");
    assert!(value["message"].as_str().is_some_and(|m| !m.is_empty()));
    assert!(value["hint"].as_str().is_some_and(|h| !h.is_empty()));
    Ok(())
}

#[test]
fn empty_adapter_override_is_rejected_with_invalid_adapter_override() -> Result<(), String> {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .arg("--offscreen-check")
        .env("ENG_GPU_ADAPTER", "")
        .output()
        .map_err(|error| format!("failed to run testing-suite binary: {error}"))?;
    assert!(
        !output.status.success(),
        "empty ENG_GPU_ADAPTER must exit nonzero, got {:?}",
        output.status
    );
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let value: serde_json::Value = serde_json::from_str(stderr.trim())
        .map_err(|error| format!("stderr was not valid JSON ({error}): {stderr}"))?;
    assert_eq!(value["code"], "platform.invalid_adapter_override");
    Ok(())
}
