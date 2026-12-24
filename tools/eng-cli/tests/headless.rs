use std::process::Command;

use serde_json::{Value, json};

fn run(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["run", "--headless"])
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
}

#[test]
fn bounded_runs_are_repeatable() -> Result<(), Box<dyn std::error::Error>> {
    let first = run(&["--frames", "120"])?;
    assert!(first.status.success());
    assert!(first.stderr.is_empty());
    assert_eq!(first.stdout, b"{\"frames\":120}\n");
    assert_eq!(run(&["--frames", "120"])?.stdout, first.stdout);
    let empty = run(&["--frames", "0"])?;
    assert_eq!(
        serde_json::from_slice::<Value>(&empty.stdout)?,
        json!({"frames":0})
    );
    Ok(())
}

#[test]
fn invalid_input_never_emits_a_success_record() -> Result<(), Box<dyn std::error::Error>> {
    let cases: &[(&[&str], &str)] = &[
        (&[], "run.invalid_frames"),
        (&["--frames"], "run.invalid_frames"),
        (&["--frames", "-1"], "run.invalid_frames"),
        (&["--frames", "+1"], "run.invalid_frames"),
        (&["--frames", "1\n\""], "run.invalid_frames"),
        (&["--frames", "18446744073709551616"], "run.invalid_frames"),
        (&["--frames", "0", "--seed", "7"], "run.invalid_args"),
        (&["--frames", "1", "--frames", "2"], "run.invalid_args"),
        (&["--headless"], "run.invalid_args"),
        (&["--unknown"], "run.invalid_args"),
    ];
    for (args, code) in cases {
        let result = run(args)?;
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty());
        assert_eq!(result.stderr.iter().filter(|&&c| c == b'\n').count(), 1);
        let error: Value = serde_json::from_slice(&result.stderr)?;
        assert_eq!(error["code"], *code);
        assert!(error["hint"].as_str().is_some_and(|s| !s.is_empty()));
    }
    Ok(())
}
