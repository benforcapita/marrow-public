use std::collections::BTreeMap;
use std::sync::Mutex;

use eng_brick::{
    Config, ConfigValue, ControlArgs, ControlValue, GameManifest, LinkedRuntime, ManifestError,
    NativeBrick, link, publish,
};
use eng_core::{Entity, FrameCount, SystemError, Tick};

type Test = Result<(), Box<dyn std::error::Error>>;
type Trace = &'static Mutex<Vec<(Tick, i64)>>;

const BRICK: &str = "
version = '1.0.0'
provides = ['counter']

[capabilities.counter]
events = ['Change']
controls = ['change', 'initial']

[config.initial]
type = 'i64'
default = 10

[events.Change.fields]
amount = 'i64'

[events.Reset]

[controls.change]
effect = 'write'
event = 'Change'
params = { amount = 'i64' }

[controls.reset]
effect = 'write'
event = 'Reset'

[controls.initial]
effect = 'read'
config = 'initial'
returns = 'i64'
";

macro_rules! provider {
    ($name:ident) => {
        mod $name {
            use super::*;

            publish!(Change { amount: i64 });
            publish!(Reset {});

            pub fn brick() -> Result<NativeBrick, ManifestError> {
                let source = format!("name = '{}'\n{BRICK}", stringify!($name));
                Ok(NativeBrick::new("brick.toml", &source, |_, _| Ok(()))?
                    .exports::<Change>()
                    .exports::<Reset>()
                    .writes::<Change>("change")
                    .writes::<Reset>("reset"))
            }
        }
    };
}
provider!(first);
provider!(second);

fn selection(provider: &str, extra: &str) -> Result<GameManifest, ManifestError> {
    GameManifest::parse(
        "game.toml",
        &format!("[bricks.{provider}]\nversion = '1.0.0'\n{extra}"),
    )
}

fn new_trace() -> Trace {
    Box::leak(Box::new(Mutex::new(Vec::new())))
}

fn entries(trace: Trace) -> Vec<(Tick, i64)> {
    trace
        .lock()
        .map(|entries| entries.clone())
        .unwrap_or_default()
}

macro_rules! game {
    ($provider:ident, $trace:expr) => {{
        use $provider as counter;
        let mut game = link(
            &selection(stringify!($provider), "")?,
            &[first::brick()?, second::brick()?],
            &BTreeMap::new(),
        )?;
        let trace: Trace = $trace;
        game.entity("counter", |kind| {
            kind.at_start(0_i64);
            kind.on(move |total: &mut i64, event: &counter::Change, me| {
                *total = *total * 10 + event.amount;
                if let Ok(mut entries) = trace.lock() {
                    entries.push((me.tick(), *total));
                }
                Ok(())
            });
            kind.on(|total: &mut i64, _: &counter::Reset, _| {
                *total = 0;
                Ok(())
            });
        });
        game.initialize()?
    }};
}

fn amount(amount: i64) -> ControlArgs {
    ControlArgs::from([("amount".into(), ControlValue::I64(amount))])
}

fn play(runtime: &mut LinkedRuntime) -> Test {
    runtime.enqueue("cap:counter/change", Tick(4), &amount(3))?;
    runtime.enqueue("cap:counter/change", Tick(2), &amount(1))?;
    runtime.enqueue("cap:counter/change", Tick(2), &amount(2))?;
    runtime.step()?;
    runtime.run(FrameCount(3))?;
    Ok(())
}

#[test]
fn failed_tick_rejects_future_write_controls() -> Test {
    let mut game = link(
        &selection("first", "")?,
        &[first::brick()?],
        &BTreeMap::new(),
    )?;
    game.entity("counter", |kind| {
        kind.at_start(0_i64);
        kind.on(|_: &mut i64, _: &first::Change, _| {
            Err(SystemError::new(
                "fixture.failure",
                "Intentional failure.",
                "Use a working fixture.",
            ))
        });
    });
    let mut runtime = game.initialize()?;
    runtime.enqueue("first/change", Tick(1), &amount(1))?;
    let failure = runtime.step().err().ok_or("expected a failed tick")?;
    assert_eq!(failure.code, "runtime.entity_failed");
    assert_eq!(failure.tick, Some(Tick(1)));
    assert!(matches!(
        runtime.enqueue("first/change", Tick(2), &amount(1)),
        Err(error) if error.code == "runtime.failed"
    ));
    Ok(())
}

