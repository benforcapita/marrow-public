use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use eng_control::graph::GraphModel;
use eng_control::graph_render::write_graph_files;
use eng_control::jsonrpc::Connection;
use eng_control::{
    EngineError, ErrorClass, Request, SessionHandle, dispatch_offline, jsonrpc, mcp,
};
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

fn next_str(
    args: &mut impl Iterator<Item = OsString>,
    code: &str,
    flag: &str,
) -> Result<String, EngineError> {
    args.next()
        .and_then(|v| v.into_string().ok())
        .ok_or_else(|| {
            EngineError::usage(
                code,
                format!("Missing value for {flag}."),
                format!("Pass a valid UTF-8 value after {flag}."),
            )
        })
}

fn parse_u64_flag(raw: &str, code: &str, flag: &str) -> Result<u64, EngineError> {
    if !raw.is_empty()
        && raw.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = raw.parse()
    {
        return Ok(n);
    }
    Err(EngineError::usage(
        code,
        format!("Invalid {flag} value: {raw}"),
        format!("Pass {flag} with a non-negative integer."),
    ))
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
    let mut params = json!({ "headless": true });
    if let Some(n) = frames {
        params["frames"] = json!(n);
    }
    Ok(Request::new("run", params))
}

fn parse_new(mut args: impl Iterator<Item = OsString>) -> Result<Request, EngineError> {
    let mut path: Option<String> = None;
    let mut name: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--name") if name.is_none() => {
                name = Some(next_str(&mut args, "project.invalid_args", "--name")?);
            }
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
                    Some("--path") if path.is_none() => {
                        path = Some(next_str(&mut args, "project.invalid_args", "--path")?);
                    }
                    Some("--provides") => {
                        provides.push(next_str(&mut args, "project.invalid_args", "--provides")?);
                    }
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

fn parse_asset(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    const CODE: &str = "asset.invalid_args";
    let (command, flags, usage) = match args.next().as_deref().and_then(|name| name.to_str()) {
        Some("list") => (
            "asset.list",
            &["--path", "--pack", "--connect"][..],
            "Use `eng asset list [--path <dir> | --pack <file>] [--connect <host:port>]`.",
        ),
        Some("pack") => (
            "asset.pack",
            &["--path", "--out"][..],
            "Use `eng asset pack --out <file> [--path <dir>]`.",
        ),
        _ => {
            return Err(EngineError::usage(
                "command.unknown",
                "Unknown `asset` subcommand.",
                "Use `eng asset list` or `eng asset pack`.",
            ));
        }
    };
    let mut given = BTreeMap::new();
    while let Some(arg) = args.next() {
        let flag = flags.iter().find(|flag| arg == **flag);
        let Some(flag) = flag.filter(|flag| !given.contains_key(**flag)) else {
            return Err(EngineError::usage(
                CODE,
                format!("Invalid arguments for `{command}`."),
                usage,
            ));
        };
        given.insert(*flag, next_str(&mut args, CODE, flag)?);
    }
    let connect = given.remove("--connect");
    let mut params = json!({});
    for (flag, mut path) in given {
        if connect.is_some()
            && let Ok(whole) = std::path::absolute(&path)
            && let Some(whole) = whole.to_str()
        {
            path = whole.into();
        }
        params[flag.trim_start_matches('-')] = Value::String(path);
    }
    let request = Request::new(command, params);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request },
        None => CliAction::Command(request),
    })
}

fn parse_path_only(
    command: &str,
    mut args: impl Iterator<Item = OsString>,
) -> Result<Request, EngineError> {
    let mut path: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--path") if path.is_none() => {
                path = Some(next_str(&mut args, "project.invalid_args", "--path")?);
            }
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

