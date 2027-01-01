use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eng_core::{Entity, EntitySnapshot, InspectValue, RuntimeBuilder};
use eng_scene::{
    FieldSpec, KindSchema, LogicalIdMap, ResolvedValue, SceneError, SceneFieldType, SceneValue,
    StartupLoadError, TypeRegistry, expand_and_validate_scene, prepare_scene_startup, save_scene,
    save_scene_file,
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

struct Marker;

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
    if health == 13 {
        return Err(SceneError::new(
            "scene.type_mismatch",
            "health 13 is unlucky",
            Some("scenes/unlucky.scene.json".into()),
            Some("e.health".into()),
            "Pick another health value.",
        ));
    }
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

fn construct_marker(_values: &BTreeMap<String, ResolvedValue>) -> Result<Marker, SceneError> {
    Ok(Marker)
}

fn inspect_marker(_marker: &Marker) -> BTreeMap<String, InspectValue> {
    BTreeMap::new()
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
    registry.register::<Marker>(schema("marker", vec![]), construct_marker, inspect_marker)?;
    Ok(registry)
}

fn builder() -> RuntimeBuilder {
    let mut game = RuntimeBuilder::new();
    game.entity::<Fighter>("fighter", |kind| {
        kind.inspect_with(inspect_fighter);
    });
    game.entity::<Crystal>("crystal", |kind| {
        kind.inspect_with(inspect_crystal);
    });
    game.entity::<Marker>("marker", |kind| {
        kind.inspect_with(inspect_marker);
    });
    game
}

fn project(tag: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("eng-scene-t4-{}-{tag}", std::process::id()));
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
    { "id": "player", "kind": "fighter", "values": { "health": 100, "target": "wave-a/scout" } },
    { "id": "zeroed", "kind": "fighter", "values": { "health": 1, "speed": -0.0 } }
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

fn load(
    root: &Path,
    scene: &str,
) -> Result<(eng_core::Runtime, LogicalIdMap), Box<dyn std::error::Error>> {
    let expanded = expand_and_validate_scene(root, scene, &registry()?)?;
    let (plan, handle) = prepare_scene_startup(expanded, &registry()?)?;
    let mut game = builder();
    game.with_startup_plan(plan);
    let loaded = handle
        .finish(game.initialize())
        .map_err(|failure| format!("startup failed: {failure:?}"))?;
    Ok(loaded)
}

/// Otherwise the scene starts, and only a save finds out.
#[test]
fn a_game_that_calls_the_kind_something_else_does_not_start() -> Test {
    let root = project("other-name")?;
    standard_project(&root)?;
    let expanded = expand_and_validate_scene(&root, "scenes/arena.scene.json", &registry()?)?;
    let (plan, handle) = prepare_scene_startup(expanded, &registry()?)?;
    let mut game = RuntimeBuilder::new();
    game.entity::<Fighter>("scout", |_| {});
    game.with_startup_plan(plan);
    match handle.finish(game.initialize()) {
        Err(StartupLoadError::Runtime(error)) => {
            assert_eq!(error.code, "startup.kind_mismatch");
            assert!(
                error.message.contains("\"fighter\"") && error.message.contains("\"scout\""),
                "{error}"
            );
            Ok(())
        }
        Err(other) => Err(format!("another failure: {other:?}").into()),
        Ok(_) => Err("a scene of fighters started as scouts".into()),
    }
}

#[test]
fn mutual_references_spawn_in_deterministic_allocation_order() -> Test {
    let root = project("mutual")?;
    write(
        &root,
        "scenes/pair.scene.json",
        r#"{
  "schema_version": 1,
  "entities": [
    { "id": "alpha", "kind": "fighter", "values": { "health": 1, "target": "beta" } },
    { "id": "beta", "kind": "fighter", "values": { "health": 2, "target": "alpha" } }
  ]
}"#,
    )?;
    let (runtime, ids) = load(&root, "scenes/pair.scene.json")?;
    let alpha = ids.entity("alpha").ok_or("alpha missing")?;
    let beta = ids.entity("beta").ok_or("beta missing")?;
    assert!(alpha != beta);
    assert_eq!(ids.logical_id(alpha), Some("alpha"));
    assert_eq!(ids.logical_id(beta), Some("beta"));

    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 2);
    let mut by_id: BTreeMap<&str, &EntitySnapshot> = BTreeMap::new();
    for snap in &snapshots {
        by_id.insert(ids.logical_id(snap.id).ok_or("unmapped entity")?, snap);
    }
    assert_eq!(
        by_id["alpha"].values.get("target"),
        Some(&InspectValue::Entity(beta))
    );
    assert_eq!(
        by_id["beta"].values.get("target"),
        Some(&InspectValue::Entity(alpha))
    );

    // A second independent run allocates identical handles in identical order.
    let (_, ids_again) = load(&root, "scenes/pair.scene.json")?;
    assert_eq!(ids_again.entity("alpha"), ids.entity("alpha"));
    assert_eq!(ids_again.entity("beta"), ids.entity("beta"));
    Ok(())
}

