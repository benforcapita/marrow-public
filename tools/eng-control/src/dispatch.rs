use std::path::PathBuf;

use eng_core::{FrameCount, RuntimeBuilder};
use serde_json::{Map, Value, json};

use crate::capture::{Order, no_renderer};
use crate::error::EngineError;
use crate::{assets, graph, graph_render, project, replay, schema};

/// Canonical command invocation shared across CLI, JSON-RPC, and MCP adapters.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub command: String,
    pub params: Value,
}

impl Request {
    pub fn new(command: impl Into<String>, params: Value) -> Self {
        Self {
            command: command.into(),
            params,
        }
    }
}

pub(crate) fn missing_run_frames_error() -> EngineError {
    EngineError::usage(
        "run.invalid_frames",
        "Missing frame count",
        "Pass --frames with a non-negative integer.",
    )
}

pub(crate) fn expect_object<'a>(
    params: &'a Value,
    code: &str,
    hint: &str,
) -> Result<&'a Map<String, Value>, EngineError> {
    params
        .as_object()
        .ok_or_else(|| EngineError::usage(code, "Command parameters must be a JSON object.", hint))
}

pub(crate) fn reject_unknown_keys(
    obj: &Map<String, Value>,
    allowed: &[&str],
    code: &str,
    hint: &str,
) -> Result<(), EngineError> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(EngineError::usage(
                code,
                format!("Unknown parameter {key:?}."),
                hint,
            ));
        }
    }
    Ok(())
}

pub(crate) fn required_str<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    code: &str,
    hint: &str,
) -> Result<&'a str, EngineError> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| EngineError::usage(code, format!("Missing string parameter {key:?}."), hint))
}

pub(crate) fn optional_non_null_str<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    code: &str,
    hint: &str,
) -> Result<Option<&'a str>, EngineError> {
    match obj.get(key) {
        None => Ok(None),
        Some(value) => value.as_str().map(Some).ok_or_else(|| {
            EngineError::usage(code, format!("Parameter {key:?} must be a string."), hint)
        }),
    }
}

pub(crate) fn optional_str<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    code: &str,
    hint: &str,
) -> Result<Option<&'a str>, EngineError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_str().map(Some).ok_or_else(|| {
            EngineError::usage(code, format!("Parameter {key:?} must be a string."), hint)
        }),
    }
}

pub(crate) fn optional_string_list(
    obj: &Map<String, Value>,
    key: &str,
    code: &str,
    hint: &str,
) -> Result<Vec<String>, EngineError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let s = item.as_str().ok_or_else(|| {
                    EngineError::usage(
                        code,
                        format!("Every element of {key:?} must be a string."),
                        hint,
                    )
                })?;
                out.push(s.to_owned());
            }
            Ok(out)
        }
        Some(_) => Err(EngineError::usage(
            code,
            format!("Parameter {key:?} must be an array of strings."),
            hint,
        )),
    }
}

