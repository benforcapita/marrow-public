//! Step 05 acceptance proofs: scenes through `game.toml`, the typed and stock
//! checks, a linked game, saving and reloading.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;

use eng_brick::{GameManifest, LinkedGame, LinkedRuntime, NativeBrick, link};
use eng_control::recording::Recorded;
use eng_control::{
    SessionHandle, check_project, check_project_with_registry, jsonrpc, mcp,
    project_schema_with_registry,
};
use eng_core::{
    Entity, EntitySnapshot, InspectValue, RuntimeBuilder, StartupPlan, SystemError, Tick, Writer,
    event,
};
use eng_scene::{
    FieldSpec, KindSchema, LogicalIdMap, ResolvedValue, SceneError, SceneFieldType, SceneValue,
    StartupLoadError, TypeRegistry, expand_and_validate_scene, prepare_scene_startup, save_scene,
    save_scene_file,
};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn std::error::Error>>;
type Values = BTreeMap<String, InspectValue>;
/// Each logical ID's kind and its values as text.
type World = BTreeMap<String, (String, BTreeMap<String, String>)>;
/// A command's exit code, standard output and standard error.
type Output = (ExitCode, Vec<u8>, Vec<u8>);

const SCENE: &str = "scenes/main.scene.json";
const GAME: &str = "start_scene = \"scenes/main.scene.json\"\n[bricks]\n";
/// A `charge` the `node` constructor refuses.
const REFUSED: i64 = 13;

struct Node {
    charge: i64,
    drift: Option<f32>,
    peer: Option<Entity>,
}

struct Marker;

event!(Seed {});

fn construct_node(values: &BTreeMap<String, ResolvedValue>) -> Result<Node, SceneError> {
    let charge = match values.get("charge") {
        Some(ResolvedValue::I64(charge)) => *charge,
        _ => 0,
    };
    if charge == REFUSED {
        return Err(SceneError::new(
            "scene.type_mismatch",
            "This charge is refused.",
            Some(SCENE.into()),
            Some("b.charge".into()),
            "Use another charge.",
        ));
    }
    Ok(Node {
        charge,
        drift: match values.get("drift") {
            Some(ResolvedValue::F32(drift)) => Some(*drift),
            _ => None,
        },
        peer: match values.get("peer") {
            Some(ResolvedValue::Entity(peer)) => Some(*peer),
            _ => None,
        },
    })
}

fn inspect_node(node: &Node) -> Values {
    BTreeMap::from([
        ("charge".into(), InspectValue::I64(node.charge)),
        (
            "drift".into(),
            node.drift.map_or(InspectValue::Null, InspectValue::F32),
        ),
        (
            "peer".into(),
            node.peer.map_or(InspectValue::Null, InspectValue::Entity),
        ),
    ])
}

fn registry() -> Result<TypeRegistry, SceneError> {
    let field = |name: &str, field_type, default: Option<SceneValue>| FieldSpec {
        name: name.into(),
        field_type,
        optional: field_type != SceneFieldType::I64,
        default,
        target_kind: (field_type == SceneFieldType::Entity).then(|| "node".into()),
        asset: None,
    };
    let fields = [
        field("charge", SceneFieldType::I64, None),
        field("drift", SceneFieldType::F32, Some(SceneValue::F32(1.5))),
        field("peer", SceneFieldType::Entity, None),
    ];
    let mut registry = TypeRegistry::new();
    registry.register::<Node>(
        KindSchema {
            name: "node".into(),
            fields: fields.map(|spec| (spec.name.clone(), spec)).into(),
        },
        construct_node,
        inspect_node,
    )?;
    registry.register::<Marker>(
        KindSchema {
            name: "marker".into(),
            fields: BTreeMap::new(),
        },
        |_| Ok(Marker),
        |_| BTreeMap::new(),
    )?;
    Ok(registry)
}

fn write(root: &Path, relative: &str, body: impl AsRef<[u8]>) -> Test {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().ok_or("the file has no folder")?)?;
    std::fs::write(path, body)?;
    Ok(())
}

