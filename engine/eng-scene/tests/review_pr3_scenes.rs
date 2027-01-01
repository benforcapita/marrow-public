use std::collections::BTreeMap;

use eng_scene::{
    FieldSpec, KindSchema, SceneError, SceneFieldType, SceneFile, SceneFiles, TypeRegistry,
    expand_scene_from,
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
fn pr3_scene_naming_a_missing_sprite_is_refused() -> Test {
    let mut files = Files(BTreeMap::from([(ARENA, ACTOR)]));
    let result = expand_scene_from(&mut files, ARENA, Some(&registry(sprite())?), |kind, id| {
        (kind, id) == ("sprite", "hero/idle")
    });
    assert_eq!(
        result
            .as_ref()
            .map_err(|error| (error.code, error.file.clone())),
        Err(("asset.missing_reference", Some(ARENA.into())))
    );
    Ok(())
}

#[test]
fn pr3_scene_naming_a_sprite_is_accepted() -> Test {
    let mut files = Files(BTreeMap::from([(ARENA, ACTOR)]));
    let scene = expand_scene_from(&mut files, ARENA, Some(&registry(sprite())?), |kind, id| {
        (kind, id) == ("sprite", "hero/run")
    })?;
    assert_eq!(scene.entities.len(), 1);
    Ok(())
}

#[test]
fn pr3_asset_on_a_number_field_is_refused() {
    let field = FieldSpec {
        field_type: SceneFieldType::U64,
        ..sprite()
    };
    assert_eq!(
        registry(field).map(|_| ()).map_err(|error| error.code),
        Err("scene.invalid_format")
    );
}

#[test]
fn pr3_unknown_asset_kind_is_refused() {
    let field = FieldSpec {
        asset: Some("sprites".into()),
        ..sprite()
    };
    assert_eq!(
        registry(field).map(|_| ()).map_err(|error| error.code),
        Err("scene.invalid_format")
    );
}

#[test]
fn pr3_scenes_are_read_from_the_given_files() -> Test {
    let mut files = Files(BTreeMap::from([(ARENA, ACTOR)]));
    let scene = expand_scene_from(&mut files, ARENA, None, |_, _| false)?;
    assert_eq!(scene.entities.len(), 1);
    Ok(())
}

#[test]
fn pr3_schema_shows_the_asset_kind() -> Test {
    let schema = registry(sprite())?.to_json_schema()?;
    assert_eq!(
        schema["scene"]["$defs"]["actor"]["properties"]["art"]["x-marrow-asset"],
        "sprite"
    );
    Ok(())
}