/// Dispatches project and offline commands when no live session is active.
pub fn dispatch_offline(request: &Request) -> Result<Value, EngineError> {
    match request.command.as_str() {
        "new" => {
            let hint = "Pass { \"path\": \"...\", \"name\": \"kebab-name\" }.";
            let obj = expect_object(&request.params, "project.invalid_args", hint)?;
            reject_unknown_keys(obj, &["path", "name"], "project.invalid_args", hint)?;
            let path = PathBuf::from(required_str(obj, "path", "project.invalid_args", hint)?);
            let name = required_str(obj, "name", "project.invalid_args", hint)?;
            project::new_project(&path, name)
        }
        "brick.new" => {
            let hint =
                "Pass { \"name\": \"kebab-name\", \"path\"?: \"...\", \"provides\"?: [...] }.";
            let obj = expect_object(&request.params, "project.invalid_args", hint)?;
            reject_unknown_keys(
                obj,
                &["path", "name", "provides"],
                "project.invalid_args",
                hint,
            )?;
            let root = PathBuf::from(
                optional_str(obj, "path", "project.invalid_args", hint)?.unwrap_or("."),
            );
            let name = required_str(obj, "name", "project.invalid_args", hint)?;
            let provides = optional_string_list(obj, "provides", "project.invalid_args", hint)?;
            project::new_brick(&root, name, &provides)
        }
        "brick.list" => {
            let hint = "Pass { \"path\"?: \"...\" }.";
            let obj = expect_object(&request.params, "project.invalid_args", hint)?;
            reject_unknown_keys(obj, &["path"], "project.invalid_args", hint)?;
            let root = PathBuf::from(
                optional_str(obj, "path", "project.invalid_args", hint)?.unwrap_or("."),
            );
            project::list_bricks(&root)
        }
        "check" => {
            let hint = "Pass { \"path\"?: \"...\" }.";
            let obj = expect_object(&request.params, "project.invalid_args", hint)?;
            reject_unknown_keys(obj, &["path"], "project.invalid_args", hint)?;
            let root = PathBuf::from(
                optional_str(obj, "path", "project.invalid_args", hint)?.unwrap_or("."),
            );
            project::check_project(&root)
        }
        "reload" => {
            crate::reload::restart_flag(&request.params)?;
            Err(crate::reload::no_game())
        }
        "asset.list" => assets::list(&request.params),
        "asset.pack" => assets::pack(&request.params),
        "graph" => {
            let hint =
                "Pass { \"path\"?: \"...\", \"test_results\"?: \"...\", \"out\"?: \"...\" }.";
            let obj = expect_object(&request.params, "graph.invalid_args", hint)?;
            reject_unknown_keys(
                obj,
                &["path", "test_results", "out"],
                "graph.invalid_args",
                hint,
            )?;
            let root = PathBuf::from(
                optional_non_null_str(obj, "path", "graph.invalid_args", hint)?.unwrap_or("."),
            );
            let test_results =
                optional_non_null_str(obj, "test_results", "graph.invalid_args", hint)?
                    .map(PathBuf::from);
            let out_dir =
                optional_non_null_str(obj, "out", "graph.invalid_args", hint)?.map(PathBuf::from);
            let model = graph::build_graph(&root, test_results.as_deref(), None)?;
            if let Some(dir) = out_dir {
                let summary = graph_render::write_graph_files(&model, &dir)?;
                serde_json::to_value(summary).map_err(|err| {
                    EngineError::project(
                        "graph.serialize_failed",
                        format!("Failed to serialize graph write summary: {err}"),
                        "Report this internal serialization error.",
                    )
                })
            } else {
                serde_json::to_value(model).map_err(|err| {
                    EngineError::project(
                        "graph.serialize_failed",
                        format!("Failed to serialize GraphModel: {err}"),
                        "Report this internal serialization error.",
                    )
                })
            }
        }
        "schema" => {
            let hint = "Pass { \"target\"?: \"commands\" | \"project\" | \"session\", \"path\"?: \"...\" }.";
            let obj = expect_object(&request.params, "schema.invalid_target", hint)?;
            reject_unknown_keys(obj, &["target", "path"], "schema.invalid_target", hint)?;
            let target =
                optional_str(obj, "target", "schema.invalid_target", hint)?.unwrap_or("commands");
            let path = optional_str(obj, "path", "schema.invalid_target", hint)?.map(PathBuf::from);
            schema::describe(target, path.as_deref(), None)
        }
        "run" => {
            let hint = "Use eng run --headless --frames N.";
            let obj = expect_object(&request.params, "run.invalid_args", hint)?;
            reject_unknown_keys(obj, &["headless", "frames"], "run.invalid_args", hint)?;
            let headless = obj
                .get("headless")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !headless {
                return Err(EngineError::usage(
                    "run.invalid_args",
                    "Invalid run arguments",
                    hint,
                ));
            }
            let frames = match obj.get("frames") {
                Some(value) if value.is_u64() => value.as_u64().unwrap_or(0),
                Some(_) => {
                    return Err(EngineError::usage(
                        "run.invalid_frames",
                        "Invalid --frames value",
                        format!(
                            "Pass --frames with a decimal integer from 0 to {}.",
                            u64::MAX
                        ),
                    ));
                }
                None => return Err(missing_run_frames_error()),
            };
            let report = RuntimeBuilder::new()
                .initialize()
                .and_then(|mut runtime| runtime.run(FrameCount(frames)))?;
            Ok(json!({ "frames": report.frames.0 }))
        }
        "status" => {
            let hint = "Pass {} to query status.";
            let obj = expect_object(&request.params, "status.invalid_args", hint)?;
            reject_unknown_keys(obj, &[], "status.invalid_args", hint)?;
            Ok(json!({
                "state": "offline",
                "tick": 0,
                "pending_controls": 0,
                "failed": false,
            }))
        }
        "capture" => Order::parse(&request.params).and_then(|_| Err(no_renderer())),
        "replay" => replay::Order::parse(&request.params).and_then(|_| Err(replay::no_game())),
        "ctl" | "inspect" | "pause" | "step" | "resume" | "draw" | "shutdown" | "record" => {
            Err(EngineError::session_state(
                "session.not_running",
                format!(
                    "Command {:?} requires an active live session.",
                    request.command
                ),
                "Start a live session with `eng serve` before invoking session commands.",
            ))
        }
        "serve" => Err(EngineError::usage(
            "serve.transport_required",
            "`serve` must be launched by a transport adapter.",
            "Run `eng serve [--stdio | --listen ADDR | --mcp]`.",
        )),
        other => Err(EngineError::usage(
            "command.unknown",
            format!("Unknown command {other:?}."),
            "Run `eng schema` to list valid commands.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_lists_all_canonical_commands_and_six_field_types()
    -> Result<(), Box<dyn std::error::Error>> {
        let value = dispatch_offline(&Request::new("schema", json!({ "target": "commands" })))?;
        assert_eq!(
            value["field_types"],
            json!(["bool", "i64", "u64", "f32", "string", "entity"])
        );
        let names: Vec<&str> = value["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["name"].as_str())
            .collect();
        for required in [
            "new",
            "brick.new",
            "brick.list",
            "check",
            "graph",
            "schema",
            "run",
            "pause",
            "step",
            "resume",
            "draw",
            "inspect",
            "ctl",
            "status",
            "shutdown",
            "serve",
            "capture",
            "record",
            "replay",
        ] {
            assert!(names.contains(&required), "missing command {required}");
        }
        Ok(())
    }

    #[test]
    fn offline_run_matches_lld01_and_rejects_session_only_commands() {
        let ok = dispatch_offline(&Request::new(
            "run",
            json!({ "headless": true, "frames": 120 }),
        ));
        assert_eq!(ok, Ok(json!({ "frames": 120 })));

        let bad_run = dispatch_offline(&Request::new("run", json!({ "frames": 10 })));
        assert_eq!(
            bad_run.as_ref().err().map(|e| e.code.as_str()),
            Some("run.invalid_args")
        );

        for cmd in [
            "ctl", "inspect", "pause", "step", "resume", "draw", "shutdown", "record",
        ] {
            let err = dispatch_offline(&Request::new(cmd, json!({}))).err();
            assert_eq!(
                err.as_ref().map(|e| e.code.as_str()),
                Some("session.not_running"),
                "command {cmd}"
            );
            assert_eq!(err.as_ref().map(EngineError::cli_exit_code), Some(1));
        }

        // Stock `eng` has no game to replay in. Bad arguments are reported first.
        let no_game =
            dispatch_offline(&Request::new("replay", json!({ "file": "bug.jsonl" }))).err();
        assert_eq!(
            no_game.as_ref().map(|e| e.code.as_str()),
            Some("replay.no_game")
        );
        assert_eq!(no_game.as_ref().map(EngineError::cli_exit_code), Some(1));
        let bad_replay = dispatch_offline(&Request::new("replay", json!({}))).err();
        assert_eq!(
            bad_replay.as_ref().map(|e| e.code.as_str()),
            Some("replay.invalid_args")
        );

        let unknown = dispatch_offline(&Request::new("bogus", json!({}))).err();
        assert_eq!(
            unknown.as_ref().map(|e| e.code.as_str()),
            Some("command.unknown")
        );
        assert_eq!(unknown.as_ref().map(EngineError::cli_exit_code), Some(2));
        assert_eq!(
            unknown.as_ref().map(EngineError::jsonrpc_code),
            Some(-32601)
        );
    }

    #[test]
    fn offline_graph_dispatches_json_and_out_and_rejects_unknown_args()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir =
            std::env::temp_dir().join(format!("marrow_dispatch_graph_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bricks/alpha"))?;
        std::fs::write(
            dir.join("bricks/alpha/brick.toml"),
            "name = \"alpha\"\nversion = \"0.1.0\"\nstatus = \"planned\"\nprovides = [\"motion\"]\n[capabilities.motion]\nevents = [\"Tick\"]\n[events.Tick]\nfields = { n = \"u64\" }\n[systems.step]\nphase = \"simulate\"\nsends = [\"alpha/Tick\"]\n",
        )?;

        let schema_val =
            dispatch_offline(&Request::new("schema", json!({ "target": "commands" })))?;
        let graph_spec = schema_val["commands"]
            .as_array()
            .and_then(|arr| arr.iter().find(|c| c["name"] == "graph"))
            .ok_or("missing graph in schema")?;
        assert_eq!(graph_spec["scope"], "hybrid");
        assert_eq!(graph_spec["effect"], "read");
        assert_eq!(
            graph_spec["valid_states"],
            json!(["offline", "paused", "running", "failed"])
        );

        let model_val = dispatch_offline(&Request::new(
            "graph",
            json!({ "path": dir.display().to_string() }),
        ))?;
        assert_eq!(model_val["mode"], "offline");
        assert_eq!(model_val["schema_version"], 1);

        let out_dir = dir.join("out");
        let write_val = dispatch_offline(&Request::new(
            "graph",
            json!({ "path": dir.display().to_string(), "out": out_dir.display().to_string() }),
        ))?;
        assert_eq!(
            write_val["files"],
            json!(["graph.json", "graph.html", "graph.mmd"])
        );
        assert!(out_dir.join("graph.json").is_file());
        assert!(out_dir.join("graph.html").is_file());
        assert!(out_dir.join("graph.mmd").is_file());

        let bad = dispatch_offline(&Request::new("graph", json!({ "bogus": true }))).err();
        assert_eq!(
            bad.as_ref().map(|e| e.code.as_str()),
            Some("graph.invalid_args")
        );
        assert_eq!(bad.as_ref().map(EngineError::jsonrpc_code), Some(-32602));
        assert_eq!(bad.as_ref().map(EngineError::cli_exit_code), Some(2));

        for invalid_params in [
            json!({ "path": null }),
            json!({ "test_results": null }),
            json!({ "out": null }),
            json!({ "path": 123 }),
            json!({ "test_results": false }),
            json!({ "out": [] }),
        ] {
            let err = dispatch_offline(&Request::new("graph", invalid_params))
                .err()
                .ok_or("expected graph.invalid_args for null/non-string param")?;
            assert_eq!(err.code, "graph.invalid_args");
            assert_eq!(err.jsonrpc_code(), -32602);
        }

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
