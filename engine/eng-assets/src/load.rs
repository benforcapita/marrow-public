use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use crate::{AssetError, Clip, Image, Items, Manifest, ProjectPath, Source, Stamp};

const MANIFEST: &str = "assets.json";
const MAX_FILE_BYTES: u64 = 256 << 20;
pub(super) const MAX_REVISION_BYTES: u64 = 1 << 30;

#[derive(Debug, Default)]
pub struct Dependencies {
    pub file: Option<ProjectPath>,
    pub uses: BTreeSet<String>,
    pub used_by: BTreeSet<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LoadInputs {
    pub stamps: BTreeMap<ProjectPath, Option<Stamp>>,
    pub directories: BTreeMap<ProjectPath, Vec<ProjectPath>>,
}

impl std::ops::Deref for LoadInputs {
    type Target = BTreeMap<ProjectPath, Option<Stamp>>;

    fn deref(&self) -> &Self::Target {
        &self.stamps
    }
}

#[derive(Debug)]
pub struct Revision {
    items: Arc<Items>,
    files: BTreeMap<ProjectPath, Arc<[u8]>>,
    header: Vec<u8>,
    digest: OnceLock<String>,
    dependencies: BTreeMap<String, Dependencies>,
    asked: LoadInputs,
}

impl Revision {
    pub fn pack(&self) -> Vec<u8> {
        std::iter::once(self.header.as_slice())
            .chain(self.files.values().map(AsRef::as_ref))
            .collect::<Vec<_>>()
            .concat()
    }

    pub fn digest(&self) -> &str {
        self.digest
            .get_or_init(|| crate::sha256::hex_digest(&self.pack()))
    }

    pub fn items(&self) -> &Items {
        &self.items
    }

    pub fn shared_items(&self) -> Arc<Items> {
        Arc::clone(&self.items)
    }

    pub fn files(&self) -> &BTreeMap<ProjectPath, Arc<[u8]>> {
        &self.files
    }

    pub fn dependencies(&self) -> &BTreeMap<String, Dependencies> {
        &self.dependencies
    }

    pub fn asked(&self) -> &LoadInputs {
        &self.asked
    }
}

#[derive(Default)]
struct Spellings(BTreeMap<String, ProjectPath>);

impl Spellings {
    fn register(&mut self, path: &ProjectPath) -> Result<(), AssetError> {
        let name = path.as_str();
        let first = self
            .0
            .entry(crate::path::case_key(name))
            .or_insert_with(|| path.clone());
        if first != path {
            return Err(AssetError::new(
                "asset.duplicate_path",
                format!(
                    "{:?} and {name:?} differ only in letter case.",
                    first.as_str()
                ),
                "Give the files distinct names or use the same spelling for both references.",
            )
            .in_file(name));
        }
        Ok(())
    }
}

pub struct Snapshot<'a> {
    source: &'a dyn Source,
    indexed: Option<Box<dyn Source>>,
    asked: LoadInputs,
    spellings: Spellings,
    files: BTreeMap<ProjectPath, Arc<[u8]>>,
    bytes: u64,
    dependencies: BTreeMap<String, Dependencies>,
}

impl<'a> Snapshot<'a> {
    pub fn new(source: &'a dyn Source) -> Result<Self, AssetError> {
        let mut snapshot = Self {
            source,
            indexed: source.indexed(),
            asked: LoadInputs::default(),
            spellings: Spellings::default(),
            files: BTreeMap::new(),
            bytes: 0,
            dependencies: BTreeMap::new(),
        };
        for name in ["scenes", "prefabs"] {
            snapshot.list(&ProjectPath::parse(name)?)?;
        }
        Ok(snapshot)
    }

    fn scan(&self) -> &dyn Source {
        match self.indexed.as_deref() {
            Some(scan) => scan,
            None => self.source,
        }
    }

    pub fn asked(&self) -> &LoadInputs {
        &self.asked
    }

