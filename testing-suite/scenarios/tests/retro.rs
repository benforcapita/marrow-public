//! `capture` with a real game: the files are real PNGs, and the CLI, JSON-RPC
//! and MCP write the same ones.

use std::fs;
use std::io::Cursor;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;

use eng_control::{Request, SessionHandle, jsonrpc, mcp};
use eng_core::FrameCount;
use eng_gpu::AdapterOverride;
use serde_json::{Value, json};
use testing_suite::retro;

type Failure = Box<dyn std::error::Error>;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Result<Self, Failure> {
        let path = std::env::temp_dir().join(format!("marrow-retro-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn suite(args: &[&str]) -> std::io::Result<std::process::Output> {
    Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .args(args)
        .output()
}

#[test]
fn the_suite_captures_a_game_as_files_that_another_reader_agrees_with() -> Result<(), Failure> {
    for (game, width, height) in [("flat", 320, 180), ("deep", 320, 240)] {
        captures(game, width, height).map_err(|error| format!("{game}: {error}"))?;
    }
    Ok(())
}

fn captures(game: &str, width: u32, height: u32) -> Result<(), Failure> {
    let folder = Folder::new(&format!("files-{game}"))?;
    let out = folder.0.display().to_string();
    let shot = suite(&["capture", "--game", game, "--frames", "2,60", "--out", &out])?;
    assert!(
        shot.status.success(),
        "{}",
        String::from_utf8_lossy(&shot.stderr)
    );
    let shots: Value = serde_json::from_slice(&shot.stdout)?;
    assert_eq!(
        (&shots["frames"][1]["width"], &shots["frames"][1]["height"]),
        (&json!(width), &json!(height))
    );

    let (mut runtime, session) =
        retro::open(game, AdapterOverride::Auto).map_err(|error| error.code)?;
    runtime
        .run(FrameCount(60))
        .map_err(|error| format!("{error:?}"))?;
    runtime.draw().map_err(|error| format!("{error:?}"))?;
    let raw = folder.0.join("raw");
    fs::write(&raw, session.picture()?.rgba)?;
    let decoder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../checks/decode_png.py");
    let decode = |png: &str| {
        Command::new("python3")
            .arg(&decoder)
            .arg(folder.0.join(png))
            .arg(&raw)
            .output()
    };
    let same = decode("frame-000060.png")?;
    assert!(
        same.status.success(),
        "{}",
        String::from_utf8_lossy(&same.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&same.stdout).trim(),
        format!("{width}x{height}")
    );
    assert!(
        !decode("frame-000002.png")?.status.success(),
        "tick 2 passed as tick 60"
    );
    Ok(())
}

#[test]
fn a_wrong_call_of_the_suite_fails_with_a_code() -> Result<(), Failure> {
    for (args, code) in [
        (
            &[
                "capture", "--game", "tall", "--frames", "2", "--out", "never",
            ][..],
            "capture.invalid_args",
        ),
        (
            &["capture", "--frames", "2", "--out", "never"],
            "capture.invalid_args",
        ),
        (
            &[
                "capture", "--game", "flat", "--frames", "two", "--out", "never",
            ],
            "capture.invalid_frames",
        ),
        (
            &[
                "capture", "--game", "flat", "--game", "flat", "--frames", "2", "--out", "never",
            ],
            "capture.invalid_args",
        ),
        (
            &[
                "capture", "--game", "flat", "--frames", "2", "--frames", "3", "--out", "never",
            ],
            "capture.invalid_args",
        ),
        (
            &[
                "capture", "--game", "flat", "--frames", "+2", "--out", "never",
            ],
            "capture.invalid_frames",
        ),
        (
            &["capture", "--game", "flat", "--frames", "2", "--out", ""],
            "capture.invalid_args",
        ),
        (
            &[
                "capture",
                "--game",
                "flat",
                "--frames",
                "2",
                "--out",
                "never",
                "--connect",
                "a:1",
            ],
            "capture.invalid_args",
        ),
        (
            &[
                "capture", "--game", "flat", "--frames", "1", "--out", "never",
            ],
            "platform.no_picture",
        ),
    ] {
        let output = suite(args)?;
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{args:?}"
        );
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["code"], code, "{args:?}");
    }
    // A host without a graphics adapter names that, not the arguments.
    let blind = Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .args([
            "capture", "--game", "flat", "--frames", "2", "--out", "never",
        ])
        .env("ENG_GPU_ADAPTER", "none")
        .output()?;
    let error: Value = serde_json::from_slice(&blind.stderr)?;
    assert_eq!(error["code"], "platform.no_adapter");
    // A game that does not exist is the first thing to fix, adapter or not.
    let unknown = Command::new(env!("CARGO_BIN_EXE_testing-suite"))
        .args([
            "capture", "--game", "tall", "--frames", "2", "--out", "never",
        ])
        .env("ENG_GPU_ADAPTER", "none")
        .output()?;
    let error: Value = serde_json::from_slice(&unknown.stderr)?;
    assert_eq!(error["code"], "capture.invalid_args");
    assert_eq!(unknown.status.code(), Some(2));
    let _ = fs::remove_dir("never");
    Ok(())
}

