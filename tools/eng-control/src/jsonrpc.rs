use std::collections::VecDeque;
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::ops::Deref;
use std::sync::{Arc, Weak};
use std::thread;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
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

/// A client's connection to [`serve_listener`]. Dropping it disconnects at once.
///
/// Closing a plain [`TcpStream`] disconnects only when the last copy of its
/// file descriptor closes. A process that is being spawned holds a copy until
/// it starts its program, and the server cannot tell that from an idle client.
pub struct Connection(TcpStream);

impl Connection {
    #[expect(
        clippy::disallowed_methods,
        reason = "the one caller, whose drop shuts the connection down"
    )]
    pub fn open(addr: impl ToSocketAddrs) -> std::io::Result<Self> {
        TcpStream::connect(addr).map(Self)
    }
}

impl Deref for Connection {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.0
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

struct ActiveClient {
    socket: Weak<TcpStream>,
    worker: thread::JoinHandle<bool>,
}

impl ActiveClient {
    fn connected(&self) -> bool {
        let Some(socket) = self.socket.upgrade() else {
            return false;
        };
        let events = PollFlags::RDNORM;
        let closed = PollFlags::HUP | PollFlags::ERR;
        #[cfg(any(
            target_os = "linux",
            target_os = "android",
            target_os = "freebsd",
            target_os = "illumos"
        ))]
        let (events, closed) = (events | PollFlags::RDHUP, closed | PollFlags::RDHUP);
        let mut fds = [PollFd::new(socket.as_ref(), events)];
        poll(&mut fds, Some(&Timespec::default())).is_err() || !fds[0].revents().intersects(closed)
    }
}

fn accept_client(
    listener: &TcpListener,
    draining: &mut VecDeque<TcpStream>,
) -> std::io::Result<TcpStream> {
    while !draining.is_empty() {
        let mut fds = vec![PollFd::new(listener, PollFlags::RDNORM)];
        fds.extend(draining.iter().map(|s| PollFd::new(s, PollFlags::RDNORM)));
        poll(&mut fds, None)?;
        let incoming = !fds[0].revents().is_empty();
        let mut buffer = [0; 8192];
        draining.retain_mut(|stream| match stream.read(&mut buffer) {
            Ok(n) => n > 0 && !buffer[..n].contains(&b'\n'),
            Err(err) => matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        });
        if incoming {
            break;
        }
    }
    listener.accept().map(|(stream, _)| stream)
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
    const MAX_DRAINING_CLIENTS: usize = 64;
    let local_addr = listener.local_addr().ok();
    let mut active: Option<ActiveClient> = None;
    let mut draining = VecDeque::new();

    loop {
        let stream = match accept_client(listener, &mut draining) {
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
                if let Some(client) = active {
                    let _ = client.worker.join();
                }
                return Err(EngineError::io(
                    "io.failed",
                    err.to_string(),
                    "Check the listening TCP socket and process file descriptor limit.",
                ));
            }
        };
        if active.as_ref().is_some_and(ActiveClient::connected) {
            let err = EngineError::session_state(
                "session.busy",
                "Another JSON-RPC client is already connected.",
                "Disconnect the active client before connecting another.",
            );
            let reply = error_response(Value::Null, err.jsonrpc_code(), &err);
            if write_line(&mut BufWriter::new(&stream), &reply).is_ok()
                && stream.shutdown(Shutdown::Write).is_ok()
                && stream.set_nonblocking(true).is_ok()
            {
                if draining.len() == MAX_DRAINING_CLIENTS {
                    draining.pop_front();
                }
                draining.push_back(stream);
            }
            continue;
        }
        if let Some(client) = active.take()
            && matches!(client.worker.join(), Ok(true))
        {
            break;
        }
        let stream = Arc::new(stream);
        let socket = Arc::downgrade(&stream);
        let client_session = session.cloned();
        let worker = thread::spawn(move || {
            let reader = BufReader::new(stream.as_ref());
            let writer = BufWriter::new(stream.as_ref());
            let stopped = matches!(
                serve_reader_writer(client_session.as_ref(), reader, writer, false),
                Ok(true)
            );
            drop(stream);
            if stopped && let Some(addr) = local_addr {
                let _ = Connection::open(addr);
            }
            stopped
        });
        active = Some(ActiveClient { socket, worker });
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
