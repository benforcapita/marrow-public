//! The GPU fixture: a small game drawn through the runtime-mediated handoff.
//! The host creates the session, passes the access into the renderer's
//! constructor and never touches a pixel itself; the harness injects `Key`
//! events and the fixture entity asks for its cells with `Paint`.

use std::collections::BTreeMap;

use eng_brick::{GameManifest, LinkedGame, LinkedRuntime, ManifestError, link};
use eng_core::{FrameCount, InspectValue, Me, SystemError};
use eng_gpu::{AdapterOverride, GpuAccess, Mode, Session};
use eng_platform::error::PlatformError;
use testing_keys::{self as keys, Key};
use testing_renderer::{self as renderer, Paint};

const WIDTH: usize = 64;
const HEIGHT: usize = 36;

const RED: u64 = 0xFF00_00FF;
const GREEN: u64 = 0x00FF_00FF;
const BLUE: u64 = 0x0000_FFFF;
const WHITE: u64 = 0xFFFF_FFFF;

/// The game the GPU scenarios compose, as a game.toml a real game could ship.
const GPU_GAME: &str = r#"
[bricks.keys]
version = "1.0.0"

[bricks.renderer]
version = "1.0.0"
"#;

type Outcome = Result<(), SystemError>;
type Verdict = Result<(), String>;

fn text<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

/// The one entity of the fixture world. It holds the marker, moves it on key
/// presses and asks for the static cells plus the marker on every tick.
struct Fixture {
    x: i64,
    y: i64,
}

impl Fixture {
    fn key(&mut self, key: &Key, _: &mut Me) -> Outcome {
        if key.pressed {
            match key.code {
                0 => self.x -= 1,
                1 => self.x += 1,
                2 => self.y -= 1,
                3 => self.y += 1,
                _ => {}
            }
        }
        Ok(())
    }

    fn paint(&self, me: &mut Me) -> Outcome {
        for (x, y, color) in [
            (8, 8, RED),
            (32, 18, GREEN),
            (56, 28, BLUE),
            (self.x, self.y, WHITE),
        ] {
            me.send(Paint { x, y, color });
        }
        Ok(())
    }
}

/// Defines the fixture entity kind: one instance at start at cell (1,1).
fn define(game: &mut LinkedGame) {
    game.entity("fixture", |kind| {
        kind.uses(keys::NAME)
            .uses(renderer::NAME)
            .at_start(Fixture { x: 1, y: 1 })
            .inspect_with(|fixture| {
                BTreeMap::from([
                    ("x".into(), InspectValue::I64(fixture.x)),
                    ("y".into(), InspectValue::I64(fixture.y)),
                ])
            })
            .on(Fixture::key)
            .every_tick(Fixture::paint);
    });
}

/// Composes the handoff exactly as a runner would: the access goes into the
/// renderer's constructor, then link, define, initialize.
pub fn compose_game(access: &GpuAccess) -> Result<LinkedRuntime, PlatformError> {
    let linked = || {
        let bricks = [keys::brick()?, renderer::brick(access)?];
        link(&GameManifest::parse("game.toml", GPU_GAME)?, &bricks)
    };
    let mut linked = linked().map_err(manifest_error_to_platform)?;
    define(&mut linked);
    linked.initialize().map_err(runtime_error_to_platform)
}

/// Keeps the code, the hint and the place of a brick or game that is refused.
fn manifest_error_to_platform(error: ManifestError) -> PlatformError {
    let place = match (error.file, error.line) {
        (Some(file), Some(line)) => format!("{file}:{line}: "),
        (Some(file), None) => format!("{file}: "),
        (None, _) => String::new(),
    };
    PlatformError::new(error.code, format!("{place}{}", error.message), error.hint)
}

/// Creates a session for `mode` and composes the fixture game on it.
fn gpu_game(mode: &Mode, adapter: AdapterOverride) -> Result<(LinkedRuntime, Session), String> {
    let session = Session::create(mode, adapter).map_err(text)?;
    let runtime = compose_game(&session.access()).map_err(text)?;
    Ok((runtime, session))
}

