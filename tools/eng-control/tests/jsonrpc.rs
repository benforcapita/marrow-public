use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Cursor, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use eng_brick::{GameManifest, NativeBrick, link, publish};
use eng_control::jsonrpc::Connection;
use eng_control::recording::Recorded;
use eng_control::{SessionHandle, jsonrpc};
use eng_core::InspectValue;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

publish!(Bump { amount: i64 });

struct Counter {
    total: i64,
}

fn counter_session() -> Result<SessionHandle, Box<dyn std::error::Error>> {
    let source = r#"
name = "counter"
version = "0.1.0"

[events.Bump]
fields = { amount = "i64" }

[controls.bump]
effect = "write"
event = "Bump"
params = { amount = "i64" }
"#;
    let native = NativeBrick::new("counter.toml", source, |_| Ok(()))?
        .exports::<Bump>()
        .writes::<Bump>("bump");
    let game_manifest =
        GameManifest::parse("game.toml", "[bricks.counter]\nversion = \"0.1.0\"\n")?;

    let mut linked = link(&game_manifest, &[native])?;
    linked.entity("counter", |kind| {
        kind.uses("counter")
            .at_start(Counter { total: 0 })
            .inspect_with(|c| BTreeMap::from([("total".into(), InspectValue::I64(c.total))]))
            .on::<Bump>(|c, bump, _| {
                c.total += bump.amount;
                Ok(())
            });
    });
    Ok(SessionHandle::start(Recorded::new(linked.initialize()?)))
}

#[test]
fn jsonrpc_stdio_handles_errors_controls_inspect_and_eof_shutdown()
-> Result<(), Box<dyn std::error::Error>> {
    let session = counter_session()?;
    let mut input: Vec<u8> = Vec::new();
    input.extend_from_slice(b"\xff\xfe\n");
    input.extend_from_slice(
        concat!(
            "{not json}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"unknown.cmd\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ctl\",\"params\":{\"address\":\"counter/bump\",\"tick\":1,\"params\":{\"amount\":\"bad\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"ctl\",\"params\":{\"address\":\"counter/bump\",\"tick\":1,\"params\":{\"amount\":5}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"step\",\"params\":{\"frames\":1}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"inspect\",\"params\":{\"kind\":\"counter\"}}\n",
        )
        .as_bytes(),
    );
    let mut output = Vec::new();
    jsonrpc::serve_reader_writer(Some(&session), Cursor::new(input), &mut output, true)?;

    let lines: Vec<Value> = String::from_utf8(output)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    // Non-UTF8 yields -32700 and keeps serving; ctl notification (omitted id) emits no reply.
    assert_eq!(lines.len(), 6);

    assert_eq!(lines[0]["error"]["code"], -32700);
    assert_eq!(lines[1]["error"]["code"], -32700);
    assert_eq!(lines[2]["error"]["code"], -32601);
    assert_eq!(lines[2]["error"]["data"]["code"], "command.unknown");
    assert_eq!(lines[3]["error"]["code"], -32602);
    assert_eq!(lines[3]["error"]["data"]["code"], "control.invalid_params");
    assert_eq!(lines[4]["result"]["frames"], 1);
    assert_eq!(lines[5]["result"]["entities"][0]["values"]["total"], 5);

    // EOF with shutdown_on_eof=true shut down the session cleanly.
    let after_eof = session
        .dispatch(&eng_control::Request::new("status", json!({})))
        .err();
    assert_eq!(
        after_eof.as_ref().map(|e| e.code.as_str()),
        Some("session.not_running")
    );
    Ok(())
}

#[test]
fn tcp_serves_back_to_back_single_request_clients() -> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start_empty()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let server = thread::spawn(move || jsonrpc::serve_listener(Some(&session), &listener));

    let methods = std::iter::repeat_n("status", 256).chain(["shutdown"]);
    for (id, method) in methods.enumerate() {
        let client = Connection::open(addr)?;
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        writeln!(
            &*client,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method})
        )?;
        let mut reader = BufReader::new(&*client);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let reply: Value = serde_json::from_str(&line)?;
        assert_eq!(reply["id"], id, "{reply}");
        assert_eq!(reply["result"]["tick"], 0, "{reply}");
        if method == "shutdown" {
            assert_eq!(reply["result"]["stopped"], true);
            assert_eq!(reader.read_line(&mut line)?, 0);
        }
    }
    server.join().map_err(|_panic| "server panicked")??;
    Ok(())
}

