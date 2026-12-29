//! The picture: what a game shows, at the size the game asks for. It is apart
//! from the window, so its size never depends on the window's. A minimized window
//! draws nothing, and so has no picture. Renderer
//! bricks draw into it; the host reads it back.

use crate::GpuError;
use crate::session::{target_texture, validate_target_size};

/// Where a renderer draws this frame's picture. `color` is `Rgba8Unorm` and can
/// also be sampled; `depth` is `Depth32Float`. Nothing in them survives from an
/// earlier frame that a renderer should rely on: clear both.
pub struct PictureTarget {
    pub color: wgpu::TextureView,
    pub depth: wgpu::TextureView,
}

/// A finished picture as tightly packed RGBA8 bytes, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The textures behind the picture, kept while its size stays the same.
pub(crate) struct PictureTextures {
    pub(crate) color: wgpu::Texture,
    depth: wgpu::Texture,
    /// Whether the latest frame drew it.
    pub(crate) drawn: bool,
}

impl PictureTextures {
    /// Reuses `kept` if it has this size, and marks the picture as drawn.
    pub(crate) fn open(
        kept: &mut Option<Self>,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> Result<PictureTarget, GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::new(
                "platform.invalid_target",
                format!("A picture must be at least 1x1, not {width}x{height}."),
                "Give the picture a positive size.",
            ));
        }
        validate_target_size(device, width, height)?;
        if kept
            .as_ref()
            .is_none_or(|kept| (kept.color.width(), kept.color.height()) != (width, height))
        {
            *kept = None;
        }
        let textures = kept.get_or_insert_with(|| Self {
            color: target_texture(device, width, height),
            depth: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("eng-gpu picture depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }),
            drawn: false,
        });
        textures.drawn = true;
        let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
        Ok(PictureTarget {
            color: view(&textures.color),
            depth: view(&textures.depth),
        })
    }
}

pub(crate) fn no_picture() -> GpuError {
    GpuError::new(
        "platform.no_picture",
        "The latest frame drew no picture.",
        "Draw a tick in which an entity asks for a view. The first one can be tick 2.",
    )
}