#[test]
fn controls_follow_game_event_delivery_and_capability_calls_survive_a_provider_swap() -> Test {
    let from_event = new_trace();
    game!(first, from_event).run_with_input(FrameCount(4), |tick, input| {
        if tick == Tick(2) {
            input.send(first::Change { amount: 1 });
            input.send(first::Change { amount: 2 });
        }
        if tick == Tick(4) {
            input.send(first::Change { amount: 3 });
        }
    })?;
    assert_eq!(
        entries(from_event),
        [(Tick(2), 1), (Tick(2), 12), (Tick(4), 123)]
    );
    let from_first = new_trace();
    play(&mut game!(first, from_first))?;
    assert_eq!(entries(from_first), entries(from_event));
    let from_second = new_trace();
    play(&mut game!(second, from_second))?;
    assert_eq!(entries(from_second), entries(from_event));
    Ok(())
}

#[test]
fn reads_merged_config_by_concrete_or_capability_name() -> Test {
    let no_launch = BTreeMap::new();
    let launch = BTreeMap::from([(
        "first".into(),
        Config::from([("initial".into(), ConfigValue::I64(30))]),
    )]);
    for (overrides, launch, expected) in [
        ("", &no_launch, 10),
        ("config = { initial = 20 }", &no_launch, 20),
        ("config = { initial = 20 }", &launch, 30),
    ] {
        let running =
            link(&selection("first", overrides)?, &[first::brick()?], launch)?.initialize()?;
        for address in ["first/initial", "cap:counter/initial"] {
            assert_eq!(
                running.controls().read(address, &ControlArgs::new())?,
                ControlValue::I64(expected)
            );
        }
    }
    Ok(())
}

#[test]
fn rejected_calls_do_not_enqueue_or_change_state() -> Test {
    let trace = new_trace();
    let mut runtime = game!(first, trace);
    let no_args = ControlArgs::new();
    for address in [
        "first/unknown",
        "second/change",
        "cap:counter/reset",
        "cap:unknown/change",
        "first/change/more",
        "change",
    ] {
        let error = runtime
            .enqueue(address, Tick(1), &no_args)
            .err()
            .ok_or("accepted an unknown control")?;
        assert_eq!(error.code, "control.unknown");
        assert!(!error.hint.is_empty());
    }
    for args in [
        no_args.clone(),
        ControlArgs::from([("amount".into(), ControlValue::U64(9))]),
        ControlArgs::from([
            ("amount".into(), ControlValue::I64(9)),
            ("extra".into(), ControlValue::Bool(false)),
        ]),
    ] {
        let error = runtime
            .enqueue("first/change", Tick(1), &args)
            .err()
            .ok_or("accepted bad arguments")?;
        assert_eq!(error.code, "control.invalid_params");
    }
    assert_eq!(
        runtime
            .controls()
            .read("first/initial", &amount(1))
            .err()
            .map(|error| error.code),
        Some("control.invalid_params")
    );
    assert_eq!(
        runtime
            .controls()
            .read("first/change", &no_args)
            .err()
            .map(|error| error.code),
        Some("control.invalid_params")
    );
    assert_eq!(
        runtime
            .enqueue("first/initial", Tick(1), &no_args)
            .err()
            .map(|error| error.code),
        Some("control.invalid_params")
    );
    runtime.step()?;
    assert!(entries(trace).is_empty());
    assert_eq!(
        runtime
            .enqueue("first/change", Tick(1), &amount(9))
            .err()
            .map(|error| error.code),
        Some("control.invalid_params")
    );
    runtime.enqueue("first/change", Tick(2), &amount(3))?;
    runtime.step()?;
    runtime.enqueue("first/reset", Tick(3), &no_args)?;
    runtime.enqueue("first/change", Tick(4), &amount(4))?;
    runtime.run(FrameCount(2))?;
    assert_eq!(entries(trace), [(Tick(2), 3), (Tick(4), 4)]);
    Ok(())
}