    pub fn list(&mut self, directory: &ProjectPath) -> Result<&[ProjectPath], AssetError> {
        if !self.asked.directories.contains_key(directory) {
            let mut paths = self.scan().list(directory)?;
            paths.sort();
            for path in &paths {
                self.spellings.register(path)?;
            }
            self.asked.directories.insert(directory.clone(), paths);
        }
        Ok(&self.asked.directories[directory])
    }

    fn stamp(&mut self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        if let Some(stamp) = self.asked.get(path) {
            return Ok(*stamp);
        }
        let current = self.scan().stamp(path);
        let stamp = self.asked.stamps.entry(path.clone()).or_default();
        *stamp = current?;
        Ok(*stamp)
    }

    pub fn read(&mut self, path: &ProjectPath) -> Result<Arc<[u8]>, AssetError> {
        if let Some(bytes) = self.files.get(path) {
            return Ok(Arc::clone(bytes));
        }
        let name = path.as_str();
        let stamp = self.stamp(path)?.ok_or_else(|| {
            AssetError::new(
                "asset.missing_file",
                format!("The file {name:?} is missing."),
                "Add the file or correct the path.",
            )
            .in_file(name)
        })?;
        self.spellings.register(path)?;
        let total = total_bytes(self.bytes, stamp.length).map_err(|e| e.in_file(name))?;
        let scan = self.scan();
        let bytes = scan.read(path);
        recheck(path, &Some(stamp), scan.stamp(path))?;
        let bytes = bytes?;
        if bytes.len() as u64 != stamp.length {
            return Err(unstable(path));
        }
        let bytes: Arc<[u8]> = bytes.into();
        self.files.insert(path.clone(), Arc::clone(&bytes));
        self.bytes = total;
        Ok(bytes)
    }

    pub fn record_use(&mut self, user: &str, used: &str) {
        self.dependencies
            .entry(user.into())
            .or_default()
            .uses
            .insert(used.into());
        self.dependencies
            .entry(used.into())
            .or_default()
            .used_by
            .insert(user.into());
    }

    pub fn seal(mut self, items: Items) -> Result<Revision, AssetError> {
        self.indexed = self.source.indexed();
        let scan = self.scan();
        let mut stability = Ok(());
        for (path, stamp) in &self.asked.stamps {
            stability = stability.and(recheck(path, stamp, scan.stamp(path)));
        }
        for (directory, paths) in &self.asked.directories {
            let current = scan.list(directory).map(|mut names| {
                names.sort();
                names
            });
            stability = stability.and(recheck(directory, paths, current));
        }
        stability?;
        self.source
            .check_reads(&|path| self.files.contains_key(path))?;
        Ok(Revision {
            items: Arc::new(items),
            header: crate::pack::header(&self.files)?,
            digest: OnceLock::new(),
            files: self.files,
            dependencies: self.dependencies,
            asked: self.asked,
        })
    }
}

fn recheck<T: PartialEq>(
    path: &ProjectPath,
    first: &T,
    current: Result<T, AssetError>,
) -> Result<(), AssetError> {
    match current {
        Ok(value) if value == *first => Ok(()),
        Err(error) if error.code != "asset.missing_file" => Err(error),
        _ => Err(unstable(path)),
    }
}

pub(crate) fn unstable(path: &ProjectPath) -> AssetError {
    let name = path.as_str();
    AssetError::new(
        "asset.unstable",
        format!("{name:?} changed while the revision was being read."),
        "Wait for the files to finish saving and load the project again.",
    )
    .in_file(name)
}

pub(super) fn total_bytes(total: u64, length: u64) -> Result<u64, AssetError> {
    total
        .checked_add(length)
        .filter(|sum| {
            (..=MAX_REVISION_BYTES).contains(sum) && (..=MAX_FILE_BYTES).contains(&length)
        })
        .ok_or_else(|| {
            AssetError::new(
                "asset.invalid_data",
                "The files exceed the size limit.",
                "Keep each file at or below 256 MiB and the whole revision at or below 1 GiB.",
            )
        })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Image,
    Mesh,
    Clip,
}

