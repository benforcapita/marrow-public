use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;

use eng_assets::{Content, Folder};
use eng_brick::{GameManifest, LinkedRuntime, NativeBrick, link};
use eng_control::recording::Recorded;
use eng_control::{
    EngineError, GameHost, Request, SessionHandle, capture::Picture, jsonrpc, mcp, png,
};
use eng_core::InspectValue;
use eng_scene::{
    ExpandedScene, FieldSpec, KindSchema, ResolvedValue, SceneFieldType, TypeRegistry,
    prepare_scene_startup,
};
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SCENE: &str = "scenes/arena.scene.json";
const PREFAB: &str = "prefabs/actor.prefab.json";
const GAME: &str = "start_scene = 'scenes/arena.scene.json'\n[bricks.probe]\nversion = '0.1.0'\n";

struct Actor(String);

fn inspect(actor: &Actor) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([("art".into(), InspectValue::String(actor.0.clone()))])
}

fn registry() -> Test<TypeRegistry> {
    let mut registry = TypeRegistry::new();
    registry.register::<Actor>(
        KindSchema {
            name: "actor".into(),
            fields: BTreeMap::from([(
                "art".into(),
                FieldSpec {
                    name: "art".into(),
                    field_type: SceneFieldType::String,
                    optional: false,
                    default: None,
                    target_kind: None,
                    asset: Some("sprite".into()),
                },
            )]),
        },
        |values| {
            let Some(ResolvedValue::String(id)) = values.get("art") else {
                return Err(eng_scene::SceneError::new(
                    "scene.invalid_format",
                    "Missing art.",
                    None,
                    None,
                    "Set art.",
                ));
            };
            Ok(Actor(id.clone()))
        },
        inspect,
    )?;
    Ok(registry)
}

fn prefab(id: &str) -> String {
    json!({"schema_version":1,"entities":[{"id":"a","kind":"actor","values":{"art":id}}]})
        .to_string()
}

fn manifest(frames: u32) -> Value {
    let sprite = json!({"image":"hero","x":0,"y":0,"width":1,"height":1,"frames":frames,"pivot_x":0,"pivot_y":0,"units_per_pixel":1.0});
    json!({"schema_version":1,"images":{"hero":"hero.png"},"sprites":{"run":sprite,"rest":sprite}})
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
        if !game.bricks().contains_key("probe") {
            return Err(EngineError::project(
                "reload.rebuild_needed",
                "Probe was replaced.",
                "Rebuild the program.",
            )
            .with_file("game.toml"));
        }
        let brick = NativeBrick::new(
            "probe/brick.toml",
            "name = \"probe\"\nversion = \"0.1.0\"\n[systems.paint]\nphase = \"draw\"\n",
            move |brick| {
                brick.draw("paint", || Ok(()));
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
        self.built.send(content).map_err(|error| {
            EngineError::io("io.failed", error.to_string(), "Keep the receiver.")
        })?;
        Ok(runtime)
    }

    fn forget_uploads(&mut self) -> Result<(), EngineError> {
        Ok(())
    }
}

fn picture(shade: u8) -> Vec<u8> {
    png::encode(&Picture {
        width: 2,
        height: 1,
        rgba: vec![shade; 8],
    })
}

fn shade(content: Content) -> Option<u8> {
    content.read().image("hero")?.rgba.first().copied()
}

struct Game {
    root: PathBuf,
    session: SessionHandle,
    content: Content,
    built: mpsc::Receiver<Content>,
}

impl Game {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-pr4-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("scenes"))?;
        fs::create_dir_all(root.join("prefabs"))?;
        fs::write(root.join("game.toml"), GAME)?;
        fs::write(root.join("assets.json"), manifest(2).to_string())?;
        fs::write(
            root.join(SCENE),
            r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":"prefabs/actor.prefab.json"}]}"#,
        )?;
        fs::write(root.join(PREFAB), prefab("run"))?;
        fs::write(root.join("hero.png"), picture(11))?;
        let (sender, built) = mpsc::channel();
        let host = Host {
            registry: registry()?,
            built: sender,
        };
        let recorded = Recorded::hosted(Box::new(host), Box::new(Folder::new(&root)?))?;
        Ok(Self {
            root,
            session: SessionHandle::start(recorded),
            content: built.try_recv()?,
            built,
        })
    }

    fn ask(&self, command: &str) -> Result<Value, EngineError> {
        self.session.dispatch(&Request::new(command, json!({})))
    }

    fn edit(&self, value: u8) -> Test {
        fs::write(self.root.join("hero.png"), picture(value))?;
        Ok(())
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.session.shutdown();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn pr4_reload_shows_from_the_next_tick() -> Test {
    let game = Game::new("tick")?;
    game.ask("step")?;
    game.edit(22)?;
    let answer = game.ask("reload")?;
    assert_eq!(answer["state"], "staged");
    assert_eq!(answer["from_tick"], 2);
    assert_eq!(shade(game.content), Some(11));
    game.ask("draw")?;
    assert_eq!(shade(game.content), Some(11));
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(22));
    Ok(())
}

