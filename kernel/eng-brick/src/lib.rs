//! Validated brick contracts, explicit game selections, the plan they make and the
//! link from that plan to native bricks.

mod config;
mod control;
mod link;
mod manifest;
mod resolve;

use std::fmt;

#[doc(hidden)]
pub use eng_core::Sealed;
pub use eng_core::{Entity, Event, Value};

pub use config::{Config, ConfigField, ConfigType, ConfigValue};
pub use control::{ControlArgs, ControlBus, ControlError, ControlValue, LinkedGame, LinkedRuntime};
pub use link::{Field, NativeBrick, Published, Settings, link};
pub use manifest::{
    BrickManifest, Capability, ContractRef, Control, FieldType, GameBrick, GameManifest, Schema,
    System, SystemOverride, Version,
};
pub use resolve::{Plan, PlannedBrick, PlannedSystem, resolve};

/// A manifest diagnostic with a source location when available.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ManifestError {
    pub code: &'static str,
    pub message: String,
    pub hint: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

impl ManifestError {
    fn manifest(file: &str, message: String, hint: &'static str) -> Self {
        Self {
            code: "brick.invalid_manifest",
            message,
            hint,
            file: Some(file.into()),
            line: None,
        }
    }

    fn contract(file: &str, message: String, hint: &'static str) -> Self {
        Self {
            code: "brick.contract_mismatch",
            ..Self::manifest(file, message, hint)
        }
    }

    fn config(file: Option<&str>, message: String, hint: &'static str) -> Self {
        Self {
            code: "brick.invalid_config",
            message,
            hint,
            file: file.map(str::to_owned),
            line: None,
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.code)?;
        if let Some(file) = &self.file {
            write!(f, "{file}")?;
            if let Some(line) = self.line {
                write!(f, ":{line}")?;
            }
            write!(f, ": ")?;
        }
        write!(f, "{} {}", self.message, self.hint)
    }
}

impl std::error::Error for ManifestError {}

fn parse<'de, T: serde::Deserialize<'de>>(
    file: &str,
    source: &'de str,
) -> Result<T, ManifestError> {
    toml::from_str(source).map_err(|mut error| {
        error.set_input(None);
        let mut diagnostic = ManifestError::manifest(
            file,
            error.to_string().trim_end().into(),
            "Correct the manifest at the indicated key or line.",
        );
        diagnostic.line = error.span().and_then(|span| {
            source
                .as_bytes()
                .get(..span.start)
                .map(|prefix| prefix.iter().filter(|&&byte| byte == b'\n').count() + 1)
        });
        diagnostic
    })
}

fn unsigned_decimal(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}
