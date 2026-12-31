use std::ffi::OsString;
use std::io::Cursor;
use std::net::TcpListener;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use eng_control::recording::Recorded;
use eng_control::{SessionHandle, jsonrpc, mcp};
use serde_json::{Value, json};
use testing_suite::linked_fight;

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

fn invalid_cases() -> [(&'static str, u64, Value); 4] {
    [
        ("wrong_type", 1, json!({ "place": "42", "health": 9 })),
        ("missing_field", 1, json!({ "place": 42 })),
        (
            "extra_field",
            1,
            json!({ "place": 42, "health": 9, "extra": 1 }),
        ),
        ("past_tick", 0, json!({ "place": 42, "health": 9 })),
    ]
}

struct AdapterOutcome {
    discovered: Vec<String>,
    invalid_results: Vec<(&'static str, String, String)>,
    enemies_before_valid: usize,
    spawned_place: u64,
    spawned_health: i64,
}

fn run_cli_scenario() -> Result<AdapterOutcome, String> {
    let session = SessionHandle::start(Recorded::new(linked_fight()?));
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .to_string();
    let server_session = session.clone();
    let server = thread::spawn(move || jsonrpc::serve_listener(Some(&server_session), &listener));

    let (code, out, err) = call_cli(&["schema", "--target", "session", "--connect", &addr])?;
    assert_eq!(code, ExitCode::SUCCESS, "err={err:?}");
    let schema = out.ok_or("missing schema stdout")?;
    let discovered: Vec<String> = schema["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["address"].as_str().map(str::to_owned))
        .collect();

    let mut invalid_results = Vec::new();
    for (label, tick, params) in invalid_cases() {
        let tick_s = tick.to_string();
        let params_s = params.to_string();
        let (code, out, err) = call_cli(&[
            "ctl",
            "cap:spawning/spawn",
            "--tick",
            &tick_s,
            "--params",
            &params_s,
            "--connect",
            &addr,
        ])?;
        assert_eq!(code, ExitCode::from(2), "{label}: expected usage exit 2");
        assert!(out.is_none(), "{label}: stdout must be empty on error");
        let err = err.ok_or("missing cli error json")?;
        let err_code = err["code"].as_str().ok_or("missing error code")?.to_owned();
        let err_hint = err["hint"].as_str().ok_or("missing error hint")?.to_owned();
        invalid_results.push((label, err_code, err_hint));
    }

    let (code, before, err) = call_cli(&["inspect", "--connect", &addr])?;
    assert_eq!(code, ExitCode::SUCCESS, "err={err:?}");
    let before = before.ok_or("missing inspect stdout")?;
    let enemies_before_valid = before["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "enemy")
        .count();

    let (code, _, err) = call_cli(&[
        "ctl",
        "cap:spawning/spawn",
        "--tick",
        "1",
        "--params",
        r#"{"place":42,"health":9}"#,
        "--connect",
        &addr,
    ])?;
    assert_eq!(code, ExitCode::SUCCESS, "err={err:?}");

    let (code, _, err) = call_cli(&["step", "--frames", "1", "--connect", &addr])?;
    assert_eq!(code, ExitCode::SUCCESS, "err={err:?}");

    let (code, after, err) = call_cli(&["inspect", "--kind", "enemy", "--connect", &addr])?;
    assert_eq!(code, ExitCode::SUCCESS, "err={err:?}");
    let after = after.ok_or("missing inspect stdout")?;
    let spawned = &after["entities"][0]["values"];
    let spawned_place = spawned["place"].as_u64().ok_or("missing place")?;
    let spawned_health = spawned["health"].as_i64().ok_or("missing health")?;

    let (code, _, err) = call_cli(&["shutdown", "--connect", &addr])?;
    assert_eq!(code, ExitCode::SUCCESS, "err={err:?}");
    server
        .join()
        .map_err(|_panic| "server thread panicked")?
        .map_err(|e| format!("{e:?}"))?;

    Ok(AdapterOutcome {
        discovered,
        invalid_results,
        enemies_before_valid,
        spawned_place,
        spawned_health,
    })
}

fn run_jsonrpc_scenario() -> Result<AdapterOutcome, String> {
    let session = SessionHandle::start(Recorded::new(linked_fight()?));
    let schema = call_jsonrpc(&session, "schema", json!({ "target": "session" }))?;
    let discovered: Vec<String> = schema["result"]["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["address"].as_str().map(str::to_owned))
        .collect();

    let mut invalid_results = Vec::new();
    for (label, tick, params) in invalid_cases() {
        let invalid = call_jsonrpc(
            &session,
            "ctl",
            json!({
                "address": "cap:spawning/spawn",
                "tick": tick,
                "params": params
            }),
        )?;
        let invalid_code = invalid["error"]["data"]["code"]
            .as_str()
            .ok_or("missing rpc error code")?
            .to_owned();
        let invalid_hint = invalid["error"]["data"]["hint"]
            .as_str()
            .ok_or("missing rpc error hint")?
            .to_owned();
        invalid_results.push((label, invalid_code, invalid_hint));
    }

    let before = call_jsonrpc(&session, "inspect", json!({}))?;
    let enemies_before_valid = before["result"]["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "enemy")
        .count();

    let queued = call_jsonrpc(
        &session,
        "ctl",
        json!({
            "address": "cap:spawning/spawn",
            "tick": 1,
            "params": { "place": 42, "health": 9 }
        }),
    )?;
    assert_eq!(queued["result"]["queued"], true);

    let _ = call_jsonrpc(&session, "step", json!({ "frames": 1 }))?;
    let after = call_jsonrpc(&session, "inspect", json!({ "kind": "enemy" }))?;
    let spawned = &after["result"]["entities"][0]["values"];
    let spawned_place = spawned["place"].as_u64().ok_or("missing place")?;
    let spawned_health = spawned["health"].as_i64().ok_or("missing health")?;
    let _ = session.shutdown();

    Ok(AdapterOutcome {
        discovered,
        invalid_results,
        enemies_before_valid,
        spawned_place,
        spawned_health,
    })
}

fn run_mcp_scenario() -> Result<AdapterOutcome, String> {
    let session = SessionHandle::start(Recorded::new(linked_fight()?));
    let mut requests = vec![json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": mcp::mcp_tool_name("schema"), "arguments": { "target": "session" } }
    })];
    let cases = invalid_cases();
    for (idx, (_, tick, params)) in cases.iter().enumerate() {
        requests.push(json!({
            "jsonrpc": "2.0", "id": idx + 2, "method": "tools/call",
            "params": {
                "name": mcp::mcp_tool_name("ctl"),
                "arguments": {
                    "address": "cap:spawning/spawn",
                    "tick": tick,
                    "params": params
                }
            }
        }));
    }
    requests.extend([
        json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": { "name": mcp::mcp_tool_name("inspect"), "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": {
                "name": mcp::mcp_tool_name("ctl"),
                "arguments": {
                    "address": "cap:spawning/spawn",
                    "tick": 1,
                    "params": { "place": 42, "health": 9 }
                }
            }
        }),
        json!({
            "jsonrpc": "2.0", "id": 12, "method": "tools/call",
            "params": { "name": mcp::mcp_tool_name("step"), "arguments": { "frames": 1 } }
        }),
        json!({
            "jsonrpc": "2.0", "id": 13, "method": "tools/call",
            "params": { "name": mcp::mcp_tool_name("inspect"), "arguments": { "kind": "enemy" } }
        }),
    ]);

    let mut input = String::new();
    for req in requests {
        input.push_str(&req.to_string());
        input.push('\n');
    }
    let mut out = Vec::new();
    mcp::serve_stdio(Some(&session), Cursor::new(input), &mut out).map_err(|e| format!("{e:?}"))?;
    let text = String::from_utf8(out).map_err(|e| e.to_string())?;
    let responses: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    assert_eq!(responses.len(), 9);

    let discovered: Vec<String> = responses[0]["result"]["structuredContent"]["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["address"].as_str().map(str::to_owned))
        .collect();

    let mut invalid_results = Vec::new();
    for (idx, (label, _, _)) in cases.iter().enumerate() {
        let resp = &responses[idx + 1];
        assert_eq!(resp["result"]["isError"], true, "{label}");
        let invalid_code = resp["result"]["structuredContent"]["code"]
            .as_str()
            .ok_or("missing mcp error code")?
            .to_owned();
        let invalid_hint = resp["result"]["structuredContent"]["hint"]
            .as_str()
            .ok_or("missing mcp error hint")?
            .to_owned();
        invalid_results.push((*label, invalid_code, invalid_hint));
    }

    let enemies_before_valid = responses[5]["result"]["structuredContent"]["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["kind"] == "enemy")
        .count();

    assert_eq!(responses[6]["result"]["isError"], false);
    assert_eq!(responses[6]["result"]["structuredContent"]["queued"], true);
    assert_eq!(responses[7]["result"]["isError"], false);

    let spawned = &responses[8]["result"]["structuredContent"]["entities"][0]["values"];
    let spawned_place = spawned["place"].as_u64().ok_or("missing place")?;
    let spawned_health = spawned["health"].as_i64().ok_or("missing health")?;

    Ok(AdapterOutcome {
        discovered,
        invalid_results,
        enemies_before_valid,
        spawned_place,
        spawned_health,
    })
}

#[test]
fn fixture_control_discovery_invocation_inspection_and_errors_match_across_adapters()
-> Result<(), String> {
    let cli = run_cli_scenario()?;
    let rpc = run_jsonrpc_scenario()?;
    let mcp_out = run_mcp_scenario()?;

    assert_eq!(cli.discovered, vec!["cap:spawning/spawn", "spawner/spawn"]);
    assert_eq!(cli.discovered, rpc.discovered);
    assert_eq!(cli.discovered, mcp_out.discovered);

    assert_eq!(cli.invalid_results.len(), 4);
    for (label, code, hint) in &cli.invalid_results {
        assert_eq!(code, "control.invalid_params", "{label}");
        assert!(!hint.is_empty(), "{label}");
    }
    assert_eq!(cli.invalid_results, rpc.invalid_results);
    assert_eq!(cli.invalid_results, mcp_out.invalid_results);

    assert_eq!(cli.enemies_before_valid, 0);
    assert_eq!(rpc.enemies_before_valid, 0);
    assert_eq!(mcp_out.enemies_before_valid, 0);

    assert_eq!((cli.spawned_place, cli.spawned_health), (42, 9));
    assert_eq!((rpc.spawned_place, rpc.spawned_health), (42, 9));
    assert_eq!((mcp_out.spawned_place, mcp_out.spawned_health), (42, 9));
    Ok(())
}