#[test]
fn pr4_broken_file_keeps_the_old_revision() -> Test {
    let game = Game::new("broken")?;
    let old = game.ask("status")?["assets"]["published"].clone();
    fs::write(game.root.join("hero.png"), "broken")?;
    let error = game.ask("reload").err().ok_or("accepted a broken image")?;
    assert_eq!(error.code, "asset.invalid_data");
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(11));
    assert_eq!(game.ask("status")?["assets"]["published"], old);
    game.edit(44)?;
    assert_eq!(game.ask("reload")?["state"], "staged");
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(44));
    Ok(())
}

#[test]
fn pr4_reverted_edit_is_not_published() -> Test {
    let game = Game::new("revert")?;
    let first = game.ask("status")?["assets"].clone();
    game.edit(22)?;
    game.ask("reload")?;
    game.edit(11)?;
    assert_eq!(game.ask("reload")?["state"], "unchanged");
    game.ask("step")?;
    assert_eq!(game.ask("status")?["assets"], first);
    assert_eq!(shade(game.content), Some(11));
    Ok(())
}

#[test]
fn pr4_second_reload_replaces_a_staged_one() -> Test {
    let game = Game::new("twice")?;
    game.edit(22)?;
    game.ask("reload")?;
    game.edit(33)?;
    let last = game.ask("reload")?;
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(33));
    assert_eq!(game.ask("status")?["assets"]["published"], last["digest"]);
    Ok(())
}

#[test]
fn pr4_rejected_reload_keeps_the_staged_one() -> Test {
    let game = Game::new("reject")?;
    game.edit(22)?;
    let good = game.ask("reload")?;
    fs::write(game.root.join("assets.json"), "{")?;
    assert_eq!(
        game.ask("reload").map_err(|error| error.code),
        Err("asset.invalid_manifest".into())
    );
    assert_eq!(
        game.ask("status")?["assets"]["staged"]["digest"],
        good["digest"]
    );
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(22));
    Ok(())
}

#[test]
fn pr4_removed_item_or_lost_frame_needs_a_restart() -> Test {
    let game = Game::new("removed")?;
    let mut fewer = manifest(2);
    fewer["sprites"]
        .as_object_mut()
        .ok_or("sprites")?
        .remove("rest");
    for assets in [fewer, manifest(1)] {
        fs::write(game.root.join("assets.json"), assets.to_string())?;
        let response = game.ask("reload")?;
        assert_eq!(response["state"], "restart_needed");
        game.ask("step")?;
        assert_eq!(shade(game.content), Some(11));
    }
    Ok(())
}

#[test]
fn pr4_changed_prefab_needs_a_restart() -> Test {
    let game = Game::new("prefab")?;
    fs::write(game.root.join(PREFAB), prefab("rest"))?;
    let response = game.ask("reload")?;
    assert_eq!(response["state"], "restart_needed");
    game.ask("step")?;
    assert_eq!(game.ask("inspect")?["entities"][0]["values"]["art"], "run");
    Ok(())
}

#[test]
fn pr4_restart_starts_paused_at_tick_0() -> Test {
    let game = Game::new("restart")?;
    game.ask("step")?;
    fs::write(game.root.join(PREFAB), prefab("rest"))?;
    game.edit(33)?;
    let response = game
        .session
        .dispatch(&Request::new("reload", json!({"restart":true})))?;
    assert_eq!(response["state"], "restarted");
    assert_eq!(response["from_tick"], 0);
    let status = game.ask("status")?;
    assert_eq!(status["tick"], 0);
    assert_eq!(status["state"], "paused");
    assert_eq!(game.ask("inspect")?["entities"][0]["values"]["art"], "rest");
    let content = game.built.try_recv()?;
    game.ask("step")?;
    assert_eq!(shade(content), Some(33));
    Ok(())
}

#[test]
fn pr4_restart_that_fails_keeps_the_old_world() -> Test {
    let game = Game::new("bad-restart")?;
    game.ask("step")?;
    let old = game.ask("inspect")?;
    fs::write(game.root.join(PREFAB), prefab("missing"))?;
    assert_eq!(
        game.session
            .dispatch(&Request::new("reload", json!({"restart":true})))
            .map_err(|error| error.code),
        Err("asset.missing_reference".into())
    );
    assert_eq!(game.ask("inspect")?, old);
    Ok(())
}

