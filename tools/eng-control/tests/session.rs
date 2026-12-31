use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use eng_brick::{FieldType, GameManifest, LinkedRuntime, NativeBrick, link, publish};
use eng_control::recording::Recorded;
use eng_control::{Request, SessionHandle, codec};
use eng_core::{Entity, InspectValue, SystemError, Tick, Writer};
use serde_json::json;

/// A file of its own for each test, gone when the test ends, pass or fail.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "marrow_session_{test}_{}.jsonl",
            std::process::id()
        )))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

publish!(Push { delta: i64 });
publish!(Tag for target { target: Entity, label: String });
publish!(PhaseSeen { tick: u64 });

struct BoxEntity {
    x: i64,
    label: String,
    phase_ticks: u64,
    completed_ticks: u64,
}

struct Ghost;

fn build_fixture_runtime(
    fail_on_tick: Option<u64>,
    fail_on_draw: bool,
) -> Result<LinkedRuntime, Box<dyn std::error::Error>> {
    let source = r#"
name = "mover"
version = "0.1.0"
provides = ["motion"]

[capabilities.motion]
events = ["Push", "Tag", "PhaseSeen"]
controls = ["push", "tag"]

[events.Push]
fields = { delta = "i64" }

[events.Tag]
fields = { target = "entity", label = "string" }

[events.PhaseSeen]
fields = { tick = "u64" }

[systems.prepare-step]
phase = "prepare"
sends = ["mover/PhaseSeen"]

[systems.render-frame]
phase = "draw"

[controls.push]
effect = "write"
event = "Push"
params = { delta = "i64" }

[controls.tag]
effect = "write"
event = "Tag"
params = { target = "entity", label = "string" }
"#;
    let native = NativeBrick::new("mover.toml", source, move |brick| {
        brick.prepare(
            "prepare-step",
            move |tick: Tick, mut out: Writer<PhaseSeen>| {
                if fail_on_tick == Some(tick.0) {
                    return Err(SystemError::new(
                        "system.failed",
                        "planned failure",
                        "Fix the failing system.",
                    ));
                }
                out.send(PhaseSeen { tick: tick.0 });
                Ok(())
            },
        );
        brick.draw("render-frame", move || {
            if fail_on_draw {
                return Err(SystemError::new(
                    "draw.called",
                    "draw system executed",
                    "Disable fail_on_draw.",
                ));
            }
            Ok(())
        });
        Ok(())
    })?
    .exports::<Push>()
    .exports::<Tag>()
    .exports::<PhaseSeen>()
    .writes::<Push>("push")
    .writes::<Tag>("tag");

    let game_manifest = GameManifest::parse("game.toml", "[bricks.mover]\nversion = \"0.1.0\"\n")?;

    let mut linked = link(&game_manifest, &[native])?;
    linked.entity("box", |kind| {
        kind.uses("mover")
            .at_start(BoxEntity {
                x: 0,
                label: "init".into(),
                phase_ticks: 0,
                completed_ticks: 0,
            })
            .inspect_with(|b| {
                BTreeMap::from([
                    ("x".into(), InspectValue::I64(b.x)),
                    ("label".into(), InspectValue::String(b.label.clone())),
                    ("phase_ticks".into(), InspectValue::U64(b.phase_ticks)),
                    (
                        "completed_ticks".into(),
                        InspectValue::U64(b.completed_ticks),
                    ),
                ])
            })
            .on::<Push>(|b, push, _| {
                b.x += push.delta;
                Ok(())
            })
            .on::<Tag>(|b, tag, me| {
                if tag.target == me.id() {
                    b.label = tag.label.clone();
                }
                Ok(())
            })
            .on::<PhaseSeen>(|b, seen, _| {
                b.phase_ticks += 1;
                b.completed_ticks = seen.tick;
                Ok(())
            });
    });
    linked.entity("ghost", |kind| {
        kind.inspect_with(|_: &Ghost| BTreeMap::new());
    });
    Ok(linked.initialize()?)
}

