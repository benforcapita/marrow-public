use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use eng_assets::{AssetError, Items, Pack, ProjectPath, Revision, Snapshot, Source};
use eng_brick::GameManifest;
use eng_scene::{SceneError, SceneFile, SceneFiles, TypeRegistry, validate_project_from};
use serde_json::{Map, Value, json};

use crate::capture::write_atomic;
use crate::dispatch::{expect_object, optional_non_null_str, reject_unknown_keys};
use crate::error::EngineError;
use crate::project::open_folder;
use crate::sha256::hex_digest;

const INVALID_ARGS: &str = "asset.invalid_args";
const INVALID_SCENE: &str = "scene.invalid_format";
const GAME: &str = "game.toml";

impl From<AssetError> for EngineError {
    fn from(error: AssetError) -> Self {
        let classified = match error.code {
            "io.failed" => Self::io,
            _ => Self::project,
        };
        let mut mapped = classified(error.code, error.message, error.hint);
        if let Some(file) = error.file {
            mapped = mapped.with_file(file);
        }
        if let Some(line) = error.line {
            mapped = mapped.with_line(line);
        }
        mapped
    }
}

fn from_scene(error: SceneError) -> EngineError {
    match error.code {
        "io.failed" => AssetError {
            code: error.code,
            message: error.message,
            hint: error.hint,
            file: error.file,
            line: None,
        }
        .into(),
        _ => error.into(),
    }
}

fn unread_scene(error: AssetError, missing: &'static str) -> SceneError {
    let (code, file) = match error.code {
        "asset.missing_file" => (missing, None),
        "asset.invalid_path" => (INVALID_SCENE, error.file),
        code => (code, error.file),
    };
    SceneError::new(code, error.message, file, None, error.hint)
}

/// A project whose assets, scenes and prefabs passed every check.
pub struct Project {
    pub revision: Revision,
    documents: BTreeSet<ProjectPath>,
}

impl Project {
    /// Without a registry, fields of scenes that name items are neither checked
    /// nor listed.
    pub fn open(source: &dyn Source, registry: Option<&TypeRegistry>) -> Result<Self, EngineError> {
        let (snapshot, game) = read_game(source)?;
        Self::load(snapshot, &game, registry)
    }

    pub(crate) fn load(
        mut snapshot: Snapshot<'_>,
        game: &GameManifest,
        registry: Option<&TypeRegistry>,
    ) -> Result<Self, EngineError> {
        let items = eng_assets::load(&mut snapshot)?;
        let documents =
            read_scenes(&mut snapshot, game.start_scene(), registry, &items).map_err(from_scene)?;
        Ok(Self {
            revision: snapshot.seal(items)?,
            documents,
        })
    }

    pub fn listing(&self) -> Value {
        let dependencies = self.revision.dependencies();
        let items = dependencies.iter().filter_map(|(name, links)| {
            let (kind, id) = name.split_once(':')?;
            let mut item = json!({
                "kind": kind,
                "id": id,
                "uses": links.uses,
                "used_by": links.used_by,
            });
            if let Some(path) = &links.file {
                item["file"] = json!(path.as_str());
                self.measure(path, &mut item);
            }
            Some(item)
        });
        let files = self.documents.iter().map(|path| {
            let uses = dependencies
                .get(path.as_str())
                .map_or_else(|| json!([]), |links| json!(links.uses));
            let mut file = json!({ "path": path.as_str(), "uses": uses });
            self.measure(path, &mut file);
            file
        });
        json!({
            "digest": self.revision.digest(),
            "items": items.collect::<Vec<_>>(),
            "files": files.collect::<Vec<_>>(),
        })
    }

    fn measure(&self, path: &ProjectPath, entry: &mut Value) {
        if let Some(bytes) = self.revision.files().get(path) {
            entry["bytes"] = json!(bytes.len());
            entry["sha256"] = json!(hex_digest(bytes));
        }
    }
}

pub(crate) fn read_game(source: &dyn Source) -> Result<(Snapshot<'_>, GameManifest), EngineError> {
    let mut snapshot = Snapshot::new(source).map_err(|error| {
        from_scene(SceneError {
            file: error.file.clone(),
            ..unread_scene(error, INVALID_SCENE)
        })
    })?;
    let bytes = snapshot.read(&ProjectPath::parse(GAME)?)?;
    let text = std::str::from_utf8(&bytes).map_err(|cause| {
        let before = bytes.iter().take(cause.valid_up_to());
        let breaks = before.filter(|byte| **byte == b'\n').count();
        EngineError::project(
            "brick.invalid_manifest",
            format!("{GAME} is not UTF-8: {cause}."),
            "Save the file as UTF-8 text.",
        )
        .with_file(GAME)
        .with_line(u32::try_from(breaks + 1).unwrap_or(u32::MAX))
    })?;
    let game = GameManifest::parse(GAME, text)?;
    Ok((snapshot, game))
}

struct SnapshotScenes<'s, 'a> {
    snapshot: &'s mut Snapshot<'a>,
    open_root: &'s RefCell<String>,
    documents: BTreeSet<ProjectPath>,
}