fn session() -> Result<SessionHandle, Failure> {
    let (runtime, session) =
        retro::open("flat", AdapterOverride::Auto).map_err(|error| error.code)?;
    Ok(SessionHandle::start_with_pictures(
        runtime,
        retro::camera(session),
    ))
}

/// The files of a capture, without the folder that they are in.
fn result(shots: &Value) -> Result<Vec<(Value, Vec<u8>)>, Failure> {
    let frames = shots["frames"]
        .as_array()
        .ok_or_else(|| format!("no frames: {shots}"))?;
    frames
        .iter()
        .map(|shot| {
            let path = Path::new(shot["path"].as_str().ok_or("no path")?);
            assert!(path.is_absolute());
            let mut shot = shot.clone();
            shot["path"] = json!(path.file_name().and_then(|name| name.to_str()));
            Ok((shot, fs::read(path)?))
        })
        .collect()
}

#[test]
fn every_way_to_ask_captures_the_same_files() -> Result<(), Failure> {
    let folder = Folder::new("parity")?;
    let out = |name: &str| folder.0.join(name).display().to_string();
    let frames = json!([2, 9]);

    let direct = session()?.dispatch(&Request::new(
        "capture",
        json!({ "frames": frames, "out": out("direct") }),
    ))?;
    let expected = result(&direct)?;
    assert_eq!(expected.len(), 2);

    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "capture", "params": { "frames": frames, "out": out("rpc") } });
    let mut answer = Vec::new();
    jsonrpc::serve_reader_writer(
        Some(&session()?),
        Cursor::new(format!("{call}\n")),
        &mut answer,
        false,
    )
    .map_err(|error| error.code)?;
    let answer: Value = serde_json::from_slice(&answer)?;
    assert_eq!(result(&answer["result"])?, expected);

    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": mcp::mcp_tool_name("capture"), "arguments": { "frames": frames, "out": out("mcp") },
    }});
    let mut answer = Vec::new();
    mcp::serve_stdio(
        Some(&session()?),
        Cursor::new(format!("{call}\n")),
        &mut answer,
    )
    .map_err(|error| error.code)?;
    let answer: Value = serde_json::from_slice(&answer)?;
    assert_eq!(result(&answer["result"]["structuredContent"])?, expected);

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?.to_string();
    let live = session()?;
    thread::spawn(move || jsonrpc::serve_listener(Some(&live), &listener));
    let (mut answer, mut problem) = (Vec::new(), Vec::new());
    let args = [
        "capture",
        "--frames",
        "2,9",
        "--out",
        &out("cli"),
        "--connect",
        &address,
    ];
    let exit = eng_cli::execute(args.map(Into::into), &mut answer, &mut problem);
    assert_eq!(String::from_utf8_lossy(&problem), "");
    assert_eq!(exit, ExitCode::SUCCESS);
    let answer: Value = serde_json::from_slice(&answer)?;
    assert_eq!(result(&answer)?, expected);
    Ok(())
}

/// A wrong call never opens a window, so this runs without a display.
#[test]
fn a_wrong_call_of_play_fails_with_a_code() -> Result<(), Failure> {
    for args in [
        &["play"][..],
        &["play", "--game", "tall"],
        &["play", "--game", "flat", "--game", "flat"],
        &["play", "--game", "flat", "--resize", "500"],
        &["play", "--game", "flat", "--resize", "0x300"],
        &["play", "--game", "flat", "--resize", "+5x300"],
        &["play", "--game", "flat", "--frames", "2"],
    ] {
        let output = suite(args)?;
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{args:?}"
        );
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["code"], "play.invalid_args", "{args:?}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_utf8_is_refused() -> Result<(), Failure> {
    use std::os::unix::ffi::OsStrExt;
    let broken = std::ffi::OsStr::from_bytes(b"fl\xffat");
    for (command, code) in [
        ("capture", "capture.invalid_args"),
        ("play", "play.invalid_args"),
    ] {
        for args in [&["--game".as_ref(), broken][..], &[broken, "flat".as_ref()]] {
            let output = Command::new(env!("CARGO_BIN_EXE_testing-suite"))
                .arg(command)
                .args(args)
                .output()?;
            let error: Value = serde_json::from_slice(&output.stderr)?;
            assert_eq!(error["code"], code, "{command} {args:?}");
            assert_eq!(output.status.code(), Some(2), "{command} {args:?}");
        }
    }
    Ok(())
}

/// Every command reads the same setting, so each refuses a wrong one the same way.
#[test]
fn a_wrong_adapter_setting_is_a_usage_error_for_every_command() -> Result<(), Failure> {
    for args in [
        &["--offscreen-check"][..],
        &["--manual-keyboard"],
        &["play", "--game", "flat"],
        &[
            "capture", "--game", "flat", "--frames", "2", "--out", "never",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_testing-suite"))
            .args(args)
            .env("ENG_GPU_ADAPTER", "bogus")
            .output()?;
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(
            error["code"], "platform.invalid_adapter_override",
            "{args:?}"
        );
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    Ok(())
}