const OFFSCREEN: Mode = Mode::Offscreen {
    width: WIDTH as u32,
    height: HEIGHT as u32,
};

/// Builds the full expected 64x36 RGBA8 frame: black background with the three
/// static cells and the white marker at `marker`.
fn expected_frame(marker: (usize, usize)) -> Vec<u8> {
    let mut bytes = vec![0u8; WIDTH * HEIGHT * 4];
    for pixel in bytes.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    let mut put = |x: usize, y: usize, rgba: [u8; 4]| {
        bytes[(y * WIDTH + x) * 4..][..4].copy_from_slice(&rgba);
    };
    put(8, 8, [255, 0, 0, 255]);
    put(32, 18, [0, 255, 0, 255]);
    put(56, 28, [0, 0, 255, 255]);
    put(marker.0, marker.1, [255, 255, 255, 255]);
    bytes
}

/// Compares a full frame against the expected image, reporting the first
/// mismatched pixel on failure.
fn assert_frame(got: &[u8], want: &[u8], label: &str) -> Verdict {
    if got.len() != want.len() {
        return Err(format!(
            "{label}: length was {}, wanted {}",
            got.len(),
            want.len()
        ));
    }
    for (index, (actual, expected)) in got.chunks_exact(4).zip(want.chunks_exact(4)).enumerate() {
        if actual != expected {
            let (x, y) = (index % WIDTH, index / WIDTH);
            return Err(format!(
                "{label}: pixel ({x},{y}) was {actual:?}, wanted {expected:?}"
            ));
        }
    }
    Ok(())
}

/// Runs the scripted input game, verifies the full frame before and after
/// input, and returns the post-input bytes for the determinism comparison.
fn scripted_frame() -> Result<Vec<u8>, String> {
    let (mut runtime, session) = gpu_game(&OFFSCREEN, AdapterOverride::Auto)?;
    runtime.run(FrameCount(4)).map_err(text)?;
    runtime.draw().map_err(text)?;
    let before = session.readback().map_err(text)?;
    assert_frame(&before, &expected_frame((1, 1)), "before input")?;

    runtime
        .run_with_input(FrameCount(6), |tick, input| match tick.0 {
            5 => input.send(Key {
                code: 1,
                pressed: true,
            }),
            8 => input.send(Key {
                code: 3,
                pressed: true,
            }),
            _ => {}
        })
        .map_err(text)?;
    runtime.draw().map_err(text)?;
    let after = session.readback().map_err(text)?;
    // Start (1,1), right pressed at tick 5, down at tick 8.
    assert_frame(&after, &expected_frame((2, 2)), "after input")?;
    if before == after {
        return Err("input did not change the rendered frame".into());
    }
    Ok(after)
}

/// Device input controls what the frame shows, and two identical runs are
/// byte-identical.
pub fn input_moves_the_frame() -> Verdict {
    let first = scripted_frame()?;
    let second = scripted_frame()?;
    if first != second {
        return Err("two identical runs drew different frames".into());
    }
    Ok(())
}

/// With no adapter available anywhere, a dormant run and its draws succeed and
/// advance simulation state: success under `AdapterOverride::None` proves no
/// adapter was ever requested.
pub fn simulation_only_never_touches_the_gpu() -> Verdict {
    let (mut runtime, _session) = gpu_game(&Mode::Dormant, AdapterOverride::None)?;
    runtime
        .run_with_input(FrameCount(10), |tick, input| {
            if tick.0 == 5 {
                input.send(Key {
                    code: 1,
                    pressed: true,
                });
            }
        })
        .map_err(text)?;
    runtime.draw().map_err(text)?;
    runtime.draw().map_err(text)?;
    let snapshots = runtime.inspect().map_err(text)?;
    let fixture = snapshots
        .iter()
        .find(|entity| entity.kind == "fixture")
        .ok_or_else(|| "fixture entity missing after dormant run".to_string())?;
    let x = fixture.values.get("x");
    let y = fixture.values.get("y");
    if x != Some(&InspectValue::I64(2)) || y != Some(&InspectValue::I64(1)) {
        return Err(format!(
            "dormant simulation did not advance fixture: x={x:?}, y={y:?}"
        ));
    }
    Ok(())
}

