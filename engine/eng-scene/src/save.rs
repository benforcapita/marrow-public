//! Deterministic, lossless saving of a live world back to a canonical
//! `.scene.json`, with atomic file writes.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use eng_core::{Entity, EntitySnapshot, InspectValue};

use crate::SceneError;
use crate::registry::{SceneFieldType, TypeRegistry};
use crate::spawn::LogicalIdMap;

fn error(code: &'static str, message: String, path: Option<String>, hint: &str) -> SceneError {
    SceneError::new(code, message, None, path, hint)
}

/// Assigns every living entity a stable logical ID: original IDs from the
/// load map first, then `<kind>-<0001>` counters in snapshot order, skipping
/// any ID already taken.
fn assign_ids(snapshots: &[EntitySnapshot], ids: Option<&LogicalIdMap>) -> Vec<String> {
    // Seed with every mapped ID, not just the ones already assigned: a counter
    // ID must never collide with a mapped ID whose entity sorts later.
    let mut taken: Vec<String> = ids
        .map(|map| map.logical_ids().map(str::to_string).collect())
        .unwrap_or_default();
    let mut counters: BTreeMap<&str, u64> = BTreeMap::new();
    let mut assigned = Vec::new();
    for snapshot in snapshots {
        if let Some(mapped) = ids.and_then(|map| map.logical_id(snapshot.id)) {
            taken.push(mapped.to_string());
            assigned.push(mapped.to_string());
            continue;
        }
        let counter = counters.entry(snapshot.kind.as_str()).or_insert(0);
        loop {
            *counter += 1;
            let candidate = format!("{}-{counter:04}", snapshot.kind);
            if !taken.contains(&candidate) {
                taken.push(candidate.clone());
                assigned.push(candidate);
                break;
            }
        }
    }
    assigned
}

fn check_variant(
    field_type: SceneFieldType,
    value: &InspectValue,
    logical: &str,
    field: &str,
) -> Result<(), SceneError> {
    let matches_type = matches!(
        (field_type, value),
        (SceneFieldType::Bool, InspectValue::Bool(_))
            | (SceneFieldType::I64, InspectValue::I64(_))
            | (SceneFieldType::U64, InspectValue::U64(_))
            | (SceneFieldType::F32, InspectValue::F32(_))
            | (SceneFieldType::String, InspectValue::String(_))
            | (SceneFieldType::Entity, InspectValue::Entity(_))
            | (_, InspectValue::Null)
    );
    if matches_type {
        Ok(())
    } else {
        Err(error(
            "scene.type_mismatch",
            format!(
                "Entity {logical:?} field {field:?} reports a value of the wrong type for {}.",
                field_type.as_str()
            ),
            Some(format!("{logical}.{field}")),
            "Match the inspect projection to the registered field types.",
        ))
    }
}

struct LinkTables<'a> {
    living: &'a BTreeMap<Entity, String>,
    kinds: &'a BTreeMap<Entity, &'a str>,
}