#[test]
fn live_session_ctl_inspect_draw_and_strict_validation() -> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(None, false)?));

    let status = session.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(status["state"], "paused");
    assert_eq!(status["tick"], 0);

    let schema = session.dispatch(&Request::new("schema", json!({ "target": "session" })))?;
    let addrs: Vec<&str> = schema["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["address"].as_str())
        .collect();
    assert_eq!(
        addrs,
        vec![
            "cap:motion/push",
            "cap:motion/tag",
            "mover/push",
            "mover/tag"
        ]
    );

    // Inspect initial state at tick 0.
    let before = session.dispatch(&Request::new("inspect", json!({ "kind": "box" })))?;
    assert_eq!(before["tick"], 0);
    let box_id = before["entities"][0]["id"].as_u64().ok_or("missing id")?;
    assert_eq!(before["entities"][0]["values"]["x"], 0);

    // Invalid params (string coercion for i64, invalid entity bits) fail without mutating.
    let coerced = session
        .dispatch(&Request::new(
            "ctl",
            json!({ "address": "mover/push", "tick": 1, "params": { "delta": "5" } }),
        ))
        .err();
    assert_eq!(
        coerced.as_ref().map(|e| e.code.as_str()),
        Some("control.invalid_params")
    );
    let bad_entity = session
        .dispatch(&Request::new(
            "ctl",
            json!({ "address": "mover/tag", "tick": 1, "params": { "target": 0, "label": "hi" } }),
        ))
        .err();
    assert_eq!(
        bad_entity.as_ref().map(|e| e.code.as_str()),
        Some("control.invalid_params")
    );
    assert_eq!(
        session.dispatch(&Request::new("status", json!({})))?["pending_controls"],
        0
    );

    // Queue two writes for tick 1 in order: concrete + capability.
    session.dispatch(&Request::new(
        "ctl",
        json!({ "address": "cap:motion/push", "tick": 1, "params": { "delta": 4 } }),
    ))?;
    session.dispatch(&Request::new(
        "ctl",
        json!({ "address": "mover/tag", "tick": 1, "params": { "target": box_id, "label": "moved" } }),
    ))?;
    assert_eq!(
        session.dispatch(&Request::new("status", json!({})))?["pending_controls"],
        2
    );

    // Queue-jumping check: tick 0 is rejected (already opened), and after stepping
    // to tick 1, tick 1 is rejected.
    let past = session
        .dispatch(&Request::new(
            "ctl",
            json!({ "address": "mover/push", "tick": 0, "params": { "delta": 1 } }),
        ))
        .err();
    assert_eq!(
        past.as_ref().map(|e| e.code.as_str()),
        Some("control.invalid_params")
    );

    // Paused draw is read-only and repeatable without advancing ticks.
    assert_eq!(
        session.dispatch(&Request::new("draw", json!({})))?["tick"],
        0
    );
    assert_eq!(
        session.dispatch(&Request::new("draw", json!({})))?["tick"],
        0
    );
    assert_eq!(
        session.dispatch(&Request::new("inspect", json!({})))?,
        before
    );

    // Prove draw actually executes the brick's draw system (not a no-op).
    let draw_probe = SessionHandle::start(Recorded::new(build_fixture_runtime(None, true)?));
    let draw_err = draw_probe.dispatch(&Request::new("draw", json!({}))).err();
    assert_eq!(
        draw_err.as_ref().map(|e| e.code.as_str()),
        Some("runtime.system_failed")
    );
    draw_probe.shutdown()?;

    // Defined entity kind with zero living entities returns an empty list (not unknown_kind).
    let empty_kind = session.dispatch(&Request::new("inspect", json!({ "kind": "ghost" })))?;
    assert_eq!(empty_kind["entities"], json!([]));

    // Step 1 tick: both queued controls take effect at tick 1.
    let stepped = session.dispatch(&Request::new("step", json!({ "frames": 1 })))?;
    assert_eq!(stepped["frames"], 1);
    assert_eq!(stepped["tick"], 1);
    assert_eq!(stepped["state"], "paused");

    // A second step of 1 reports frames=1 (frames just run) and tick=2 (total ticks).
    let stepped2 = session.dispatch(&Request::new("step", json!({ "frames": 1 })))?;
    assert_eq!(stepped2["frames"], 1);
    assert_eq!(stepped2["tick"], 2);

    // Huge frame counts are rejected so one call cannot lock the server.
    let huge_step = session
        .dispatch(&Request::new("step", json!({ "frames": 10_001 })))
        .err();
    assert_eq!(
        huge_step.as_ref().map(|e| e.code.as_str()),
        Some("step.invalid_frames")
    );

    // Silent f32 integer/whole-number rounding (16777217, 16777217.0, i64::MAX, u64::MAX) is rejected.
    let f32_schema = BTreeMap::from([("x".to_owned(), FieldType::F32)]);
    assert!(codec::decode_args(&f32_schema, &json!({ "x": 16_777_216 }), |_| None).is_ok());
    for bad in [
        json!({ "x": 16_777_217 }),
        json!({ "x": 16_777_217.0 }),
        json!({ "x": i64::MAX }),
        json!({ "x": u64::MAX }),
    ] {
        let rounded = codec::decode_args(&f32_schema, &bad, |_| None).err();
        assert_eq!(
            rounded.as_ref().map(|e| e.code.as_str()),
            Some("control.invalid_params"),
            "expected rejection for {bad}"
        );
    }

    let after = session.dispatch(&Request::new("inspect", json!({ "entity": box_id })))?;
    assert_eq!(after["tick"], 2);
    assert_eq!(after["entities"][0]["values"]["x"], 4);
    assert_eq!(after["entities"][0]["values"]["label"], "moved");

    // Tick 1 has already opened -> cannot jump the queue back to tick 1.
    let jumped = session
        .dispatch(&Request::new(
            "ctl",
            json!({ "address": "mover/push", "tick": 1, "params": { "delta": 9 } }),
        ))
        .err();
    assert_eq!(
        jumped.as_ref().map(|e| e.code.as_str()),
        Some("control.invalid_params")
    );

    // Calling pause on an already-paused session is idempotent.
    let paused_again = session.dispatch(&Request::new("pause", json!({})))?;
    assert_eq!(paused_again["state"], "paused");
    assert_eq!(paused_again["tick"], 2);

    // Live run requires headless: true.
    let bad_run = session
        .dispatch(&Request::new(
            "run",
            json!({ "headless": false, "frames": 1 }),
        ))
        .err();
    assert_eq!(
        bad_run.as_ref().map(|e| e.code.as_str()),
        Some("run.invalid_args")
    );

    // Project scaffolding commands are Offline-only and rejected in a live session.
    for cmd in ["new", "brick.new"] {
        let err = session.dispatch(&Request::new(cmd, json!({}))).err();
        assert_eq!(
            err.as_ref().map(|e| e.code.as_str()),
            Some("session.invalid_state")
        );
    }

    // Invalid shutdown args do not stop the session.
    let bad_shutdown = session
        .dispatch(&Request::new("shutdown", json!({ "extra": true })))
        .err();
    assert_eq!(
        bad_shutdown.as_ref().map(|e| e.code.as_str()),
        Some("shutdown.invalid_args")
    );

    let stopped = session.shutdown()?;
    assert_eq!(stopped["stopped"], true);
    Ok(())
}

