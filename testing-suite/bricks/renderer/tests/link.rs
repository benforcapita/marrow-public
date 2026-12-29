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

/// Destroys the device and delivers its lost callback, as a driver reset does.
#[expect(
    clippy::disallowed_methods,
    reason = "Only a test loses a device on purpose."
)]
fn lose(device: &wgpu::Device) {
    device.destroy();
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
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
    let drawn_results: &'static std::sync::Mutex<Vec<bool>> =
        Box::leak(Box::new(std::sync::Mutex::new(Vec::new())));
    builder.import("loss-probe", move |brick| {
        brick.draw("probe", move |tick: eng_core::Tick| {
            let drawn = access
                .frame(|frame| {
                    if tick.0 == 1 {
                        lose(frame.device());
                    } else {
                        let view = frame.target();
                        let _pass =
                            frame
                                .encoder()
                                .begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("loss-probe clear"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: &view,
                                        depth_slice: None,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(wgpu::Color::BLUE),
                                            store: wgpu::StoreOp::Store,
                                        },
                                    })],
                                    depth_stencil_attachment: None,
                                    timestamp_writes: None,
                                    occlusion_query_set: None,
                                    multiview_mask: None,
                                });
                    }
                })
                .map_err(|error| {
                    eng_core::SystemError::new(error.code, error.message, "restart")
                })?;
            drawn_results
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(drawn);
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
    let outcomes = drawn_results
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    assert_eq!(
        outcomes,
        vec![false, true],
        "tick 1 must return Ok(false) on mid-frame loss and tick 2 must recover with Ok(true)"
    );
    let bytes = session.readback().map_err(text)?;
    assert_eq!(bytes.len(), 64 * 36 * 4);
    assert!(
        bytes.chunks_exact(4).all(|pixel| pixel == [0, 0, 255, 255]),
        "recovered tick 2 frame did not draw solid blue"
    );
    Ok(())
}