#[test]
fn constructor_errors_are_preserved_and_runtime_errors_pass_through() -> Test {
    let root = project("failure")?;
    write(
        &root,
        "scenes/unlucky.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "e", "kind": "fighter", "values": { "health": 13 } } ] }"#,
    )?;
    let expanded = expand_and_validate_scene(&root, "scenes/unlucky.scene.json", &registry()?)?;
    let (plan, handle) = prepare_scene_startup(expanded, &registry()?)?;
    let mut game = builder();
    game.with_startup_plan(plan);
    let failure = handle
        .finish(game.initialize())
        .err()
        .ok_or("unlucky constructor succeeded")?;
    match failure {
        StartupLoadError::Scene(scene) => {
            assert_eq!(scene.code, "scene.type_mismatch");
            assert_eq!(scene.file.as_deref(), Some("scenes/unlucky.scene.json"));
            assert_eq!(scene.path.as_deref(), Some("e.health"));
            assert_eq!(scene.hint, "Pick another health value.");
        }
        StartupLoadError::Runtime(runtime) => {
            return Err(format!("expected Scene, got Runtime: {runtime:?}").into());
        }
    }

    // An unrelated kernel failure passes through unchanged.
    write(
        &root,
        "scenes/fine.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "e", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    let expanded = expand_and_validate_scene(&root, "scenes/fine.scene.json", &registry()?)?;
    let (plan, handle) = prepare_scene_startup(expanded.clone(), &registry()?)?;
    let (plan_two, _handle_two) = prepare_scene_startup(expanded, &registry()?)?;
    let mut game = builder();
    game.with_startup_plan(plan);
    game.with_startup_plan(plan_two);
    let failure = handle
        .finish(game.initialize())
        .err()
        .ok_or("a duplicate startup plan initialized")?;
    match failure {
        StartupLoadError::Runtime(runtime) => {
            assert_eq!(runtime.code, "runtime.duplicate_startup_plan");
        }
        StartupLoadError::Scene(scene) => {
            return Err(format!("expected Runtime, got Scene: {scene:?}").into());
        }
    }
    Ok(())
}

#[test]
fn save_round_trips_losslessly_through_flattened_canonical_json() -> Test {
    let root = project("roundtrip")?;
    standard_project(&root)?;
    let (runtime, ids) = load(&root, "scenes/arena.scene.json")?;
    let snapshots = runtime.inspect()?;
    let saved = save_scene(&snapshots, &registry()?, Some(&ids), Some("arena"))?;

    // Flattened slash-separated IDs; no ephemeral runtime bits on disk.
    assert!(saved.contains("\"id\": \"wave-a/scout\""));
    assert!(saved.contains("\"prefabs\": []"));
    assert!(saved.ends_with('\n') && !saved.ends_with("\n\n"));
    assert!(!saved.contains('\r'));
    for snapshot in &snapshots {
        assert!(
            !saved.contains(&snapshot.id.to_bits().to_string()),
            "ephemeral entity bits leaked into the save"
        );
    }
    // Explicit null survives even though speed has a non-null default.
    let leader_block = saved
        .split("\"id\": \"wave-a/leader\"")
        .nth(1)
        .ok_or("leader block missing")?;
    assert!(leader_block.contains("\"speed\": null"));
    // -0.0 normalizes to 0.0.
    let zeroed_block = saved
        .split("\"id\": \"zeroed\"")
        .nth(1)
        .ok_or("zeroed block missing")?;
    assert!(zeroed_block.contains("\"speed\": 0.0"));

    // Saving the same world twice is byte-identical.
    let saved_again = save_scene(&snapshots, &registry()?, Some(&ids), Some("arena"))?;
    assert_eq!(saved, saved_again);

    // Reloading the flattened save reconstructs the same world.
    write(&root, "scenes/saved.scene.json", &saved)?;
    let (reloaded, reloaded_ids) = load(&root, "scenes/saved.scene.json")?;
    let reloaded_snapshots = reloaded.inspect()?;
    assert_eq!(snapshots.len(), reloaded_snapshots.len());
    let resaved = save_scene(
        &reloaded_snapshots,
        &registry()?,
        Some(&reloaded_ids),
        Some("arena"),
    )?;
    assert_eq!(saved, resaved);
    Ok(())
}

#[test]
fn dynamic_entities_get_numbered_ids_skipping_taken_ones() -> Test {
    let root = project("dynamic")?;
    write(
        &root,
        "scenes/named.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "fighter-0001", "kind": "fighter", "values": { "health": 1 } } ] }"#,
    )?;
    let (runtime, ids) = load(&root, "scenes/named.scene.json")?;
    let mut snapshots = runtime.inspect()?;
    // A dynamically spawned entity: living, but absent from the LogicalIdMap.
    let foreign = runtime
        .entity_from_bits(snapshots[0].id.to_bits() + (1_u64 << 32))
        .ok_or("foreign bits invalid")?;
    let mut extra_values = BTreeMap::new();
    extra_values.insert("health".into(), InspectValue::I64(7));
    extra_values.insert("speed".into(), InspectValue::Null);
    extra_values.insert("target".into(), InspectValue::Null);
    snapshots.push(EntitySnapshot {
        id: foreign,
        kind: "fighter".into(),
        values: extra_values,
    });
    let saved = save_scene(&snapshots, &registry()?, Some(&ids), None)?;
    assert!(saved.contains("\"id\": \"fighter-0001\""));
    assert!(saved.contains("\"id\": \"fighter-0002\""));

    // With no map at all every entity is dynamic, numbered from 0001.
    let anonymous = save_scene(&snapshots[..1], &registry()?, None, None)?;
    assert!(anonymous.contains("\"id\": \"fighter-0001\""));
    Ok(())
}

#[test]
fn counter_ids_never_collide_with_mapped_ids_that_sort_later() -> Test {
    let root = project("counter-collision")?;
    // A scene may legally name a crystal "fighter-0001".
    write(
        &root,
        "scenes/named.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "fighter-0001", "kind": "crystal", "values": {} } ] }"#,
    )?;
    let (runtime, ids) = load(&root, "scenes/named.scene.json")?;
    let snapshots = runtime.inspect()?;
    let crystal = snapshots
        .iter()
        .find(|snap| snap.kind == "crystal")
        .ok_or("crystal missing")?
        .clone();
    // A dynamically spawned fighter with no map entry: its counter starts at
    // fighter-0001 even though that ID is already mapped to the crystal.
    let foreign = runtime
        .entity_from_bits(crystal.id.to_bits() + (1_u64 << 32))
        .ok_or("foreign bits invalid")?;
    let fighter = fighter_snapshot(foreign, valid_fighter_values(InspectValue::Null));
    let saved = save_scene(&[fighter, crystal], &registry()?, Some(&ids), None)?;
    assert_eq!(saved.matches("\"id\": \"fighter-0001\"").count(), 1);
    assert!(saved.contains("\"id\": \"fighter-0002\""));
    Ok(())
}

struct Minter;

fn mint_handles() -> Result<(Entity, Entity), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.entity::<Minter>("minter", |kind| {
        kind.at_start(Minter);
    });
    let runtime = game.initialize()?;
    let snapshots = runtime.inspect()?;
    let host = snapshots
        .iter()
        .find(|snap| snap.kind == "minter")
        .ok_or("minter missing")?
        .id;
    // A handle that is not living anywhere in the snapshot sets below.
    let ghost = runtime
        .entity_from_bits(host.to_bits() + (1_u64 << 32))
        .ok_or("ghost bits invalid")?;
    Ok((host, ghost))
}

