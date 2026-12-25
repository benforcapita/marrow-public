use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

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

#[test]
fn eng_serve_stdio_works_and_rejects_brick_selecting_projects()
-> Result<(), Box<dyn std::error::Error>> {
    let empty_dir = temp_dir("serve-empty");
    fs::create_dir_all(&empty_dir)?;

    let mut child = Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["serve", "--stdio"])
        .current_dir(&empty_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"status\",\"params\":{{}}}}"
        )?;
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"step\",\"params\":{{\"frames\":1}}}}"
        )?;
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"shutdown\",\"params\":{{}}}}"
        )?;
    }
    let output = child.wait_with_output()?;
    assert!(output.status.success(), "{output:?}");
    let lines: Vec<Value> = String::from_utf8(output.stdout)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["result"]["state"], "paused");
    assert_eq!(lines[1]["result"]["frames"], 1);
    assert_eq!(lines[1]["result"]["tick"], 1);
    assert_eq!(lines[2]["result"]["stopped"], true);

    // A project whose game.toml selects bricks is explicitly refused until step 15.
    let project_dir = temp_dir("serve-bricks");
    fs::create_dir_all(&project_dir)?;
    fs::write(
        project_dir.join("game.toml"),
        "[bricks.spawner]\nversion = \"0.1.0\"\n",
    )?;
    let refused = Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["serve", "--stdio"])
        .current_dir(&project_dir)
        .output()?;
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    let err: Value = serde_json::from_slice(&refused.stderr)?;
    assert_eq!(err["code"], "serve.unsupported_game");

    let refused_mcp = Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["serve", "--mcp"])
        .current_dir(&project_dir)
        .output()?;
    assert_eq!(refused_mcp.status.code(), Some(1));
    assert!(refused_mcp.stdout.is_empty());
    let mcp_err: Value = serde_json::from_slice(&refused_mcp.stderr)?;
    assert_eq!(mcp_err["code"], "serve.unsupported_game");

    let _ = fs::remove_dir_all(&empty_dir);
    let _ = fs::remove_dir_all(&project_dir);
    Ok(())
}

#[test]
fn eng_serve_listen_port_zero_prints_address_and_cli_connects_to_it()
-> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, BufReader};

    let empty_dir = temp_dir("serve-tcp-zero");
    fs::create_dir_all(&empty_dir)?;

    let mut server = Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["serve", "--listen", "127.0.0.1:0"])
        .current_dir(&empty_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let stderr = server.stderr.take().ok_or("missing stderr")?;
    let mut err_reader = BufReader::new(stderr);
    let mut line = String::new();
    err_reader.read_line(&mut line)?;
    let info: Value = serde_json::from_str(line.trim())?;
    let addr = info["listening"]
        .as_str()
        .ok_or("missing listening address")?
        .to_owned();
    assert!(
        !addr.ends_with(":0"),
        "expected bound ephemeral port: {addr}"
    );

    let status = eng(&["status", "--connect", &addr])?;
    assert!(status.status.success(), "{status:?}");
    let status_json: Value = serde_json::from_slice(&status.stdout)?;
    assert_eq!(status_json["state"], "paused");

    let shutdown = eng(&["shutdown", "--connect", &addr])?;
    assert!(shutdown.status.success(), "{shutdown:?}");
    let exit = server.wait()?;
    assert!(exit.success());

    let _ = fs::remove_dir_all(&empty_dir);
    Ok(())
}

#[test]
fn cli_missing_option_values_use_command_domain_codes_and_missing_frames_matches_jsonrpc()
-> Result<(), Box<dyn std::error::Error>> {
    // Finding 05: missing option values use their command domain code, not project.invalid_args.
    for (args, expected_code) in [
        (&["serve", "--listen"][..], "serve.invalid_args"),
        (&["step", "--frames"][..], "step.invalid_frames"),
        (&["schema", "--target"][..], "schema.invalid_target"),
    ] {
        let out = eng(args)?;
        assert_eq!(out.status.code(), Some(2), "args={args:?}");
        assert!(out.stdout.is_empty(), "args={args:?}");
        let err: Value = serde_json::from_slice(&out.stderr)?;
        assert_eq!(err["code"], expected_code, "args={args:?}");
    }

    // Finding 06: missing headless frame count produces identical EngineError across CLI and live JSON-RPC.
    let cli_out = eng(&["run", "--headless"])?;
    assert_eq!(cli_out.status.code(), Some(2));
    assert!(cli_out.stdout.is_empty());
    let cli_err: Value = serde_json::from_slice(&cli_out.stderr)?;

    let session = eng_control::SessionHandle::start_empty()?;
    let rpc_input =
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"run\",\"params\":{\"headless\":true}}\n";
    let mut rpc_output = Vec::new();
    eng_control::jsonrpc::serve_reader_writer(
        Some(&session),
        std::io::Cursor::new(rpc_input),
        &mut rpc_output,
        true,
    )?;
    let rpc_resp: Value = serde_json::from_slice(&rpc_output)?;
    assert_eq!(rpc_resp["error"]["code"], -32602);
    assert_eq!(rpc_resp["error"]["data"], cli_err);
    Ok(())
}
