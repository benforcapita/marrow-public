use std::collections::BTreeMap;

use eng_scene::{
    FieldSpec, KindSchema, SceneError, SceneFieldType, SceneFile, SceneFiles, SceneValue,
    TypeRegistry, expand_scene_from, validate_project_from,
};

type Test = Result<(), Box<dyn std::error::Error>>;

const ARENA: &str = "scenes/arena.scene.json";
const ACTOR: &str =
    r#"{"schema_version":1,"entities":[{"id":"hero","kind":"actor","values":{"art":"hero/run"}}]}"#;

struct Files<'a>(BTreeMap<&'a str, &'a str>);

impl SceneFiles for Files<'_> {
    fn read(&mut self, path: &str, referenced_by: Option<&str>) -> Result<SceneFile, SceneError> {
        let text = self.0.get(path).ok_or_else(|| {
            SceneError::new(
                "asset.missing_file",
                format!("Missing {path}"),
                referenced_by.map(String::from),
                None,
                "Add the file.",
            )
        })?;
        Ok(SceneFile {
            identity: path.into(),
            bytes: text.as_bytes().into(),
        })
    }

    fn list(&mut self, directory: &str, suffix: &str) -> Result<Vec<String>, SceneError> {
        Ok(self
            .0
            .keys()
            .filter(|path| path.starts_with(&format!("{directory}/")) && path.ends_with(suffix))
            .map(|path| String::from(*path))
            .collect())
    }
}

fn sprite() -> FieldSpec {
    FieldSpec {
        name: "art".into(),
        field_type: SceneFieldType::String,
        optional: false,
        default: None,
        target_kind: None,
        asset: Some("sprite".into()),
    }
}

fn registry(field: FieldSpec) -> Result<TypeRegistry, SceneError> {
    let mut registry = TypeRegistry::new();
    registry.register(
        KindSchema {
            name: "actor".into(),
            fields: BTreeMap::from([(field.name.clone(), field)]),
        },
        |_| Ok(()),
        |_| BTreeMap::new(),
    )?;
    Ok(registry)
}

