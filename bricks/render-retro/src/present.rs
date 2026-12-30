//! Draws one tick into one frame, in 2D or in 3D, with the text over it.

use std::sync::Arc;

use eng_assets::Image;
use eng_core::SystemError;
use eng_gpu::{Frame, GpuAccess, GpuError};

use crate::requests::{Scene, View};
use crate::{deep, enlarge, flat, quads, solids};

/// Draws the picture and shows it in the window, which is black when there is none.
pub fn present(access: &GpuAccess, scene: Option<&Scene>) -> Result<(), SystemError> {
    let mut drawn = Ok(());
    access
        .frame(|frame| {
            if let Some(scene) = scene {
                drawn = draw(frame, scene);
            } else {
                let window = frame.target();
                let black = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
                drop(pass(frame, &window, black, None));
            }
        })
        .and(drawn)
        .map_err(|error| {
            SystemError::new(
                error.code,
                // The hint of a GpuError is text of its own, and ours is fixed.
                format!("{} {}", error.message, error.hint),
                "Follow the advice in the message, then start the run again.",
            )
        })
}

fn draw(frame: &mut Frame<'_>, scene: &Scene) -> Result<(), GpuError> {
    let (width, height, background) = match scene.view {
        View::Flat(view) => (view.width, view.height, view.background),
        View::Deep(view) => (view.width, view.height, view.background),
    };
    let size = (width as u32, height as u32);
    let target = frame.picture(size.0, size.1)?;
    let [r, g, b, _] = (background as u32)
        .to_be_bytes()
        .map(|part| f64::from(part) / 255.0);
    let background = wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 });
    match scene.view {
        View::Flat(view) => {
            quads::draw(
                frame,
                &target,
                size,
                background,
                &flat::arrange(scene, view),
            )?;
        }
        View::Deep(view) => {
            solids::draw(frame, &target, background, &deep::arrange(scene, view))?;
            let text = flat::text(scene, width, height);
            if !text.is_empty() {
                quads::draw(frame, &target, size, wgpu::LoadOp::Load, &text)?;
            }
        }
    }
    enlarge::draw(frame, &target.color, size);
    Ok(())
}

/// One pass over a color target, and over a depth that starts at the far end.
pub fn pass<'e>(
    frame: &'e mut Frame<'_>,
    color: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    depth: Option<&wgpu::TextureView>,
) -> wgpu::RenderPass<'e> {
    frame
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render-retro"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
}

/// An image of the library on the graphics device.
pub fn image(frame: &mut Frame<'_>, id: &str, pixels: &Image) -> Arc<wgpu::Texture> {
    frame.texture(&format!("image/{id}"), |device, queue| {
        upload(device, queue, pixels)
    })
}

pub fn upload(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width: image.width,
        height: image.height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("render-retro image"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        texture.as_image_copy(),
        &image.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(image.width * 4),
            rows_per_image: None,
        },
        size,
    );
    texture
}

/// The bytes of a buffer, or an error where wgpu would panic, because a graphics
/// device limits the size of one. What the library keeps there is always smaller.
pub fn fits(limit: u64, count: usize, each: usize) -> Result<usize, GpuError> {
    let bytes = count * each;
    if bytes as u64 <= limit {
        return Ok(bytes);
    }
    Err(GpuError::new(
        "render.invalid_draw",
        format!(
            "This tick asks for too much at once: {bytes} bytes, and the graphics device takes {limit}."
        ),
        "Ask for fewer things in one tick. In 2D, larger tiles help too.",
    ))
}

/// A buffer with these bytes, of which there is at least one: a graphics device
/// binds no empty buffer.
pub fn filled(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    usage: wgpu::BufferUsages,
    bytes: &[u8],
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes);
    buffer
}

#[cfg(test)]
mod tests {
    use super::fits;

    #[test]
    fn a_buffer_may_be_as_big_as_the_limit_and_no_bigger() {
        assert_eq!(fits(256, 0, 256), Ok(0));
        assert_eq!(fits(256, 2, 128), Ok(256));
        for (count, each) in [(257, 1), (2, 129)] {
            let code = fits(256, count, each).map_err(|error| error.code);
            assert_eq!(code, Err("render.invalid_draw"), "{count} of {each}");
        }
    }
}
