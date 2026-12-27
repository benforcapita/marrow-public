//! Envelope parsing and the unified project-path containment rule.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::SceneError;
use crate::registry::SceneValue;

/// A scalar exactly as written in a file, keeping the source token so error
/// messages can quote it (`1.0`, `1e39`) after JSON parsing.
pub(crate) struct RawValue {
    pub value: SceneValue,
    pub raw: String,
}

pub(crate) struct EntityDef {
    pub id: String,
    pub kind: String,
    pub values: BTreeMap<String, RawValue>,
}

pub(crate) struct PrefabInstance {
    pub id: String,
    pub prefab: String,
    pub overrides: BTreeMap<String, BTreeMap<String, RawValue>>,
}

pub(crate) struct Document {
    pub name: Option<String>,
    pub entities: Vec<EntityDef>,
    pub prefabs: Vec<PrefabInstance>,
}

fn invalid(message: String, file: Option<String>, hint: &str) -> SceneError {
    SceneError::new("scene.invalid_format", message, file, None, hint)
}

/// True for a single lowercase kebab-case segment, rejecting `self`.
pub(crate) fn local_id(value: &str) -> bool {
    value != "self"
        && !value.is_empty()
        && value.bytes().enumerate().all(|(index, byte)| {
            matches!(
                (index == 0, byte),
                (true, b'a'..=b'z') | (false, b'a'..=b'z' | b'0'..=b'9' | b'-')
            )
        })
}

/// True for a canonical slash-separated scene or expanded ID, rejecting any
/// `self` segment.
pub(crate) fn slash_id(value: &str) -> bool {
    !value.is_empty() && value.split('/').all(local_id)
}

/// True for the entity-reference grammar `self`, `/path` or `path`.
pub(crate) fn entity_ref(value: &str) -> bool {
    if value == "self" {
        return true;
    }
    let path = value.strip_prefix('/').unwrap_or(value);
    slash_id(path)
}

/// Converts `\` to `/`, rejects empty/absolute/drive/`..` forms and collapses
/// `.` and empty segments into the canonical project-relative display path.
pub(crate) fn normalize_relative(raw_rel: &str) -> Result<String, SceneError> {
    let unified = raw_rel.replace('\\', "/");
    if unified.is_empty() {
        return Err(invalid(
            "A project-relative path is empty.".into(),
            None,
            "Write a path such as \"scenes/arena.scene.json\".",
        ));
    }
    if unified.starts_with('/') {
        return Err(invalid(
            format!("Path {raw_rel:?} is absolute."),
            None,
            "Use a project-relative path such as \"prefabs/squad.prefab.json\".",
        ));
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in unified.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                return Err(invalid(
                    format!("Path {raw_rel:?} contains a \"..\" segment."),
                    None,
                    "Remove every \"..\" segment; paths may not leave their directory.",
                ));
            }
            segment if segment.contains(':') => {
                return Err(invalid(
                    format!("Path {raw_rel:?} carries a drive or scheme prefix."),
                    None,
                    "Use a plain project-relative path without a drive letter.",
                ));
            }
            segment => segments.push(segment),
        }
    }
    if segments.is_empty() {
        return Err(invalid(
            format!("Path {raw_rel:?} names no file."),
            None,
            "Write a path such as \"scenes/arena.scene.json\".",
        ));
    }
    Ok(segments.join("/"))
}

/// Normalizes `raw_rel`, canonicalizes it and verifies the resolved file
/// stays inside the canonical project root. Returns the canonical absolute
/// path and the normalized project-relative display path.
pub fn resolve_project_path(
    project_root: &Path,
    raw_rel: &str,
) -> Result<(PathBuf, String), SceneError> {
    resolve_with_missing_code(project_root, raw_rel, "scene.invalid_format")
}

