use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use eng_assets::{AssetError, Content, Folder, Pack, ProjectPath, Source, Stamp};
use eng_brick::{GameManifest, LinkedRuntime, NativeBrick, link};
use eng_control::capture::Picture;
use eng_control::recording::Recorded;
use eng_control::replay::{Order, replay};
use eng_control::{EngineError, GameHost, Request, SessionHandle, png};
use eng_core::{InspectValue, SystemError};
use eng_scene::{
    ExpandedScene, FieldSpec, KindSchema, ResolvedValue, SceneError, SceneFieldType, TypeRegistry,
    prepare_scene_startup,
};
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SCENE: &str = "scenes/arena.scene.json";
const PREFAB: &str = "prefabs/actor.prefab.json";
const WAV: &[u8] = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0";

struct Actor(String);

fn inspect(actor: &Actor) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([("art".into(), InspectValue::String(actor.0.clone()))])
}

fn registry() -> Result<TypeRegistry, SceneError> {
    let mut registry = TypeRegistry::new();
    let art = FieldSpec {
        name: "art".into(),
        field_type: SceneFieldType::String,
        optional: false,
        default: None,
        target_kind: None,
        asset: Some("sprite".into()),
    };
    registry.register::<Actor>(
        KindSchema {
            name: "actor".into(),
            fields: BTreeMap::from([("art".into(), art)]),
        },
        |values| match values.get("art") {
            Some(ResolvedValue::String(id)) => Ok(Actor(id.clone())),
            _ => Err(SceneError::new(
                "scene.invalid_format",
                "Missing art.",
                None,
                None,
                "Set art.",
            )),
        },
        inspect,
    )?;
    Ok(registry)
}

struct Host {
    registry: TypeRegistry,
    built: mpsc::Sender<Content>,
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
        let brick = NativeBrick::new(
            "probe/brick.toml",
            "name = 'probe'\nversion = '0.1.0'\n[systems.paint]\nphase = 'draw'",
            move |brick| {
                brick.draw("paint", move || {
                    let items = content.read();
                    let whole = items.sprite("run").is_some_and(|run| run.frames >= 2)
                        && items.image("hero").is_some()
                        && items.image("crate#texture").is_some()
                        && items.map("room").is_some()
                        && items.font("small").is_some()
                        && items.mesh("crate").is_some()
                        && items.clip("jump").is_some();
                    if whole {
                        Ok(())
                    } else {
                        Err(SystemError::new(
                            "render.unknown_content",
                            "An item is gone.",
                            "Keep every item.",
                        ))
                    }
                });
                Ok(())
            },
        )?;
        let mut linked = link(game, &[brick])?;
        linked.entity("actor", |kind| {
            kind.inspect_with(inspect);
        });
        if let Some(scene) = scene {
            let (plan, _) = prepare_scene_startup(scene, &self.registry)?;
            linked.with_startup_plan(plan);
        }
        let runtime = linked.initialize()?;
        let _ = self.built.send(content);
        Ok(runtime)
    }

    fn forget_uploads(&mut self) -> Result<(), EngineError> {
        Ok(())
    }
}

fn host() -> Test<(Box<Host>, mpsc::Receiver<Content>)> {
    let (built, contents) = mpsc::channel();
    let host = Host {
        registry: registry()?,
        built,
    };
    Ok((Box::new(host), contents))
}

fn picture(shade: u8) -> Vec<u8> {
    png::encode(&Picture {
        width: 10,
        height: 10,
        rgba: vec![shade; 400],
    })
}

fn manifest() -> Value {
    json!({
        "schema_version":1,
        "images":{"hero":"hero.png"},
        "sprites":{"run":{"image":"hero","x":0,"y":0,"width":1,"height":1,"frames":2,"pivot_x":0,"pivot_y":0,"units_per_pixel":1.0}},
        "maps":{"room":{"image":"hero","tile":1,"columns":1,"rows":1,"cells":[1],"units_per_pixel":1.0}},
        "fonts":{"small":{"image":"hero","cell_width":1,"cell_height":1,"columns":10}},
        "meshes":{"crate":"crate.gltf"},
        "clips":{"jump":"jump.wav"}
    })
}