#[test]
fn a_scene_naming_a_missing_sprite_is_refused() -> Test {
    let mut files = Files(BTreeMap::from([(ARENA, ACTOR)]));
    let result = expand_scene_from(&mut files, ARENA, Some(&registry(sprite())?), |kind, id| {
        matches!((kind, id), ("image", "hero/run") | ("sprite", "hero/idle"))
    });
    assert_eq!(
        result.as_ref().map_err(|e| (e.code, e.file.clone())),
        Err(("asset.missing_reference", Some(ARENA.into())))
    );
    let error = result.err().ok_or("accepted the missing sprite")?;
    assert_eq!(error.path.as_deref(), Some("hero.art"));
    assert!(error.message.contains("sprite") && error.message.contains("hero/run"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn a_scene_naming_a_sprite_is_accepted() -> Test {
    let mut files = Files(BTreeMap::from([(ARENA, ACTOR)]));
    let scene = expand_scene_from(&mut files, ARENA, Some(&registry(sprite())?), |kind, id| {
        (kind, id) == ("sprite", "hero/run")
    })?;
    assert_eq!(
        scene.entities["hero"].values["art"],
        SceneValue::String("hero/run".into())
    );
    Ok(())
}

#[test]
fn asset_on_a_number_field_is_refused() {
    let field = FieldSpec {
        field_type: SceneFieldType::U64,
        ..sprite()
    };
    assert_eq!(
        registry(field).map(|_| ()).map_err(|e| e.code),
        Err("scene.invalid_format")
    );
}

#[test]
fn unknown_asset_kinds_are_refused() {
    let field = FieldSpec {
        asset: Some("sprites".into()),
        ..sprite()
    };
    assert_eq!(
        registry(field).map(|_| ()).map_err(|e| e.code),
        Err("scene.invalid_format")
    );
}

#[test]
fn schemas_identify_each_asset_kind_including_overrides() -> Test {
    for kind in ["image", "sprite", "map", "mesh", "font", "clip"] {
        let schema = registry(FieldSpec {
            asset: Some(kind.into()),
            ..sprite()
        })?
        .to_json_schema()?;
        for document in ["scene", "prefab"] {
            for def in ["actor", "actor_override"] {
                assert_eq!(
                    schema[document]["$defs"][def]["properties"]["art"]["x-marrow-asset"],
                    kind
                );
            }
        }
    }
    Ok(())
}

#[test]
fn scenes_are_read_from_the_given_files() -> Test {
    let scene = r#"{"schema_version":1,"prefabs":[{"id":"left","prefab":"./other\\actor.prefab.json"},{"id":"right","prefab":"other//actor.prefab.json"}]}"#;
    let mut files = Files(BTreeMap::from([
        (ARENA, scene),
        ("other/actor.prefab.json", ACTOR),
        ("prefabs/solo.prefab.json", ACTOR),
    ]));
    let summary = validate_project_from(
        &mut files,
        Some(r".\scenes//arena.scene.json"),
        None,
        |_, _| false,
    )?;
    assert_eq!(summary.scenes, [ARENA]);
    assert_eq!(summary.prefabs, ["prefabs/solo.prefab.json"]);
    let expanded = expand_scene_from(&mut files, ARENA, None, |_, _| false)?;
    assert_eq!(expanded.entities.len(), 2);
    assert_eq!(
        expanded.entities["left/hero"].source_file,
        "other/actor.prefab.json"
    );
    assert_eq!(
        expanded.entities["right/hero"].values["art"],
        SceneValue::String("hero/run".into())
    );
    Ok(())
}

#[test]
fn defaults_are_checked_and_optional_null_clears_them() -> Test {
    let mut files = Files(BTreeMap::from([(
        ARENA,
        r#"{"schema_version":1,"entities":[{"id":"hero","kind":"actor"}]}"#,
    )]));
    let registry = registry(FieldSpec {
        optional: true,
        default: Some(SceneValue::String("missing".into())),
        ..sprite()
    })?;
    let result = validate_project_from(&mut files, None, Some(&registry), |_, _| false);
    assert_eq!(result.map_err(|e| e.code), Err("asset.missing_reference"));
    files.0.insert(
        ARENA,
        r#"{"schema_version":1,"entities":[{"id":"hero","kind":"actor","values":{"art":null}}]}"#,
    );
    let scene = expand_scene_from(&mut files, ARENA, Some(&registry), |_, _| false)?;
    assert_eq!(scene.entities["hero"].values["art"], SceneValue::Null);
    Ok(())
}

#[test]
fn asset_checks_use_the_effective_value_and_its_author() -> Test {
    let prefab = "prefabs/actor.prefab.json";
    let scene = r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":"prefabs/actor.prefab.json","overrides":{"hero":{"art":"hero/idle"}}}]}"#;
    let mut files = Files(BTreeMap::from([(ARENA, scene), (prefab, ACTOR)]));
    let registry = registry(sprite())?;
    let error = expand_scene_from(&mut files, ARENA, Some(&registry), |_, id| id == "hero/run")
        .err()
        .ok_or("accepted a missing override")?;
    assert_eq!(error.code, "asset.missing_reference");
    assert_eq!(error.file.as_deref(), Some(ARENA));
    assert_eq!(error.path.as_deref(), Some("one/hero.art"));
    expand_scene_from(&mut files, ARENA, Some(&registry), |_, id| {
        id == "hero/idle"
    })?;
    let result =
        validate_project_from(&mut files, None, Some(&registry), |_, id| id == "hero/idle");
    assert_eq!(
        result.map_err(|e| (e.code, e.file)),
        Err(("asset.missing_reference", Some(prefab.into())))
    );
    Ok(())
}

#[test]
fn supplied_files_reject_traversal_and_normalized_cycles() -> Test {
    for (path, code) in [
        ("../outside", "scene.invalid_format"),
        ("./scenes//arena.scene.json", "scene.prefab_cycle"),
    ] {
        let scene =
            format!(r#"{{"schema_version":1,"prefabs":[{{"id":"one","prefab":"{path}"}}]}}"#);
        let mut files = Files(BTreeMap::from([(ARENA, scene.as_str())]));
        let result = expand_scene_from(&mut files, ARENA, None, |_, _| false);
        assert_eq!(
            result.map_err(|e| (e.code, e.file)),
            Err((code, Some(ARENA.into())))
        );
    }
    Ok(())
}

#[test]
fn disk_paths_keep_their_canonical_identity_and_normalized_name() -> Test {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let (canonical, display) = eng_scene::resolve_project_path(root, r".\tests//asset_refs.rs")?;
    assert_eq!(display, "tests/asset_refs.rs");
    assert_eq!(canonical, root.join("tests/asset_refs.rs").canonicalize()?);
    Ok(())
}

#[test]
fn disk_checks_resolve_the_start_scene_before_validating_scene_contents() -> Test {
    let root = std::env::temp_dir().join(format!("marrow-start-scene-{}", std::process::id()));
    std::fs::create_dir_all(root.join("scenes"))?;
    std::fs::write(root.join(ARENA), "{")?;
    let result = eng_scene::validate_project_structural(&root, Some("scenes/missing.scene.json"));
    std::fs::remove_dir_all(root)?;
    assert_eq!(
        result.map_err(|e| (e.code, e.file)),
        Err(("scene.invalid_format", Some("game.toml".into())))
    );
    Ok(())
}
