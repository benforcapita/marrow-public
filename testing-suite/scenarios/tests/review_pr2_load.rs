use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use eng_assets::{
    AssetError, Clip, Folder, Font, Image, Library, Map, Mesh, ProjectPath, Snapshot, Source,
    Sprite, Stamp, Vertex, load,
};
use eng_control::capture::Picture;
use eng_control::png;
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-pr2-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("models"))?;
        Ok(Self(root))
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> Test {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
        Ok(())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn triangle_doc() -> Value {
    json!({
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":72,"uri":"shape.bin"}],
        "bufferViews":[{"buffer":0,"byteLength":72,"byteStride":24}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"}
        ],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],
        "nodes":[{"mesh":0}],
        "scenes":[{"nodes":[0]}]
    })
}

fn vertices() -> Vec<u8> {
    [
        0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect()
}

fn decode(doc: &Value, bin: &[u8]) -> Result<(Mesh, Option<Image>), AssetError> {
    Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("models/shape.gltf")?,
        doc.to_string().as_bytes(),
        |path| {
            if path.as_str() == "models/shape.bin" {
                Ok(bin.into())
            } else {
                Err(AssetError {
                    code: "asset.missing_file",
                    message: format!("missing {}", path.as_str()),
                    hint: "add the file".into(),
                    file: Some(path.as_str().into()),
                    line: None,
                })
            }
        },
    )
}

fn glb(mut doc: Value, bin: &[u8]) -> Vec<u8> {
    doc["buffers"][0] = json!({"byteLength": bin.len()});
    let mut json = doc.to_string().into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bin_padded = bin.to_vec();
    while !bin_padded.len().is_multiple_of(4) {
        bin_padded.push(0);
    }
    let total = 12 + 8 + json.len() + 8 + bin_padded.len();
    let mut out = Vec::new();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin_padded.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin_padded);
    out
}

fn expected_mesh() -> Mesh {
    Mesh {
        image: None,
        vertices: [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .map(|position| Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.; 2],
                color: 0xffff_ffff,
            })
            .to_vec(),
        indices: vec![0, 1, 2],
    }
}

fn refused_model(doc: &Value, bin: &[u8], code: &str) -> Test {
    let error = decode(doc, bin).err().ok_or("accepted a bad mesh")?;
    assert_eq!(error.code, code, "{}", error.message);
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn pr2_gltf_and_glb_give_the_mesh_of_code() -> Test {
    let bin = vertices();
    assert_eq!(decode(&triangle_doc(), &bin)?, (expected_mesh(), None));
    let packed = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("shape.glb")?,
        &glb(triangle_doc(), &bin),
        |_| {
            Err(AssetError {
                code: "asset.missing_file",
                message: "embedded".into(),
                hint: "embed".into(),
                file: None,
                line: None,
            })
        },
    )?;
    assert_eq!(packed, (expected_mesh(), None));
    let mut library = Library::new();
    library.mesh("shape", expected_mesh());
    assert_eq!(library.finish()?.mesh("shape"), Some(&expected_mesh()));
    Ok(())
}

#[test]
fn pr2_a_moved_node_moves_its_vertices() -> Test {
    let mut doc = triangle_doc();
    doc["nodes"][0]["translation"] = json!([2, 0, 0]);
    let (mesh, _) = decode(&doc, &vertices())?;
    assert_eq!(mesh.vertices[0].position, [2.0, 0.0, 0.0]);
    Ok(())
}

#[test]
fn pr2_a_scaled_node_keeps_normals_of_length_1() -> Test {
    let mut doc = triangle_doc();
    doc["nodes"][0]["scale"] = json!([2, 3, 4]);
    let mut bin = vertices();
    for (i, component) in [0.6_f32, 0., 0.8].into_iter().enumerate() {
        bin[12 + i * 4..16 + i * 4].copy_from_slice(&component.to_le_bytes());
    }
    let (mesh, _) = decode(&doc, &bin)?;
    let [x, y, z] = mesh.vertices[0].normal;
    assert!((x * x + y * y + z * z - 1.).abs() < 1e-6);
    assert!((x - 0.8320503).abs() < 1e-6);
    assert!((z - 0.5547002).abs() < 1e-6);
    Ok(())
}

