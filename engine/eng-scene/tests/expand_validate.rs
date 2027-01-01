use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eng_core::{Entity, InspectValue};
use eng_scene::{
    ExpandedScene, FieldSpec, KindSchema, ResolvedValue, SceneError, SceneFieldType, SceneValue,
    TypeRegistry, expand_and_validate_scene, expand_scene_structural, validate_prefab_structural,
    validate_prefab_typed, validate_project, validate_project_structural,
};

type Test = Result<(), Box<dyn std::error::Error>>;

struct Fighter {
    health: i64,
    speed: Option<f32>,
    target: Option<Entity>,
}

struct Crystal {
    power: u64,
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
        _ => 0,
    };
    let speed = match values.get("speed") {
        Some(ResolvedValue::F32(speed)) => Some(*speed),
        _ => None,
    };
    let target = match values.get("target") {
        Some(ResolvedValue::Entity(entity)) => Some(*entity),
        _ => None,
    };
    Ok(Fighter {
        health,
        speed,
        target,
    })
}

fn inspect_fighter(fighter: &Fighter) -> BTreeMap<String, InspectValue> {
    let mut values = BTreeMap::from([("health".into(), InspectValue::I64(fighter.health))]);
    values.insert(
        "speed".into(),
        fighter.speed.map_or(InspectValue::Null, InspectValue::F32),
    );
    values.insert(
        "target".into(),
        fighter
            .target
            .map_or(InspectValue::Null, InspectValue::Entity),
    );
    values
}

fn construct_crystal(values: &BTreeMap<String, ResolvedValue>) -> Result<Crystal, SceneError> {
    let power = match values.get("power") {
        Some(ResolvedValue::U64(power)) => *power,
        _ => 0,
    };
    Ok(Crystal { power })
}

fn inspect_crystal(crystal: &Crystal) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([("power".into(), InspectValue::U64(crystal.power))])
}

fn registry() -> Result<TypeRegistry, SceneError> {
    let mut registry = TypeRegistry::new();
    registry.register::<Fighter>(
        schema(
            "fighter",
            vec![
                field("health", SceneFieldType::I64, false, None, None),
                field(
                    "speed",
                    SceneFieldType::F32,
                    true,
                    Some(SceneValue::F32(1.5)),
                    None,
                ),
                field(
                    "target",
                    SceneFieldType::Entity,
                    true,
                    None,
                    Some("fighter"),
                ),
            ],
        ),
        construct_fighter,
        inspect_fighter,
    )?;
    registry.register::<Crystal>(
        schema(
            "crystal",
            vec![field(
                "power",
                SceneFieldType::U64,
                false,
                Some(SceneValue::U64(1)),
                None,
            )],
        ),
        construct_crystal,
        inspect_crystal,
    )?;
    Ok(registry)
}

fn project(tag: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("eng-scene-t3-{}-{tag}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn write(root: &Path, rel: &str, body: &str) -> Result<(), Box<dyn std::error::Error>> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, body)?;
    Ok(())
}

/// The standard fixture: a scene with one direct entity and two instances of
/// a nested prefab chain (diamond DAG), exercising every precedence layer.
fn standard_project(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    write(
        root,
        "prefabs/pair.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "twin", "kind": "fighter", "values": { "health": 10 } },
    { "id": "mate", "kind": "fighter", "values": { "health": 20, "target": "twin" } }
  ]
}"#,
    )?;
    write(
        root,
        "prefabs/squad.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "leader", "kind": "fighter", "values": { "health": 60, "target": null } },
    { "id": "scout", "kind": "fighter", "values": { "health": 40, "target": "leader" } }
  ],
  "prefabs": [
    {
      "id": "inner",
      "prefab": "prefabs/pair.prefab.json",
      "overrides": { "twin": { "health": 5 } }
    }
  ]
}"#,
    )?;
    write(
        root,
        "scenes/arena.scene.json",
        r#"{
  "schema_version": 1,
  "name": "arena",
  "entities": [
    { "id": "player", "kind": "fighter", "values": { "health": 100, "target": "wave-a/scout" } }
  ],
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/squad.prefab.json",
      "overrides": {
        "scout": { "health": 25, "target": "/player" },
        "leader": { "speed": null }
      }
    },
    { "id": "wave-b", "prefab": "prefabs/squad.prefab.json" }
  ]
}"#,
    )?;
    Ok(())
}

fn entity<'a>(
    scene: &'a ExpandedScene,
    id: &str,
) -> Result<&'a BTreeMap<String, SceneValue>, Box<dyn std::error::Error>> {
    Ok(&scene
        .entities
        .get(id)
        .ok_or_else(|| format!("missing expanded entity {id}"))?
        .values)
}

#[test]
fn nested_overrides_merge_in_strict_precedence_and_null_clears_optional() -> Test {
    let root = project("precedence")?;
    standard_project(&root)?;
    let scene = expand_and_validate_scene(&root, "scenes/arena.scene.json", &registry()?)?;
    assert_eq!(scene.name.as_deref(), Some("arena"));
    assert_eq!(scene.entities.len(), 9);

    // Top-level scene override beats base prefab value: health 40 -> 25.
    assert_eq!(
        entity(&scene, "wave-a/scout")?.get("health"),
        Some(&SceneValue::I64(25))
    );
    // Nested prefab override beats leaf base value: health 10 -> 5.
    assert_eq!(
        entity(&scene, "wave-a/inner/twin")?.get("health"),
        Some(&SceneValue::I64(5))
    );
    // Untouched base values survive.
    assert_eq!(
        entity(&scene, "wave-b/leader")?.get("health"),
        Some(&SceneValue::I64(60))
    );
    // Explicit null clears an optional field even though it has a non-null
    // schema default; the default must not be reapplied afterwards.
    assert_eq!(
        entity(&scene, "wave-a/leader")?.get("speed"),
        Some(&SceneValue::Null)
    );
    // Omitted optional fields pick up the schema default.
    assert_eq!(
        entity(&scene, "wave-b/leader")?.get("speed"),
        Some(&SceneValue::F32(1.5))
    );
    // The diamond: both waves expand the same leaf prefabs without a cycle.
    assert_eq!(
        entity(&scene, "wave-b/inner/twin")?.get("health"),
        Some(&SceneValue::I64(5))
    );
    // Source files are normalized project-relative paths.
    assert_eq!(
        scene.entities["wave-a/inner/twin"].source_file,
        "prefabs/pair.prefab.json"
    );
    assert_eq!(
        scene.entities["player"].source_file,
        "scenes/arena.scene.json"
    );
    Ok(())
}

