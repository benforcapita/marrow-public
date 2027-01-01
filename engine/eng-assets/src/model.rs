use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gltf::accessor::{DataType, Dimensions};
use gltf::mesh::{Mode, Primitive, Semantic};
use gltf::{Document, json};

use crate::load::DecodeBudget;
use crate::{AssetError, Image, MAX_PIECES, MAX_PLACE, Mesh, ProjectPath, Vertex};

type Matrix = [[f64; 4]; 4];
const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;

fn invalid(problem: impl std::fmt::Display) -> AssetError {
    AssetError::new(
        "asset.invalid_data",
        format!("Invalid glTF data: {problem}."),
        "Check the scene, vertex attributes and buffer ranges, then export the model again.",
    )
}

fn unsupported(feature: &str) -> AssetError {
    AssetError::new(
        "asset.unsupported_format",
        format!("Unsupported glTF feature: {feature}."),
        "Export a static glTF 2.0 triangle mesh with normals and file or binary buffers. Use one PNG and matching texture coordinates on every part, or leave every part plain.",
    )
}

impl Mesh {
    pub fn from_gltf(
        id: &str,
        path: &ProjectPath,
        bytes: &[u8],
        read: impl FnMut(&ProjectPath) -> Result<Arc<[u8]>, AssetError>,
    ) -> Result<(Self, Option<Image>), AssetError> {
        load(
            id,
            path,
            bytes,
            read,
            &mut DecodeBudget::full(),
            Image::decode_png,
        )
        .map_err(|mut error| {
            error.file.get_or_insert_with(|| path.as_str().into());
            error
        })
    }
}

pub(super) fn load<T: From<Image>>(
    id: &str,
    path: &ProjectPath,
    bytes: &[u8],
    read: impl FnMut(&ProjectPath) -> Result<Arc<[u8]>, AssetError>,
    budget: &mut DecodeBudget,
    external_image: impl FnOnce(&ProjectPath, &[u8], &mut DecodeBudget) -> Result<T, AssetError>,
) -> Result<(Mesh, Option<T>), AssetError> {
    check_size(path, bytes)?;
    let glb = container(path, bytes)?;
    let doc = document(glb.as_ref().map_or(bytes, |g| &g.json))?;
    let files = read_files(doc.as_json(), path, read)?;
    let mut blob = glb.as_ref().and_then(|g| g.bin.as_deref());
    let mut buffers = Vec::new();
    for buffer in doc.buffers() {
        let data = match buffer.source() {
            gltf::buffer::Source::Uri(uri) => &files[uri].1[..],
            gltf::buffer::Source::Bin => blob
                .take()
                .ok_or_else(|| invalid("missing binary buffer"))?,
        };
        buffers.push(
            data.get(..buffer.length())
                .ok_or_else(|| invalid("truncated buffer"))?,
        );
    }
    let views = checked_views(&doc, &buffers)?;
    let (mut mesh, instances) = scene(&doc, path, budget)?;
    let mut image = None;
    for (source, world) in instances {
        let normals = normal_matrix(world)?;
        for primitive in source.primitives() {
            let material = primitive.material().pbr_metallic_roughness();
            let texture = material.base_color_texture();
            let set = texture.map_or(0, |t| {
                image = Some(t.texture().source().source());
                t.tex_coord()
            });
            mesh.append(
                primitive,
                &buffers,
                world,
                normals,
                set,
                material.base_color_factor(),
            )?;
        }
    }
    let image = image
        .map(|source| {
            mesh.image = Some(format!("{id}#texture"));
            match source {
                gltf::image::Source::Uri { uri, .. } => {
                    let (file, data) = &files[uri];
                    external_image(file, data, budget)
                }
                gltf::image::Source::View { view, .. } => {
                    Image::decode_png(path, views[view.index()], budget).map(T::from)
                }
            }
        })
        .transpose()?;
    Ok((mesh, image))
}

fn container<'a>(path: &ProjectPath, bytes: &'a [u8]) -> Result<Option<gltf::Glb<'a>>, AssetError> {
    match path.as_str().rsplit_once('.').map(|(_, ext)| ext) {
        Some("gltf") => Ok(None),
        Some("glb") => {
            let length = bytes
                .get(8..12)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes);
            if length != u32::try_from(bytes.len()).ok() {
                return Err(invalid("wrong GLB length"));
            }
            let glb = gltf::Glb::from_slice(bytes).map_err(invalid)?;
            let mut rest = &bytes[12..];
            for chunk in std::iter::once(&glb.json).chain(&glb.bin) {
                if !chunk.len().is_multiple_of(4) {
                    return Err(invalid("unaligned GLB chunk"));
                }
                rest = rest
                    .get(8..)
                    .and_then(|data| data.get(chunk.len()..))
                    .ok_or_else(|| invalid("truncated GLB chunk"))?;
            }
            if !rest.is_empty() {
                return Err(invalid("trailing GLB data"));
            }
            Ok(Some(glb))
        }
        _ => Err(unsupported("file extension")),
    }
}

