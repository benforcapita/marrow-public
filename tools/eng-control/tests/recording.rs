//! `record`: what a game did, written down. The brick has one control, `push`.

use std::fs;
use std::path::Path;

use eng_brick::{GameManifest, LinkedRuntime, NativeBrick, link, publish};
use eng_control::recording::{Recorded, fingerprint};
use eng_core::{EntitySnapshot, InspectValue, SystemError, Tick};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

publish!(Push { amount: i64 });

const BRICK: &str = r#"
name = "mover"
version = "0.1.0"
provides = ["motion"]

[capabilities.motion]
events = ["Push"]
controls = ["push"]

[events.Push]
fields = { amount = "i64" }

[controls.push]
effect = "write"
event = "Push"
params = { amount = "i64" }
"#;

struct Accumulator {
    x: i64,
}

/// The game, ready to record. When `fail_at` is a tick, the entity fails in it.
fn game(fail_at: Option<u64>) -> Result<Recorded, Box<dyn std::error::Error>> {
    let brick = NativeBrick::new("mover.toml", BRICK, |_| Ok(()))?
        .exports::<Push>()
        .writes::<Push>("push");
    let manifest = GameManifest::parse("game.toml", "[bricks.mover]\nversion = \"0.1.0\"\n")?;
    let mut linked = link(&manifest, &[brick])?;
    linked.entity("box", |kind| {
        kind.at_start(Accumulator { x: 0 })
            .inspect_with(|acc| {
                [("x".into(), InspectValue::I64(acc.x))]
                    .into_iter()
                    .collect()
            })
            .on::<Push>(move |acc, push, me| {
                acc.x += push.amount;
                if fail_at == Some(me.tick().0) {
                    return Err(SystemError::new(
                        "test.planned_failure",
                        "the test asked for this",
                        "Do not fix it.",
                    ));
                }
                Ok(())
            });
    });
    Ok(Recorded::new(linked.initialize()?))
}

fn push(game: &mut Recorded, tick: u64, amount: i64) -> Result<(), eng_control::EngineError> {
    game.call("cap:motion/push", Tick(tick), &json!({ "amount": amount }))
}

fn lines(path: &Path) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(path)?;
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