/// An offscreen session without an adapter fails with `platform.no_adapter`
/// and nothing partial.
pub fn a_missing_adapter_fails_closed() -> Verdict {
    match Session::create(&OFFSCREEN, AdapterOverride::None) {
        Err(error) if error.code == "platform.no_adapter" => Ok(()),
        Err(error) => Err(format!("wrong failure: {error:?}")),
        Ok(_) => Err("an offscreen session existed without an adapter".into()),
    }
}

/// A frame drawn before device loss is byte-identical after the device is
/// destroyed and automatically recovered on the next draw: pipelines rebuild
/// lazily from the keyed store.
pub fn the_frame_survives_device_loss() -> Verdict {
    let (mut runtime, session) = gpu_game(&OFFSCREEN, AdapterOverride::Auto)?;
    runtime.run(FrameCount(10)).map_err(text)?;
    runtime.draw().map_err(text)?;
    let before = session.readback().map_err(text)?;
    let expected = expected_frame((1, 1));
    assert_frame(&before, &expected, "before device loss")?;

    session.destroy_device().map_err(text)?;

    // No explicit session.recreate(): draw() must detect loss, recreate the
    // device, rebuild pipelines lazily, and draw the exact same frame.
    runtime.draw().map_err(text)?;
    let after = session.readback().map_err(text)?;
    assert_frame(&after, &expected, "after device loss")?;
    if before != after {
        return Err("the frame changed across device loss".into());
    }
    Ok(())
}

/// What the windowed probe observed, shared by the harness hooks. Harness
/// plumbing, not brick state: bricks still hold nothing.
#[derive(Default)]
struct WindowProbe {
    turns_with_ticks: u64,
    draws: u64,
    presented: u64,
    sizes_presented: Vec<(u32, u32)>,
    suspended_turns: u64,
    saw_suspended: bool,
    presented_at_suspend: Option<u64>,
    presented_during_suspension: u64,
    presented_after_reshow: u64,
}

/// The fixture's movement vocabulary: arrow keys map to cell moves, every
/// other key is ignored.
fn key_code(code: eng_platform::input::RawKeyCode) -> Option<u64> {
    use eng_platform::input::RawKeyCode;
    match code {
        RawKeyCode::ArrowLeft => Some(0),
        RawKeyCode::ArrowRight => Some(1),
        RawKeyCode::ArrowUp => Some(2),
        RawKeyCode::ArrowDown => Some(3),
        _ => None,
    }
}

/// Runs due ticks, landing drained raw input as `Key` events on the first
/// due tick of the batch, once. Shared by the scripted windowed proof and
/// the manual keyboard pass.
fn run_turn(
    runtime: &mut LinkedRuntime,
    ticks: u32,
    inputs: &[eng_platform::input::RawInput],
) -> Result<(), PlatformError> {
    use eng_platform::input::RawInput;
    let mut unspent = Some(inputs);
    runtime
        .run_with_input(FrameCount(u64::from(ticks)), |_, input| {
            let Some(batch) = unspent.take() else {
                return;
            };
            for raw in batch {
                let RawInput::Key(key) = raw else {
                    continue;
                };
                let Some(code) = key_code(key.code) else {
                    continue;
                };
                input.send(Key {
                    code,
                    pressed: key.pressed,
                });
            }
        })
        .map_err(runtime_error_to_platform)
        .map(drop)
}

