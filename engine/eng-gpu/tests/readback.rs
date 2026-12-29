//! Readback: the offscreen target as exact bytes, and loss recovery.

use eng_gpu::{AdapterOverride, GpuAccess, GpuError, Mode, Session};

// Sixty pixels wide makes the copy rows 240 bytes, under the 256-byte copy
// alignment: if readback forgot to strip padding, these tests fail.
const OFFSCREEN: Mode = Mode::Offscreen {
    width: 60,
    height: 36,
};

fn clear(access: &GpuAccess, r: f64, g: f64, b: f64) -> Result<(), GpuError> {
    access.frame(|frame| {
        let view = frame.target();
        let pass = frame
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        drop(pass);
    })?;
    Ok(())
}

fn write_pixel(access: &GpuAccess, x: u32, y: u32, rgba: [u8; 4]) -> Result<(), GpuError> {
    access.frame(|frame| {
        frame.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: frame.target_texture(),
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: None,
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    })?;
    Ok(())
}

#[test]
fn a_solid_clear_reads_back_exactly() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    clear(&session.access(), 1.0, 0.0, 0.0)?;
    let bytes = session.readback()?;
    assert_eq!(bytes.len(), 60 * 36 * 4, "padding leaked into readback");
    assert!(
        bytes.chunks_exact(4).all(|pixel| pixel == [255, 0, 0, 255]),
        "a pixel was not solid red"
    );
    Ok(())
}

#[test]
fn written_pixels_read_back_where_written() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    clear(&session.access(), 0.0, 0.0, 0.0)?;
    write_pixel(&session.access(), 10, 20, [0, 255, 0, 255])?;
    write_pixel(&session.access(), 59, 35, [255, 255, 255, 255])?;
    let bytes = session.readback()?;
    let at = |x: usize, y: usize| &bytes[(y * 60 + x) * 4..][..4];
    assert_eq!(at(10, 20), &[0, 255, 0, 255], "green pixel missing");
    assert_eq!(at(59, 35), &[255, 255, 255, 255], "corner pixel missing");
    let mut strays = 0;
    for (index, pixel) in bytes.chunks_exact(4).enumerate() {
        let (x, y) = (index % 60, index / 60);
        if (x, y) != (10, 20) && (x, y) != (59, 35) && pixel != [0, 0, 0, 255] {
            strays += 1;
        }
    }
    assert_eq!(strays, 0, "pixels outside the writes changed");
    Ok(())
}

#[test]
fn recreation_keeps_the_frame_byte_identical() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    let access = session.access();
    clear(&access, 1.0, 0.0, 0.0)?;
    let before = session.readback()?;
    assert!(
        before
            .chunks_exact(4)
            .all(|pixel| pixel == [255, 0, 0, 255]),
        "pre-loss frame was not solid red"
    );
    let mut device = None;
    access.frame(|frame| device = Some(frame.device().clone()))?;
    if let Some(device) = device {
        device.destroy();
    }
    session.recreate()?;
    clear(&access, 1.0, 0.0, 0.0)?;
    let after = session.readback()?;
    assert_eq!(before, after, "recreation changed the frame");
    Ok(())
}

#[test]
fn a_zero_sized_target_fails_readback_closed() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    session.resize(0, 0)?;
    let mut ran = false;
    session.access().frame(|_| ran = true)?;
    assert!(!ran, "a suspended frame drew");
    let error = session.readback().err();
    assert!(error.is_some(), "readback on a suspended target succeeded");
    if let Some(error) = error {
        assert_eq!(error.code, "platform.readback_failed");
    }
    session.resize(60, 36)?;
    clear(&session.access(), 1.0, 0.0, 0.0)?;
    assert_eq!(session.readback()?.len(), 60 * 36 * 4);
    Ok(())
}

#[test]
fn recreation_at_zero_size_recovers_on_wake() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    session.resize(0, 0)?;
    session.recreate()?;
    let mut ran = false;
    session.access().frame(|_| ran = true)?;
    assert!(!ran, "a suspended frame drew after recreation");
    session.resize(60, 36)?;
    clear(&session.access(), 1.0, 0.0, 0.0)?;
    let bytes = session.readback()?;
    assert!(
        bytes.chunks_exact(4).all(|pixel| pixel == [255, 0, 0, 255]),
        "the target did not rebuild on the new device"
    );
    Ok(())
}

#[test]
fn a_dormant_session_fails_readback_closed() -> Result<(), GpuError> {
    let session = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    let error = session.readback().err();
    assert!(error.is_some(), "readback on a dormant session succeeded");
    if let Some(error) = error {
        assert_eq!(error.code, "platform.readback_failed");
    }
    Ok(())
}

#[test]
fn readback_on_a_lost_device_returns_device_lost_without_panicking() -> Result<(), GpuError> {
    let session = Session::create(&OFFSCREEN, AdapterOverride::Auto)?;
    clear(&session.access(), 0.0, 0.0, 1.0)?;
    session.destroy_device()?;
    let Err(error) = session.readback() else {
        return Err(GpuError::new(
            "test.expected_error",
            "readback on a lost device unexpectedly succeeded",
            "",
        ));
    };
    assert_eq!(error.code, "platform.device_lost");
    Ok(())
}