#[test]
fn a_recording_has_these_lines() -> TestResult {
    let mut game = game(None)?;
    push(&mut game, 3, 2)?;
    push(&mut game, 4, 2)?;
    push(&mut game, 5, 2)?;
    push(&mut game, 5, 7)?;
    while game.runtime().tick().0 < 8 {
        game.step()?;
    }
    let out = std::env::temp_dir().join(format!("marrow-lines-{}", std::process::id()));
    let result = game.record(&out)?;
    assert_eq!(
        result,
        json!({ "path": out.display().to_string(), "ticks": 8 })
    );
    let written = lines(&out)?;
    let _ = fs::remove_file(&out);
    assert_eq!(written.len(), 4);
    assert_eq!(written[0]["recording"], 1);
    let start = written[0]["start"].as_str().unwrap_or("");
    assert_eq!(start.len(), 64);
    assert!(start.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        written[1],
        json!({"from":3,"to":4,"calls":[{"control":"cap:motion/push","params":{"amount":2}}]})
    );
    assert_eq!(
        written[2],
        json!({"from":5,"to":5,"calls":[
            {"control":"cap:motion/push","params":{"amount":2}},
            {"control":"cap:motion/push","params":{"amount":7}}
        ]})
    );
    assert_eq!(written[3]["end"], 8);
    let state = written[3]["state"].as_str().unwrap_or("");
    assert_eq!(state.len(), 64);
    assert!(state.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(state, start);
    Ok(())
}

/// The same control with different arguments in the next tick is not the same
/// calls: each tick keeps its own line.
#[test]
fn different_arguments_in_a_row_share_no_line() -> TestResult {
    let mut game = game(None)?;
    push(&mut game, 3, 2)?;
    push(&mut game, 4, 5)?;
    while game.runtime().tick().0 < 5 {
        game.step()?;
    }
    let out = std::env::temp_dir().join(format!("marrow-nomerge-{}", std::process::id()));
    game.record(&out)?;
    let written = lines(&out)?;
    let _ = fs::remove_file(&out);
    assert_eq!(written.len(), 4);
    assert_eq!(
        written[1],
        json!({"from":3,"to":3,"calls":[{"control":"cap:motion/push","params":{"amount":2}}]})
    );
    assert_eq!(
        written[2],
        json!({"from":4,"to":4,"calls":[{"control":"cap:motion/push","params":{"amount":5}}]})
    );
    Ok(())
}

#[test]
fn calls_are_saved_in_the_order_they_were_played() -> TestResult {
    let mut game = game(None)?;
    push(&mut game, 9, 1)?;
    while game.runtime().tick().0 < 8 {
        game.step()?;
    }
    push(&mut game, 9, 2)?;
    while game.runtime().tick().0 < 10 {
        game.step()?;
    }
    push(&mut game, 12, 3)?;
    let out = std::env::temp_dir().join(format!("marrow-order-{}", std::process::id()));
    game.record(&out)?;
    let written = lines(&out)?;
    let _ = fs::remove_file(&out);
    assert_eq!(written.len(), 3);
    assert_eq!(
        written[1],
        json!({"from":9,"to":9,"calls":[
            {"control":"cap:motion/push","params":{"amount":1}},
            {"control":"cap:motion/push","params":{"amount":2}}
        ]})
    );
    assert_eq!(written[2]["end"], 10);
    Ok(())
}

#[test]
fn a_failed_game_is_recorded_with_its_tick_and_code() -> TestResult {
    let mut game = game(Some(4))?;
    // A control write opens in its own tick, so the entity fails in tick 4.
    push(&mut game, 4, 5)?;
    for _ in 0..3 {
        game.step()?;
    }
    let error = game.step().err().ok_or("tick 4 did not fail")?;
    assert_eq!(error.code, "runtime.entity_failed");
    assert_eq!(game.runtime().tick(), Tick(3));
    let out = std::env::temp_dir().join(format!("marrow-failed-{}", std::process::id()));
    game.record(&out)?;
    let written = lines(&out)?;
    let _ = fs::remove_file(&out);
    assert_eq!(written.len(), 3);
    assert_eq!(
        written[1],
        json!({"from":4,"to":4,"calls":[{"control":"cap:motion/push","params":{"amount":5}}]})
    );
    assert_eq!(
        written[2],
        json!({"end":4,"failed":"runtime.entity_failed"})
    );
    Ok(())
}

#[test]
fn the_fingerprint_sees_every_change() -> TestResult {
    // A real entity supplies the one value a test cannot make up: an id.
    let real = game(None)?.runtime().inspect()?;
    assert_eq!(real.len(), 1);
    let id = real[0].id;
    let entity = |kind: &str, values: &[(&str, InspectValue)]| EntitySnapshot {
        id,
        kind: kind.into(),
        values: values
            .iter()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect(),
    };
    let base = [entity("box", &[("x", InspectValue::I64(5))])];
    let same = fingerprint(&base);
    assert_eq!(same, fingerprint(&base));
    let kinds: Vec<Vec<EntitySnapshot>> = vec![
        vec![entity("box", &[("x", InspectValue::I64(6))])],
        vec![entity("crate", &[("x", InspectValue::I64(5))])],
        vec![entity("box", &[("y", InspectValue::I64(5))])],
        vec![entity("box", &[("x", InspectValue::U64(5))])],
        vec![entity("box", &[("x", InspectValue::F32(0.0))])],
        vec![entity("box", &[("x", InspectValue::F32(-0.0))])],
        vec![entity("box", &[("x", InspectValue::F32(f32::NAN))])],
        vec![
            entity("box", &[("x", InspectValue::I64(5))]),
            entity("crate", &[]),
        ],
        vec![entity("boxcrate", &[("x", InspectValue::I64(5))])],
        vec![entity("box", &[("crate", InspectValue::I64(5))])],
        vec![entity("box", &[("x", InspectValue::Null)])],
        vec![entity("box", &[("x", InspectValue::Bool(false))])],
        vec![entity("box", &[("x", InspectValue::String("".into()))])],
        vec![entity("box", &[("x", InspectValue::Entity(id))])],
    ];
    for changed in kinds {
        assert_ne!(same, fingerprint(&changed), "{changed:?}");
    }
    Ok(())
}

#[test]
fn a_file_is_whole_or_absent() -> TestResult {
    let mut game = game(None)?;
    game.step()?;
    let missing = std::env::temp_dir()
        .join(format!("marrow-no-such-folder-{}", std::process::id()))
        .join("bug.jsonl");
    let error = game.record(&missing).err().ok_or("wrote into nothing")?;
    assert_eq!(error.code, "io.failed");
    assert!(!missing.exists());
    // A target that cannot be replaced keeps what it was.
    let blocked = std::env::temp_dir().join(format!("marrow-blocked-{}", std::process::id()));
    fs::create_dir(&blocked)?;
    let error = game.record(&blocked).err().ok_or("replaced a folder")?;
    assert_eq!(error.code, "io.failed");
    assert!(blocked.is_dir());
    let _ = fs::remove_dir(&blocked);
    Ok(())
}

#[test]
fn a_game_that_already_ran_cannot_be_recorded() -> TestResult {
    let runtime: LinkedRuntime = game_runtime_that_ran()?;
    let mut recorded = Recorded::new(runtime);
    recorded.step()?;
    let out = std::env::temp_dir().join(format!("marrow-late-{}", std::process::id()));
    let error = recorded.record(&out).err().ok_or("recorded anyway")?;
    assert_eq!(error.code, "record.late_start");
    assert!(!out.exists());
    Ok(())
}

/// A runtime that took a step before anyone started recording it.
fn game_runtime_that_ran() -> Result<LinkedRuntime, Box<dyn std::error::Error>> {
    let brick = NativeBrick::new("mover.toml", BRICK, |_| Ok(()))?
        .exports::<Push>()
        .writes::<Push>("push");
    let manifest = GameManifest::parse("game.toml", "[bricks.mover]\nversion = \"0.1.0\"\n")?;
    let mut linked = link(&manifest, &[brick])?;
    linked.entity("box", |kind| {
        kind.at_start(Accumulator { x: 0 })
            .on::<Push>(|acc, push, _| {
                acc.x += push.amount;
                Ok(())
            });
    });
    let mut runtime = linked.initialize()?;
    runtime.step()?;
    Ok(runtime)
}

#[test]
fn a_refused_call_is_neither_played_nor_written() -> TestResult {
    let mut game = game(None)?;
    let wrong = game
        .call("cap:motion/push", Tick(2), &json!({ "amount": "two" }))
        .err()
        .ok_or("a string was accepted as i64")?;
    assert_eq!(wrong.code, "control.invalid_params");
    let unknown = game
        .call("cap:motion/shove", Tick(2), &json!({ "amount": 2 }))
        .err()
        .ok_or("an unknown control was accepted")?;
    assert_eq!(unknown.code, "control.unknown");
    while game.runtime().tick().0 < 3 {
        game.step()?;
    }
    let out = std::env::temp_dir().join(format!("marrow-clean-{}", std::process::id()));
    game.record(&out)?;
    let written = lines(&out)?;
    let _ = fs::remove_file(&out);
    assert_eq!(written.len(), 2);
    Ok(())
}

#[test]
fn a_recording_without_calls_has_no_middle() -> TestResult {
    let mut game = game(None)?;
    game.step()?;
    let out = std::env::temp_dir().join(format!("marrow-quiet-{}", std::process::id()));
    game.record(&out)?;
    let written = lines(&out)?;
    let _ = fs::remove_file(&out);
    assert_eq!(written.len(), 2);
    assert_eq!(written[1]["end"], 1);
    Ok(())
}

struct Host(eng_scene::TypeRegistry);

impl eng_control::GameHost for Host {
    fn registry(&self) -> &eng_scene::TypeRegistry {
        &self.0
    }

    fn build(
        &mut self,
        game: &GameManifest,
        _: eng_assets::Content,
        _: Option<eng_scene::ExpandedScene>,
    ) -> Result<LinkedRuntime, eng_control::EngineError> {
        let brick = NativeBrick::new("mover.toml", BRICK, |_| Ok(()))?
            .exports::<Push>()
            .writes::<Push>("push");
        Ok(link(game, &[brick])?.initialize()?)
    }

    fn forget_uploads(&mut self) -> Result<(), eng_control::EngineError> {
        Ok(())
    }
}

fn hosted(tag: &str) -> Result<(Recorded, std::path::PathBuf), Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("marrow-record-{tag}-{}", std::process::id()));
    fs::create_dir(&root)?;
    fs::write(
        root.join("game.toml"),
        "[bricks.mover]\nversion = '0.1.0'\n",
    )?;
    let game = Recorded::hosted(
        Box::new(Host(eng_scene::TypeRegistry::new())),
        Box::new(eng_assets::Folder::new(&root)?),
    )?;
    Ok((game, root))
}