/// Reads the marker entity's cell out of the runtime for the close report.
fn marker_cell(runtime: &LinkedRuntime) -> Result<(i64, i64), PlatformError> {
    let snapshots = runtime.inspect().map_err(runtime_error_to_platform)?;
    let fixture = snapshots.iter().find(|snapshot| snapshot.kind == "fixture");
    let get = |name: &str| match fixture.and_then(|fixture| fixture.values.get(name)) {
        Some(InspectValue::I64(value)) => Ok(*value),
        other => Err(PlatformError::new(
            "platform.run_failed",
            format!("The fixture entity has no marker {name}: {other:?}."),
            "Keep one fixture entity in the game, with x and y in its inspect_with.",
        )),
    };
    Ok((get("x")?, get("y")?))
}

/// Whether the windowed proof is enabled in this process (`ENG_WINDOWED_PROOF=1`).
#[expect(
    clippy::disallowed_methods,
    reason = "The one place that reads ENG_WINDOWED_PROOF."
)]
pub fn windowed_proof_enabled() -> bool {
    matches!(
        std::env::var("ENG_WINDOWED_PROOF").ok().as_deref(),
        Some("1" | "true")
    )
}

/// Translates a kernel [`eng_core::RuntimeError`] into a structured
/// [`eng_platform::error::PlatformError`], preserving the inner `cause`'s code
/// and hint (for example `platform.device_lost` from a failing draw system)
/// along with `error.system` and `error.tick` context rather than flattening
/// it to `runtime.system_failed`.
pub fn runtime_error_to_platform(
    error: eng_core::RuntimeError,
) -> eng_platform::error::PlatformError {
    let context = match (&error.system, error.tick) {
        (Some(system), Some(tick)) => format!(" (system: {system}, tick: {})", tick.0),
        (Some(system), None) => format!(" (system: {system})"),
        (None, Some(tick)) => format!(" (tick: {})", tick.0),
        (None, None) => String::new(),
    };
    if let Some(cause) = error.cause {
        eng_platform::error::PlatformError::new(
            cause.code,
            format!("{}{context}", cause.message),
            cause.hint,
        )
    } else {
        eng_platform::error::PlatformError::new(
            error.code,
            format!("{}{context}", error.message),
            error.hint,
        )
    }
}

