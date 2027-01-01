use std::sync::Arc;

use eng_assets::{AssetError, Image, Mesh, ProjectPath};
use serde_json::{Value, json};

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;
type Model = (Mesh, Option<Image>);

fn paint() -> Checked<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&[1, 2, 3])?;
    Ok(bytes)
}

fn model() -> Checked<(Value, Vec<u8>)> {
    let mut bin: Vec<u8> = [
        0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1., 0., 0., 1.,
        0., 0., 1.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect();
    bin.extend([0, 0, 1, 0, 2, 0, 0, 0]);
    let png = paint()?;
    let doc = json!({
        "asset":{"version":"2.0"},
        "scene":0,
        "scenes":[{"nodes":[0]}],
        "nodes":[{"children":[1],"translation":[1,2,3]},{"mesh":0,"rotation":[0,0,0,1],"scale":[1,1,1]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":3,"material":0,"mode":4}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,1],"baseColorTexture":{"index":0,"texCoord":0}}}],
        "textures":[{"source":0}],
        "images":[{"bufferView":3,"mimeType":"image/png"}],
        "buffers":[{"byteLength":bin.len()+png.len()}],
        "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":72,"byteStride":24},
            {"buffer":0,"byteOffset":72,"byteLength":24},
            {"buffer":0,"byteOffset":96,"byteLength":6},
            {"buffer":0,"byteOffset":bin.len(),"byteLength":png.len()}
        ],
        "accessors":[
            {"bufferView":0,"byteOffset":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"},
            {"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}
        ]
    });
    bin.extend(png);
    Ok((doc, bin))
}

fn glb(doc: &[u8], bin: &[u8]) -> Vec<u8> {
    let mut json = doc.to_vec();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut data = bin.to_vec();
    data.resize(data.len().next_multiple_of(4), 0);
    let mut out = b"glTF\x02\0\0\0".to_vec();
    out.extend((28 + json.len() as u32 + data.len() as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(data);
    out
}

fn absent(path: &ProjectPath) -> AssetError {
    AssetError {
        code: "asset.missing_file",
        message: "Nothing is beside this model.".into(),
        hint: "Embed the file.".into(),
        file: Some(path.as_str().into()),
        line: None,
    }
}

fn decode(bytes: &[u8]) -> Result<Model, AssetError> {
    Mesh::from_gltf(
        "crate",
        &ProjectPath::parse("models/crate.glb")?,
        bytes,
        |path| Err(absent(path)),
    )
}

fn beside(doc: &str, bin: &[u8]) -> Result<Model, AssetError> {
    Mesh::from_gltf(
        "crate",
        &ProjectPath::parse("models/crate.gltf")?,
        doc.as_bytes(),
        |path| match path.as_str() {
            "models/crate.bin" => Ok(bin.into()),
            _ => Err(absent(path)),
        },
    )
}

fn survives(result: Result<Model, AssetError>, what: &str) -> Option<Model> {
    match result {
        Ok(model) => {
            let (mesh, image) = &model;
            assert_eq!(mesh.indices.len() % 3, 0, "{what}");
            assert!(
                mesh.indices
                    .iter()
                    .all(|index| (*index as usize) < mesh.vertices.len()),
                "{what}"
            );
            assert!(
                mesh.vertices.iter().all(|vertex| vertex
                    .position
                    .iter()
                    .chain(&vertex.normal)
                    .chain(&vertex.uv)
                    .all(|number| number.is_finite())),
                "{what}"
            );
            assert_eq!(mesh.image.is_some(), image.is_some(), "{what}");
            Some(model)
        }
        Err(error) => {
            assert!(
                matches!(
                    error.code,
                    "asset.invalid_data"
                        | "asset.unsupported_format"
                        | "asset.missing_file"
                        | "asset.invalid_path"
                ),
                "{what}: {error:?}"
            );
            assert!(error.file.is_some(), "{what}: {error:?}");
            None
        }
    }
}

#[test]
fn every_unfinished_glb_is_refused() -> Checked {
    let (doc, bin) = model()?;
    let whole = glb(doc.to_string().as_bytes(), &bin);
    let (mesh, image) = decode(&whole)?;
    assert_eq!(
        (mesh.indices.as_slice(), image.is_some()),
        ([0, 1, 2].as_slice(), true)
    );
    for end in 0..whole.len() {
        assert_eq!(
            survives(decode(&whole[..end]), "a prefix"),
            None,
            "{end} bytes"
        );
    }
    Ok(())
}

#[test]
fn every_unfinished_gltf_and_buffer_is_refused() -> Checked {
    let (mut doc, bin) = model()?;
    doc["buffers"][0]["uri"] = json!("crate.bin");
    let text = doc.to_string();
    beside(&text, &bin)?;
    for end in 0..text.len() {
        assert_eq!(
            survives(beside(&text[..end], &bin), "a prefix"),
            None,
            "{end} bytes of JSON"
        );
    }
    for end in 0..bin.len() {
        assert_eq!(
            survives(beside(&text, &bin[..end]), "a prefix"),
            None,
            "{end} bytes of buffer"
        );
    }
    Ok(())
}

#[test]
fn no_damaged_byte_of_a_glb_crashes_the_loader() -> Checked {
    let (doc, bin) = model()?;
    let whole = glb(doc.to_string().as_bytes(), &bin);
    for at in 0..whole.len() {
        for value in [
            0x00, 0x01, b'0', b'9', b'"', b'-', 0x7F, 0x80, 0xFF, !whole[at],
        ] {
            let mut bytes = whole.clone();
            bytes[at] = value;
            survives(decode(&bytes), &format!("byte {at} = {value:#x}"));
        }
    }
    Ok(())
}

fn places(value: &Value, at: &str, found: &mut Vec<String>) {
    found.push(at.to_owned());
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                places(field, &format!("{at}/{name}"), found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                places(item, &format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

#[test]
fn no_hostile_value_in_any_gltf_field_crashes_the_loader() -> Checked {
    let (doc, bin) = model()?;
    let mut found = Vec::new();
    places(&doc, "", &mut found);
    let hostile = [
        "null",
        "true",
        "0",
        "1",
        "2",
        "3",
        "4",
        "5",
        "7",
        "255",
        "256",
        "65535",
        "2147483647",
        "4294967295",
        "4294967296",
        "9007199254740993",
        "18446744073709551615",
        "18446744073709551616",
        "-1",
        "-2147483649",
        "0.5",
        "1e38",
        "1e39",
        "1e400",
        "-1e38",
        "1e-45",
        "\"\"",
        "\"2.0\"",
        "\"../x\"",
        "\"image/png\"",
        "[]",
        "[0]",
        "[0,0]",
        "[0,1]",
        "[1]",
        "[4294967295]",
        "[[]]",
        "{}",
        "{\"index\":0}",
        "[{}]",
        "[{},{}]",
    ];
    for place in &found {
        for text in hostile {
            let mut damaged = doc.clone();
            let marker = "the hostile value";
            if let Some(target) = damaged.pointer_mut(place) {
                *target = json!(marker);
            }
            let json = damaged.to_string().replace(&format!("\"{marker}\""), text);
            survives(
                decode(&glb(json.as_bytes(), &bin)),
                &format!("{place} = {text}"),
            );
        }
    }
    Ok(())
}

#[test]
fn no_missing_or_repeated_gltf_field_crashes_the_loader() -> Checked {
    let (doc, bin) = model()?;
    let mut found = Vec::new();
    places(&doc, "", &mut found);
    for place in found.iter().filter(|place| !place.is_empty()) {
        let Some((parent, name)) = place.rsplit_once('/') else {
            continue;
        };
        let mut without = doc.clone();
        let mut twice = doc.clone();
        match without.pointer_mut(parent) {
            Some(Value::Object(fields)) => {
                fields.remove(name);
            }
            Some(Value::Array(items)) => {
                items.remove(name.parse()?);
            }
            _ => {}
        }
        if let Some(Value::Array(items)) = twice.pointer_mut(parent) {
            let item = items[name.parse::<usize>()?].clone();
            items.push(item);
        }
        for (damaged, how) in [(without, "without"), (twice, "twice")] {
            survives(
                decode(&glb(damaged.to_string().as_bytes(), &bin)),
                &format!("{how} {place}"),
            );
        }
    }
    Ok(())
}

#[test]
fn nesting_without_end_is_refused_without_a_crash() -> Checked {
    let (doc, bin) = model()?;
    let text = doc.to_string();
    for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
        for name in ["extras", "extensions", "scenes"] {
            let deep = format!(
                "{{\"{name}\":{}0{},{}",
                open.repeat(200_000),
                close.repeat(200_000),
                &text[1..]
            );
            assert_eq!(
                survives(decode(&glb(deep.as_bytes(), &bin)), "nesting"),
                None
            );
        }
    }
    Ok(())
}

#[test]
fn a_very_long_chain_of_nodes_is_flattened_without_a_crash() -> Checked {
    let (mut doc, bin) = model()?;
    let length = 100_000;
    let mut nodes: Vec<_> = (1..length)
        .map(|child| json!({"children":[child]}))
        .collect();
    nodes.push(json!({"mesh":0}));
    doc["nodes"] = json!(nodes);
    let (mesh, _) = decode(&glb(doc.to_string().as_bytes(), &bin))?;
    assert_eq!(mesh.vertices.len(), 3);
    nodes.pop();
    nodes.push(json!({"mesh":0,"children":[0]}));
    doc["nodes"] = json!(nodes);
    assert_eq!(
        decode(&glb(doc.to_string().as_bytes(), &bin)).map_err(|error| error.code),
        Err("asset.invalid_data")
    );
    Ok(())
}

#[test]
fn a_node_with_two_parents_is_refused() -> Checked {
    let (mut doc, bin) = model()?;
    doc["scenes"] = json!([{"nodes":[0,2]}]);
    doc["nodes"] = json!([{"children":[1]},{"mesh":0},{"children":[1]}]);
    assert_eq!(
        decode(&glb(doc.to_string().as_bytes(), &bin)).map_err(|error| error.code),
        Err("asset.invalid_data")
    );
    Ok(())
}

#[test]
fn a_model_never_reads_outside_its_own_folder() -> Checked {
    let (doc, _) = model()?;
    for uri in [
        "../art/hero.png",
        "a/../../b.bin",
        "/etc/passwd",
        "//host/share.bin",
        "..\\secret.bin",
        "C:/secret.bin",
        "file:///etc/passwd",
        "https://example.com/a.bin",
        "%2e%2e/secret.bin",
        "./crate.bin",
        "a//b.bin",
        "",
        ".",
        "..",
        "crate.bin\0",
        "crate.bin/",
    ] {
        for field in ["buffers", "images"] {
            let mut hostile = doc.clone();
            hostile[field][0] = json!({"byteLength":hostile[field][0]["byteLength"],"uri":uri});
            let mut asked = Vec::new();
            let refused = Mesh::from_gltf(
                "crate",
                &ProjectPath::parse("models/crate.gltf")?,
                hostile.to_string().as_bytes(),
                |path| -> Result<Arc<[u8]>, AssetError> {
                    asked.push(path.as_str().to_owned());
                    Err(absent(path))
                },
            )
            .err()
            .ok_or_else(|| format!("accepted {uri:?}"))?;
            assert_eq!(refused.code, "asset.invalid_path", "{field} {uri:?}");
            assert_eq!(
                refused.file.as_deref(),
                Some("models/crate.gltf"),
                "{uri:?}"
            );
            assert!(asked.is_empty(), "{field} {uri:?} asked for {asked:?}");
        }
    }
    Ok(())
}
