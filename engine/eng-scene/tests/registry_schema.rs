use std::collections::BTreeMap;

use eng_core::{Entity, InspectValue};
use eng_scene::{
    FieldSpec, KindSchema, ResolvedValue, SceneError, SceneFieldType, SceneValue, TypeRegistry,
};

type Test = Result<(), Box<dyn std::error::Error>>;
type Registration = Box<dyn Fn(&mut TypeRegistry) -> Result<(), SceneError>>;

struct Fighter {
    health: i64,
    target: Option<Entity>,
}

struct Alpha {
    link: Option<Entity>,
}

struct Beta {
    link: Option<Entity>,
}

fn field(
    name: &str,
    field_type: SceneFieldType,
    optional: bool,
    default: Option<SceneValue>,
    target_kind: Option<&str>,
) -> FieldSpec {
    FieldSpec {
        name: name.into(),
        field_type,
        optional,
        default,
        target_kind: target_kind.map(String::from),
        asset: None,
    }
}

fn schema(name: &str, fields: Vec<FieldSpec>) -> KindSchema {
    KindSchema {
        name: name.into(),
        fields: fields
            .into_iter()
            .map(|field| (field.name.clone(), field))
            .collect(),
    }
}

fn construct_fighter(values: &BTreeMap<String, ResolvedValue>) -> Result<Fighter, SceneError> {
    let health = match values.get("health") {
        Some(ResolvedValue::I64(health)) => *health,
        _ => {
            return Err(SceneError::new(
                "scene.type_mismatch",
                "health must be an i64",
                None,
                Some("fighter.health".into()),
                "Supply an integer health value.",
            ));
        }
    };
    let target = match values.get("target") {
        Some(ResolvedValue::Entity(entity)) => Some(*entity),
        _ => None,
    };
    Ok(Fighter { health, target })
}

fn inspect_fighter(fighter: &Fighter) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([
        ("health".into(), InspectValue::I64(fighter.health)),
        (
            "target".into(),
            fighter
                .target
                .map_or(InspectValue::Null, InspectValue::Entity),
        ),
    ])
}

fn construct_link(values: &BTreeMap<String, ResolvedValue>) -> Result<Option<Entity>, SceneError> {
    Ok(match values.get("link") {
        Some(ResolvedValue::Entity(entity)) => Some(*entity),
        _ => None,
    })
}

fn inspect_alpha(alpha: &Alpha) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([(
        "link".into(),
        alpha.link.map_or(InspectValue::Null, InspectValue::Entity),
    )])
}

fn inspect_beta(beta: &Beta) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([(
        "link".into(),
        beta.link.map_or(InspectValue::Null, InspectValue::Entity),
    )])
}

fn fighter_schema(target_kind: Option<&str>) -> KindSchema {
    schema(
        "fighter",
        vec![
            field("health", SceneFieldType::I64, false, None, None),
            field("target", SceneFieldType::Entity, true, None, target_kind),
        ],
    )
}

fn register_fighter(
    registry: &mut TypeRegistry,
    target_kind: Option<&str>,
) -> Result<(), SceneError> {
    registry.register::<Fighter>(
        fighter_schema(target_kind),
        construct_fighter,
        inspect_fighter,
    )?;
    Ok(())
}

#[test]
fn self_and_mutually_referencing_kinds_register_in_any_order() -> Test {
    for reverse in [false, true] {
        let mut registry = TypeRegistry::new();
        let mut registrations: Vec<Registration> = vec![
            Box::new(|registry| {
                registry.register::<Alpha>(
                    schema(
                        "alpha",
                        vec![field(
                            "link",
                            SceneFieldType::Entity,
                            true,
                            None,
                            Some("beta"),
                        )],
                    ),
                    |values| construct_link(values).map(|link| Alpha { link }),
                    inspect_alpha,
                )?;
                Ok(())
            }),
            Box::new(|registry| {
                registry.register::<Beta>(
                    schema(
                        "beta",
                        vec![field(
                            "link",
                            SceneFieldType::Entity,
                            true,
                            None,
                            Some("alpha"),
                        )],
                    ),
                    |values| construct_link(values).map(|link| Beta { link }),
                    inspect_beta,
                )?;
                Ok(())
            }),
        ];
        if reverse {
            registrations.reverse();
        }
        for register in registrations {
            register(&mut registry)?;
        }
        registry.validate()?;
        registry.to_json_schema()?;
    }
    // A kind pointing at itself.
    let mut registry = TypeRegistry::new();
    register_fighter(&mut registry, Some("fighter"))?;
    registry.validate()?;
    Ok(())
}

