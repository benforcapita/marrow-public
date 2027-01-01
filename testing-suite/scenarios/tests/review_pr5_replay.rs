use std::fs;
use std::path::{Path, PathBuf};

use eng_brick::{GameManifest, LinkedRuntime, NativeBrick, link};
use eng_control::recording::Recorded;
use eng_control::replay::{Order, replay};
use eng_control::{EngineError, GameHost, Request, SessionHandle, capture::Picture, png};
use eng_core::Tick;
use eng_scene::TypeRegistry;
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
struct Host(TypeRegistry);

impl GameHost for Host {
    fn registry(&self) -> &TypeRegistry {
        &self.0
    }

    fn build(
        &mut self,
        game: &GameManifest,
        _: eng_assets::Content,
        _: Option<eng_scene::ExpandedScene>,
    ) -> Result<LinkedRuntime, EngineError> {
        let brick = NativeBrick::new(
            "probe.toml",
            "name = \"probe\"\nversion = \"0.1.0\"\n",
            |_| Ok(()),
        )?;
        Ok(link(game, &[brick])?.initialize()?)
    }

    fn forget_uploads(&mut self) -> Result<(), EngineError> {
        Ok(())
    }
}

struct Fixture {
    root: PathBuf,
    project: PathBuf,
    recording: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-pr5-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("game");
        fs::create_dir_all(&project)?;
        fs::write(
            project.join("game.toml"),
            "[bricks.probe]\nversion = '0.1.0'\n",
        )?;
        fs::write(
            project.join("assets.json"),
            r#"{"schema_version":1,"images":{"hero":"hero.png"}}"#,
        )?;
        let fixture = Self {
            recording: root.join("run.jsonl"),
            root,
            project,
        };
        fixture.edit(11)?;
        Ok(fixture)
    }

    fn edit(&self, shade: u8) -> Test {
        fs::write(
            self.project.join("hero.png"),
            png::encode(&Picture {
                width: 1,
                height: 1,
                rgba: vec![shade, shade, shade, 255],
            }),
        )?;
        Ok(())
    }

    fn open(&self) -> Test<Recorded> {
        Ok(Recorded::hosted(
            Box::<Host>::default(),
            Box::new(eng_assets::Folder::new(&self.project)?),
        )?)
    }

    fn across_reload(tag: &str) -> Test<Self> {
        let fixture = Self::new(tag)?;
        let mut original = fixture.open()?;
        original.step()?;
        original.step()?;
        fixture.edit(22)?;
        original.reload(false)?;
        original.step()?;
        original.record(&fixture.recording)?;
        Ok(fixture)
    }

    fn assets(&self) -> Test<Value> {
        let text = fs::read_to_string(&self.recording)?;
        Ok(
            serde_json::from_str::<Value>(text.lines().next().ok_or("no header")?)?["assets"]
                .take(),
        )
    }

    fn pack(&self, index: usize) -> Test<PathBuf> {
        let digest = self.assets()?[index]["digest"]
            .as_str()
            .ok_or("digest")?
            .to_owned();
        Ok(self
            .recording
            .with_added_extension("assets")
            .join(format!("{digest}.pack")))
    }

    fn until(&self, game: &mut Recorded, tick: u64) -> Result<Value, EngineError> {
        replay(
            game,
            None,
            &Order::parse(&json!({"file": self.recording, "until": tick}))?,
            || false,
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn published(session: &SessionHandle) -> Test<Value> {
    Ok(session.dispatch(&Request::new("status", json!({})))?["assets"]["published"].take())
}

fn lines(path: &Path) -> Test<Vec<Value>> {
    Ok(fs::read_to_string(path)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

#[test]
fn pr5_recording_names_each_revision_it_used() -> Test {
    let fixture = Fixture::new("ticks")?;
    let mut game = fixture.open()?;
    let first = game.reload(false)?["digest"].take();
    for _ in 0..3 {
        game.step()?;
    }
    fixture.edit(22)?;
    let second = game.reload(false)?["digest"].take();
    game.step()?;
    game.record(&fixture.recording)?;
    assert_eq!(
        lines(&fixture.recording)?[0]["assets"],
        json!([{"from":0,"digest":first},{"from":4,"digest":second}])
    );
    for digest in [first, second] {
        let name = digest.as_str().ok_or("digest")?;
        let bytes = fs::read(
            fixture
                .recording
                .with_added_extension("assets")
                .join(format!("{name}.pack")),
        )?;
        eng_assets::Pack::open(bytes)?;
    }
    Ok(())
}

#[test]
fn pr5_staged_revision_is_not_recorded() -> Test {
    let fixture = Fixture::new("staged")?;
    let mut game = fixture.open()?;
    let first = game.reload(false)?["digest"].take();
    fixture.edit(22)?;
    assert_eq!(game.reload(false)?["state"], "staged");
    game.record(&fixture.recording)?;
    assert_eq!(
        lines(&fixture.recording)?[0]["assets"],
        json!([{"from":0,"digest":first}])
    );
    Ok(())
}

#[test]
fn pr5_replay_shows_the_recorded_content() -> Test {
    let fixture = Fixture::new("content")?;
    let mut original = fixture.open()?;
    let digest = original.reload(false)?["digest"].take();
    original.step()?;
    original.record(&fixture.recording)?;
    fixture.edit(22)?;
    let session = SessionHandle::start(fixture.open()?);
    assert_ne!(published(&session)?, digest);
    session.dispatch(&Request::new("replay", json!({"file": fixture.recording})))?;
    assert_eq!(published(&session)?, digest);
    session.shutdown()?;
    Ok(())
}

#[test]
fn pr5_replay_needs_no_project_files() -> Test {
    let fixture = Fixture::across_reload("deleted")?;
    fs::remove_dir_all(&fixture.project)?;
    let mut game = Recorded::pinned(Box::<Host>::default(), &fixture.recording)?;
    assert_eq!(game.runtime().tick(), Tick(0));
    fixture.until(&mut game, 1)?;
    game.step()?;
    game.step()?;
    let session = SessionHandle::start(game);
    assert_eq!(published(&session)?, fixture.assets()?[1]["digest"]);
    session.shutdown()?;
    Ok(())
}

#[test]
fn pr5_missing_and_altered_packs_stop_before_tick_one() -> Test {
    let fixture = Fixture::across_reload("missing")?;
    let mut game = fixture.open()?;
    let later = fixture.pack(1)?;
    fs::remove_file(&later)?;
    for replacement in [None, Some(fs::read(fixture.pack(0)?)?), Some(vec![0])] {
        if let Some(bytes) = replacement {
            fs::write(&later, bytes)?;
        }
        let error = fixture
            .until(&mut game, 1)
            .err()
            .ok_or("accepted a missing or altered pack")?;
        assert_eq!(error.code, "replay.missing_revision");
        assert_eq!(game.runtime().tick(), Tick(0));
    }
    Ok(())
}

#[test]
fn pr5_reload_during_a_pinned_replay_is_refused() -> Test {
    let fixture = Fixture::across_reload("pending")?;
    let mut game = fixture.open()?;
    fixture.until(&mut game, 1)?;
    fixture.edit(33)?;
    let error = game.reload(false).err().ok_or("reloaded during replay")?;
    assert_eq!(error.code, "reload.replay_pending");
    game.step()?;
    game.step()?;
    assert_eq!(game.reload(false)?["state"], "staged");
    Ok(())
}

#[test]
fn pr5_recording_a_replay_gives_the_same_bytes() -> Test {
    let fixture = Fixture::across_reload("same")?;
    let mut game = fixture.open()?;
    let order = Order::parse(&json!({"file": fixture.recording}))?;
    assert_eq!(replay(&mut game, None, &order, || false)?["same_end"], true);
    let again = fixture.root.join("again");
    game.record(&again)?;
    assert_eq!(fs::read(&fixture.recording)?, fs::read(&again)?);
    Ok(())
}

#[test]
fn pr5_recording_made_mid_replay_is_cut_at_its_tick() -> Test {
    let fixture = Fixture::across_reload("cut")?;
    let mut game = fixture.open()?;
    fixture.until(&mut game, 2)?;
    let cut = fixture.root.join("cut");
    game.record(&cut)?;
    let written = lines(&cut)?;
    assert_eq!(written[0]["assets"], json!([fixture.assets()?[0]]));
    assert_eq!(written.last().ok_or("no end")?["end"], 2);
    Ok(())
}

#[test]
fn pr5_failed_write_keeps_the_old_recording() -> Test {
    let fixture = Fixture::new("failure")?;
    let mut game = fixture.open()?;
    game.record(&fixture.recording)?;
    let old = fs::read(&fixture.recording)?;
    fixture.edit(22)?;
    let next = game.reload(false)?;
    game.step()?;
    let digest = next["digest"].as_str().ok_or("digest")?;
    let blocked = fixture
        .recording
        .with_added_extension("assets")
        .join(format!("{digest}.pack"));
    fs::create_dir(&blocked)?;
    let error = game
        .record(&fixture.recording)
        .err()
        .ok_or("recorded without the second pack")?;
    assert_eq!(error.code, "io.failed");
    assert_eq!(fs::read(&fixture.recording)?, old);
    Ok(())
}

fn padded_bin(tag: u8) -> Vec<u8> {
    let mut bin = [
        0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect::<Vec<_>>();
    bin.resize(220 << 20, tag);
    bin
}

fn write_mesh_project(project: &Path, tag: u8) -> Test {
    fs::write(project.join("crate.bin"), padded_bin(tag))?;
    fs::write(
        project.join("crate.gltf"),
        r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":72,"uri":"crate.bin"}],"bufferViews":[{"buffer":0,"byteLength":72,"byteStride":24}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}"#,
    )?;
    fs::write(
        project.join("assets.json"),
        r#"{"schema_version":1,"meshes":{"crate":"crate.gltf"}}"#,
    )?;
    Ok(())
}

#[test]
fn pr5_history_past_1_gib_is_refused() -> Test {
    let fixture = Fixture::new("history")?;
    write_mesh_project(&fixture.project, 1)?;
    let mut game = Recorded::hosted(
        Box::<Host>::default(),
        Box::new(eng_assets::Folder::new(&fixture.project)?),
    )?;
    for tag in 2..=4 {
        write_mesh_project(&fixture.project, tag)?;
        game.reload(false)?;
        game.step()?;
    }
    write_mesh_project(&fixture.project, 5)?;
    let error = game
        .reload(false)
        .err()
        .ok_or("accepted a fifth 220 MiB revision")?;
    assert_eq!(error.code, "reload.history_full");
    Ok(())
}

#[test]
fn pr5_game_without_files_records_as_before() -> Test {
    let fixture = Fixture::new("code-record")?;
    let brick = NativeBrick::new(
        "probe.toml",
        "name = \"probe\"\nversion = \"0.1.0\"\n",
        |_| Ok(()),
    )?;
    let manifest = GameManifest::parse("game.toml", "[bricks.probe]\nversion = \"0.1.0\"\n")?;
    let mut game = Recorded::new(link(&manifest, &[brick])?.initialize()?);
    game.step()?;
    game.record(&fixture.recording)?;
    let header: Value = serde_json::from_str(
        fs::read_to_string(&fixture.recording)?
            .lines()
            .next()
            .ok_or("no header")?,
    )?;
    assert!(header.get("assets").is_none());
    assert!(!fixture.recording.with_added_extension("assets").exists());
    Ok(())
}

#[test]
fn pr5_replay_shows_the_recorded_pictures() -> Test {
    use eng_gpu::AdapterOverride;
    use testing_suite::gallery::{self, Files};
    use testing_suite::retro;

    struct Pictures(PathBuf);
    impl Drop for Pictures {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let root =
        std::env::temp_dir().join(format!("marrow-review-pr5-pictures-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let held = Pictures(root.clone());
    let project = held.0.join("game");
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../projects/gallery");
    copy_tree(&shipped, &project)?;
    let recording = root.join("run.jsonl");
    let (mut game, session) = gallery::open(Files::Project(project.clone()), AdapterOverride::Auto)
        .map_err(|error| format!("{error:?}"))?;
    let mut camera = retro::camera(session);
    game.step()?;
    game.draw()?;
    let before = png::encode(&camera()?);
    fs::write(
        project.join("art/hero.png"),
        png::encode(&Picture {
            width: 96,
            height: 24,
            rgba: [255, 0, 0, 255].repeat(96 * 24),
        }),
    )?;
    assert_eq!(game.reload(false)?["from_tick"], 2);
    game.step()?;
    game.draw()?;
    let after = png::encode(&camera()?);
    assert_ne!(before, after);
    game.record(&recording)?;
    let entities = game.runtime().inspect()?;
    drop(camera);
    drop(game);
    let (mut edited, session) =
        gallery::open(Files::Project(project.clone()), AdapterOverride::Auto)
            .map_err(|error| format!("{error:?}"))?;
    fs::remove_dir_all(&project)?;
    let order = Order::parse(&json!({"file": recording, "until": 1}))?;
    replay(&mut edited, None, &order, || false)?;
    let mut camera = retro::camera(session);
    edited.draw()?;
    assert_eq!(png::encode(&camera()?), before);
    edited.step()?;
    assert_eq!(edited.runtime().inspect()?, entities);
    edited.draw()?;
    assert_eq!(png::encode(&camera()?), after);
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Test {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[test]
fn pr5_game_built_in_code_refuses_assets() -> Test {
    let fixture = Fixture::across_reload("code")?;
    let brick = NativeBrick::new(
        "probe.toml",
        "name = \"probe\"\nversion = \"0.1.0\"\n",
        |_| Ok(()),
    )?;
    let manifest = GameManifest::parse("game.toml", "[bricks.probe]\nversion = \"0.1.0\"\n")?;
    let mut game = Recorded::new(link(&manifest, &[brick])?.initialize()?);
    let order = Order::parse(&json!({"file": fixture.recording}))?;
    assert_eq!(
        replay(&mut game, None, &order, || false).map_err(|error| error.code),
        Err("replay.invalid_file".into())
    );
    Ok(())
}
