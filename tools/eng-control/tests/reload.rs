use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};

use eng_assets::{Content, Folder};
use eng_brick::{GameManifest, LinkedRuntime, NativeBrick, link};
use eng_control::{
    EngineError, GameHost, Request, SessionHandle, capture::Picture, png, recording::Recorded,
};
use eng_core::{InspectValue, SystemError};
use eng_scene::{
    ExpandedScene, FieldSpec, KindSchema, ResolvedValue, SceneFieldType, TypeRegistry,
    prepare_scene_startup,
};
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SCENE: &str = "scenes/arena.scene.json";
const PREFAB: &str = "prefabs/actor.prefab.json";
const GAME: &str =
    "start_scene = '.\\scenes\\arena.scene.json'\n[bricks.probe]\nversion = '0.1.0'\n";

struct Actor(String);

fn inspect(actor: &Actor) -> BTreeMap<String, InspectValue> {
    BTreeMap::from([("art".into(), InspectValue::String(actor.0.clone()))])
}

fn registry() -> Test<TypeRegistry> {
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
    forgotten: Arc<AtomicUsize>,
    fail_forget: Arc<AtomicBool>,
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
            r#"
name = "probe"
version = "0.1.0"
[systems.paint]
phase = "draw"
"#,
            move |brick| {
                brick.draw("paint", move || {
                    if shade(content) == Some(0) {
                        return Err(SystemError::new(
                            "draw.failed",
                            "Black image.",
                            "Replace the image.",
                        ));
                    }
                    Ok(())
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
        self.built
            .send(content)
            .map_err(|e| EngineError::io("io.failed", e.to_string(), "Keep the receiver open."))?;
        Ok(runtime)
    }

    fn forget_uploads(&mut self) -> Result<(), EngineError> {
        if self.fail_forget.load(Ordering::SeqCst) {
            return Err(EngineError::io(
                "io.failed",
                "Could not clear uploads.",
                "Restart the game.",
            ));
        }
        self.forgotten.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn shade(content: Content) -> Option<u8> {
    content.read().image("hero")?.rgba.first().copied()
}

fn picture(shade: u8) -> Vec<u8> {
    png::encode(&Picture {
        width: 2,
        height: 1,
        rgba: vec![shade; 8],
    })
}

struct Game {
    root: PathBuf,
    session: SessionHandle,
    content: Content,
    built: mpsc::Receiver<Content>,
    forgotten: Arc<AtomicUsize>,
    fail_forget: Arc<AtomicBool>,
}

impl Game {
    fn new(tag: &str) -> Test<Self> {
        let root = std::env::temp_dir().join(format!("marrow-reload-{}-{tag}", std::process::id()));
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
        let forgotten = Arc::new(AtomicUsize::new(0));
        let fail_forget = Arc::new(AtomicBool::new(false));
        let host = Host {
            fail_forget: fail_forget.clone(),
            registry: registry()?,
            built: sender,
            forgotten: forgotten.clone(),
        };
        let recorded = Recorded::hosted(Box::new(host), Box::new(Folder::new(&root)?))?;
        Ok(Self {
            root,
            session: SessionHandle::start(recorded),
            content: built.try_recv()?,
            built,
            forgotten,
            fail_forget,
        })
    }

    fn ask(&self, command: &str) -> Result<Value, EngineError> {
        self.session.dispatch(&Request::new(command, json!({})))
    }

    fn restart(&self) -> Result<Value, EngineError> {
        self.session
            .dispatch(&Request::new("reload", json!({"restart":true})))
    }

    fn assets(&self) -> Test<Value> {
        Ok(self.ask("status")?["assets"].take())
    }

    fn edit(&self, value: u8) -> Test {
        fs::write(self.root.join("hero.png"), picture(value))?;
        Ok(())
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_reload_shows_from_the_next_tick() -> Test {
    let game = Game::new("tick")?;
    game.ask("step")?;
    game.ask("draw")?;
    game.edit(22)?;
    let before = game.ask("asset.list")?;
    let answer = game.ask("reload")?;
    game.ask("draw")?;
    assert_eq!(shade(game.content), Some(11));
    assert_eq!(answer["state"], "staged");
    assert_eq!(
        answer["changed"],
        json!([{"kind":"image","id":"hero","files":["hero.png"],"affects":[SCENE]}])
    );
    assert_eq!(
        game.assets()?,
        json!({"published":before["digest"],"staged":{"digest":answer["digest"],"from_tick":2},"rejected":null})
    );
    assert_eq!(game.ask("asset.list")?, before);
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(22));
    assert_eq!(game.ask("asset.list")?["digest"], answer["digest"]);
    assert_ne!(answer["digest"], before["digest"]);
    assert_eq!(
        game.assets()?,
        json!({"published":answer["digest"],"staged":null,"rejected":null})
    );
    assert_eq!(answer["from_tick"], 2);
    Ok(())
}

#[test]
fn a_broken_file_keeps_the_old_revision() -> Test {
    let game = Game::new("broken")?;
    let old = game.assets()?["published"].take();
    fs::write(game.root.join("hero.png"), "broken")?;
    let error = game.ask("reload").err().ok_or("accepted bad image")?;
    assert_eq!(error.code, "asset.invalid_data");
    assert_eq!(error.file(), Some("hero.png"));
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(11));
    assert_eq!(
        game.assets()?,
        json!({"published":old,"staged":null,"rejected":error})
    );
    game.edit(44)?;
    assert_eq!(game.ask("reload")?["state"], "staged");
    assert_eq!(game.assets()?["rejected"], Value::Null);
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(44));
    Ok(())
}

#[test]
fn a_second_reload_replaces_a_staged_one() -> Test {
    let game = Game::new("twice")?;
    game.edit(22)?;
    game.ask("reload")?;
    game.edit(33)?;
    let last = game.ask("reload")?;
    assert_eq!(game.assets()?["staged"]["digest"], last["digest"]);
    assert_eq!(shade(game.content), Some(11));
    game.edit(44)?;
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(33));
    assert_eq!(game.assets()?["published"], last["digest"]);
    Ok(())
}

#[test]
fn a_reverted_edit_is_not_published() -> Test {
    let game = Game::new("revert")?;
    let first = game.assets()?;
    game.edit(22)?;
    game.ask("reload")?;
    game.edit(11)?;
    assert_eq!(
        game.ask("reload")?,
        json!({"state":"unchanged","digest":first["published"],"changed":[]})
    );
    game.ask("step")?;
    assert_eq!(game.assets()?, first);
    assert_eq!(shade(game.content), Some(11));
    assert_eq!(game.forgotten.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn a_rejected_reload_keeps_the_staged_one() -> Test {
    let game = Game::new("reject")?;
    game.edit(22)?;
    let good = game.ask("reload")?;
    fs::write(game.root.join("assets.json"), "{")?;
    assert_eq!(
        game.ask("reload").map_err(|e| e.code),
        Err("asset.invalid_manifest".into())
    );
    assert_eq!(game.assets()?["staged"]["digest"], good["digest"]);
    assert_eq!(game.assets()?["rejected"]["line"], 1);
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(22));
    assert_eq!(game.assets()?["published"], good["digest"]);
    Ok(())
}

#[test]
fn a_removed_item_or_lost_frame_needs_a_restart() -> Test {
    let game = Game::new("removed")?;
    let mut fewer = manifest(2);
    fewer["sprites"]
        .as_object_mut()
        .ok_or("missing sprites")?
        .remove("rest");
    game.edit(22)?;
    game.ask("reload")?;
    for assets in [fewer, manifest(1)] {
        fs::write(game.root.join("assets.json"), assets.to_string())?;
        let response = game.ask("reload")?;
        assert_eq!(response["state"], "restart_needed");
        assert!(
            response["reasons"][0]
                .as_str()
                .is_some_and(|s| s.contains("rest"))
        );
        assert_eq!(game.assets()?["staged"], Value::Null);
        game.ask("step")?;
        assert_eq!(shade(game.content), Some(11));
    }
    assert_eq!(game.restart()?["state"], "restarted");
    assert_eq!(
        game.built
            .try_recv()?
            .read()
            .sprite("run")
            .map(|s| s.frames),
        Some(1)
    );
    Ok(())
}

#[test]
fn a_changed_prefab_needs_a_restart() -> Test {
    let game = Game::new("prefab")?;
    fs::write(game.root.join("prefabs/unused.prefab.json"), prefab("run"))?;
    assert_eq!(game.ask("reload")?["state"], "staged");
    game.ask("step")?;
    fs::write(game.root.join(PREFAB), prefab("rest"))?;
    let response = game.ask("reload")?;
    assert_eq!(response["state"], "restart_needed");
    assert!(
        response["reasons"][0]
            .as_str()
            .is_some_and(|s| s.contains(PREFAB))
    );
    game.ask("step")?;
    assert_eq!(game.ask("inspect")?["entities"][0]["values"]["art"], "run");
    fs::write(game.root.join(PREFAB), prefab("run"))?;
    fs::write(
        game.root.join(SCENE),
        r#"{"schema_version":1,"entities":[]}"#,
    )?;
    assert_eq!(game.ask("reload")?["state"], "restart_needed");
    Ok(())
}

#[test]
fn a_restart_starts_paused_at_tick_0() -> Test {
    let game = Game::new("restart")?;
    game.ask("step")?;
    game.edit(22)?;
    game.ask("reload")?;
    fs::write(game.root.join(PREFAB), prefab("rest"))?;
    game.edit(33)?;
    let response = game.restart()?;
    assert_eq!(response["state"], "restarted");
    assert_eq!(response["from_tick"], 0);
    let status = game.ask("status")?;
    assert_eq!(status["tick"], 0);
    assert_eq!(status["state"], "paused");
    assert_eq!(
        status["assets"],
        json!({"published":response["digest"],"staged":null,"rejected":null})
    );
    assert_eq!(game.ask("inspect")?["entities"][0]["values"]["art"], "rest");
    let content = game.built.try_recv()?;
    game.ask("step")?;
    assert_eq!(shade(content), Some(33));
    Ok(())
}

#[test]
fn a_restart_that_fails_keeps_the_old_world() -> Test {
    let game = Game::new("bad-restart")?;
    game.ask("step")?;
    let old = game.ask("inspect")?;
    game.edit(22)?;
    game.ask("reload")?;
    fs::write(game.root.join(PREFAB), prefab("missing"))?;
    assert_eq!(
        game.restart().map_err(|e| e.code),
        Err("asset.missing_reference".into())
    );
    assert_eq!(game.ask("inspect")?, old);
    game.ask("step")?;
    assert_eq!(shade(game.content), Some(22));
    Ok(())
}

#[test]
fn publishing_and_restarting_forget_uploads() -> Test {
    let game = Game::new("uploads")?;
    game.edit(22)?;
    game.ask("reload")?;
    assert_eq!(game.forgotten.load(Ordering::SeqCst), 0);
    game.ask("step")?;
    game.ask("step")?;
    assert_eq!(game.forgotten.load(Ordering::SeqCst), 1);
    game.restart()?;
    assert_eq!(game.forgotten.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn a_changed_brick_choice_needs_a_rebuild() -> Test {
    let game = Game::new("brick")?;
    game.ask("step")?;
    fs::write(game.root.join("game.toml"), GAME.replace("probe", "other"))?;
    assert_eq!(game.ask("reload")?["state"], "restart_needed");
    assert_eq!(
        game.restart().map_err(|e| e.code),
        Err("reload.rebuild_needed".into())
    );
    assert_eq!(game.assets()?["rejected"]["file"], "game.toml");
    assert_eq!(game.ask("status")?["tick"], 1);
    game.ask("draw")?;
    Ok(())
}

#[test]
fn stock_eng_has_no_game_to_reload() -> Test {
    let session = SessionHandle::start_empty()?;
    assert!(
        session
            .dispatch(&Request::new("status", json!({})))?
            .get("assets")
            .is_none()
    );
    for params in [json!({}), json!({"restart":true}), json!({"restart":false})] {
        let request = Request::new("reload", params);
        for result in [
            eng_control::dispatch_offline(&request),
            session.dispatch(&request),
        ] {
            let error = result.err().ok_or("stock game reloaded")?;
            assert_eq!(error.code, "reload.no_game");
            assert_eq!(error.jsonrpc_code(), -32002);
        }
    }
    for params in [
        json!({"restart":null}),
        json!({"restart":1}),
        json!({"path":"."}),
        json!([]),
    ] {
        let request = Request::new("reload", params);
        for result in [
            eng_control::dispatch_offline(&request),
            session.dispatch(&request),
        ] {
            let error = result.err().ok_or("accepted bad arguments")?;
            assert_eq!(error.code, "reload.invalid_args");
            assert_eq!(error.jsonrpc_code(), -32602);
        }
    }
    assert_eq!(
        eng_control::command_input_schema("reload"),
        json!({"type":"object","properties":{"restart":{"type":"boolean"}},"additionalProperties":false})
    );
    assert!(
        eng_control::command_specs()
            .iter()
            .any(|c| c.name == "reload" && c.valid_states == ["paused", "running", "failed"])
    );
    Ok(())
}

#[test]
fn reload_names_the_failure_that_requires_a_restart() -> Test {
    let game = Game::new("stopped")?;
    game.edit(0)?;
    game.ask("reload")?;
    game.ask("step")?;
    let failure = game.ask("draw").err().ok_or("black image drew")?;
    assert_eq!(failure.code, "runtime.system_failed");
    for shade in [22, 0] {
        game.edit(shade)?;
        let answer = game.ask("reload")?;
        assert_eq!(answer["state"], "restart_needed");
        let reason = answer["reasons"][0].as_str().ok_or("missing reason")?;
        assert!(reason.contains(&failure.code));
        assert!(reason.contains("Black image."));
        assert!(answer.get("from_tick").is_none());
        assert_eq!(game.assets()?["staged"], Value::Null);
    }
    Ok(())
}

#[test]
fn replay_matches_a_draw_failure_after_reload_with_or_without_frames() -> Test {
    let game = Game::new("replay-draw")?;
    game.ask("step")?;
    game.ask("draw")?;
    game.edit(0)?;
    assert_eq!(game.ask("reload")?["from_tick"], 2);
    game.ask("step")?;
    assert_eq!(
        game.ask("draw").map_err(|e| e.code),
        Err("runtime.system_failed".into())
    );
    let file = game.root.join("run.jsonl");
    game.session
        .dispatch(&Request::new("record", json!({"out":file})))?;
    game.edit(11)?;
    game.restart()?;
    let plain = game
        .session
        .dispatch(&Request::new("replay", json!({"file":file})));

    let (built, _receiver) = mpsc::channel();
    let host = Host {
        registry: registry()?,
        built,
        forgotten: Arc::default(),
        fail_forget: Arc::default(),
    };
    let framed = SessionHandle::start_with_pictures(
        Recorded::pinned(Box::new(host), &file)?,
        Box::new(|| Err(EngineError::io("io.failed", "No picture.", "Fix the draw."))),
    );
    let out = game.root.join("shots");
    let shot = framed.dispatch(&Request::new(
        "replay",
        json!({"file":file,"frames":[2],"out":out}),
    ));
    let expected = json!({"tick":2,"same_end":true,"failed":"runtime.system_failed"});
    assert_eq!(
        [plain.map_err(|e| e.code), shot.map_err(|e| e.code)],
        [Ok(expected.clone()), Ok(expected)]
    );
    assert!(!out.join("frame-000002.png").exists());
    assert_eq!(game.ask("status")?["state"], "failed");
    Ok(())
}

#[test]
fn live_pack_succeeds_after_a_draw_failure() -> Test {
    let game = Game::new("pack-failed")?;
    game.edit(0)?;
    game.ask("reload")?;
    game.ask("step")?;
    assert_eq!(
        game.ask("draw").map_err(|e| e.code),
        Err("runtime.system_failed".into())
    );
    assert_eq!(game.ask("status")?["state"], "failed");
    let out = game.root.join("game.pack");
    let packed = game.session.dispatch(&Request::new(
        "asset.pack",
        json!({ "path": game.root, "out": out }),
    ))?;
    assert_eq!(
        packed["digest"],
        eng_control::sha256::hex_digest(&fs::read(out)?)
    );
    Ok(())
}

#[test]
fn a_failed_game_can_restart_but_a_running_game_must_pause() -> Test {
    let game = Game::new("failed")?;
    game.edit(0)?;
    game.ask("reload")?;
    game.ask("step")?;
    assert_eq!(
        game.ask("draw").map_err(|e| e.code),
        Err("runtime.system_failed".into())
    );
    assert_eq!(game.ask("status")?["state"], "failed");
    game.edit(1)?;
    assert_eq!(game.ask("reload")?["state"], "restart_needed");
    game.restart()?;
    let status = game.ask("status")?;
    assert_eq!(status["state"], "paused");
    assert_eq!(status["failed"], false);
    assert!(status.get("error").is_none());
    game.ask("resume")?;
    assert_eq!(
        game.restart().map_err(|e| e.code),
        Err("session.invalid_state".into())
    );
    assert_eq!(game.ask("reload")?["state"], "unchanged");
    game.ask("pause")?;
    Ok(())
}

#[test]
fn a_restart_releases_old_items_after_the_last_reader() -> Test {
    let game = Game::new("release")?;
    let reader = game.content.read();
    let old = Arc::downgrade(&reader);
    game.restart()?;
    assert_eq!(reader.image("hero").map(|image| image.rgba[0]), Some(11));
    drop(reader);
    assert!(old.upgrade().is_none());
    Ok(())
}

#[test]
fn changed_items_name_manifest_edits_and_the_scenes_they_affect() -> Test {
    let game = Game::new("changes")?;
    let mut assets = manifest(2);
    assets["images"]["sheet"] = json!("sheet.png");
    assets["sprites"]["run"]["pivot_y"] = json!(1);
    assets["maps"] = json!({"tiles":{"image":"hero","tile":1,"columns":1,"rows":1,"cells":[1],"units_per_pixel":1.0}});
    assets["fonts"] =
        json!({"small":{"image":"sheet","cell_width":1,"cell_height":1,"columns":10}});
    fs::write(
        game.root.join("sheet.png"),
        png::encode(&Picture {
            width: 10,
            height: 10,
            rgba: vec![11; 400],
        }),
    )?;
    fs::write(game.root.join("assets.json"), assets.to_string())?;
    assert_eq!(
        game.ask("reload")?["changed"],
        json!([
            {"kind":"font","id":"small","files":["assets.json"],"affects":[]},
            {"kind":"image","id":"sheet","files":["sheet.png"],"affects":[]},
            {"kind":"map","id":"tiles","files":["assets.json"],"affects":[]},
            {"kind":"sprite","id":"run","files":["assets.json"],"affects":[SCENE]}
        ])
    );
    game.ask("step")?;
    assets["images"]["copy"] = json!("hero.png");
    fs::write(game.root.join("assets.json"), assets.to_string())?;
    assert_eq!(
        game.ask("reload")?["changed"],
        json!([
            {"kind":"image","id":"copy","files":["hero.png"],"affects":[]}
        ])
    );
    Ok(())
}

#[test]
fn a_failed_upload_reset_stops_drawing_until_restart() -> Test {
    let game = Game::new("reset")?;
    game.edit(42)?;
    let staged = game.ask("reload")?;
    game.fail_forget.store(true, Ordering::SeqCst);
    assert_eq!(game.restart().map_err(|e| e.code), Err("io.failed".into()));
    assert_eq!(shade(game.content), Some(11));
    assert_eq!(game.assets()?["staged"]["digest"], staged["digest"]);
    assert_eq!(
        game.ask("step").map_err(|e| e.code),
        Err("io.failed".into())
    );
    assert_eq!(game.ask("status")?["state"], "failed");
    assert_eq!(
        game.ask("draw").map_err(|e| e.code),
        Err("runtime.failed".into())
    );
    game.fail_forget.store(false, Ordering::SeqCst);
    game.restart()?;
    game.ask("draw")?;
    Ok(())
}

#[test]
fn jsonrpc_and_mcp_stage_the_same_revision() -> Test {
    let game = Game::new("transports")?;
    game.edit(22)?;
    let request = json!({"jsonrpc":"2.0","id":1,"method":"reload","params":{}});
    let mut output = Vec::new();
    eng_control::jsonrpc::serve_reader_writer(
        Some(&game.session),
        format!("{request}\n").as_bytes(),
        &mut output,
        false,
    )?;
    let rpc: Value = serde_json::from_slice(&output)?;
    assert_eq!(rpc["result"]["state"], "staged");
    assert_eq!(rpc["result"]["from_tick"], 1);
    assert_eq!(shade(game.content), Some(11));
    let tool = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"eng_reload","arguments":{"restart":false}}});
    output.clear();
    eng_control::mcp::serve_stdio(
        Some(&game.session),
        format!("{tool}\n").as_bytes(),
        &mut output,
    )?;
    let mcp: Value = serde_json::from_slice(&output)?;
    assert_eq!(mcp["result"]["structuredContent"], rpc["result"]);
    Ok(())
}