fn parse_schema(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut target: Option<String> = None;
    let mut path: Option<String> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--target") if target.is_none() => {
                target = Some(next_str(&mut args, "schema.invalid_target", "--target")?);
            }
            Some("--path") if path.is_none() => {
                path = Some(next_str(&mut args, "schema.invalid_target", "--path")?);
            }
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, "schema.invalid_target", "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    "schema.invalid_target",
                    "Invalid arguments for `eng schema`.",
                    "Use `eng schema [--target commands|project|session] [--path <dir>] [--connect <host:port>]`.",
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
    let req = Request::new("schema", params);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_ctl(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut address: Option<String> = None;
    let mut tick: Option<u64> = None;
    let mut params_json: Option<Value> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--tick") if tick.is_none() => {
                let raw = next_str(&mut args, "control.invalid_params", "--tick")?;
                tick = Some(parse_u64_flag(&raw, "control.invalid_params", "--tick")?);
            }
            Some("--params") if params_json.is_none() => {
                let raw = next_str(&mut args, "control.invalid_params", "--params")?;
                let parsed: Value = serde_json::from_str(&raw).map_err(|err| {
                    EngineError::usage(
                        "control.invalid_params",
                        format!("Invalid JSON for --params: {err}"),
                        "Pass a valid JSON object after --params.",
                    )
                })?;
                params_json = Some(parsed);
            }
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, "control.invalid_params", "--connect")?);
            }
            Some(other) if !other.starts_with('-') && address.is_none() => {
                address = Some(other.into());
            }
            _ => {
                return Err(EngineError::usage(
                    "control.invalid_params",
                    "Invalid arguments for `eng ctl`.",
                    "Use `eng ctl <address> [--tick N] [--params <json>] [--connect <host:port>]`.",
                ));
            }
        }
    }
    let mut body = json!({});
    if let Some(addr) = address {
        body["address"] = Value::String(addr);
    }
    if let Some(t) = tick {
        body["tick"] = json!(t);
    }
    if let Some(p) = params_json {
        body["params"] = p;
    }
    let req = Request::new("ctl", body);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_inspect(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut kind: Option<String> = None;
    let mut entity: Option<u64> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--kind") if kind.is_none() => {
                kind = Some(next_str(&mut args, "inspect.invalid_args", "--kind")?);
            }
            Some("--entity") if entity.is_none() => {
                let raw = next_str(&mut args, "inspect.invalid_args", "--entity")?;
                entity = Some(parse_u64_flag(&raw, "inspect.invalid_args", "--entity")?);
            }
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, "inspect.invalid_args", "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    "inspect.invalid_args",
                    "Invalid arguments for `eng inspect`.",
                    "Use `eng inspect [--kind <kind>] [--entity <id>] [--connect <host:port>]`.",
                ));
            }
        }
    }
    let mut body = json!({});
    if let Some(k) = kind {
        body["kind"] = Value::String(k);
    }
    if let Some(e) = entity {
        body["entity"] = json!(e);
    }
    let req = Request::new("inspect", body);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_step(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut frames: Option<u64> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--frames") if frames.is_none() => {
                let raw = next_str(&mut args, "step.invalid_frames", "--frames")?;
                frames = Some(parse_u64_flag(&raw, "step.invalid_frames", "--frames")?);
            }
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, "step.invalid_frames", "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    "step.invalid_frames",
                    "Invalid arguments for `eng step`.",
                    "Use `eng step [--frames N] [--connect <host:port>]`.",
                ));
            }
        }
    }
    let body = match frames {
        Some(n) => json!({ "frames": n }),
        None => json!({}),
    };
    let req = Request::new("step", body);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_capture(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    const CODE: &str = "capture.invalid_args";
    let mut frames: Option<Vec<u64>> = None;
    let mut out: Option<String> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--frames") if frames.is_none() => {
                let raw = next_str(&mut args, CODE, "--frames")?;
                let numbers = raw
                    .split(',')
                    .map(|number| parse_u64_flag(number, "capture.invalid_frames", "--frames"));
                frames = Some(numbers.collect::<Result<_, _>>()?);
            }
            Some("--out") if out.is_none() => out = Some(next_str(&mut args, CODE, "--out")?),
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, CODE, "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    CODE,
                    "Invalid arguments for `eng capture`.",
                    "Use `eng capture --frames N,N,... --out <dir> [--connect <host:port>]`.",
                ));
            }
        }
    }
    let mut body = json!({});
    if let Some(frames) = frames {
        body["frames"] = json!(frames);
    }
    if let Some(mut out) = out {
        // The server writes the files, and its folder may be another one.
        if connect.is_some()
            && let Ok(whole) = std::path::absolute(&out)
            && let Some(whole) = whole.to_str()
        {
            out = whole.into();
        }
        body["out"] = Value::String(out);
    }
    let req = Request::new("capture", body);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_record(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    const CODE: &str = "record.invalid_args";
    let mut out: Option<String> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--out") if out.is_none() => out = Some(next_str(&mut args, CODE, "--out")?),
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, CODE, "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    CODE,
                    "Invalid arguments for `eng record`.",
                    "Use `eng record --out <file> [--connect <host:port>]`.",
                ));
            }
        }
    }
    let mut out = match out {
        Some(out) => out,
        None => {
            return Err(EngineError::usage(
                CODE,
                "Missing --out for `eng record`.",
                "Use `eng record --out <file> [--connect <host:port>]`.",
            ));
        }
    };
    // The server writes the file, and its folder may be another one.
    if connect.is_some()
        && let Ok(whole) = std::path::absolute(&out)
        && let Some(whole) = whole.to_str()
    {
        out = whole.into();
    }
    let req = Request::new("record", json!({ "out": out }));
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_replay(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    const CODE: &str = "replay.invalid_args";
    let mut file: Option<String> = None;
    let mut until: Option<u64> = None;
    let mut frames: Option<Vec<u64>> = None;
    let mut out: Option<String> = None;
    let mut connect: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--file") if file.is_none() => file = Some(next_str(&mut args, CODE, "--file")?),
            Some("--until") if until.is_none() => {
                let raw = next_str(&mut args, CODE, "--until")?;
                until = Some(parse_u64_flag(&raw, CODE, "--until")?);
            }
            Some("--frames") if frames.is_none() => {
                let raw = next_str(&mut args, CODE, "--frames")?;
                let numbers = raw
                    .split(',')
                    .map(|number| parse_u64_flag(number, "capture.invalid_frames", "--frames"));
                frames = Some(numbers.collect::<Result<_, _>>()?);
            }
            Some("--out") if out.is_none() => out = Some(next_str(&mut args, CODE, "--out")?),
            Some("--connect") if connect.is_none() => {
                connect = Some(next_str(&mut args, CODE, "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    CODE,
                    "Invalid arguments for `eng replay`.",
                    "Use `eng replay --file <file> [--until N] [--frames N,N,... --out <dir>] [--connect <host:port>]`.",
                ));
            }
        }
    }
    let mut file = match file {
        Some(file) => file,
        None => {
            return Err(EngineError::usage(
                CODE,
                "Missing --file for `eng replay`.",
                "Use `eng replay --file <file> [--until N] [--frames N,N,... --out <dir>] [--connect <host:port>]`.",
            ));
        }
    };
    let mut body = json!({});
    // The server reads and writes these files, and its folder may be another one.
    if connect.is_some() {
        if let Ok(whole) = std::path::absolute(&file)
            && let Some(whole) = whole.to_str()
        {
            file = whole.into();
        }
        if let Some(out) = out.as_mut()
            && let Ok(whole) = std::path::absolute(&out)
            && let Some(whole) = whole.to_str()
        {
            *out = whole.into();
        }
    }
    body["file"] = Value::String(file);
    if let Some(until) = until {
        body["until"] = json!(until);
    }
    if let Some(frames) = frames {
        body["frames"] = json!(frames);
    }
    if let Some(out) = out {
        body["out"] = Value::String(out);
    }
    let req = Request::new("replay", body);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