fn fighter_snapshot(id: Entity, values: Vec<(&str, InspectValue)>) -> EntitySnapshot {
    EntitySnapshot {
        id,
        kind: "fighter".into(),
        values: values
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
    }
}

fn valid_fighter_values(target: InspectValue) -> Vec<(&'static str, InspectValue)> {
    vec![
        ("health", InspectValue::I64(1)),
        ("speed", InspectValue::Null),
        ("target", target),
    ]
}

#[test]
fn save_fails_closed_on_every_parity_and_link_violation() -> Test {
    let registry = registry()?;
    let (host, ghost) = mint_handles()?;

    // Target handle is not living in the snapshot set.
    let dangling = save_scene(
        &[fighter_snapshot(
            host,
            valid_fighter_values(InspectValue::Entity(ghost)),
        )],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved a dangling reference")?;
    assert_eq!(dangling.code, "scene.dangling_ref");
    assert!(!dangling.hint.is_empty());

    // Living target of the wrong kind.
    let crystal_snapshot = EntitySnapshot {
        id: ghost,
        kind: "crystal".into(),
        values: BTreeMap::from([("power".into(), InspectValue::U64(1))]),
    };
    let wrong_kind = save_scene(
        &[
            crystal_snapshot.clone(),
            fighter_snapshot(host, valid_fighter_values(InspectValue::Entity(ghost))),
        ],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved a target_kind violation")?;
    assert_eq!(wrong_kind.code, "scene.type_mismatch");

    // Unregistered kind.
    let unknown = save_scene(
        &[EntitySnapshot {
            id: host,
            kind: "ghost".into(),
            values: BTreeMap::new(),
        }],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved an unregistered kind")?;
    assert_eq!(unknown.code, "scene.unknown_kind");

    // Declared field missing from the inspection map.
    let missing = save_scene(
        &[fighter_snapshot(host, vec![("speed", InspectValue::Null)])],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved a partial inspection")?;
    assert_eq!(missing.code, "scene.missing_field");

    // Undeclared extra key.
    let extra = save_scene(
        &[fighter_snapshot(
            host,
            valid_fighter_values(InspectValue::Null)
                .into_iter()
                .chain([("mana", InspectValue::I64(3))])
                .collect(),
        )],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved an undeclared field")?;
    assert_eq!(extra.code, "scene.unknown_field");

    // Wrong InspectValue variant.
    let variant = save_scene(
        &[fighter_snapshot(
            host,
            valid_fighter_values(InspectValue::Null)
                .into_iter()
                .map(|(key, value)| {
                    if key == "health" {
                        (key, InspectValue::Bool(true))
                    } else {
                        (key, value)
                    }
                })
                .collect(),
        )],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved a mismatched variant")?;
    assert_eq!(variant.code, "scene.type_mismatch");

    // Non-finite f32.
    let non_finite = save_scene(
        &[fighter_snapshot(
            host,
            valid_fighter_values(InspectValue::Null)
                .into_iter()
                .map(|(key, value)| {
                    if key == "speed" {
                        (key, InspectValue::F32(f32::NAN))
                    } else {
                        (key, value)
                    }
                })
                .collect(),
        )],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved a non-finite float")?;
    assert_eq!(non_finite.code, "scene.type_mismatch");

    // A zero-field kind legitimately saves an empty values map.
    let zero = save_scene(
        &[EntitySnapshot {
            id: host,
            kind: "marker".into(),
            values: BTreeMap::new(),
        }],
        &registry,
        None,
        None,
    )?;
    assert!(zero.contains("\"values\": {}"));
    Ok(())
}

#[test]
fn save_scene_file_is_atomic_and_never_clobbers_on_failure() -> Test {
    let root = project("atomic")?;
    let target = root.join("save.scene.json");
    std::fs::write(&target, "original")?;
    let registry = registry()?;
    let (host, ghost) = mint_handles()?;

    // A failing save leaves the pre-existing file and no temp litter.
    let failure = save_scene_file(
        &target,
        &[fighter_snapshot(
            host,
            valid_fighter_values(InspectValue::Entity(ghost)),
        )],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved a dangling reference to disk")?;
    assert_eq!(failure.code, "scene.dangling_ref");
    assert_eq!(std::fs::read_to_string(&target)?, "original");
    let entries: Vec<_> = std::fs::read_dir(&root)?.collect::<Result<_, _>>()?;
    assert_eq!(entries.len(), 1, "temp files leaked: {entries:?}");

    // A successful save replaces the file atomically with clean LF JSON.
    save_scene_file(
        &target,
        &[fighter_snapshot(
            host,
            valid_fighter_values(InspectValue::Null),
        )],
        &registry,
        None,
        Some("saved"),
    )?;
    let written = std::fs::read_to_string(&target)?;
    assert!(written.ends_with('\n') && !written.contains('\r'));
    assert!(written.contains("\"name\": \"saved\""));
    assert!(written.contains("\"id\": \"fighter-0001\""));
    Ok(())
}

#[test]
fn saving_skips_a_leftover_temp_file_and_reports_a_missing_folder() -> Test {
    let root = project("temp-files")?;
    let registry = registry()?;
    let leftover = root.join(format!(".a.scene.json.tmp-{}-1", std::process::id()));
    std::fs::write(&leftover, "leftover")?;
    save_scene_file(&root.join("a.scene.json"), &[], &registry, None, None)?;
    assert_eq!(std::fs::read_to_string(&leftover)?, "leftover");
    assert!(root.join("a.scene.json").is_file());

    let error = save_scene_file(&root.join("gone/a.scene.json"), &[], &registry, None, None)
        .err()
        .ok_or("saved into a missing folder")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(error.message.contains("Cannot create a temp file"));
    Ok(())
}

#[test]
fn a_null_in_a_required_field_is_never_saved() -> Test {
    let registry = registry()?;
    let (host, _ghost) = mint_handles()?;
    let error = save_scene(
        &[fighter_snapshot(
            host,
            vec![
                ("health", InspectValue::Null),
                ("speed", InspectValue::Null),
                ("target", InspectValue::Null),
            ],
        )],
        &registry,
        None,
        None,
    )
    .err()
    .ok_or("saved null in a required field")?;
    assert_eq!(error.code, "scene.type_mismatch");
    assert!(error.message.contains("not optional"), "{}", error.message);
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn a_saved_world_restores_without_duplicating_at_start_entities() -> Test {
    let root = project("restore")?;
    write(
        &root,
        "scenes/one.scene.json",
        r#"{ "schema_version": 1, "entities": [ { "id": "hero", "kind": "fighter", "values": { "health": 3, "target": null } } ] }"#,
    )?;
    let build = || {
        let mut game = RuntimeBuilder::new();
        game.entity::<Fighter>("fighter", |kind| {
            kind.at_start(Fighter {
                health: 7,
                speed: None,
                target: None,
            })
            .inspect_with(inspect_fighter);
        });
        game
    };
    // First load: the authored scene sits next to the at_start entity.
    let expanded = expand_and_validate_scene(&root, "scenes/one.scene.json", &registry()?)?;
    let (plan, handle) = prepare_scene_startup(expanded, &registry()?)?;
    let mut game = build();
    game.with_startup_plan(plan);
    let (runtime, ids) = handle
        .finish(game.initialize())
        .map_err(|failure| format!("startup failed: {failure:?}"))?;
    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 2, "at_start plus the scene entity");

    // Save the live world. A saved file declares itself a world restore.
    let saved = save_scene(&snapshots, &registry()?, Some(&ids), Some("saved"))?;
    assert!(saved.contains("\"restores_world\": true"), "{saved}");
    write(&root, "scenes/saved.scene.json", &saved)?;

    // Reloading the saved world must reproduce it exactly: no second
    // at_start entity next to the saved copy.
    let reexpanded = expand_and_validate_scene(&root, "scenes/saved.scene.json", &registry()?)?;
    let (plan, handle) = prepare_scene_startup(reexpanded, &registry()?)?;
    let mut game = build();
    game.with_startup_plan(plan);
    let (runtime, ids) = handle
        .finish(game.initialize())
        .map_err(|failure| format!("startup failed: {failure:?}"))?;
    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 2, "restore duplicated the world");
    let healths: BTreeMap<String, i64> = snapshots
        .iter()
        .map(|snapshot| {
            let logical = ids
                .logical_id(snapshot.id)
                .ok_or("a restored entity has no logical ID")?;
            let health = match snapshot.values.get("health") {
                Some(InspectValue::I64(health)) => *health,
                other => return Err(format!("health inspected as {other:?}").into()),
            };
            Ok((logical.to_string(), health))
        })
        .collect::<Result<_, Box<dyn std::error::Error>>>()?;
    assert_eq!(
        healths,
        BTreeMap::from([("fighter-0001".to_string(), 7), ("hero".to_string(), 3)])
    );
    Ok(())
}

#[test]
fn a_hand_authored_restore_marker_also_skips_at_start() -> Test {
    let root = project("restore-by-hand")?;
    write(
        &root,
        "scenes/kept.scene.json",
        r#"{ "schema_version": 1, "restores_world": true, "entities": [ { "id": "hero", "kind": "fighter", "values": { "health": 3, "target": null } } ] }"#,
    )?;
    let expanded = expand_and_validate_scene(&root, "scenes/kept.scene.json", &registry()?)?;
    let (plan, handle) = prepare_scene_startup(expanded, &registry()?)?;
    let mut game = RuntimeBuilder::new();
    game.entity::<Fighter>("fighter", |kind| {
        kind.at_start(Fighter {
            health: 7,
            speed: None,
            target: None,
        })
        .inspect_with(inspect_fighter);
    });
    game.with_startup_plan(plan);
    let (runtime, _ids) = handle
        .finish(game.initialize())
        .map_err(|failure| format!("startup failed: {failure:?}"))?;
    assert_eq!(
        runtime.inspect()?.len(),
        1,
        "at_start leaked into a restore"
    );
    Ok(())
}