#[test]
fn unknown_target_kind_fails_validate_and_schema_generation() -> Test {
    let mut registry = TypeRegistry::new();
    register_fighter(&mut registry, Some("ghost"))?;
    for result in [registry.validate(), registry.to_json_schema().map(|_| ())] {
        let error = result.err().ok_or("accepted an unknown target_kind")?;
        assert_eq!(error.code, "scene.unknown_kind");
        assert!(error.message.contains("ghost"));
        assert!(!error.hint.is_empty());
    }
    Ok(())
}

#[test]
fn invalid_registrations_fail_closed_without_panicking() -> Test {
    let cases: Vec<(&str, KindSchema, &str)> = vec![
        (
            "invalid kind name",
            schema("Fighter", vec![]),
            "scene.invalid_format",
        ),
        (
            "invalid field name uppercase",
            schema(
                "fighter",
                vec![field("Health", SceneFieldType::I64, false, None, None)],
            ),
            "scene.invalid_format",
        ),
        (
            "invalid field name kebab",
            schema(
                "fighter",
                vec![field("foo-bar", SceneFieldType::I64, false, None, None)],
            ),
            "scene.invalid_format",
        ),
        (
            "mismatched default type",
            schema(
                "fighter",
                vec![field(
                    "health",
                    SceneFieldType::I64,
                    false,
                    Some(SceneValue::Bool(true)),
                    None,
                )],
            ),
            "scene.type_mismatch",
        ),
        (
            "non-finite f32 default",
            schema(
                "fighter",
                vec![field(
                    "speed",
                    SceneFieldType::F32,
                    false,
                    Some(SceneValue::F32(f32::NAN)),
                    None,
                )],
            ),
            "scene.type_mismatch",
        ),
        (
            "infinite f32 default",
            schema(
                "fighter",
                vec![field(
                    "speed",
                    SceneFieldType::F32,
                    false,
                    Some(SceneValue::F32(f32::INFINITY)),
                    None,
                )],
            ),
            "scene.type_mismatch",
        ),
        (
            "null default on a non-optional field",
            schema(
                "fighter",
                vec![field(
                    "health",
                    SceneFieldType::I64,
                    false,
                    Some(SceneValue::Null),
                    None,
                )],
            ),
            "scene.type_mismatch",
        ),
        (
            "non-null default on an entity field",
            schema(
                "fighter",
                vec![field(
                    "target",
                    SceneFieldType::Entity,
                    true,
                    Some(SceneValue::Entity("player".into())),
                    None,
                )],
            ),
            "scene.type_mismatch",
        ),
        (
            "target_kind on a non-entity field",
            schema(
                "fighter",
                vec![field(
                    "health",
                    SceneFieldType::I64,
                    false,
                    None,
                    Some("fighter"),
                )],
            ),
            "scene.invalid_format",
        ),
    ];
    for (case, kind_schema, code) in cases {
        let mut registry = TypeRegistry::new();
        let error = registry
            .register::<Fighter>(kind_schema, construct_fighter, inspect_fighter)
            .err()
            .ok_or("accepted an invalid registration")?;
        assert_eq!(error.code, code, "{case}");
        assert!(!error.hint.is_empty(), "{case}");
    }
    Ok(())
}

