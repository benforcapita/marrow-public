//! The picture: a target of its own size, apart from the window or offscreen
//! target, that the host reads back. And the store that uploads content once.

use eng_gpu::{AdapterOverride, Frame, GpuError, Mode, Session};

const WINDOW: Mode = Mode::Offscreen {
    width: 20,
    height: 10,
};
const TEAL: [u8; 4] = [0, 128, 255, 255];

fn session() -> Result<Session, GpuError> {
    Session::create(&WINDOW, AdapterOverride::Auto)
}

/// Clears a picture of this size to teal, and its depth to 1.
fn paint(frame: &mut Frame<'_>, width: u32, height: u32) -> Result<(), GpuError> {
    let target = frame.picture(width, height)?;
    let color = wgpu::Color {
        r: 0.0,
        g: 128.0 / 255.0,
        b: 1.0,
        a: 1.0,
    };
    frame
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("paint"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    Ok(())
}

fn draw(session: &Session, width: u32, height: u32) -> Result<(), GpuError> {
    let mut painted = Ok(());
    session
        .access()
        .frame(|frame| painted = paint(frame, width, height))?;
    painted
}

fn code<T>(result: Result<T, GpuError>) -> Option<&'static str> {
    result.err().map(|error| error.code)
}

#[test]
fn a_picture_reads_back_exactly_at_its_own_size() -> Result<(), GpuError> {
    let session = session()?;
    // 65 pixels make rows of 260 bytes, which the copy pads to 512.
    for (width, height) in [(64, 36), (65, 37), (64, 36), (1, 1)] {
        draw(&session, width, height)?;
        let picture = session.picture()?;
        assert_eq!((picture.width, picture.height), (width, height));
        assert_eq!(picture.rgba.len(), (width * height * 4) as usize);
        assert!(picture.rgba.chunks_exact(4).all(|pixel| pixel == TEAL));
    }
    // The window's own target is untouched.
    assert_eq!(session.readback()?.len(), 20 * 10 * 4);
    Ok(())
}

#[test]
fn an_old_picture_is_never_read() -> Result<(), GpuError> {
    let session = session()?;
    assert_eq!(code(session.picture()), Some("platform.no_picture"));
    draw(&session, 8, 8)?;
    session.picture()?;
    session.picture()?;
    session.access().frame(|_| {})?;
    assert_eq!(code(session.picture()), Some("platform.no_picture"));
    draw(&session, 8, 8)?;
    session.resize(0, 0)?;
    assert!(!session.access().frame(|_| {})?);
    assert_eq!(code(session.picture()), Some("platform.no_picture"));
    let dormant = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    assert_eq!(code(dormant.picture()), Some("platform.no_picture"));
    Ok(())
}

#[test]
fn a_size_the_device_cannot_hold_is_refused() -> Result<(), GpuError> {
    let session = session()?;
    let limit = session.texture_dimension_limit()?.unwrap_or_default();
    for (width, height) in [(0, 8), (8, 0), (limit + 1, 8), (8, limit + 1)] {
        let refused = code(draw(&session, width, height));
        assert_eq!(refused, Some("platform.invalid_target"), "{width}x{height}");
        assert_eq!(code(session.picture()), Some("platform.no_picture"));
    }
    Ok(())
}

#[test]
fn a_lost_device_is_named_and_the_next_picture_is_the_same() -> Result<(), GpuError> {
    let session = session()?;
    draw(&session, 9, 5)?;
    let before = session.picture()?;
    session.destroy_device()?;
    assert_eq!(code(session.picture()), Some("platform.device_lost"));
    draw(&session, 9, 5)?;
    assert_eq!(session.picture()?, before);
    Ok(())
}

fn texture(device: &wgpu::Device) -> wgpu::Texture {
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
}

fn buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: false,
    })
}

#[test]
fn content_is_uploaded_once_for_each_key_and_again_after_a_loss() -> Result<(), GpuError> {
    let session = session()?;
    let mut uploads = Vec::new();
    for round in 0..3 {
        if round == 2 {
            session.recreate()?;
        }
        session.access().frame(|frame| {
            for key in ["image/a", "image/b"] {
                frame.texture(key, |device, _| {
                    uploads.push((round, "texture", key));
                    texture(device)
                });
                // The same key names a buffer of its own.
                frame.buffer(key, |device, _| {
                    uploads.push((round, "buffer", key));
                    buffer(device)
                });
            }
        })?;
    }
    let each = |round| {
        ["image/a", "image/b"]
            .into_iter()
            .flat_map(move |key| [(round, "texture", key), (round, "buffer", key)])
    };
    assert_eq!(uploads, each(0).chain(each(2)).collect::<Vec<_>>());
    Ok(())
}

#[test]
fn a_minimized_window_is_named_as_the_reason() -> Result<(), GpuError> {
    let session = session()?;
    session.resize(0, 0)?;
    session.access().frame(|_| {})?;
    let hidden = session
        .picture()
        .err()
        .ok_or_else(|| GpuError::new("test", "a picture", ""))?;
    session.resize(20, 10)?;
    session.access().frame(|_| {})?;
    let unasked = session
        .picture()
        .err()
        .ok_or_else(|| GpuError::new("test", "a picture", ""))?;
    assert_eq!(
        (hidden.code, unasked.code),
        ("platform.no_picture", "platform.no_picture")
    );
    assert!(
        hidden.hint.contains("window") && !unasked.hint.contains("window"),
        "{hidden} {unasked}"
    );
    for (width, height) in [(0, 10), (20, 0)] {
        session.resize(width, height)?;
        let flat = session.picture().err().map(|error| error.hint);
        assert_eq!(flat, Some(hidden.hint.clone()), "{width}x{height}");
    }
    Ok(())
}
