use std::ffi::OsString;
use std::fs;
use std::io::Cursor;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use eng_control::graph::GraphModel;
use eng_control::recording::Recorded;
use eng_control::{SessionHandle, jsonrpc, mcp};
use serde_json::{Value, json};
use testing_suite::linked_fight;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn repo_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or_else(|| "could not resolve repo root".into())
}

fn call_jsonrpc(session: &SessionHandle, method: &str, params: Value) -> Result<Value, String> {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let line = format!("{req}\n");
    let mut out = Vec::new();
    jsonrpc::serve_reader_writer(Some(session), Cursor::new(line), &mut out, false)
        .map_err(|e| format!("{e:?}"))?;
    let text = String::from_utf8(out).map_err(|e| e.to_string())?;
    serde_json::from_str(text.trim()).map_err(|e| e.to_string())
}

fn call_mcp_graph(session: &SessionHandle, arguments: Value) -> Result<Value, String> {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "eng_graph",
            "arguments": arguments,
        }
    });
    let line = format!("{req}\n");
    let mut out = Vec::new();
    mcp::serve_stdio(Some(session), Cursor::new(line), &mut out).map_err(|e| format!("{e:?}"))?;
    let text = String::from_utf8(out).map_err(|e| e.to_string())?;
    let resp: Value = serde_json::from_str(text.trim()).map_err(|e| e.to_string())?;
    if resp["result"]["isError"] != Value::Bool(false) {
        return Err(format!("MCP eng_graph returned error: {resp}"));
    }
    Ok(resp["result"]["structuredContent"].clone())
}

