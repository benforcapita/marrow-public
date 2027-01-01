use eng_assets::{AssetError, Image, Mesh, ProjectPath};
use serde_json::{Value, json};

type Checked = Result<(), Box<dyn std::error::Error>>;

fn triangle() -> Value {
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
            assert_eq!(path.as_str(), "models/shape.bin");
            Ok(bin.into())
        },
    )
}

#[test]
fn a_moved_node_moves_its_vertices() -> Checked {
    let mut doc = triangle();
    doc["nodes"][0]["translation"] = json!([2, 0, 0]);
    let (mesh, _) = decode(&doc, &vertices())?;
    assert_eq!(mesh.vertices[0].position, [2.0, 0.0, 0.0]);
    Ok(())
}

fn glb(mut doc: Value, bin: &[u8]) -> Result<Vec<u8>, gltf::Error> {
    doc["buffers"][0] = json!({"byteLength":bin.len()});
    gltf::Glb {
        header: gltf::binary::Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: doc.to_string().into_bytes().into(),
        bin: Some(bin.into()),
    }
    .to_vec()
}

fn binary(bytes: &[u8]) -> Result<(Mesh, Option<Image>), AssetError> {
    Mesh::from_gltf("shape", &ProjectPath::parse("shape.glb")?, bytes, |path| {
        Err(AssetError {
            code: "asset.missing_file",
            file: Some(path.as_str().into()),
            line: None,
            message: "Unexpected file".into(),
            hint: "Embed the buffer.".into(),
        })
    })
}