#[test]
fn a_recording_names_each_revision_it_used() -> TestResult {
    let (mut game, root) = hosted("ticks")?;
    let first = game.reload(false)?["digest"].take();
    for _ in 0..3 {
        game.step()?;
    }
    fs::write(root.join("assets.json"), r#"{"schema_version":1}"#)?;
    let second = game.reload(false)?["digest"].take();
    assert_ne!(first, second);
    game.step()?;
    fs::remove_file(root.join("game.toml"))?;
    let out = root.join("run.jsonl");
    game.record(&out)?;
    let header = &lines(&out)?[0];
    assert_eq!(
        header["assets"],
        json!([{"from":0,"digest":first},{"from":4,"digest":second}])
    );
    for digest in [first, second] {
        let name = digest.as_str().ok_or("missing digest")?;
        let bytes = fs::read(root.join("run.jsonl.assets").join(format!("{name}.pack")))?;
        assert_eq!(eng_control::sha256::hex_digest(&bytes), name);
        eng_assets::Pack::open(bytes)?;
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_staged_revision_is_not_recorded() -> TestResult {
    let (mut game, root) = hosted("staged")?;
    let first = game.reload(false)?["digest"].take();
    fs::write(root.join("assets.json"), r#"{"schema_version":1}"#)?;
    assert_eq!(game.reload(false)?["state"], "staged");
    let out = root.join("run.jsonl");
    game.record(&out)?;
    assert_eq!(
        lines(&out)?[0]["assets"],
        json!([{"from":0,"digest":first}])
    );
    assert_eq!(fs::read_dir(root.join("run.jsonl.assets"))?.count(), 1);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_game_without_files_records_as_before() -> TestResult {
    let mut game = game(None)?;
    let start = fingerprint(&game.runtime().inspect()?);
    push(&mut game, 1, 2)?;
    game.step()?;
    let state = fingerprint(&game.runtime().inspect()?);
    let out = std::env::temp_dir().join(format!("marrow-code-{}.jsonl", std::process::id()));
    game.record(&out)?;
    let expected = format!(
        r#"{{"recording":1,"start":"{start}"}}
{{"from":1,"to":1,"calls":[{{"control":"cap:motion/push","params":{{"amount":2}}}}]}}
{{"end":1,"state":"{state}"}}
"#
    );
    assert_eq!(fs::read(&out)?, expected.as_bytes());
    assert!(!out.with_added_extension("assets").exists());
    fs::remove_file(out)?;
    Ok(())
}

#[test]
fn a_failed_write_keeps_the_old_recording() -> TestResult {
    let (mut game, root) = hosted("failure")?;
    let out = root.join("run.jsonl");
    game.record(&out)?;
    let old = fs::read(&out)?;
    let packs = root.join("run.jsonl.assets");
    let original = lines(&out)?[0]["assets"][0]["digest"].take();
    let name = original.as_str().ok_or("missing initial digest")?;
    let first = packs.join(format!("{name}.pack"));
    fs::write(root.join("assets.json"), r#"{"schema_version":1}"#)?;
    let next = game.reload(false)?;
    game.step()?;
    let digest = next["digest"].as_str().ok_or("missing digest")?;
    let blocked = packs.join(format!("{digest}.pack"));
    fs::create_dir(&blocked)?;
    let error = game
        .record(&out)
        .err()
        .ok_or("recorded without the second pack")?;
    assert_eq!(error.code, "io.failed");
    assert_eq!(error.file(), blocked.to_str());
    assert_eq!(fs::read(&out)?, old);
    assert_eq!(eng_control::sha256::hex_digest(&fs::read(first)?), name);
    fs::remove_dir(&blocked)?;
    game.record(&out)?;
    assert_ne!(fs::read(&out)?, old);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_restart_records_only_the_new_world() -> TestResult {
    let (mut game, root) = hosted("restart")?;
    game.step()?;
    fs::write(root.join("assets.json"), r#"{"schema_version":1}"#)?;
    let next = game.reload(true)?;
    let out = root.join("run.jsonl");
    game.record(&out)?;
    assert_eq!(
        lines(&out)?[0]["assets"],
        json!([{"from":0,"digest":next["digest"]}])
    );
    assert_eq!(fs::read_dir(root.join("run.jsonl.assets"))?.count(), 1);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn a_return_to_an_earlier_revision_reuses_its_pack() -> TestResult {
    let (mut game, root) = hosted("return")?;
    let first = game.reload(false)?["digest"].take();
    let manifest = root.join("assets.json");
    fs::write(&manifest, r#"{"schema_version":1}"#)?;
    let second = game.reload(false)?["digest"].take();
    game.step()?;
    fs::remove_file(&manifest)?;
    assert_eq!(game.reload(false)?["digest"], first);
    game.step()?;
    let out = root.join("run.jsonl");
    game.record(&out)?;
    assert_eq!(
        lines(&out)?[0]["assets"],
        json!([{"from":0,"digest":first},{"from":1,"digest":second},{"from":2,"digest":first}])
    );
    assert_eq!(fs::read_dir(root.join("run.jsonl.assets"))?.count(), 2);
    fs::remove_dir_all(root)?;
    Ok(())
}
