use serde_json::{Map, Value, json};

use crate::SceneError;
use crate::registry::{FieldSpec, SceneFieldType, TypeRegistry};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";
// Each lookahead rejects the loader's reserved token "self" as a whole
// segment while keeping names like "selfish" or "myself" legal.
const ENTITY_PATTERN: &str =
    "^(self|/?(?!self(?:/|$))[a-z][a-z0-9-]*(/(?!self(?:/|$))[a-z][a-z0-9-]*)*)$";
const SEGMENT_PATTERN: &str = "^(?!self$)[a-z][a-z0-9-]*$";
const EXPANDED_PATTERN: &str = "^(?!self(?:/|$))[a-z][a-z0-9-]*(/(?!self(?:/|$))[a-z][a-z0-9-]*)*$";

fn object(entries: impl IntoIterator<Item = (String, Value)>) -> Value {
    Value::Object(entries.into_iter().collect::<Map<String, Value>>())
}

fn field_schema(spec: &FieldSpec) -> Value {
    let mut entries = Vec::new();
    let base = match spec.field_type {
        SceneFieldType::Bool => json!("boolean"),
        SceneFieldType::I64 => json!("integer"),
        SceneFieldType::U64 => json!("integer"),
        SceneFieldType::F32 => json!("number"),
        SceneFieldType::String => json!("string"),
        SceneFieldType::Entity => json!("string"),
    };
    let typed = match spec.optional {
        true => json!([base, "null"]),
        false => base,
    };
    entries.push(("type".into(), typed));
    if let Some(kind) = &spec.asset {
        entries.push(("x-marrow-asset".into(), json!(kind)));
    }
    match spec.field_type {
        SceneFieldType::I64 => {
            entries.push(("minimum".into(), json!(i64::MIN)));
            entries.push(("maximum".into(), json!(i64::MAX)));
        }
        SceneFieldType::U64 => {
            entries.push(("minimum".into(), json!(0_u64)));
            entries.push(("maximum".into(), json!(u64::MAX)));
        }
        SceneFieldType::Entity => {
            entries.push(("pattern".into(), json!(ENTITY_PATTERN)));
            if let Some(target) = &spec.target_kind {
                entries.push(("x-marrow-target-kind".into(), json!(target)));
            }
        }
        _ => {}
    }
    object(entries)
}

fn kind_def(fields: &crate::registry::KindSchema, partial: bool) -> Value {
    let properties = object(
        fields
            .fields
            .values()
            .map(|spec| (spec.name.clone(), field_schema(spec))),
    );
    let mut entries = vec![
        ("type".into(), json!("object")),
        ("additionalProperties".into(), json!(false)),
        ("properties".into(), properties),
    ];
    if !partial {
        let required: Vec<Value> = fields
            .fields
            .values()
            .filter(|spec| !spec.optional && spec.default.is_none())
            .map(|spec| json!(spec.name))
            .collect();
        entries.push(("required".into(), Value::Array(required)));
    }
    object(entries)
}

fn entity_branch(kind: &crate::registry::KindSchema, partial: bool, id_pattern: &str) -> Value {
    let suffix = match partial {
        true => "_override",
        false => "",
    };
    let mut required = vec![json!("id"), json!("kind")];
    let has_required = kind
        .fields
        .values()
        .any(|spec| !spec.optional && spec.default.is_none());
    if !partial && has_required {
        required.push(json!("values"));
    }
    object([
        ("type".into(), json!("object")),
        ("additionalProperties".into(), json!(false)),
        ("required".into(), Value::Array(required)),
        (
            "properties".into(),
            object([
                (
                    "id".into(),
                    object([
                        ("type".into(), json!("string")),
                        ("pattern".into(), json!(id_pattern)),
                    ]),
                ),
                ("kind".into(), object([("const".into(), json!(kind.name))])),
                (
                    "values".into(),
                    object([(
                        "$ref".into(),
                        json!(format!("#/$defs/{}{suffix}", kind.name)),
                    )]),
                ),
            ]),
        ),
    ])
}

/// One of these schemas, or nothing at all: Draft 2020-12 forbids an empty list.
fn choice(keyword: &str, schemas: Vec<Value>) -> Value {
    if schemas.is_empty() {
        return json!(false);
    }
    object([(keyword.into(), Value::Array(schemas))])
}

fn prefab_instance_schema(any_of: Vec<Value>) -> Value {
    object([
        ("type".into(), json!("object")),
        ("additionalProperties".into(), json!(false)),
        ("required".into(), json!(["id", "prefab"])),
        (
            "properties".into(),
            object([
                (
                    "id".into(),
                    object([
                        ("type".into(), json!("string")),
                        ("pattern".into(), json!(SEGMENT_PATTERN)),
                    ]),
                ),
                ("prefab".into(), object([("type".into(), json!("string"))])),
                (
                    "overrides".into(),
                    object([
                        ("type".into(), json!("object")),
                        (
                            "propertyNames".into(),
                            object([("pattern".into(), json!(EXPANDED_PATTERN))]),
                        ),
                        ("additionalProperties".into(), choice("anyOf", any_of)),
                    ]),
                ),
            ]),
        ),
    ])
}

fn document(registry: &TypeRegistry, scene: bool, defs: &Value) -> Result<Value, SceneError> {
    let mut properties = vec![(
        "schema_version".into(),
        object([("const".into(), json!(1))]),
    )];
    if scene {
        properties.push(("name".into(), object([("type".into(), json!("string"))])));
        properties.push((
            "restores_world".into(),
            object([("type".into(), json!("boolean"))]),
        ));
    }
    let branches = registry
        .kinds()
        .map(|kind| {
            entity_branch(
                kind,
                !scene,
                if scene {
                    EXPANDED_PATTERN
                } else {
                    SEGMENT_PATTERN
                },
            )
        })
        .collect();
    let any_of = registry
        .kinds()
        .map(|kind| {
            object([(
                "$ref".into(),
                json!(format!("#/$defs/{}_override", kind.name)),
            )])
        })
        .collect();
    properties.push((
        "entities".into(),
        object([
            ("type".into(), json!("array")),
            ("items".into(), choice("oneOf", branches)),
        ]),
    ));
    properties.push((
        "prefabs".into(),
        object([
            ("type".into(), json!("array")),
            ("items".into(), prefab_instance_schema(any_of)),
        ]),
    ));
    Ok(object([
        ("$schema".into(), json!(DRAFT)),
        ("type".into(), json!("object")),
        ("additionalProperties".into(), json!(false)),
        ("required".into(), json!(["schema_version"])),
        ("properties".into(), object(properties)),
        ("$defs".into(), defs.clone()),
    ]))
}

impl TypeRegistry {
    /// The deterministic Draft 2020-12 bundle `{ "scene", "prefab" }` for every
    /// registered kind. Validates the registry first.
    pub fn to_json_schema(&self) -> Result<Value, SceneError> {
        self.validate()?;
        let defs = object(self.kinds().flat_map(|kind| {
            [
                (kind.name.clone(), kind_def(kind, false)),
                (format!("{}_override", kind.name), kind_def(kind, true)),
            ]
        }));
        Ok(object([
            ("scene".into(), document(self, true, &defs)?),
            ("prefab".into(), document(self, false, &defs)?),
        ]))
    }
}
