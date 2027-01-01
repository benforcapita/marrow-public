//! The access handle: frame scoping, suspension, reentrancy, device loss and the keyed store.

use eng_gpu::{AdapterOverride, GpuError, Mode, Session};

const OFFSCREEN: Mode = Mode::Offscreen {
    width: 64,
    height: 36,
};

const SOLID_RED: &str = r"
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    return vec4f(0.0);
}

@fragment
fn fs_main() -> @location(0) vec4f {
    return vec4f(1.0, 0.0, 0.0, 1.0);
}
";

fn solid_red(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("solid-red"),
        source: wgpu::ShaderSource::Wgsl(SOLID_RED.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("solid-red"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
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
fn a_dormant_frame_never_runs() -> Result<(), GpuError> {
    let session = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    let access = session.access();
    let mut ran = false;
    let drawn = access.frame(|_| ran = true)?;
    assert!(!ran, "a dormant frame drew");
    assert!(!drawn, "a dormant frame reported drawn");
    Ok(())
}

#[test]
fn a_zero_sized_frame_never_runs_and_resizing_wakes_it() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    session.resize(0, 0)?;
    let access = session.access();
    let mut ran = false;
    let drawn = access.frame(|_| ran = true)?;
    assert!(!ran, "a zero-sized frame drew");
    assert!(!drawn, "a zero-sized frame reported drawn");
    session.resize(64, 36)?;
    let drawn = access.frame(|_| ran = true)?;
    assert!(ran, "a live frame did not draw");
    assert!(drawn, "a live frame did not report drawn");
    Ok(())
}

#[test]
fn the_store_creates_a_resource_once() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut created = 0u32;
    for _ in 0..3 {
        access.frame(|frame| {
            frame.pipeline("solid-red", |device| {
                created += 1;
                solid_red(device)
            });
        })?;
    }
    assert_eq!(created, 1, "the store rebuilt a live resource");
    Ok(())
}

#[test]
fn forgotten_textures_are_made_again() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut filled = 0u32;
    let mut draw = || {
        access.frame(|frame| {
            frame.texture("image/hero", |device, _| {
                filled += 1;
                device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
            });
        })
    };
    draw()?;
    access.forget_uploads()?;
    draw()?;
    assert_eq!(filled, 2, "the old texture stayed on the device");
    Ok(())
}

#[test]
fn forgetting_uploads_remakes_buffers_and_keeps_pipelines() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let (mut buffers, mut pipelines) = (0u32, 0u32);
    let mut draw = || {
        access.frame(|frame| {
            frame.buffer("mesh/hero", |device, _| {
                buffers += 1;
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 4,
                    usage: wgpu::BufferUsages::VERTEX,
                    mapped_at_creation: false,
                })
            });
            frame.pipeline("solid-red", |device| {
                pipelines += 1;
                solid_red(device)
            });
        })
    };
    draw()?;
    access.forget_uploads()?;
    draw()?;
    assert_eq!((buffers, pipelines), (2, 1));
    Ok(())
}

#[test]
fn forgetting_uploads_inside_a_frame_is_refused() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut nested = None;
    access.frame(|_| nested = access.forget_uploads().err().map(|e| e.code))?;
    assert_eq!(nested, Some("platform.reentrant_frame"));
    Ok(())
}

#[test]
fn a_dormant_session_has_no_uploads_to_forget() -> Result<(), GpuError> {
    let session = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    session.access().forget_uploads()
}

#[test]
fn recreation_rebuilds_pipelines_after_device_destroy() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut created = 0u32;
    let mut device = None;
    access.frame(|frame| {
        frame.pipeline("solid-red", |d| {
            created += 1;
            solid_red(d)
        });
        device = Some(frame.device().clone());
    })?;
    assert_eq!(created, 1);
    if let Some(device) = device {
        device.destroy();
    }
    session.recreate()?;
    access.frame(|frame| {
        frame.pipeline("solid-red", |d| {
            created += 1;
            solid_red(d)
        });
    })?;
    assert_eq!(
        created, 2,
        "recreation kept a pipeline from the lost device"
    );
    Ok(())
}

