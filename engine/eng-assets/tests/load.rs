use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use eng_assets::{
    AssetError, Clip, Folder, Font, Image, Library, Map, Mesh, ProjectPath, Snapshot, Source,
    Sprite, Stamp, Vertex, load,
};
use serde_json::json;

type Checked = Result<(), Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(label: &str) -> std::io::Result<Self> {
        let root = std::env::temp_dir().join(format!("marrow-load-{label}-{}", std::process::id()));
        fs::create_dir(&root)?;
        let project = Self(root);
        fs::create_dir(project.0.join("models"))?;
        let model = json!({
            "asset":{"version":"2.0"},
            "buffers":[{"byteLength":72,"uri":"crate.bin"}],
            "bufferViews":[{"buffer":0,"byteLength":72,"byteStride":24}],
            "accessors":[
                {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
                {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"},
                {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC2"}
            ],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"material":0}]}],
            "images":[{"uri":"crate.png"}],
            "textures":[{"source":0}],
            "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
            "nodes":[{"mesh":0}],
            "scenes":[{"nodes":[0]}]
        });
        let vertices: Vec<_> = [
            0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
        ]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
        fs::write(project.0.join("models/crate.gltf"), model.to_string())?;
        fs::write(project.0.join("models/crate.bin"), vertices)?;
        fs::write(
            project.0.join("assets.json"),
            r#"{"schema_version":1,"meshes":{"crate":"models/crate.gltf"}}"#,
        )?;
        Ok(project)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_missing_texture_names_its_chain() -> Checked {
    let project = Project::new("missing")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let error = load(&mut snapshot)
        .err()
        .ok_or("accepted a missing texture")?;
    assert_eq!(error.code, "asset.missing_file");
    assert!(
        error
            .message
            .contains("assets.json -> models/crate.gltf -> models/crate.png")
    );
    assert_eq!(error.file.as_deref(), Some("models/crate.gltf"));
    assert!(error.message.contains("mesh \"crate\""));
    assert!(!error.hint.is_empty());
    assert_eq!(
        snapshot
            .asked()
            .get(&ProjectPath::parse("models/crate.png")?),
        Some(&None)
    );
    assert_eq!(snapshot.asked().len(), 4);
    Ok(())
}

fn png() -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 10, 10);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.write_header()?.write_image_data(&[255; 100])?;
    Ok(bytes)
}