fn parse_session_command(
    command: &str,
    mut args: impl Iterator<Item = OsString>,
) -> Result<CliAction, EngineError> {
    let mut connect: Option<String> = None;
    let mut params = json!({});
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--restart") if command == "reload" && params.get("restart").is_none() => {
                params["restart"] = json!(true);
            }
            Some("--connect") if connect.is_none() => {
                let code = format!("{command}.invalid_args");
                let addr = next_str(&mut args, &code, "--connect")?;
                if addr.is_empty() || addr.starts_with("--") {
                    return Err(EngineError::usage(
                        code,
                        "Missing address for --connect.",
                        "Pass --connect <host:port>.",
                    ));
                }
                connect = Some(addr);
            }
            _ => {
                return Err(EngineError::usage(
                    format!("{command}.invalid_args"),
                    format!("Unexpected arguments for `eng {command}`."),
                    format!("Use `eng {command} [--connect <host:port>]`."),
                ));
            }
        }
    }
    let req = Request::new(command, params);
    Ok(match connect {
        Some(addr) => CliAction::Remote { addr, request: req },
        None => CliAction::Command(req),
    })
}

enum CliAction {
    Command(Request),
    Remote {
        addr: String,
        request: Request,
    },
    RemoteGraphOut {
        addr: String,
        request: Request,
        out: PathBuf,
    },
    ServeStdio,
    ServeTcp(String),
    ServeMcp,
}