fn json_value(
    spec: &crate::registry::FieldSpec,
    value: &InspectValue,
    logical: &str,
    field: &str,
    links: &LinkTables<'_>,
) -> Result<serde_json::Value, SceneError> {
    let path = format!("{logical}.{field}");
    check_variant(spec.field_type, value, logical, field)?;
    match value {
        InspectValue::Bool(flag) => Ok(serde_json::Value::Bool(*flag)),
        InspectValue::I64(number) => Ok(serde_json::Value::from(*number)),
        InspectValue::U64(number) => Ok(serde_json::Value::from(*number)),
        InspectValue::F32(number) => {
            if !number.is_finite() {
                return Err(error(
                    "scene.type_mismatch",
                    format!("Entity {logical:?} field {field:?} holds a non-finite f32."),
                    Some(path),
                    "Never write NaN or infinity to a float field.",
                ));
            }
            let normalized = if *number == 0.0 { 0.0 } else { *number };
            let wide = f64::from(normalized);
            serde_json::Number::from_f64(wide)
                .map(serde_json::Value::Number)
                .ok_or_else(|| {
                    error(
                        "scene.type_mismatch",
                        format!("Entity {logical:?} field {field:?} holds a non-finite f32."),
                        Some(path.clone()),
                        "Never write NaN or infinity to a float field.",
                    )
                })
        }
        InspectValue::String(text) => Ok(serde_json::Value::String(text.clone())),
        InspectValue::Entity(target) => {
            let target_logical = links.living.get(target).ok_or_else(|| {
                error(
                    "scene.dangling_ref",
                    format!(
                        "Entity {logical:?} field {field:?} points at an entity that is no longer living."
                    ),
                    Some(path.clone()),
                    "Clear references to despawned entities before saving.",
                )
            })?;
            if let Some(expected) = spec.target_kind.as_ref() {
                let actual = links.kinds.get(target).copied().ok_or_else(|| {
                    error(
                        "scene.dangling_ref",
                        format!(
                            "Entity {logical:?} field {field:?} points at an entity that is no longer living."
                        ),
                        Some(path.clone()),
                        "Clear references to despawned entities before saving.",
                    )
                })?;
                if actual != expected.as_str() {
                    return Err(error(
                        "scene.type_mismatch",
                        format!(
                            "Entity {logical:?} field {field:?} targets kind {actual:?}, not {expected:?}."
                        ),
                        Some(path),
                        "Point the reference at an entity of the target kind.",
                    ));
                }
            }
            Ok(serde_json::Value::String(target_logical.clone()))
        }
        InspectValue::Null => {
            if spec.optional {
                Ok(serde_json::Value::Null)
            } else {
                Err(error(
                    "scene.type_mismatch",
                    format!(
                        "Entity {logical:?} field {field:?} is not optional but inspected as null."
                    ),
                    Some(path),
                    "Declare the field optional or always report a value.",
                ))
            }
        }
    }
}

/// Serializes living entities to canonical flattened scene JSON: two-space
/// indentation, sorted IDs and keys, LF line endings, one trailing newline,
/// and never an ephemeral runtime ID.
pub fn save_scene(
    snapshots: &[EntitySnapshot],
    registry: &TypeRegistry,
    ids: Option<&LogicalIdMap>,
    name: Option<&str>,
) -> Result<String, SceneError> {
    registry.validate()?;
    let assigned = assign_ids(snapshots, ids);
    let living: BTreeMap<Entity, String> = snapshots
        .iter()
        .zip(assigned.iter())
        .map(|(snapshot, logical)| (snapshot.id, logical.clone()))
        .collect();
    let target_kinds: BTreeMap<Entity, &str> = snapshots
        .iter()
        .map(|snapshot| (snapshot.id, snapshot.kind.as_str()))
        .collect();
    let mut ordered: Vec<(&EntitySnapshot, &String)> =
        snapshots.iter().zip(assigned.iter()).collect();
    ordered.sort_by(|a, b| a.1.cmp(b.1));
    let mut list = Vec::new();
    for (snapshot, logical) in ordered {
        let logical = logical.clone();
        let schema = registry.kind(&snapshot.kind).ok_or_else(|| {
            error(
                "scene.unknown_kind",
                format!(
                    "Entity {logical:?} has unregistered kind {:?}.",
                    snapshot.kind
                ),
                Some(logical.clone()),
                "Register the kind in the game's TypeRegistry.",
            )
        })?;
        for field in schema.fields.keys() {
            if !snapshot.values.contains_key(field) {
                return Err(error(
                    "scene.missing_field",
                    format!(
                        "Entity {logical:?} of kind {:?} does not inspect declared field {field:?}.",
                        snapshot.kind
                    ),
                    Some(format!("{logical}.{field}")),
                    "Report every declared field from the kind's inspect projection.",
                ));
            }
        }
        for key in snapshot.values.keys() {
            if !schema.fields.contains_key(key) {
                return Err(error(
                    "scene.unknown_field",
                    format!(
                        "Entity {logical:?} inspects field {key:?}, which kind {:?} does not declare.",
                        snapshot.kind
                    ),
                    Some(format!("{logical}.{key}")),
                    "Remove the field or declare it in the kind's schema.",
                ));
            }
        }
        let mut values = serde_json::Map::new();
        let links = LinkTables {
            living: &living,
            kinds: &target_kinds,
        };
        for (field, spec) in &schema.fields {
            let inspected = &snapshot.values[field];
            values.insert(
                field.clone(),
                json_value(spec, inspected, &logical, field, &links)?,
            );
        }
        let mut entry = serde_json::Map::new();
        entry.insert("id".into(), serde_json::Value::String(logical.clone()));
        entry.insert(
            "kind".into(),
            serde_json::Value::String(snapshot.kind.clone()),
        );
        entry.insert("values".into(), serde_json::Value::Object(values));
        list.push(serde_json::Value::Object(entry));
    }
    let mut document = serde_json::Map::new();
    document.insert("schema_version".into(), serde_json::Value::from(1_u64));
    if let Some(name) = name {
        document.insert("name".into(), serde_json::Value::String(name.into()));
    }
    document.insert("entities".into(), serde_json::Value::Array(list));
    document.insert("prefabs".into(), serde_json::Value::Array(Vec::new()));
    // A saved file restores the world it captured: on reload the runtime
    // skips at_start entities, which the file already carries.
    document.insert("restores_world".into(), serde_json::Value::Bool(true));
    let mut out =
        serde_json::to_string_pretty(&serde_json::Value::Object(document)).map_err(|cause| {
            error(
                "scene.invalid_format",
                format!("The scene could not be serialized: {cause}."),
                None,
                "Report the serialization failure.",
            )
        })?;
    out.push('\n');
    Ok(out)
}

