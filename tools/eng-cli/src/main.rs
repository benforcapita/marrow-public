use std::ffi::OsString;
use std::io::{self, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

use eng_control::{EngineError, Request, SessionHandle, dispatch_offline, jsonrpc};
use serde_json::{Value, json};

fn run_usage() -> EngineError {
    EngineError::usage(
        "run.invalid_args",
        "Invalid run arguments",
        "Use eng run --headless --frames N.",
    )
}

fn parse_frames(value: Option<OsString>) -> Result<u64, EngineError> {
    let raw = value
        .as_deref()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    if !raw.is_empty()
        && raw.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = raw.parse()
    {
        return Ok(n);
    }
    Err(EngineError::usage(
        "run.invalid_frames",
        format!("Invalid --frames value: {raw}"),
        format!(
            "Pass --frames with a decimal integer from 0 to {}.",
            u64::MAX
        ),
    ))
}

fn next_str(args: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<String, EngineError> {
    args.next()
        .and_then(|v| v.into_string().ok())
        .ok_or_else(|| {
            EngineError::usage(
                "project.invalid_args",
                format!("Missing value for {flag}."),
                format!("Pass a valid UTF-8 value after {flag}."),
            )
        })
}

fn parse_run(mut args: impl Iterator<Item = OsString>) -> Result<Request, EngineError> {
    let mut headless = false;
    let mut frames = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--headless") if !headless => headless = true,
            Some("--frames") if frames.is_none() => {
                frames = Some(parse_frames(args.next())?);
            }
            _ => return Err(run_usage()),
        }
    }
    if !headless {
        return Err(run_usage());
    }
    let frames = frames.ok_or_else(|| {
        EngineError::usage(
            "run.invalid_frames",
            "Missing frame count",
            "Pass --frames with a non-negative integer.",
        )
    })?;
    Ok(Request::new(
        "run",
        json!({ "headless": true, "frames": frames }),
    ))
}

fn parse_new(mut args: impl Iterator<Item = OsString>) -> Result<Request, EngineError> {
    let mut path: Option<String> = None;
    let mut name: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--name") if name.is_none() => name = Some(next_str(&mut args, "--name")?),
            Some(other) if !other.starts_with('-') && path.is_none() => path = Some(other.into()),
            _ => {
                return Err(EngineError::usage(
                    "project.invalid_args",
                    "Invalid arguments for `eng new`.",
                    "Use `eng new <path> [--name <kebab-name>]`.",
                ));
            }
        }
    }
    let path = path.ok_or_else(|| {
        EngineError::usage(
            "project.invalid_args",
            "Missing project path.",
            "Use `eng new <path> [--name <kebab-name>]`.",
        )
    })?;
    let inferred = Path::new(&path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_owned();
    let name = name.unwrap_or(inferred);
    Ok(Request::new("new", json!({ "path": path, "name": name })))
}

fn parse_brick(mut args: impl Iterator<Item = OsString>) -> Result<Request, EngineError> {
    match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("new") => {
            let mut name: Option<String> = None;
            let mut path: Option<String> = None;
            let mut provides: Vec<String> = Vec::new();
            while let Some(arg) = args.next() {
                match arg.to_str() {
                    Some("--path") if path.is_none() => path = Some(next_str(&mut args, "--path")?),
                    Some("--provides") => provides.push(next_str(&mut args, "--provides")?),
                    Some(other) if !other.starts_with('-') && name.is_none() => {
                        name = Some(other.into());
                    }
                    _ => {
                        return Err(EngineError::usage(
                            "project.invalid_args",
                            "Invalid arguments for `eng brick new`.",
                            "Use `eng brick new <name> [--path <dir>] [--provides <cap>]`.",
                        ));
                    }
                }
            }
            let name = name.ok_or_else(|| {
                EngineError::usage(
                    "project.invalid_args",
                    "Missing brick name.",
                    "Use `eng brick new <name> [--path <dir>] [--provides <cap>]`.",
                )
            })?;
            let mut params = json!({ "name": name, "provides": provides });
            if let Some(path) = path {
                params["path"] = Value::String(path);
            }
            Ok(Request::new("brick.new", params))
        }
        Some("list") => parse_path_only("brick.list", args),
        _ => Err(EngineError::usage(
            "command.unknown",
            "Unknown `brick` subcommand.",
            "Use `eng brick new` or `eng brick list`.",
        )),
    }
}

fn parse_path_only(
    command: &str,
    mut args: impl Iterator<Item = OsString>,
) -> Result<Request, EngineError> {
    let mut path: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--path") if path.is_none() => path = Some(next_str(&mut args, "--path")?),
            _ => {
                return Err(EngineError::usage(
                    "project.invalid_args",
                    format!("Invalid arguments for `{command}`."),
                    "Pass optional `--path <dir>`.",
                ));
            }
        }
    }
    let params = match path {
        Some(path) => json!({ "path": path }),
        None => json!({}),
    };
    Ok(Request::new(command, params))
}