#[test]
fn pause_happens_only_between_complete_ticks_and_failed_runtime_transitions_state()
-> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(None, false)?));
    session.dispatch(&Request::new("resume", json!({})))?;
    let mut ticked = false;
    for _ in 0..2000 {
        let st = session.dispatch(&Request::new("status", json!({})))?;
        if st["tick"].as_u64().unwrap_or(0) >= 1 {
            ticked = true;
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(ticked, "resumed session never ran a tick");
    let paused = session.dispatch(&Request::new("pause", json!({})))?;
    assert_eq!(paused["state"], "paused");
    let tick = paused["tick"].as_u64().ok_or("missing tick")?;
    assert!(tick >= 1, "expected at least one tick before pause");

    // Every completed tick ran prepare -> entity reaction cleanly (never mid-tick).
    let snap = session.dispatch(&Request::new("inspect", json!({ "kind": "box" })))?;
    assert_eq!(snap["tick"], tick);
    // PhaseSeen is delivered on tick N+1; so after N complete ticks, N-1 PhaseSeen events arrived.
    assert_eq!(snap["entities"][0]["values"]["phase_ticks"], tick - 1);
    session.shutdown()?;

    // Failing tick during resume transitions session to Failed and preserves the error in status.
    let failing = SessionHandle::start(Recorded::new(build_fixture_runtime(Some(2), false)?));
    failing.dispatch(&Request::new("resume", json!({})))?;
    let mut failed_status = None;
    for _ in 0..2000 {
        let st = failing.dispatch(&Request::new("status", json!({})))?;
        if st["state"] == "failed" {
            failed_status = Some(st);
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    let st = failed_status.ok_or("failing session did not reach failed state")?;
    assert_eq!(st["failed"], true);
    assert_eq!(st["error"]["code"], "runtime.system_failed");
    let after_fail = failing.dispatch(&Request::new("inspect", json!({}))).err();
    assert_eq!(
        after_fail.as_ref().map(|e| e.code.as_str()),
        Some("runtime.failed")
    );
    let pause_after_fail = failing.dispatch(&Request::new("pause", json!({}))).err();
    assert_eq!(
        pause_after_fail.as_ref().map(|e| e.code.as_str()),
        Some("runtime.failed")
    );
    assert_eq!(
        pause_after_fail.as_ref().map(|e| e.jsonrpc_code()),
        Some(-32003)
    );
    failing.shutdown()?;
    Ok(())
}

#[test]
fn session_schema_includes_commands_and_field_types_and_step_rejects_null_frames()
-> Result<(), Box<dyn std::error::Error>> {
    let session = SessionHandle::start_empty()?;

    // Finding 01: session schema includes commands, field_types, and controls.
    let schema = session.dispatch(&Request::new("schema", json!({ "target": "session" })))?;
    assert_eq!(schema["target"], "session");
    assert_eq!(
        schema["field_types"],
        json!(["bool", "i64", "u64", "f32", "string", "entity"])
    );
    let commands = schema["commands"]
        .as_array()
        .ok_or("session schema missing commands")?;
    let run_spec = commands
        .iter()
        .find(|c| c["name"] == "run")
        .ok_or("session schema missing run command")?;
    assert_eq!(
        run_spec["input_schema"]["properties"]["frames"]["maximum"],
        eng_control::session::MAX_STEP_FRAMES
    );
    // `record` and `replay` tell an agent their arguments.
    let record_spec = commands
        .iter()
        .find(|c| c["name"] == "record")
        .ok_or("session schema missing record command")?;
    assert_eq!(record_spec["input_schema"]["required"], json!(["out"]));
    assert!(record_spec["input_schema"]["properties"]["out"].is_object());
    let replay_spec = commands
        .iter()
        .find(|c| c["name"] == "replay")
        .ok_or("session schema missing replay command")?;
    assert_eq!(replay_spec["input_schema"]["required"], json!(["file"]));
    let properties = &replay_spec["input_schema"]["properties"];
    assert_eq!(properties["until"]["minimum"], json!(0));
    assert!(properties["frames"].is_object());
    assert!(properties["out"].is_object());
    assert_eq!(schema["controls"], json!([]));

    // Finding 02: explicit `frames: null` is rejected with -32602 and leaves tick at 0.
    let err = session
        .dispatch(&Request::new("step", json!({ "frames": null })))
        .err()
        .ok_or("step with frames: null should fail")?;
    assert_eq!(err.code, "step.invalid_frames");
    assert_eq!(err.jsonrpc_code(), -32602);
    let st = session.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(st["tick"], 0);

    session.shutdown()?;
    Ok(())
}

#[test]
fn live_graph_works_in_paused_and_failed_states_and_rejects_out()
-> Result<(), Box<dyn std::error::Error>> {
    let empty_dir =
        std::env::temp_dir().join(format!("marrow_session_graph_empty_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&empty_dir);
    std::fs::create_dir_all(&empty_dir)?;

    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(Some(1), false)?));

    // Paused state: live graph returns runtime_only binding, entity:* nodes, and session.controls.
    let paused_graph = session.dispatch(&Request::new(
        "graph",
        json!({ "path": empty_dir.display().to_string() }),
    ))?;
    assert_eq!(paused_graph["mode"], "live");
    assert_eq!(paused_graph["session"]["state"], "paused");
    assert_eq!(paused_graph["session"]["tick"], 0);
    assert_eq!(paused_graph["session"]["binding"], "runtime_only");
    let nodes = paused_graph["nodes"]
        .as_array()
        .ok_or("missing nodes array")?;
    assert!(nodes.iter().any(|n| n["id"] == "entity:box"));
    assert!(nodes.iter().any(|n| n["id"] == "entity:ghost"));
    assert!(!nodes.iter().any(|n| n["kind"] == "control"));
    let controls = paused_graph["session"]["controls"]
        .as_array()
        .ok_or("missing session.controls")?;
    assert!(controls.iter().any(|c| c["address"] == "mover/push"));
    assert!(controls.iter().any(|c| c["address"] == "cap:motion/push"));

    // Live RPC strictly rejects `out`.
    let out_err = session
        .dispatch(&Request::new(
            "graph",
            json!({ "path": empty_dir.display().to_string(), "out": empty_dir.join("out").display().to_string() }),
        ))
        .err()
        .ok_or("live graph with out must fail")?;
    assert_eq!(out_err.code, "graph.invalid_args");
    assert_eq!(out_err.jsonrpc_code(), -32602);

    // Transition to Failed state on tick 1: `graph` MUST still succeed as a read-only query.
    let _ = session.dispatch(&Request::new("step", json!({ "frames": 1 })));
    let failed_graph = session.dispatch(&Request::new(
        "graph",
        json!({ "path": empty_dir.display().to_string() }),
    ))?;
    assert_eq!(failed_graph["mode"], "live");
    assert_eq!(failed_graph["session"]["state"], "failed");

    session.shutdown()?;
    let _ = std::fs::remove_dir_all(&empty_dir);
    Ok(())
}

#[test]
fn a_session_records_after_a_failed_tick_and_returns_the_path_and_tick()
-> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("record_failed");
    let out = &scratch.0;
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(Some(2), false)?));
    session.dispatch(&Request::new("resume", json!({})))?;
    let mut failed = false;
    for _ in 0..2000 {
        let st = session.dispatch(&Request::new("status", json!({})))?;
        if st["state"] == "failed" {
            failed = true;
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(failed, "session never reached failed state");
    let result = session.dispatch(&Request::new(
        "record",
        json!({ "out": out.display().to_string() }),
    ))?;
    assert_eq!(result["path"], json!(out.display().to_string()));
    let text = std::fs::read_to_string(out)?;
    let last: serde_json::Value = serde_json::from_str(text.lines().last().ok_or("empty file")?)?;
    assert_eq!(last["failed"], json!("runtime.system_failed"));
    assert_eq!(result["ticks"], last["end"]);
    session.shutdown()?;
    Ok(())
}

#[test]
fn a_paused_session_records_and_a_running_one_cannot() -> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("record_paused");
    let out = &scratch.0;
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(None, false)?));
    session.dispatch(&Request::new("step", json!({ "frames": 3 })))?;
    let result = session.dispatch(&Request::new(
        "record",
        json!({ "out": out.display().to_string() }),
    ))?;
    assert_eq!(result["ticks"], json!(3));
    let text = std::fs::read_to_string(out)?;
    let last: serde_json::Value = serde_json::from_str(text.lines().last().ok_or("empty file")?)?;
    assert!(
        last.get("state").is_some(),
        "a healthy run ends with a state"
    );
    assert!(last.get("failed").is_none());
    session.dispatch(&Request::new("resume", json!({})))?;
    let refused = session
        .dispatch(&Request::new(
            "record",
            json!({ "out": out.display().to_string() }),
        ))
        .err();
    assert_eq!(
        refused.as_ref().map(|e| e.code.as_str()),
        Some("session.invalid_state")
    );
    session.dispatch(&Request::new("pause", json!({})))?;
    let missing = session.dispatch(&Request::new("record", json!({}))).err();
    assert_eq!(
        missing.as_ref().map(|e| e.code.as_str()),
        Some("record.invalid_args")
    );
    session.shutdown()?;
    Ok(())
}