#[test]
fn duplicate_kind_name_and_duplicate_value_type_are_rejected() -> Test {
    let mut registry = TypeRegistry::new();
    register_fighter(&mut registry, Some("fighter"))?;
    let error = registry
        .register::<Alpha>(
            schema("fighter", vec![]),
            |values| construct_link(values).map(|link| Alpha { link }),
            inspect_alpha,
        )
        .err()
        .ok_or("accepted a duplicate kind name")?;
    assert_eq!(error.code, "scene.invalid_format");

    let mut registry = TypeRegistry::new();
    registry.register::<Alpha>(
        schema("alpha", vec![]),
        |values| construct_link(values).map(|link| Alpha { link }),
        inspect_alpha,
    )?;
    let error = registry
        .register::<Alpha>(
            schema("alpha-two", vec![]),
            |values| construct_link(values).map(|link| Alpha { link }),
            inspect_alpha,
        )
        .err()
        .ok_or("accepted a duplicate value type")?;
    assert_eq!(error.code, "scene.invalid_format");
    Ok(())
}

#[test]
fn json_schema_is_deterministic_and_kind_dispatched() -> Test {
    let build = |reverse: bool| -> Result<String, SceneError> {
        let mut registry = TypeRegistry::new();
        let mut registrations: Vec<Registration> = vec![
            Box::new(|registry| register_fighter(registry, Some("fighter"))),
            Box::new(|registry| {
                registry.register::<Alpha>(
                    schema(
                        "alpha",
                        vec![
                            field("name", SceneFieldType::String, true, None, None),
                            field(
                                "speed",
                                SceneFieldType::F32,
                                false,
                                Some(SceneValue::F32(1.5)),
                                None,
                            ),
                            field("count", SceneFieldType::U64, false, None, None),
                            field(
                                "active",
                                SceneFieldType::Bool,
                                false,
                                Some(SceneValue::Bool(true)),
                                None,
                            ),
                            field("link", SceneFieldType::Entity, true, None, Some("fighter")),
                        ],
                    ),
                    |values| construct_link(values).map(|link| Alpha { link }),
                    inspect_alpha,
                )?;
                Ok(())
            }),
        ];
        if reverse {
            registrations.reverse();
        }
        for register in registrations {
            register(&mut registry)?;
        }
        let schema = registry.to_json_schema()?;
        serde_json::to_string(&schema).map_err(|error| {
            SceneError::new(
                "scene.invalid_format",
                format!("schema does not serialize: {error}"),
                None,
                None,
                "Report this: generated schema must serialize.",
            )
        })
    };

    let forward = build(false)?;
    let repeated = build(false)?;
    let reversed = build(true)?;
    assert_eq!(forward, repeated);
    assert_eq!(forward, reversed);

    let schema: serde_json::Value = serde_json::from_str(&forward)?;
    let defs = schema["scene"]["$defs"]
        .as_object()
        .ok_or("missing $defs")?;
    // Both documents carry the same definitions so $refs stay document-local.
    assert_eq!(schema["prefab"]["$defs"], schema["scene"]["$defs"]);
    let keys: Vec<&str> = defs.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        ["alpha", "alpha_override", "fighter", "fighter_override"]
    );

    // Full kind schema requires fields with no default and no optional flag.
    let fighter = &defs["fighter"];
    assert_eq!(fighter["additionalProperties"], serde_json::json!(false));
    assert_eq!(fighter["required"], serde_json::json!(["health"]));
    assert_eq!(fighter["properties"]["health"]["type"], "integer");
    assert_eq!(
        fighter["properties"]["target"]["type"],
        serde_json::json!(["string", "null"])
    );
    assert_eq!(
        fighter["properties"]["target"]["pattern"],
        "^(self|/?(?!self(?:/|$))[a-z][a-z0-9-]*(/(?!self(?:/|$))[a-z][a-z0-9-]*)*)$"
    );
    assert_eq!(
        fighter["properties"]["target"]["x-marrow-target-kind"],
        "fighter"
    );
    // Overrides are partial: same properties, no required array.
    let fighter_override = &defs["fighter_override"];
    assert_eq!(fighter_override["properties"], fighter["properties"]);
    assert!(fighter_override.get("required").is_none());

    let alpha = &defs["alpha"];
    assert_eq!(alpha["required"], serde_json::json!(["count"]));
    assert_eq!(alpha["properties"]["active"]["type"], "boolean");
    assert_eq!(alpha["properties"]["count"]["type"], "integer");
    assert_eq!(alpha["properties"]["speed"]["type"], "number");
    assert_eq!(
        alpha["properties"]["name"]["type"],
        serde_json::json!(["string", "null"])
    );

    // Scene entities dispatch by kind, requiring values when a kind has
    // required fields.
    let scene = &schema["scene"];
    assert_eq!(scene["additionalProperties"], serde_json::json!(false));
    let branches = scene["properties"]["entities"]["items"]["oneOf"]
        .as_array()
        .ok_or("missing oneOf dispatch")?;
    assert_eq!(branches.len(), 2);
    let fighter_branch = branches
        .iter()
        .find(|branch| branch["properties"]["kind"]["const"] == "fighter")
        .ok_or("missing fighter branch")?;
    assert_eq!(
        fighter_branch["properties"]["values"]["$ref"],
        "#/$defs/fighter"
    );
    assert!(
        fighter_branch["required"]
            .as_array()
            .is_some_and(|required| { required.iter().any(|entry| entry == "values") })
    );
    let alpha_branch = branches
        .iter()
        .find(|branch| branch["properties"]["kind"]["const"] == "alpha")
        .ok_or("missing alpha branch")?;
    assert_eq!(
        alpha_branch["properties"]["values"]["$ref"],
        "#/$defs/alpha"
    );

    // Prefab entities dispatch against partial override schemas.
    let prefab = &schema["prefab"];
    let prefab_branches = prefab["properties"]["entities"]["items"]["oneOf"]
        .as_array()
        .ok_or("missing prefab oneOf dispatch")?;
    let fighter_prefab_branch = prefab_branches
        .iter()
        .find(|branch| branch["properties"]["kind"]["const"] == "fighter")
        .ok_or("missing fighter prefab branch")?;
    assert_eq!(
        fighter_prefab_branch["properties"]["values"]["$ref"],
        "#/$defs/fighter_override"
    );
    assert!(
        fighter_prefab_branch["required"]
            .as_array()
            .is_some_and(|required| { !required.iter().any(|entry| entry == "values") })
    );

    // Prefab instance overrides accept any kind's partial object.
    let overrides = &scene["properties"]["prefabs"]["items"]["properties"]["overrides"];
    let any_of = overrides["additionalProperties"]["anyOf"]
        .as_array()
        .ok_or("missing overrides anyOf")?;
    assert_eq!(any_of.len(), 2);
    Ok(())
}