type Files<'a> = BTreeMap<&'a str, (ProjectPath, Arc<[u8]>)>;

fn read_files<'a>(
    root: &'a json::Root,
    path: &ProjectPath,
    mut read: impl FnMut(&ProjectPath) -> Result<Arc<[u8]>, AssetError>,
) -> Result<Files<'a>, AssetError> {
    let mut files = BTreeMap::new();
    let uris = root
        .buffers
        .iter()
        .filter_map(|b| b.uri.as_deref())
        .chain(root.images.iter().filter_map(|i| i.uri.as_deref()));
    for uri in uris.collect::<BTreeSet<_>>() {
        if uri
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        {
            return Err(unsupported("data URI"));
        }
        let name = match path.as_str().rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/{uri}"),
            None => uri.to_owned(),
        };
        let file = ProjectPath::parse(&name).map_err(|e| e.in_file(path.as_str()))?;
        let content = read(&file)?;
        check_size(&file, &content)?;
        files.insert(uri, (file, content));
    }
    Ok(files)
}

fn check_size(path: &ProjectPath, bytes: &[u8]) -> Result<(), AssetError> {
    if !(..=MAX_FILE_BYTES).contains(&bytes.len()) {
        return Err(invalid("file exceeds 256 MiB").in_file(path.as_str()));
    }
    Ok(())
}

fn document(bytes: &[u8]) -> Result<Document, AssetError> {
    let json_error = |cause: serde_json::Error| {
        let mut error = invalid(&cause);
        error.line = u32::try_from(cause.line()).ok();
        error
    };
    let values: serde_json::Value = serde_json::from_slice(bytes).map_err(json_error)?;
    check_integers(&values)?;
    drop(values);
    let root: json::Root = serde_json::from_slice(bytes).map_err(json_error)?;
    if root.asset.version != "2.0" {
        return Err(unsupported("version"));
    }
    if !root.extensions_required.is_empty() {
        return Err(unsupported("required extensions"));
    }
    if !root.skins.is_empty() {
        return Err(unsupported("skins"));
    }
    if !root.animations.is_empty() {
        return Err(unsupported("animations"));
    }
    if root.accessors.iter().any(|a| a.sparse.is_some()) {
        return Err(unsupported("sparse accessors"));
    }
    for node in &root.nodes {
        if let Some(matrix) = node.matrix {
            if !matches!(
                (node.translation, node.rotation, node.scale),
                (None, None, None)
            ) {
                return Err(invalid("node mixes matrix and decomposed transforms"));
            }
            if [matrix[3], matrix[7], matrix[11], matrix[15]] != [0., 0., 0., 1.] {
                return Err(invalid("non-affine node matrix"));
            }
        }
    }
    for primitive in root.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        if primitive.targets.is_some() {
            return Err(unsupported("morph targets"));
        }
        if let Some(index) = primitive
            .attributes
            .get(&json::validation::Checked::Valid(Semantic::Positions))
        {
            root.accessors
                .get(index.value())
                .ok_or_else(|| invalid("unknown position accessor"))?;
        }
    }
    let mut image = None;
    for item in &root.images {
        if let Some(uri) = &item.uri
            && let Some((_, extension)) = uri.rsplit_once('.')
            && matches!(extension.to_ascii_lowercase().as_str(), "jpg" | "jpeg")
        {
            return Err(unsupported("JPEG image"));
        }
        let source = (item.uri.as_deref(), item.buffer_view.map(|v| v.value()));
        match (source, item.mime_type.as_ref().map(|m| m.0.as_str())) {
            ((Some(_), None), None | Some("image/png")) | ((None, Some(_)), Some("image/png")) => {}
            (_, Some(mime)) if mime != "image/png" => return Err(unsupported(mime)),
            _ => return Err(invalid("missing or ambiguous image source")),
        }
        if image
            .replace(source)
            .is_some_and(|previous| previous != source)
        {
            return Err(unsupported("two different images"));
        }
    }
    Document::from_json(root).map_err(invalid)
}

fn check_integers(value: &serde_json::Value) -> Result<(), AssetError> {
    use serde_json::Value;
    match value {
        Value::Array(items) => items.iter().try_for_each(check_integers),
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "extras" | "extensions"))
            .try_for_each(|(_, item)| check_integers(item)),
        Value::Number(n) if n.as_u64().is_some_and(|v| u32::try_from(v).is_err()) => {
            Err(invalid("integer outside the glTF index range"))
        }
        _ => Ok(()),
    }
}

