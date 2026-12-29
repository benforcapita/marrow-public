//! Draws an arrangement on the graphics device. Every pixel reads one texel by
//! its number, so nothing is smoothed. Opaque and clear pixels are the same on
//! every adapter; one that blends may differ by one step in 255.

use eng_core::SystemError;
use eng_gpu::{Frame, GpuAccess, GpuError};

use crate::flat::{Arrangement, Quad};

/// Position and texel, two f32 each, then the tint.
const STRIDE: u64 = 20;

const SHADER: &str = r"
@group(0) @binding(0) var image: texture_2d<f32>;

struct Corner {
    @builtin(position) place: vec4f,
    @location(0) texel: vec2f,
    @location(1) @interpolate(flat) tint: vec4f,
}

@vertex
fn corner(@location(0) place: vec2f, @location(1) texel: vec2f, @location(2) tint: u32) -> Corner {
    return Corner(vec4f(place, 0.0, 1.0), texel, unpack4x8unorm(tint).wzyx);
}

@fragment
fn color(corner: Corner) -> @location(0) vec4f {
    return textureLoad(image, vec2i(floor(corner.texel)), 0) * corner.tint;
}
";

/// Draws the picture, or nothing when there is none. The window behind it is
/// black either way.
pub fn present(access: &GpuAccess, picture: Option<Arrangement>) -> Result<(), SystemError> {
    let mut drawn = Ok(());
    access
        .frame(|frame| {
            let window = frame.target();
            clear(frame, &window, wgpu::Color::BLACK);
            if let Some(picture) = &picture {
                drawn = draw(frame, picture);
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

fn clear(frame: &mut Frame<'_>, view: &wgpu::TextureView, color: wgpu::Color) {
    drop(pass(frame, view, wgpu::LoadOp::Clear(color)));
}

fn pass<'e>(
    frame: &'e mut Frame<'_>,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'e> {
    frame
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("render-retro"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
}

fn draw(frame: &mut Frame<'_>, picture: &Arrangement) -> Result<(), GpuError> {
    let target = frame.picture(picture.width, picture.height)?;
    let [r, g, b, _] = picture
        .background
        .to_be_bytes()
        .map(|part| f64::from(part) / 255.0);
    let background = wgpu::Color { r, g, b, a: 1.0 };
    if picture.quads.is_empty() {
        clear(frame, &target.color, background);
        return Ok(());
    }
    let mut bytes = Vec::with_capacity(picture.quads.len() * 6 * STRIDE as usize);
    for quad in &picture.quads {
        push(&mut bytes, quad, picture.width, picture.height);
    }
    let corners = frame.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("quads"),
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    frame.queue().write_buffer(&corners, 0, &bytes);
    let pipeline = frame.pipeline("quads", pipeline);
    let layout = pipeline.get_bind_group_layout(0);
    // Quads next to each other that share an image are one call.
    let mut calls = Vec::new();
    let mut start = 0;
    for run in picture.quads.chunk_by(|a, b| a.image == b.image) {
        let end = start + run.len() as u32 * 6;
        let texture = frame.texture(&format!("image/{}", run[0].image), |device, queue| {
            upload(device, queue, run[0].pixels)
        });
        let bound = frame
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("quads image"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                }],
            });
        calls.push((bound, start..end));
        start = end;
    }
    let mut pass = pass(frame, &target.color, wgpu::LoadOp::Clear(background));
    pass.set_pipeline(&pipeline);
    pass.set_vertex_buffer(0, corners.slice(..));
    for (image, corners) in calls {
        pass.set_bind_group(0, &image, &[]);
        pass.draw(corners, 0..1);
    }
    Ok(())
}

/// Two triangles. Only quads that touch the picture get here, so their places
/// are small enough for an f32 to hold exactly.
fn push(bytes: &mut Vec<u8>, quad: &Quad, width: u32, height: u32) {
    let (left, top) = (quad.to.0 as f32, quad.to.1 as f32);
    let (wide, high) = (quad.size.0 as f32, quad.size.1 as f32);
    let (u, v) = (quad.from.0 as f32, quad.from.1 as f32);
    let (first, last) = if quad.flip {
        (u + wide, u)
    } else {
        (u, u + wide)
    };
    let corner = |x: f32, y: f32, u: f32, v: f32| {
        [
            x / width as f32 * 2.0 - 1.0,
            1.0 - y / height as f32 * 2.0,
            u,
            v,
        ]
    };
    let top_left = corner(left, top, first, v);
    let top_right = corner(left + wide, top, last, v);
    let bottom_left = corner(left, top + high, first, v + high);
    let bottom_right = corner(left + wide, top + high, last, v + high);
    for numbers in [
        top_left,
        top_right,
        bottom_left,
        top_right,
        bottom_right,
        bottom_left,
    ] {
        for number in numbers {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
        bytes.extend_from_slice(&quad.tint.to_le_bytes());
    }
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, image: &eng_assets::Image) -> wgpu::Texture {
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

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("quads"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Uint32];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("quads"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: STRIDE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("color"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                // The picture itself stays opaque.
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
