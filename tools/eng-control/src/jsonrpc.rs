use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde_json::{Value, json};

use crate::dispatch::{Request, dispatch_offline};
use crate::error::EngineError;
use crate::session::SessionHandle;

fn write_line(writer: &mut impl Write, payload: &Value) -> Result<(), EngineError> {
    writeln!(writer, "{payload}")
        .and_then(|_| writer.flush())
        .map_err(|err| {
            EngineError::io(
                "io.failed",
                err.to_string(),
                "Check the JSON-RPC output stream.",
            )
        })
}

fn error_response(id: Value, rpc_code: i32, err: &EngineError) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": rpc_code,
            "message": err.message,
            "data": err,
        }
    })
}

fn process_line(session: Option<&SessionHandle>, line: &str) -> (Option<Value>, bool) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return (None, false);
    }
    let parsed: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(err) => {
            let engine_err = EngineError::usage(
                "rpc.parse_error",
                format!("Invalid JSON: {err}"),
                "Send one valid JSON-RPC 2.0 object per line.",
            );
            return (
                Some(error_response(Value::Null, -32700, &engine_err)),
                false,
            );
        }
    };
    let Some(obj) = parsed.as_object() else {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "JSON-RPC request must be a JSON object.",
            "Send {\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"...\",\"params\":{}}.",
        );
        return (
            Some(error_response(Value::Null, -32600, &engine_err)),
            false,
        );
    };
    let id = obj.get("id").cloned();
    if let Some(ref req_id) = id
        && !(req_id.is_string() || req_id.is_number() || req_id.is_null())
    {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "JSON-RPC request \"id\" must be a string, number, or null.",
            "Set \"id\" to a JSON string, number, or null, or omit it for a notification.",
        );
        return (
            Some(error_response(Value::Null, -32600, &engine_err)),
            false,
        );
    }
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "Missing or unsupported jsonrpc version.",
            "Set \"jsonrpc\": \"2.0\".",
        );
        return (
            Some(error_response(
                id.unwrap_or(Value::Null),
                -32600,
                &engine_err,
            )),
            false,
        );
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        let engine_err = EngineError::usage(
            "rpc.invalid_request",
            "Missing string \"method\" field.",
            "Set \"method\" to a canonical eng-control command name.",
        );
        return (
            Some(error_response(
                id.unwrap_or(Value::Null),
                -32600,
                &engine_err,
            )),
            false,
        );
    };
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
    let request = Request::new(method, params);
    let result = match session {
        Some(handle) => handle.dispatch(&request),
        None => dispatch_offline(&request),
    };
    let shutdown = method == "shutdown" && result.is_ok();
    let Some(id) = id else {
        return (None, shutdown);
    };
    let response = match result {
        Ok(value) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": value,
        }),
        Err(err) => error_response(id, err.jsonrpc_code(), &err),
    };
    (Some(response), shutdown)
}

/// Serves line-delimited JSON-RPC 2.0 over a single stream (such as stdio).
///
/// When `shutdown_on_eof` is true (stdio), closing the input stream shuts down
/// the live session cleanly after any in-progress tick finishes.
pub fn serve_reader_writer(
    session: Option<&SessionHandle>,
    mut reader: impl BufRead,
    mut writer: impl Write,
    shutdown_on_eof: bool,
) -> Result<bool, EngineError> {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let read = reader.read_until(b'\n', &mut buf).map_err(|err| {
            EngineError::io(
                "io.failed",
                err.to_string(),
                "Check the JSON-RPC input stream.",
            )
        })?;
        if read == 0 {
            if shutdown_on_eof && let Some(handle) = session {
                let _ = handle.shutdown();
            }
            return Ok(false);
        }
        let (response, shutdown) = match std::str::from_utf8(&buf) {
            Ok(line) => process_line(session, line),
            Err(err) => {
                let engine_err = EngineError::usage(
                    "rpc.parse_error",
                    format!("Invalid UTF-8 input: {err}"),
                    "Send valid UTF-8 JSON-RPC 2.0 lines.",
                );
                (
                    Some(error_response(Value::Null, -32700, &engine_err)),
                    false,
                )
            }
        };
        if let Some(payload) = response
            && write_line(&mut writer, &payload).is_err()
        {
            if shutdown_on_eof && let Some(handle) = session {
                let _ = handle.shutdown();
            }
            return Ok(shutdown);
        }
        if shutdown {
            return Ok(true);
        }
    }
}

