use std::io::Cursor;

use eng_control::{SessionHandle, mcp};
use serde_json::{Value, json};

#[test]
fn mcp_initialize_lists_tools_dispatches_calls_and_maps_errors()
-> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start_empty()?;
    let mut input: Vec<u8> = Vec::new();
    input.extend_from_slice(b"\xff\xfe\n");
    input.extend_from_slice(
        concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{},\"clientInfo\":{\"name\":\"test\",\"version\":\"1.0\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/cancelled\",\"params\":{\"requestId\":99}}\n",
            "{\"jsonrpc\":\"1.0\",\"id\":99,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_step\",\"arguments\":{\"frames\":1}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_status\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_step\",\"arguments\":{\"frames\":2}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_ctl\",\"arguments\":{\"address\":\"missing/control\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_no_such_tool\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_graph\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"tools/call\",\"params\":{\"name\":\"eng_graph\",\"arguments\":{\"out\":\"/tmp/should_fail\"}}}\n",
        )
        .as_bytes(),
    );
    let mut output = Vec::new();
    mcp::serve_stdio(Some(&session), Cursor::new(input), &mut output)?;

    let lines: Vec<Value> = String::from_utf8(output)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    // Non-UTF8 yields -32700 and keeps serving; two notifications produce no response -> 10 responses total.
    assert_eq!(lines.len(), 10);

    assert_eq!(lines[0]["error"]["code"], -32700);
    assert_eq!(lines[1]["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(lines[2]["error"]["code"], -32600);
    let tools = lines[3]["result"]["tools"]
        .as_array()
        .ok_or("missing tools")?;
    assert!(tools.iter().any(|t| t["name"] == "eng_ctl"));
    assert!(tools.iter().any(|t| t["name"] == "eng_graph"));
    assert!(tools.iter().any(|t| t["name"] == "eng_record"));
    assert!(tools.iter().any(|t| t["name"] == "eng_replay"));
    assert!(tools.iter().any(|t| t["name"] == "eng_inspect"));
    assert!(tools.iter().any(|t| t["name"] == "eng_schema"));
    let eng_graph = tools
        .iter()
        .find(|t| t["name"] == "eng_graph")
        .ok_or("missing eng_graph tool")?;
    assert!(eng_graph["inputSchema"]["properties"].get("out").is_none());
    // Offline-only commands are excluded from a live MCP session's tool list.
    assert!(!tools.iter().any(|t| t["name"] == "eng_new"));
    assert!(!tools.iter().any(|t| t["name"] == "eng_brick_new"));
    assert!(!tools.iter().any(|t| t["name"] == "eng_serve"));
    // Finding 03: live MCP advertises the 10000-frame cap on eng_run.frames.
    let eng_run = tools
        .iter()
        .find(|t| t["name"] == "eng_run")
        .ok_or("missing eng_run tool")?;
    assert_eq!(
        eng_run["inputSchema"]["properties"]["frames"]["maximum"],
        eng_control::session::MAX_STEP_FRAMES
    );
    // eng_record and eng_replay tell an agent their arguments.
    let eng_record = tools
        .iter()
        .find(|t| t["name"] == "eng_record")
        .ok_or("missing eng_record tool")?;
    assert_eq!(eng_record["inputSchema"]["required"], json!(["out"]));
    let eng_replay = tools
        .iter()
        .find(|t| t["name"] == "eng_replay")
        .ok_or("missing eng_replay tool")?;
    assert_eq!(eng_replay["inputSchema"]["required"], json!(["file"]));
    assert!(eng_replay["inputSchema"]["properties"]["until"].is_object());

    assert_eq!(lines[4]["result"]["isError"], false);
    assert_eq!(lines[4]["result"]["structuredContent"]["state"], "paused");
    assert_eq!(lines[4]["result"]["structuredContent"]["tick"], 0);

    assert_eq!(lines[5]["result"]["isError"], false);
    assert_eq!(lines[5]["result"]["structuredContent"]["frames"], 2);

    assert_eq!(lines[6]["result"]["isError"], true);
    assert_eq!(
        lines[6]["result"]["structuredContent"]["code"],
        "control.unknown"
    );
    assert!(
        lines[6]["result"]["structuredContent"]["hint"]
            .as_str()
            .is_some_and(|h| !h.is_empty())
    );

    // Unknown tool returns JSON-RPC Invalid Params (-32602).
    assert_eq!(lines[7]["error"]["code"], -32602);
    assert_eq!(lines[7]["error"]["data"]["code"], "command.unknown");

    // Live eng_graph succeeds and returns structured GraphModel JSON.
    assert_eq!(lines[8]["result"]["isError"], false);
    assert_eq!(lines[8]["result"]["structuredContent"]["mode"], "live");
    assert_eq!(
        lines[8]["result"]["structuredContent"]["session"]["state"],
        "paused"
    );

    // Live eng_graph rejects `out` with graph.invalid_args.
    assert_eq!(lines[9]["result"]["isError"], true);
    assert_eq!(
        lines[9]["result"]["structuredContent"]["code"],
        "graph.invalid_args"
    );
    Ok(())
}
