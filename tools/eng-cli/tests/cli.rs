use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("marrow-eng-cli-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn eng(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new(env!("CARGO_BIN_EXE_eng")).args(args).output()
}

#[test]
fn project_and_schema_commands_succeed_with_json_on_stdout()
-> Result<(), Box<dyn std::error::Error>> {
    let root = temp_dir("flow");
    let root_str = root.display().to_string();

    let created = eng(&["new", &root_str, "--name", "demo-game"])?;
    assert!(created.status.success(), "{:?}", created);
    assert!(created.stderr.is_empty());
    let created_json: Value = serde_json::from_slice(&created.stdout)?;
    assert_eq!(created_json["name"], "demo-game");

    let brick = eng(&[
        "brick",
        "new",
        "wind",
        "--path",
        &root_str,
        "--provides",
        "weather",
    ])?;
    assert!(brick.status.success(), "{:?}", brick);
    assert!(brick.stderr.is_empty());

    let listed = eng(&["brick", "list", "--path", &root_str])?;
    assert!(listed.status.success(), "{:?}", listed);
    let listed_json: Value = serde_json::from_slice(&listed.stdout)?;
    assert_eq!(listed_json["bricks"][0]["name"], "wind");

    let checked = eng(&["check", "--path", &root_str])?;
    assert!(checked.status.success(), "{:?}", checked);
    let checked_json: Value = serde_json::from_slice(&checked.stdout)?;
    assert_eq!(checked_json["ok"], true);

    let schema = eng(&["schema"])?;
    assert!(schema.status.success(), "{:?}", schema);
    let schema_json: Value = serde_json::from_slice(&schema.stdout)?;
    assert_eq!(schema_json["target"], "commands");

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn cli_errors_keep_stdout_empty_and_emit_one_json_line_on_stderr()
-> Result<(), Box<dyn std::error::Error>> {
    let missing = temp_dir("missing");
    let missing_str = missing.display().to_string();

    let cases: &[(&[&str], i32, &str)] = &[
        (&["bogus"], 2, "command.unknown"),
        (&["check", "--path", &missing_str], 1, "project.not_found"),
        (&["ctl"], 1, "session.not_running"),
        (&["inspect"], 1, "session.not_running"),
    ];
    for (args, expected_exit, expected_code) in cases {
        let out = eng(args)?;
        assert_eq!(out.status.code(), Some(*expected_exit), "{args:?}");
        assert!(out.stdout.is_empty(), "stdout must be empty for {args:?}");
        assert_eq!(out.stderr.iter().filter(|&&b| b == b'\n').count(), 1);
        let err: Value = serde_json::from_slice(&out.stderr)?;
        assert_eq!(err["code"], *expected_code);
        assert!(err["hint"].as_str().is_some_and(|s| !s.is_empty()));
    }
    Ok(())
}