/// Serves line-delimited JSON-RPC 2.0 over an already-bound TCP listener.
///
/// Disconnecting a client drops only that socket; the session and any
/// acknowledged queued controls remain intact for the next client until
/// `shutdown` is requested. A second concurrent client is immediately refused
/// with `session.busy` instead of blocking behind an idle client.
pub fn serve_listener(
    session: Option<&SessionHandle>,
    listener: &TcpListener,
) -> Result<(), EngineError> {
    let busy = Arc::new(AtomicBool::new(false));
    let shutdown = Arc::new(AtomicBool::new(false));
    let local_addr = listener.local_addr().ok();
    let mut active_thread: Option<thread::JoinHandle<()>> = None;

    for incoming in listener.incoming() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let stream = match incoming {
            Ok(stream) => stream,
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::Interrupted
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::ConnectionReset
                ) =>
            {
                continue;
            }
            Err(err) => {
                if let Some(handle) = active_thread.take() {
                    let _ = handle.join();
                }
                return Err(EngineError::io(
                    "io.failed",
                    err.to_string(),
                    "Check the listening TCP socket and process file descriptor limit.",
                ));
            }
        };
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            let mut writer = BufWriter::new(stream);
            let err = EngineError::session_state(
                "session.busy",
                "Another JSON-RPC client is already connected.",
                "Disconnect the active client before connecting another.",
            );
            let _ = write_line(
                &mut writer,
                &error_response(Value::Null, err.jsonrpc_code(), &err),
            );
            continue;
        }
        if shutdown.load(Ordering::Acquire) {
            busy.store(false, Ordering::Release);
            break;
        }
        if let Some(handle) = active_thread.take() {
            let _ = handle.join();
        }
        let Ok(write_stream) = stream.try_clone() else {
            busy.store(false, Ordering::Release);
            continue;
        };
        let client_session = session.cloned();
        let busy_flag = Arc::clone(&busy);
        let shutdown_flag = Arc::clone(&shutdown);
        let wake_addr = local_addr;
        active_thread = Some(thread::spawn(move || {
            let reader = BufReader::new(stream);
            let writer = BufWriter::new(write_stream);
            // Treat per-client socket errors (such as ECONNRESET) as a disconnect
            // so the live session and queued controls stay intact for the next client.
            let stopped = matches!(
                serve_reader_writer(client_session.as_ref(), reader, writer, false),
                Ok(true)
            );
            if stopped {
                shutdown_flag.store(true, Ordering::Release);
            }
            busy_flag.store(false, Ordering::Release);
            if stopped && let Some(addr) = wake_addr {
                let _ = TcpStream::connect(addr);
            }
        }));
    }
    if let Some(handle) = active_thread.take() {
        let _ = handle.join();
    }
    Ok(())
}

/// Binds a loopback `addr` and serves JSON-RPC 2.0 until `shutdown`.
///
/// Rejects non-loopback addresses so unauthenticated remote peers cannot invoke
/// project scaffolding or session controls.
pub fn serve_tcp(session: Option<&SessionHandle>, addr: &str) -> Result<(), EngineError> {
    let resolved: Vec<SocketAddr> = addr
        .to_socket_addrs()
        .map_err(|err| {
            EngineError::usage(
                "serve.invalid_args",
                format!("Invalid listen address {addr:?}: {err}"),
                "Pass a loopback host:port (for example 127.0.0.1:0 or localhost:7777).",
            )
        })?
        .collect();
    if resolved.is_empty() || !resolved.iter().all(|s| s.ip().is_loopback()) {
        return Err(EngineError::usage(
            "serve.invalid_args",
            format!("Refusing to bind non-loopback address {addr:?}."),
            "Bind to a loopback address such as 127.0.0.1:<port> or [::1]:<port>.",
        ));
    }
    let listener = TcpListener::bind(&resolved[..]).map_err(|err| {
        EngineError::io(
            "io.failed",
            format!("Failed to bind {addr}: {err}"),
            "Pass a free loopback host:port address (for example 127.0.0.1:0).",
        )
    })?;
    if let Ok(bound) = listener.local_addr() {
        let _ = writeln!(
            std::io::stderr(),
            "{}",
            json!({ "listening": bound.to_string() })
        );
    }
    serve_listener(session, &listener)
}