fn checked_views<'a>(doc: &Document, buffers: &[&'a [u8]]) -> Result<Vec<&'a [u8]>, AssetError> {
    let outside = || invalid("buffer view or accessor outside its data");
    let mut views = Vec::new();
    for view in doc.views() {
        let data = buffers[view.buffer().index()]
            .get(view.offset()..)
            .and_then(|data| data.get(..view.length()))
            .ok_or_else(outside)?;
        if view.stride().is_some_and(|s| !s.is_multiple_of(4)) {
            return Err(invalid("unaligned stride"));
        }
        views.push(data);
    }
    for a in doc.accessors() {
        let view = a.view().ok_or_else(outside)?;
        let alignment = a.data_type().size();
        if ![a.offset(), view.offset()]
            .into_iter()
            .all(|n| n.is_multiple_of(alignment))
        {
            return Err(invalid("unaligned accessor"));
        }
        let stride = view.stride().map_or(a.size(), |s| s);
        let size = a.size();
        if stride < size {
            return Err(invalid("stride smaller than an element"));
        }
        let last = a
            .count()
            .checked_sub(1)
            .and_then(|n| n.checked_mul(stride))
            .and_then(|n| n.checked_add(a.offset()))
            .ok_or_else(outside)?;
        views[view.index()]
            .get(last..)
            .and_then(|data| data.get(..size))
            .ok_or_else(outside)?;
    }
    Ok(views)
}

fn total(previous: usize, count: usize) -> Result<usize, AssetError> {
    previous
        .checked_add(count)
        .filter(|n| (1..=MAX_PIECES * 3).contains(n))
        .ok_or_else(|| invalid("mesh exceeds 3,000,000 vertices or 1,000,000 triangles"))
}

type Instance<'a> = (gltf::Mesh<'a>, Matrix);

fn scene<'a>(
    doc: &'a Document,
    path: &ProjectPath,
    budget: &mut DecodeBudget,
) -> Result<(Mesh, Vec<Instance<'a>>), AssetError> {
    let scene = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .ok_or_else(|| invalid("missing scene"))?;
    let mut pending: Vec<_> = scene.nodes().map(|node| (node, None)).collect();
    pending.reverse();
    let mut visited = vec![false; doc.nodes().len()];
    let mut instances = Vec::new();
    let mut vertices = 0;
    let mut indices = 0;
    let mut textured = None;
    while let Some((node, parent)) = pending.pop() {
        if std::mem::replace(&mut visited[node.index()], true) {
            return Err(invalid("node reached twice"));
        }
        let local = node
            .transform()
            .matrix()
            .map(|column| column.map(f64::from));
        let world = parent.map_or(local, |matrix| {
            local.map(|column| transform(matrix, column))
        });
        let start = pending.len();
        pending.extend(node.children().map(|child| (child, Some(world))));
        pending[start..].reverse();
        if let Some(source) = node.mesh() {
            for primitive in source.primitives() {
                let count = validate(&primitive)?;
                let texture = primitive
                    .material()
                    .pbr_metallic_roughness()
                    .base_color_texture();
                let uses_texture = texture.is_some();
                if *textured.get_or_insert(uses_texture) != uses_texture {
                    return Err(unsupported("mixed textured and plain parts"));
                }
                if let Some(texture) = texture
                    && primitive
                        .get(&Semantic::TexCoords(texture.tex_coord()))
                        .is_none()
                {
                    return Err(unsupported("missing base color texture coordinates"));
                }
                let elements = primitive.indices().map_or(count, |a| a.count());
                if !elements.is_multiple_of(3) {
                    return Err(invalid("incomplete triangle"));
                }
                vertices = total(vertices, count)?;
                indices = total(indices, elements)?;
            }
            instances.push((source, world));
        }
    }
    if indices == 0 {
        return Err(invalid("scene has no triangles"));
    }
    budget.charge::<Vertex>(vertices, path)?;
    budget.charge::<u32>(indices, path)?;
    Ok((
        Mesh {
            image: None,
            vertices: Vec::with_capacity(vertices),
            indices: Vec::with_capacity(indices),
        },
        instances,
    ))
}