pub(super) struct DecodeBudget(usize);

impl DecodeBudget {
    pub(super) fn full() -> Self {
        Self(1 << 30)
    }

    pub(super) fn charge<T>(&mut self, count: usize, path: &ProjectPath) -> Result<(), AssetError> {
        let over_limit = || {
            AssetError::new(
                "asset.invalid_data",
                "The revision exceeds the decoded asset limit.",
                "Reduce image or map sizes, mesh detail or clip lengths. The 1 GiB budget fits sixteen 4096x4096 RGBA images.",
            ).in_file(path.as_str())
        };
        self.0 = count
            .checked_mul(size_of::<T>())
            .and_then(|bytes| self.0.checked_sub(bytes))
            .ok_or_else(over_limit)?;
        Ok(())
    }
}

pub fn load(snapshot: &mut Snapshot<'_>) -> Result<Items, AssetError> {
    load_with_limit(snapshot, DecodeBudget::full())
}

fn load_with_limit(
    snapshot: &mut Snapshot<'_>,
    mut budget: DecodeBudget,
) -> Result<Items, AssetError> {
    let path = ProjectPath::parse(MANIFEST)?;
    if snapshot.stamp(&path)?.is_none() {
        return Ok(Items::default());
    }
    let manifest = Manifest::parse(&snapshot.read(&path)?)?;
    for map in manifest.maps.values() {
        budget.charge::<u16>(map.cells.len(), &path)?;
    }
    let mut items = Items {
        sprites: manifest.sprites,
        maps: manifest.maps,
        fonts: manifest.fonts,
        ..Items::default()
    };
    let mut files = BTreeMap::<_, Vec<String>>::new();
    let mut declared = Spellings::default();
    for (kind, entries) in [
        (Kind::Image, manifest.images),
        (Kind::Mesh, manifest.meshes),
        (Kind::Clip, manifest.clips),
    ] {
        for (id, path) in entries {
            declared.register(&path).map_err(|e| e.in_file(MANIFEST))?;
            files.entry((path, kind)).or_default().push(id);
        }
    }
    let mut images = BTreeMap::<ProjectPath, Arc<Image>>::new();
    let mut load_image = |path: &ProjectPath, bytes: &[u8], budget: &mut DecodeBudget| {
        if let Some(image) = images.get(path) {
            return Ok(Arc::clone(image));
        }
        let image = Arc::new(Image::decode_png(path, bytes, budget)?);
        images.insert(path.clone(), Arc::clone(&image));
        Ok(image)
    };
    for ((path, kind), ids) in files {
        let label = match kind {
            Kind::Image => "image",
            Kind::Mesh => "mesh",
            Kind::Clip => "clip",
        };
        let error = |e| item_error(e, label, &ids[0], &path);
        let bytes = snapshot.read(&path).map_err(error)?;
        match kind {
            Kind::Image => {
                let image = load_image(&path, &bytes, &mut budget).map_err(error)?;
                for id in &ids {
                    items.images.insert(id.clone(), Arc::clone(&image));
                }
            }
            Kind::Clip => {
                let clip = Arc::new(Clip::decode_wav(&path, &bytes, &mut budget).map_err(error)?);
                for id in &ids {
                    items.clips.insert(id.clone(), Arc::clone(&clip));
                }
            }
            Kind::Mesh => {
                let (mesh, texture) = crate::model::load(
                    &ids[0],
                    &path,
                    &bytes,
                    |file| {
                        for id in &ids {
                            snapshot.record_use(&format!("mesh:{id}"), file.as_str());
                        }
                        snapshot.read(file)
                    },
                    &mut budget,
                    &mut load_image,
                )
                .map_err(error)?;
                let mesh = Arc::new(mesh);
                for id in &ids {
                    if let Some(texture) = &texture {
                        let name = format!("{id}#texture");
                        snapshot.record_use(&format!("mesh:{id}"), &format!("image:{name}"));
                        items.images.insert(name, Arc::clone(texture));
                    }
                    items.meshes.insert(id.clone(), Arc::clone(&mesh));
                }
            }
        }
        for id in ids {
            let item = format!("{label}:{id}");
            snapshot
                .dependencies
                .entry(path.as_str().into())
                .or_default()
                .used_by
                .insert(item.clone());
            snapshot.dependencies.entry(item).or_default().file = Some(path.clone());
        }
    }
    for (id, sprite) in &items.sprites {
        snapshot.record_use(&format!("sprite:{id}"), &format!("image:{}", sprite.image));
    }
    for (id, map) in &items.maps {
        snapshot.record_use(&format!("map:{id}"), &format!("image:{}", map.image));
    }
    for (id, font) in &items.fonts {
        snapshot.record_use(&format!("font:{id}"), &format!("image:{}", font.image));
    }
    items.check().map_err(|e| e.in_file(MANIFEST))?;
    Ok(items)
}