/// The windowed proof: a real window, scripted resize, zero-size suspension
/// and re-show, scripted key presses that move the marker, a scripted clean
/// close and a final JSON report. Runs only when `ENG_WINDOWED_PROOF` is `1`
/// or `true` — CI sets `ENG_WINDOWED_PROOF=1` under xvfb — and skips cleanly
/// otherwise (including `ENG_WINDOWED_PROOF=0`). When `ENG_GPU_ADAPTER=none`,
/// proves the windowed path fails closed with `platform.no_adapter`.
pub fn windowed_lifecycle() -> Verdict {
    if !windowed_proof_enabled() {
        return Ok(());
    }
    use eng_platform::input::{RawInput, RawKey, RawKeyCode};
    use eng_platform::windowed::{
        PilotCommand, WindowedHooks, adapter_override_from_env, run_windowed,
    };
    use std::sync::{Arc, Mutex};

    let runtime_error = runtime_error_to_platform;

    if matches!(adapter_override_from_env(), Ok(AdapterOverride::None)) {
        let result = run_windowed(
            "marrow windowed missing-adapter proof",
            640,
            360,
            WindowedHooks::new(
                compose_game,
                |_, _, _| Ok(()),
                |_| Ok(()),
                |_| String::new(),
                |_| vec![PilotCommand::Close],
            ),
        );
        return match result {
            Ok(report) => Err(format!(
                "windowed run succeeded with ENG_GPU_ADAPTER=none: {report}"
            )),
            Err(error) if error.code == "platform.no_adapter" => Ok(()),
            Err(error) => Err(format!(
                "expected platform.no_adapter under ENG_GPU_ADAPTER=none, got {}: {}",
                error.code, error.message
            )),
        };
    }

    let probe = Arc::new(Mutex::new(WindowProbe::default()));
    let access_slot: Arc<Mutex<Option<GpuAccess>>> = Arc::new(Mutex::new(None));

    let compose = {
        let access_slot = Arc::clone(&access_slot);
        move |access: &GpuAccess| {
            *access_slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(*access);
            compose_game(access)
        }
    };
    let turn = {
        let probe = Arc::clone(&probe);
        let access_slot = Arc::clone(&access_slot);
        move |runtime: &mut LinkedRuntime, ticks: u32, inputs: &[RawInput]| {
            {
                let mut probe = probe.lock().unwrap_or_else(|p| p.into_inner());
                probe.turns_with_ticks += 1;
                let access = *access_slot.lock().unwrap_or_else(|p| p.into_inner());
                let size = access.and_then(|access| access.target_size());
                let presented_now = access.map_or(0, |a| a.presented_frames());
                if size == Some((0, 0)) {
                    if !probe.saw_suspended {
                        probe.presented_at_suspend = Some(presented_now);
                    }
                    probe.suspended_turns += 1;
                    probe.saw_suspended = true;
                    if let Some(start) = probe.presented_at_suspend
                        && presented_now > start
                    {
                        probe.presented_during_suspension += presented_now - start;
                    }
                }
            }
            run_turn(runtime, ticks, inputs)
        }
    };
    let draw = {
        let probe = Arc::clone(&probe);
        let access_slot = Arc::clone(&access_slot);
        move |runtime: &mut LinkedRuntime| {
            let access = *access_slot.lock().unwrap_or_else(|p| p.into_inner());
            let before = access.map_or(0, |a| a.presented_frames());
            runtime.draw().map_err(runtime_error)?;
            let after = access.map_or(0, |a| a.presented_frames());
            let mut probe = probe.lock().unwrap_or_else(|p| p.into_inner());
            probe.draws += 1;
            if after > before {
                probe.presented += after - before;
                if let Some(size) = access.and_then(|a| a.target_size()) {
                    probe.sizes_presented.push(size);
                    if probe.saw_suspended && size == (640, 360) {
                        probe.presented_after_reshow += after - before;
                    }
                }
            }
            Ok(())
        }
    };
    let close = {
        let probe = Arc::clone(&probe);
        move |runtime: &LinkedRuntime| {
            let marker_x = marker_cell(runtime).map_or_else(
                |error| serde_json::json!(error.to_string()),
                |(x, _)| serde_json::json!(x),
            );
            let probe = probe.lock().unwrap_or_else(|p| p.into_inner());
            let sizes = probe
                .sizes_presented
                .iter()
                .map(|(w, h)| format!("[{w},{h}]"))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"turns\":{},\"draws\":{},\"presented\":{},\"presented_after_reshow\":{},\"sizes_presented\":[{}],\"suspended_turns\":{},\"marker_x\":{}}}",
                probe.turns_with_ticks,
                probe.draws,
                probe.presented,
                probe.presented_after_reshow,
                sizes,
                probe.suspended_turns,
                marker_x,
            )
        }
    };
    let mut stage = 0u32;
    let pilot = move |frames: u64| {
        // Scripted in frames (fixed ticks), so host event clustering can
        // never squeeze a stage out of existence.
        let command = match stage {
            // Real resize through the window manager.
            0 if frames >= 10 => PilotCommand::Resize {
                width: 320,
                height: 180,
            },
            // Zero-size suspension and re-show, scripted at the host-fact
            // boundary: X11 cannot produce a literal zero-size window event.
            1 if frames >= 20 => PilotCommand::HostResize {
                width: 0,
                height: 0,
            },
            2 if frames >= 30 => PilotCommand::HostResize {
                width: 640,
                height: 360,
            },
            3 if frames >= 40 => PilotCommand::Input(RawInput::Key(RawKey {
                code: RawKeyCode::ArrowRight,
                pressed: true,
            })),
            4 if frames >= 41 => PilotCommand::Input(RawInput::Key(RawKey {
                code: RawKeyCode::ArrowRight,
                pressed: false,
            })),
            5 if frames >= 60 => PilotCommand::Close,
            _ => return vec![],
        };
        stage += 1;
        vec![command]
    };

    let report = run_windowed(
        "marrow windowed proof",
        640,
        360,
        WindowedHooks::new(compose, turn, draw, close, pilot),
    )
    .map_err(text)?;
    println!("{report}");

    let probe = probe.lock().unwrap_or_else(|p| p.into_inner());
    if probe.presented == 0 {
        return Err("no frame was ever presented".into());
    }
    if !probe.sizes_presented.contains(&(640, 360)) {
        return Err("no frame was presented at the opening size 640x360".into());
    }
    if !probe.sizes_presented.contains(&(320, 180)) {
        return Err("the scripted resize to 320x180 never reached a presented frame".into());
    }
    if probe.suspended_turns == 0 {
        return Err("zero-size suspension never arrived from the host".into());
    }
    if probe.presented_during_suspension != 0 {
        return Err(format!(
            "presented {} frame(s) during zero-size suspension",
            probe.presented_during_suspension
        ));
    }
    if probe.presented_after_reshow == 0 {
        return Err("no 640x360 frame was presented after re-show from suspension".into());
    }
    if !report.ends_with("\"marker_x\":2}") {
        return Err(format!(
            "the scripted key press did not move the marker: {report}"
        ));
    }
    if let Some(access) = *access_slot.lock().unwrap_or_else(|p| p.into_inner())
        && access.target_size().is_some()
    {
        return Err("session GPU state was not released on clean close".into());
    }

    // Verify the failure path releases the GPU session cleanly in a fresh
    // process (winit only allows one EventLoop per process). Fail loudly if
    // the current executable is not `testing-suite` so the check cannot vanish
    // silently on a rename.
    let exe = std::env::current_exe().map_err(text)?;
    if exe.file_stem().and_then(|s| s.to_str()) != Some("testing-suite") {
        return Err(format!(
            "cannot run --windowed-fail-check from unexpected executable: {}",
            exe.display()
        ));
    }
    let output = std::process::Command::new(exe)
        .arg("--windowed-fail-check")
        .output()
        .map_err(text)?;
    if !output.status.success() {
        return Err(format!(
            "windowed failure-cleanup check failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

/// The manual macOS keyboard pass: a real window with no scripted input, so
/// only key presses from outside the process flow. Arrow keys move the white
/// marker one cell per press. A cell is one pixel, so the window looks black;
/// the evidence is the JSON report with the marker's final cell, printed when
/// the window closes. The run fails if the marker cannot be read. Run it with
/// `cargo run -p testing-suite -- --manual-keyboard`.
pub fn manual_keyboard() -> Result<(), PlatformError> {
    use eng_platform::windowed::{WindowedHooks, run_windowed};
    use std::{cell::RefCell, rc::Rc};

    let marker = Rc::new(RefCell::new(None));
    let close = {
        let marker = Rc::clone(&marker);
        move |runtime: &LinkedRuntime| {
            *marker.borrow_mut() = Some(marker_cell(runtime));
            String::new()
        }
    };
    run_windowed(
        "marrow manual keyboard pass",
        640,
        360,
        WindowedHooks::new(
            |access| {
                let runtime = compose_game(access)?;
                let instruction = serde_json::json!({
                    "code": "testing.manual_keyboard",
                    "message": "The window looks black, because each cell is one pixel.",
                    "hint": "Press the arrow keys, then close the window to print the marker's cell.",
                });
                eprintln!("{instruction}");
                Ok(runtime)
            },
            run_turn,
            |runtime: &mut LinkedRuntime| runtime.draw().map_err(runtime_error_to_platform),
            close,
            |_| vec![],
        ),
    )?;
    let (x, y) = marker.take().unwrap_or_else(|| {
        Err(PlatformError::new(
            "platform.run_failed",
            "The run closed without reading the marker.",
            "Read it in the close hook.",
        ))
    })?;
    println!("{}", serde_json::json!({ "marker_x": x, "marker_y": y }));
    Ok(())
}

/// Runs a windowed session whose `turn` hook fails mid-run with
/// `platform.device_lost` and verifies that `run_windowed` propagates that
/// exact error code and releases the GPU session before returning.
pub fn windowed_failure_releases_session() -> Verdict {
    use eng_platform::windowed::{WindowedHooks, run_windowed};
    use std::sync::{Arc, Mutex};

    let failed_access: Arc<Mutex<Option<GpuAccess>>> = Arc::new(Mutex::new(None));
    let failed_compose = {
        let failed_access = Arc::clone(&failed_access);
        move |access: &GpuAccess| {
            *failed_access.lock().unwrap_or_else(|p| p.into_inner()) = Some(*access);
            compose_game(access)
        }
    };
    let failed_run = run_windowed(
        "marrow windowed failure-cleanup proof",
        320,
        180,
        WindowedHooks::new(
            failed_compose,
            |_, _, _| {
                Err(PlatformError::new(
                    "platform.device_lost",
                    "simulated unrecoverable hook failure",
                    "Restart the run.",
                ))
            },
            |_| Ok(()),
            |_| String::new(),
            |_| vec![],
        ),
    );
    match failed_run {
        Err(error) if error.code == "platform.device_lost" => {}
        other => {
            return Err(format!(
                "expected platform.device_lost from failing hook, got {other:?}"
            ));
        }
    }
    if let Some(access) = *failed_access.lock().unwrap_or_else(|p| p.into_inner())
        && access.target_size().is_some()
    {
        return Err("session GPU state was not released on mid-run hook failure".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_error_preserves_inner_cause_code_and_hint() -> Result<(), String> {
        let mut builder = eng_core::RuntimeBuilder::new();
        builder.import("failing", |brick| {
            brick.draw("fail", |_: eng_core::Tick| {
                Err(SystemError::new(
                    "platform.device_lost",
                    "unrecoverable GPU loss",
                    "Restart the run; the graphics device could not be recovered.",
                ))
            });
        });
        let mut runtime = builder.initialize().map_err(text)?;
        let _ = runtime.run(FrameCount(1));
        let Err(err) = runtime.draw() else {
            return Err("draw unexpectedly succeeded".into());
        };
        assert_eq!(err.code, "runtime.system_failed");
        let mapped = runtime_error_to_platform(err);
        assert_eq!(mapped.code, "platform.device_lost");
        assert!(
            mapped.message.contains("failing/fail") && mapped.message.contains("tick: 1"),
            "mapped message must preserve system and tick context, got: {}",
            mapped.message
        );
        assert_eq!(
            mapped.hint,
            "Restart the run; the graphics device could not be recovered."
        );
        Ok(())
    }

    #[test]
    fn input_lands_once_on_the_first_of_several_due_ticks() -> Verdict {
        use eng_platform::input::{RawInput, RawKey, RawKeyCode};
        let session = Session::create(&Mode::Dormant, AdapterOverride::None).map_err(text)?;
        let bricks = [
            keys::brick().map_err(text)?,
            renderer::brick(&session.access()).map_err(text)?,
        ];
        let manifest = GameManifest::parse("game.toml", GPU_GAME).map_err(text)?;
        let mut game = link(&manifest, &bricks).map_err(text)?;
        define(&mut game);
        game.entity("witness", |kind| {
            kind.uses(keys::NAME)
                .at_start(0)
                .inspect_with(|tick| BTreeMap::from([("tick".into(), InspectValue::U64(*tick))]))
                .on(|tick: &mut u64, _: &Key, me: &mut Me| {
                    *tick = me.tick().0;
                    Ok(())
                });
        });
        let mut runtime = game.initialize().map_err(text)?;
        let press = RawInput::Key(RawKey {
            code: RawKeyCode::ArrowRight,
            pressed: true,
        });
        run_turn(&mut runtime, 4, &[press]).map_err(text)?;
        assert_eq!(marker_cell(&runtime), Ok((2, 1)));
        let snapshots = runtime.inspect().map_err(text)?;
        let witness = snapshots.iter().find(|entity| entity.kind == "witness");
        assert_eq!(
            witness.and_then(|entity| entity.values.get("tick")),
            Some(&InspectValue::U64(1))
        );
        Ok(())
    }

    #[test]
    fn a_refused_manifest_keeps_its_code_and_place() -> Verdict {
        let refused = GameManifest::parse("game.toml", "[bricks.keys]\nversion = 1\n");
        let error = refused.err().ok_or("accepted a number as a version")?;
        let mapped = manifest_error_to_platform(error.clone());
        assert_eq!(
            (mapped.code, mapped.hint.as_str()),
            (error.code, error.hint)
        );
        assert!(mapped.message.starts_with("game.toml"), "{mapped:?}");
        assert!(mapped.message.ends_with(&error.message), "{mapped:?}");
        Ok(())
    }

    #[test]
    fn an_unreadable_marker_keeps_its_cause() -> Verdict {
        let session = Session::create(&Mode::Dormant, AdapterOverride::None).map_err(text)?;
        let source = format!("{GPU_GAME}\n[bricks.faulty]\nversion = \"1.0.0\"\n");
        let manifest = GameManifest::parse("game.toml", &source).map_err(text)?;
        let bricks = [
            keys::brick().map_err(text)?,
            renderer::brick(&session.access()).map_err(text)?,
            testing_faulty::brick().map_err(text)?,
        ];
        let linked = || link(&manifest, &bricks).map_err(text);

        let empty = linked()?.initialize().map_err(text)?;
        let missing = marker_cell(&empty).err().ok_or("found a marker")?;
        assert_eq!(missing.code, "platform.run_failed");
        assert!(missing.message.contains("marker x"), "{missing:?}");

        let mut game = linked()?;
        define(&mut game);
        let mut runtime = game.initialize().map_err(text)?;
        let stopped = runtime.run(FrameCount(testing_faulty::TICK));
        assert!(stopped.is_err_and(|error| error.code == "runtime.system_failed"));
        let failed = marker_cell(&runtime).map_err(|error| error.code);
        assert_eq!(failed, Err("runtime.failed"));
        Ok(())
    }

    #[test]
    fn arrow_keys_map_to_fixture_movement_codes() {
        use eng_platform::input::RawKeyCode;
        assert_eq!(key_code(RawKeyCode::ArrowLeft), Some(0));
        assert_eq!(key_code(RawKeyCode::ArrowRight), Some(1));
        assert_eq!(key_code(RawKeyCode::ArrowUp), Some(2));
        assert_eq!(key_code(RawKeyCode::ArrowDown), Some(3));
        assert_eq!(key_code(RawKeyCode::Space), None);
        assert_eq!(key_code(RawKeyCode::Unidentified), None);
    }

    #[test]
    fn runtime_error_to_platform_preserves_system_and_tick_without_cause() {
        let mut err = eng_core::RuntimeError::new(
            "runtime.failed",
            "tick failed directly",
            "Check the failing system.",
        );
        err.system = Some("demo/step".into());
        err.tick = Some(eng_core::Tick(7));
        let mapped = runtime_error_to_platform(err);
        assert_eq!(mapped.code, "runtime.failed");
        assert!(
            mapped.message.contains("tick failed directly")
                && mapped.message.contains("demo/step")
                && mapped.message.contains("tick: 7"),
            "mapped message must preserve message, system, and tick without cause, got: {}",
            mapped.message
        );
        assert_eq!(mapped.hint, "Check the failing system.");
    }
}