fn model(textured: bool) -> Value {
    let mut model = json!({
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":72,"uri":"crate.bin"}],
        "bufferViews":[{"buffer":0,"byteLength":72,"byteStride":24}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"}
        ],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"material":0}]}],
        "materials":[{}],
        "nodes":[{"mesh":0}],
        "scenes":[{"nodes":[0]}]
    });
    if textured {
        model["accessors"] = json!([
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC2"}
        ]);
        model["meshes"] = json!([{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"material":0}]}]);
        model["images"] = json!([{"uri":"crate.png"}]);
        model["textures"] = json!([{"source":0}]);
        model["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}]);
    }
    model
}

struct Project {
    folder: PathBuf,
}

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let folder =
            std::env::temp_dir().join(format!("marrow-break-reload-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let project = Self { folder };
        fs::create_dir_all(project.root().join("scenes"))?;
        fs::create_dir_all(project.root().join("prefabs"))?;
        for name in Self::files() {
            project.write(name, project.original(name))?;
        }
        Ok(project)
    }

    fn files() -> [&'static str; 9] {
        [
            "game.toml",
            "assets.json",
            "hero.png",
            "crate.gltf",
            "crate.bin",
            "crate.png",
            "jump.wav",
            SCENE,
            PREFAB,
        ]
    }

    fn original(&self, name: &str) -> Vec<u8> {
        match name {
            "game.toml" => {
                format!("start_scene = \"{SCENE}\"\n\n[bricks.probe]\nversion = \"0.1.0\"\n").into()
            }
            "assets.json" => manifest().to_string().into(),
            "hero.png" => picture(11),
            "crate.png" => picture(12),
            "crate.gltf" => model(true).to_string().into(),
            "crate.bin" => [
                0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
            ]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
            "jump.wav" => WAV.to_vec(),
            SCENE => {
                json!({"schema_version":1,"prefabs":[{"id":"one","prefab":PREFAB}]}).to_string().into()
            }
            _ => json!({"schema_version":1,"entities":[{"id":"a","kind":"actor","values":{"art":"run"}}]})
                .to_string()
                .into(),
        }
    }

    fn root(&self) -> PathBuf {
        self.folder.join("game")
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> Test {
        Ok(fs::write(self.root().join(name), bytes)?)
    }

    fn shade(&self, shade: u8) -> Test {
        self.write("hero.png", picture(shade))
    }

    fn open(&self) -> Test<(Recorded, mpsc::Receiver<Content>)> {
        self.open_through(Box::new(Folder::new(self.root())?))
    }

    fn open_through(&self, source: Box<dyn Source>) -> Test<(Recorded, mpsc::Receiver<Content>)> {
        let (host, contents) = host()?;
        Ok((Recorded::hosted(host, source)?, contents))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn shown(content: Content) -> Option<u8> {
    content.read().image("hero")?.rgba.first().copied()
}

fn status(session: &SessionHandle) -> Test<Value> {
    Ok(session.dispatch(&Request::new("status", json!({})))?)
}

fn ask(session: &SessionHandle, command: &str) -> Result<Value, EngineError> {
    session.dispatch(&Request::new(command, json!({})))
}

fn assets_of(recording: &Path) -> Test<Value> {
    let text = fs::read_to_string(recording)?;
    let header = text.lines().next().ok_or("no header")?;
    Ok(serde_json::from_str::<Value>(header)?["assets"].take())
}

#[test]
fn a_file_saved_in_part_is_never_staged() -> Test {
    let project = Project::new("torn")?;
    let (mut game, contents) = project.open()?;
    let content = contents.try_recv()?;
    game.step()?;
    for name in Project::files() {
        let whole = project.original(name);
        let step = (whole.len() / 60).max(1);
        for end in (0..whole.len()).step_by(step) {
            project.write(name, &whole[..end])?;
            let answer = game.reload(false);
            let taken = answer.as_ref().is_ok_and(|answer| {
                answer["state"] == "staged"
                    || (name != "game.toml" && answer["state"] != "unchanged")
            });
            assert!(!taken, "{end} bytes of {name}: {answer:?}");
            game.step()?;
            game.draw()?;
            assert_eq!(shown(content), Some(11), "{end} bytes of {name}");
        }
        project.write(name, whole)?;
        assert_eq!(game.reload(false)?["state"], "unchanged", "{name}");
    }
    Ok(())
}

#[test]
fn no_command_between_two_drawings_of_a_tick_changes_the_second() -> Test {
    let project = Project::new("drawings")?;
    let (game, contents) = project.open()?;
    let content = contents.try_recv()?;
    let session = SessionHandle::start(game);
    ask(&session, "step")?;
    ask(&session, "draw")?;
    let first = content.read();
    let same = |what: &str| -> Test {
        ask(&session, "draw")?;
        assert!(Arc::ptr_eq(&first, &content.read()), "{what}");
        Ok(())
    };
    project.shade(22)?;
    assert_eq!(ask(&session, "reload")?["state"], "staged");
    same("a staged reload")?;
    project.shade(33)?;
    assert_eq!(ask(&session, "reload")?["state"], "staged");
    same("a second staged reload")?;
    project.write("hero.png", "broken")?;
    assert_eq!(
        ask(&session, "reload").err().map(|error| error.code),
        Some("asset.invalid_data".into())
    );
    same("a rejected reload")?;
    for command in ["status", "asset.list", "inspect"] {
        ask(&session, command)?;
        same(command)?;
    }
    let out = project.folder.join("run.jsonl");
    session.dispatch(&Request::new("record", json!({"out":out})))?;
    same("record")?;
    let refused = session.dispatch(&Request::new("reload", json!({"restart":true})));
    assert_eq!(
        refused.err().map(|error| error.code),
        Some("asset.invalid_data".into())
    );
    same("a failed restart")?;
    ask(&session, "step")?;
    assert_eq!(shown(content), Some(33));
    Ok(())
}

#[test]
fn no_way_of_taking_an_edit_back_publishes_it() -> Test {
    let project = Project::new("reverted")?;
    let (game, contents) = project.open()?;
    let content = contents.try_recv()?;
    let session = SessionHandle::start(game);
    let original = status(&session)?["assets"]["published"].take();
    let undo = |what: &str| -> Test {
        project.shade(11)?;
        project.write("assets.json", project.original("assets.json"))?;
        project.write(PREFAB, project.original(PREFAB))?;
        assert_eq!(ask(&session, "reload")?["state"], "unchanged", "{what}");
        assert_eq!(status(&session)?["assets"]["staged"], Value::Null, "{what}");
        ask(&session, "step")?;
        assert_eq!(shown(content), Some(11), "{what}");
        assert_eq!(status(&session)?["assets"]["published"], original, "{what}");
        Ok(())
    };
    project.shade(22)?;
    ask(&session, "reload")?;
    undo("one edit")?;
    project.shade(22)?;
    ask(&session, "reload")?;
    project.shade(33)?;
    ask(&session, "reload")?;
    undo("two edits")?;
    project.shade(22)?;
    ask(&session, "reload")?;
    project.write("hero.png", "broken")?;
    assert_eq!(
        ask(&session, "reload").err().map(|error| error.code),
        Some("asset.invalid_data".into())
    );
    undo("an edit and a broken one")?;
    project.shade(22)?;
    ask(&session, "reload")?;
    project.write(
        PREFAB,
        json!({"schema_version":1,"entities":[]}).to_string(),
    )?;
    assert_eq!(ask(&session, "reload")?["state"], "restart_needed");
    undo("an edit and one that needs a restart")?;
    project.shade(22)?;
    ask(&session, "reload")?;
    project.write("hero.png", "broken")?;
    let refused = session.dispatch(&Request::new("reload", json!({"restart":true})));
    assert_eq!(
        refused.err().map(|error| error.code),
        Some("asset.invalid_data".into())
    );
    undo("an edit and a failed restart")?;
    let out = project.folder.join("run.jsonl");
    session.dispatch(&Request::new("record", json!({"out":out})))?;
    assert_eq!(assets_of(&out)?, json!([{"from":0,"digest":original}]));
    Ok(())
}

#[test]
fn an_item_that_disappears_never_reaches_a_drawing() -> Test {
    let project = Project::new("removed")?;
    let (mut game, _contents) = project.open()?;
    game.step()?;
    let gone = |edit: &dyn Fn(&mut Value)| {
        let mut assets = manifest();
        edit(&mut assets);
        assets.to_string()
    };
    let remove = |assets: &mut Value, section: &str, id: &str| {
        if let Some(Value::Object(items)) = assets.get_mut(section) {
            items.remove(id);
        }
    };
    let edits: Vec<(&str, &str, String)> = vec![
        (
            "map",
            "assets.json",
            gone(&|assets| remove(assets, "maps", "room")),
        ),
        (
            "font",
            "assets.json",
            gone(&|assets| remove(assets, "fonts", "small")),
        ),
        (
            "mesh",
            "assets.json",
            gone(&|assets| remove(assets, "meshes", "crate")),
        ),
        (
            "clip",
            "assets.json",
            gone(&|assets| remove(assets, "clips", "jump")),
        ),
        (
            "frame",
            "assets.json",
            gone(&|assets| assets["sprites"]["run"]["frames"] = json!(1)),
        ),
        (
            "renamed image",
            "assets.json",
            gone(&|assets| {
                assets["images"] = json!({"other":"hero.png"});
                for (section, id) in [("sprites", "run"), ("maps", "room"), ("fonts", "small")] {
                    assets[section][id]["image"] = json!("other");
                }
            }),
        ),
        ("texture", "crate.gltf", model(false).to_string()),
    ];
    for (what, file, bytes) in edits {
        project.write(file, bytes)?;
        assert_eq!(game.reload(false)?["state"], "restart_needed", "{what}");
        game.step()?;
        game.draw()?;
        project.write(file, project.original(file))?;
        assert_eq!(game.reload(false)?["state"], "unchanged", "{what}");
    }
    fs::remove_file(project.root().join("assets.json"))?;
    assert_eq!(
        game.reload(false).err().map(|error| error.code),
        Some("asset.missing_reference".into())
    );
    game.step()?;
    game.draw()?;
    Ok(())
}

#[test]
fn a_sprite_that_an_entity_names_cannot_leave_with_the_manifest() -> Test {
    let project = Project::new("named")?;
    let (mut game, _contents) = project.open()?;
    let mut assets = manifest();
    assets["sprites"] = json!({});
    project.write("assets.json", assets.to_string())?;
    let refused = game.reload(false).err().ok_or("lost a named sprite")?;
    assert_eq!(refused.code, "asset.missing_reference");
    game.step()?;
    game.draw()?;
    Ok(())
}

#[test]
fn a_running_session_publishes_at_the_tick_it_answered() -> Test {
    let project = Project::new("running")?;
    let (game, contents) = project.open()?;
    let content = contents.try_recv()?;
    let session = SessionHandle::start(game);
    ask(&session, "resume")?;
    let mut expected = vec![json!(0)];
    for shade in [22, 33, 44] {
        project.shade(shade)?;
        let answer = ask(&session, "reload")?;
        assert_eq!(answer["state"], "staged");
        expected.push(answer["from_tick"].clone());
        let mut published = false;
        for _ in 0..10_000 {
            if status(&session)?["assets"]["published"] == answer["digest"] {
                published = true;
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(published, "never published");
        assert_eq!(shown(content), Some(shade));
    }
    ask(&session, "pause")?;
    let out = project.folder.join("run.jsonl");
    session.dispatch(&Request::new("record", json!({"out":out})))?;
    let recorded = assets_of(&out)?;
    let from: Vec<_> = recorded
        .as_array()
        .ok_or("no assets")?
        .iter()
        .map(|entry| entry["from"].clone())
        .collect();
    assert_eq!(from, expected);
    Ok(())
}

struct Counted {
    folder: Folder,
    questions: Arc<AtomicUsize>,
}

impl Source for Counted {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        self.questions.fetch_add(1, Ordering::Relaxed);
        Source::read(&self.folder, path)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        self.questions.fetch_add(1, Ordering::Relaxed);
        Source::stamp(&self.folder, path)
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        self.questions.fetch_add(1, Ordering::Relaxed);
        Source::list(&self.folder, directory)
    }
}

fn recorded(project: &Project) -> Test<PathBuf> {
    let out = project.folder.join("run.jsonl");
    let (mut game, _contents) = project.open()?;
    game.step()?;
    project.shade(22)?;
    game.reload(false)?;
    game.step()?;
    game.step()?;
    project.shade(33)?;
    game.reload(false)?;
    game.step()?;
    game.record(&out)?;
    Ok(out)
}

fn order(file: &Path, until: u64) -> Result<Order, EngineError> {
    Order::parse(&json!({"file":file,"until":until}))
}

#[test]
fn a_replay_asks_the_project_nothing() -> Test {
    let project = Project::new("silent")?;
    let recording = recorded(&project)?;
    project.shade(99)?;
    project.write(
        PREFAB,
        json!({"schema_version":1,"entities":[]}).to_string(),
    )?;
    let questions = Arc::new(AtomicUsize::new(0));
    let (mut game, contents) = project.open_through(Box::new(Counted {
        folder: Folder::new(project.root())?,
        questions: Arc::clone(&questions),
    }))?;
    let before = questions.load(Ordering::Relaxed);
    assert!(before > 0);
    let mut shades = Vec::new();
    replay(&mut game, None, &order(&recording, 0)?, || false)?;
    let content = contents.try_iter().last().ok_or("no world")?;
    shades.push(shown(content));
    for _ in 0..4 {
        game.step()?;
        game.draw()?;
        shades.push(shown(content));
    }
    assert_eq!(shades, [11, 11, 22, 22, 33].map(Some));
    assert_eq!(questions.load(Ordering::Relaxed), before);
    Ok(())
}

#[test]
fn a_replay_keeps_its_end_after_the_project_is_gone() -> Test {
    let project = Project::new("gone")?;
    let recording = recorded(&project)?;
    fs::remove_dir_all(project.root())?;
    let (host, _contents) = host()?;
    let mut game = Recorded::pinned(host, &recording)?;
    let end = replay(
        &mut game,
        None,
        &Order::parse(&json!({"file":recording}))?,
        || false,
    )?;
    assert_eq!((&end["tick"], &end["same_end"]), (&json!(4), &json!(true)));
    let again = project.folder.join("again.jsonl");
    game.record(&again)?;
    assert_eq!(fs::read(&again)?, fs::read(&recording)?);
    Ok(())
}

#[test]
fn a_restart_that_fails_during_a_replay_leaves_its_schedule() -> Test {
    let project = Project::new("schedule")?;
    let recording = recorded(&project)?;
    let (mut game, contents) = project.open()?;
    replay(&mut game, None, &order(&recording, 1)?, || false)?;
    let content = contents.try_iter().last().ok_or("no world")?;
    assert_eq!(shown(content), Some(11));
    project.write("hero.png", "broken")?;
    assert_eq!(
        game.reload(true).err().map(|error| error.code),
        Some("asset.invalid_data".into())
    );
    game.step()?;
    assert_eq!(shown(content), Some(22));
    game.step()?;
    game.step()?;
    assert_eq!(shown(content), Some(33));
    let again = project.folder.join("again.jsonl");
    game.record(&again)?;
    assert_eq!(fs::read(&again)?, fs::read(&recording)?);
    Ok(())
}

#[test]
fn a_pack_swapped_under_its_digest_name_is_refused() -> Test {
    let project = Project::new("swapped")?;
    let recording = recorded(&project)?;
    let assets = assets_of(&recording)?;
    let folder = recording.with_added_extension("assets");
    let pack = |index: usize| -> Test<PathBuf> {
        let digest = assets[index]["digest"].as_str().ok_or("no digest")?;
        Ok(folder.join(format!("{digest}.pack")))
    };
    let first = fs::read(pack(0)?)?;
    fs::write(pack(0)?, fs::read(pack(1)?)?)?;
    let (host, _contents) = host()?;
    assert_eq!(
        Recorded::pinned(host, &recording)
            .err()
            .map(|error| error.code),
        Some("replay.missing_revision".into())
    );
    fs::write(pack(0)?, first)?;
    assert!(Pack::open(fs::read(pack(0)?)?).is_ok());
    Ok(())
}

#[test]
fn a_staged_edit_shows_through_all_of_a_replay_without_assets() -> Test {
    let project = Project::new("older")?;
    let recording = project.folder.join("old.jsonl");
    fs::write(&recording, "{\"recording\":1}\n{\"end\":3}\n")?;
    let (mut game, contents) = project.open()?;
    let content = contents.try_recv()?;
    project.shade(22)?;
    let staged = game.reload(false)?;
    assert_eq!(staged["from_tick"], 1);
    for until in 1..=3 {
        if until == 1 {
            replay(&mut game, None, &order(&recording, 1)?, || false)?;
        } else {
            game.step()?;
        }
        assert_eq!(shown(content), Some(22), "tick {until}");
    }
    let out = project.folder.join("new.jsonl");
    game.record(&out)?;
    let assets = assets_of(&out)?;
    assert_eq!(assets[1], json!({"from":1,"digest":staged["digest"]}));
    Ok(())
}

#[test]
fn a_file_restored_with_its_old_time_is_still_compared_by_its_bytes() -> Test {
    let project = Project::new("times")?;
    let (mut game, contents) = project.open()?;
    let content = contents.try_recv()?;
    let hero = project.root().join("hero.png");
    let old = UNIX_EPOCH + Duration::from_secs(1000);
    for shade in [22, 33] {
        project.shade(shade)?;
        fs::File::options()
            .append(true)
            .open(&hero)?
            .set_modified(old)?;
        assert_eq!(game.reload(false)?["state"], "staged", "{shade}");
        game.step()?;
        assert_eq!(shown(content), Some(shade));
    }
    Ok(())
}