fn project(tag: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("marrow-scenes-{}-{tag}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    write(&root, "game.toml", GAME)?;
    Ok(root)
}

/// Nested prefabs, two instances with different overrides, an explicit null
/// over a default, forward and mutual references, and a negative zero.
fn full_project(tag: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = project(tag)?;
    write(
        &root,
        "prefabs/pair.prefab.json",
        r#"{ "schema_version": 1, "entities": [
            { "id": "left", "kind": "node", "values": { "charge": 1, "peer": "right" } },
            { "id": "right", "kind": "node", "values": { "charge": 2, "peer": "left" } }
        ] }"#,
    )?;
    write(
        &root,
        "prefabs/group.prefab.json",
        r#"{ "schema_version": 1,
            "entities": [ { "id": "scout", "kind": "node", "values": { "peer": "pair/left" } } ],
            "prefabs": [ { "id": "pair", "prefab": "prefabs/pair.prefab.json",
                           "overrides": { "left": { "charge": 10 } } } ]
        }"#,
    )?;
    write(
        &root,
        SCENE,
        r#"{ "schema_version": 1, "name": "main",
            "entities": [
                { "id": "anchor", "kind": "node", "values": { "charge": 7, "drift": -0.0, "peer": "wave-b/scout" } },
                { "id": "goal", "kind": "marker" }
            ],
            "prefabs": [
                { "id": "wave-a", "prefab": "prefabs/group.prefab.json",
                  "overrides": { "scout": { "charge": 20, "drift": null, "peer": "/anchor" } } },
                { "id": "wave-b", "prefab": "prefabs/group.prefab.json",
                  "overrides": { "scout": { "charge": 30 }, "pair/left": { "charge": 31 } } }
            ]
        }"#,
    )?;
    Ok(root)
}

fn define_kinds(game: &mut LinkedGame) {
    game.entity::<Node>("node", |kind| {
        kind.inspect_with(inspect_node);
    });
    game.entity::<Marker>("marker", |kind| {
        kind.inspect_with(|_| BTreeMap::new());
    });
}

fn plan_for(
    root: &Path,
    scene: &str,
) -> Result<(StartupPlan, eng_scene::SceneStartupHandle), SceneError> {
    let registry = registry()?;
    prepare_scene_startup(
        expand_and_validate_scene(root, scene, &registry)?,
        &registry,
    )
}

/// Loads the scene that `game.toml` names into a linked game.
fn load(root: &Path) -> Result<(LinkedRuntime, LogicalIdMap), Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(root.join("game.toml"))?;
    let manifest = GameManifest::parse("game.toml", &source)?;
    let (plan, handle) = plan_for(root, manifest.start_scene().ok_or("no start_scene")?)?;
    let mut game = link(&manifest, &[])?;
    define_kinds(&mut game);
    game.with_startup_plan(plan);
    handle
        .finish(game.initialize())
        .map_err(|failure| format!("{failure:?}").into())
}

/// The world with every entity handle replaced by its logical ID.
fn world(
    snapshots: &[EntitySnapshot],
    ids: &LogicalIdMap,
) -> Result<World, Box<dyn std::error::Error>> {
    let name = |entity| ids.logical_id(entity).ok_or("an entity has no logical ID");
    let mut world = BTreeMap::new();
    for snapshot in snapshots {
        let mut values = BTreeMap::new();
        for (field, value) in &snapshot.values {
            let text = match value {
                InspectValue::Entity(target) => format!("-> {}", name(*target)?),
                other => format!("{other:?}"),
            };
            values.insert(field.clone(), text);
        }
        world.insert(name(snapshot.id)?.into(), (snapshot.kind.clone(), values));
    }
    Ok(world)
}

fn check_on_the_command_line(root: &Path) -> Result<Output, Box<dyn std::error::Error>> {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let args = ["check".into(), "--path".into(), root.into()];
    let code = eng_cli::execute(args.map(|arg: OsString| arg), &mut stdout, &mut stderr);
    Ok((code, stdout, stderr))
}

