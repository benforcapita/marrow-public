use std::path::PathBuf;

use eng_core::{FrameCount, RuntimeBuilder};
use serde_json::{Map, Value, json};

use crate::error::EngineError;
use crate::{project, schema};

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
                None => {
                    return Err(EngineError::usage(
                        "run.invalid_frames",
                        "Missing frame count",
                        "Pass --frames with a non-negative integer.",
                    ));
                }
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
        "ctl" | "inspect" | "pause" | "step" | "resume" | "draw" | "shutdown" => {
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
            "ctl", "inspect", "pause", "step", "resume", "draw", "shutdown",
        ] {
            let err = dispatch_offline(&Request::new(cmd, json!({}))).err();
            assert_eq!(
                err.as_ref().map(|e| e.code.as_str()),
                Some("session.not_running"),
                "command {cmd}"
            );
            assert_eq!(err.as_ref().map(EngineError::cli_exit_code), Some(1));
        }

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
}