impl SceneFiles for SnapshotScenes<'_, '_> {
    fn read(&mut self, path: &str, referenced_by: Option<&str>) -> Result<SceneFile, SceneError> {
        let missing = match referenced_by {
            Some(_) => "scene.prefab_not_found",
            None => INVALID_SCENE,
        };
        let file = ProjectPath::parse(path).map_err(|error| SceneError {
            file: None,
            ..unread_scene(error, missing)
        })?;
        let bytes = self
            .snapshot
            .read(&file)
            .map_err(|error| unread_scene(error, missing))?;
        match referenced_by {
            Some(user) => self.snapshot.record_use(user, path),
            None => *self.open_root.borrow_mut() = path.into(),
        }
        self.documents.insert(file);
        Ok(SceneFile {
            identity: path.into(),
            bytes,
        })
    }

    fn list(&mut self, directory: &str, suffix: &str) -> Result<Vec<String>, SceneError> {
        let listed = ProjectPath::parse(directory)
            .and_then(|directory| self.snapshot.list(&directory))
            .map_err(|error| unread_scene(error, INVALID_SCENE))?;
        Ok(listed
            .iter()
            .map(|path| path.as_str().to_owned())
            .filter(|path| path.ends_with(suffix))
            .collect())
    }
}

fn read_scenes(
    snapshot: &mut Snapshot<'_>,
    start_scene: Option<&str>,
    registry: Option<&TypeRegistry>,
    items: &Items,
) -> Result<BTreeSet<ProjectPath>, SceneError> {
    let open_root = RefCell::default();
    let mut named = BTreeSet::new();
    let mut files = SnapshotScenes {
        snapshot,
        open_root: &open_root,
        documents: BTreeSet::new(),
    };
    if let Some(start) = start_scene {
        files
            .resolve_start_scene(start)
            .and_then(|path| files.read(&path, None))
            .map_err(|error| SceneError {
                file: error.file.or_else(|| Some(GAME.into())),
                ..error
            })?;
    }
    validate_project_from(&mut files, start_scene, registry, |kind, id| {
        named.insert((open_root.borrow().clone(), format!("{kind}:{id}")));
        has(items, kind, id)
    })?;
    for (user, item) in named {
        files.snapshot.record_use(&user, &item);
    }
    Ok(files.documents)
}

fn has(items: &Items, kind: &str, id: &str) -> bool {
    match kind {
        "image" => items.image(id).is_some(),
        "sprite" => items.sprite(id).is_some(),
        "map" => items.map(id).is_some(),
        "mesh" => items.mesh(id).is_some(),
        "font" => items.font(id).is_some(),
        "clip" => items.clip(id).is_some(),
        _ => false,
    }
}

fn named_path<'a>(
    params: &'a Map<String, Value>,
    key: &str,
    hint: &str,
) -> Result<Option<&'a str>, EngineError> {
    match optional_non_null_str(params, key, INVALID_ARGS, hint)? {
        Some("") => Err(EngineError::usage(
            INVALID_ARGS,
            format!("Parameter {key:?} is empty."),
            hint,
        )),
        path => Ok(path),
    }
}

fn pack_read_error(file: &Path, cause: io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("The pack {file:?} could not be read: {cause}."),
        "Pass a pack that `eng asset pack` wrote.",
    )
    .with_file(file.display().to_string())
}

fn pack_reader(file: &Path) -> Result<io::Take<std::fs::File>, EngineError> {
    let cannot_read = |cause| pack_read_error(file, cause);
    let input = std::fs::File::open(file).map_err(cannot_read)?;
    let length = input.metadata().map_err(cannot_read)?.len();
    if length > Pack::MAX_BYTES {
        return Err(EngineError::project(
            "asset.invalid_pack",
            format!(
                "The pack size of {length} bytes exceeds the limit of {} bytes.",
                Pack::MAX_BYTES
            ),
            "Pass a pack that `eng asset pack` wrote.",
        )
        .with_file(file.display().to_string()));
    }
    Ok(input.take(Pack::MAX_BYTES + 1))
}

pub(crate) fn read_pack(file: &Path) -> Result<Vec<u8>, EngineError> {
    let mut bytes = Vec::new();
    pack_reader(file)?
        .read_to_end(&mut bytes)
        .map_err(|cause| pack_read_error(file, cause))?;
    Ok(bytes)
}

fn open_pack(file: &str) -> Result<Pack, EngineError> {
    Pack::open(read_pack(Path::new(file))?).map_err(|error| {
        AssetError {
            file: Some(error.file.unwrap_or_else(|| file.into())),
            ..error
        }
        .into()
    })
}