#[test]
fn a_replay_longer_than_ten_thousand_ticks_finishes() -> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("replay_long");
    let file = &scratch.0;
    std::fs::write(file, "{\"recording\":1}\n{\"end\":10001}\n")?;
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(None, false)?));
    let result = session.dispatch(&Request::new(
        "replay",
        json!({ "file": file.display().to_string() }),
    ))?;
    assert_eq!(result["tick"], json!(10001));
    assert_eq!(result["same_end"], serde_json::Value::Null);
    let st = session.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(st["tick"], json!(10001));
    session.shutdown()?;
    Ok(())
}

#[test]
fn a_pause_stops_a_long_replay_and_the_session_keeps_the_reached_tick()
-> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("replay_pause");
    let file = &scratch.0;
    std::fs::write(file, "{\"recording\":1}\n{\"end\":10000000}\n")?;
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(None, false)?));
    let mut paused = None;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(50));
            session.dispatch(&Request::new("pause", json!({})))
        });
        let result = session.dispatch(&Request::new(
            "replay",
            json!({ "file": file.display().to_string() }),
        ));
        paused = Some(result);
    });
    let result = paused.ok_or("no replay result")??;
    let reached = result["tick"].as_u64().ok_or("missing tick")?;
    assert!(
        reached < 10_000_000,
        "the replay was not stopped: {reached}"
    );
    assert_eq!(result["same_end"], serde_json::Value::Null);
    let st = session.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(st["state"], json!("paused"));
    assert_eq!(st["tick"], json!(reached));
    session.shutdown()?;
    Ok(())
}

