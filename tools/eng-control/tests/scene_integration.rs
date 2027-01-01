use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use eng_brick::{GameManifest, link};
use eng_control::project::{check_project, check_project_with_registry};
use eng_control::recording::Recorded;
use eng_control::schema::describe;
use eng_control::{
    EngineError, ErrorClass, Request, SessionHandle, jsonrpc, mcp, project_schema_with_registry,
};
use eng_core::{Entity, InspectValue};
use eng_scene::{FieldSpec, KindSchema, ResolvedValue, SceneError, SceneFieldType, TypeRegistry};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn std::error::Error>>;

struct Probe(InspectValue);

fn probe_session(value: InspectValue) -> Result<SessionHandle, Box<dyn std::error::Error>> {
    let game = GameManifest::parse("game.toml", "[bricks]\n")?;
    let mut linked = link(&game, &[])?;
    linked.entity("probe", |kind| {
        kind.at_start(Probe(value))
            .inspect_with(|probe| BTreeMap::from([("speed".into(), probe.0.clone())]));
    });
    Ok(SessionHandle::start(Recorded::new(linked.initialize()?)))
}

fn inspect_over_jsonrpc(session: &SessionHandle) -> Result<Value, Box<dyn std::error::Error>> {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "inspect", "params": {} });
    let mut output = Vec::new();
    jsonrpc::serve_reader_writer(
        Some(session),
        Cursor::new(format!("{request}\n")),
        &mut output,
        false,
    )?;
    Ok(serde_json::from_slice(&output)?)
}

/// Shuts the session down when the input ends, so call it last.
fn inspect_over_mcp(session: &SessionHandle) -> Result<Value, Box<dyn std::error::Error>> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "eng_inspect", "arguments": {} }
    });
    let mut output = Vec::new();
    mcp::serve_stdio(
        Some(session),
        Cursor::new(format!("{request}\n")),
        &mut output,
    )?;
    Ok(serde_json::from_slice(&output)?)
}

#[test]
fn inspect_encodes_null_and_finite_floats_on_every_transport() -> Test {
    for (value, expected) in [
        (InspectValue::Null, Value::Null),
        (InspectValue::F32(1.5), json!(1.5)),
    ] {
        let session = probe_session(value)?;
        let direct = session.dispatch(&Request::new("inspect", json!({})))?;
        let entity = &direct["entities"][0];
        assert_eq!(entity["values"].get("speed"), Some(&expected));

        assert_eq!(inspect_over_jsonrpc(&session)?["result"], direct);

        let over_mcp = inspect_over_mcp(&session)?;
        assert_eq!(over_mcp["result"]["isError"], false);
        assert_eq!(over_mcp["result"]["structuredContent"], direct);
    }
    Ok(())
}

#[test]
fn inspect_rejects_non_finite_floats_on_every_transport() -> Test {
    for number in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let session = probe_session(InspectValue::F32(number))?;
        let error = session
            .dispatch(&Request::new("inspect", json!({})))
            .err()
            .ok_or("inspect hid a non-finite float")?;
        assert_eq!(error.code, "inspect.non_finite_float");
        assert_eq!(error.class(), ErrorClass::Runtime);
        assert_eq!(error.cli_exit_code(), 1);
        assert!(error.message.contains("\"speed\""));
        assert!(!error.hint.is_empty());

        // The session stays usable, and the message names a real entity ID.
        let status = session.dispatch(&Request::new("status", json!({})))?;
        assert_eq!(status["state"], "paused");
        let id = error
            .message
            .split(|c: char| !c.is_ascii_digit())
            .find_map(|part| part.parse::<u64>().ok())
            .ok_or("the message names no entity ID")?;
        let by_id = session
            .dispatch(&Request::new("inspect", json!({ "entity": id })))
            .err()
            .ok_or("inspect by ID hid a non-finite float")?;
        assert_eq!(by_id.code, "inspect.non_finite_float");

        let over_rpc = inspect_over_jsonrpc(&session)?;
        assert_eq!(over_rpc["error"]["code"], -32003);
        assert_eq!(over_rpc["error"]["data"], serde_json::to_value(&error)?);

        let over_mcp = inspect_over_mcp(&session)?;
        assert_eq!(over_mcp["result"]["isError"], true);
        assert_eq!(
            over_mcp["result"]["structuredContent"],
            serde_json::to_value(&error)?
        );
    }
    Ok(())
}

