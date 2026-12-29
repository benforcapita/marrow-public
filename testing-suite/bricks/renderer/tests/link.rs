//! The fixture renderer: manifest parity under linking, and drawing through
//! the captured access handle.

use eng_gpu::{AdapterOverride, Mode, Session};

const GAME: &str = "\n[bricks.renderer]\nversion = \"1.0.0\"\n";

fn text<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

fn link_renderer(session: &Session) -> Result<eng_brick::LinkedRuntime, String> {
    let access = session.access();
    let bricks = vec![testing_renderer::brick(&access).map_err(text)?];
    let manifest = eng_brick::GameManifest::parse("game.toml", GAME).map_err(text)?;
    let linked = eng_brick::link(&manifest, &bricks).map_err(text)?;
    linked.initialize().map_err(text)
}

#[test]
fn a_dormant_access_draw_is_a_clean_no_op() -> Result<(), String> {
    let session = Session::create(&Mode::Dormant, AdapterOverride::None).map_err(text)?;
    let mut runtime = link_renderer(&session)?;
    runtime.run(eng_core::FrameCount(3)).map_err(text)?;
    runtime.draw().map_err(text)?;
    Ok(())
}

#[test]
fn an_empty_offscreen_draw_reads_back_black() -> Result<(), String> {
    let session = Session::create(
        &Mode::Offscreen {
            width: 64,
            height: 36,
        },
        AdapterOverride::Auto,
    )
    .map_err(text)?;
    let mut runtime = link_renderer(&session)?;
    runtime.run(eng_core::FrameCount(2)).map_err(text)?;
    runtime.draw().map_err(text)?;
    let bytes = session.readback().map_err(text)?;
    assert_eq!(bytes.len(), 64 * 36 * 4);
    assert!(
        bytes.chunks_exact(4).all(|pixel| pixel == [0, 0, 0, 255]),
        "an empty frame was not black"
    );
    Ok(())
}

#[test]
fn mid_frame_device_loss_does_not_fail_the_runtime() -> Result<(), String> {
    let session = Session::create(
        &Mode::Offscreen {
            width: 64,
            height: 36,
        },
        AdapterOverride::Auto,
    )
    .map_err(text)?;
    let access = session.access();
    let mut builder = eng_core::RuntimeBuilder::new();
    builder.import("loss-probe", move |brick| {
        brick.draw("probe", move |tick: eng_core::Tick| {
            let drawn = access
                .frame(|frame| {
                    if tick.0 == 1 {
                        let device = frame.device().clone();
                        device.destroy();
                        let _ = device.poll(wgpu::PollType::Wait {
                            submission_index: None,
                            timeout: None,
                        });
                    }
                })
                .map_err(|error| {
                    eng_core::SystemError::new(error.code, error.message, "restart")
                })?;
            // Tick 1 loses the device mid-frame (Ok(false)); tick 2 recovers (Ok(true)).
            let _ = drawn;
            Ok(())
        });
    });
    let mut runtime = builder.initialize().map_err(text)?;
    runtime.run(eng_core::FrameCount(1)).map_err(text)?;
    // Mid-frame loss must NOT fail the runtime.
    runtime.draw().map_err(text)?;
    assert!(
        !runtime.is_failed(),
        "mid-frame device loss must not mark the runtime failed"
    );
    // Next tick + draw must still run cleanly (runtime not marked failed) and recover.
    runtime.run(eng_core::FrameCount(1)).map_err(text)?;
    runtime.draw().map_err(text)?;
    assert!(!runtime.is_failed());
    let bytes = session.readback().map_err(text)?;
    assert_eq!(bytes.len(), 64 * 36 * 4);
    Ok(())
}