fn next_graph_value(
    args: &mut impl Iterator<Item = OsString>,
    flag: &str,
) -> Result<String, EngineError> {
    let val = next_str(args, "graph.invalid_args", flag)?;
    if val.is_empty() {
        return Err(EngineError::usage(
            "graph.invalid_args",
            format!("Empty value for {flag}."),
            format!("Pass a non-empty value after {flag}."),
        ));
    }
    if val.starts_with('-') {
        return Err(EngineError::usage(
            "graph.invalid_args",
            format!("Missing value for {flag} (found flag {val:?})."),
            format!("Pass a value after {flag}."),
        ));
    }
    Ok(val)
}

fn parse_graph(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut path: Option<String> = None;
    let mut test_results: Option<String> = None;
    let mut out: Option<String> = None;
    let mut json_flag = false;
    let mut connect: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--path") if path.is_none() => {
                path = Some(next_graph_value(&mut args, "--path")?);
            }
            Some("--test-results") if test_results.is_none() => {
                test_results = Some(next_graph_value(&mut args, "--test-results")?);
            }
            Some("--out") if out.is_none() => {
                out = Some(next_graph_value(&mut args, "--out")?);
            }
            Some("--json") if !json_flag => json_flag = true,
            Some("--connect") if connect.is_none() => {
                connect = Some(next_graph_value(&mut args, "--connect")?);
            }
            _ => {
                return Err(EngineError::usage(
                    "graph.invalid_args",
                    "Invalid arguments for `eng graph`.",
                    "Use `eng graph [--path DIR] [--test-results FILE] [--out DIR] [--json] [--connect HOST:PORT]`.",
                ));
            }
        }
    }

    if json_flag && out.is_some() {
        return Err(EngineError::usage(
            "graph.invalid_args",
            "Cannot combine `--json` and `--out`.",
            "Pass `--json` to print GraphModel JSON to stdout, or `--out DIR` to write graph files.",
        ));
    }

    let mut params = json!({});
    if let Some(p) = &path {
        params["path"] = Value::String(p.clone());
    }
    if let Some(tr) = &test_results {
        params["test_results"] = Value::String(tr.clone());
    }

    if let Some(addr) = connect {
        let req = Request::new("graph", params);
        if let Some(out_dir) = out {
            Ok(CliAction::RemoteGraphOut {
                addr,
                request: req,
                out: PathBuf::from(out_dir),
            })
        } else {
            Ok(CliAction::Remote { addr, request: req })
        }
    } else if json_flag {
        Ok(CliAction::Command(Request::new("graph", params)))
    } else {
        let resolved_out = match out {
            Some(dir) => dir,
            None => {
                let base = path.as_deref().unwrap_or(".");
                Path::new(base)
                    .join(".marrow")
                    .join("graph")
                    .display()
                    .to_string()
            }
        };
        params["out"] = Value::String(resolved_out);
        Ok(CliAction::Command(Request::new("graph", params)))
    }
}