#[test]
fn replay_needs_a_paused_fresh_game_and_until_leaves_the_rest_waiting()
-> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("replay_until");
    let file = &scratch.0;
    std::fs::write(
        file,
        concat!(
            "{\"recording\":1}\n",
            "{\"from\":2,\"to\":2,\"calls\":[{\"control\":\"mover/push\",\"params\":{\"delta\":5}}]}\n",
            "{\"end\":6}\n"
        ),
    )?;
    let session = SessionHandle::start(Recorded::new(build_fixture_runtime(None, false)?));
    let result = session.dispatch(&Request::new(
        "replay",
        json!({ "file": file.display().to_string(), "until": 4 }),
    ))?;
    assert_eq!(result["tick"], json!(4));
    assert_eq!(result["same_end"], serde_json::Value::Null);
    // The replayed call landed: x moved by 5 in tick 2.
    let snap = session.dispatch(&Request::new("inspect", json!({ "kind": "box" })))?;
    assert_eq!(snap["entities"][0]["values"]["x"], json!(5));
    // `step` continues the replay: no calls remain after tick 2, but ticks advance.
    let stepped = session.dispatch(&Request::new("step", json!({ "frames": 2 })))?;
    assert_eq!(stepped["tick"], json!(6));
    // A started game refuses a replay.
    let second = session
        .dispatch(&Request::new(
            "replay",
            json!({ "file": file.display().to_string() }),
        ))
        .err();
    assert_eq!(
        second.as_ref().map(|e| e.code.as_str()),
        Some("replay.already_started")
    );
    session.shutdown()?;
    Ok(())
}

