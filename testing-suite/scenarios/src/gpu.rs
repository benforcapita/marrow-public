//! The GPU fixture: a small game drawn through the runtime-mediated handoff.
//! The host creates the session, passes the access into the renderer's
//! constructor and never touches a pixel itself; the harness injects `Key`
//! events and the fixture entity answers `Refresh` with `Paint`.

use std::collections::BTreeMap;

use eng_brick::{GameManifest, LinkedGame, LinkedRuntime, link};
use eng_core::{FrameCount, InspectValue, Me, SystemError};
use eng_gpu::{AdapterOverride, Mode, Session};
use testing_keys::{self as keys, Key};
use testing_renderer::{self as renderer, Paint, Refresh};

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
/// presses and paints the static cells plus the marker when the renderer asks.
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

    fn paint(&mut self, _: &Refresh, me: &mut Me) -> Outcome {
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
            .on(Fixture::paint);
    });
}

/// Composes the handoff exactly as a runner would: create the session, pass
/// the access into the renderer constructor, link, initialize.
fn gpu_game(mode: &Mode, adapter: AdapterOverride) -> Result<(LinkedRuntime, Session), String> {
    let session = Session::create(mode, adapter).map_err(text)?;
    let access = session.access();
    let bricks = vec![
        keys::brick().map_err(text)?,
        renderer::brick(&access).map_err(text)?,
    ];
    let manifest = GameManifest::parse("game.toml", GPU_GAME).map_err(text)?;
    let mut linked = link(&manifest, &bricks).map_err(text)?;
    define(&mut linked);
    let runtime = linked.initialize().map_err(text)?;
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
