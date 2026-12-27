use std::fmt;

use eng_brick::{ControlError, ManifestError};
use eng_core::RuntimeError;
use eng_scene::SceneError;
use serde::{Deserialize, Serialize};

/// Transport-independent error category used to map [`EngineError`] onto CLI
/// exit codes and JSON-RPC error codes without losing structured fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    Usage,
    SessionState,
    Project,
    Runtime,
    Io,
}

/// Optional source/runtime context attached to an [`EngineError`], boxed so
/// `Result<_, EngineError>` stays small on the happy path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

/// Canonical error returned by every `eng-control` operation and preserved
/// verbatim across CLI, JSON-RPC, and MCP adapters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EngineError {
    pub code: String,
    pub message: String,
    pub hint: String,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    detail: Option<Box<ErrorDetail>>,
    #[serde(skip)]
    class: ErrorClass,
}

impl EngineError {
    pub fn new(
        class: ErrorClass,
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: hint.into(),
            detail: None,
            class,
        }
    }

    pub fn usage(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self::new(ErrorClass::Usage, code, message, hint)
    }

    pub fn session_state(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self::new(ErrorClass::SessionState, code, message, hint)
    }

    pub fn project(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self::new(ErrorClass::Project, code, message, hint)
    }

    pub fn io(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self::new(ErrorClass::Io, code, message, hint)
    }

    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.detail_mut().file = Some(file.into());
        self
    }

    pub fn with_line(mut self, line: u32) -> Self {
        self.detail_mut().line = Some(line);
        self
    }

    pub fn with_detail(mut self, detail: ErrorDetail) -> Self {
        if detail != ErrorDetail::default() {
            self.detail = Some(Box::new(detail));
        }
        self
    }

    fn detail_mut(&mut self) -> &mut ErrorDetail {
        self.detail
            .get_or_insert_with(|| Box::new(ErrorDetail::default()))
    }

    pub fn file(&self) -> Option<&str> {
        self.detail.as_deref().and_then(|d| d.file.as_deref())
    }

    pub fn line(&self) -> Option<u32> {
        self.detail.as_deref().and_then(|d| d.line)
    }

    pub fn class(&self) -> ErrorClass {
        self.class
    }

    pub fn cli_exit_code(&self) -> u8 {
        match self.class {
            ErrorClass::Usage => 2,
            ErrorClass::SessionState
            | ErrorClass::Project
            | ErrorClass::Runtime
            | ErrorClass::Io => 1,
        }
    }

    pub fn jsonrpc_code(&self) -> i32 {
        match self.class {
            ErrorClass::Usage if self.code == "command.unknown" => -32601,
            ErrorClass::Usage => -32602,
            ErrorClass::SessionState => -32001,
            ErrorClass::Project => -32002,
            ErrorClass::Runtime => -32003,
            ErrorClass::Io => -32004,
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for EngineError {}

impl From<RuntimeError> for EngineError {
    fn from(error: RuntimeError) -> Self {
        let cause = error.cause.as_deref();
        let location = cause.and_then(|c| c.location);
        let detail = ErrorDetail {
            file: location.map(|(file, _)| file.into()),
            line: location.map(|(_, line)| line),
            slot: error.slot.map(|slot| format!("{slot:?}")),
            system: error.system,
            tick: error.tick.map(|tick| tick.0),
            cause: cause.map(|c| c.code.into()),
        };
        let has_detail = detail.file.is_some()
            || detail.line.is_some()
            || detail.slot.is_some()
            || detail.system.is_some()
            || detail.tick.is_some()
            || detail.cause.is_some();
        Self {
            code: error.code.into(),
            message: error.message,
            hint: error.hint.into(),
            detail: has_detail.then(|| Box::new(detail)),
            class: ErrorClass::Runtime,
        }
    }
}

impl From<ManifestError> for EngineError {
    fn from(error: ManifestError) -> Self {
        let line = error.line.and_then(|line| u32::try_from(line).ok());
        let has_detail = error.file.is_some() || line.is_some();
        Self {
            code: error.code.into(),
            message: error.message,
            hint: error.hint.into(),
            detail: has_detail.then(|| {
                Box::new(ErrorDetail {
                    file: error.file,
                    line,
                    ..ErrorDetail::default()
                })
            }),
            class: ErrorClass::Project,
        }
    }
}

impl From<SceneError> for EngineError {
    fn from(error: SceneError) -> Self {
        let message = match error.path {
            Some(path) => format!("{path}: {}", error.message),
            None => error.message,
        };
        let mapped = Self::project(error.code, message, error.hint);
        match error.file {
            Some(file) => mapped.with_file(file),
            None => mapped,
        }
    }
}

impl From<ControlError> for EngineError {
    fn from(error: ControlError) -> Self {
        Self::usage(error.code, error.message, error.hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eng_core::{FrameCount, RuntimeBuilder, SystemError};
    use serde_json::json;

    #[test]
    fn maps_kernel_brick_and_control_errors_losslessly() {
        let mut builder = RuntimeBuilder::new();
        builder.import("fixture", |b| {
            b.simulate("load", || {
                Err(SystemError {
                    code: "fixture.bad_input",
                    message: "missing \"value\"".into(),
                    hint: "Supply a value.",
                    location: Some(("fixture", 5)),
                })
            });
        });
        let run_err = builder
            .initialize()
            .and_then(|mut runtime| runtime.run(FrameCount(1)))
            .err();
        assert!(run_err.is_some());
        if let Some(run_err) = run_err {
            let mapped = EngineError::from(run_err);
            assert_eq!(mapped.cli_exit_code(), 1);
            assert_eq!(mapped.jsonrpc_code(), -32003);
            assert_eq!(
                serde_json::to_value(&mapped).ok(),
                Some(json!({
                    "code": "runtime.system_failed",
                    "cause": "fixture.bad_input",
                    "message": "missing \"value\"",
                    "hint": "Supply a value.",
                    "file": "fixture",
                    "line": 5,
                    "slot": "Simulate",
                    "system": "fixture/load",
                    "tick": 1
                }))
            );
        }

        let manifest_err = eng_brick::BrickManifest::parse("bricks/x/brick.toml", "name = 123\n")
            .err()
            .map(EngineError::from);
        assert!(manifest_err.is_some());
        if let Some(manifest_err) = manifest_err {
            assert_eq!(manifest_err.code, "brick.invalid_manifest");
            assert_eq!(manifest_err.file(), Some("bricks/x/brick.toml"));
            assert_eq!(manifest_err.line(), Some(1));
            assert_eq!(manifest_err.cli_exit_code(), 1);
            assert_eq!(manifest_err.jsonrpc_code(), -32002);
        }

        let control_err = EngineError::from(ControlError {
            code: "control.invalid_params",
            message: "bad arg".into(),
            hint: "Pass an i64.",
        });
        assert_eq!(control_err.cli_exit_code(), 2);
        assert_eq!(control_err.jsonrpc_code(), -32602);

        let unknown = EngineError::usage("command.unknown", "Unknown command", "Use schema.");
        assert_eq!(unknown.cli_exit_code(), 2);
        assert_eq!(unknown.jsonrpc_code(), -32601);
    }
}
