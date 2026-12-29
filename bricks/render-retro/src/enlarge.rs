//! Shows the picture in the window: enlarged by a whole number, in the middle of
//! black. Every pixel of the window reads one pixel of the picture.

use eng_gpu::Frame;

use crate::present::pass;

const SHADER: &str = r"
// The left, the top and the scale of the picture in the window.
@group(0) @binding(0) var<uniform> place: vec4i;
@group(0) @binding(1) var picture: texture_2d<f32>;

@vertex
fn corner(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    // One triangle that covers the window.
    return vec4f(f32(index & 1) * 4.0 - 1.0, f32(index >> 1) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn color(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let inside = vec2i(at.xy) - place.xy;
    let pixel = inside / place.z;
    if any(inside < vec2i(0)) || any(pixel >= vec2i(textureDimensions(picture))) {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    return textureLoad(picture, pixel, 0);
}
";

/// Where the picture lies in the window. The top left may lie outside.
#[derive(Debug, PartialEq, Eq)]
pub struct Place {
    pub left: i32,
    pub top: i32,
    pub scale: i32,
}

/// The largest whole number that fits, and at least 1.
pub fn place(picture: (u32, u32), window: (u32, u32)) -> Place {
    let scale = (window.0 / picture.0).min(window.1 / picture.1).max(1);
    let start = |picture: u32, window: u32| {
        (i64::from(window) - i64::from(picture) * i64::from(scale)).div_euclid(2) as i32
    };
    Place {
        left: start(picture.0, window.0),
        top: start(picture.1, window.1),
        scale: scale as i32,
    }
}

pub fn draw(frame: &mut Frame<'_>, picture: &wgpu::TextureView, size: (u32, u32)) {
    let Place { left, top, scale } = place(size, frame.size());
    let uniform = frame.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("enlarge"),
        size: 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bytes: Vec<u8> = [left, top, scale, 0]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    frame.queue().write_buffer(&uniform, 0, &bytes);
    let format = frame.format();
    let pipeline = frame.pipeline("enlarge", |device| pipeline(device, format));
    let bound = frame
        .device()
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("enlarge"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(picture),
                },
            ],
        });
    let window = frame.target();
    let mut pass = pass(
        frame,
        &window,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        None,
    );
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &bound, &[]);
    pass.draw(0..3, 0..1);
}

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("enlarge"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("enlarge"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("corner"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("color"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_takes_the_largest_whole_scale_and_the_middle() {
        for (window, left, top, scale) in [
            ((320, 180), 0, 0, 1),
            ((1000, 700), 20, 80, 3),
            ((100, 100), -110, -40, 1),
            ((639, 1000), 159, 410, 1),
            ((640, 360), 0, 0, 2),
            // The height is what limits this one.
            ((2000, 360), 680, 0, 2),
            ((321, 179), 0, -1, 1),
            ((1, 1), -160, -90, 1),
            ((16384, 16384), 32, 3602, 51),
        ] {
            assert_eq!(
                place((320, 180), window),
                Place { left, top, scale },
                "{window:?}"
            );
        }
    }
}