#[test]
fn pr4_changed_brick_choice_needs_a_rebuild() -> Test {
    let game = Game::new("brick")?;
    fs::write(game.root.join("game.toml"), GAME.replace("probe", "other"))?;
    assert_eq!(game.ask("reload")?["state"], "restart_needed");
    assert_eq!(
        game.session
            .dispatch(&Request::new("reload", json!({"restart":true})))
            .map_err(|error| error.code),
        Err("reload.rebuild_needed".into())
    );
    Ok(())
}

#[test]
fn pr4_stock_session_has_no_game_to_reload() -> Test {
    let session = SessionHandle::start_empty()?;
    let error = session
        .dispatch(&Request::new("reload", json!({})))
        .err()
        .ok_or("stock session reloaded")?;
    assert_eq!(error.code, "reload.no_game");
    let error = session
        .dispatch(&Request::new("reload", json!({"restart":1})))
        .err()
        .ok_or("accepted a bad restart flag")?;
    assert_eq!(error.code, "reload.invalid_args");
    session.shutdown()?;
    Ok(())
}

#[test]
fn pr4_repeated_reload_of_the_same_files_is_unchanged() -> Test {
    let game = Game::new("repeat")?;
    assert_eq!(game.ask("reload")?["state"], "unchanged");
    assert_eq!(game.ask("reload")?["state"], "unchanged");
    game.edit(22)?;
    assert_eq!(game.ask("reload")?["state"], "staged");
    game.ask("step")?;
    assert_eq!(game.ask("reload")?["state"], "unchanged");
    Ok(())
}

#[test]
fn pr4_reload_answers_alike_on_jsonrpc_and_mcp() -> Test {
    let game = Game::new("ways")?;
    game.edit(22)?;
    let request = json!({"jsonrpc":"2.0","id":1,"method":"reload","params":{}});
    let mut output = Vec::new();
    jsonrpc::serve_reader_writer(
        Some(&game.session),
        format!("{request}\n").as_bytes(),
        &mut output,
        false,
    )?;
    let rpc: Value = serde_json::from_slice(&output)?;
    assert_eq!(rpc["result"]["state"], "staged");
    let tool = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"eng_reload","arguments":{}}});
    output.clear();
    mcp::serve_stdio(
        Some(&game.session),
        format!("{tool}\n").as_bytes(),
        &mut output,
    )?;
    let mcp_answer: Value = serde_json::from_slice(&output)?;
    assert_eq!(
        mcp_answer["result"]["structuredContent"]["digest"],
        rpc["result"]["digest"]
    );
    assert_eq!(mcp_answer["result"]["structuredContent"]["state"], "staged");
    Ok(())
}

#[test]
fn pr4_publish_refuses_a_lost_item_and_keeps_the_old_reader() -> Test {
    use eng_assets::{Image, Library, share};

    let mut library = Library::new();
    library.image(
        "hero",
        Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        },
    );
    let (content, mut publisher) = share(library.finish()?);
    let held = content.read();
    let empty = Library::new().finish()?;
    let removed = publisher
        .publish(empty)
        .err()
        .ok_or("published a revision without hero")?;
    assert_eq!(removed.id, "hero");
    assert!(content.read().image("hero").is_some());
    assert!(held.image("hero").is_some());
    let mut added = Library::new();
    added.image(
        "hero",
        Image {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        },
    );
    added.image(
        "tile",
        Image {
            width: 1,
            height: 1,
            rgba: vec![4, 5, 6, 255],
        },
    );
    publisher
        .publish(added.finish()?)
        .map_err(|removed| removed.id)?;
    assert!(content.read().image("tile").is_some());
    assert!(held.image("tile").is_none());
    Ok(())
}

#[test]
fn pr4_sprite_with_fewer_frames_is_not_published() -> Test {
    use eng_assets::{Image, Library, Sprite, share};

    let sprite = |frames| Sprite {
        image: "sheet".into(),
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        frames,
        pivot_x: 0,
        pivot_y: 0,
        units_per_pixel: 1.0,
    };
    let mut library = Library::new();
    library
        .image(
            "sheet",
            Image {
                width: 2,
                height: 1,
                rgba: vec![255; 8],
            },
        )
        .sprite("run", sprite(2));
    let (content, mut publisher) = share(library.finish()?);
    let mut fewer = Library::new();
    fewer
        .image(
            "sheet",
            Image {
                width: 2,
                height: 1,
                rgba: vec![255; 8],
            },
        )
        .sprite("run", sprite(1));
    let removed = publisher
        .publish(fewer.finish()?)
        .err()
        .ok_or("published fewer frames")?;
    assert_eq!(removed.kind, "sprite frame");
    assert_eq!(
        content.read().sprite("run").map(|item| item.frames),
        Some(2)
    );
    Ok(())
}