#[test]
fn link_rejects_missing_extra_duplicate_or_wrong_native_write_bindings() -> Test {
    let source = format!("name = 'first'\n{BRICK}");
    let game = selection("first", "")?;
    for (bad, message) in [
        (0, "no Rust event binding"),
        (1, "not declared as a write"),
        (2, "twice"),
        (3, "declares event Change"),
    ] {
        let brick = NativeBrick::new("brick.toml", &source, |_, _| Ok(()))?
            .exports::<first::Change>()
            .exports::<first::Reset>()
            .writes::<first::Reset>("reset");
        let brick = match bad {
            0 => brick,
            1 => brick.writes::<first::Change>("initial"),
            2 => brick
                .writes::<first::Change>("change")
                .writes::<first::Change>("change"),
            _ => brick.writes::<first::Reset>("change"),
        };
        let error = link(&game, &[brick], &BTreeMap::new())
            .err()
            .ok_or("linked a bad write binding")?;
        assert_eq!(error.code, "brick.contract_mismatch");
        assert!(error.message.contains(message), "{error}");
    }
    Ok(())
}

#[test]
fn write_preserves_typed_fields_and_targeting() -> Test {
    eng_core::event!(Identify {});
    publish!(Set for target { target: Entity, flag: bool, speed: f32, amount: u64, r#type: String });
    let ids = Box::leak(Box::new(Mutex::new(None)));
    let ids: &'static Mutex<Option<Entity>> = ids;
    let output: &'static Mutex<Vec<_>> = Box::leak(Box::new(Mutex::new(Vec::new())));
    let manifest = "
        name = 'typed'
        version = '1.0.0'
        [events.Set.fields]
        target = 'entity'
        flag = 'bool'
        speed = 'f32'
        amount = 'u64'
        type = 'string'
        [controls.set]
        effect = 'write'
        event = 'Set'
        params = { target = 'entity', flag = 'bool', speed = 'f32', amount = 'u64', type = 'string' }
    ";
    let brick = NativeBrick::new("brick.toml", manifest, |_, _| Ok(()))?
        .exports::<Set>()
        .writes::<Set>("set");
    let mut game = link(&selection("typed", "")?, &[brick], &BTreeMap::new())?;
    game.entity("target", |kind| {
        kind.at_start(true).at_start(false);
        kind.on(move |wanted: &mut bool, _: &Identify, me| {
            if *wanted && let Ok(mut id) = ids.lock() {
                *id = Some(me.id());
            }
            Ok(())
        });
        kind.on(move |wanted: &mut bool, event: &Set, _| {
            if let Ok(mut output) = output.lock() {
                output.push((
                    *wanted,
                    event.flag,
                    event.speed,
                    event.amount,
                    event.r#type.clone(),
                ));
            }
            Ok(())
        });
    });
    let mut runtime = game.initialize()?;
    runtime.run_with_input(FrameCount(1), |_, input| input.send(Identify {}))?;
    let entity = ids
        .lock()
        .ok()
        .and_then(|id| *id)
        .ok_or("no target entity")?;
    runtime.enqueue(
        "typed/set",
        Tick(2),
        &ControlArgs::from([
            ("target".into(), ControlValue::Entity(entity)),
            ("flag".into(), ControlValue::Bool(true)),
            ("speed".into(), ControlValue::F32(1.5)),
            ("amount".into(), ControlValue::U64(u64::MAX)),
            ("type".into(), ControlValue::String("fixture".into())),
        ]),
    )?;
    runtime.step()?;
    let output = output.lock().map_err(|_| "trace lock poisoned")?;
    assert_eq!(
        output.as_slice(),
        [(true, true, 1.5, u64::MAX, "fixture".into())]
    );
    Ok(())
}

#[test]
fn controls_follow_what_the_game_sends_in_the_same_tick() -> Test {
    let trace = new_trace();
    let mut runtime = game!(first, trace);
    runtime.enqueue("first/change", Tick(1), &amount(2))?;
    runtime.run_with_input(FrameCount(1), |_, input| {
        input.send(first::Change { amount: 1 });
    })?;
    assert_eq!(entries(trace), [(Tick(1), 1), (Tick(1), 12)]);
    Ok(())
}

#[test]
fn sending_an_event_of_a_brick_the_game_left_out_is_loud() -> Test {
    // Only `first` is selected; `second` is the brick the game left out.
    let mut runtime = game!(first, new_trace());
    // The host.
    let error = runtime
        .run_with_input(FrameCount(1), |_, input| {
            input.send(second::Change { amount: 1 })
        })
        .err()
        .ok_or("the host sent an unknown event without a word")?;
    assert_eq!(error.code, "input.unknown_event");
    assert_eq!(error.tick, Some(Tick(1)));
    assert!(error.message.contains("Change"), "{error}");
    let cause = error.cause.ok_or("no cause")?;
    assert_eq!(cause.code, "input.unknown_event");
    let (file, _) = cause.location.ok_or("no file and line")?;
    assert!(file.ends_with("control.rs"), "{file}");
    assert!(matches!(runtime.step(), Err(error) if error.code == "runtime.failed"));
    Ok(())
}

#[test]
fn an_entity_sending_an_event_of_a_brick_the_game_left_out_is_loud() -> Test {
    let mut builder = link(
        &selection("first", "")?,
        &[first::brick()?, second::brick()?],
        &BTreeMap::new(),
    )?;
    builder.entity("counter", |kind| {
        kind.at_start(0_i64);
        kind.on(|_: &mut i64, _: &first::Change, me| {
            let stray = second::Change { amount: 2 };
            me.send(stray); // the line this test expects in the error
            Ok(())
        });
    });
    let mut runtime = builder.initialize()?;
    let error = runtime
        .run_with_input(FrameCount(1), |_, input| {
            input.send(first::Change { amount: 1 })
        })
        .err()
        .ok_or("an entity sent an unknown event without a word")?;
    assert_eq!(error.code, "entity.unknown_event");
    assert_eq!(error.tick, Some(Tick(1)));
    let cause = error.cause.ok_or("no cause")?;
    assert_eq!(cause.code, "entity.unknown_event");
    let (file, line) = cause.location.ok_or("no file and line")?;
    assert!(file.ends_with("control.rs"), "{file}");
    let lines: Vec<&str> = include_str!("control.rs").lines().collect();
    assert!(
        lines[line as usize - 1].contains("me.send(stray)"),
        "line {line}"
    );
    Ok(())
}

#[test]
fn draw_reaches_the_registered_draw_systems() -> Test {
    let drawn = new_trace();
    let source = format!("name = 'first'\n{BRICK}[systems.show]\nphase = 'draw'\n");
    let brick = NativeBrick::new("brick.toml", &source, move |brick, _| {
        brick.draw("show", move || {
            if let Ok(mut entries) = drawn.lock() {
                entries.push((Tick(0), 1));
            }
            Ok(())
        });
        Ok(())
    })?
    .exports::<first::Change>()
    .exports::<first::Reset>()
    .writes::<first::Change>("change")
    .writes::<first::Reset>("reset");
    let mut runtime = link(&selection("first", "")?, &[brick], &BTreeMap::new())?.initialize()?;
    runtime.step()?;
    runtime.draw()?;
    assert_eq!(entries(drawn), [(Tick(0), 1)]);
    Ok(())
}

#[test]
fn a_linked_runtime_can_move_to_another_thread() -> Test {
    let trace = new_trace();
    let mut runtime = game!(first, trace);
    runtime.enqueue("first/change", Tick(1), &amount(4))?;
    std::thread::spawn(move || runtime.step().map(drop))
        .join()
        .map_err(|_| "the thread stopped")??;
    assert_eq!(entries(trace), [(Tick(1), 4)]);
    Ok(())
}