#[test]
fn a_gltf_and_a_glb_give_the_mesh_of_code() -> Checked {
    let bin = vertices();
    let expected = Mesh {
        image: None,
        vertices: [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .map(|position| eng_assets::Vertex {
                position,
                normal: [0., 0., 1.],
                uv: [0.; 2],
                color: 0xffffffff,
            })
            .to_vec(),
        indices: vec![0, 1, 2],
    };
    assert_eq!(decode(&triangle(), &bin)?, (expected.clone(), None));
    assert_eq!(binary(&glb(triangle(), &bin)?)?, (expected, None));
    Ok(())
}

#[test]
fn a_scaled_node_keeps_normals_of_length_1() -> Checked {
    let mut doc = triangle();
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
    assert_eq!(mesh.vertices[1].position, [2., 0., 0.]);
    Ok(())
}

#[test]
fn only_the_default_scene_is_flattened_in_node_order() -> Checked {
    let mut doc = triangle();
    doc["scene"] = json!(1);
    doc["scenes"] = json!([{"nodes":[0]},{"nodes":[1,3]}]);
    doc["nodes"] = json!([
        {"mesh":0,"translation":[99,0,0]},
        {"children":[2,4],"matrix":[0,1,0,0, -1,0,0,0, 0,0,1,0, 1,2,3,1]},
        {"mesh":0,"translation":[4,5,6]},
        {"mesh":0,"scale":[-1,1,1]},
        {"mesh":0,"translation":[1,0,0]}
    ]);
    let (mesh, _) = decode(&doc, &vertices())?;
    assert_eq!(mesh.indices, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(mesh.vertices[0].position, [-4., 6., 9.]);
    assert_eq!(mesh.vertices[1].position, [-4., 7., 9.]);
    assert_eq!(mesh.vertices[3].position, [1., 3., 3.]);
    assert_eq!(mesh.vertices[7].position, [-1., 0., 0.]);
    assert_eq!(mesh.vertices[7].normal, [0., 0., 1.]);
    Ok(())
}

fn indexed(count: usize) -> (Value, Vec<u8>) {
    let mut doc = triangle();
    let mut bin = vertices();
    bin.extend([2, 0, 1].into_iter().cycle().take(count));
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    append(
        &mut doc["bufferViews"],
        json!({"buffer":0,"byteOffset":72,"byteLength":count}),
    );
    append(
        &mut doc["accessors"],
        json!({"bufferView":1,"componentType":5121,"type":"SCALAR","count":count}),
    );
    doc["meshes"][0]["primitives"][0]["indices"] = json!(2);
    (doc, bin)
}

fn textured() -> (Value, Vec<u8>) {
    let (mut doc, mut bin) = indexed(3);
    bin.push(0);
    bin.extend([255, 128, 64, 32, 0, 255, 128, 255, 128, 0, 255, 128]);
    bin.extend(
        [0.25_f32, 0.75, 1., 0., 0., 1.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    append(
        &mut doc["bufferViews"],
        json!({"buffer":0,"byteOffset":76,"byteLength":12}),
    );
    append(
        &mut doc["bufferViews"],
        json!({"buffer":0,"byteOffset":88,"byteLength":24}),
    );
    append(
        &mut doc["accessors"],
        json!({"bufferView":2,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"}),
    );
    append(
        &mut doc["accessors"],
        json!({"bufferView":3,"componentType":5126,"count":3,"type":"VEC2"}),
    );
    let prim = &mut doc["meshes"][0]["primitives"][0];
    prim["attributes"]["COLOR_0"] = json!(3);
    prim["attributes"]["TEXCOORD_1"] = json!(4);
    prim["material"] = json!(0);
    doc["materials"] = json!([{"pbrMetallicRoughness":{
        "baseColorFactor":[0.5,0.25,1.0,0.5],"baseColorTexture":{"index":0,"texCoord":1}
    }}]);
    doc["textures"] = json!([{"source":0}]);
    doc["images"] = json!([{"uri":"paint.png"}]);
    (doc, bin)
}

#[test]
fn external_and_embedded_png_use_the_same_uv_colors_and_indices() -> Checked {
    let (mut doc, mut bin) = textured();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&[1, 2, 3])?;
    let second = doc["meshes"][0]["primitives"][0].clone();
    append(&mut doc["meshes"][0]["primitives"], second);
    let mut files = Vec::new();
    let external = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("models/shape.gltf")?,
        doc.to_string().as_bytes(),
        |path| {
            files.push(path.as_str().to_owned());
            Ok(if path.as_str() == "models/paint.png" {
                png.as_slice()
            } else {
                bin.as_slice()
            }
            .into())
        },
    )?;
    assert_eq!(files, ["models/paint.png", "models/shape.bin"]);
    assert_eq!(external.0.image.as_deref(), Some("shape#texture"));
    assert_eq!(external.0.indices, [2, 0, 1, 5, 3, 4]);
    assert_eq!(external.0.vertices[0].uv, [0.25, 0.75]);
    assert_eq!(external.0.vertices[0].color, 0x80204010);
    assert_eq!(external.0.vertices[1].color, 0x00408080);
    assert_eq!(
        external.1,
        Some(Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255]
        })
    );
    doc["images"][0] = json!({"bufferView":4,"mimeType":"image/png"});
    append(
        &mut doc["bufferViews"],
        json!({"buffer":0,"byteOffset":bin.len(),"byteLength":png.len()}),
    );
    bin.extend(png);
    assert_eq!(binary(&glb(doc, &bin)?)?, external);
    Ok(())
}

fn refused(doc: &Value, bin: &[u8], code: &str) {
    assert_eq!(decode(doc, bin).map_err(|e| e.code), Err(code));
}

fn unsupported(doc: &Value) {
    refused(doc, &vertices(), "asset.unsupported_format");
}

#[test]
fn a_skin_is_refused() {
    let mut doc = triangle();
    doc["skins"] = json!([{"joints":[0]}]);
    unsupported(&doc);
}

#[test]
fn an_animation_is_refused() {
    let mut doc = triangle();
    doc["animations"] = json!([{"channels":[],"samplers":[]}]);
    unsupported(&doc);
}

#[test]
fn a_morph_target_is_refused() {
    let mut doc = triangle();
    doc["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":0}]);
    unsupported(&doc);
}

#[test]
fn a_sparse_accessor_is_refused() {
    let mut doc = triangle();
    doc["accessors"][0]["sparse"] = json!({"count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":0}});
    unsupported(&doc);
}

#[test]
fn a_data_uri_is_refused() {
    let mut doc = triangle();
    doc["buffers"][0]["uri"] = json!("data:application/octet-stream;base64,AAAA");
    unsupported(&doc);
    let (mut doc, bin) = textured();
    doc["images"][0]["uri"] = json!("data:image/png;base64,AAAA");
    refused(&doc, &bin, "asset.unsupported_format");
}