fn item_error(mut error: AssetError, kind: &str, id: &str, path: &ProjectPath) -> AssetError {
    let name = path.as_str();
    error.file.get_or_insert_with(|| name.into());
    let mut chain = format!("{MANIFEST} -> {name}");
    let mut parent = MANIFEST;
    if let Some(file) = &error.file
        && file != name
    {
        chain.push_str(" -> ");
        chain.push_str(file);
        parent = name;
    }
    if error.code == "asset.missing_file" {
        error.file = Some(parent.into());
    }
    error.message = format!("The {kind} {id:?}: {} Chain: {chain}.", error.message);
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Files(BTreeMap<&'static str, Vec<u8>>);

    impl Source for Files {
        fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
            Ok(self.0[path.as_str()].clone())
        }

        fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
            Ok(self.0.get(path.as_str()).map(|bytes| Stamp {
                length: bytes.len() as u64,
                modified: std::time::UNIX_EPOCH,
            }))
        }

        fn list(&self, _: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn decoded_map_cells_count_toward_the_revision_limit() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut png = Vec::new();
        png::Encoder::new(&mut png, 1, 1)
            .write_header()?
            .write_image_data(&[42])?;
        let manifest = serde_json::json!({
            "schema_version":1,
            "images":{"tile":"tile.png"},
            "maps":{"level":{"image":"tile","tile":1,"columns":2,"rows":1,"cells":[0,1],"units_per_pixel":1}}
        });
        let files = Files(BTreeMap::from([
            (MANIFEST, manifest.to_string().into_bytes()),
            ("tile.png", png),
        ]));
        load_with_limit(&mut Snapshot::new(&files)?, DecodeBudget(8))?;
        let error = load_with_limit(&mut Snapshot::new(&files)?, DecodeBudget(7))
            .err()
            .ok_or("accepted a map and image over the decoded byte limit")?;
        assert_eq!(error.code, "asset.invalid_data");
        assert_eq!(error.file.as_deref(), Some("tile.png"));
        Ok(())
    }

    #[test]
    fn sixteen_maximum_rgba_images_fit_the_decoded_budget() -> Result<(), AssetError> {
        let path = ProjectPath::parse("sheet.png")?;
        let mut budget = DecodeBudget::full();
        for _ in 0..16 {
            budget.charge::<[u8; 4]>(4096 * 4096, &path)?;
        }
        assert_eq!(
            budget.charge::<u8>(1, &path).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
        assert_eq!(
            DecodeBudget::full()
                .charge::<u32>(usize::MAX / 2 + 1, &path)
                .map_err(|e| e.code),
            Err("asset.invalid_data")
        );
        Ok(())
    }

    #[test]
    fn decoded_bytes_accumulate_across_images_meshes_and_clips()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut png = Vec::new();
        png::Encoder::new(&mut png, 1, 1)
            .write_header()?
            .write_image_data(&[42])?;
        let manifest = serde_json::json!({
            "schema_version":1,
            "images":{"a":"a.png","alias":"a.png","b":"b.png"},
            "meshes":{"c":"c.gltf","copy":"c.gltf"},
            "clips":{"d":"d.wav","echo":"d.wav"}
        });
        let model = serde_json::json!({
            "asset":{"version":"2.0"},
            "buffers":[{"byteLength":36,"uri":"c.bin"}],
            "bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,1]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":0}}]}],
            "nodes":[{"mesh":0}],
            "scenes":[{"nodes":[0]}]
        });
        let files = Files(BTreeMap::from([
            (MANIFEST, manifest.to_string().into_bytes()),
            ("a.png", png.clone()),
            ("b.png", png),
            ("c.gltf", model.to_string().into_bytes()),
            ("c.bin", [1_f32,0.,0.,0.,1.,0.,0.,0.,1.].into_iter().flat_map(f32::to_le_bytes).collect()),
            ("d.wav", b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0".to_vec()),
        ]));
        let mesh = 3 * (size_of::<crate::Vertex>() + size_of::<u32>());
        let decode = |limit| load_with_limit(&mut Snapshot::new(&files)?, DecodeBudget(limit));
        decode(8 + mesh + 2)?;
        for (limit, file) in [
            (7, "b.png"),
            (8 + mesh - 1, "c.gltf"),
            (8 + mesh + 1, "d.wav"),
        ] {
            let error = decode(limit)
                .err()
                .ok_or("accepted a revision over its decoded byte limit")?;
            assert_eq!(error.code, "asset.invalid_data");
            assert_eq!(error.file.as_deref(), Some(file));
            assert!(error.message.contains("decoded"));
            assert!(!error.hint.is_empty());
        }
        Ok(())
    }

    #[test]
    fn the_host_releases_the_shared_revision_when_its_publisher_ends() -> Result<(), AssetError> {
        let folder = crate::Folder::new(".")?;
        let revision = Snapshot::new(&folder)?.seal(Items::default())?;
        let (content, publisher) = revision.share();
        let reader = content.read();
        assert!(std::ptr::eq(revision.items(), reader.as_ref()));
        let old = Arc::downgrade(&reader);
        drop(revision);
        drop(publisher);
        drop(reader);
        assert!(old.upgrade().is_none());
        Ok(())
    }

    #[test]
    fn pr1_revision_over_1_gib_is_refused_on_the_sum() -> Result<(), Box<dyn std::error::Error>> {
        let names = ["part0.bin", "part1.bin", "part2.bin", "part3.bin"];
        let mut files = BTreeMap::from(names.map(|name| (name, vec![0; 256])));
        files.insert("part4.bin", vec![0]);
        let source = Files(files);
        let mut snapshot = Snapshot::new(&source)?;
        snapshot.bytes = (1 << 30) - 4 * 256;
        for name in names {
            snapshot.read(&ProjectPath::parse(name)?)?;
        }
        let error = snapshot
            .read(&ProjectPath::parse("part4.bin")?)
            .err()
            .ok_or("accepted a revision over 1 GiB")?;
        assert_eq!(error.code, "asset.invalid_data");
        Ok(())
    }

    #[test]
    fn files_over_1_gib_together_are_refused() -> Result<(), AssetError> {
        let mut total = 0;
        for _ in 0..4 {
            total = total_bytes(total, 268_435_456)?;
        }
        assert_eq!(total, 1_073_741_824);
        assert_eq!(
            total_bytes(total, 1).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
        assert_eq!(
            total_bytes(1, u64::MAX).map_err(|e| e.code),
            Err("asset.invalid_data")
        );
        Ok(())
    }

    #[test]
    fn a_file_of_allowed_length_cannot_wrap_the_total_past_u64_max() {
        for length in [1, 268_435_456] {
            assert_eq!(
                total_bytes(u64::MAX - (length - 1), length).map_err(|e| e.code),
                Err("asset.invalid_data"),
                "{length} bytes"
            );
        }
    }
}