#[test]
fn entity_references_resolve_lexically_after_merging() -> Test {
    let root = project("refs")?;
    standard_project(&root)?;
    let scene = expand_and_validate_scene(&root, "scenes/arena.scene.json", &registry()?)?;

    // Root-anchored override resolves at the scene root.
    assert_eq!(
        entity(&scene, "wave-a/scout")?.get("target"),
        Some(&SceneValue::Entity("player".into()))
    );
    // Unqualified ref written inside the leaf prefab resolves inside its own
    // instance prefix.
    assert_eq!(
        entity(&scene, "wave-a/inner/mate")?.get("target"),
        Some(&SceneValue::Entity("wave-a/inner/twin".into()))
    );
    // Unqualified ref written in the base prefab resolves inside the squad
    // instance, per instance.
    assert_eq!(
        entity(&scene, "wave-b/scout")?.get("target"),
        Some(&SceneValue::Entity("wave-b/leader".into()))
    );
    // Scene-authored refs resolve at scene root.
    assert_eq!(
        entity(&scene, "player")?.get("target"),
        Some(&SceneValue::Entity("wave-a/scout".into()))
    );
    // Base null stays null.
    assert_eq!(
        entity(&scene, "wave-a/leader")?.get("target"),
        Some(&SceneValue::Null)
    );
    Ok(())
}

#[test]
fn scene_override_references_never_bind_inside_the_target_prefab() -> Test {
    let root = project("scope-scene")?;
    write(
        &root,
        "prefabs/squad.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "leader", "kind": "fighter", "values": { "health": 60 } },
    { "id": "scout", "kind": "fighter", "values": { "health": 40, "target": "leader" } }
  ]
}"#,
    )?;
    write(
        &root,
        "scenes/scope.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "leader", "kind": "fighter", "values": { "health": 1 } }
  ],
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/squad.prefab.json",
      "overrides": { "scout": { "target": "leader" } }
    }
  ]
}"#,
    )?;
    let scene = expand_and_validate_scene(&root, "scenes/scope.scene.json", &registry()?)?;
    // The scene writes "leader" at authoring prefix "", so it binds the
    // scene-root entity even though wave-a has its own child "leader".
    assert_eq!(
        entity(&scene, "wave-a/scout")?.get("target"),
        Some(&SceneValue::Entity("leader".into()))
    );
    Ok(())
}

#[test]
fn nested_prefab_refs_never_walk_intermediate_ancestors() -> Test {
    let root = project("scope-nested")?;
    write(
        &root,
        "prefabs/squad.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "scout", "kind": "fighter", "values": { "health": 40, "target": "chief" } }
  ]
}"#,
    )?;
    write(
        &root,
        "prefabs/room.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "chief", "kind": "fighter", "values": { "health": 90 } }
  ],
  "prefabs": [
    { "id": "squad-a", "prefab": "prefabs/squad.prefab.json" }
  ]
}"#,
    )?;
    write(
        &root,
        "scenes/deep.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "chief", "kind": "fighter", "values": { "health": 7 } }
  ],
  "prefabs": [
    { "id": "room-1", "prefab": "prefabs/room.prefab.json" }
  ]
}"#,
    )?;
    let scene = expand_and_validate_scene(&root, "scenes/deep.scene.json", &registry()?)?;
    // Written inside squad at prefix "room-1/squad-a": no squad-a/chief, so it
    // falls back straight to the scene root "chief". It must never bind the
    // intermediate "room-1/chief".
    assert_eq!(
        entity(&scene, "room-1/squad-a/scout")?.get("target"),
        Some(&SceneValue::Entity("chief".into()))
    );
    Ok(())
}

#[test]
fn self_in_an_outer_override_resolves_to_the_overridden_child() -> Test {
    let root = project("scope-self")?;
    write(
        &root,
        "prefabs/pair.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "twin", "kind": "fighter", "values": { "health": 10 } }
  ]
}"#,
    )?;
    write(
        &root,
        "scenes/selfish.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/pair.prefab.json",
      "overrides": { "twin": { "target": "self" } }
    }
  ]
}"#,
    )?;
    let scene = expand_and_validate_scene(&root, "scenes/selfish.scene.json", &registry()?)?;
    assert_eq!(
        entity(&scene, "wave-a/twin")?.get("target"),
        Some(&SceneValue::Entity("wave-a/twin".into()))
    );
    Ok(())
}

#[test]
fn direct_scene_entities_accept_slash_ids_but_never_self() -> Test {
    let root = project("grammar")?;
    write(
        &root,
        "scenes/flat.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "wave-a/scout", "kind": "fighter", "values": { "health": 3 } }
  ]
}"#,
    )?;
    // Saved flattened scenes carry slash-separated prefab-origin IDs and must
    // reload cleanly.
    let scene = expand_scene_structural(&root, "scenes/flat.scene.json")?;
    assert!(scene.entities.contains_key("wave-a/scout"));

    for bad in ["self", "wave-a/self"] {
        write(
            &root,
            "scenes/bad.scene.json",
            &format!(
                r#"{{ "schema_version": 1, "entities": [ {{ "id": "{bad}", "kind": "fighter", "values": {{ "health": 3 }} }} ] }}"#
            ),
        )?;
        let error = expand_scene_structural(&root, "scenes/bad.scene.json")
            .err()
            .ok_or("accepted a reserved self segment")?;
        assert_eq!(error.code, "scene.invalid_format");
        assert_eq!(error.file.as_deref(), Some("scenes/bad.scene.json"));
        assert!(!error.hint.is_empty());
    }
    Ok(())
}

#[test]
fn standalone_prefab_never_binds_root_anchored_refs_locally() -> Test {
    let root = project("prefab-root-ref")?;
    // Local child "player" is a crystal; "/player" points at a scene-root
    // fighter that does not exist yet. Both facts must be ignored standalone.
    write(
        &root,
        "prefabs/watcher.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "player", "kind": "crystal", "values": {} },
    { "id": "watcher", "kind": "fighter", "values": { "health": 5, "target": "/player" } }
  ]
}"#,
    )?;
    validate_prefab_typed(&root, "prefabs/watcher.prefab.json", &registry()?)?;
    Ok(())
}

