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

    let idle = eng_control::jsonrpc::Connection::open(&addr)?;
    let params = serde_json::json!({"values": vec![0; 4096]}).to_string();
    let rival = eng(&["ctl", "test/set", "--params", &params, "--connect", &addr])?;
    drop(idle);

    let status = eng(&["status", "--connect", &addr])?;
    assert!(status.status.success(), "{status:?}");
    let status_json: Value = serde_json::from_slice(&status.stdout)?;
    assert_eq!(status_json["state"], "paused");

    let shutdown = eng(&["shutdown", "--connect", &addr])?;
    assert!(shutdown.status.success(), "{shutdown:?}");
    let exit = server.wait()?;
    assert!(exit.success());

    assert_eq!(rival.status.code(), Some(1));
    assert!(rival.stdout.is_empty());
    let error: Value = serde_json::from_slice(&rival.stderr)?;
    assert_eq!(error["code"], "session.busy", "{error}");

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

#[test]
fn eng_graph_cli_offline_json_validation_and_connect_out() -> Result<(), Box<dyn std::error::Error>>
{
    use std::io::{BufRead, BufReader};

    let dir = temp_dir("graph_cli");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    let project_dir = dir.join("proj");
    fs::create_dir_all(project_dir.join("bricks/alpha"))?;
    fs::write(
        project_dir.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\nprovides = [\"motion\"]\n[capabilities.motion]\nevents = [\"Tick\"]\n[events.Tick]\nfields = { n = \"u64\" }\n[systems.step]\nphase = \"simulate\"\nsends = [\"alpha/Tick\"]\n",
    )?;
    let proj_str = project_dir.display().to_string();

    // 1. Offline --json prints GraphModel without writing files.
    let json_out = eng(&["graph", "--path", &proj_str, "--json"])?;
    assert!(json_out.status.success(), "{json_out:?}");
    let model: Value = serde_json::from_slice(&json_out.stdout)?;
    assert_eq!(model["mode"], "offline");
    assert_eq!(model["schema_version"], 1);
    assert!(!project_dir.join(".marrow/graph").exists());

    // 2. Default offline writes graph.json, graph.html, graph.mmd to <path>/.marrow/graph.
    let default_out = eng(&["graph", "--path", &proj_str])?;
    assert!(default_out.status.success(), "{default_out:?}");
    let summary: Value = serde_json::from_slice(&default_out.stdout)?;
    assert_eq!(
        summary["files"],
        serde_json::json!(["graph.json", "graph.html", "graph.mmd"])
    );
    assert!(project_dir.join(".marrow/graph/graph.json").is_file());
    assert!(project_dir.join(".marrow/graph/graph.html").is_file());
    assert!(project_dir.join(".marrow/graph/graph.mmd").is_file());

    // 3. Combining --json and --out fails with graph.invalid_args (exit 2, empty stdout).
    let bad = eng(&[
        "graph",
        "--path",
        &proj_str,
        "--json",
        "--out",
        &dir.join("bad_out").display().to_string(),
    ])?;
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stdout.is_empty());
    let bad_err: Value = serde_json::from_slice(&bad.stderr)?;
    assert_eq!(bad_err["code"], "graph.invalid_args");

    // Missing-value flags must never swallow the next flag as a directory/path value.
    for missing_val_args in [
        &["graph", "--out", "--json"][..],
        &["graph", "--path", "--json"][..],
        &["graph", "--test-results", "--json"][..],
        &["graph", "--connect", "--out"][..],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_eng"))
            .args(missing_val_args)
            .current_dir(&dir)
            .output()?;
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {missing_val_args:?}: {out:?}"
        );
        assert!(
            out.stdout.is_empty(),
            "expected empty stdout for {missing_val_args:?}"
        );
        let err: Value = serde_json::from_slice(&out.stderr)?;
        assert_eq!(err["code"], "graph.invalid_args");
    }
    assert!(
        !dir.join("--json").exists(),
        "missing-value flag must not create a `--json` directory"
    );

    // 4. --connect HOST:PORT --out DIR fetches live GraphModel and renders files client-locally.
    let server_dir = dir.join("server_cwd");
    fs::create_dir_all(&server_dir)?;
    let mut server = Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["serve", "--listen", "127.0.0.1:0"])
        .current_dir(&server_dir)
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

    // Empty --out "" must fail with exit 2 graph.invalid_args (never write to cwd).
    let empty_out = eng(&["graph", "--path", &proj_str, "--out", ""])?;
    assert_eq!(empty_out.status.code(), Some(2));
    assert!(empty_out.stdout.is_empty());
    let empty_out_err: Value = serde_json::from_slice(&empty_out.stderr)?;
    assert_eq!(empty_out_err["code"], "graph.invalid_args");

    // Step the live session 3 frames, then verify stock `eng serve` `--connect --json`
    // (without `--out`): mode, session.tick, binding, controls, and offline parity.
    let step = eng(&["step", "--frames", "3", "--connect", &addr])?;
    assert!(step.status.success(), "{step:?}");

    let offline_json_out = eng(&["graph", "--path", &proj_str, "--json"])?;
    assert!(offline_json_out.status.success(), "{offline_json_out:?}");
    let offline_val: Value = serde_json::from_slice(&offline_json_out.stdout)?;

    let live_json_out = eng(&["graph", "--path", &proj_str, "--connect", &addr, "--json"])?;
    assert!(live_json_out.status.success(), "{live_json_out:?}");
    let live_val: Value = serde_json::from_slice(&live_json_out.stdout)?;
    assert_eq!(live_val["mode"], "live");
    assert_eq!(live_val["session"]["state"], "paused");
    assert_eq!(live_val["session"]["tick"], 3);
    assert_eq!(live_val["session"]["binding"], "unverified");
    assert_eq!(live_val["session"]["controls"], serde_json::json!([]));
    assert_eq!(live_val["nodes"], offline_val["nodes"]);
    assert_eq!(live_val["edges"], offline_val["edges"]);
    assert_eq!(live_val["schedule"], offline_val["schedule"]);
    assert_eq!(live_val["diagnostics"], offline_val["diagnostics"]);

    let client_out = dir.join("client_out");
    let remote_write = eng(&[
        "graph",
        "--connect",
        &addr,
        "--path",
        &proj_str,
        "--out",
        &client_out.display().to_string(),
    ])?;
    assert!(remote_write.status.success(), "{remote_write:?}");
    let remote_summary: Value = serde_json::from_slice(&remote_write.stdout)?;
    assert_eq!(
        remote_summary["files"],
        serde_json::json!(["graph.json", "graph.html", "graph.mmd"])
    );
    let written_json: Value =
        serde_json::from_str(&fs::read_to_string(client_out.join("graph.json"))?)?;
    assert_eq!(written_json["mode"], "live");
    assert_eq!(written_json["session"]["state"], "paused");
    assert_eq!(written_json["session"]["tick"], 3);
    assert!(client_out.join("graph.html").is_file());
    assert!(client_out.join("graph.mmd").is_file());

    let shutdown = eng(&["shutdown", "--connect", &addr])?;
    assert!(shutdown.status.success(), "{shutdown:?}");
    let exit = server.wait()?;
    assert!(exit.success());

    // Real subprocess transport test for `eng serve --mcp`:
    // initialize -> tools/list -> tools/call eng_step -> tools/call eng_graph -> reject out.
    let mut mcp_proc = Command::new(env!("CARGO_BIN_EXE_eng"))
        .args(["serve", "--mcp"])
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    {
        use std::io::Write;
        let stdin = mcp_proc.stdin.as_mut().ok_or("missing mcp stdin")?;
        let reqs = [
            serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "eng_step", "arguments": {"frames": 2}}}),
            serde_json::json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "eng_graph", "arguments": {"path": proj_str}}}),
            serde_json::json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "eng_graph", "arguments": {"out": "/tmp/forbidden"}}}),
        ];
        for req in reqs {
            writeln!(stdin, "{req}")?;
        }
        stdin.flush()?;
    }
    let mcp_out = mcp_proc.wait_with_output()?;
    assert!(
        mcp_out.status.success(),
        "mcp stderr: {}",
        String::from_utf8_lossy(&mcp_out.stderr)
    );
    let mcp_lines: Vec<Value> = String::from_utf8(mcp_out.stdout)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(mcp_lines.len(), 5);
    assert!(
        mcp_lines[1]["result"]["tools"]
            .as_array()
            .ok_or("tools array")?
            .iter()
            .any(|t| t["name"] == "eng_graph")
    );
    let mcp_graph = &mcp_lines[3]["result"]["structuredContent"];
    assert_eq!(mcp_graph["mode"], "live");
    assert_eq!(mcp_graph["session"]["state"], "paused");
    assert_eq!(mcp_graph["session"]["tick"], 2);
    assert_eq!(mcp_graph["nodes"], offline_val["nodes"]);
    assert_eq!(mcp_lines[4]["result"]["isError"], true);
    assert_eq!(
        mcp_lines[4]["result"]["structuredContent"]["code"],
        "graph.invalid_args"
    );

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