#[test]
fn schema_patterns_reject_self_segments_exactly_like_the_loader() -> Test {
    let mut registry = TypeRegistry::new();
    register_fighter(&mut registry, None)?;
    let schema = registry.to_json_schema()?;
    // Segment grammar in ECMA-262 form: a kebab-case segment that is never
    // exactly "self", the loader's reserved token.
    let segment = "^(?!self$)[a-z][a-z0-9-]*$";
    let expanded = "^(?!self(?:/|$))[a-z][a-z0-9-]*(/(?!self(?:/|$))[a-z][a-z0-9-]*)*$";

    let scene_branch = &schema["scene"]["properties"]["entities"]["items"]["oneOf"][0];
    assert_eq!(scene_branch["properties"]["id"]["pattern"], expanded);
    let prefab_branch = &schema["prefab"]["properties"]["entities"]["items"]["oneOf"][0];
    assert_eq!(prefab_branch["properties"]["id"]["pattern"], segment);
    let instance = &schema["scene"]["properties"]["prefabs"]["items"]["properties"]["id"];
    assert_eq!(instance["pattern"], segment);
    Ok(())
}

#[test]
fn override_names_have_the_pattern_of_expanded_ids() -> Test {
    let mut registry = TypeRegistry::new();
    register_fighter(&mut registry, None)?;
    let schema = registry.to_json_schema()?;
    for document in ["scene", "prefab"] {
        let properties = &schema[document]["properties"];
        let scene = &schema["scene"]["properties"]["entities"]["items"]["oneOf"][0];
        assert_eq!(
            properties["prefabs"]["items"]["properties"]["overrides"]["propertyNames"]["pattern"],
            scene["properties"]["id"]["pattern"],
            "{document}: an override names an entity like an expanded ID"
        );
    }
    Ok(())
}