#[test]
fn tcp_busy_reply_allows_a_rival_to_finish_writing_without_blocking_handoff()
-> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start_empty()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let active = Connection::open(addr)?;
    let rival = Connection::open(addr)?;
    rival.set_read_timeout(Some(Duration::from_secs(5)))?;
    (&*rival).write_all(br#"{"jsonrpc":"2.0","#)?;
    let server = thread::spawn(move || jsonrpc::serve_listener(Some(&session), &listener));

    let mut reader = BufReader::new(&*rival);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let busy: Value = serde_json::from_str(&line)?;
    assert_eq!(busy["error"]["code"], -32001);
    assert_eq!(busy["error"]["data"]["code"], "session.busy");
    let eof = reader.read_line(&mut line);
    let idle = Connection::open(addr)?;
    idle.set_read_timeout(Some(Duration::from_secs(5)))?;
    line.clear();
    BufReader::new(&*idle).read_line(&mut line)?;
    let refused: Value = serde_json::from_str(&line)?;
    assert_eq!(refused["error"]["data"]["code"], "session.busy");
    let finish = (&*rival).write_all(b"\"id\":1,\"method\":\"shutdown\"}\n");

    drop(active);
    let next = Connection::open(addr)?;
    next.set_read_timeout(Some(Duration::from_secs(5)))?;
    writeln!(
        &*next,
        "{}",
        json!({"jsonrpc":"2.0","id":2,"method":"shutdown"})
    )?;
    line.clear();
    BufReader::new(&*next).read_line(&mut line)?;
    let reply: Value = serde_json::from_str(&line)?;
    assert_eq!(reply["id"], 2, "{reply}");
    assert_eq!(reply["result"]["stopped"], true, "{reply}");
    server.join().map_err(|_panic| "server panicked")??;
    finish?;
    assert_eq!(eof?, 0);
    Ok(())
}

fn busy_rival(addr: SocketAddr) -> Test<Connection> {
    let rival = Connection::open(addr)?;
    rival.set_nodelay(true)?;
    rival.set_read_timeout(Some(Duration::from_secs(5)))?;
    (&*rival).write_all(b"{")?;
    let mut reader = BufReader::new(&*rival);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let reply: Value = serde_json::from_str(&line)?;
    assert_eq!(reply["error"]["data"]["code"], "session.busy");
    assert_eq!(reader.read_line(&mut line)?, 0);
    Ok(rival)
}

fn with_full_drain(
    check: impl FnOnce(SocketAddr, Vec<Connection>, &mut Connection) -> Test,
) -> Test {
    const MAX_DRAINING_CLIENTS: usize = 64;
    let session = SessionHandle::start_empty()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let mut active = Connection::open(addr)?;
    active.set_read_timeout(Some(Duration::from_secs(5)))?;
    let server = thread::spawn(move || jsonrpc::serve_listener(Some(&session), &listener));

    let result = (0..MAX_DRAINING_CLIENTS)
        .map(|_| busy_rival(addr))
        .collect::<Test<Vec<_>>>()
        .and_then(|rivals| check(addr, rivals, &mut active));

    writeln!(&*active, "{}", json!({"jsonrpc":"2.0","method":"shutdown"}))?;
    server.join().map_err(|_panic| "server panicked")??;
    result
}

fn hand_off_session(addr: SocketAddr, active: &mut Connection) -> Test {
    active.shutdown(Shutdown::Write)?;
    assert_eq!((&**active).read(&mut [0])?, 0);
    *active = Connection::open(addr)?;
    active.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut client = &**active;
    writeln!(
        client,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"status"})
    )?;
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line)?;
    let reply: Value = serde_json::from_str(&line)?;
    assert_eq!(reply["result"]["tick"], 0, "{reply}");
    Ok(())
}

fn assert_evicted(mut rival: &TcpStream) -> Test {
    let error = match rival.write_all(b" ") {
        Err(error) => error,
        Ok(()) => {
            let mut fds = [PollFd::new(rival, PollFlags::empty())];
            let bound = Timespec::try_from(Duration::from_secs(2))?;
            if poll(&mut fds, Some(&bound))? == 0 {
                return Err("rival still open after eviction".into());
            }
            rival.write_all(b" ").err().ok_or("rival still writable")?
        }
    };
    match error.kind() {
        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset => Ok(()),
        _ => Err(error.into()),
    }
}

#[test]
fn tcp_busy_drain_keeps_partial_requests_and_releases_newline_and_eof() -> Test {
    with_full_drain(|addr, rivals, active| {
        let mut partial = &*rivals[0];
        let disconnected = &rivals[1];
        let mut complete = &*rivals[2];

        complete.write_all(b"}")?;
        disconnected.shutdown(Shutdown::Write)?;
        let _replacement = busy_rival(addr)?;
        hand_off_session(addr, active)?;
        partial.write_all(b" ")?;

        complete.write_all(b"\n")?;
        hand_off_session(addr, active)?;
        assert_evicted(complete)?;
        partial.write_all(b"}\n")?;
        Ok(())
    })
}

