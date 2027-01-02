use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use eng_assets::{
    AssetError, Content, Folder, LoadInputs, Pack, ProjectPath, Source, Stamp, Watch,
};
use eng_brick::{GameManifest, LinkedGame, LinkedRuntime, link};
use eng_control::recording::{HISTORY_FULL, Recorded};
use eng_control::{EngineError, GameHost};
use eng_core::{Entity, InspectValue, Me, SystemError, event};
use eng_gpu::{AdapterOverride, GpuAccess, Session};
use eng_scene::{
    ExpandedScene, FieldSpec, KindSchema, ResolvedValue, SceneError, SceneFieldType,
    StartupLoadError, TypeRegistry, prepare_scene_startup,
};
use render_retro::{self as renderer, DrawMap, DrawMesh, DrawSprite, DrawText, Light, View3d};

use crate::retro::{WHITE, behind, to_engine};

type Outcome = Result<(), SystemError>;
type Values = BTreeMap<String, ResolvedValue>;
type Inspected = BTreeMap<String, InspectValue>;

pub const NAME: &str = "gallery";
pub const WIDTH: u64 = 320;
pub const HEIGHT: u64 = 180;

#[derive(Debug, PartialEq)]
pub enum Files {
    Project(PathBuf),
    Pack(PathBuf),
}

impl Files {
    fn source(self) -> Result<Box<dyn Source>, EngineError> {
        match self {
            Self::Project(root) => Ok(Box::new(Folder::new(root)?)),
            Self::Pack(file) => {
                let mut bytes = Vec::new();
                pack_reader(&file)?
                    .read_to_end(&mut bytes)
                    .map_err(|cause| pack_read_error(&file, cause))?;
                Ok(Box::new(Pack::open(bytes)?))
            }
        }
    }
}

fn pack_read_error(file: &Path, cause: io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("The pack could not be read: {cause}."),
        "Pass a pack that `eng asset pack` wrote.",
    )
    .with_file(file.display().to_string())
}