#[test]
fn pr2_unsupported_gltf_features_are_refused() -> Test {
    let mut skin = triangle_doc();
    skin["skins"] = json!([{"joints":[0]}]);
    skin["nodes"][0]["skin"] = json!(0);
    refused_model(&skin, &vertices(), "asset.unsupported_format")?;

    let mut morph = triangle_doc();
    morph["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":0}]);
    refused_model(&morph, &vertices(), "asset.unsupported_format")?;

    let mut sparse = triangle_doc();
    sparse["accessors"][0]["sparse"] = json!({"count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":0}});
    refused_model(&sparse, &vertices(), "asset.unsupported_format")?;

    let mut data = triangle_doc();
    data["buffers"][0]["uri"] = json!("data:application/octet-stream;base64,AAAA");
    refused_model(&data, &vertices(), "asset.unsupported_format")?;

    let mut two = triangle_doc();
    two["images"] = json!([{"uri":"a.png"},{"uri":"b.png"}]);
    two["textures"] = json!([{"source":0},{"source":1}]);
    two["materials"] = json!([
        {"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}},
        {"pbrMetallicRoughness":{"baseColorTexture":{"index":1}}}
    ]);
    two["meshes"][0]["primitives"] = json!([
        {"attributes":{"POSITION":0,"NORMAL":1},"material":0},
        {"attributes":{"POSITION":0,"NORMAL":1},"material":1}
    ]);
    refused_model(&two, &vertices(), "asset.unsupported_format")?;
    Ok(())
}

#[test]
fn pr2_hostile_gltf_is_refused_without_a_crash() -> Test {
    let mut past = triangle_doc();
    past["accessors"][0]["count"] = json!(30);
    refused_model(&past, &vertices(), "asset.invalid_data")?;

    refused_model(&triangle_doc(), &vertices()[..20], "asset.invalid_data")?;

    let mut overflow = triangle_doc();
    overflow["accessors"][0]["count"] = json!(u32::MAX);
    refused_model(&overflow, &vertices(), "asset.invalid_data")?;

    let mut cycle = triangle_doc();
    cycle["nodes"] = json!([{"mesh":0,"children":[0]}]);
    refused_model(&cycle, &vertices(), "asset.invalid_data")?;

    let mut many = triangle_doc();
    let mut bin = vertices();
    bin.extend([0, 1, 2].into_iter().cycle().take(3000));
    many["buffers"][0]["byteLength"] = json!(bin.len());
    many["bufferViews"]
        .as_array_mut()
        .ok_or("views")?
        .push(json!({"buffer":0,"byteOffset":72,"byteLength":3000}));
    many["accessors"]
        .as_array_mut()
        .ok_or("accessors")?
        .push(json!({"bufferView":1,"componentType":5121,"type":"SCALAR","count":3000}));
    many["meshes"][0]["primitives"][0]["indices"] = json!(2);
    many["nodes"] = json!(vec![json!({"mesh":0}); 1001]);
    many["scenes"][0]["nodes"] = json!((0..1001).collect::<Vec<_>>());
    refused_model(&many, &bin, "asset.invalid_data")?;

    let truncated = glb(triangle_doc(), &vertices());
    let error = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("shape.glb")?,
        &truncated[..truncated.len() / 2],
        |_| Ok([].into()),
    )
    .err()
    .ok_or("accepted a truncated GLB")?;
    assert_eq!(error.code, "asset.invalid_data");
    Ok(())
}

fn gray_png() -> Vec<u8> {
    png::encode(&Picture {
        width: 10,
        height: 10,
        rgba: vec![255; 400],
    })
}