pub(crate) fn resolve_with_missing_code(
    project_root: &Path,
    raw_rel: &str,
    missing_code: &'static str,
) -> Result<(PathBuf, String), SceneError> {
    let display = normalize_relative(raw_rel)?;
    let root = std::fs::canonicalize(project_root).map_err(|error| {
        invalid(
            format!(
                "The project root {} cannot be read: {error}.",
                project_root.display()
            ),
            None,
            "Pass an existing project directory.",
        )
    })?;
    let candidate = root.join(&display);
    let canonical = std::fs::canonicalize(&candidate).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            SceneError::new(
                missing_code,
                format!("File {display:?} does not exist."),
                None,
                None,
                "Create the file or fix the reference.",
            )
        } else {
            invalid(
                format!("File {display:?} cannot be read: {error}."),
                None,
                "Check the file's permissions.",
            )
        }
    })?;
    if !canonical.starts_with(&root) {
        return Err(invalid(
            format!("Path {display:?} resolves outside the project root."),
            Some(display),
            "Remove the symlink or keep the file inside the project.",
        ));
    }
    Ok((canonical, display))
}

fn scalar(value: &serde_json::Value, display: &str) -> Result<RawValue, SceneError> {
    let raw = match value {
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let converted = match value {
        serde_json::Value::Null => SceneValue::Null,
        serde_json::Value::Bool(flag) => SceneValue::Bool(*flag),
        serde_json::Value::Number(number) => {
            if let Some(unsigned) = number.as_u64() {
                SceneValue::U64(unsigned)
            } else if let Some(signed) = number.as_i64() {
                SceneValue::I64(signed)
            } else if let Some(float) = number.as_f64() {
                SceneValue::F32(float as f32)
            } else {
                return Err(invalid(
                    format!("Number {number} cannot be represented."),
                    Some(display.into()),
                    "Use a finite 64-bit number.",
                ));
            }
        }
        serde_json::Value::String(text) => SceneValue::String(text.clone()),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            return Err(invalid(
                format!("Value {raw} is not a scalar."),
                Some(display.into()),
                "Scene values are scalars: bool, integer, float, string, entity reference or null.",
            ));
        }
    };
    Ok(RawValue {
        value: converted,
        raw,
    })
}

fn string_field(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    display: &str,
) -> Result<String, SceneError> {
    match object.get(key) {
        Some(serde_json::Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid(
            format!("Entry field {key:?} must be a string."),
            Some(display.into()),
            "Write the field as a JSON string.",
        )),
    }
}

fn check_keys(
    object: &serde_json::Map<String, serde_json::Value>,
    allowed: &[&str],
    display: &str,
) -> Result<(), SceneError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(invalid(
                format!("Unknown envelope field {key:?}."),
                Some(display.into()),
                &format!(
                    "Remove {key:?}; allowed fields are: {}.",
                    allowed.join(", ")
                ),
            ));
        }
    }
    Ok(())
}

fn scalar_map(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    display: &str,
) -> Result<BTreeMap<String, RawValue>, SceneError> {
    let mut values = BTreeMap::new();
    if let Some(raw) = object.get(key) {
        let entries = raw.as_object().ok_or_else(|| {
            invalid(
                format!("Field {key:?} must be an object of scalar values."),
                Some(display.into()),
                "Write the field as a JSON object.",
            )
        })?;
        for (name, value) in entries {
            values.insert(name.clone(), scalar(value, display)?);
        }
    }
    Ok(values)
}