fn complete_project(label: &str) -> Result<Project, Box<dyn std::error::Error>> {
    let project = Project::new(label)?;
    let manifest = json!({
        "schema_version":1,
        "images":{"sheet":"models/crate.png"},
        "sprites":{"run":{"image":"sheet","x":1,"y":2,"width":3,"height":4,"frames":2,"pivot_x":1,"pivot_y":3,"units_per_pixel":0.5}},
        "maps":{"level":{"image":"sheet","tile":2,"columns":2,"rows":1,"cells":[1,2],"units_per_pixel":1}},
        "fonts":{"small":{"image":"sheet","cell_width":1,"cell_height":1,"columns":10}},
        "meshes":{"crate":"models/crate.gltf"},
        "clips":{"jump":"jump.wav"}
    });
    fs::write(project.0.join("assets.json"), manifest.to_string())?;
    fs::write(project.0.join("models/crate.png"), png()?)?;
    fs::write(project.0.join("jump.wav"), b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0")?;
    Ok(project)
}

#[test]
fn decoded_images_are_shared_by_many_ids_and_model_textures() -> Checked {
    let project = complete_project("aliases")?;
    let mut images = json!({});
    for i in 0..1000 {
        images[format!("sheet{i}")] = json!("models/crate.png");
    }
    let manifest = json!({
        "schema_version":1,
        "images":images,
        "meshes":{"crate":"models/crate.gltf"}
    });
    fs::write(project.0.join("assets.json"), manifest.to_string())?;
    let folder = Folder::new(&project.0)?;
    let items = load(&mut Snapshot::new(&folder)?)?;
    let texture = items.image("crate#texture").ok_or("missing texture")?;
    for i in 0..1000 {
        let image = items.image(&format!("sheet{i}")).ok_or("missing image")?;
        assert!(std::ptr::eq(image, texture));
    }
    Ok(())
}

#[test]
fn decoded_meshes_and_clips_share_storage_and_keep_dependencies() -> Checked {
    let project = complete_project("shared")?;
    let manifest = json!({
        "schema_version":1,
        "meshes":{"a":"models/crate.gltf","b":"models/crate.gltf"},
        "clips":{"one":"jump.wav","two":"jump.wav"}
    });
    fs::write(project.0.join("assets.json"), manifest.to_string())?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    let a = items.mesh("a").ok_or("missing mesh a")?;
    let b = items.mesh("b").ok_or("missing mesh b")?;
    assert!(std::ptr::eq(a.vertices.as_slice(), b.vertices.as_slice()));
    assert!(std::ptr::eq(a.indices.as_slice(), b.indices.as_slice()));
    assert!(std::ptr::eq(
        items.image("a#texture").ok_or("missing texture a")?,
        items.image("b#texture").ok_or("missing texture b")?,
    ));
    assert!(std::ptr::eq(
        items.clip("one").ok_or("missing clip one")?,
        items.clip("two").ok_or("missing clip two")?,
    ));
    let revision = snapshot.seal(items)?;
    for id in ["a", "b"] {
        let deps = &revision.dependencies()[&format!("mesh:{id}")];
        assert_eq!(deps.file, Some(ProjectPath::parse("models/crate.gltf")?));
        assert_eq!(
            deps.uses,
            [
                "models/crate.bin".into(),
                "models/crate.png".into(),
                format!("image:{id}#texture")
            ]
            .into()
        );
    }
    Ok(())
}

#[test]
fn a_folder_gives_what_code_builds() -> Checked {
    let project = complete_project("all")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    let revision = snapshot.seal(items)?;
    let mut library = Library::new();
    let image = Image {
        width: 10,
        height: 10,
        rgba: vec![255; 400],
    };
    library
        .image("sheet", image.clone())
        .image("crate#texture", image)
        .sprite(
            "run",
            Sprite {
                image: "sheet".into(),
                x: 1,
                y: 2,
                width: 3,
                height: 4,
                frames: 2,
                pivot_x: 1,
                pivot_y: 3,
                units_per_pixel: 0.5,
            },
        )
        .map(
            "level",
            Map {
                image: "sheet".into(),
                tile: 2,
                columns: 2,
                rows: 1,
                cells: vec![1, 2],
                units_per_pixel: 1.,
            },
        )
        .font(
            "small",
            Font {
                image: "sheet".into(),
                cell_width: 1,
                cell_height: 1,
                columns: 10,
            },
        )
        .mesh(
            "crate",
            Mesh {
                image: Some("crate#texture".into()),
                indices: vec![0, 1, 2],
                vertices: [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
                    .map(|position| Vertex {
                        position,
                        normal: [0., 0., 1.],
                        uv: [0.; 2],
                        color: 0xffffffff,
                    })
                    .to_vec(),
            },
        )
        .clip(
            "jump",
            Clip {
                rate: 8000,
                channels: 1,
                samples: vec![5],
            },
        );
    let built = library.finish()?;
    let loaded = revision.items();
    assert_eq!(loaded.image("sheet"), built.image("sheet"));
    assert_eq!(loaded.image("crate#texture"), built.image("crate#texture"));
    assert_eq!(loaded.sprite("run"), built.sprite("run"));
    assert_eq!(loaded.map("level"), built.map("level"));
    assert_eq!(loaded.font("small"), built.font("small"));
    assert_eq!(loaded.mesh("crate"), built.mesh("crate"));
    assert_eq!(loaded.clip("jump"), built.clip("jump"));
    assert_eq!(revision.files().len(), 5);
    assert_eq!(revision.asked().len(), 5);
    assert_eq!(
        revision.asked()[&ProjectPath::parse("models/crate.bin")?].map(|s| s.length),
        Some(72)
    );
    assert_eq!(
        &*revision.files()[&ProjectPath::parse("models/crate.png")?],
        png()?
    );
    Ok(())
}

#[test]
fn the_uses_of_an_item_are_listed() -> Checked {
    let project = complete_project("uses")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    snapshot.record_use("scenes/level.scene.json", "sprite:run");
    snapshot.record_use("scenes/level.scene.json", "actors/hero.prefab.json");
    let revision = snapshot.seal(items)?;
    let deps = revision.dependencies();
    assert_eq!(
        deps["image:sheet"].file,
        Some(ProjectPath::parse("models/crate.png")?)
    );
    assert!(deps["image:sheet"].uses.is_empty());
    assert_eq!(
        deps["models/crate.png"].used_by,
        ["image:sheet".into(), "mesh:crate".into()].into()
    );
    assert_eq!(
        deps["image:sheet"].used_by,
        ["font:small".into(), "map:level".into(), "sprite:run".into()].into()
    );
    assert_eq!(deps["sprite:run"].uses, ["image:sheet".into()].into());
    assert_eq!(
        deps["sprite:run"].used_by,
        ["scenes/level.scene.json".into()].into()
    );
    assert!(
        deps["scenes/level.scene.json"]
            .uses
            .contains("actors/hero.prefab.json")
    );
    assert_eq!(
        deps["mesh:crate"].file,
        Some(ProjectPath::parse("models/crate.gltf")?)
    );
    assert_eq!(
        deps["mesh:crate"].uses,
        [
            "models/crate.bin".into(),
            "models/crate.png".into(),
            "image:crate#texture".into()
        ]
        .into()
    );
    assert!(deps["image:crate#texture"].used_by.contains("mesh:crate"));
    assert_eq!(
        deps["clip:jump"].file,
        Some(ProjectPath::parse("jump.wav")?)
    );
    Ok(())
}

#[test]
fn paths_that_differ_in_case_are_refused() -> Checked {
    let project = Project::new("case")?;
    fs::write(
        project.0.join("assets.json"),
        r#"{"schema_version":1,"images":{"a":"Sheet.png","b":"sheet.png"}}"#,
    )?;
    fs::write(project.0.join("sheet.png"), png()?)?;
    let folder = Folder::new(&project.0)?;
    let error = load(&mut Snapshot::new(&folder)?)
        .err()
        .ok_or("accepted duplicate paths")?;
    assert_eq!(error.code, "asset.duplicate_path");
    assert!(error.message.contains("Sheet.png"));
    assert!(error.message.contains("sheet.png"));
    Ok(())
}

#[test]
fn errors_follow_paths_across_item_kinds_and_keep_their_location() -> Checked {
    let project = Project::new("order")?;
    let folder = Folder::new(&project.0)?;
    let manifest = project.0.join("assets.json");
    fs::write(
        &manifest,
        r#"{"schema_version":1,"images":{"a":"z.png"},"clips":{"z":"a.wav"}}"#,
    )?;
    let error = load(&mut Snapshot::new(&folder)?)
        .err()
        .ok_or("accepted missing files")?;
    assert_eq!(error.file.as_deref(), Some("assets.json"));
    assert!(error.message.contains("assets.json -> a.wav"));
    assert!(error.message.contains("clip \"z\""));
    fs::write(project.0.join("a.wav"), b"bad")?;
    let error = load(&mut Snapshot::new(&folder)?)
        .err()
        .ok_or("accepted invalid WAV")?;
    assert_eq!(error.file.as_deref(), Some("a.wav"));
    assert_eq!(error.code, "asset.invalid_data");
    assert!(error.message.contains("assets.json -> a.wav"));
    fs::write(&manifest, b"{\n bad")?;
    let error = load(&mut Snapshot::new(&folder)?)
        .err()
        .ok_or("accepted malformed manifest")?;
    assert_eq!(error.line, Some(2));
    assert_eq!(error.file.as_deref(), Some("assets.json"));
    fs::write(
        &manifest,
        r#"{"schema_version":1,"fonts":{"small":{"image":"absent","cell_width":1,"cell_height":1,"columns":10}}}"#,
    )?;
    let error = load(&mut Snapshot::new(&folder)?)
        .err()
        .ok_or("accepted unknown image")?;
    assert_eq!(error.code, "asset.missing_reference");
    assert_eq!(error.file.as_deref(), Some("assets.json"));
    Ok(())
}

#[derive(Default)]
struct Changing {
    reads: RefCell<Vec<String>>,
    change_on: Option<&'static str>,
    changed: Cell<bool>,
    added: Cell<Option<&'static str>>,
    length: Cell<Option<u64>>,
    stamp_error: Cell<Option<&'static str>>,
    queried: RefCell<Vec<String>>,
}

impl Source for Changing {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        self.reads.borrow_mut().push(path.as_str().into());
        if self.change_on == Some(path.as_str()) {
            self.changed.set(true);
        }
        Ok(vec![42])
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        self.queried.borrow_mut().push(path.as_str().into());
        if let Some(code) = self.stamp_error.get() {
            return Err(AssetError {
                code,
                message: "Cannot read metadata".into(),
                hint: "Check permissions".into(),
                file: Some(path.as_str().into()),
                line: None,
            });
        }
        if path.as_str() == "assets.json" && self.added.get() != Some("assets.json") {
            return Ok(None);
        }
        let edited = path.as_str() == "a" && self.changed.get();
        Ok(Some(Stamp {
            length: self.length.get().map_or(1, |n| n),
            modified: UNIX_EPOCH + Duration::from_secs(u64::from(edited)),
        }))
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        self.queried.borrow_mut().push(directory.as_str().into());
        match self.added.get() {
            Some(name) if name.starts_with(directory.as_str()) => {
                Ok(vec![ProjectPath::parse(name)?])
            }
            _ => Ok(vec![]),
        }
    }
}

#[test]
fn a_file_that_changes_while_read_is_refused() -> Checked {
    let source = Changing {
        change_on: Some("a"),
        ..Changing::default()
    };
    let mut snapshot = Snapshot::new(&source)?;
    assert_eq!(
        snapshot.read(&ProjectPath::parse("a")?).map_err(|e| e.code),
        Err("asset.unstable")
    );
    Ok(())
}

#[test]
fn reading_b_changes_a_and_the_revision_is_refused() -> Checked {
    let source = Changing {
        change_on: Some("b"),
        ..Changing::default()
    };
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    snapshot.read(&ProjectPath::parse("a")?)?;
    snapshot.read(&ProjectPath::parse("b")?)?;
    source.queried.borrow_mut().clear();
    let error = snapshot
        .seal(items)
        .err()
        .ok_or("sealed a mix of revisions")?;
    assert_eq!(error.code, "asset.unstable");
    assert_eq!(error.file.as_deref(), Some("a"));
    let mut queried = source.queried.take();
    queried.sort();
    assert_eq!(queried, ["a", "assets.json", "b", "prefabs", "scenes"]);
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn a_missing_file_that_appears_is_unstable() -> Checked {
    let source = Changing::default();
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    let path = ProjectPath::parse("assets.json")?;
    assert_eq!(snapshot.asked().get(&path), Some(&None));
    source.added.set(Some("assets.json"));
    assert_eq!(
        snapshot.read(&path).map_err(|e| e.code),
        Err("asset.missing_file")
    );
    assert_eq!(
        snapshot.seal(items).err().map(|e| e.code),
        Some("asset.unstable")
    );
    Ok(())
}

#[test]
fn a_scene_added_while_loading_is_unstable() -> Checked {
    for name in ["scenes/level.scene.json", "prefabs/player.prefab.json"] {
        let source = Changing::default();
        let mut snapshot = Snapshot::new(&source)?;
        let items = load(&mut snapshot)?;
        source.added.set(Some(name));
        assert_eq!(
            snapshot.seal(items).err().map(|e| e.code),
            Some("asset.unstable")
        );
    }
    Ok(())
}

#[test]
fn repeated_reads_share_the_bytes_and_folder_lists_are_fixed() -> Checked {
    let source = Changing::default();
    source.added.set(Some("scenes/level.scene.json"));
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    let path = ProjectPath::parse("scenes/level.scene.json")?;
    let scenes = ProjectPath::parse("scenes")?;
    let first = snapshot.read(&path)?;
    let second = snapshot.read(&path)?;
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(&*first, &[42]);
    assert_eq!(source.reads.borrow().as_slice(), [path.as_str()]);
    source.added.set(None);
    assert_eq!(snapshot.list(&scenes)?, [path]);
    assert_eq!(
        snapshot.seal(items).err().map(|e| e.code),
        Some("asset.unstable")
    );
    Ok(())
}

#[test]
fn a_length_change_without_a_time_change_is_unstable() -> Checked {
    let source = Changing::default();
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    snapshot.read(&ProjectPath::parse("a")?)?;
    source.length.set(Some(2));
    assert_eq!(
        snapshot.seal(items).err().map(|e| e.code),
        Some("asset.unstable")
    );
    let mut snapshot = Snapshot::new(&source)?;
    assert_eq!(
        snapshot.read(&ProjectPath::parse("a")?).map_err(|e| e.code),
        Err("asset.unstable")
    );
    source.length.set(Some(268_435_457));
    assert_eq!(
        snapshot.read(&ProjectPath::parse("b")?).map_err(|e| e.code),
        Err("asset.invalid_data")
    );
    Ok(())
}

#[test]
fn a_case_only_rename_during_loading_is_unstable() -> Checked {
    let project = Project::new("rename")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let file = ProjectPath::parse("models/crate.bin")?;
    snapshot.read(&file)?;
    fs::rename(
        project.0.join(file.as_str()),
        project.0.join("models/Crate.bin"),
    )?;
    let error = snapshot
        .seal(eng_assets::Items::default())
        .err()
        .ok_or("accepted a rename")?;
    assert_eq!(error.code, "asset.unstable");
    assert_eq!(error.file.as_deref(), Some(file.as_str()));
    Ok(())
}

#[test]
fn a_broken_external_texture_names_the_texture_and_its_chain() -> Checked {
    let project = Project::new("broken")?;
    fs::write(project.0.join("models/crate.png"), b"bad")?;
    let folder = Folder::new(&project.0)?;
    let error = load(&mut Snapshot::new(&folder)?)
        .err()
        .ok_or("accepted a damaged texture")?;
    assert_eq!(error.code, "asset.invalid_data");
    assert_eq!(error.file.as_deref(), Some("models/crate.png"));
    assert!(
        error
            .message
            .contains("assets.json -> models/crate.gltf -> models/crate.png")
    );
    Ok(())
}

#[test]
fn game_and_scene_files_share_the_same_snapshot_as_the_assets() -> Checked {
    let project = Project::new("scene")?;
    fs::remove_file(project.0.join("assets.json"))?;
    fs::write(project.0.join("game.toml"), "game")?;
    fs::create_dir(project.0.join("scenes"))?;
    fs::write(project.0.join("scenes/one.scene.json"), "{}")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let game = ProjectPath::parse("game.toml")?;
    let bytes = snapshot.read(&game)?;
    let items = load(&mut snapshot)?;
    let scenes = ProjectPath::parse("scenes")?;
    let scene = snapshot.list(&scenes)?[0].clone();
    snapshot.read(&scene)?;
    let revision = snapshot.seal(items)?;
    assert_eq!(revision.asked()[&ProjectPath::parse("assets.json")?], None);
    assert!(Arc::ptr_eq(&bytes, &revision.files()[&game]));
    assert_eq!(&*revision.files()[&scene], b"{}");
    assert_eq!(revision.files().len(), 2);
    Ok(())
}

#[test]
fn a_metadata_error_is_not_an_absent_file() -> Checked {
    let source = Changing::default();
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    source.stamp_error.set(Some("io.failed"));
    assert_eq!(
        snapshot.seal(items).err().map(|e| e.code),
        Some("io.failed")
    );
    Ok(())
}

#[test]
fn one_misspelled_reference_is_missing_but_two_listed_paths_collide() -> Checked {
    let project = Project::new("listed-case")?;
    let directory = project.0.join("prefabs");
    fs::create_dir(&directory)?;
    fs::write(directory.join("tile.png"), png()?)?;
    fs::write(
        project.0.join("assets.json"),
        r#"{"schema_version":1,"images":{"tile":"prefabs/TILE.png"}}"#,
    )?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let error = load(&mut snapshot)
        .err()
        .ok_or("accepted a misspelled image")?;
    assert_eq!(error.code, "asset.missing_file");
    assert!(error.hint.contains("tile.png"));
    fs::write(directory.join("TILE.png"), png()?)?;
    if fs::read_dir(directory)?.count() == 2 {
        assert_eq!(
            Snapshot::new(&folder).err().map(|error| error.code),
            Some("asset.duplicate_path")
        );
    }
    Ok(())
}
