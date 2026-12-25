use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::dispatch::{Request, dispatch_offline};
use crate::error::EngineError;
use crate::schema::{command_input_schema_for_mode, command_specs};
use crate::session::SessionHandle;

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Converts a canonical `eng-control` command name (e.g. `brick.list`) into an
/// MCP-safe tool name (`eng_brick_list`).
pub fn mcp_tool_name(command: &str) -> String {
    format!("eng_{}", command.replace('.', "_"))
}

fn resolve_tool_command(tool_name: &str) -> Option<&'static str> {
    for spec in command_specs() {
        if spec.name == tool_name || mcp_tool_name(spec.name) == tool_name {
            return Some(spec.name);
        }
    }
    None
}

fn tool_definitions(session: Option<&SessionHandle>) -> Vec<Value> {
    command_specs()
        .iter()
        .filter(|spec| {
            if session.is_some() {
                spec.valid_states
                    .iter()
                    .any(|state| matches!(*state, "paused" | "running"))
            } else {
                spec.valid_states.contains(&"offline")
            }
        })
        .map(|spec| {
            json!({
                "name": mcp_tool_name(spec.name),
                "description": spec.description,
                "inputSchema": command_input_schema_for_mode(spec.name, session.is_some()),
            })
        })
        .collect()
}

fn write_line(writer: &mut impl Write, payload: &Value) -> Result<(), EngineError> {
    writeln!(writer, "{payload}")
        .and_then(|_| writer.flush())
        .map_err(|err| {
            EngineError::io("io.failed", err.to_string(), "Check the MCP output stream.")
        })
}

fn rpc_error(id: Value, code: i32, err: &EngineError) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": err.message,
            "data": err,
        }
    })
}

fn handle_tool_call(session: Option<&SessionHandle>, id: Value, params: &Value) -> (Value, bool) {
    let Some(obj) = params.as_object() else {
        let err = EngineError::usage(
            "mcp.invalid_params",
            "tools/call params must be a JSON object.",
            "Pass {\"name\": \"eng_<command>\", \"arguments\": {...}}.",
        );
        return (rpc_error(id, -32602, &err), false);
    };
    let Some(name) = obj.get("name").and_then(Value::as_str) else {
        let err = EngineError::usage(
            "mcp.invalid_params",
            "Missing string tool \"name\".",
            "Call tools/list to discover valid tool names.",
        );
        return (rpc_error(id, -32602, &err), false);
    };
    let Some(command) = resolve_tool_command(name) else {
        let err = EngineError::usage(
            "command.unknown",
            format!("Unknown command {name:?}."),
            "Call tools/list to discover valid tool names.",
        );
        return (rpc_error(id, -32602, &err), false);
    };
    let arguments = match obj.get("arguments") {
        None => json!({}),
        Some(v) if v.is_object() => v.clone(),
        Some(_) => {
            let err = EngineError::usage(
                "mcp.invalid_params",
                "tools/call \"arguments\" must be a JSON object.",
                "Pass a JSON object in \"arguments\".",
            );
            return (rpc_error(id, -32602, &err), false);
        }
    };
    let request = Request::new(command, arguments);
    let result = match session {
        Some(handle) => handle.dispatch(&request),
        None => dispatch_offline(&request),
    };
    match result {
        Ok(value) => {
            let text = serde_json::to_string(&value).unwrap_or_else(|_| "{}".into());
            let shutdown = command == "shutdown";
            (
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "structuredContent": value,
                        "isError": false,
                    }
                }),
                shutdown,
            )
        }
        Err(err) => (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": tool_error_result(&err),
            }),
            false,
        ),
    }
}

fn tool_error_result(err: &EngineError) -> Value {
    let structured = serde_json::to_value(err).unwrap_or_else(|_| json!({}));
    let text = serde_json::to_string(err).unwrap_or_else(|_| "{}".into());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": true,
    })
}

fn process_line(session: Option<&SessionHandle>, line: &str) -> (Option<Value>, bool) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return (None, false);
    }
    let parsed: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(err) => {
            let engine_err = EngineError::usage(
                "rpc.parse_error",
                format!("Invalid JSON: {err}"),
                "Send one valid JSON-RPC 2.0 MCP message per line.",
            );
            return (Some(rpc_error(Value::Null, -32700, &engine_err)), false);
        }
    };
    let Some(obj) = parsed.as_object() else {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "MCP message must be a JSON object.",
            "Send a valid JSON-RPC 2.0 request object.",
        );
        return (Some(rpc_error(Value::Null, -32600, &engine_err)), false);
    };
    let has_id = obj.contains_key("id");
    let id = obj.get("id").cloned().unwrap_or(Value::Null);
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "Missing or unsupported jsonrpc version.",
            "Set \"jsonrpc\": \"2.0\".",
        );
        return (Some(rpc_error(Value::Null, -32600, &engine_err)), false);
    }
    if has_id && !id.is_string() && !id.is_number() {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "MCP request \"id\" must be a string or number.",
            "Set \"id\" to a JSON string or number, or omit it for a notification.",
        );
        return (Some(rpc_error(Value::Null, -32600, &engine_err)), false);
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "Missing string \"method\" field.",
            "Set \"method\" to initialize, tools/list, or tools/call.",
        );
        return (Some(rpc_error(id, -32600, &engine_err)), false);
    };
    // JSON-RPC 2.0 / MCP notifications carry no "id" and must not receive any reply.
    if !has_id {
        return (None, false);
    }
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => {
            let result = json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "marrow-eng-control",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            });
            (
                Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
                false,
            )
        }
        "notifications/initialized" => (
            Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            false,
        ),
        "ping" => (
            Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
            false,
        ),
        "tools/list" => (
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions(session) }
            })),
            false,
        ),
        "tools/call" => {
            let (response, shutdown) = handle_tool_call(session, id, &params);
            (Some(response), shutdown)
        }
        other => {
            let err = EngineError::usage(
                "command.unknown",
                format!("Unknown MCP method {other:?}."),
                "Use initialize, tools/list, tools/call, or ping.",
            );
            (Some(rpc_error(id, -32601, &err)), false)
        }
    }
}

/// Serves line-delimited MCP JSON-RPC 2.0 over stdio (or any `BufRead`/`Write` pair).
pub fn serve_stdio(
    session: Option<&SessionHandle>,
    mut reader: impl BufRead,
    mut writer: impl Write,
) -> Result<(), EngineError> {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).map_err(|err| {
            EngineError::io("io.failed", err.to_string(), "Check the MCP input stream.")
        })?;
        if read == 0 {
            if let Some(handle) = session {
                let _ = handle.shutdown();
            }
            return Ok(());
        }
        let (response, shutdown) = match std::str::from_utf8(&buf) {
            Ok(line) => process_line(session, line),
            Err(err) => {
                let engine_err = EngineError::usage(
                    "rpc.parse_error",
                    format!("Invalid UTF-8 input: {err}"),
                    "Send valid UTF-8 JSON-RPC 2.0 MCP lines.",
                );
                (Some(rpc_error(Value::Null, -32700, &engine_err)), false)
            }
        };
        if let Some(payload) = response
            && write_line(&mut writer, &payload).is_err()
        {
            if let Some(handle) = session {
                let _ = handle.shutdown();
            }
            return Ok(());
        }
        if shutdown {
            return Ok(());
        }
    }
}