#[test]
fn device_loss_is_detected_and_recovered_on_next_frame() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut created = 0u32;
    let mut device = None;
    access.frame(|frame| {
        frame.pipeline("solid-red", |d| {
            created += 1;
            solid_red(d)
        });
        device = Some(frame.device().clone());
    })?;
    assert_eq!(created, 1);
    if let Some(device) = device {
        lose(&device);
    }
    access.frame(|frame| {
        frame.pipeline("solid-red", |d| {
            created += 1;
            solid_red(d)
        });
    })?;
    assert_eq!(
        created, 2,
        "frame() did not detect device loss and rebuild pipelines"
    );
    Ok(())
}

#[test]
fn reentrant_calls_return_typed_error_instead_of_deadlocking() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut nested_frame = None;
    let mut nested_resize = None;
    let mut nested_readback = None;
    let mut nested_recreate = None;
    access.frame(|_| {
        nested_frame = access.frame(|_| {}).err().map(|e| e.code);
        nested_resize = session.resize(32, 32).err().map(|e| e.code);
        nested_readback = session.readback().err().map(|e| e.code);
        nested_recreate = session.recreate().err().map(|e| e.code);
    })?;
    assert_eq!(nested_frame, Some("platform.reentrant_frame"));
    assert_eq!(nested_resize, Some("platform.reentrant_frame"));
    assert_eq!(nested_readback, Some("platform.reentrant_frame"));
    assert_eq!(nested_recreate, Some("platform.reentrant_frame"));
    Ok(())
}

#[test]
fn resizing_a_dormant_session_is_a_no_op() -> Result<(), GpuError> {
    let session = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    session.resize(0, 0)?;
    session.resize(64, 36)?;
    Ok(())
}

#[test]
fn the_host_can_read_the_target_size_without_opening_a_frame() -> Result<(), String> {
    let session = match Session::create(
        &Mode::Offscreen {
            width: 64,
            height: 36,
        },
        AdapterOverride::Auto,
    ) {
        Ok(session) => session,
        Err(error) => return Err(format!("no adapter available: {error:?}")),
    };
    let access = session.access();
    if access.target_size() != Some((64, 36)) {
        return Err(format!("size was {:?}", access.target_size()));
    }
    session
        .resize(32, 18)
        .map_err(|error| format!("resize failed: {error:?}"))?;
    if access.target_size() != Some((32, 18)) {
        return Err(format!(
            "after resize the size was {:?}",
            access.target_size()
        ));
    }
    session
        .resize(0, 0)
        .map_err(|error| format!("suspend resize failed: {error:?}"))?;
    if access.target_size() != Some((0, 0)) {
        return Err(format!("suspended size was {:?}", access.target_size()));
    }
    Ok(())
}

#[test]
fn a_dormant_session_has_no_target_size() -> Result<(), String> {
    let session = match Session::create(&Mode::Dormant, AdapterOverride::None) {
        Ok(session) => session,
        Err(error) => return Err(format!("dormant creation failed: {error:?}")),
    };
    if session.access().target_size().is_some() {
        return Err("a dormant session reported a target size".into());
    }
    Ok(())
}

#[test]
fn recreate_on_a_healthy_device_invalidates_pipelines_and_rebuilds_them() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let created = std::cell::Cell::new(0u32);
    let make = |device: &wgpu::Device| {
        created.set(created.get() + 1);
        solid_red(device)
    };
    access.frame(|frame| {
        let _ = frame.pipeline("healthy-recreate", make);
    })?;
    assert_eq!(created.get(), 1);
    session.recreate()?;
    access.frame(|frame| {
        let _ = frame.pipeline("healthy-recreate", make);
    })?;
    assert_eq!(
        created.get(),
        2,
        "explicit recreate() on a healthy device must drop stored pipelines so they rebuild"
    );
    Ok(())
}

#[test]
fn mid_frame_device_loss_returns_false_and_recovers_on_next_frame() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    let mut created = 0u32;
    let first = access.frame(|frame| {
        frame.pipeline("solid-red", |d| {
            created += 1;
            solid_red(d)
        });
    })?;
    assert!(first);
    assert_eq!(created, 1);

    // Destroy and poll inside the frame closure so the lost flag is set during
    // the frame: frame() must return Ok(false) (not an error) and leave the
    // flag set so the next frame recovers automatically.
    let lost_frame = access.frame(|frame| {
        let device = frame.device().clone();
        lose(&device);
    })?;
    assert!(
        !lost_frame,
        "frame() must return Ok(false) when the device is lost during the frame"
    );

    let recovered = access.frame(|frame| {
        frame.pipeline("solid-red", |d| {
            created += 1;
            solid_red(d)
        });
    })?;
    assert!(
        recovered,
        "the next frame after mid-frame loss must recover"
    );
    assert_eq!(
        created, 2,
        "recovery after mid-frame loss must invalidate and rebuild pipelines"
    );
    Ok(())
}