fn parse_schema(mut args: impl Iterator<Item = OsString>) -> Result<Request, EngineError> {
    let mut target: Option<String> = None;
    let mut path: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--target") if target.is_none() => {
                target = Some(next_str(&mut args, "--target")?);
            }
            Some("--path") if path.is_none() => path = Some(next_str(&mut args, "--path")?),
            _ => {
                return Err(EngineError::usage(
                    "schema.invalid_target",
                    "Invalid arguments for `eng schema`.",
                    "Use `eng schema [--target commands|project|session] [--path <dir>]`.",
                ));
            }
        }
    }
    let mut params = json!({});
    if let Some(target) = target {
        params["target"] = Value::String(target);
    }
    if let Some(path) = path {
        params["path"] = Value::String(path);
    }
    Ok(Request::new("schema", params))
}

enum CliAction {
    Command(Request),
    ServeStdio,
    ServeTcp(String),
}

fn parse_serve(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut stdio = false;
    let mut listen: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--stdio") if !stdio => stdio = true,
            Some("--listen") if listen.is_none() => {
                listen = Some(next_str(&mut args, "--listen")?);
            }
            _ => {
                return Err(EngineError::usage(
                    "serve.invalid_args",
                    "Invalid arguments for `eng serve`.",
                    "Use `eng serve --stdio` or `eng serve --listen <host:port>`.",
                ));
            }
        }
    }
    match (stdio, listen) {
        (true, Some(_)) => Err(EngineError::usage(
            "serve.invalid_args",
            "Cannot combine `--stdio` and `--listen`.",
            "Choose either `--stdio` or `--listen <host:port>`.",
        )),
        (false, Some(addr)) => Ok(CliAction::ServeTcp(addr)),
        (_, None) => Ok(CliAction::ServeStdio),
    }
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let Some(first) = args.next() else {
        return Err(run_usage());
    };
    match first.to_str() {
        Some("run") => parse_run(args).map(CliAction::Command),
        Some("new") => parse_new(args).map(CliAction::Command),
        Some("brick") => parse_brick(args).map(CliAction::Command),
        Some("check") => parse_path_only("check", args).map(CliAction::Command),
        Some("schema") => parse_schema(args).map(CliAction::Command),
        Some("serve") => parse_serve(args),
        Some("status") => {
            if args.next().is_some() {
                return Err(EngineError::usage(
                    "status.invalid_args",
                    "Unexpected arguments for `eng status`.",
                    "Use `eng status` with no arguments.",
                ));
            }
            Ok(CliAction::Command(Request::new("status", json!({}))))
        }
        Some(cmd @ ("ctl" | "inspect" | "pause" | "step" | "resume" | "draw" | "shutdown")) => {
            Ok(CliAction::Command(Request::new(cmd, json!({}))))
        }
        Some(other) => Err(EngineError::usage(
            "command.unknown",
            format!("Unknown command {other:?}."),
            "Run `eng schema` to list valid commands.",
        )),
        None => Err(run_usage()),
    }
}

fn write_result(
    result: Result<Value, EngineError>,
    mut out: impl Write,
) -> Result<(), EngineError> {
    let payload = result?;
    writeln!(out, "{payload}")
        .and_then(|_| out.flush())
        .map_err(|err| {
            EngineError::io(
                "run.output_failed",
                err.to_string(),
                "Check the output stream.",
            )
        })
}

fn run_action(action: CliAction) -> Result<(), EngineError> {
    match action {
        CliAction::Command(req) => {
            let val = dispatch_offline(&req)?;
            write_result(Ok(val), io::stdout().lock())
        }
        CliAction::ServeStdio => {
            eng_control::project::ensure_serve_supported(std::path::Path::new("."))?;
            let session = SessionHandle::start_empty()?;
            let stdin = BufReader::new(io::stdin().lock());
            let stdout = io::stdout().lock();
            jsonrpc::serve_reader_writer(Some(&session), stdin, stdout, true)?;
            Ok(())
        }
        CliAction::ServeTcp(addr) => {
            eng_control::project::ensure_serve_supported(std::path::Path::new("."))?;
            let session = SessionHandle::start_empty()?;
            jsonrpc::serve_tcp(Some(&session), &addr)
        }
    }
}

fn main() -> ExitCode {
    let outcome = parse(std::env::args_os().skip(1)).and_then(run_action);
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Ok(line) = serde_json::to_string(&error) {
                let _ = writeln!(io::stderr().lock(), "{line}");
            }
            ExitCode::from(error.cli_exit_code())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_output_is_not_success() {
        let result = write_result(Ok(json!({"frames": 0})), &mut [][..]);
        assert!(matches!(result, Err(e) if e.code == "run.output_failed"));
    }
}