fn call_cli(args: &[&str]) -> Result<(ExitCode, Option<Value>, Option<Value>), String> {
    for _ in 0..50 {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let code = eng_cli::execute(os_args, &mut stdout, &mut stderr);
        let out_val = if stdout.is_empty() {
            None
        } else {
            let text = String::from_utf8(stdout).map_err(|e| e.to_string())?;
            Some(serde_json::from_str(text.trim()).map_err(|e| e.to_string())?)
        };
        let err_val = if stderr.is_empty() {
            None
        } else {
            let text = String::from_utf8(stderr).map_err(|e| e.to_string())?;
            Some(serde_json::from_str(text.trim()).map_err(|e| e.to_string())?)
        };
        if err_val.as_ref().and_then(|v: &Value| v["code"].as_str()) == Some("session.busy") {
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        return Ok((code, out_val, err_val));
    }
    Err("CLI repeatedly received session.busy".into())
}

fn assert_no_forbidden_edges(model: &GraphModel) {
    for edge in &model.edges {
        assert!(
            !(edge.from.starts_with("brick:") && edge.to.starts_with("entity:")),
            "forbidden brick -> entity edge: {edge:?}"
        );
        assert!(
            !(edge.from.starts_with("brick:") && edge.to.starts_with("brick:")),
            "forbidden brick -> brick edge: {edge:?}"
        );
        assert!(
            !(edge.from.starts_with("brick:") && edge.to.starts_with("control:")),
            "forbidden brick -> control edge: {edge:?}"
        );
    }
}

fn static_subset(model: &GraphModel) -> Value {
    let nodes: Vec<_> = model
        .nodes
        .iter()
        .filter(|n| n.kind != "entity")
        .cloned()
        .collect();
    let edges: Vec<_> = model
        .edges
        .iter()
        .filter(|e| e.source != "runtime")
        .cloned()
        .collect();
    let diagnostics: Vec<_> = model
        .diagnostics
        .iter()
        .filter(|d| d.code != "session.project_mismatch")
        .cloned()
        .collect();
    json!({
        "schema_version": model.schema_version,
        "project_root": model.project_root,
        "nodes": nodes,
        "edges": edges,
        "schedule": model.schedule,
        "diagnostics": diagnostics,
    })
}

#[test]
fn graph_parity_across_offline_cli_jsonrpc_mcp_and_linked_fixture() -> TestResult {
    let root = repo_root()?;
    let root_str = root.display().to_string();

    // 1. Repo-root offline CLI graph discovers all 7 MVP bricks with their status, test_status=missing.
    let (code, offline_val, offline_err) = call_cli(&["graph", "--path", &root_str, "--json"])?;
    assert_eq!(code, ExitCode::SUCCESS, "stderr: {offline_err:?}");
    let offline_model: GraphModel = serde_json::from_value(offline_val.ok_or("missing stdout")?)?;
    assert_eq!(offline_model.mode, "offline");
    assert_no_forbidden_edges(&offline_model);
    for brick_name in [
        "render-retro",
        "input",
        "audio",
        "collision",
        "hud",
        "tween",
        "debug",
    ] {
        let node = offline_model
            .nodes
            .iter()
            .find(|n| n.id == format!("brick:{brick_name}@0.1.0"))
            .ok_or_else(|| format!("missing brick node {brick_name}"))?;
        let status = match brick_name {
            "render-retro" | "input" => "implemented",
            _ => "planned",
        };
        assert_eq!(node.status.as_deref(), Some(status));
        assert_eq!(node.test_status.as_deref(), Some("missing"));
    }

    // 2. Live linked_fight() session over JSON-RPC, MCP, and CLI (--connect + --connect --out).
    let session = SessionHandle::start(Recorded::new(linked_fight()?));
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?.to_string();
    let server_session = session.clone();
    let server_thread = thread::spawn(move || {
        let _ = jsonrpc::serve_listener(Some(&server_session), &listener);
    });

    // Empty dir -> runtime_only binding with live entity:* nodes and session.controls (no fabricated control:*).
    let empty_dir =
        std::env::temp_dir().join(format!("marrow_graph_parity_empty_{}", std::process::id()));
    let _ = fs::remove_dir_all(&empty_dir);
    fs::create_dir_all(&empty_dir)?;
    let empty_str = empty_dir.display().to_string();

    let rpc_empty = call_jsonrpc(&session, "graph", json!({ "path": empty_str }))?;
    let rpc_empty_model: GraphModel = serde_json::from_value(rpc_empty["result"].clone())?;
    assert_eq!(rpc_empty_model.mode, "live");
    assert_no_forbidden_edges(&rpc_empty_model);
    let live_info = rpc_empty_model
        .session
        .as_ref()
        .ok_or("missing live session info")?;
    assert_eq!(live_info.binding, "runtime_only");
    assert_eq!(live_info.state, "paused");
    assert!(
        rpc_empty_model
            .nodes
            .iter()
            .any(|n| n.kind == "entity" && n.name == "enemy")
    );
    assert!(
        !rpc_empty_model.nodes.iter().any(|n| n.kind == "control"),
        "runtime_only live graph must not fabricate control:* nodes"
    );
    assert!(
        live_info
            .controls
            .iter()
            .any(|c| c.address == "spawner/spawn")
    );

    // 3. Static-subset parity across offline CLI, live JSON-RPC, live MCP, and live CLI --connect on repo root.
    let rpc_root = call_jsonrpc(&session, "graph", json!({ "path": root_str }))?;
    let rpc_root_model: GraphModel = serde_json::from_value(rpc_root["result"].clone())?;
    let mcp_session = SessionHandle::start(Recorded::new(linked_fight()?));
    let mcp_root_val = call_mcp_graph(&mcp_session, json!({ "path": root_str }))?;
    let mcp_root_model: GraphModel = serde_json::from_value(mcp_root_val)?;
    let (cli_code, cli_live_val, cli_live_err) =
        call_cli(&["graph", "--connect", &addr, "--path", &root_str])?;
    assert_eq!(cli_code, ExitCode::SUCCESS, "stderr: {cli_live_err:?}");
    let cli_live_model: GraphModel = serde_json::from_value(cli_live_val.ok_or("missing stdout")?)?;

    let expected_static = static_subset(&offline_model);
    assert_eq!(static_subset(&rpc_root_model), expected_static);
    assert_eq!(static_subset(&mcp_root_model), expected_static);
    assert_eq!(static_subset(&cli_live_model), expected_static);
    assert_eq!(rpc_root_model, mcp_root_model);
    assert_eq!(rpc_root_model, cli_live_model);

    // 4. Client-local --connect --out writes all three files cleanly.
    let client_out =
        std::env::temp_dir().join(format!("marrow_graph_parity_out_{}", std::process::id()));
    let _ = fs::remove_dir_all(&client_out);
    let client_out_str = client_out.display().to_string();
    let (out_code, out_val, out_err) = call_cli(&[
        "graph",
        "--connect",
        &addr,
        "--path",
        &root_str,
        "--out",
        &client_out_str,
    ])?;
    assert_eq!(out_code, ExitCode::SUCCESS, "stderr: {out_err:?}");
    let out_summary = out_val.ok_or("missing out summary")?;
    assert_eq!(
        out_summary["files"],
        json!(["graph.json", "graph.html", "graph.mmd"])
    );
    let written_model: GraphModel =
        serde_json::from_str(&fs::read_to_string(client_out.join("graph.json"))?)?;
    assert_eq!(written_model, rpc_root_model);
    assert!(client_out.join("graph.html").is_file());
    assert!(client_out.join("graph.mmd").is_file());

    // 5. Literal JSON-RPC `out` and explicit `null` params are rejected with -32602 / graph.invalid_args.
    let forbidden_out = dir_tmp("rpc_out_rejected")?;
    for bad_params in [
        json!({ "path": root_str, "out": forbidden_out.display().to_string() }),
        json!({ "path": null }),
        json!({ "test_results": null }),
    ] {
        let rpc_err = call_jsonrpc(&session, "graph", bad_params.clone())?;
        assert_eq!(rpc_err["error"]["code"], -32602, "rpc: {rpc_err}");
        assert_eq!(
            rpc_err["error"]["data"]["code"], "graph.invalid_args",
            "rpc: {rpc_err}"
        );

        let mcp_session_err = SessionHandle::start(Recorded::new(linked_fight()?));
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "eng_graph", "arguments": bad_params }
        });
        let mut out = Vec::new();
        mcp::serve_stdio(
            Some(&mcp_session_err),
            Cursor::new(format!("{req}\n")),
            &mut out,
        )
        .map_err(|e| format!("{e:?}"))?;
        let mcp_resp: Value = serde_json::from_slice(&out)?;
        assert_eq!(mcp_resp["result"]["isError"], true, "mcp: {mcp_resp}");
        assert_eq!(
            mcp_resp["result"]["structuredContent"]["code"],
            "graph.invalid_args"
        );
    }
    assert!(
        !forbidden_out.exists(),
        "rejected live RPC `out` must not create files"
    );

    // 6. Live `graph` works in `Running` state over JSON-RPC.
    let resumed = call_jsonrpc(&session, "resume", json!({}))?;
    assert_eq!(resumed["result"]["state"], "running");
    let rpc_running = call_jsonrpc(&session, "graph", json!({ "path": empty_str }))?;
    assert_eq!(rpc_running["result"]["session"]["state"], "running");
    let _ = call_jsonrpc(&session, "pause", json!({}))?;

    // 7. Live `graph` works in transport-level `Failed` state over JSON-RPC and MCP.
    {
        use eng_brick::{GameManifest, NativeBrick, link};
        use eng_core::{SystemError, Tick};
        let fail_brick = NativeBrick::new(
            "fail/brick.toml",
            "name = \"fail-brick\"\nversion = \"1.0.0\"\n\n[systems.boom]\nphase = \"simulate\"\n",
            |brick| {
                brick.simulate("boom", |tick: Tick| {
                    if tick.0 >= 1 {
                        return Err(SystemError::new(
                            "system.failed",
                            "boom on tick 1",
                            "Fix the failing system.",
                        ));
                    }
                    Ok(())
                });
                Ok(())
            },
        )?;
        let game = GameManifest::parse("game.toml", "[bricks.fail-brick]\nversion = \"1.0.0\"\n")?;
        let failed_rt = link(&game, &[fail_brick])?.initialize()?;
        let failed_session = SessionHandle::start(Recorded::new(failed_rt));
        let step_err = call_jsonrpc(&failed_session, "step", json!({ "frames": 2 }))?;
        assert!(step_err.get("error").is_some(), "expected step failure");
        let rpc_failed = call_jsonrpc(&failed_session, "graph", json!({ "path": empty_str }))?;
        assert_eq!(rpc_failed["result"]["session"]["state"], "failed");

        let mcp_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "eng_graph", "arguments": { "path": empty_str } }
        });
        let mut mcp_out = Vec::new();
        mcp::serve_stdio(
            Some(&failed_session),
            Cursor::new(format!("{mcp_req}\n")),
            &mut mcp_out,
        )
        .map_err(|e| format!("{e:?}"))?;
        let mcp_failed: Value = serde_json::from_slice(&mcp_out)?;
        assert_eq!(mcp_failed["result"]["isError"], false);
        assert_eq!(
            mcp_failed["result"]["structuredContent"]["session"]["state"],
            "failed"
        );
    }

    // 8. Broken-project (`brick.invalid_manifest`) parity across offline CLI, JSON-RPC, and MCP.
    let broken_dir = dir_tmp("broken_parity")?;
    fs::create_dir_all(broken_dir.join("bricks/bad"))?;
    fs::write(
        broken_dir.join("bricks/bad/brick.toml"),
        "not = [valid toml",
    )?;
    let broken_str = broken_dir.display().to_string();

    let (b_code, b_stdout, b_stderr) = call_cli(&["graph", "--path", &broken_str, "--json"])?;
    assert_ne!(b_code, ExitCode::SUCCESS);
    assert!(b_stdout.is_none());
    let b_err = b_stderr.ok_or("missing broken CLI stderr")?;
    assert_eq!(b_err["code"], "brick.invalid_manifest");

    let rpc_broken = call_jsonrpc(&session, "graph", json!({ "path": broken_str }))?;
    assert_eq!(
        rpc_broken["error"]["data"], b_err,
        "JSON-RPC broken-project error must match CLI error in full"
    );

    let mcp_broken_session = SessionHandle::start(Recorded::new(linked_fight()?));
    let broken_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "eng_graph", "arguments": { "path": broken_str } }
    });
    let mut broken_mcp_out = Vec::new();
    mcp::serve_stdio(
        Some(&mcp_broken_session),
        Cursor::new(format!("{broken_req}\n")),
        &mut broken_mcp_out,
    )
    .map_err(|e| format!("{e:?}"))?;
    let mcp_broken_resp: Value = serde_json::from_slice(&broken_mcp_out)?;
    assert_eq!(mcp_broken_resp["result"]["isError"], true);
    assert_eq!(
        mcp_broken_resp["result"]["structuredContent"], b_err,
        "MCP broken-project error must match CLI error in full"
    );

    // Shut down live session cleanly.
    let (sd_code, _, sd_err) = call_cli(&["shutdown", "--connect", &addr])?;
    assert_eq!(sd_code, ExitCode::SUCCESS, "stderr: {sd_err:?}");
    let _ = server_thread.join();

    let _ = fs::remove_dir_all(&empty_dir);
    let _ = fs::remove_dir_all(&client_out);
    let _ = fs::remove_dir_all(&broken_dir);
    Ok(())
}