/// Draft 2020-12 forbids an empty `oneOf` or `anyOf`.
#[test]
fn without_kinds_the_schema_takes_no_entity_and_no_override() -> Test {
    let schema = TypeRegistry::new().to_json_schema()?;
    for document in ["scene", "prefab"] {
        let properties = &schema[document]["properties"];
        assert_eq!(properties["entities"]["items"], false, "{document}");
        let overrides = &properties["prefabs"]["items"]["properties"]["overrides"];
        assert_eq!(overrides["additionalProperties"], false, "{document}");
    }
    Ok(())
}

#[test]
fn a_registered_kind_constructs_and_inspects_its_values() -> Test {
    let mut registry = TypeRegistry::new();
    register_fighter(&mut registry, None)?;
    let values = BTreeMap::from([("health".into(), ResolvedValue::I64(4))]);
    let fighter = registry.construct("fighter", &values)?;
    assert_eq!(
        registry.inspect("fighter", fighter.as_ref())?,
        BTreeMap::from([
            ("health".into(), InspectValue::I64(4)),
            ("target".into(), InspectValue::Null),
        ])
    );
    let error = registry
        .inspect("ghost", fighter.as_ref())
        .err()
        .ok_or("inspected an unregistered kind")?;
    assert_eq!(error.code, "scene.unknown_kind");
    Ok(())
}

#[test]
fn an_optional_field_may_default_to_null() -> Test {
    let mut registry = TypeRegistry::new();
    let null = Some(SceneValue::Null);
    registry.register::<Alpha>(
        schema(
            "alpha",
            vec![field("speed", SceneFieldType::F32, true, null, None)],
        ),
        |_| Ok(Alpha { link: None }),
        inspect_alpha,
    )?;
    registry.validate()?;
    Ok(())
}

#[test]
fn a_mismatched_default_names_the_field_type() -> Test {
    let error = TypeRegistry::new()
        .register::<Alpha>(
            schema(
                "alpha",
                vec![field(
                    "count",
                    SceneFieldType::U64,
                    false,
                    Some(SceneValue::Bool(true)),
                    None,
                )],
            ),
            |_| Ok(Alpha { link: None }),
            inspect_alpha,
        )
        .err()
        .ok_or("accepted a mismatched default")?;
    assert!(error.message.contains("not u64"), "{}", error.message);
    Ok(())
}

#[test]
fn the_schema_bounds_integers_and_requires_values_only_when_needed() -> Test {
    let mut registry = TypeRegistry::new();
    registry.register::<Alpha>(
        schema(
            "alpha",
            vec![
                field("signed", SceneFieldType::I64, true, None, None),
                field(
                    "unsigned",
                    SceneFieldType::U64,
                    false,
                    Some(SceneValue::U64(1)),
                    None,
                ),
            ],
        ),
        |_| Ok(Alpha { link: None }),
        inspect_alpha,
    )?;
    let schema = registry.to_json_schema()?;
    let properties = &schema["scene"]["$defs"]["alpha"]["properties"];
    assert_eq!(properties["signed"]["minimum"], i64::MIN);
    assert_eq!(properties["signed"]["maximum"], i64::MAX);
    assert_eq!(properties["unsigned"]["minimum"], 0);
    assert_eq!(properties["unsigned"]["maximum"], u64::MAX);
    // One field is optional and the other has a default, so an entity may
    // leave out "values".
    assert_eq!(
        schema["scene"]["properties"]["entities"]["items"]["oneOf"][0]["required"],
        serde_json::json!(["id", "kind"])
    );
    Ok(())
}