#[test]
fn standalone_prefab_checks_resolved_unqualified_target_kind() -> Test {
    let root = project("prefab-kind-mismatch")?;
    write(
        &root,
        "prefabs/bad.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "minion", "kind": "crystal", "values": {} },
    { "id": "boss", "kind": "fighter", "values": { "health": 5, "target": "minion" } }
  ]
}"#,
    )?;
    // "minion" resolves inside the prefab's own expansion, and a crystal is
    // not a fighter.
    let error = validate_prefab_typed(&root, "prefabs/bad.prefab.json", &registry()?)
        .err()
        .ok_or("accepted a target_kind violation")?;
    assert_eq!(error.code, "scene.type_mismatch");
    assert_eq!(error.file.as_deref(), Some("prefabs/bad.prefab.json"));
    assert_eq!(error.path.as_deref(), Some("boss.target"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn partial_prefab_is_valid_standalone_but_scenes_enforce_required_fields() -> Test {
    let root = project("prefab-partial")?;
    write(
        &root,
        "prefabs/partial.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "solo", "kind": "fighter", "values": {} }
  ]
}"#,
    )?;
    // health is required with no default, yet a base prefab may leave it to
    // the instantiating scene.
    validate_prefab_typed(&root, "prefabs/partial.prefab.json", &registry()?)?;

    // A scene that completes the field through overrides is accepted.
    write(
        &root,
        "scenes/completed.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/partial.prefab.json",
      "overrides": { "solo": { "health": 11 } }
    }
  ]
}"#,
    )?;
    let scene = expand_and_validate_scene(&root, "scenes/completed.scene.json", &registry()?)?;
    assert_eq!(
        entity(&scene, "wave-a/solo")?.get("health"),
        Some(&SceneValue::I64(11))
    );

    // A scene that does not complete it fails after override merging.
    write(
        &root,
        "scenes/uncompleted.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    { "id": "wave-a", "prefab": "prefabs/partial.prefab.json" }
  ]
}"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/uncompleted.scene.json", &registry()?)
        .err()
        .ok_or("accepted a scene missing a required field")?;
    assert_eq!(error.code, "scene.missing_field");
    assert_eq!(error.path.as_deref(), Some("wave-a/solo.health"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn typo_fallback_ref_fails_when_a_scene_instantiates_the_prefab() -> Test {
    let root = project("prefab-typo")?;
    write(
        &root,
        "prefabs/typo.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "leader", "kind": "fighter", "values": { "health": 60 } },
    { "id": "scout", "kind": "fighter", "values": { "health": 40, "target": "laeder" } }
  ]
}"#,
    )?;
    // Standalone: unresolved unqualified fallback refs are deferred.
    validate_prefab_typed(&root, "prefabs/typo.prefab.json", &registry()?)?;

    write(
        &root,
        "scenes/instantiated.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    { "id": "wave-a", "prefab": "prefabs/typo.prefab.json" }
  ]
}"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/instantiated.scene.json", &registry()?)
        .err()
        .ok_or("accepted a dangling typo reference")?;
    assert_eq!(error.code, "scene.dangling_ref");
    assert_eq!(error.path.as_deref(), Some("wave-a/scout.target"));
    assert!(error.message.contains("laeder"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn three_hop_cycle_reports_the_full_chain() -> Test {
    let root = project("cycle")?;
    for (file, target) in [
        ("prefabs/a.prefab.json", "prefabs/b.prefab.json"),
        ("prefabs/b.prefab.json", "prefabs/c.prefab.json"),
        ("prefabs/c.prefab.json", "prefabs/a.prefab.json"),
    ] {
        write(
            &root,
            file,
            &format!(
                r#"{{ "schema_version": 1, "prefabs": [ {{ "id": "next", "prefab": "{target}" }} ] }}"#
            ),
        )?;
    }
    write(
        &root,
        "scenes/loop.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "start", "prefab": "prefabs/a.prefab.json" } ] }"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/loop.scene.json")
        .err()
        .ok_or("accepted a prefab cycle")?;
    assert_eq!(error.code, "scene.prefab_cycle");
    assert!(
        error
            .message
            .contains("prefabs/a.prefab.json -> prefabs/b.prefab.json -> prefabs/c.prefab.json -> prefabs/a.prefab.json"),
        "cycle chain missing: {}",
        error.message
    );
    assert!(!error.hint.is_empty());
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_alias_cycle_is_caught_on_first_revisit() -> Test {
    let root = project("cycle-alias")?;
    write(
        &root,
        "prefabs/real.prefab.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "next", "prefab": "prefabs/alias.prefab.json" } ] }"#,
    )?;
    std::os::unix::fs::symlink(
        root.join("prefabs/real.prefab.json"),
        root.join("prefabs/alias.prefab.json"),
    )?;
    write(
        &root,
        "scenes/loop.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "start", "prefab": "prefabs/real.prefab.json" } ] }"#,
    )?;
    // real -> alias == real canonically: caught immediately, not after a loop.
    let error = expand_scene_structural(&root, "scenes/loop.scene.json")
        .err()
        .ok_or("accepted a symlink alias cycle")?;
    assert_eq!(error.code, "scene.prefab_cycle");
    assert!(
        error.message.contains(
            "prefabs/real.prefab.json -> prefabs/alias.prefab.json (prefabs/real.prefab.json)"
        ),
        "{}",
        error.message
    );
    Ok(())
}

#[test]
fn paths_with_traversal_absolute_or_drive_prefixes_are_rejected() -> Test {
    let root = project("paths")?;
    write(
        &root,
        "prefabs/a.prefab.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    for bad in [
        "prefabs/../prefabs/a.prefab.json",
        "/etc/passwd",
        "C:/prefabs/a.prefab.json",
        "prefabs\\..\\prefabs\\a.prefab.json",
    ] {
        write(
            &root,
            "scenes/bad.scene.json",
            &format!(
                r#"{{ "schema_version": 1, "prefabs": [ {{ "id": "x", "prefab": "{bad}" }} ] }}"#
            ),
        )?;
        let error = expand_scene_structural(&root, "scenes/bad.scene.json")
            .err()
            .ok_or_else(|| format!("accepted path {bad:?}"))?;
        assert_eq!(error.code, "scene.invalid_format");
        assert!(!error.hint.is_empty());
    }
    // Redundant ./ and // collapse into the canonical display path.
    write(
        &root,
        "scenes/ok.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "x", "prefab": "./prefabs//a.prefab.json" } ] }"#,
    )?;
    expand_scene_structural(&root, "scenes/ok.scene.json")?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinks_escaping_the_project_root_are_rejected() -> Test {
    let root = project("escape")?;
    let outside = project("escape-outside")?;
    write(
        &outside,
        "evil.prefab.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    std::fs::create_dir_all(root.join("prefabs"))?;
    std::os::unix::fs::symlink(
        outside.join("evil.prefab.json"),
        root.join("prefabs/escape.prefab.json"),
    )?;
    write(
        &root,
        "scenes/bad.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "x", "prefab": "prefabs/escape.prefab.json" } ] }"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/bad.scene.json")
        .err()
        .ok_or("accepted a symlink escaping the project root")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn envelopes_fail_closed_on_utf8_version_and_unknown_fields() -> Test {
    let root = project("envelope")?;

    // Invalid UTF-8.
    std::fs::create_dir_all(root.join("scenes"))?;
    std::fs::write(root.join("scenes/utf8.scene.json"), [0x66, 0x6f, 0x80])?;
    let error = expand_scene_structural(&root, "scenes/utf8.scene.json")
        .err()
        .ok_or("accepted invalid UTF-8")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert_eq!(error.file.as_deref(), Some("scenes/utf8.scene.json"));

    // Unsupported schema_version.
    write(
        &root,
        "scenes/v2.scene.json",
        r#"{ "schema_version": 2, "entities": [] }"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/v2.scene.json")
        .err()
        .ok_or("accepted schema_version 2")?;
    assert_eq!(error.code, "scene.unsupported_version");

    // Missing schema_version.
    write(&root, "scenes/nov.scene.json", r#"{ "entities": [] }"#)?;
    let error = expand_scene_structural(&root, "scenes/nov.scene.json")
        .err()
        .ok_or("accepted a missing schema_version")?;
    assert_eq!(error.code, "scene.unsupported_version");

    // Unknown envelope field.
    write(
        &root,
        "scenes/extra.scene.json",
        r#"{ "schema_version": 1, "entities": [], "surprise": true }"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/extra.scene.json")
        .err()
        .ok_or("accepted an unknown envelope field")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(error.message.contains("surprise"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn duplicate_expanded_ids_name_both_sources() -> Test {
    let root = project("duplicate")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    write(
        &root,
        "scenes/clash.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "wave-a/unit", "kind": "fighter", "values": { "health": 2 } }
  ],
  "prefabs": [
    { "id": "wave-a", "prefab": "prefabs/solo.prefab.json" }
  ]
}"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/clash.scene.json")
        .err()
        .ok_or("accepted duplicate expanded IDs")?;
    assert_eq!(error.code, "scene.duplicate_entity");
    assert!(error.message.contains("wave-a/unit"));
    assert!(error.message.contains("prefabs/solo.prefab.json"));
    assert!(error.message.contains("scenes/clash.scene.json"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn overrides_must_target_entities_produced_by_that_instance() -> Test {
    let root = project("override-target")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    write(
        &root,
        "scenes/bad.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/solo.prefab.json",
      "overrides": { "ghost": { "health": 3 } }
    }
  ]
}"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/bad.scene.json")
        .err()
        .ok_or("accepted an override targeting nothing")?;
    assert_eq!(error.code, "scene.invalid_override");
    assert!(error.message.contains("ghost"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn json_numbers_are_checked_strictly_per_field_type() -> Test {
    let root = project("numbers")?;
    let cases: Vec<(&str, &str, &str)> = vec![
        // Decimal notation is not an integer.
        (r#"{ "health": 1.0 }"#, "scene.type_mismatch", "1.0"),
        // Out of i64 range.
        (
            r#"{ "health": 9223372036854775808 }"#,
            "scene.type_mismatch",
            "i64",
        ),
        // f32 overflow to infinity.
        (
            r#"{ "health": 4, "speed": 1e39 }"#,
            "scene.type_mismatch",
            "f32",
        ),
        // null for a non-optional field.
        (r#"{ "health": null }"#, "scene.type_mismatch", "null"),
        // Boolean for an integer field.
        (r#"{ "health": true }"#, "scene.type_mismatch", "bool"),
    ];
    for (index, (values, code, mention)) in cases.iter().enumerate() {
        write(
            &root,
            &format!("scenes/n{index}.scene.json"),
            &format!(
                r#"{{ "schema_version": 1, "entities": [ {{ "id": "e", "kind": "fighter", "values": {values} }} ] }}"#
            ),
        )?;
        let error =
            expand_and_validate_scene(&root, &format!("scenes/n{index}.scene.json"), &registry()?)
                .err()
                .ok_or_else(|| format!("accepted values {values}"))?;
        assert_eq!(&error.code, code, "values {values}");
        assert!(
            error.message.contains(mention),
            "message {:?} should mention {mention}",
            error.message
        );
        assert!(
            matches!(error.path.as_deref(), Some("e.health") | Some("e.speed")),
            "unexpected path {:?}",
            error.path
        );
        assert!(!error.hint.is_empty());
    }
    // A u64 field rejects negatives and overflow past u64::MAX.
    for (index, power) in ["-1", "18446744073709551616"].iter().enumerate() {
        write(
            &root,
            &format!("scenes/u{index}.scene.json"),
            &format!(
                r#"{{ "schema_version": 1, "entities": [ {{ "id": "e", "kind": "crystal", "values": {{ "power": {power} }} }} ] }}"#
            ),
        )?;
        let error =
            expand_and_validate_scene(&root, &format!("scenes/u{index}.scene.json"), &registry()?)
                .err()
                .ok_or_else(|| format!("accepted power {power}"))?;
        assert_eq!(error.code, "scene.type_mismatch");
        assert!(!error.hint.is_empty());
    }
    Ok(())
}

#[test]
fn unknown_kinds_fields_and_target_kind_mismatches_fail_closed() -> Test {
    let root = project("typed")?;

    write(
        &root,
        "scenes/kind.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "e", "kind": "ghost", "values": {} } ] }"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/kind.scene.json", &registry()?)
        .err()
        .ok_or("accepted an unknown kind")?;
    assert_eq!(error.code, "scene.unknown_kind");
    assert!(error.message.contains("ghost"));

    write(
        &root,
        "scenes/field.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "e", "kind": "fighter", "values": { "health": 1, "mana": 5 } } ] }"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/field.scene.json", &registry()?)
        .err()
        .ok_or("accepted an unknown field")?;
    assert_eq!(error.code, "scene.unknown_field");
    assert_eq!(error.path.as_deref(), Some("e.mana"));

    write(
        &root,
        "scenes/link.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "rock", "kind": "crystal", "values": {} },
    { "id": "e", "kind": "fighter", "values": { "health": 1, "target": "rock" } }
  ]
}"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/link.scene.json", &registry()?)
        .err()
        .ok_or("accepted a target_kind mismatch")?;
    assert_eq!(error.code, "scene.type_mismatch");
    assert_eq!(error.path.as_deref(), Some("e.target"));

    write(
        &root,
        "scenes/dangle.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "e", "kind": "fighter", "values": { "health": 1, "target": "nobody" } } ] }"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/dangle.scene.json", &registry()?)
        .err()
        .ok_or("accepted a dangling reference")?;
    assert_eq!(error.code, "scene.dangling_ref");
    assert_eq!(error.path.as_deref(), Some("e.target"));
    assert!(error.message.contains("nobody"));
    Ok(())
}

#[test]
fn missing_prefab_files_are_reported() -> Test {
    let root = project("missing")?;
    write(
        &root,
        "scenes/bad.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "x", "prefab": "prefabs/nope.prefab.json" } ] }"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/bad.scene.json")
        .err()
        .ok_or("accepted a missing prefab")?;
    assert_eq!(error.code, "scene.prefab_not_found");
    assert_eq!(error.file.as_deref(), Some("scenes/bad.scene.json"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn validate_project_discovers_dedupes_and_sorts() -> Test {
    let root = project("discovery")?;
    write(
        &root,
        "scenes/a.scene.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    write(
        &root,
        "scenes/nested/b.scene.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    write(
        &root,
        "prefabs/p.prefab.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    // start_scene already under scenes/ must not be checked twice.
    let summary = validate_project_structural(&root, Some("scenes/a.scene.json"))?;
    assert_eq!(
        summary.scenes,
        vec![
            "scenes/a.scene.json".to_string(),
            "scenes/nested/b.scene.json".to_string()
        ]
    );
    assert_eq!(summary.prefabs, vec!["prefabs/p.prefab.json".to_string()]);

    // The typed pass agrees, and an empty registry is fine for empty entities.
    let summary = validate_project(&root, Some("scenes/a.scene.json"), &registry()?)?;
    assert_eq!(summary.scenes.len(), 2);
    assert_eq!(summary.prefabs.len(), 1);
    Ok(())
}

/// `room` replaces the wrong value of `squad`, so only the check of `squad` itself
/// can see it.
#[test]
fn an_outer_override_does_not_hide_a_wrong_value_from_the_project_check() -> Test {
    let root = project("hidden-override")?;
    write(
        &root,
        "prefabs/one.prefab.json",
        r#"{ "schema_version": 1, "entities": [{ "id": "scout", "kind": "fighter", "values": { "health": 5 } }] }"#,
    )?;
    write(
        &root,
        "prefabs/squad.prefab.json",
        r#"{ "schema_version": 1, "prefabs": [{ "id": "a", "prefab": "prefabs/one.prefab.json", "overrides": { "scout": { "health": "high" } } }] }"#,
    )?;
    write(
        &root,
        "prefabs/room.prefab.json",
        r#"{ "schema_version": 1, "prefabs": [{ "id": "b", "prefab": "prefabs/squad.prefab.json", "overrides": { "a/scout": { "health": 10 } } }] }"#,
    )?;
    validate_prefab_typed(&root, "prefabs/room.prefab.json", &registry()?)?;
    let error = validate_project(&root, None, &registry()?)
        .err()
        .ok_or("accepted text as health")?;
    assert_eq!(error.code, "scene.type_mismatch");
    assert_eq!(error.file.as_deref(), Some("prefabs/squad.prefab.json"));
    Ok(())
}

// macOS refuses such names at the filesystem layer, so this can only run on
// other unixes. Other files may still carry any name.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn a_scene_name_that_is_not_utf8_fails_closed() -> Test {
    use std::os::unix::ffi::OsStrExt;

    let root = project("non-utf8-name")?;
    let empty = r#"{ "schema_version": 1, "entities": [] }"#;
    write(&root, "scenes/a.scene.json", empty)?;
    let scenes = root.join("scenes");
    let named = |bytes: &[u8]| scenes.join(std::ffi::OsStr::from_bytes(bytes));
    std::fs::write(named(b"\xff.notes"), "")?;
    let summary = validate_project_structural(&root, None)?;
    assert_eq!(summary.scenes, ["scenes/a.scene.json"]);

    std::fs::write(named(b"\xff.scene.json"), empty)?;
    let error = validate_project_structural(&root, None)
        .err()
        .ok_or("accepted a scene name that is not UTF-8")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(error.message.contains("not valid UTF-8"), "{error:?}");
    assert_eq!(error.file.as_deref(), Some("scenes"));
    Ok(())
}

// On Windows a backslash separates folders, so no file name can hold one.
#[cfg(unix)]
#[test]
fn a_backslash_in_a_scene_name_never_stands_for_a_folder() -> Test {
    let root = project("backslash-name")?;
    let empty = r#"{ "schema_version": 1, "entities": [] }"#;
    write(&root, "scenes/a/b.scene.json", empty)?;
    let summary = validate_project_structural(&root, None)?;
    assert_eq!(summary.scenes, ["scenes/a/b.scene.json"]);

    write(&root, r"scenes/a\b.scene.json", empty)?;
    let error = validate_project_structural(&root, None)
        .err()
        .ok_or("two scene names collapsed into one")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(error.message.contains("contains a backslash"), "{error:?}");
    assert_eq!(error.file.as_deref(), Some(r"scenes/a\b.scene.json"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_backslash_in_a_folder_name_is_refused_with_the_whole_path() -> Test {
    let root = project("backslash-folder")?;
    let empty = r#"{ "schema_version": 1, "entities": [] }"#;
    write(&root, r"scenes/a\b/c.scene.json", empty)?;
    let error = validate_project_structural(&root, None)
        .err()
        .ok_or("accepted a folder name with a backslash")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert_eq!(error.file.as_deref(), Some(r"scenes/a\b/c.scene.json"));
    assert!(error.message.starts_with("The path "), "{error:?}");
    assert!(error.hint.contains("file or folder"), "{error:?}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn discovery_visits_a_symlinked_directory_cycle_only_once() -> Test {
    let root = project("discovery-dir-cycle")?;
    write(
        &root,
        "scenes/arena.scene.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    // scenes/loop points back at scenes: inside the root, so containment
    // passes. Without a visited set discovery loops forever.
    std::os::unix::fs::symlink(root.join("scenes"), root.join("scenes/loop"))?;
    validate_project_structural(&root, None)
        .map_err(|error| format!("rejected a valid project: {}", error.message))?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn discovery_rejects_symlinks_escaping_the_project_root() -> Test {
    let root = project("discovery-escape")?;
    let outside = project("discovery-outside")?;
    write(
        &outside,
        "evil.scene.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    std::fs::create_dir_all(root.join("scenes"))?;
    std::os::unix::fs::symlink(
        outside.join("evil.scene.json"),
        root.join("scenes/evil.scene.json"),
    )?;
    let error = validate_project_structural(&root, None)
        .err()
        .ok_or("accepted a discovered symlink escaping the root")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(!error.hint.is_empty());
    Ok(())
}

struct Sampler;

fn sampler_registry() -> Result<TypeRegistry, SceneError> {
    let mut registry = TypeRegistry::new();
    let fields = [
        ("flag", SceneFieldType::Bool),
        ("signed", SceneFieldType::I64),
        ("unsigned", SceneFieldType::U64),
        ("ratio", SceneFieldType::F32),
        ("text", SceneFieldType::String),
        ("link", SceneFieldType::Entity),
    ];
    registry.register::<Sampler>(
        schema(
            "sampler",
            fields
                .into_iter()
                .map(|(name, field_type)| field(name, field_type, true, None, None))
                .collect(),
        ),
        |_| Ok(Sampler),
        |_| BTreeMap::new(),
    )?;
    Ok(registry)
}

fn sample(
    root: &Path,
    name: &str,
    json: &str,
) -> Result<ExpandedScene, Box<dyn std::error::Error>> {
    write(
        root,
        "scenes/s.scene.json",
        &format!(
            r#"{{ "schema_version": 1, "entities": [ {{ "id": "e", "kind": "sampler", "values": {{ "{name}": {json} }} }} ] }}"#
        ),
    )?;
    Ok(expand_and_validate_scene(
        root,
        "scenes/s.scene.json",
        &sampler_registry()?,
    )?)
}

#[test]
fn every_field_type_accepts_its_own_values_at_the_limits() -> Test {
    let root = project("accepted-values")?;
    for (name, json, expected) in [
        ("flag", "true", SceneValue::Bool(true)),
        ("signed", "7", SceneValue::I64(7)),
        ("signed", "-9223372036854775808", SceneValue::I64(i64::MIN)),
        ("signed", "9223372036854775807", SceneValue::I64(i64::MAX)),
        ("unsigned", "0", SceneValue::U64(0)),
        (
            "unsigned",
            "18446744073709551615",
            SceneValue::U64(u64::MAX),
        ),
        ("ratio", "0.5", SceneValue::F32(0.5)),
        ("ratio", "2", SceneValue::F32(2.0)),
        ("ratio", "-2", SceneValue::F32(-2.0)),
        ("text", r#""hi""#, SceneValue::String("hi".into())),
        ("link", "null", SceneValue::Null),
    ] {
        let scene = sample(&root, name, json).map_err(|error| format!("{name} {json}: {error}"))?;
        assert_eq!(
            entity(&scene, "e")?.get(name),
            Some(&expected),
            "{name} {json}"
        );
    }
    Ok(())
}

#[test]
fn rejected_values_say_what_was_expected_and_what_is_wrong() -> Test {
    let root = project("rejected-values")?;
    for (name, json, message) in [
        ("flag", "1", "expects bool but the file wrote integer 1"),
        (
            "signed",
            "0.5",
            "expects i64 but the file wrote decimal 0.5",
        ),
        (
            "signed",
            "9223372036854775808",
            "expects i64 but 9223372036854775808 is out of range",
        ),
        (
            "signed",
            "18446744073709551616",
            "expects i64 but 1.8446744073709552e+19 is out of range",
        ),
        (
            "unsigned",
            "18446744073709551616",
            "expects u64 but 1.8446744073709552e+19 is out of range",
        ),
        (
            "signed",
            "-9223372036854775809",
            "expects i64 but -9.223372036854776e+18 is out of range",
        ),
        (
            "unsigned",
            "0.5",
            "expects u64 but the file wrote decimal 0.5",
        ),
        (
            "unsigned",
            "true",
            "expects u64 but the file wrote bool true",
        ),
        ("unsigned", "-1", "expects u64 but -1 is negative"),
        ("ratio", r#""x""#, "expects f32 but the file wrote string x"),
        ("ratio", "1e39", "overflows to infinity"),
        ("text", "1", "expects string but the file wrote integer 1"),
        ("link", "1", "expects entity but the file wrote integer 1"),
        ("link", r#""Not An ID""#, "violates the reference grammar"),
        ("link", r#""a//b""#, "violates the reference grammar"),
    ] {
        let error = sample(&root, name, json)
            .err()
            .ok_or_else(|| format!("accepted {name} {json}"))?
            .to_string();
        assert!(error.contains(message), "{name} {json}: {error}");
        assert!(error.contains("scenes/s.scene.json"), "{error}");
        assert!(error.contains(&format!("e.{name}")), "{error}");
    }
    Ok(())
}

#[test]
fn a_prefab_no_scene_uses_is_still_checked() -> Test {
    let root = project("unused-prefab")?;
    write(&root, "prefabs/broken.prefab.json", "{")?;
    let error = validate_project_structural(&root, None)
        .err()
        .ok_or("skipped an unused prefab")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert_eq!(error.file.as_deref(), Some("prefabs/broken.prefab.json"));
    Ok(())
}

#[test]
fn a_missing_start_scene_points_at_the_game_manifest() -> Test {
    let root = project("missing-start")?;
    let error = validate_project_structural(&root, Some("scenes/gone.scene.json"))
        .err()
        .ok_or("accepted a missing start_scene")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert_eq!(error.file.as_deref(), Some("game.toml"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn discovery_rejects_a_folder_symlink_that_leaves_the_project() -> Test {
    let root = project("folder-escape")?;
    let outside = project("folder-escape-outside")?;
    std::fs::create_dir_all(root.join("scenes"))?;
    // The folder holds no scenes, so only the folder itself can be rejected.
    std::os::unix::fs::symlink(&outside, root.join("scenes/shared"))?;
    let error = validate_project_structural(&root, None)
        .err()
        .ok_or("followed a folder out of the project")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert_eq!(error.file.as_deref(), Some("scenes/shared"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_cycle_entered_through_an_alias_still_names_the_real_file() -> Test {
    let root = project("cycle-from-alias")?;
    write(
        &root,
        "prefabs/real.prefab.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "next", "prefab": "prefabs/alias.prefab.json" } ] }"#,
    )?;
    std::os::unix::fs::symlink(
        root.join("prefabs/real.prefab.json"),
        root.join("prefabs/alias.prefab.json"),
    )?;
    let error = validate_prefab_typed(&root, "prefabs/alias.prefab.json", &registry()?)
        .err()
        .ok_or("accepted a cycle through an alias")?;
    assert_eq!(error.code, "scene.prefab_cycle");
    assert!(
        error.message.contains(
            "prefabs/alias.prefab.json -> prefabs/alias.prefab.json (prefabs/real.prefab.json)"
        ),
        "{}",
        error.message
    );
    Ok(())
}

#[test]
fn prefab_files_do_not_carry_a_scene_name() -> Test {
    let root = project("prefab-name")?;
    write(
        &root,
        "prefabs/named.prefab.json",
        r#"{ "schema_version": 1, "name": "squad", "entities": [] }"#,
    )?;
    let error = validate_prefab_structural(&root, "prefabs/named.prefab.json")
        .err()
        .ok_or("accepted a prefab with a name")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(error.message.contains("\"name\""), "{}", error.message);
    assert!(!error.hint.is_empty());

    // Scenes keep their name.
    write(
        &root,
        "scenes/s.scene.json",
        r#"{ "schema_version": 1, "name": "arena", "entities": [] }"#,
    )?;
    expand_scene_structural(&root, "scenes/s.scene.json")?;
    Ok(())
}

#[test]
fn override_errors_name_the_file_that_wrote_the_value() -> Test {
    let root = project("override-file")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    write(
        &root,
        "scenes/bad.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/solo.prefab.json",
      "overrides": { "unit": { "health": 1.5 } }
    }
  ]
}"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/bad.scene.json", &registry()?)
        .err()
        .ok_or("accepted a decimal for an i64 field")?;
    assert_eq!(error.code, "scene.type_mismatch");
    // The scene wrote the bad value; health is valid inside the prefab.
    assert_eq!(error.file.as_deref(), Some("scenes/bad.scene.json"));
    assert_eq!(error.path.as_deref(), Some("wave-a/unit.health"));
    Ok(())
}

#[test]
fn a_missing_required_field_names_the_scene_that_must_complete_it() -> Test {
    let root = project("missing-file")?;
    write(
        &root,
        "prefabs/partial.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "solo", "kind": "fighter", "values": {} } ] }"#,
    )?;
    write(
        &root,
        "scenes/uncompleted.scene.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "wave-a", "prefab": "prefabs/partial.prefab.json" } ] }"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/uncompleted.scene.json", &registry()?)
        .err()
        .ok_or("accepted a scene missing a required field")?;
    assert_eq!(error.code, "scene.missing_field");
    // Completing the field is the scene's job, so the scene is the file to
    // fix; the message still says which prefab wrote the entity.
    assert_eq!(error.file.as_deref(), Some("scenes/uncompleted.scene.json"));
    assert!(
        error.message.contains("partial.prefab.json"),
        "{}",
        error.message
    );
    Ok(())
}

#[test]
fn an_override_cannot_rewrite_a_direct_scene_entity() -> Test {
    let root = project("override-crosswire")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    // The root scene may write slash IDs directly. That entity is not part of
    // the wave-a instance, so overriding "scout" must fail, never rewrite it.
    write(
        &root,
        "scenes/crosswired.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "wave-a/scout", "kind": "fighter", "values": { "health": 90 } }
  ],
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/solo.prefab.json",
      "overrides": { "scout": { "health": 3 } }
    }
  ]
}"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/crosswired.scene.json")
        .err()
        .ok_or("an override rewrote a direct scene entity")?;
    assert_eq!(error.code, "scene.invalid_override");
    assert!(error.message.contains("scout"), "{}", error.message);

    // A well-formed override for the entity the instance did produce passes.
    write(
        &root,
        "scenes/good.scene.json",
        r#"{
  "schema_version": 1,
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/solo.prefab.json",
      "overrides": { "unit": { "health": 3 } }
    }
  ]
}"#,
    )?;
    let scene = expand_and_validate_scene(&root, "scenes/good.scene.json", &registry()?)?;
    assert_eq!(
        entity(&scene, "wave-a/unit")?.get("health"),
        Some(&SceneValue::I64(3))
    );
    Ok(())
}

#[test]
fn nested_prefab_refs_defer_to_the_scene_in_standalone_checks() -> Test {
    let root = project("nested-defer")?;
    // leaf refers unqualified to "player", a fighter.
    write(
        &root,
        "prefabs/leaf.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "watcher", "kind": "fighter", "values": { "health": 5, "target": "player" } } ] }"#,
    )?;
    // outer instantiates leaf and carries its own crystal player.
    write(
        &root,
        "prefabs/outer.prefab.json",
        r#"{
  "schema_version": 1,
  "entities": [ { "id": "player", "kind": "crystal", "values": {} } ],
  "prefabs": [ { "id": "leaf-1", "prefab": "prefabs/leaf.prefab.json" } ]
}"#,
    )?;
    // Standalone: leaf's unqualified ref can only bind the scene root at
    // instantiation, never outer's local crystal. Defer, don't fail.
    validate_prefab_typed(&root, "prefabs/outer.prefab.json", &registry()?)?;

    // A scene with a fighter player is valid, and the ref binds the root.
    write(
        &root,
        "scenes/good.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [ { "id": "player", "kind": "fighter", "values": { "health": 1 } } ],
  "prefabs": [ { "id": "wave-a", "prefab": "prefabs/outer.prefab.json" } ]
}"#,
    )?;
    let scene = expand_and_validate_scene(&root, "scenes/good.scene.json", &registry()?)?;
    assert_eq!(
        entity(&scene, "wave-a/leaf-1/watcher")?.get("target"),
        Some(&SceneValue::Entity("player".into()))
    );

    // Deferred refs are strictly verified once a scene instantiates the
    // prefab: a crystal at the scene root mismatches the target kind.
    write(
        &root,
        "scenes/bad.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [ { "id": "player", "kind": "crystal", "values": {} } ],
  "prefabs": [ { "id": "wave-a", "prefab": "prefabs/outer.prefab.json" } ]
}"#,
    )?;
    let error = expand_and_validate_scene(&root, "scenes/bad.scene.json", &registry()?)
        .err()
        .ok_or("accepted a deferred ref to the wrong kind")?;
    assert_eq!(error.code, "scene.type_mismatch");
    assert_eq!(error.path.as_deref(), Some("wave-a/leaf-1/watcher.target"));
    Ok(())
}

#[test]
fn repeated_json_keys_are_rejected_at_every_level() -> Test {
    let root = project("dup-keys")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    let cases = [
        (
            "envelope",
            r#"{ "schema_version": 1, "entities": [], "entities": [] }"#,
        ),
        (
            "entity entry",
            r#"{ "schema_version": 1, "entities": [ { "id": "a", "id": "b", "kind": "fighter", "values": {} } ] }"#,
        ),
        (
            "values object",
            r#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "fighter", "values": { "health": 1, "health": 2 } } ] }"#,
        ),
        (
            "prefab entry",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "wave-a", "id": "wave-b", "prefab": "prefabs/solo.prefab.json" } ] }"#,
        ),
        (
            "override child",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "wave-a", "prefab": "prefabs/solo.prefab.json", "overrides": { "unit": { "health": 2 }, "unit": { "health": 3 } } } ] }"#,
        ),
        (
            "override field",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "wave-a", "prefab": "prefabs/solo.prefab.json", "overrides": { "unit": { "health": 2, "health": 3 } } } ] }"#,
        ),
    ];
    for (level, body) in cases {
        write(&root, "scenes/dup.scene.json", body)?;
        let error = expand_scene_structural(&root, "scenes/dup.scene.json")
            .err()
            .ok_or(format!(
                "a repeated key at the {level} level loaded silently"
            ))?;
        assert_eq!(error.code, "scene.invalid_format", "{level}");
        assert!(
            error.message.contains("duplicate"),
            "{level}: {}",
            error.message
        );
    }
    Ok(())
}

#[test]
fn entries_reject_unknown_keys_and_non_scalar_values() -> Test {
    let root = project("strict-entries")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    let cases = [
        (
            "unknown key in an entity entry",
            r#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "fighter", "values": {}, "extra": 1 } ] }"#,
        ),
        (
            "unknown key in a prefab entry",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "wave-a", "prefab": "prefabs/solo.prefab.json", "extra": 1 } ] }"#,
        ),
        (
            "a list as a value",
            r#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "fighter", "values": { "health": [1] } } ] }"#,
        ),
        (
            "an object as a value",
            r#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "fighter", "values": { "health": { "x": 1 } } } ] }"#,
        ),
        (
            "a list as an override value",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "wave-a", "prefab": "prefabs/solo.prefab.json", "overrides": { "unit": { "health": [1] } } } ] }"#,
        ),
    ];
    for (case, body) in cases {
        write(&root, "scenes/strict.scene.json", body)?;
        let error = expand_scene_structural(&root, "scenes/strict.scene.json")
            .err()
            .ok_or(format!("accepted {case}"))?;
        assert_eq!(error.code, "scene.invalid_format", "{case}");
        assert!(!error.hint.is_empty(), "{case}");
    }
    Ok(())
}

#[test]
fn prefab_files_never_mark_world_restores() -> Test {
    let root = project("prefab-restore")?;
    write(
        &root,
        "prefabs/marked.prefab.json",
        r#"{ "schema_version": 1, "restores_world": true, "entities": [] }"#,
    )?;
    let error = validate_prefab_structural(&root, "prefabs/marked.prefab.json")
        .err()
        .ok_or("accepted a prefab marking a world restore")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(
        error.message.contains("restores_world"),
        "{}",
        error.message
    );
    assert!(!error.hint.is_empty());

    // The marker is a boolean, never a string.
    write(
        &root,
        "scenes/stringy.scene.json",
        r#"{ "schema_version": 1, "restores_world": "yes", "entities": [] }"#,
    )?;
    let error = expand_scene_structural(&root, "scenes/stringy.scene.json")
        .err()
        .ok_or("accepted a string restores_world")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(
        error.message.contains("restores_world"),
        "{}",
        error.message
    );
    assert!(!error.hint.is_empty());

    // Only saved scenes carry the marker, and the expansion keeps it.
    write(
        &root,
        "scenes/saved.scene.json",
        r#"{ "schema_version": 1, "restores_world": true, "entities": [] }"#,
    )?;
    let scene = expand_scene_structural(&root, "scenes/saved.scene.json")?;
    assert!(scene.restores_world);
    // An authored scene does not restore.
    write(
        &root,
        "scenes/authored.scene.json",
        r#"{ "schema_version": 1, "entities": [] }"#,
    )?;
    assert!(!expand_scene_structural(&root, "scenes/authored.scene.json")?.restores_world);
    Ok(())
}

#[test]
fn prefab_instances_and_prefab_local_ids_follow_the_grammar() -> Test {
    let root = project("instance-grammar")?;
    write(
        &root,
        "prefabs/solo.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "unit", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    // A slash inside a prefab's own entity ID.
    write(
        &root,
        "prefabs/slashed.prefab.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "a/b", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    let error = validate_prefab_structural(&root, "prefabs/slashed.prefab.json")
        .err()
        .ok_or("accepted a slash inside a prefab-local entity ID")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(error.message.contains("a/b"), "{}", error.message);

    let cases = [
        (
            "a repeated instance ID",
            r#"{ "schema_version": 1, "prefabs": [
  { "id": "wave-a", "prefab": "prefabs/solo.prefab.json" },
  { "id": "wave-a", "prefab": "prefabs/solo.prefab.json" }
] }"#,
        ),
        (
            "an uppercase instance ID",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "Wave-A", "prefab": "prefabs/solo.prefab.json" } ] }"#,
        ),
        (
            "an instance ID of self",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "self", "prefab": "prefabs/solo.prefab.json" } ] }"#,
        ),
        (
            "a slashed instance ID",
            r#"{ "schema_version": 1, "prefabs": [ { "id": "wave/a", "prefab": "prefabs/solo.prefab.json" } ] }"#,
        ),
    ];
    for (case, body) in cases {
        write(&root, "scenes/grammar.scene.json", body)?;
        let error = expand_scene_structural(&root, "scenes/grammar.scene.json")
            .err()
            .ok_or(format!("accepted {case}"))?;
        assert_eq!(error.code, "scene.invalid_format", "{case}");
        assert!(!error.hint.is_empty(), "{case}");
    }
    Ok(())
}

fn write_prefab_chain(root: &Path, depth: usize) -> Test {
    for index in 0..depth {
        let child = index + 1;
        write(
            root,
            &format!("{index}.json"),
            &format!(
                r#"{{"schema_version":1,"prefabs":[{{"id":"next","prefab":"{child}.json"}}]}}"#
            ),
        )?;
    }
    write(
        root,
        &format!("{depth}.json"),
        r#"{"schema_version":1,"entities":[{"id":"leaf","kind":"actor"}]}"#,
    )
}

#[test]
fn prefab_depth_128_expands_the_leaf() -> Test {
    let root = project("depth-128")?;
    write_prefab_chain(&root, 128)?;
    let allowed = expand_scene_structural(&root, "0.json")?;
    assert!(
        allowed
            .entities
            .contains_key(&format!("{}leaf", "next/".repeat(128)))
    );
    std::fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn prefab_depth_129_is_refused_and_reports_the_parent() -> Test {
    let root = project("depth-129")?;
    write_prefab_chain(&root, 129)?;
    let error = expand_scene_structural(&root, "0.json")
        .err()
        .ok_or("accepted 129 levels")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert_eq!(error.file.as_deref(), Some("128.json"));
    assert_eq!(error.path.as_deref(), Some("next"));
    assert_eq!(
        error.message,
        r#"Prefab nesting exceeds 128 levels at "129.json"."#
    );
    assert!(!error.hint.is_empty());
    std::fs::remove_dir_all(root)?;
    Ok(())
}