/// Writes canonical scene JSON atomically: a unique sibling temp file
/// (`create_new`, process ID plus a sequential attempt counter, never a
/// wall-clock read or a mutable static) followed by a rename. A failure never
/// truncates or replaces the pre-existing file.
pub fn save_scene_file(
    path: &Path,
    snapshots: &[EntitySnapshot],
    registry: &TypeRegistry,
    ids: Option<&LogicalIdMap>,
    name: Option<&str>,
) -> Result<(), SceneError> {
    let content = save_scene(snapshots, registry, ids, name)?;
    let parent = path.parent().ok_or_else(|| {
        error(
            "scene.invalid_format",
            format!("Save path {} has no parent directory.", path.display()),
            None,
            "Save into a directory inside the project.",
        )
    })?;
    let file_name = path.file_name().ok_or_else(|| {
        error(
            "scene.invalid_format",
            format!("Save path {} names no file.", path.display()),
            None,
            "Save to a file path such as scenes/arena.scene.json.",
        )
    })?;
    let mut attempt = 0_u32;
    loop {
        attempt = attempt.checked_add(1).ok_or_else(|| {
            error(
                "scene.invalid_format",
                format!(
                    "No free temp file name next to {} after {} attempts.",
                    path.display(),
                    u32::MAX
                ),
                None,
                "Remove stale .tmp files next to the target scene.",
            )
        })?;
        let mut temp_name = std::ffi::OsString::from(".");
        temp_name.push(file_name);
        temp_name.push(format!(".tmp-{}-{attempt}", std::process::id()));
        let temp = parent.join(temp_name);
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => file,
            Err(cause) if cause.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(cause) => {
                return Err(error(
                    "scene.invalid_format",
                    format!(
                        "Cannot create a temp file next to {}: {cause}.",
                        path.display()
                    ),
                    None,
                    "Check the directory's permissions.",
                ));
            }
        };
        if let Err(cause) = file.write_all(content.as_bytes()) {
            let _ = std::fs::remove_file(&temp);
            return Err(error(
                "scene.invalid_format",
                format!(
                    "Cannot write the temp file for {}: {cause}.",
                    path.display()
                ),
                None,
                "Check the filesystem for space and permissions.",
            ));
        }
        drop(file);
        if let Err(cause) = std::fs::rename(&temp, path) {
            let _ = std::fs::remove_file(&temp);
            return Err(error(
                "scene.invalid_format",
                format!(
                    "Cannot move the temp file over {}: {cause}.",
                    path.display()
                ),
                None,
                "Check the target file's permissions.",
            ));
        }
        return Ok(());
    }
}