fn parse_serve(mut args: impl Iterator<Item = OsString>) -> Result<CliAction, EngineError> {
    let mut stdio = false;
    let mut mcp_mode = false;
    let mut listen: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--stdio") if !stdio => stdio = true,
            Some("--mcp") if !mcp_mode => mcp_mode = true,
            Some("--listen") if listen.is_none() => {
                listen = Some(next_str(&mut args, "serve.invalid_args", "--listen")?);
            }
            _ => {
                return Err(EngineError::usage(
                    "serve.invalid_args",
                    "Invalid arguments for `eng serve`.",
                    "Use `eng serve --stdio`, `eng serve --listen <host:port>`, or `eng serve --mcp`.",
                ));
            }
        }
    }
    if mcp_mode && listen.is_some() {
        return Err(EngineError::usage(
            "serve.invalid_args",
            "Cannot combine `--mcp` and `--listen`.",
            "MCP runs over stdio: use `eng serve --mcp`.",
        ));
    }
    if stdio && listen.is_some() {
        return Err(EngineError::usage(
            "serve.invalid_args",
            "Cannot combine `--stdio` and `--listen`.",
            "Choose either `--stdio` or `--listen <host:port>`.",
        ));
    }
    if mcp_mode {
        Ok(CliAction::ServeMcp)
    } else if let Some(addr) = listen {
        Ok(CliAction::ServeTcp(addr))
    } else {
        Ok(CliAction::ServeStdio)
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
        Some("asset") => parse_asset(args),
        Some("check") => parse_path_only("check", args).map(CliAction::Command),
        Some("graph") => parse_graph(args),
        Some("schema") => parse_schema(args),
        Some("serve") => parse_serve(args),
        Some("ctl") => parse_ctl(args),
        Some("inspect") => parse_inspect(args),
        Some("step") => parse_step(args),
        Some("capture") => parse_capture(args),
        Some("record") => parse_record(args),
        Some("replay") => parse_replay(args),
        Some(cmd @ ("reload" | "status" | "pause" | "resume" | "draw" | "shutdown")) => {
            parse_session_command(cmd, args)
        }
        Some(other) => Err(EngineError::usage(
            "command.unknown",
            format!("Unknown command {other:?}."),
            "Run `eng schema` to list valid commands.",
        )),
        None => Err(run_usage()),
    }
}

fn send_rpc(addr: &str, request: &Request) -> Result<Value, EngineError> {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": request.command,
        "params": request.params,
    });
    let request_line = format!("{payload}\n");
    let connection = Connection::open(addr).map_err(|err| {
        EngineError::io(
            "io.failed",
            format!("Failed to connect to {addr}: {err}"),
            "Start a live server with `eng serve --listen <host:port>` and pass its address to --connect.",
        )
    })?;
    let mut stream = &*connection;
    stream.write_all(request_line.as_bytes()).map_err(|err| {
        EngineError::io(
            "io.failed",
            format!("Failed to write request to {addr}: {err}"),
            "Check that the live server is still running.",
        )
    })?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = reader.read_line(&mut line).map_err(|err| {
        EngineError::io(
            "io.failed",
            format!("Failed to read response from {addr}: {err}"),
            "Check that the live server is still running.",
        )
    })?;
    if read == 0 {
        return Err(EngineError::io(
            "io.failed",
            format!("Server at {addr} closed the connection without replying."),
            "Retry after checking the live server status.",
        ));
    }
    let response: Value = serde_json::from_str(line.trim()).map_err(|err| {
        EngineError::io(
            "io.failed",
            format!("Invalid JSON-RPC response from {addr}: {err}"),
            "Ensure --connect points to an `eng serve --listen` endpoint.",
        )
    })?;
    if let Some(error) = response.get("error") {
        let rpc_code = error.get("code").and_then(Value::as_i64).unwrap_or(-32603);
        let class = match rpc_code {
            -32700 | -32600 | -32601 | -32602 => ErrorClass::Usage,
            -32001 => ErrorClass::SessionState,
            -32002 => ErrorClass::Project,
            -32003 => ErrorClass::Runtime,
            _ => ErrorClass::Io,
        };
        if let Some(data_value) = error.get("data")
            && let Some(data) = data_value.as_object()
            && let (Some(code), Some(message), Some(hint)) = (
                data.get("code").and_then(Value::as_str),
                data.get("message").and_then(Value::as_str),
                data.get("hint").and_then(Value::as_str),
            )
        {
            let mut engine_err = EngineError::new(class, code, message, hint);
            if let Ok(detail) = serde_json::from_value(data_value.clone()) {
                engine_err = engine_err.with_detail(detail);
            }
            return Err(engine_err);
        }
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Remote JSON-RPC error");
        return Err(EngineError::new(
            class,
            "rpc.remote_error",
            message,
            "Check the live server response.",
        ));
    }
    response.get("result").cloned().ok_or_else(|| {
        EngineError::io(
            "io.failed",
            "JSON-RPC response contained neither result nor error.",
            "Ensure --connect points to an `eng serve --listen` endpoint.",
        )
    })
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

