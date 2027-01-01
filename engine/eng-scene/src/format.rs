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
    pub restores_world: bool,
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
    let display = normalize_relative(raw_rel)?;
    let root = canonical_root(project_root)?;
    let identity = resolve_normalized(&root, &display, "scene.invalid_format")?;
    Ok((root.join(identity), display))
}

pub(crate) fn canonical_root(project_root: &Path) -> Result<PathBuf, SceneError> {
    std::fs::canonicalize(project_root).map_err(|error| {
        invalid(
            format!(
                "The project root {} cannot be read: {error}.",
                project_root.display()
            ),
            None,
            "Pass an existing project directory.",
        )
    })
}

pub(crate) fn resolve_normalized(
    root: &Path,
    display: &str,
    missing_code: &'static str,
) -> Result<PathBuf, SceneError> {
    let candidate = root.join(display);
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
    let Ok(relative) = canonical.strip_prefix(root) else {
        return Err(invalid(
            format!("Path {display:?} resolves outside the project root."),
            Some(display.into()),
            "Remove the symlink or keep the file inside the project.",
        ));
    };
    Ok(relative.into())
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

/// Parses JSON failing closed on repeated object keys, which plain
/// `serde_json::Value` would silently collapse to the last write. The
/// duplicate message text is generated here and matched in `parse_document`;
/// the shared marker keeps producer and consumer from drifting apart.
const DUPLICATE_MARKER: &str = "duplicate key";

struct StrictJson(serde_json::Value);

impl<'de> serde::Deserialize<'de> for StrictJson {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor)
    }
}

struct StrictVisitor;

impl<'de> serde::de::Visitor<'de> for StrictVisitor {
    type Value = StrictJson;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E>(self, flag: bool) -> Result<StrictJson, E> {
        Ok(StrictJson(serde_json::Value::Bool(flag)))
    }

    fn visit_i64<E>(self, number: i64) -> Result<StrictJson, E> {
        Ok(StrictJson(serde_json::Value::Number(number.into())))
    }

    fn visit_u64<E>(self, number: u64) -> Result<StrictJson, E> {
        Ok(StrictJson(serde_json::Value::Number(number.into())))
    }

    fn visit_f64<E: serde::de::Error>(self, number: f64) -> Result<StrictJson, E> {
        match serde_json::Number::from_f64(number) {
            Some(number) => Ok(StrictJson(serde_json::Value::Number(number))),
            None => Err(serde::de::Error::custom("number cannot be represented")),
        }
    }

    fn visit_str<E>(self, text: &str) -> Result<StrictJson, E> {
        Ok(StrictJson(serde_json::Value::String(text.to_string())))
    }

    fn visit_string<E>(self, text: String) -> Result<StrictJson, E> {
        Ok(StrictJson(serde_json::Value::String(text)))
    }

    fn visit_unit<E>(self) -> Result<StrictJson, E> {
        Ok(StrictJson(serde_json::Value::Null))
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(
        self,
        mut sequence: A,
    ) -> Result<StrictJson, A::Error> {
        let mut items = Vec::new();
        while let Some(StrictJson(item)) = sequence.next_element::<StrictJson>()? {
            items.push(item);
        }
        Ok(StrictJson(serde_json::Value::Array(items)))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(
        self,
        mut access: A,
    ) -> Result<StrictJson, A::Error> {
        let mut object = serde_json::Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(serde::de::Error::custom(format!(
                    "{DUPLICATE_MARKER} {key:?} in a JSON object"
                )));
            }
            let StrictJson(value) = access.next_value::<StrictJson>()?;
            object.insert(key, value);
        }
        Ok(StrictJson(serde_json::Value::Object(object)))
    }
}

/// Parses one scene or prefab envelope, failing closed on invalid UTF-8,
/// malformed JSON, repeated keys, wrong `schema_version` and unknown fields.
/// Only scenes may carry `name` or `restores_world`; a prefab with either is
/// invalid.
pub(crate) fn parse_document(
    bytes: &[u8],
    display: &str,
    is_scene: bool,
) -> Result<Document, SceneError> {
    let text = std::str::from_utf8(bytes).map_err(|cause| {
        invalid(
            format!("File is not valid UTF-8: {cause}."),
            Some(display.into()),
            "Save the file as UTF-8 text.",
        )
    })?;
    let json: serde_json::Value = match serde_json::from_str::<StrictJson>(text) {
        Ok(StrictJson(value)) => value,
        Err(error) => {
            return Err(if error.to_string().contains(DUPLICATE_MARKER) {
                invalid(
                    format!("Repeated JSON key: {error}."),
                    Some(display.into()),
                    "Remove the repeated key; each key may appear once per object.",
                )
            } else {
                invalid(
                    format!("Malformed JSON: {error}."),
                    Some(display.into()),
                    "Fix the JSON syntax at the reported line.",
                )
            });
        }
    };
    let envelope = json.as_object().ok_or_else(|| {
        invalid(
            "The document root must be a JSON object.".into(),
            Some(display.into()),
            "Wrap the document in { ... }.",
        )
    })?;
    check_keys(
        envelope,
        &[
            "schema_version",
            "name",
            "restores_world",
            "entities",
            "prefabs",
        ],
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
    let restores_world = match envelope.get("restores_world") {
        Some(_) if !is_scene => {
            return Err(invalid(
                "Prefab files do not carry \"restores_world\"; only saved scenes restore worlds."
                    .into(),
                Some(display.into()),
                "Delete \"restores_world\" from the prefab.",
            ));
        }
        Some(serde_json::Value::Bool(flag)) => *flag,
        Some(_) => {
            return Err(invalid(
                "Field \"restores_world\" must be a boolean.".into(),
                Some(display.into()),
                "Write true, or delete the field from an authored scene.",
            ));
        }
        None => false,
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
        restores_world,
        entities,
        prefabs,
    })
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde::de::value::BytesDeserializer;

    use super::StrictJson;

    // A type the visitor does not implement falls through to the trait
    // default, which reports what was expected via `expecting`.
    #[test]
    fn unsupported_types_name_what_json_allows() -> Result<(), Box<dyn std::error::Error>> {
        let error =
            StrictJson::deserialize(BytesDeserializer::<serde::de::value::Error>::new(b"x"))
                .err()
                .ok_or("bytes deserialized as a JSON value")?;
        assert!(error.to_string().contains("any JSON value"), "{error}");
        Ok(())
    }
}