fn write_complete(project: &Project) -> Test {
    project.write("models/crate.bin", vertices())?;
    project.write("models/crate.png", gray_png())?;
    project.write("models/crate.gltf", {
        let mut doc = triangle_doc();
        doc["buffers"][0]["uri"] = json!("crate.bin");
        doc["images"] = json!([{"uri":"crate.png"}]);
        doc["textures"] = json!([{"source":0}]);
        doc["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}]);
        doc["meshes"][0]["primitives"][0]["material"] = json!(0);
        doc["accessors"] = json!([
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC2"}
        ]);
        doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(2);
        doc.to_string()
    })?;
    project.write(
        "jump.wav",
        b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0",
    )?;
    project.write(
        "assets.json",
        json!({
            "schema_version":1,
            "images":{"sheet":"models/crate.png"},
            "sprites":{"run":{"image":"sheet","x":1,"y":2,"width":3,"height":4,"frames":2,"pivot_x":1,"pivot_y":3,"units_per_pixel":0.5}},
            "maps":{"level":{"image":"sheet","tile":2,"columns":2,"rows":1,"cells":[1,2],"units_per_pixel":1}},
            "fonts":{"small":{"image":"sheet","cell_width":1,"cell_height":1,"columns":10}},
            "meshes":{"crate":"models/crate.gltf"},
            "clips":{"jump":"jump.wav"}
        })
        .to_string(),
    )?;
    Ok(())
}

#[test]
fn pr2_folder_gives_what_code_builds() -> Test {
    let project = Project::new("all")?;
    write_complete(&project)?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    let revision = snapshot.seal(items)?;
    let items = revision.items();
    let image = Image {
        width: 10,
        height: 10,
        rgba: vec![255; 400],
    };
    let mut library = Library::new();
    library
        .image("sheet", image.clone())
        .image("crate#texture", image.clone())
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
                        color: 0xffff_ffff,
                    })
                    .to_vec(),
            },
        )
        .clip(
            "jump",
            Clip {
                rate: 8_000,
                channels: 1,
                samples: vec![5],
            },
        );
    let built = library.finish()?;
    assert_eq!(items.image("sheet"), built.image("sheet"));
    assert_eq!(items.image("crate#texture"), built.image("crate#texture"));
    assert_eq!(items.sprite("run"), built.sprite("run"));
    assert_eq!(items.map("level"), built.map("level"));
    assert_eq!(items.font("small"), built.font("small"));
    assert_eq!(items.mesh("crate"), built.mesh("crate"));
    assert_eq!(items.clip("jump"), built.clip("jump"));
    Ok(())
}

#[test]
fn pr2_missing_texture_names_its_chain() -> Test {
    let project = Project::new("missing")?;
    write_complete(&project)?;
    fs::remove_file(project.0.join("models/crate.png"))?;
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
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn pr2_uses_of_an_item_are_listed() -> Test {
    let project = Project::new("uses")?;
    write_complete(&project)?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = load(&mut snapshot)?;
    let revision = snapshot.seal(items)?;
    let sprite = revision
        .dependencies()
        .get("sprite:run")
        .ok_or("missing sprite deps")?;
    assert!(sprite.uses.contains("image:sheet"));
    Ok(())
}

#[test]
fn pr2_paths_that_differ_in_case_are_refused() -> Test {
    let project = Project::new("dup")?;
    project.write("art/hero.png", gray_png())?;
    project.write("art/Hero.png", gray_png())?;
    project.write(
        "assets.json",
        r#"{"schema_version":1,"images":{"one":"art/hero.png","two":"art/Hero.png"}}"#,
    )?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let error = load(&mut snapshot)
        .err()
        .ok_or("accepted case-colliding paths")?;
    assert_eq!(error.code, "asset.duplicate_path");
    Ok(())
}

struct Changing {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    rewrite_on: String,
    target: String,
}

impl Source for Changing {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        let mut files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        let bytes = files
            .get(path.as_str())
            .cloned()
            .ok_or_else(|| AssetError {
                code: "asset.missing_file",
                message: "missing".into(),
                hint: "add".into(),
                file: Some(path.as_str().into()),
                line: None,
            })?;
        if path.as_str() == self.rewrite_on {
            files.insert(self.target.clone(), b"changed".to_vec());
        }
        Ok(bytes)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        let files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        Ok(files.get(path.as_str()).map(|bytes| Stamp {
            length: bytes.len() as u64,
            modified: UNIX_EPOCH,
        }))
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        let prefix = format!("{}/", directory.as_str());
        files
            .keys()
            .filter(|name| name.starts_with(&prefix) && !name[prefix.len()..].contains('/'))
            .map(|name| ProjectPath::parse(name))
            .collect()
    }
}