struct Unit {
    power: i64,
    ally: Option<Entity>,
}

struct Beacon;

fn field(name: &str, field_type: SceneFieldType, optional: bool) -> (String, FieldSpec) {
    let spec = FieldSpec {
        name: name.into(),
        field_type,
        optional,
        default: None,
        target_kind: (field_type == SceneFieldType::Entity).then(|| "unit".into()),
        asset: None,
    };
    (name.into(), spec)
}

fn registry() -> Result<TypeRegistry, SceneError> {
    let mut registry = TypeRegistry::new();
    registry.register::<Unit>(
        KindSchema {
            name: "unit".into(),
            fields: BTreeMap::from([
                field("power", SceneFieldType::I64, false),
                field("ally", SceneFieldType::Entity, true),
            ]),
        },
        |values| {
            Ok(Unit {
                power: match values.get("power") {
                    Some(ResolvedValue::I64(power)) => *power,
                    _ => 0,
                },
                ally: match values.get("ally") {
                    Some(ResolvedValue::Entity(ally)) => Some(*ally),
                    _ => None,
                },
            })
        },
        |unit| {
            BTreeMap::from([
                ("power".into(), InspectValue::I64(unit.power)),
                (
                    "ally".into(),
                    unit.ally.map_or(InspectValue::Null, InspectValue::Entity),
                ),
            ])
        },
    )?;
    registry.register::<Beacon>(
        KindSchema {
            name: "beacon".into(),
            fields: BTreeMap::new(),
        },
        |_| Ok(Beacon),
        |_| BTreeMap::new(),
    )?;
    Ok(registry)
}

fn write(root: &Path, relative: &str, body: &str) -> Test {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, body)?;
    Ok(())
}

fn project(tag: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("eng-control-t6-{}-{tag}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    write(&root, "game.toml", "[bricks]\n")?;
    Ok(root)
}

fn scene(entity: &str) -> String {
    format!(r#"{{ "schema_version": 1, "entities": [ {entity} ] }}"#)
}

#[test]
fn stock_check_accepts_what_only_a_registry_can_reject() -> Test {
    let root = project("typed")?;
    for (entity, code, location) in [
        (
            r#"{ "id": "a", "kind": "ghost", "values": {} }"#,
            "scene.unknown_kind",
            "a",
        ),
        (
            r#"{ "id": "a", "kind": "unit", "values": { "power": 1, "mana": 2 } }"#,
            "scene.unknown_field",
            "a.mana",
        ),
        (
            r#"{ "id": "a", "kind": "unit", "values": { "power": 1.0 } }"#,
            "scene.type_mismatch",
            "a.power",
        ),
        (
            r#"{ "id": "a", "kind": "unit", "values": {} }"#,
            "scene.missing_field",
            "a.power",
        ),
        (
            r#"{ "id": "a", "kind": "unit", "values": { "power": 1, "ally": "nobody" } }"#,
            "scene.dangling_ref",
            "a.ally",
        ),
        (
            r#"{ "id": "a", "kind": "unit", "values": { "power": 1, "ally": "b" } }, { "id": "b", "kind": "beacon", "values": {} }"#,
            "scene.type_mismatch",
            "a.ally",
        ),
    ] {
        write(&root, "scenes/a.scene.json", &scene(entity))?;
        check_project(&root)?;
        let error = check_project_with_registry(&root, &registry()?)
            .err()
            .ok_or_else(|| format!("the typed check accepted {entity}"))?;
        assert_eq!(error.code, code, "{entity}");
        assert_eq!(error.class(), ErrorClass::Project);
        assert_eq!(error.file(), Some("scenes/a.scene.json"), "{entity}");
        assert!(
            error.message.starts_with(&format!("{location}: ")),
            "{}",
            error.message
        );
        assert!(!error.hint.is_empty());
    }
    Ok(())
}

#[test]
fn scenes_and_registries_leave_the_brick_plan_untouched() -> Test {
    let root = project("valid")?;
    let without_scenes = check_project(&root)?;
    write(
        &root,
        "game.toml",
        "start_scene = \"scenes/a.scene.json\"\n[bricks]\n",
    )?;
    write(
        &root,
        "prefabs/pair.prefab.json",
        &scene(r#"{ "id": "b", "kind": "unit", "values": { "power": 2 } }"#),
    )?;
    write(
        &root,
        "scenes/a.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/pair.prefab.json" } ] }"#,
    )?;
    assert_eq!(check_project(&root)?, without_scenes);
    assert_eq!(
        check_project_with_registry(&root, &registry()?)?,
        without_scenes
    );
    Ok(())
}