fn validate(primitive: &Primitive<'_>) -> Result<usize, AssetError> {
    use DataType::{F32, U8, U16, U32};
    use Dimensions::{Scalar, Vec2, Vec3, Vec4};
    use Semantic::{Colors, Normals, Positions, TexCoords};
    if primitive.mode() != Mode::Triangles {
        return Err(unsupported("non-triangle primitive"));
    }
    let count = primitive
        .get(&Normals)
        .ok_or_else(|| unsupported("missing normals"))?
        .count();
    for (semantic, a) in primitive.attributes() {
        if a.count() != count {
            return Err(invalid("inconsistent attribute counts"));
        }
        match (semantic, a.data_type(), a.dimensions(), a.normalized()) {
            (Positions | Normals, F32, Vec3, false)
            | (TexCoords(_), F32, Vec2, false)
            | (TexCoords(_), U8 | U16, Vec2, true)
            | (Colors(_), F32, Vec3 | Vec4, false)
            | (Colors(_), U8 | U16, Vec3 | Vec4, true)
            | (Semantic::Tangents | Semantic::Weights(_) | Semantic::Joints(_), ..) => {}
            _ => return Err(invalid("incorrect vertex attribute format")),
        }
    }
    if let Some(a) = primitive.indices() {
        let stride = a.view().and_then(|v| v.stride());
        if !matches!(
            (a.data_type(), a.dimensions(), a.normalized(), stride),
            (U8 | U16 | U32, Scalar, false, None)
        ) {
            return Err(invalid("incorrect index format"));
        }
    }
    Ok(count)
}

impl Mesh {
    fn append(
        &mut self,
        primitive: Primitive<'_>,
        buffers: &[&[u8]],
        world: Matrix,
        normals: [[f64; 3]; 3],
        set: u32,
        factor: [f32; 4],
    ) -> Result<(), AssetError> {
        let reader = primitive.reader(|b| buffers.get(b.index()).copied());
        let damaged = || invalid("missing vertex data");
        let positions = reader.read_positions().ok_or_else(damaged)?;
        let directions = reader.read_normals().ok_or_else(damaged)?;
        let mut colors = reader.read_colors(0).map(|c| c.into_rgba_f32());
        let mut coords = reader.read_tex_coords(set).map(|c| c.into_f32());
        let start = self.vertices.len() as u32;
        let count = positions.len() as u32;
        for ([x, y, z], direction) in positions.zip(directions) {
            let [x, y, z, _] = transform(world, [x, y, z, 1.].map(f64::from));
            let position = [x, y, z].map(|v| v as f32);
            let uv = coords
                .as_mut()
                .and_then(Iterator::next)
                .map_or([0.; 2], |v| v);
            if !position
                .iter()
                .all(|v| (-MAX_PLACE..=MAX_PLACE).contains(v))
                || !uv.into_iter().all(f32::is_finite)
            {
                return Err(invalid("vertex outside the supported range"));
            }
            let normal = transform(normals, direction.map(f64::from));
            let length = dot(normal, normal).sqrt();
            if !length.is_normal() {
                return Err(invalid("invalid normal"));
            }
            let rgb = colors
                .as_mut()
                .and_then(Iterator::next)
                .map_or([1.; 4], |v| v);
            if !rgb
                .into_iter()
                .chain(factor)
                .all(|c| (0.0..=1.0).contains(&c))
            {
                return Err(invalid("color outside the range 0 to 1"));
            }
            let color = u32::from_be_bytes(std::array::from_fn(|i| {
                (rgb[i] * factor[i] * 255.).round() as u8
            }));
            self.vertices.push(Vertex {
                position,
                normal: normal.map(|v| (v / length) as f32),
                uv,
                color,
            });
        }
        if let Some(indices) = reader.read_indices() {
            for index in indices.into_u32() {
                if index >= count {
                    return Err(invalid("index outside its primitive"));
                }
                self.indices
                    .push(start.checked_add(index).ok_or_else(damaged)?);
            }
        } else {
            self.indices
                .extend(start..start.checked_add(count).ok_or_else(damaged)?);
        }
        Ok(())
    }
}

fn dot<const N: usize>(a: [f64; N], b: [f64; N]) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn transform<const N: usize>(matrix: [[f64; N]; N], v: [f64; N]) -> [f64; N] {
    std::array::from_fn(|row| dot(matrix.map(|col| col[row]), v))
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn normal_matrix(world: Matrix) -> Result<[[f64; 3]; 3], AssetError> {
    let [a, b, c, _] = world.map(|[x, y, z, _]| [x, y, z]);
    let cofactor = [cross(b, c), cross(c, a), cross(a, b)];
    let determinant = dot(a, cofactor[0]);
    if !determinant.is_normal() {
        return Err(invalid("singular node transform"));
    }
    Ok(if determinant.is_sign_negative() {
        cofactor.map(|col| col.map(|v| -v))
    } else {
        cofactor
    })
}