#[test]
fn a_scene_survives_loading_saving_and_reloading() -> Test {
    let root = full_project("round-trip")?;
    check_project_with_registry(&root, &registry()?)?;
    let (runtime, ids) = load(&root)?;
    assert_eq!(runtime.tick(), Tick(0));
    let snapshots = runtime.inspect()?;
    let before = world(&snapshots, &ids)?;

    let keys: Vec<&str> = before.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "anchor",
            "goal",
            "wave-a/pair/left",
            "wave-a/pair/right",
            "wave-a/scout",
            "wave-b/pair/left",
            "wave-b/pair/right",
            "wave-b/scout",
        ]
    );
    for (id, field, expected) in [
        ("anchor", "peer", "-> wave-b/scout"),
        ("wave-a/scout", "charge", "I64(20)"),
        ("wave-a/scout", "drift", "Null"),
        ("wave-a/scout", "peer", "-> anchor"),
        ("wave-b/scout", "charge", "I64(30)"),
        ("wave-b/scout", "drift", "F32(1.5)"),
        ("wave-b/scout", "peer", "-> wave-b/pair/left"),
        ("wave-a/pair/left", "charge", "I64(10)"),
        ("wave-b/pair/left", "charge", "I64(31)"),
        ("wave-a/pair/left", "peer", "-> wave-a/pair/right"),
        ("wave-a/pair/right", "peer", "-> wave-a/pair/left"),
    ] {
        assert_eq!(before[id].1[field], expected, "{id}.{field}");
    }

    let registry = registry()?;
    save_scene_file(
        &root.join(SCENE),
        &snapshots,
        &registry,
        Some(&ids),
        Some("main"),
    )?;
    let saved: Value = serde_json::from_slice(&std::fs::read(root.join(SCENE))?)?;
    assert_eq!(saved["prefabs"], json!([]));
    let entities = saved["entities"].as_array().ok_or("no entities saved")?;
    let saved_ids: Vec<&str> = entities.iter().filter_map(|e| e["id"].as_str()).collect();
    assert_eq!(saved_ids, keys);
    for peer in entities.iter().filter_map(|e| e["values"].get("peer")) {
        assert!(peer.is_string(), "a link was saved as {peer}");
    }

    check_project_with_registry(&root, &registry)?;
    let (reloaded, reloaded_ids) = load(&root)?;
    let mut after = world(&reloaded.inspect()?, &reloaded_ids)?;
    // Saving writes -0.0 as 0.0. Every other value is unchanged.
    let drift = after
        .get_mut("anchor")
        .and_then(|(_, v)| v.get_mut("drift"));
    let drift = drift.ok_or("anchor lost its drift")?;
    assert_eq!(std::mem::replace(drift, "F32(-0.0)".into()), "F32(0.0)");
    assert_eq!(after, before);
    Ok(())
}

struct Broken {
    label: &'static str,
    files: Vec<(&'static str, &'static [u8])>,
    code: &'static str,
    file: &'static str,
    names: &'static str,
    /// Whether the stock `eng check`, which has no registry, also rejects it.
    structural: bool,
}

const CHILD: &[u8] =
    br#"{ "schema_version": 1, "entities": [ { "id": "b", "kind": "node", "values": { "charge": 1 } } ] }"#;
const PARTIAL: &[u8] = br#"{ "schema_version": 1, "entities": [ { "id": "b", "kind": "node" } ] }"#;
const TYPO: &[u8] = br#"{ "schema_version": 1, "entities": [
    { "id": "leader", "kind": "node", "values": { "charge": 1 } },
    { "id": "scout", "kind": "node", "values": { "charge": 1, "peer": "laeder" } } ] }"#;

