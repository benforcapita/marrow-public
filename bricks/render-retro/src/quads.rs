//! Draws quads on the graphics device. Every pixel reads one texel by
//! its number, so nothing is smoothed. Opaque and clear pixels are the same on
//! every adapter; one that blends may differ by one step in 255.

use eng_gpu::{Frame, PictureTarget};

use crate::flat::Quad;
use crate::present::{image, pass};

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

/// Draws the quads over what `load` leaves in the picture.
pub fn draw(
    frame: &mut Frame<'_>,
    target: &PictureTarget,
    (width, height): (u32, u32),
    load: wgpu::LoadOp<wgpu::Color>,
    quads: &[Quad],
) {
    if quads.is_empty() {
        drop(pass(frame, &target.color, load, None));
        return;
    }
    let mut bytes = Vec::with_capacity(quads.len() * 6 * STRIDE as usize);
    for quad in quads {
        push(&mut bytes, quad, width, height);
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
    for run in quads.chunk_by(|a, b| a.image == b.image) {
        let end = start + run.len() as u32 * 6;
        let texture = image(frame, run[0].image, run[0].pixels);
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
    let mut pass = pass(frame, &target.color, load, None);
    pass.set_pipeline(&pipeline);
    pass.set_vertex_buffer(0, corners.slice(..));
    for (image, corners) in calls {
        pass.set_bind_group(0, &image, &[]);
        pass.draw(corners, 0..1);
    }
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