fn assert_unsupported_texture(doc: &Value, bin: &[u8]) -> Checked {
    let mut png = Vec::new();
    png::Encoder::new(&mut png, 1, 1)
        .write_header()?
        .write_image_data(&[255])?;
    let result = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("shape.gltf")?,
        doc.to_string().as_bytes(),
        |path| {
            Ok(if path.as_str() == "paint.png" {
                &png[..]
            } else {
                bin
            }
            .into())
        },
    );
    assert_eq!(
        result.map(|_| ()).map_err(|e| (e.code, e.file)),
        Err(("asset.unsupported_format", Some("shape.gltf".into())))
    );
    Ok(())
}

#[test]
fn a_textured_part_and_a_plain_part_are_refused_in_either_order() -> Checked {
    let (mut doc, bin) = textured();
    let painted = doc["meshes"][0]["primitives"][0].clone();
    let plain = json!({"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_1":4}});
    for parts in [json!([painted, plain]), json!([plain, painted])] {
        doc["meshes"][0]["primitives"] = parts;
        assert_unsupported_texture(&doc, &bin)?;
    }
    Ok(())
}

#[test]
fn a_textured_part_without_its_selected_coordinates_is_refused() -> Checked {
    let (mut doc, bin) = textured();
    for attributes in [
        json!({"POSITION":0,"NORMAL":1}),
        json!({"POSITION":0,"NORMAL":1,"TEXCOORD_0":4}),
    ] {
        doc["meshes"][0]["primitives"][0]["attributes"] = attributes;
        assert_unsupported_texture(&doc, &bin)?;
    }
    Ok(())
}

#[test]
fn two_images_are_refused() {
    let (mut doc, bin) = textured();
    append(&mut doc["images"], json!({"uri":"other.png"}));
    append(&mut doc["textures"], json!({"source":1}));
    append(
        &mut doc["materials"],
        json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":1}}}),
    );
    append(
        &mut doc["meshes"][0]["primitives"],
        json!({"attributes":{"POSITION":0,"NORMAL":1},"material":1}),
    );
    refused(&doc, &bin, "asset.unsupported_format");
}

#[test]
fn unsupported_versions_modes_extensions_and_images_are_refused() {
    for (key, value) in [
        ("asset", json!({"version":"1.0"})),
        ("extensionsRequired", json!(["EXT_custom"])),
        ("images", json!([{"uri":"a.jpg","mimeType":"image/jpeg"}])),
    ] {
        let mut doc = triangle();
        doc[key] = value;
        unsupported(&doc);
    }
    let mut doc = triangle();
    doc["meshes"][0]["primitives"][0]["mode"] = json!(5);
    unsupported(&doc);
    doc["meshes"][0]["primitives"][0] = json!({"attributes":{"POSITION":0}});
    unsupported(&doc);
}

fn invalid(doc: &Value) {
    refused(doc, &vertices(), "asset.invalid_data");
}

#[test]
fn an_accessor_past_its_buffer_is_refused() {
    for (field, value) in [("byteOffset", 16), ("count", 4), ("count", 0)] {
        let mut doc = triangle();
        doc["accessors"][1][field] = json!(value);
        invalid(&doc);
    }
    for (field, value) in [
        ("byteOffset", 4),
        ("byteLength", 73),
        ("byteStride", 8),
        ("byteStride", 13),
    ] {
        let mut doc = triangle();
        doc["bufferViews"][0][field] = json!(value);
        invalid(&doc);
    }
}

#[test]
fn a_truncated_buffer_is_refused() {
    refused(&triangle(), &vertices()[..71], "asset.invalid_data");
    let mut doc = triangle();
    doc["buffers"][0]["byteLength"] = json!(71);
    invalid(&doc);
}

#[test]
fn a_count_that_overflows_is_refused() {
    for field in ["count", "byteOffset"] {
        let mut doc = triangle();
        doc["accessors"][0][field] = json!(u64::MAX);
        invalid(&doc);
    }
    let mut doc = triangle();
    doc["bufferViews"][0]["byteOffset"] = json!(u64::MAX);
    invalid(&doc);
}