pub(crate) fn list(params: &Value) -> Result<Value, EngineError> {
    const HINT: &str = "Pass { \"path\"?: \"folder\" } or { \"pack\"?: \"file\" }, not both.";
    let params = expect_object(params, INVALID_ARGS, HINT)?;
    reject_unknown_keys(params, &["path", "pack"], INVALID_ARGS, HINT)?;
    let folder = named_path(params, "path", HINT)?;
    let project = match (folder, named_path(params, "pack", HINT)?) {
        (Some(_), Some(_)) => {
            return Err(EngineError::usage(
                INVALID_ARGS,
                "`path` and `pack` name two projects.",
                HINT,
            ));
        }
        (None, Some(pack)) => Project::open(&open_pack(pack)?, None)?,
        (folder, None) => Project::open(&open_folder(Path::new(folder.unwrap_or(".")))?, None)?,
    };
    Ok(project.listing())
}

#[cfg(unix)]
fn file_identity(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;

    let file = path.metadata()?;
    Ok((file.dev(), file.ino()))
}

#[cfg(not(unix))]
fn file_identity(path: &Path) -> io::Result<std::path::PathBuf> {
    path.canonicalize()
}

fn source_at_output<'a>(
    root: &Path,
    revision: &'a Revision,
    out: &Path,
) -> io::Result<Option<&'a str>> {
    let destination = match file_identity(out) {
        Ok(identity) => identity,
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(cause) => return Err(cause),
    };
    for source in revision.files().keys() {
        if file_identity(&root.join(source.as_str()))? == destination {
            return Ok(Some(source.as_str()));
        }
    }
    Ok(None)
}

fn is_new_or_pack(out: &Path) -> io::Result<bool> {
    let metadata = match out.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(cause) => return Err(cause),
    };
    if metadata.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    if !metadata.is_file() {
        return Ok(false);
    }
    let mut magic = [0; 8];
    match std::fs::File::open(out)?.read_exact(&mut magic) {
        Ok(()) => Ok(&magic == b"MARROWPK"),
        Err(cause) if cause.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(cause) => Err(cause),
    }
}

pub(crate) fn pack(params: &Value) -> Result<Value, EngineError> {
    pack_to(params, |_, out| Ok(PathBuf::from(out)))
}

pub(crate) fn pack_to(
    params: &Value,
    resolve_output: impl FnOnce(&Path, &str) -> Result<PathBuf, EngineError>,
) -> Result<Value, EngineError> {
    const HINT: &str = "Pass { \"out\": \"file\", \"path\"?: \"folder\" }.";
    let params = expect_object(params, INVALID_ARGS, HINT)?;
    reject_unknown_keys(params, &["out", "path"], INVALID_ARGS, HINT)?;
    let out = named_path(params, "out", HINT)?
        .ok_or_else(|| EngineError::usage(INVALID_ARGS, "`out` is missing.", HINT))?;
    let root = Path::new(named_path(params, "path", HINT)?.unwrap_or("."));
    let folder = open_folder(root)?;
    let output = resolve_output(root, out)?;
    let revision = Project::open(&folder, None)?.revision;
    let cannot_write = |cause: io::Error| {
        EngineError::io(
            "io.failed",
            format!("The pack could not be written: {cause}."),
            "Pass a file in `out` whose folder exists and can be written to.",
        )
        .with_file(out)
    };
    if let Some(source) = source_at_output(root, &revision, &output).map_err(cannot_write)? {
        return Err(EngineError::usage(
            INVALID_ARGS,
            format!("The pack output names the project source {source:?}."),
            "Choose an output file that the project does not use.",
        )
        .with_file(out));
    }
    if !is_new_or_pack(&output).map_err(cannot_write)? {
        return Err(EngineError::usage(
            INVALID_ARGS,
            "The output already exists and is not a regular pack file.",
            "Choose a new output path or an existing pack.",
        )
        .with_file(out));
    }
    let bytes = revision.pack();
    write_atomic(&output, &bytes).map_err(cannot_write)?;
    Ok(json!({
        "path": out,
        "digest": revision.digest(),
        "files": revision.files().len(),
        "bytes": bytes.len(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use rustix::io::Errno;
    use std::fs;
    use std::io::Write;

    #[cfg(unix)]
    #[test]
    fn a_pack_output_below_a_file_is_not_a_new_path() {
        let result = is_new_or_pack(Path::new("Cargo.toml/game.pack"));
        assert_eq!(
            result.as_ref().map_err(Errno::from_io_error),
            Err(Some(Errno::NOTDIR))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_pack_header_read_error_is_not_a_short_header() {
        let result = is_new_or_pack(Path::new("/proc/self/mem"));
        assert_eq!(
            result.as_ref().map_err(Errno::from_io_error),
            Err(Some(Errno::IO))
        );
    }

    #[test]
    fn a_full_pack_leaves_room_for_one_extra_byte() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("marrow-pack-limit-{}", std::process::id()));
        let mut file = fs::File::create_new(&path)?;
        file.write_all(b"MARROWPK")?;
        file.set_len(Pack::MAX_BYTES)?;
        drop(file);

        let reader = pack_reader(&path);
        fs::remove_file(path)?;
        let mut reader = reader?;
        assert_eq!(reader.limit(), Pack::MAX_BYTES + 1);
        let mut magic = [0; 8];
        reader.read_exact(&mut magic)?;
        assert_eq!(&magic, b"MARROWPK");
        Ok(())
    }
}