#[test]
fn pr2_file_that_changes_while_another_is_read_is_unstable() -> Test {
    let png = gray_png();
    let source = Changing {
        files: Mutex::new(BTreeMap::from([
            (
                "assets.json".into(),
                br#"{"schema_version":1,"images":{"a":"a.png","b":"b.png"}}"#.to_vec(),
            ),
            ("a.png".into(), png.clone()),
            ("b.png".into(), png),
        ])),
        rewrite_on: "b.png".into(),
        target: "a.png".into(),
    };
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    let error = snapshot
        .seal(items)
        .err()
        .ok_or("sealed a revision that mixed files")?;
    assert_eq!(error.code, "asset.unstable");
    Ok(())
}

struct Appearing {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Source for Appearing {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        let files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        files.get(path.as_str()).cloned().ok_or_else(|| AssetError {
            code: "asset.missing_file",
            message: "missing".into(),
            hint: "add".into(),
            file: Some(path.as_str().into()),
            line: None,
        })
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        let files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        Ok(files.get(path.as_str()).map(|bytes| Stamp {
            length: bytes.len() as u64,
            modified: UNIX_EPOCH,
        }))
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        let prefix = format!("{}/", directory.as_str());
        files
            .keys()
            .filter(|name| name.starts_with(&prefix) && !name[prefix.len()..].contains('/'))
            .map(|name| ProjectPath::parse(name))
            .collect()
    }
}

#[test]
fn pr2_missing_file_that_appears_is_unstable() -> Test {
    let source = Appearing {
        files: Mutex::new(BTreeMap::from([(
            "assets.json".into(),
            br#"{"schema_version":1,"images":{"hero":"hero.png"}}"#.to_vec(),
        )])),
    };
    let mut snapshot = Snapshot::new(&source)?;
    let loaded = load(&mut snapshot);
    assert_eq!(
        loaded.as_ref().map_err(|error| error.code),
        Err("asset.missing_file")
    );
    source
        .files
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert("hero.png".into(), gray_png());
    let error = snapshot
        .seal(loaded.unwrap_or_default())
        .err()
        .ok_or("sealed after a missing file appeared")?;
    assert_eq!(error.code, "asset.unstable");
    Ok(())
}

#[test]
fn pr2_scene_added_while_loading_is_unstable() -> Test {
    let source = Appearing {
        files: Mutex::new(BTreeMap::from([(
            "assets.json".into(),
            br#"{"schema_version":1}"#.to_vec(),
        )])),
    };
    let mut snapshot = Snapshot::new(&source)?;
    let items = load(&mut snapshot)?;
    source
        .files
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(
            "scenes/late.scene.json".into(),
            br#"{"schema_version":1}"#.to_vec(),
        );
    let error = snapshot
        .seal(items)
        .err()
        .ok_or("sealed after a scene appeared")?;
    assert_eq!(error.code, "asset.unstable");
    Ok(())
}

#[test]
fn pr2_zero_length_and_truncated_gltf_are_refused() -> Test {
    refused_model(&json!({}), &[], "asset.invalid_data")?;
    let error = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("models/shape.gltf")?,
        b"",
        |_| Ok([].into()),
    )
    .err()
    .ok_or("accepted empty glTF")?;
    assert_eq!(error.code, "asset.invalid_data");
    let truncated = triangle_doc().to_string();
    let error = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("models/shape.gltf")?,
        &truncated.as_bytes()[..truncated.len() / 2],
        |_| Ok(vertices().into()),
    )
    .err()
    .ok_or("accepted truncated glTF")?;
    assert_eq!(error.code, "asset.invalid_data");
    Ok(())
}