/// Parses one scene or prefab envelope, failing closed on invalid UTF-8,
/// malformed JSON, wrong `schema_version` and unknown fields. Only scenes may
/// carry `name`; a prefab with one is invalid.
pub(crate) fn parse_document(
    bytes: &[u8],
    display: &str,
    is_scene: bool,
) -> Result<Document, SceneError> {
    let text = std::str::from_utf8(bytes).map_err(|_| {
        invalid(
            "File is not valid UTF-8.".into(),
            Some(display.into()),
            "Save the file as UTF-8 text.",
        )
    })?;
    let json: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        invalid(
            format!("Malformed JSON: {error}."),
            Some(display.into()),
            "Fix the JSON syntax at the reported line.",
        )
    })?;
    let envelope = json.as_object().ok_or_else(|| {
        invalid(
            "The document root must be a JSON object.".into(),
            Some(display.into()),
            "Wrap the document in { ... }.",
        )
    })?;
    check_keys(
        envelope,
        &["schema_version", "name", "entities", "prefabs"],
        display,
    )?;
    match envelope.get("schema_version") {
        Some(serde_json::Value::Number(number)) if number.as_u64() == Some(1) => {}
        _ => {
            return Err(SceneError::new(
                "scene.unsupported_version",
                "Document must carry \"schema_version\": 1.",
                Some(display.into()),
                None,
                "Set \"schema_version\" to exactly 1.",
            ));
        }
    }
    let name = match envelope.get("name") {
        Some(_) if !is_scene => {
            return Err(invalid(
                "Prefab files do not carry \"name\"; only scenes name themselves.".into(),
                Some(display.into()),
                "Delete \"name\" from the prefab.",
            ));
        }
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(_) => {
            return Err(invalid(
                "Field \"name\" must be a string.".into(),
                Some(display.into()),
                "Write the scene name as a JSON string.",
            ));
        }
        None => None,
    };
    let mut entities = Vec::new();
    if let Some(raw) = envelope.get("entities") {
        let list = raw.as_array().ok_or_else(|| {
            invalid(
                "Field \"entities\" must be an array.".into(),
                Some(display.into()),
                "Write entities as a JSON array.",
            )
        })?;
        for entry in list {
            let object = entry.as_object().ok_or_else(|| {
                invalid(
                    "Each entity must be a JSON object.".into(),
                    Some(display.into()),
                    "Write each entity as { \"id\", \"kind\", \"values\" }.",
                )
            })?;
            check_keys(object, &["id", "kind", "values"], display)?;
            entities.push(EntityDef {
                id: string_field(object, "id", display)?,
                kind: string_field(object, "kind", display)?,
                values: scalar_map(object, "values", display)?,
            });
        }
    }
    let mut prefabs = Vec::new();
    if let Some(raw) = envelope.get("prefabs") {
        let list = raw.as_array().ok_or_else(|| {
            invalid(
                "Field \"prefabs\" must be an array.".into(),
                Some(display.into()),
                "Write prefabs as a JSON array.",
            )
        })?;
        for entry in list {
            let object = entry.as_object().ok_or_else(|| {
                invalid(
                    "Each prefab instance must be a JSON object.".into(),
                    Some(display.into()),
                    "Write each prefab as { \"id\", \"prefab\", \"overrides\" }.",
                )
            })?;
            check_keys(object, &["id", "prefab", "overrides"], display)?;
            let mut overrides = BTreeMap::new();
            if let Some(raw_overrides) = object.get("overrides") {
                let entries = raw_overrides.as_object().ok_or_else(|| {
                    invalid(
                        "Field \"overrides\" must be an object.".into(),
                        Some(display.into()),
                        "Write overrides as a JSON object keyed by child ID.",
                    )
                })?;
                for (child, fields) in entries {
                    let field_object = fields.as_object().ok_or_else(|| {
                        invalid(
                            format!("Override {child:?} must be an object of scalar values."),
                            Some(display.into()),
                            "Write each override as a JSON object.",
                        )
                    })?;
                    let mut values = BTreeMap::new();
                    for (name, value) in field_object {
                        values.insert(name.clone(), scalar(value, display)?);
                    }
                    overrides.insert(child.clone(), values);
                }
            }
            prefabs.push(PrefabInstance {
                id: string_field(object, "id", display)?,
                prefab: string_field(object, "prefab", display)?,
                overrides,
            });
        }
    }
    Ok(Document {
        name,
        entities,
        prefabs,
    })
}