/// A recorded failure that comes back in its replay poisons the runtime, and
/// `status` must name it like every other failure does.
#[test]
fn a_recurred_failure_is_named_in_status() -> Result<(), Box<dyn std::error::Error>> {
    let scratch = Scratch::new("replay_recur");
    let file = &scratch.0;
    // Play the failing game to its failure and record it.
    let original = SessionHandle::start(Recorded::new(build_fixture_runtime(Some(2), false)?));
    original.dispatch(&Request::new("step", json!({ "frames": 1 })))?;
    original
        .dispatch(&Request::new("step", json!({ "frames": 1 })))
        .err()
        .ok_or("tick 2 did not fail")?;
    original.dispatch(&Request::new(
        "record",
        json!({ "out": file.display().to_string() }),
    ))?;
    original.shutdown()?;
    // A fresh game with the same fault replays it: the failure comes back.
    let again = SessionHandle::start(Recorded::new(build_fixture_runtime(Some(2), false)?));
    let result = again.dispatch(&Request::new(
        "replay",
        json!({ "file": file.display().to_string() }),
    ))?;
    assert_eq!(result["same_end"], json!(true));
    assert_eq!(result["failed"], json!("runtime.system_failed"));
    let status = again.dispatch(&Request::new("status", json!({})))?;
    assert_eq!(status["failed"], json!(true));
    assert_eq!(
        status["error"]["code"], "runtime.system_failed",
        "status must name the failure: {status}"
    );
    again.shutdown()?;
    Ok(())
}