#[test]
fn a_node_cycle_is_refused() {
    let mut doc = triangle();
    doc["nodes"][0]["children"] = json!([0]);
    invalid(&doc);
    doc["nodes"] = json!([{"children":[2,1]},{"children":[2]},{"mesh":0}]);
    invalid(&doc);
}

#[test]
fn a_mesh_used_too_often_is_refused() {
    let (mut doc, bin) = indexed(3000);
    doc["nodes"] = json!(vec![json!({"mesh":0}); 1001]);
    doc["scenes"][0]["nodes"] = json!((0..1001).collect::<Vec<_>>());
    refused(&doc, &bin, "asset.invalid_data");
}

#[test]
fn broken_references_and_attribute_layouts_are_refused() {
    for index in [2_u64, 4294967296] {
        let mut doc = triangle();
        doc["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(index);
        invalid(&doc);
    }
    for (field, value) in [
        ("type", json!("VEC2")),
        ("componentType", json!(5123)),
        ("count", json!(2)),
        ("normalized", json!(true)),
    ] {
        let mut doc = triangle();
        doc["accessors"][1][field] = value;
        invalid(&doc);
    }
    let mut doc = triangle();
    doc["scenes"][0]["nodes"] = json!([]);
    invalid(&doc);
    doc["scenes"] = json!([]);
    invalid(&doc);
    let (mut doc, mut bin) = indexed(3);
    bin[72] = 3;
    refused(&doc, &bin, "asset.invalid_data");
    bin[72] = 2;
    for (field, value) in [
        ("type", json!("VEC2")),
        ("componentType", json!(5120)),
        ("count", json!(2)),
        ("normalized", json!(true)),
    ] {
        doc["accessors"][2][field] = value;
        refused(&doc, &bin, "asset.invalid_data");
        doc = indexed(3).0;
    }
}

#[test]
fn malformed_containers_have_a_location() -> Checked {
    let mut bytes = glb(triangle(), &vertices())?;
    for i in 0..bytes.len() {
        assert_eq!(
            binary(&bytes[..i]).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
    }
    bytes[8..12].fill(0);
    assert_eq!(
        binary(&bytes).map_err(|e| e.code),
        Err("asset.invalid_data")
    );
    let result = Mesh::from_gltf("shape", &ProjectPath::parse("shape.gltf")?, b"{\n?", |_| {
        Ok([].into())
    });
    assert_eq!(
        result.map_err(|e| (e.code, e.file, e.line)),
        Err(("asset.invalid_data", Some("shape.gltf".into()), Some(2)))
    );
    Ok(())
}

#[test]
fn invalid_vertex_numbers_are_refused() {
    for (offset, value) in [
        (0, f32::NAN),
        (4, 1_000_001.),
        (20, 0.),
        (20, f32::INFINITY),
    ] {
        let mut bin = vertices();
        bin[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        refused(&triangle(), &bin, "asset.invalid_data");
    }
}

#[test]
fn relative_files_cannot_escape_the_model_folder() {
    let mut doc = triangle();
    doc["buffers"][0]["uri"] = json!("../shape.bin");
    refused(&doc, &vertices(), "asset.invalid_path");
}

fn append(array: &mut Value, item: Value) {
    if let Value::Array(items) = array {
        items.push(item)
    }
}

#[test]
fn exactly_one_million_triangles_fit() -> Checked {
    let (mut doc, bin) = indexed(3000);
    doc["nodes"] = json!(vec![json!({"mesh":0}); 1000]);
    doc["scenes"][0]["nodes"] = json!((0..1000).collect::<Vec<_>>());
    let (mesh, _) = decode(&doc, &bin)?;
    assert_eq!(mesh.indices.len(), 3_000_000);
    assert_eq!(&mesh.indices[2_999_997..], &[2999, 2997, 2998]);
    Ok(())
}

#[test]
fn the_vertex_limit_also_counts_repeated_indexed_meshes() {
    let (mut doc, mut bin) = indexed(3);
    bin.push(0);
    bin.extend(vertices().repeat(1001));
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    doc["bufferViews"][0]["byteOffset"] = json!(76);
    doc["bufferViews"][0]["byteLength"] = json!(72072);
    for i in [0, 1] {
        doc["accessors"][i]["count"] = json!(3003);
    }
    doc["nodes"] = json!(vec![json!({"mesh":0}); 1000]);
    doc["scenes"][0]["nodes"] = json!((0..1000).collect::<Vec<_>>());
    refused(&doc, &bin, "asset.invalid_data");
}

#[test]
fn an_image_needs_one_source_and_an_embedded_image_needs_a_type() {
    for image in [
        json!({"mimeType":"image/png"}),
        json!({"bufferView":0}),
        json!({"uri":"a.png","bufferView":0,"mimeType":"image/png"}),
    ] {
        let mut doc = triangle();
        doc["images"] = json!([image]);
        invalid(&doc);
    }
}

#[test]
fn rotated_normals_follow_the_surface() -> Checked {
    let mut doc = triangle();
    doc["nodes"][0]["rotation"] = json!([0.5, 0.5, 0.5, 0.5]);
    let mut bin = vertices();
    for (i, normal) in [[1.0_f32, 0., 0.], [0., 1., 0.], [0., 0., 1.]]
        .into_iter()
        .enumerate()
    {
        for (dst, src) in bin[i * 24 + 12..i * 24 + 24]
            .chunks_exact_mut(4)
            .zip(normal)
        {
            dst.copy_from_slice(&src.to_le_bytes());
        }
    }
    let (mesh, _) = decode(&doc, &bin)?;
    assert_eq!(mesh.vertices[0].normal, [0., 1., 0.]);
    assert_eq!(mesh.vertices[1].normal, [0., 0., 1.]);
    assert_eq!(mesh.vertices[2].normal, [1., 0., 0.]);
    doc["nodes"][0]["rotation"] = json!([-0.5, -0.5, -0.5, 0.5]);
    let (mesh, _) = decode(&doc, &bin)?;
    assert_eq!(mesh.vertices[0].normal, [0., 0., 1.]);
    assert_eq!(mesh.vertices[1].normal, [1., 0., 0.]);
    assert_eq!(mesh.vertices[2].normal, [0., 1., 0.]);
    Ok(())
}

#[test]
fn colors_and_uvs_must_be_valid_before_packing() {
    let (mut doc, mut bin) = textured();
    doc["images"] = json!([]);
    doc["textures"] = json!([]);
    doc["materials"][0]["pbrMetallicRoughness"] = json!({"baseColorFactor":[1.1,1.,1.,1.]});
    refused(&doc, &bin, "asset.invalid_data");
    doc["materials"][0] = json!({});
    doc["meshes"][0]["primitives"][0]["attributes"] =
        json!({"POSITION":0,"NORMAL":1,"TEXCOORD_0":4});
    bin[88..92].copy_from_slice(&f32::NAN.to_le_bytes());
    refused(&doc, &bin, "asset.invalid_data");
    doc["meshes"][0]["primitives"][0]["attributes"] = json!({"POSITION":0,"NORMAL":1,"COLOR_0":3});
    doc["accessors"][3] = json!({"bufferView":2,"componentType":5126,"count":3,"type":"VEC3"});
    doc["bufferViews"][2]["byteLength"] = json!(36);
    bin[76..112].fill(0);
    bin[76..80].copy_from_slice(&f32::NAN.to_le_bytes());
    refused(&doc, &bin, "asset.invalid_data");
}

#[test]
fn unaligned_accessors_and_indices_are_refused() {
    let mut doc = triangle();
    doc["accessors"][0]["byteOffset"] = json!(1);
    invalid(&doc);
    let (mut doc, bin) = indexed(6);
    doc["accessors"][2]["count"] = json!(3);
    doc["bufferViews"][1]["byteStride"] = json!(4);
    doc["bufferViews"][1]["byteLength"] = json!(12);
    doc["buffers"][0]["byteLength"] = json!(84);
    refused(&doc, &[bin, vec![0; 6]].concat(), "asset.invalid_data");
}

#[test]
fn extra_or_unaligned_glb_bytes_are_refused() -> Checked {
    for extra in [1, 4] {
        let mut bytes = glb(triangle(), &vertices())?;
        bytes.resize(bytes.len() + extra, 0);
        let length = bytes.len() as u32;
        bytes[8..12].copy_from_slice(&length.to_le_bytes());
        assert_eq!(
            binary(&bytes).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
    }
    Ok(())
}

#[test]
fn metadata_outside_the_mesh_does_not_change_it() -> Checked {
    let mut doc = triangle();
    doc["extras"] = json!({"timestamp":u64::MAX});
    doc["extensions"] = json!({"EXT_ignored":{"value":u64::MAX}});
    assert_eq!(
        decode(&doc, &vertices())?,
        decode(&triangle(), &vertices())?
    );
    Ok(())
}

#[test]
fn a_general_rotation_turns_a_sloping_normal() -> Checked {
    let mut doc = triangle();
    doc["nodes"][0]["rotation"] = json!([0.2, 0.4, 0.4, 0.8]);
    let mut bin = vertices();
    bin[12..16].copy_from_slice(&0.6_f32.to_le_bytes());
    bin[20..24].copy_from_slice(&0.8_f32.to_le_bytes());
    let (mesh, _) = decode(&doc, &bin)?;
    for (actual, expected) in mesh.vertices[0]
        .normal
        .into_iter()
        .zip([0.856, 0.48, 0.192])
    {
        assert!((actual - expected).abs() < 1e-6);
    }
    Ok(())
}

#[test]
fn file_limits_include_unreferenced_bytes() -> Checked {
    let doc = triangle();
    let path = ProjectPath::parse("models/shape.gltf")?;
    let load = |size| {
        let mut bin = vec![0; size];
        bin[..72].copy_from_slice(&vertices());
        let bytes: std::sync::Arc<[u8]> = bin.into();
        Mesh::from_gltf("shape", &path, doc.to_string().as_bytes(), |_| {
            Ok(bytes.clone())
        })
    };
    assert_eq!(load(268_435_456)?.0.indices, [0, 1, 2]);
    assert_eq!(
        load(268_435_457).map_err(|e| (e.code, e.file)),
        Err(("asset.invalid_data", Some("models/shape.bin".into())))
    );
    Ok(())
}

#[test]
fn a_jpeg_texture_is_unsupported_even_without_a_mime_type() {
    let (mut doc, bin) = textured();
    doc["images"][0]["uri"] = json!("paint.jpg");
    refused(&doc, &bin, "asset.unsupported_format");
}

#[test]
fn an_embedded_jpeg_is_refused_by_its_type() {
    let mut doc = triangle();
    doc["images"] = json!([{"bufferView":0,"mimeType":"image/jpeg"}]);
    unsupported(&doc);
}

#[test]
fn a_tiny_model_still_has_unit_normals() -> Checked {
    let mut doc = triangle();
    doc["nodes"][0]["scale"] = json!([1e-15, 1e-15, 1e-15]);
    let (mesh, _) = decode(&doc, &vertices())?;
    assert_eq!(mesh.vertices[0].normal, [0., 0., 1.]);
    assert_eq!(mesh.vertices[1].position, [1e-15, 0., 0.]);
    Ok(())
}

#[test]
fn a_bad_transform_does_not_get_silently_discarded() {
    let mut doc = triangle();
    doc["nodes"][0]["scale"] = json!([0., 1., 1.]);
    invalid(&doc);
    doc["nodes"][0] =
        json!({"mesh":0,"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1],"translation":[1,2,3]});
    invalid(&doc);
    doc["nodes"][0] = json!({"mesh":0,"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,2]});
    invalid(&doc);
}

#[test]
fn an_external_file_is_read_once_for_multiple_views() -> Checked {
    let mut doc = triangle();
    append(
        &mut doc["buffers"],
        json!({"uri":"shape.bin","byteLength":72}),
    );
    append(
        &mut doc["bufferViews"],
        json!({"buffer":1,"byteLength":72,"byteStride":24}),
    );
    doc["accessors"][1]["bufferView"] = json!(1);
    let mut files = Vec::new();
    let (mesh, _) = Mesh::from_gltf(
        "shape",
        &ProjectPath::parse("shape.gltf")?,
        doc.to_string().as_bytes(),
        |path| {
            files.push(path.as_str().to_owned());
            Ok(vertices().into())
        },
    )?;
    assert_eq!(files, ["shape.bin"]);
    assert_eq!(mesh.vertices[2].normal, [0., 0., 1.]);
    Ok(())
}