fn pack_reader(file: &Path) -> Result<io::Take<File>, EngineError> {
    let cannot_read = |cause| pack_read_error(file, cause);
    let input = File::open(file).map_err(cannot_read)?;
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

event!(
    Advance for who { who: Entity }
);

struct Camera {
    y: f32,
    z: f32,
}

struct Room {
    map: String,
    x: f32,
    y: f32,
    z: f32,
}

struct Hero {
    sprite: String,
    x: f32,
    steps: u64,
}

struct Crate {
    mesh: String,
    x: f32,
    yaw: f32,
}

struct Sign {
    font: String,
    text: String,
}

impl Camera {
    fn read(values: &Values) -> Result<Self, SceneError> {
        Ok(Self {
            y: number(values, "y")?,
            z: number(values, "z")?,
        })
    }

    fn inspect(&self) -> Inspected {
        BTreeMap::from([
            ("y".into(), InspectValue::F32(self.y)),
            ("z".into(), InspectValue::F32(self.z)),
        ])
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(View3d {
            width: WIDTH,
            height: HEIGHT,
            x: 0.0,
            y: self.y,
            z: self.z,
            yaw: 0.0,
            pitch: 0.0,
            fov: 50.0,
            background: 0x1A1C_2CFF,
            ambient: 0x8088_98FF,
        });
        me.send(Light {
            yaw: 40.0,
            pitch: 40.0,
            color: 0xFFE8_C0FF,
        });
        Ok(())
    }
}

impl Room {
    fn read(values: &Values) -> Result<Self, SceneError> {
        Ok(Self {
            map: text(values, "map")?,
            x: number(values, "x")?,
            y: number(values, "y")?,
            z: number(values, "z")?,
        })
    }

    fn inspect(&self) -> Inspected {
        BTreeMap::from([
            ("map".into(), InspectValue::String(self.map.clone())),
            ("x".into(), InspectValue::F32(self.x)),
            ("y".into(), InspectValue::F32(self.y)),
            ("z".into(), InspectValue::F32(self.z)),
        ])
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(DrawMap {
            map: self.map.clone(),
            x: self.x,
            y: self.y,
            z: self.z,
            layer: 0,
        });
        Ok(())
    }
}

impl Hero {
    fn read(values: &Values) -> Result<Self, SceneError> {
        Ok(Self {
            sprite: text(values, "sprite")?,
            x: number(values, "x")?,
            steps: 0,
        })
    }

    fn inspect(&self) -> Inspected {
        BTreeMap::from([
            ("sprite".into(), InspectValue::String(self.sprite.clone())),
            ("steps".into(), InspectValue::U64(self.steps)),
            ("x".into(), InspectValue::F32(self.x)),
        ])
    }

    fn step(&mut self, _: &Advance, _: &mut Me) -> Outcome {
        self.steps += 1;
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(Advance { who: me.id() });
        me.send(DrawSprite {
            sprite: self.sprite.clone(),
            frame: self.steps / 6 % 6,
            x: self.x,
            y: 0.0,
            z: 0.0,
            layer: 0,
            flip: false,
            tint: WHITE,
        });
        Ok(())
    }
}

impl Crate {
    fn read(values: &Values) -> Result<Self, SceneError> {
        Ok(Self {
            mesh: text(values, "mesh")?,
            x: number(values, "x")?,
            yaw: 30.0,
        })
    }

    fn inspect(&self) -> Inspected {
        BTreeMap::from([
            ("mesh".into(), InspectValue::String(self.mesh.clone())),
            ("x".into(), InspectValue::F32(self.x)),
            ("yaw".into(), InspectValue::F32(self.yaw)),
        ])
    }

    fn turn(&mut self, _: &Advance, _: &mut Me) -> Outcome {
        self.yaw += 0.5;
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(Advance { who: me.id() });
        me.send(DrawMesh {
            mesh: self.mesh.clone(),
            x: self.x,
            y: 0.0,
            z: 0.0,
            yaw: self.yaw,
            pitch: 0.0,
            roll: 0.0,
            scale: 1.25,
            tint: WHITE,
        });
        Ok(())
    }
}

impl Sign {
    fn read(values: &Values) -> Result<Self, SceneError> {
        Ok(Self {
            font: text(values, "font")?,
            text: text(values, "text")?,
        })
    }

    fn inspect(&self) -> Inspected {
        BTreeMap::from([
            ("font".into(), InspectValue::String(self.font.clone())),
            ("text".into(), InspectValue::String(self.text.clone())),
        ])
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(DrawText {
            font: self.font.clone(),
            text: self.text.clone(),
            x: 8,
            y: 8,
            layer: 0,
            color: WHITE,
        });
        Ok(())
    }
}

fn wrong_field(name: &str, expected: &str) -> SceneError {
    SceneError::new(
        "scene.type_mismatch",
        format!("The field {name:?} is not {expected}."),
        None,
        Some(name.into()),
        "Give the field a value of the type that its kind declares.",
    )
}

fn number(values: &Values, name: &str) -> Result<f32, SceneError> {
    match values.get(name) {
        Some(ResolvedValue::F32(value)) => Ok(*value),
        _ => Err(wrong_field(name, "a number")),
    }
}

fn text(values: &Values, name: &str) -> Result<String, SceneError> {
    match values.get(name) {
        Some(ResolvedValue::String(value)) => Ok(value.clone()),
        _ => Err(wrong_field(name, "text")),
    }
}

#[derive(Clone, Copy)]
enum Field {
    Number,
    Text,
    Item(&'static str),
}

fn schema(name: &str, fields: &[(&str, Field)]) -> KindSchema {
    let spec = |(name, field): &(&str, Field)| {
        let (field_type, asset) = match field {
            Field::Number => (SceneFieldType::F32, None),
            Field::Text => (SceneFieldType::String, None),
            Field::Item(kind) => (SceneFieldType::String, Some((*kind).into())),
        };
        let spec = FieldSpec {
            name: (*name).into(),
            field_type,
            optional: false,
            default: None,
            target_kind: None,
            asset,
        };
        ((*name).into(), spec)
    };
    KindSchema {
        name: name.into(),
        fields: fields.iter().map(spec).collect(),
    }
}

pub fn registry() -> Result<TypeRegistry, SceneError> {
    use Field::{Item, Number, Text};
    let mut kinds = TypeRegistry::new();
    kinds.register(
        schema("camera", &[("y", Number), ("z", Number)]),
        Camera::read,
        Camera::inspect,
    )?;
    kinds.register(
        schema(
            "room",
            &[
                ("map", Item("map")),
                ("x", Number),
                ("y", Number),
                ("z", Number),
            ],
        ),
        Room::read,
        Room::inspect,
    )?;
    kinds.register(
        schema("hero", &[("sprite", Item("sprite")), ("x", Number)]),
        Hero::read,
        Hero::inspect,
    )?;
    kinds.register(
        schema("crate", &[("mesh", Item("mesh")), ("x", Number)]),
        Crate::read,
        Crate::inspect,
    )?;
    kinds.register(
        schema("sign", &[("font", Item("font")), ("text", Text)]),
        Sign::read,
        Sign::inspect,
    )?;
    Ok(kinds)
}

fn define(game: &mut LinkedGame) {
    game.entity("camera", |kind| {
        kind.uses(renderer::NAME)
            .inspect_with(Camera::inspect)
            .every_tick(Camera::show);
    });
    game.entity("room", |kind| {
        kind.uses(renderer::NAME)
            .inspect_with(Room::inspect)
            .every_tick(Room::show);
    });
    game.entity("hero", |kind| {
        kind.uses(renderer::NAME)
            .inspect_with(Hero::inspect)
            .on(Hero::step)
            .every_tick(Hero::show);
    });
    game.entity("crate", |kind| {
        kind.uses(renderer::NAME)
            .inspect_with(Crate::inspect)
            .on(Crate::turn)
            .every_tick(Crate::show);
    });
    game.entity("sign", |kind| {
        kind.uses(renderer::NAME)
            .inspect_with(Sign::inspect)
            .every_tick(Sign::show);
    });
}

struct Host {
    registry: TypeRegistry,
    access: GpuAccess,
}

impl GameHost for Host {
    fn registry(&self) -> &TypeRegistry {
        &self.registry
    }

    fn build(
        &mut self,
        game: &GameManifest,
        content: Content,
        scene: Option<ExpandedScene>,
    ) -> Result<LinkedRuntime, EngineError> {
        if let Some(other) = game.bricks().keys().find(|name| *name != renderer::NAME) {
            return Err(EngineError::project(
                "reload.rebuild_needed",
                format!("This program was built without the brick {other:?}."),
                format!("Remove it from game.toml, or link it in {NAME}.rs and build again."),
            )
            .with_file("game.toml"));
        }
        let mut linked = link(game, &[renderer::brick(&self.access, &content)?])?;
        define(&mut linked);
        let Some(scene) = scene else {
            return Ok(linked.initialize()?);
        };
        let (plan, startup) = prepare_scene_startup(scene, &self.registry)?;
        linked.with_startup_plan(plan);
        match startup.finish(linked.initialize()) {
            Ok((runtime, _)) => Ok(runtime),
            Err(StartupLoadError::Scene(error)) => Err(error.into()),
            Err(StartupLoadError::Runtime(error)) => Err(error.into()),
        }
    }

    fn forget_uploads(&mut self) -> Result<(), EngineError> {
        self.access.forget_uploads().map_err(to_engine)
    }
}

pub fn open(files: Files, adapter: AdapterOverride) -> Result<(Recorded, Session), EngineError> {
    let source = files.source()?;
    let (host, session) = host_session(adapter)?;
    Ok((Recorded::hosted(host, source)?, session))
}

const TICKS_BETWEEN_POLLS: u64 = 30;
const FAILED_POLLS_BEFORE_RELOAD: u32 = 2;
const FULL_HISTORY_IN_A_WINDOW: &str =
    "Close this window, then run play --watch again to start a new history.";
const SAVED_BEFORE_RESTART: &str =
    "An edited file needs a restart. This recording holds the run before it.";

#[derive(Default)]
struct Asked {
    inputs: LoadInputs,
    unresolved: Option<ProjectPath>,
}

#[derive(Clone, Default)]
struct LastLoad(Arc<Mutex<Asked>>);

impl LastLoad {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn forget(&self) {
        *self.asked() = Asked::default();
    }

    fn watch(&self, root: &Path) -> Result<Watch, AssetError> {
        Watch::new(Folder::new(root)?, &self.asked().inputs)
    }
}

struct AskedFolder {
    folder: Folder,
    last_load: LastLoad,
}

impl Source for AskedFolder {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        self.folder.read(path)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        let stamp = self.folder.stamp(path);
        let mut asked = self.last_load.asked();
        match stamp {
            Ok(stamp) => {
                asked.inputs.stamps.entry(path.clone()).or_insert(stamp);
            }
            Err(_) => asked.unresolved = Some(path.clone()),
        }
        stamp
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let names = self.folder.list(directory)?;
        self.last_load
            .asked()
            .inputs
            .directories
            .entry(directory.clone())
            .or_insert_with(|| names.clone());
        Ok(names)
    }
}

pub struct Watcher {
    root: PathBuf,
    last_load: LastLoad,
    watch: Watch,
    failed_polls: u32,
    recording: Option<PathBuf>,
    before_restart: Option<PathBuf>,
}

impl Watcher {
    fn start(root: PathBuf, host: Box<Host>) -> Result<(Recorded, Self), EngineError> {
        let last_load = LastLoad::default();
        let source = AskedFolder {
            folder: Folder::new(&root)?,
            last_load: last_load.clone(),
        };
        let game = Recorded::hosted(host, Box::new(source))?;
        let watch = last_load.watch(&root)?;
        let watcher = Self {
            root,
            last_load,
            watch,
            failed_polls: 0,
            recording: None,
            before_restart: None,
        };
        Ok((game, watcher))
    }

    pub fn recording(self, recording: Option<PathBuf>) -> Self {
        Self { recording, ..self }
    }

    pub fn follow(&mut self, game: &mut Recorded, problems: &mut impl Write) {
        let tick = game.runtime().tick().0;
        if !tick.is_multiple_of(TICKS_BETWEEN_POLLS) || !self.files_changed() {
            return;
        }
        if let Err(rejected) = self.reload(game, problems) {
            print_rejection(rejected, problems);
        }
        if let Ok(watch) = self.last_load.watch(&self.root) {
            self.watch = watch;
        }
    }

    fn files_changed(&mut self) -> bool {
        match self.watch.poll() {
            Ok(changed) => {
                self.failed_polls = 0;
                changed || self.unresolved_path_resolves()
            }
            Err(_) => {
                self.failed_polls += 1;
                self.failed_polls == FAILED_POLLS_BEFORE_RELOAD
            }
        }
    }

    fn unresolved_path_resolves(&self) -> bool {
        let asked = self.last_load.asked();
        asked.unresolved.as_ref().is_some_and(|path| {
            Folder::new(&self.root)
                .and_then(|folder| folder.stamp(path))
                .is_ok()
        })
    }

    fn reload(
        &mut self,
        game: &mut Recorded,
        problems: &mut impl Write,
    ) -> Result<(), EngineError> {
        self.last_load.forget();
        let answer = game.reload(false)?;
        if answer["state"] == "restart_needed" {
            self.save_before_restart(game, problems)?;
            self.last_load.forget();
            game.reload(true)?;
            self.before_restart = None;
        }
        Ok(())
    }

    fn save_before_restart(
        &mut self,
        game: &Recorded,
        problems: &mut impl Write,
    ) -> Result<(), EngineError> {
        let Some(recording) = &self.recording else {
            return Ok(());
        };
        let file = self
            .before_restart
            .get_or_insert_with(|| free_numbered_name(recording));
        let saved = game.record(file)?;
        let _ = writeln!(
            problems,
            "{}",
            serde_json::json!({ "recording": saved, "message": SAVED_BEFORE_RESTART })
        );
        Ok(())
    }
}

fn free_numbered_name(recording: &Path) -> PathBuf {
    let extension = recording.extension().unwrap_or_default();
    let mut number = 1;
    loop {
        let name = recording
            .with_extension(number.to_string())
            .with_added_extension(extension);
        if !name.exists() {
            return name;
        }
        number += 1;
    }
}

pub fn print_rejection(mut rejected: EngineError, problems: &mut impl Write) {
    if rejected.code == HISTORY_FULL {
        rejected.hint = FULL_HISTORY_IN_A_WINDOW.into();
    }
    let _ = writeln!(problems, "{}", serde_json::json!(rejected));
}

pub fn start(
    files: Files,
    watch: bool,
    access: &GpuAccess,
) -> Result<(Recorded, Option<Watcher>), EngineError> {
    let host = host(*access)?;
    match files {
        Files::Project(root) if watch => {
            let (game, watcher) = Watcher::start(root, host)?;
            Ok((game, Some(watcher)))
        }
        files => Ok((Recorded::hosted(host, files.source()?)?, None)),
    }
}

pub(crate) fn open_replay(
    file: &Path,
    files: Option<Files>,
    adapter: AdapterOverride,
) -> Result<(Recorded, Session), EngineError> {
    let (host, session) = host_session(adapter)?;
    let recorded = match files {
        Some(files) => Recorded::pinned_or(host, file, || files.source())?,
        None => Recorded::pinned(host, file)?,
    };
    Ok((recorded, session))
}

fn host(access: GpuAccess) -> Result<Box<Host>, EngineError> {
    Ok(Box::new(Host {
        registry: registry()?,
        access,
    }))
}

fn host_session(adapter: AdapterOverride) -> Result<(Box<Host>, Session), EngineError> {
    let session = behind(adapter)?;
    Ok((host(session.access())?, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_pack_leaves_room_for_one_extra_byte() -> Result<(), Box<dyn std::error::Error>> {
        let path =
            std::env::temp_dir().join(format!("marrow-gallery-limit-{}", std::process::id()));
        File::create_new(&path)?.set_len(Pack::MAX_BYTES)?;
        let reader = pack_reader(&path);
        std::fs::remove_file(path)?;
        assert_eq!(reader?.limit(), Pack::MAX_BYTES + 1);
        Ok(())
    }
}
