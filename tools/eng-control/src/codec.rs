use std::collections::BTreeMap;

use eng_brick::{ControlArgs, ControlValue, FieldType};
use eng_core::{Entity, EntitySnapshot, InspectValue, Tick};
use serde_json::{Map, Value, json};

use crate::error::{EngineError, ErrorClass};

/// Decodes raw JSON parameters strictly against a control's declared schema.
/// Rejects coercion (`"1"` for `i64`, `1.5` for `u64`, `1` for `bool`, invalid
/// `Entity` bits), missing parameters, and extra parameters before touching
/// `ControlBus`.
pub fn decode_args(
    schema: &BTreeMap<String, FieldType>,
    raw: &Value,
    entity_from_bits: impl Fn(u64) -> Option<Entity>,
) -> Result<ControlArgs, EngineError> {
    let hint = "Supply all declared parameters with their exact JSON types and no extra keys.";
    let obj = raw.as_object().ok_or_else(|| {
        EngineError::usage(
            "control.invalid_params",
            "Control params must be a JSON object.",
            hint,
        )
    })?;

    for key in obj.keys() {
        if !schema.contains_key(key) {
            return Err(EngineError::usage(
                "control.invalid_params",
                format!("Unknown control parameter {key:?}."),
                "Remove the extra parameter.",
            ));
        }
    }

    let mut out = ControlArgs::new();
    for (name, ty) in schema {
        let value = obj.get(name).ok_or_else(|| {
            EngineError::usage(
                "control.invalid_params",
                format!("Missing required control parameter {name:?}."),
                hint,
            )
        })?;
        let decoded = decode_value(name, *ty, value, &entity_from_bits)?;
        out.insert(name.clone(), decoded);
    }
    Ok(out)
}

fn decode_value(
    name: &str,
    ty: FieldType,
    value: &Value,
    entity_from_bits: &impl Fn(u64) -> Option<Entity>,
) -> Result<ControlValue, EngineError> {
    let invalid = |expected: &str| {
        EngineError::usage(
            "control.invalid_params",
            format!("Parameter {name:?} must be a {expected}."),
            format!("Pass an exact {expected} value for {name:?} without coercion."),
        )
    };
    match ty {
        FieldType::Bool => value
            .as_bool()
            .map(ControlValue::Bool)
            .ok_or_else(|| invalid("bool")),
        FieldType::I64 => value
            .as_i64()
            .map(ControlValue::I64)
            .ok_or_else(|| invalid("i64")),
        FieldType::U64 => value
            .as_u64()
            .map(ControlValue::U64)
            .ok_or_else(|| invalid("u64")),
        FieldType::F32 => {
            if !value.is_number() {
                return Err(invalid("f32"));
            }
            if let Some(n) = value.as_i64() {
                let narrow = n as f32;
                if !narrow.is_finite() || (narrow as i128) != i128::from(n) {
                    return Err(EngineError::usage(
                        "control.invalid_params",
                        format!(
                            "Parameter {name:?} integer {n} cannot be represented exactly as f32."
                        ),
                        "Pass an exact f32 value (whole numbers beyond +/-16777216 lose precision).",
                    ));
                }
                return Ok(ControlValue::F32(narrow));
            }
            if let Some(n) = value.as_u64() {
                let narrow = n as f32;
                if !narrow.is_finite() || (narrow as u128) != u128::from(n) {
                    return Err(EngineError::usage(
                        "control.invalid_params",
                        format!(
                            "Parameter {name:?} integer {n} cannot be represented exactly as f32."
                        ),
                        "Pass an exact f32 value (whole numbers beyond 16777216 lose precision).",
                    ));
                }
                return Ok(ControlValue::F32(narrow));
            }
            let raw = value.as_f64().ok_or_else(|| invalid("f32"))?;
            let narrow = raw as f32;
            if !raw.is_finite() || !narrow.is_finite() {
                return Err(invalid("finite f32"));
            }
            if raw.fract() == 0.0 && f64::from(narrow) != raw {
                return Err(EngineError::usage(
                    "control.invalid_params",
                    format!(
                        "Parameter {name:?} whole number {raw} cannot be represented exactly as f32."
                    ),
                    "Pass an exact f32 value (whole numbers beyond +/-16777216 lose precision).",
                ));
            }
            Ok(ControlValue::F32(narrow))
        }
        FieldType::String => value
            .as_str()
            .map(|s| ControlValue::String(s.to_owned()))
            .ok_or_else(|| invalid("string")),
        FieldType::Entity => value
            .as_u64()
            .and_then(entity_from_bits)
            .map(ControlValue::Entity)
            .ok_or_else(|| invalid("valid entity id (u64)")),
    }
}

/// Encodes one inspected field. JSON has no `NaN` or infinity and would write
/// them as `null`, which already means an empty optional field.
fn encode_inspect_value(
    entity: Entity,
    field: &str,
    value: &InspectValue,
) -> Result<Value, EngineError> {
    Ok(match value {
        InspectValue::Bool(v) => json!(v),
        InspectValue::I64(v) => json!(v),
        InspectValue::U64(v) => json!(v),
        InspectValue::F32(v) if !v.is_finite() => {
            return Err(EngineError::new(
                ErrorClass::Runtime,
                "inspect.non_finite_float",
                format!("Entity {} field {field:?} holds {v}.", entity.to_bits()),
                "Keep NaN and infinity out of entity values.",
            ));
        }
        InspectValue::F32(v) => json!(v),
        InspectValue::String(v) => json!(v),
        InspectValue::Entity(v) => json!(v.to_bits()),
        InspectValue::Null => Value::Null,
    })
}

fn encode_one(snapshot: &EntitySnapshot) -> Result<Value, EngineError> {
    let mut values = Map::new();
    for (k, v) in &snapshot.values {
        values.insert(k.clone(), encode_inspect_value(snapshot.id, k, v)?);
    }
    Ok(json!({
        "id": snapshot.id.to_bits(),
        "kind": snapshot.kind,
        "values": Value::Object(values),
    }))
}

/// Filters and encodes host-only entity snapshots for `inspect`.
pub fn encode_snapshots(
    tick: Tick,
    snapshots: &[EntitySnapshot],
    defined_kinds: &[String],
    kind: Option<&str>,
    entity: Option<u64>,
) -> Result<Value, EngineError> {
    if let Some(kind_name) = kind
        && !defined_kinds.iter().any(|k| k == kind_name)
    {
        return Err(EngineError::usage(
            "inspect.unknown_kind",
            format!("Unknown entity kind {kind_name:?}."),
            "Call `inspect` with no filter to inspect defined entity kinds.",
        ));
    }

    let filtered: Vec<&EntitySnapshot> = snapshots
        .iter()
        .filter(|s| kind.is_none_or(|k| s.kind == k))
        .filter(|s| entity.is_none_or(|id| s.id.to_bits() == id))
        .collect();

    if let Some(id) = entity
        && filtered.is_empty()
    {
        return Err(EngineError::usage(
            "inspect.unknown_entity",
            format!("No living entity with id {id}."),
            "Pass a living entity id returned by `inspect`.",
        ));
    }

    let entities = filtered
        .into_iter()
        .map(encode_one)
        .collect::<Result<Vec<Value>, _>>()?;
    Ok(json!({
        "tick": tick.0,
        "entities": entities,
    }))
}