fn broken_projects() -> Vec<Broken> {
    let typed = |label, scene: &'static [u8], code, names| Broken {
        label,
        files: vec![(SCENE, scene)],
        code,
        file: SCENE,
        names,
        structural: false,
    };
    let structural = |label, scene, code, names| Broken {
        structural: true,
        ..typed(label, scene, code, names)
    };
    vec![
        structural("utf8", b"\xff\xfe", "scene.invalid_format", "UTF-8"),
        structural("json", b"{", "scene.invalid_format", ""),
        structural(
            "version",
            br#"{ "schema_version": 2 }"#,
            "scene.unsupported_version",
            "schema_version",
        ),
        structural(
            "envelope",
            br#"{ "schema_version": 1, "extra": 1 }"#,
            "scene.invalid_format",
            "extra",
        ),
        structural(
            "parent-path",
            br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "../x.prefab.json" } ] }"#,
            "scene.invalid_format",
            "../x.prefab.json",
        ),
        structural(
            "missing-prefab",
            br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/gone.prefab.json" } ] }"#,
            "scene.prefab_not_found",
            "prefabs/gone.prefab.json",
        ),
        Broken {
            label: "cycle",
            files: vec![
                (SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/a.prefab.json" } ] }"#),
                ("prefabs/a.prefab.json", br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/b.prefab.json" } ] }"#),
                ("prefabs/b.prefab.json", br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/c.prefab.json" } ] }"#),
                ("prefabs/c.prefab.json", br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/a.prefab.json" } ] }"#),
            ],
            code: "scene.prefab_cycle",
            file: "prefabs/c.prefab.json",
            names: "prefabs/a.prefab.json -> prefabs/b.prefab.json -> prefabs/c.prefab.json -> prefabs/a.prefab.json",
            structural: true,
        },
        Broken {
            label: "duplicate",
            files: vec![
                (SCENE, br#"{ "schema_version": 1, "entities": [ { "id": "p/b", "kind": "node", "values": { "charge": 1 } } ], "prefabs": [ { "id": "p", "prefab": "prefabs/child.prefab.json" } ] }"#),
                ("prefabs/child.prefab.json", CHILD),
            ],
            code: "scene.duplicate_entity",
            file: "prefabs/child.prefab.json",
            names: "p/b",
            structural: true,
        },
        Broken {
            label: "override",
            files: vec![
                (SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/child.prefab.json", "overrides": { "ghost": {} } } ] }"#),
                ("prefabs/child.prefab.json", CHILD),
            ],
            code: "scene.invalid_override",
            file: SCENE,
            names: "ghost",
            structural: true,
        },
        typed(
            "kind",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "ghost" } ] }"#,
            "scene.unknown_kind",
            "a: ",
        ),
        typed(
            "field",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node", "values": { "charge": 1, "mana": 1 } } ] }"#,
            "scene.unknown_field",
            "a.mana: ",
        ),
        typed(
            "float-for-i64",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node", "values": { "charge": 1.0 } } ] }"#,
            "scene.type_mismatch",
            "a.charge: ",
        ),
        typed(
            "f32-overflow",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node", "values": { "charge": 1, "drift": 1e300 } } ] }"#,
            "scene.type_mismatch",
            "a.drift: ",
        ),
        typed(
            "missing-field",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node" } ] }"#,
            "scene.missing_field",
            "a.charge: ",
        ),
        typed(
            "dangling",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node", "values": { "charge": 1, "peer": "nobody" } } ] }"#,
            "scene.dangling_ref",
            "a.peer: ",
        ),
        typed(
            "target-kind",
            br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node", "values": { "charge": 1, "peer": "m" } }, { "id": "m", "kind": "marker" } ] }"#,
            "scene.type_mismatch",
            "a.peer: ",
        ),
        Broken {
            label: "typo-in-instance",
            files: vec![
                (SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/typo.prefab.json" } ] }"#),
                ("prefabs/typo.prefab.json", TYPO),
            ],
            code: "scene.dangling_ref",
            file: "prefabs/typo.prefab.json",
            names: "p/scout.peer: ",
            structural: false,
        },
        Broken {
            label: "partial-instance",
            files: vec![
                (SCENE, br#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/partial.prefab.json" } ] }"#),
                ("prefabs/partial.prefab.json", PARTIAL),
            ],
            // Completing the field is the scene's job, so the scene is the
            // file to fix; the message names the prefab that wrote it.
            code: "scene.missing_field",
            file: "scenes/main.scene.json",
            names: "p/b.charge: ",
            structural: false,
        },
        Broken {
            label: "prefab-target-kind",
            files: vec![
                (SCENE, br#"{ "schema_version": 1 }"#),
                ("prefabs/bad.prefab.json", br#"{ "schema_version": 1, "entities": [ { "id": "a", "kind": "node", "values": { "peer": "m" } }, { "id": "m", "kind": "marker" } ] }"#),
            ],
            code: "scene.type_mismatch",
            file: "prefabs/bad.prefab.json",
            names: "a.peer: ",
            structural: false,
        },
    ]
}

#[test]
fn each_broken_project_is_rejected_by_the_right_check() -> Test {
    let registry = registry()?;
    for broken in broken_projects() {
        let label = broken.label;
        let root = project(label)?;
        for (file, body) in &broken.files {
            write(&root, file, body)?;
        }
        let error = check_project_with_registry(&root, &registry)
            .err()
            .ok_or_else(|| format!("{label}: the typed check accepted it"))?;
        assert_eq!(error.code, broken.code, "{label}: {error}");
        assert_eq!(error.file(), Some(broken.file), "{label}: {error}");
        assert!(error.message.contains(broken.names), "{label}: {error}");
        assert!(!error.hint.is_empty(), "{label}");

        let (code, stdout, stderr) = check_on_the_command_line(&root)?;
        if broken.structural {
            assert_eq!(code, ExitCode::from(1), "{label}");
            assert!(stdout.is_empty(), "{label}");
            let reported: Value = serde_json::from_slice(&stderr)?;
            assert_eq!(reported, serde_json::to_value(&error)?, "{label}");
        } else {
            assert_eq!(code, ExitCode::SUCCESS, "{label}");
            assert!(stderr.is_empty(), "{label}");
        }
    }
    Ok(())
}

#[test]
fn prefabs_may_leave_fields_and_scene_references_to_the_scene() -> Test {
    let root = project("deferred")?;
    write(&root, "prefabs/partial.prefab.json", PARTIAL)?;
    // The prefab's own "player" is a marker. "/player" must mean the scene's.
    write(
        &root,
        "prefabs/watcher.prefab.json",
        r#"{ "schema_version": 1, "entities": [
            { "id": "player", "kind": "marker" },
            { "id": "eye", "kind": "node", "values": { "charge": 1, "peer": "/player" } } ] }"#,
    )?;
    write(
        &root,
        SCENE,
        r#"{ "schema_version": 1,
            "entities": [ { "id": "player", "kind": "node", "values": { "charge": 1 } } ],
            "prefabs": [
                { "id": "p", "prefab": "prefabs/partial.prefab.json", "overrides": { "b": { "charge": 2 } } },
                { "id": "w", "prefab": "prefabs/watcher.prefab.json" } ] }"#,
    )?;
    check_project_with_registry(&root, &registry()?)?;
    let (runtime, ids) = load(&root)?;
    let world = world(&runtime.inspect()?, &ids)?;
    assert_eq!(world["w/eye"].1["peer"], "-> player");
    assert_eq!(world["p/b"].1["charge"], "I64(2)");
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_hide_a_cycle_or_leave_the_project() -> Test {
    use std::os::unix::fs::symlink;

    let registry = registry()?;
    let cycle = project("alias-cycle")?;
    write(
        &cycle,
        "prefabs/real.prefab.json",
        r#"{ "schema_version": 1, "prefabs": [ { "id": "p", "prefab": "prefabs/alias.prefab.json" } ] }"#,
    )?;
    write(&cycle, SCENE, r#"{ "schema_version": 1 }"#)?;
    symlink(
        cycle.join("prefabs/real.prefab.json"),
        cycle.join("prefabs/alias.prefab.json"),
    )?;

    let escape = project("escape")?;
    let outside = project("escape-outside")?;
    write(&outside, SCENE, r#"{ "schema_version": 1 }"#)?;
    std::fs::create_dir_all(escape.join("scenes"))?;
    symlink(outside.join(SCENE), escape.join(SCENE))?;

    for (root, code) in [
        (cycle, "scene.prefab_cycle"),
        (escape, "scene.invalid_format"),
    ] {
        let stock = check_project(&root).err().ok_or("the stock check passed")?;
        let typed = check_project_with_registry(&root, &registry);
        assert_eq!(stock.code, code);
        assert_eq!(typed.err(), Some(stock));
    }
    Ok(())
}

#[test]
fn a_live_world_with_a_non_finite_float_cannot_be_inspected_or_saved() -> Test {
    let mut game = link(&GameManifest::parse("game.toml", "[bricks]\n")?, &[])?;
    game.entity::<Node>("node", |kind| {
        kind.at_start(Node {
            charge: 1,
            drift: Some(f32::NAN),
            peer: None,
        })
        .inspect_with(inspect_node);
    });
    let runtime = game.initialize()?;
    let saved = save_scene(&runtime.inspect()?, &registry()?, None, None);
    let error = saved.err().ok_or("saved a non-finite float")?;
    assert_eq!(error.code, "scene.type_mismatch");

    let session = SessionHandle::start(Recorded::new(runtime));
    let ask = |method: &str, params: Value| {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        Cursor::new(format!("{request}\n"))
    };
    let mut output = Vec::new();
    jsonrpc::serve_reader_writer(
        Some(&session),
        ask("inspect", json!({})),
        &mut output,
        false,
    )?;
    let reply: Value = serde_json::from_slice(&output)?;
    assert_eq!(reply["error"]["code"], -32003);
    assert_eq!(reply["error"]["data"]["code"], "inspect.non_finite_float");

    let mut output = Vec::new();
    let call = json!({ "name": "eng_inspect", "arguments": {} });
    mcp::serve_stdio(Some(&session), ask("tools/call", call), &mut output)?;
    let reply: Value = serde_json::from_slice(&output)?;
    assert_eq!(reply["result"]["isError"], true);
    assert_eq!(
        reply["result"]["structuredContent"]["code"],
        "inspect.non_finite_float"
    );
    Ok(())
}

/// Reports when the world that owns it is dropped.
struct Sentinel(mpsc::Sender<()>);

impl Drop for Sentinel {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

#[test]
fn a_refused_entity_stops_the_start_and_drops_the_world() -> Test {
    let root = project("refused")?;
    write(
        &root,
        SCENE,
        format!(
            r#"{{ "schema_version": 1, "entities": [
                {{ "id": "a", "kind": "node", "values": {{ "charge": 1, "peer": "b" }} }},
                {{ "id": "b", "kind": "node", "values": {{ "charge": {REFUSED} }} }} ] }}"#
        ),
    )?;
    let expected = construct_node(&BTreeMap::from([(
        "charge".into(),
        ResolvedValue::I64(REFUSED),
    )]))
    .err()
    .ok_or("the constructor accepted the refused charge")?;

    // The same scene on a bare runtime and on a linked game.
    for linked in [false, true] {
        let (dropped, drops) = mpsc::channel();
        let (plan, handle) = plan_for(&root, SCENE)?;
        let result = if linked {
            let mut game = link(&GameManifest::parse("game.toml", GAME)?, &[])?;
            define_kinds(&mut game);
            game.entity("sentinel", |kind| {
                kind.at_start(Sentinel(dropped));
            });
            game.with_startup_plan(plan);
            handle.finish(game.initialize().map(drop))
        } else {
            let mut game = RuntimeBuilder::new();
            game.entity::<Node>("node", |kind| {
                kind.inspect_with(inspect_node);
            });
            game.entity("sentinel", |kind| {
                kind.at_start(Sentinel(dropped));
            });
            game.with_startup_plan(plan);
            handle.finish(game.initialize().map(drop))
        };
        match result {
            Err(StartupLoadError::Scene(error)) => assert_eq!(error, expected),
            other => return Err(format!("expected the constructor's error: {other:?}").into()),
        }
        assert_eq!(drops.try_iter().count(), 1, "the world was not dropped");
    }
    Ok(())
}

#[test]
fn kernel_failures_pass_through_the_scene_handle() -> Test {
    let root = full_project("kernel-failure")?;
    let manifest = GameManifest::parse("game.toml", GAME)?;
    let (plan, handle) = plan_for(&root, SCENE)?;
    // No kinds are defined, so the kernel rejects the first entity.
    let mut game = link(&manifest, &[])?;
    game.with_startup_plan(plan);
    match handle.finish(game.initialize().map(drop)) {
        Err(StartupLoadError::Runtime(error)) => assert_eq!(error.code, "startup.unknown_kind"),
        other => return Err(format!("expected a kernel error: {other:?}").into()),
    }
    Ok(())
}

#[test]
fn brick_startup_runs_before_the_scene() -> Test {
    let root = project("brick-first")?;
    write(
        &root,
        SCENE,
        format!(
            r#"{{ "schema_version": 1, "entities": [ {{ "id": "b", "kind": "node", "values": {{ "charge": {REFUSED} }} }} ] }}"#
        ),
    )?;
    let source = "name = 'waker'\nversion = '1.0.0'\n[systems.wake]\nphase = 'startup'";
    let waker = NativeBrick::new("waker/brick.toml", source, |brick| {
        brick.startup("wake", || {
            Err(SystemError::new(
                "fixture.wake_failed",
                "The brick failed first.",
                "Use a working brick.",
            ))
        });
        Ok(())
    })?;
    let manifest = format!("{GAME}[bricks.waker]\nversion = \"1.0.0\"\n");
    let mut game = link(&GameManifest::parse("game.toml", &manifest)?, &[waker])?;
    define_kinds(&mut game);
    let (plan, handle) = plan_for(&root, SCENE)?;
    game.with_startup_plan(plan);
    // The brick and the scene would both fail, so the first to run is reported.
    match handle.finish(game.initialize().map(drop)) {
        Err(StartupLoadError::Runtime(error)) => {
            assert_eq!(error.message, "The brick failed first.");
        }
        other => return Err(format!("expected the brick's error: {other:?}").into()),
    }
    Ok(())
}

/// Restoring a saved world must not re-run the world's generators: a brick
/// startup system whose event spawns entities fires once on the first load
/// and never again on a restore, or the entity doubles (issue 45).
#[test]
fn restoring_never_recreates_entities_a_startup_event_spawned() -> Test {
    let root = project("restore-startup-spawn")?;
    write(&root, SCENE, r#"{ "schema_version": 1, "entities": [] }"#)?;
    let registry = registry()?;
    let build = || {
        let mut game = RuntimeBuilder::new();
        game.import("seeder", |brick| {
            brick.startup("seed", |mut out: Writer<Seed>| {
                out.send(Seed {});
                Ok(())
            });
        });
        game.entity::<Node>("node", |kind| {
            kind.create_on(|_: &Seed| Node {
                charge: 1,
                drift: None,
                peer: None,
            })
            .inspect_with(inspect_node);
        });
        game
    };
    // First load of the authored scene: startup fires once and tick 1 spawns.
    let (plan, handle) = plan_for(&root, SCENE)?;
    let mut game = build();
    game.with_startup_plan(plan);
    let (mut runtime, ids) = handle
        .finish(game.initialize())
        .map_err(|failure| format!("startup failed: {failure:?}"))?;
    assert_eq!(runtime.inspect()?.len(), 0);
    runtime.step()?;
    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 1, "the startup event spawned one node");
    let saved = save_scene(&snapshots, &registry, Some(&ids), None)?;
    write(&root, "scenes/saved.scene.json", &saved)?;

    // Restore the saved world and step again: nothing may spawn twice.
    let (plan, handle) = plan_for(&root, "scenes/saved.scene.json")?;
    let mut game = build();
    game.with_startup_plan(plan);
    let (mut runtime, restored_ids) = handle
        .finish(game.initialize())
        .map_err(|failure| format!("startup failed: {failure:?}"))?;
    assert_eq!(runtime.inspect()?.len(), 1, "restore already re-spawned");
    runtime.step()?;
    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 1, "tick 1 after restore spawned a copy");
    let logical = restored_ids
        .logical_id(snapshots[0].id)
        .ok_or("the restored node has no logical ID")?;
    assert_eq!(logical, "node-0001");
    Ok(())
}

#[test]
fn at_start_entities_exist_before_the_scene() -> Test {
    let root = full_project("at-start-first")?;
    let (plan, handle) = plan_for(&root, SCENE)?;
    let mut game = link(&GameManifest::parse("game.toml", GAME)?, &[])?;
    game.entity::<Node>("node", |kind| {
        kind.at_start(Node {
            charge: -1,
            drift: None,
            peer: None,
        })
        .inspect_with(inspect_node);
    });
    game.entity::<Marker>("marker", |kind| {
        kind.inspect_with(|_| BTreeMap::new());
    });
    game.with_startup_plan(plan);
    let (runtime, ids) = handle
        .finish(game.initialize())
        .map_err(|failure| format!("{failure:?}"))?;
    assert_eq!(runtime.tick(), Tick(0));
    let snapshots = runtime.inspect()?;
    let nodes: Vec<_> = snapshots.iter().filter(|s| s.kind == "node").collect();
    assert_eq!(nodes[0].values["charge"], InspectValue::I64(-1));
    assert_eq!(ids.logical_id(nodes[0].id), None);
    assert_eq!(nodes.len(), 8);
    assert!(nodes[1..].iter().all(|s| ids.logical_id(s.id).is_some()));
    Ok(())
}

#[test]
fn saving_fails_closed_when_the_world_breaks_schema_parity() -> Test {
    let root = full_project("parity")?;
    let (runtime, ids) = load(&root)?;
    let snapshots = runtime.inspect()?;

    // A declared field missing from the inspection.
    let mut missing = snapshots.clone();
    missing
        .iter_mut()
        .find(|snapshot| snapshot.kind == "node")
        .ok_or("the world has no node")?
        .values
        .remove("charge");
    let error = save_scene(&missing, &registry()?, Some(&ids), Some("main"))
        .err()
        .ok_or("saved a partial inspection")?;
    assert_eq!(error.code, "scene.missing_field");

    // A peer link whose living target has the wrong kind.
    let goal = snapshots
        .iter()
        .find(|snapshot| snapshot.kind == "marker")
        .ok_or("the world has no marker")?
        .id;
    let mut wrong_kind = snapshots.clone();
    for snapshot in &mut wrong_kind {
        if let Some(InspectValue::Entity(_)) = snapshot.values.get("peer") {
            snapshot
                .values
                .insert("peer".into(), InspectValue::Entity(goal));
        }
    }
    let error = save_scene(&wrong_kind, &registry()?, Some(&ids), Some("main"))
        .err()
        .ok_or("saved a target_kind violation")?;
    assert_eq!(error.code, "scene.type_mismatch");

    // The untampered world still saves.
    save_scene(&snapshots, &registry()?, Some(&ids), Some("main"))?;
    Ok(())
}

#[test]
fn schemas_and_saves_have_the_same_bytes_in_every_project_folder() -> Test {
    let mut outputs = Vec::new();
    for tag in ["bytes-one", "bytes-two"] {
        let root = full_project(tag)?;
        let registry = registry()?;
        let exported = project_schema_with_registry(&root, Some(&registry))?;
        let schema = serde_json::to_string(&registry.to_json_schema()?)?;
        assert_eq!(serde_json::to_string(&exported["scene_schema"])?, schema);

        let (runtime, ids) = load(&root)?;
        let snapshots = runtime.inspect()?;
        let saved = save_scene(&snapshots, &registry, Some(&ids), Some("main"))?;
        assert_eq!(
            save_scene(&snapshots, &registry, Some(&ids), Some("main"))?,
            saved
        );
        assert!(saved.ends_with("}\n") && !saved.contains('\r'));
        assert!(!saved.contains("-0.0"));
        outputs.push((schema, saved));
    }
    assert_eq!(outputs[0], outputs[1]);
    Ok(())
}