#[test]
fn tcp_busy_drain_evicts_only_the_oldest_on_the_65th_rival() -> Test {
    fn write_fragments(rivals: &[Connection]) -> Test {
        for fragment in [b" ", b"\t"] {
            for rival in rivals {
                (&**rival).write_all(fragment)?;
            }
        }
        Ok(())
    }

    with_full_drain(|addr, mut rivals, active| {
        hand_off_session(addr, active)?;
        write_fragments(&rivals)?;
        rivals.push(busy_rival(addr)?);
        hand_off_session(addr, active)?;
        assert_evicted(&rivals[0])?;
        write_fragments(&rivals[1..])
    })
}

#[test]
fn a_copy_of_a_disconnected_clients_socket_does_not_keep_the_session_busy()
-> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start_empty()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let server = thread::spawn(move || jsonrpc::serve_listener(Some(&session), &listener));

    let mut copies_in_spawned_processes = Vec::new();
    for method in ["status", "status", "shutdown"] {
        let client = Connection::open(addr)?;
        client.set_read_timeout(Some(Duration::from_secs(5)))?;
        copies_in_spawned_processes.push(client.try_clone()?);
        writeln!(
            &*client,
            "{}",
            json!({"jsonrpc": "2.0", "id": 1, "method": method})
        )?;
        let mut line = String::new();
        BufReader::new(&*client).read_line(&mut line)?;
        let reply: Value = serde_json::from_str(&line)?;
        assert_eq!(reply["result"]["tick"], 0, "{reply}");
    }
    server.join().map_err(|_panic| "server panicked")??;
    Ok(())
}

#[test]
fn tcp_client_disconnect_preserves_session_and_queued_controls()
-> Result<(), Box<dyn std::error::Error>> {
    let session = counter_session()?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;

    let server_session = session.clone();
    let server = thread::spawn(move || jsonrpc::serve_listener(Some(&server_session), &listener));

    // Client 1 queues a control for tick 1, receives ack, then disconnects.
    {
        let client1 = Connection::open(addr)?;
        writeln!(
            &*client1,
            "{}",
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "ctl",
                "params": { "address": "counter/bump", "tick": 1, "params": { "amount": 11 } }
            })
        )?;
        let mut reader = BufReader::new(&*client1);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let resp: Value = serde_json::from_str(&line)?;
        assert_eq!(resp["result"]["queued"], true);

        // While client1 is still connected, a second client is refused immediately with session.busy.
        let rival = Connection::open(addr)?;
        rival.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut rival_reader = BufReader::new(&*rival);
        let mut rival_line = String::new();
        rival_reader.read_line(&mut rival_line)?;
        let rival_resp: Value = serde_json::from_str(&rival_line)?;
        assert_eq!(rival_resp["error"]["data"]["code"], "session.busy");
    }

    // Client 2 steps, inspects the queued control's effect, and shuts down.
    {
        let client2 = Connection::open(addr)?;
        let mut writer = &*client2;
        let mut reader = BufReader::new(&*client2);

        for req in [
            json!({"jsonrpc": "2.0", "id": 2, "method": "step", "params": {"frames": 1}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "inspect", "params": {"kind": "counter"}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown", "params": {}}),
        ] {
            writeln!(writer, "{req}")?;
            writer.flush()?;
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let resp: Value = serde_json::from_str(&line)?;
            if req["id"] == 3 {
                assert_eq!(resp["result"]["entities"][0]["values"]["total"], 11);
            }
        }
    }

    server.join().map_err(|_panic| "server panicked")??;

    // Non-loopback bind addresses are rejected before opening a socket.
    let non_loopback = jsonrpc::serve_tcp(None, "0.0.0.0:0").err();
    assert_eq!(
        non_loopback.as_ref().map(|e| e.code.as_str()),
        Some("serve.invalid_args")
    );
    Ok(())
}

#[test]
fn jsonrpc_rejects_boolean_request_id_and_null_step_frames()
-> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start_empty()?;
    let input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":true,\"method\":\"status\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":\"str-1\",\"method\":\"status\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"step\",\"params\":{\"frames\":null}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"status\",\"params\":{}}\n",
    );
    let mut output = Vec::new();
    jsonrpc::serve_reader_writer(Some(&session), Cursor::new(input), &mut output, true)?;
    let lines: Vec<Value> = String::from_utf8(output)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 4);

    // Finding 04: boolean id returns -32600 with id: null; string id succeeds.
    assert_eq!(lines[0]["id"], Value::Null);
    assert_eq!(lines[0]["error"]["code"], -32600);
    assert_eq!(lines[0]["error"]["data"]["code"], "rpc.invalid_request");
    assert_eq!(lines[1]["id"], "str-1");
    assert_eq!(lines[1]["result"]["tick"], 0);

    // Finding 02: step with frames: null returns -32602 and leaves tick at 0.
    assert_eq!(lines[2]["id"], 2);
    assert_eq!(lines[2]["error"]["code"], -32602);
    assert_eq!(lines[2]["error"]["data"]["code"], "step.invalid_frames");
    assert_eq!(lines[3]["result"]["tick"], 0);
    Ok(())
}