#[test]
fn mid_frame_device_loss_with_buffer_write_and_pass_returns_false_and_recovers()
-> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();

    // Destroy and poll inside the closure, then keep issuing the same calls
    // a renderer brick makes (create_buffer, write_buffer, render pass).
    // The uncaptured-error handler must suppress validation errors on the
    // already-lost device instead of panicking, returning Ok(false).
    let lost_frame = access.frame(|frame| {
        let device = frame.device().clone();
        lose(&device);
        let buffer = frame.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("lost-device vertex buffer"),
            size: 16,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        frame.queue().write_buffer(&buffer, 0, &[0u8; 16]);
        let view = frame.target();
        let _pass = frame
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lost-device pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
    })?;
    assert!(
        !lost_frame,
        "frame() must return Ok(false) without panicking when device is lost mid-draw"
    );

    // Next frame must recreate the device and draw cleanly.
    let recovered = access.frame(|frame| {
        let view = frame.target();
        let _pass = frame
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("recovered pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
    })?;
    assert!(recovered);
    let pixels = session.readback()?;
    assert_eq!(&pixels[0..4], &[0, 255, 0, 255]);
    Ok(())
}

#[test]
fn repeated_device_loss_between_successful_frames_returns_device_lost_error() -> Result<(), GpuError>
{
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();

    // Two losses separated by a single successful frame do NOT reset the streak
    // (a single Ok(true) does not prove a shader-hang won't trigger right after
    // submit), and the third loss escalates to platform.device_lost.
    assert!(access.frame(|_| {})?);
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // recovery #1
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // recovery #2
    session.destroy_device()?;
    let third = access.frame(|_| {}); // recovery #3 -> platform.device_lost
    let Err(error) = third else {
        return Err(GpuError::new(
            "test.expected_error",
            "expected third loss between frames to return platform.device_lost",
            "",
        ));
    };
    assert_eq!(error.code, "platform.device_lost");
    assert!(
        error
            .message
            .contains("3 times without 60 clean frames in between")
    );

    // Calling frame() again without recreate() must not grow the reported count.
    let Err(repeat_error) = access.frame(|_| {}) else {
        return Err(GpuError::new(
            "test.expected_error",
            "expected repeated frame after device_lost to keep returning platform.device_lost",
            "",
        ));
    };
    assert_eq!(repeat_error.code, "platform.device_lost");
    assert!(
        repeat_error
            .message
            .contains("3 times without 60 clean frames in between")
    );

    // 59 clean frames after recovery #2 (recovery #2 itself + 58 more) do NOT
    // reset the streak: a third loss still returns platform.device_lost.
    session.recreate()?;
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // recovery #1 (clean frame #1)
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // recovery #2 (clean frame #1)
    for _ in 0..58 {
        assert!(access.frame(|_| {})?);
    }
    session.destroy_device()?;
    let Err(at_59) = access.frame(|_| {}) else {
        return Err(GpuError::new(
            "test.expected_error",
            "expected third loss after 59 clean frames to return platform.device_lost",
            "",
        ));
    };
    assert_eq!(at_59.code, "platform.device_lost");

    // 60 clean frames after recovery #2 (recovery #2 itself + 59 more) DO reset
    // the streak so sporadic losses separated by healthy runs still recover.
    session.recreate()?;
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // recovery #1
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // recovery #2 (clean frame #1)
    for _ in 0..59 {
        assert!(access.frame(|_| {})?);
    }
    session.destroy_device()?;
    assert!(access.frame(|_| {})?); // streak was reset, so recovery #1 succeeds
    Ok(())
}

#[test]
#[should_panic(expected = "unhandled wgpu device error")]
fn uncaptured_error_on_a_live_device_stays_loud() {
    let Ok(session) = Session::create(&OFFSCREEN, AdapterOverride::Auto) else {
        return;
    };
    let access = session.access();
    let _ = access.frame(|frame| {
        // Writing past the end of a valid buffer on a healthy device triggers a
        // wgpu validation error; our on_uncaptured_error handler must panic when
        // the device is live (only suppressing errors when `lost` is set).
        let buffer = frame.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("too small"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        frame.queue().write_buffer(&buffer, 0, &[0u8; 16]);
    });
}