#[test]
fn checks_load_the_start_scene_even_outside_the_scenes_folder() -> Test {
    let root = project("start-scene")?;
    write(
        &root,
        "game.toml",
        "start_scene = \"levels/first.scene.json\"\n[bricks]\n",
    )?;
    let missing = check_project(&root)
        .err()
        .ok_or("accepted a missing start_scene")?;
    assert_eq!(missing.class(), ErrorClass::Project);
    assert!(missing.message.contains("levels/first.scene.json"));
    assert_eq!(missing.file(), Some("game.toml"));

    write(&root, "levels/first.scene.json", "{")?;
    for error in [
        check_project(&root).err(),
        check_project_with_registry(&root, &registry()?).err(),
    ] {
        let error = error.ok_or("accepted a broken start_scene")?;
        assert_eq!(error.code, "scene.invalid_format");
        assert_eq!(error.file(), Some("levels/first.scene.json"));
    }
    Ok(())
}

#[test]
fn every_scene_code_maps_to_a_project_error() {
    for code in [
        "scene.invalid_format",
        "scene.unsupported_version",
        "scene.prefab_not_found",
        "scene.prefab_cycle",
        "scene.duplicate_entity",
        "scene.unknown_kind",
        "scene.unknown_field",
        "scene.type_mismatch",
        "scene.missing_field",
        "scene.dangling_ref",
        "scene.invalid_override",
    ] {
        let mapped = EngineError::from(SceneError::new(
            code,
            "Broken.",
            Some("scenes/a.scene.json".into()),
            Some("a.power".into()),
            "Fix it.",
        ));
        assert_eq!(mapped.code, code);
        assert_eq!(mapped.message, "a.power: Broken.");
        assert_eq!(mapped.hint, "Fix it.");
        assert_eq!(mapped.file(), Some("scenes/a.scene.json"));
        assert_eq!(mapped.cli_exit_code(), 1);
        assert_eq!(mapped.jsonrpc_code(), -32002);
    }
    let bare = EngineError::from(SceneError::new(
        "scene.invalid_format",
        "Broken.",
        None,
        None,
        "Fix it.",
    ));
    assert_eq!(bare.message, "Broken.");
    assert_eq!(bare.file(), None);
}

#[test]
fn project_schema_includes_the_scene_schema_only_with_a_registry() -> Test {
    let root = project("schema")?;
    let stock = describe("project", Some(&root), None)?;
    assert_eq!(project_schema_with_registry(&root, None)?, stock);
    assert!(stock.get("scene_schema").is_none());

    let registry = registry()?;
    let mut typed = project_schema_with_registry(&root, Some(&registry))?;
    let scene_schema = typed
        .as_object_mut()
        .and_then(|payload| payload.remove("scene_schema"))
        .ok_or("the scene schema is missing")?;
    assert_eq!(
        serde_json::to_string(&scene_schema)?,
        serde_json::to_string(&registry.to_json_schema()?)?
    );
    assert_eq!(typed, stock);
    Ok(())
}