#[test]
fn lld04_proofs_five_test_cases_across_five_outputs_and_stepped_live_tick()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = dir_tmp("proof2_five_outputs")?;
    let out_dir = dir_tmp("proof2_out")?;
    for name in ["alpha", "beta", "gamma", "delta", "epsilon"] {
        fs::create_dir_all(dir.join(format!("bricks/{name}")))?;
    }
    fs::write(
        dir.join("game.toml"),
        "[bricks.alpha]\nversion = \"1.0.0\"\n[bricks.beta]\nversion = \"1.0.0\"\n[bricks.gamma]\nversion = \"1.0.0\"\n[bricks.delta]\nversion = \"2.0.0\"\n[bricks.epsilon]\nversion = \"1.0.0\"\n",
    )?;
    fs::write(
        dir.join("bricks/alpha/brick.toml"),
        "name = \"alpha\"\nversion = \"1.0.0\"\nstatus = \"implemented\"\n\n[events.Ping]\nfields = { n = \"i64\" }\n\n[controls.ping]\neffect = \"write\"\nevent = \"Ping\"\nparams = { n = \"i64\" }\n",
    )?;
    for (name, ver) in [
        ("beta", "1.0.0"),
        ("gamma", "1.0.0"),
        ("delta", "2.0.0"),
        ("epsilon", "1.0.0"),
    ] {
        fs::write(
            dir.join(format!("bricks/{name}/brick.toml")),
            format!("name = \"{name}\"\nversion = \"{ver}\"\nstatus = \"implemented\"\n"),
        )?;
    }

    let alpha_sha =
        eng_control::sha256::hex_digest(&fs::read(dir.join("bricks/alpha/brick.toml"))?);
    let beta_sha = eng_control::sha256::hex_digest(&fs::read(dir.join("bricks/beta/brick.toml"))?);
    let wrong_sha = "0".repeat(64);
    fs::create_dir_all(dir.join(".marrow"))?;
    fs::write(
        dir.join(".marrow/test-results.json"),
        json!({
            "schema_version": 1,
            "results": [
                { "brick": "alpha", "version": "1.0.0", "status": "passing", "manifest_sha256": alpha_sha },
                { "brick": "beta", "version": "1.0.0", "status": "failing", "manifest_sha256": beta_sha, "summary": "failed <script>&\" ] check" },
                { "brick": "gamma", "version": "1.0.0", "status": "passing", "manifest_sha256": wrong_sha },
                { "brick": "delta", "version": "1.0.0", "status": "failing", "manifest_sha256": wrong_sha }
            ]
        })
        .to_string(),
    )?;

    let dir_str = dir.display().to_string();
    let out_str = out_dir.display().to_string();

    // 1. CLI file output -> JSON, HTML, Mermaid.
    let (code, _, err) = call_cli(&["graph", "--path", &dir_str, "--out", &out_str])?;
    assert_eq!(code, ExitCode::SUCCESS, "stderr: {err:?}");
    let json_val: Value = serde_json::from_str(&fs::read_to_string(out_dir.join("graph.json"))?)?;
    let html = fs::read_to_string(out_dir.join("graph.html"))?;
    let mmd = fs::read_to_string(out_dir.join("graph.mmd"))?;

    // Check all 5 test-evidence cases in JSON, HTML, Mermaid, plus control usage="unknown".
    let check_five_cases_in_json = |val: &Value| -> Result<(), Box<dyn std::error::Error>> {
        let nodes = val["nodes"].as_array().ok_or("nodes array")?;
        let find = |id: &str| nodes.iter().find(|n| n["id"] == id).ok_or("missing node");
        assert_eq!(find("brick:alpha@1.0.0")?["test_status"], "passing");
        assert_eq!(find("brick:beta@1.0.0")?["test_status"], "failing");
        assert_eq!(
            find("brick:beta@1.0.0")?["summary"],
            "failed <script>&\" ] check"
        );
        assert_eq!(find("brick:gamma@1.0.0")?["test_status"], "stale");
        assert_eq!(find("brick:gamma@1.0.0")?["last_test_status"], "passing");
        assert_eq!(find("brick:delta@2.0.0")?["test_status"], "stale");
        assert_eq!(find("brick:delta@2.0.0")?["last_test_status"], "failing");
        assert_eq!(find("brick:epsilon@1.0.0")?["test_status"], "missing");
        assert_eq!(find("control:alpha@1.0.0/ping")?["usage"], "unknown");
        Ok(())
    };
    check_five_cases_in_json(&json_val)?;

    // HTML verifies all 5 badges + escaped hostile summary.
    assert!(html.contains("test-passing"));
    assert!(html.contains("test-failing"));
    assert!(html.contains("stale (was passing)"));
    assert!(html.contains("stale (was failing)"));
    assert!(html.contains("no test results"));
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;&amp;&quot; ] check"));

    // Mermaid verifies all 4 classes (covering all 5 cases).
    assert!(mmd.contains(":::passing"));
    assert!(mmd.contains(":::failing"));
    assert!(mmd.contains(":::stale"));
    assert!(mmd.contains(":::missing"));

    // 2. Stepped live session -> JSON-RPC and MCP both report session.tick == 3 and all 5 cases.
    let session = SessionHandle::start(Recorded::new(linked_fight()?));
    let step_resp = call_jsonrpc(&session, "step", json!({ "frames": 3 }))?;
    assert!(step_resp.get("error").is_none(), "{step_resp:?}");

    let rpc_resp = call_jsonrpc(&session, "graph", json!({ "path": dir_str }))?;
    assert!(rpc_resp.get("error").is_none(), "{rpc_resp:?}");
    let rpc_graph = &rpc_resp["result"];
    assert_eq!(rpc_graph["mode"], "live");
    assert_eq!(rpc_graph["session"]["tick"], 3);
    check_five_cases_in_json(rpc_graph)?;

    let mcp_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "eng_graph", "arguments": { "path": dir_str } }
    });
    let mut mcp_out = Vec::new();
    mcp::serve_stdio(
        Some(&session),
        Cursor::new(format!("{mcp_req}\n")),
        &mut mcp_out,
    )
    .map_err(|e| format!("{e:?}"))?;
    let mcp_resp: Value = serde_json::from_slice(&mcp_out)?;
    assert_eq!(mcp_resp["result"]["isError"], false);
    let mcp_graph = &mcp_resp["result"]["structuredContent"];
    assert_eq!(mcp_graph["mode"], "live");
    assert_eq!(mcp_graph["session"]["tick"], 3);
    check_five_cases_in_json(mcp_graph)?;
    assert_eq!(rpc_graph, mcp_graph);

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&out_dir);
    Ok(())
}

fn dir_tmp(label: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let p = std::env::temp_dir().join(format!(
        "marrow_graph_parity_{label}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    Ok(p)
}