fn check_failure(root: &std::path::Path) -> Result<Value, Box<dyn std::error::Error>> {
    let out = eng(&["check", "--path", &root.display().to_string()])?;
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty());
    assert_eq!(out.stderr.iter().filter(|&&b| b == b'\n').count(), 1);
    let error: Value = serde_json::from_slice(&out.stderr)?;
    assert!(error["hint"].as_str().is_some_and(|hint| !hint.is_empty()));
    Ok(error)
}

#[test]
fn check_reports_structural_scene_failures() -> Result<(), Box<dyn std::error::Error>> {
    const SCENE: &str = "scenes/a.scene.json";
    const CHILD: &str = r#"{ "schema_version": 1, "entities": [ { "id": "b", "kind": "unit" } ] }"#;
    // Each case: label, files to write, code, file, and text the message names.
    type Case<'a> = (&'a str, Vec<(&'a str, &'a [u8])>, &'a str, &'a str, &'a str);
    let cases: Vec<Case> = vec![
        ("json", vec![(SCENE, b"{")], "scene.invalid_format", SCENE, ""),
        ("utf8", vec![(SCENE, b"\xff\xfe")], "scene.invalid_format", SCENE, "UTF-8"),
        (
            "version",
            vec![(SCENE, br#"{ "schema_version": 2 }"#)],
            "scene.unsupported_version",
            SCENE,
            "schema_version",
        ),
        (
            "envelope",
            vec![(SCENE, br#"{ "schema_version": 1, "extra": 1 }"#)],
            "scene.invalid_format",
            SCENE,
            "extra",
        ),
        (
            "missing-prefab",
            vec![(SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/gone.prefab.json" } ] }"#)],
            "scene.prefab_not_found",
            SCENE,
            "prefabs/gone.prefab.json",
        ),
        (
            "cycle",
            vec![
                ("prefabs/a.prefab.json", br#"{ "schema_version": 1, "prefabs": [ { "id": "x", "prefab": "prefabs/b.prefab.json" } ] }"#),
                ("prefabs/b.prefab.json", br#"{ "schema_version": 1, "prefabs": [ { "id": "x", "prefab": "prefabs/c.prefab.json" } ] }"#),
                ("prefabs/c.prefab.json", br#"{ "schema_version": 1, "prefabs": [ { "id": "x", "prefab": "prefabs/a.prefab.json" } ] }"#),
            ],
            "scene.prefab_cycle",
            "prefabs/c.prefab.json",
            "prefabs/a.prefab.json -> prefabs/b.prefab.json -> prefabs/c.prefab.json -> prefabs/a.prefab.json",
        ),
        (
            "duplicate",
            vec![
                ("prefabs/child.prefab.json", CHILD.as_bytes()),
                (SCENE, br#"{ "schema_version": 1, "entities": [ { "id": "p/b", "kind": "unit" } ], "prefabs": [ { "id": "p", "prefab": "prefabs/child.prefab.json" } ] }"#),
            ],
            "scene.duplicate_entity",
            "prefabs/child.prefab.json",
            "p/b",
        ),
        (
            "override",
            vec![
                ("prefabs/child.prefab.json", CHILD.as_bytes()),
                (SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/child.prefab.json", "overrides": { "c": {} } } ] }"#),
            ],
            "scene.invalid_override",
            SCENE,
            "c",
        ),
        (
            "parent-path",
            vec![(SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "../out.prefab.json" } ] }"#)],
            "scene.invalid_format",
            SCENE,
            "../out.prefab.json",
        ),
    ];
    for (label, files, code, file, text) in cases {
        let root = temp_dir(&format!("scene-{label}"));
        for (path, body) in [("game.toml", b"[bricks]\n".as_slice())]
            .iter()
            .chain(&files)
        {
            let path = root.join(path);
            fs::create_dir_all(path.parent().ok_or("no parent")?)?;
            fs::write(path, body)?;
        }
        let error = check_failure(&root)?;
        assert_eq!(error["code"], code, "{label}: {error}");
        assert_eq!(error["file"], file, "{label}: {error}");
        assert!(
            error["message"].as_str().is_some_and(|m| m.contains(text)),
            "{label}: {error}"
        );
        fs::remove_dir_all(&root)?;
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn check_rejects_a_scene_symlink_that_leaves_the_project() -> Result<(), Box<dyn std::error::Error>>
{
    let root = temp_dir("scene-symlink");
    let outside = temp_dir("scene-symlink-outside");
    fs::create_dir_all(root.join("scenes"))?;
    fs::create_dir_all(&outside)?;
    fs::write(root.join("game.toml"), "[bricks]\n")?;
    fs::write(outside.join("a.scene.json"), r#"{ "schema_version": 1 }"#)?;
    std::os::unix::fs::symlink(
        outside.join("a.scene.json"),
        root.join("scenes/a.scene.json"),
    )?;
    let error = check_failure(&root)?;
    assert_eq!(error["code"], "scene.invalid_format");
    assert_eq!(error["file"], "scenes/a.scene.json");
    fs::remove_dir_all(&root)?;
    fs::remove_dir_all(&outside)?;
    Ok(())
}

#[test]
fn capture_is_parsed_and_stock_eng_has_no_renderer() -> Result<(), Box<dyn std::error::Error>> {
    let code = |args: &[&str]| -> Result<(Option<i32>, String), Box<dyn std::error::Error>> {
        let output = eng(args)?;
        assert!(output.stdout.is_empty(), "{args:?}");
        let error: Value = serde_json::from_slice(&output.stderr)?;
        Ok((
            output.status.code(),
            error["code"].as_str().unwrap_or_default().into(),
        ))
    };
    let (status, name) = code(&["capture", "--frames", "2,60,120", "--out", "shots"])?;
    assert_eq!((status, name.as_str()), (Some(1), "capture.no_renderer"));
    for (args, expected) in [
        (&["capture"][..], "capture.invalid_args"),
        (&["capture", "--frames", "2"], "capture.invalid_args"),
        (&["capture", "--out", "shots"], "capture.invalid_args"),
        (
            &["capture", "--frames", "2", "--out", "a", "--out", "b"],
            "capture.invalid_args",
        ),
        (
            &["capture", "--frames", "2", "--frames", "3", "--out", "a"],
            "capture.invalid_args",
        ),
        (
            &["capture", "--connect", "a:1", "--connect", "b:1"],
            "capture.invalid_args",
        ),
        (&["capture", "--connect"], "capture.invalid_args"),
        (
            &["capture", "--frames", "2,", "--out", "a"],
            "capture.invalid_frames",
        ),
        (
            &["capture", "--frames", "2, 3", "--out", "a"],
            "capture.invalid_frames",
        ),
        (
            &["capture", "--frames", "+2", "--out", "a"],
            "capture.invalid_frames",
        ),
        (
            &["capture", "--frames", "", "--out", "a"],
            "capture.invalid_frames",
        ),
    ] {
        let (status, name) = code(args)?;
        assert_eq!((status, name.as_str()), (Some(2), expected), "{args:?}");
    }
    let (_, name) = code(&[
        "capture",
        "--frames",
        "2",
        "--out",
        "a",
        "--connect",
        "127.0.0.1:1",
    ])?;
    assert_eq!(name, "io.failed", "it must ask the server");
    assert!(!std::path::Path::new("shots").exists());
    Ok(())
}

#[test]
fn record_and_replay_are_parsed_and_stock_eng_refuses_them()
-> Result<(), Box<dyn std::error::Error>> {
    let code = |args: &[&str]| -> Result<(Option<i32>, String), Box<dyn std::error::Error>> {
        let output = eng(args)?;
        assert!(output.stdout.is_empty(), "{args:?}");
        let error: Value = serde_json::from_slice(&output.stderr)?;
        Ok((
            output.status.code(),
            error["code"].as_str().unwrap_or_default().into(),
        ))
    };
    // Valid flags parse; stock `eng` then refuses because it has no game.
    let (status, name) = code(&["replay", "--file", "bug.jsonl"])?;
    assert_eq!((status, name.as_str()), (Some(1), "replay.no_game"));
    let (status, name) = code(&[
        "replay",
        "--file",
        "bug.jsonl",
        "--until",
        "400",
        "--frames",
        "2,60",
        "--out",
        "shots",
    ])?;
    assert_eq!((status, name.as_str()), (Some(1), "replay.no_game"));
    let (status, name) = code(&["record", "--out", "bug.jsonl"])?;
    assert_eq!((status, name.as_str()), (Some(1), "session.not_running"));
    for (args, expected) in [
        (&["record"][..], "record.invalid_args"),
        (&["record", "--out"], "record.invalid_args"),
        (
            &["record", "--out", "a", "--out", "b"],
            "record.invalid_args",
        ),
        (
            &["record", "--frames", "2", "--out", "a"],
            "record.invalid_args",
        ),
        (
            &[
                "record",
                "--out",
                "a",
                "--connect",
                "a:1",
                "--connect",
                "b:1",
            ],
            "record.invalid_args",
        ),
        (&["replay"][..], "replay.invalid_args"),
        (&["replay", "--until", "3"], "replay.invalid_args"),
        (&["replay", "--file"], "replay.invalid_args"),
        (
            &["replay", "--file", "a", "--file", "b"],
            "replay.invalid_args",
        ),
        (
            &["replay", "--file", "a", "--until", "x"],
            "replay.invalid_args",
        ),
        (
            &["replay", "--file", "a", "--until", "3", "--until", "4"],
            "replay.invalid_args",
        ),
        (
            &["replay", "--file", "a", "--frames", "2,", "--out", "s"],
            "capture.invalid_frames",
        ),
        (
            &[
                "replay", "--file", "a", "--frames", "2", "--frames", "3", "--out", "s",
            ],
            "replay.invalid_args",
        ),
        (
            &[
                "replay", "--file", "a", "--frames", "2", "--out", "s", "--out", "t",
            ],
            "replay.invalid_args",
        ),
        (
            &[
                "replay",
                "--file",
                "a",
                "--connect",
                "a:1",
                "--connect",
                "b:1",
            ],
            "replay.invalid_args",
        ),
        (
            &["replay", "--file", "a", "--frames", "2"],
            "replay.invalid_args",
        ),
        (
            &["replay", "--file", "a", "--out", "s"],
            "replay.invalid_args",
        ),
        (
            &["replay", "--file", "a", "--frames", "3,2", "--out", "s"],
            "replay.invalid_args",
        ),
    ] {
        let (status, name) = code(args)?;
        assert_eq!((status, name.as_str()), (Some(2), expected), "{args:?}");
    }
    for args in [
        &["record", "--out", "a", "--connect", "127.0.0.1:1"][..],
        &["replay", "--file", "a", "--connect", "127.0.0.1:1"][..],
    ] {
        let (_, name) = code(args)?;
        assert_eq!(name, "io.failed", "it must ask the server: {args:?}");
    }
    Ok(())
}

fn asset_project(label: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = temp_dir(label);
    for folder in ["art", "scenes"] {
        fs::create_dir_all(root.join(folder))?;
    }
    fs::write(root.join("game.toml"), "[bricks]\n")?;
    fs::write(
        root.join("assets.json"),
        r#"{"schema_version":1,"images":{"hero":"art/hero.png"}}"#,
    )?;
    let hero = eng_control::capture::Picture {
        width: 2,
        height: 2,
        rgba: vec![255; 16],
    };
    fs::write(root.join("art/hero.png"), eng_control::png::encode(&hero))?;
    fs::write(root.join("scenes/a.scene.json"), r#"{"schema_version":1}"#)?;
    Ok(root)
}

fn over_jsonrpc(command: &str, params: &Value) -> Result<Value, Box<dyn std::error::Error>> {
    let session = eng_control::SessionHandle::start_empty()?;
    let request =
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": command, "params": params });
    let mut output = Vec::new();
    let input = std::io::Cursor::new(format!("{request}\n"));
    eng_control::jsonrpc::serve_reader_writer(Some(&session), input, &mut output, true)?;
    Ok(serde_json::from_slice(&output)?)
}

fn over_mcp(tool: &str, params: &Value) -> Result<(Value, Value), Box<dyn std::error::Error>> {
    let session = eng_control::SessionHandle::start_empty()?;
    let requests = [
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
        serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": tool, "arguments": params } }),
    ];
    let mut output = Vec::new();
    let input = std::io::Cursor::new(format!("{}\n{}\n", requests[0], requests[1]));
    eng_control::mcp::serve_stdio(Some(&session), input, &mut output)?;
    let lines: Vec<Value> = String::from_utf8(output)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let listed = lines[0]["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|listed| listed["name"] == tool)
        .ok_or_else(|| format!("{tool} is not listed"))?;
    Ok((listed.clone(), lines[1]["result"].clone()))
}

#[test]
fn the_three_ways_answer_alike() -> Result<(), Box<dyn std::error::Error>> {
    let root = asset_project("three-ways")?;
    let folder = root.display().to_string();
    let out = root.join("game.pack").display().to_string();
    let cases: [(&str, &[&str], &str, Value, Value); 4] = [
        (
            "check",
            &["check", "--path", &folder],
            "eng_check",
            serde_json::json!({ "path": folder }),
            serde_json::json!(null),
        ),
        (
            "asset.pack",
            &["asset", "pack", "--out", &out, "--path", &folder],
            "eng_asset_pack",
            serde_json::json!({ "out": out, "path": folder }),
            serde_json::json!(["out"]),
        ),
        (
            "asset.list",
            &["asset", "list", "--path", &folder],
            "eng_asset_list",
            serde_json::json!({ "path": folder }),
            serde_json::json!(null),
        ),
        (
            "asset.list",
            &["asset", "list", "--pack", &out],
            "eng_asset_list",
            serde_json::json!({ "pack": out }),
            serde_json::json!(null),
        ),
    ];
    for (command, args, tool, params, required) in &cases {
        let cli = eng(args)?;
        assert!(cli.status.success(), "{cli:?}");
        let answer: Value = serde_json::from_slice(&cli.stdout)?;
        assert!(answer.as_object().is_some_and(|answer| !answer.is_empty()));
        assert_eq!(over_jsonrpc(command, params)?["result"], answer);
        let (listed, called) = over_mcp(tool, params)?;
        assert_eq!(called["isError"], false);
        assert_eq!(called["structuredContent"], answer);
        assert_eq!(listed["inputSchema"]["required"], *required);
        for name in params
            .as_object()
            .into_iter()
            .flat_map(|params| params.keys())
        {
            assert_eq!(listed["inputSchema"]["properties"][name]["type"], "string");
        }
    }

    fs::write(root.join("art/hero.png"), "not a picture")?;
    for (command, args, tool, params, _) in &cases[..3] {
        let cli = eng(args)?;
        assert_eq!(cli.status.code(), Some(1), "{cli:?}");
        assert!(cli.stdout.is_empty());
        let error: Value = serde_json::from_slice(&cli.stderr)?;
        assert_eq!(error["code"], "asset.invalid_data");
        let rpc = over_jsonrpc(command, params)?;
        assert_eq!(rpc["error"]["code"], -32002);
        assert_eq!(rpc["error"]["data"], error);
        let (_, called) = over_mcp(tool, params)?;
        assert_eq!(called["isError"], true);
        assert_eq!(called["structuredContent"], error);
    }

    let both = serde_json::json!({ "path": folder, "pack": out });
    let cli = eng(&["asset", "list", "--path", &folder, "--pack", &out])?;
    assert_eq!(cli.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&cli.stderr)?;
    assert_eq!(error["code"], "asset.invalid_args");
    let rpc = over_jsonrpc("asset.list", &both)?;
    assert_eq!(rpc["error"]["code"], -32602);
    assert_eq!(rpc["error"]["data"], error);
    assert_eq!(
        over_mcp("eng_asset_list", &both)?.1["structuredContent"],
        error
    );
    fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn asset_commands_read_the_current_folder_by_default() -> Result<(), Box<dyn std::error::Error>> {
    let root = asset_project("asset-default")?;
    let here = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_eng"))
            .args(args)
            .current_dir(&root)
            .output()
    };
    let listed = here(&["asset", "list"])?;
    assert!(listed.status.success(), "{listed:?}");
    let packed = here(&["asset", "pack", "--out", "game.pack"])?;
    assert!(packed.status.success(), "{packed:?}");
    let (listed, packed): (Value, Value) = (
        serde_json::from_slice(&listed.stdout)?,
        serde_json::from_slice(&packed.stdout)?,
    );
    assert_eq!(listed["digest"], packed["digest"]);
    assert!(root.join("game.pack").is_file());
    fs::remove_dir_all(&root)?;
    Ok(())
}

#[test]
fn wrong_asset_flags_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    for (args, expected) in [
        (&["asset"][..], "command.unknown"),
        (&["asset", "drop"], "command.unknown"),
        (&["asset", "list", "--out", "a"], "asset.invalid_args"),
        (&["asset", "list", "--path"], "asset.invalid_args"),
        (&["asset", "list", "--pack"], "asset.invalid_args"),
        (&["asset", "list", "--connect"], "asset.invalid_args"),
        (
            &["asset", "list", "--path", "a", "--path", "b"],
            "asset.invalid_args",
        ),
        (
            &["asset", "list", "--pack", "a", "--pack", "b"],
            "asset.invalid_args",
        ),
        (
            &["asset", "list", "--connect", "a:1", "--connect", "b:1"],
            "asset.invalid_args",
        ),
        (&["asset", "pack"], "asset.invalid_args"),
        (&["asset", "pack", "--out"], "asset.invalid_args"),
        (
            &["asset", "pack", "--out", "a", "--out", "b"],
            "asset.invalid_args",
        ),
        (
            &["asset", "pack", "--out", "a", "--path", "b", "--path", "c"],
            "asset.invalid_args",
        ),
        (
            &["asset", "pack", "--out", "a", "--connect", "a:1"],
            "asset.invalid_args",
        ),
    ] {
        let output = eng(args)?;
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["code"], expected, "{args:?}");
        assert!(error["hint"].as_str().is_some_and(|hint| !hint.is_empty()));
    }
    Ok(())
}

#[test]
fn a_remote_asset_list_sends_whole_paths() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, BufReader};

    let here = std::env::current_dir()?;
    for (args, expected) in [
        (&[][..], serde_json::json!({})),
        (
            &["--path", "game"],
            serde_json::json!({ "path": here.join("game") }),
        ),
        (
            &["--pack", "game.pack"],
            serde_json::json!({ "pack": here.join("game.pack") }),
        ),
    ] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?.to_string();
        let server = std::thread::spawn(move || -> std::io::Result<String> {
            let (mut stream, _) = listener.accept()?;
            let mut line = String::new();
            BufReader::new(stream.try_clone()?).read_line(&mut line)?;
            writeln!(
                stream,
                r#"{{"jsonrpc":"2.0","id":1,"result":{{"items":[]}}}}"#
            )?;
            Ok(line)
        });
        let output = eng(&[&["asset", "list", "--connect", &address], args].concat())?;
        assert!(output.status.success(), "{output:?}");
        let sent = server.join().map_err(|_panic| "the server panicked")??;
        let sent: Value = serde_json::from_str(&sent)?;
        assert_eq!(sent["method"], "asset.list");
        assert_eq!(sent["params"], expected);
        let answer: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(answer, serde_json::json!({ "items": [] }));
    }
    Ok(())
}

#[test]
fn reload_with_or_without_restart_needs_a_hosted_game() -> Result<(), Box<dyn std::error::Error>> {
    for args in [&["reload"][..], &["reload", "--restart"]] {
        let output = eng(args)?;
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["code"], "reload.no_game");
    }
    for args in [
        &["reload", "--restart", "--restart"][..],
        &["reload", "--restart", "true"],
        &["reload", "--connect"],
        &["reload", "--connect", "--restart"],
        &["reload", "--connect", ""],
        &["reload", "--path", "."],
        &["pause", "--restart"],
    ] {
        let output = eng(args)?;
        assert_eq!(output.status.code(), Some(2));
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["code"], format!("{}.invalid_args", args[0]));
    }
    Ok(())
}