fn run_action(action: CliAction, stdout: &mut impl Write) -> Result<(), EngineError> {
    match action {
        CliAction::Command(req) => {
            let val = dispatch_offline(&req)?;
            write_result(Ok(val), stdout)
        }
        CliAction::Remote { addr, request } => {
            let val = send_rpc(&addr, &request)?;
            write_result(Ok(val), stdout)
        }
        CliAction::RemoteGraphOut { addr, request, out } => {
            let val = send_rpc(&addr, &request)?;
            let model: GraphModel = serde_json::from_value(val).map_err(|err| {
                EngineError::io(
                    "io.failed",
                    format!("Invalid GraphModel JSON from {addr}: {err}"),
                    "Ensure --connect points to a compatible `eng serve --listen` endpoint.",
                )
            })?;
            let summary = write_graph_files(&model, &out)?;
            let summary_val = serde_json::to_value(summary).map_err(|err| {
                EngineError::project(
                    "graph.serialize_failed",
                    format!("Failed to serialize graph write summary: {err}"),
                    "Report this internal serialization error.",
                )
            })?;
            write_result(Ok(summary_val), stdout)
        }
        CliAction::ServeStdio => {
            eng_control::project::ensure_serve_supported(Path::new("."))?;
            let session = SessionHandle::start_empty()?;
            let stdin = BufReader::new(io::stdin().lock());
            let stdout = io::stdout().lock();
            jsonrpc::serve_reader_writer(Some(&session), stdin, stdout, true)?;
            Ok(())
        }
        CliAction::ServeTcp(addr) => {
            eng_control::project::ensure_serve_supported(Path::new("."))?;
            let session = SessionHandle::start_empty()?;
            jsonrpc::serve_tcp(Some(&session), &addr)
        }
        CliAction::ServeMcp => {
            eng_control::project::ensure_serve_supported(Path::new("."))?;
            let session = SessionHandle::start_empty()?;
            let stdin = BufReader::new(io::stdin().lock());
            let stdout = io::stdout().lock();
            mcp::serve_stdio(Some(&session), stdin, stdout)
        }
    }
}

/// Executes one CLI invocation against the provided output streams and returns
/// the canonical process exit code.
pub fn execute(
    args: impl IntoIterator<Item = OsString>,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ExitCode {
    let outcome = parse(args.into_iter()).and_then(|action| run_action(action, stdout));
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Ok(line) = serde_json::to_string(&error) {
                let _ = writeln!(stderr, "{line}");
            }
            ExitCode::from(error.cli_exit_code())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_sends_restart_as_a_boolean() -> Result<(), Box<dyn std::error::Error>> {
        for args in [
            ["reload", "--restart", "--connect", "localhost:7000"],
            ["reload", "--connect", "localhost:7000", "--restart"],
        ] {
            let CliAction::Remote { addr, request } = parse(args.into_iter().map(OsString::from))?
            else {
                return Err("reload did not use the connection".into());
            };
            assert_eq!(addr, "localhost:7000");
            assert_eq!(request, Request::new("reload", json!({"restart": true})));
        }
        Ok(())
    }

    #[test]
    fn broken_output_is_not_success() {
        let result = write_result(Ok(json!({"frames": 0})), &mut [][..]);
        assert!(matches!(result, Err(e) if e.code == "run.output_failed"));
    }
}
