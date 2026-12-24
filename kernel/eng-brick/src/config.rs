use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{ManifestError, unsigned_decimal};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ConfigType {
    Bool,
    String,
    I64,
    U64,
}

impl ConfigType {
    fn expected(self) -> &'static str {
        match self {
            Self::Bool => "a boolean",
            Self::String => "a string",
            Self::I64 => "a signed 64-bit integer",
            Self::U64 => {
                "a u64 (in TOML, a quoted unsigned decimal string from 0 to 18446744073709551615)"
            }
        }
    }

    fn decode(self, value: &toml::Value) -> Option<ConfigValue> {
        match (self, value) {
            (Self::Bool, toml::Value::Boolean(value)) => Some(ConfigValue::Bool(*value)),
            (Self::String, toml::Value::String(value)) => Some(ConfigValue::String(value.clone())),
            (Self::I64, toml::Value::Integer(value)) => Some(ConfigValue::I64(*value)),
            (Self::U64, toml::Value::String(value)) if unsigned_decimal(value) => {
                value.parse().ok().map(ConfigValue::U64)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigValue {
    Bool(bool),
    String(String),
    I64(i64),
    U64(u64),
}

impl ConfigValue {
    pub fn kind(&self) -> ConfigType {
        match self {
            Self::Bool(_) => ConfigType::Bool,
            Self::String(_) => ConfigType::String,
            Self::I64(_) => ConfigType::I64,
            Self::U64(_) => ConfigType::U64,
        }
    }
}

pub type Config = BTreeMap<String, ConfigValue>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigField {
    pub kind: ConfigType,
    pub default: ConfigValue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawConfigField {
    #[serde(rename = "type")]
    kind: ConfigType,
    default: toml::Value,
}

impl RawConfigField {
    pub(crate) fn validate(self, file: &str, key: &str) -> Result<ConfigField, ManifestError> {
        let default = self
            .kind
            .decode(&self.default)
            .ok_or_else(|| wrong_type(Some(file), &format!("config.{key}.default"), self.kind))?;
        Ok(ConfigField {
            kind: self.kind,
            default,
        })
    }
}

pub(crate) struct GameConfig<'a> {
    pub(crate) file: &'a str,
    pub(crate) brick: &'a str,
    pub(crate) overrides: &'a BTreeMap<String, toml::Value>,
}

pub(crate) fn merge(
    fields: &BTreeMap<String, ConfigField>,
    game: Option<GameConfig<'_>>,
    launch: &Config,
) -> Result<Config, ManifestError> {
    let mut merged: Config = fields
        .iter()
        .map(|(key, field)| (key.clone(), field.default.clone()))
        .collect();
    if let Some(GameConfig {
        file,
        brick,
        overrides,
    }) = game
    {
        for (key, value) in overrides {
            let path = format!("bricks.{brick}.config.{key}");
            let kind = field_type(fields, Some(file), key, &path)?;
            let value = kind
                .decode(value)
                .ok_or_else(|| wrong_type(Some(file), &path, kind))?;
            merged.insert(key.clone(), value);
        }
    }
    for (key, value) in launch {
        let path = format!("launch config.{key}");
        let kind = field_type(fields, None, key, &path)?;
        if value.kind() != kind {
            return Err(wrong_type(None, &path, kind));
        }
        merged.insert(key.clone(), value.clone());
    }
    Ok(merged)
}

fn field_type(
    fields: &BTreeMap<String, ConfigField>,
    file: Option<&str>,
    key: &str,
    path: &str,
) -> Result<ConfigType, ManifestError> {
    fields.get(key).map(|field| field.kind).ok_or_else(|| {
        ManifestError::config(
            file,
            format!("{path} is not a declared config field"),
            "Remove the override or declare the field in brick.toml.",
        )
    })
}

fn wrong_type(file: Option<&str>, path: &str, kind: ConfigType) -> ManifestError {
    ManifestError::config(
        file,
        format!("{path} must be {}", kind.expected()),
        "Use a value of the declared type and range.",
    )
}

#[cfg(test)]
mod tests {
    use super::{ConfigType, ConfigValue};
    use toml::Value;

    #[test]
    fn decodes_only_the_declared_toml_value_kind() {
        for (kind, input, expected) in [
            (
                ConfigType::Bool,
                Value::Boolean(false),
                ConfigValue::Bool(false),
            ),
            (
                ConfigType::String,
                Value::String(String::new()),
                ConfigValue::String(String::new()),
            ),
            (
                ConfigType::I64,
                Value::Integer(i64::MAX),
                ConfigValue::I64(i64::MAX),
            ),
            (
                ConfigType::U64,
                Value::String(u64::MAX.to_string()),
                ConfigValue::U64(u64::MAX),
            ),
        ] {
            assert_eq!(kind.decode(&input), Some(expected));
            assert_eq!(kind.decode(&Value::Array(vec![])), None);
        }
    }
}
