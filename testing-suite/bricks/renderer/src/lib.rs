//! Draws what entities paint, through the GPU access the host handed its
//! constructor once. It never looks at them. Every drawing call in the
//! workspace lives in renderer bricks like this one; `eng-gpu` does bookkeeping only.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Reader, SystemError, Writer};
use eng_gpu::GpuAccess;

pub const NAME: &str = "renderer";

publish!(
    /// Asks everything visible to paint itself.
    Refresh {}
);

publish!(
    /// An entity's answer to `Refresh`: one cell, one color. The color is
    /// RGBA8 packed in the low 32 bits as 0xRRGGBBAA.
    Paint { x: i64, y: i64, color: u64 }
);

/// One vertex: position (two f32) then color (u32), 12 bytes.
const STRIDE: u64 = 12;

const SHADER: &str = r"
struct VertexIn {
    @location(0) pos: vec2f,
    @location(1) color: u32,
}

struct VertexOut {
    @builtin(position) pos: vec4f,
    @location(0) @interpolate(flat) color: u32,
}

@vertex
fn vs_main(input: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.pos = vec4f(input.pos, 0.0, 1.0);
    out.color = input.color;
    return out;
}

@fragment
fn fs_main(input: VertexOut) -> @location(0) vec4f {
    let r = f32((input.color >> 24u) & 255u) / 255.0;
    let g = f32((input.color >> 16u) & 255u) / 255.0;
    let b = f32((input.color >> 8u) & 255u) / 255.0;
    let a = f32(input.color & 255u) / 255.0;
    return vec4f(r, g, b, a);
}
";

fn paint_quads(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("paint-quads"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let attributes = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 8,
            shader_location: 1,
            format: wgpu::VertexFormat::Uint32,
        },
    ];
    let layout = wgpu::VertexBufferLayout {
        array_stride: STRIDE,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("paint-quads"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(layout)],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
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

/// Packs one cell as six vertices (two triangles) of one color, in normalized
/// device coordinates with y growing downward like the target's rows.
fn push_cell(bytes: &mut Vec<u8>, x: i64, y: i64, color: u32, width: u32, height: u32) {
    if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
        return;
    }
    let (x, y) = (x as f32, y as f32);
    let (w, h) = (width as f32, height as f32);
    let (x0, x1) = (x / w * 2.0 - 1.0, (x + 1.0) / w * 2.0 - 1.0);
    let (top, bottom) = (1.0 - y / h * 2.0, 1.0 - (y + 1.0) / h * 2.0);
    for pos in [
        (x0, top),
        (x1, top),
        (x0, bottom),
        (x1, top),
        (x1, bottom),
        (x0, bottom),
    ] {
        bytes.extend_from_slice(&pos.0.to_le_bytes());
        bytes.extend_from_slice(&pos.1.to_le_bytes());
        bytes.extend_from_slice(&color.to_le_bytes());
    }
}

/// The brick with its own `brick.toml`, as a real brick ships. The host
/// passes the session's access once; every copy of it names the same session.
pub fn brick(access: &GpuAccess) -> Result<NativeBrick, ManifestError> {
    let access = *access;
    let make = move |brick: &mut eng_core::Brick| {
        brick.prepare("prepare", |mut out: Writer<Refresh>| {
            out.send(Refresh {});
            Ok(())
        });
        brick.draw("present", move |paints: Reader<Paint>| {
            access
                .frame(|frame| {
                    let (width, height) = frame.size();
                    let mut bytes = Vec::new();
                    for paint in paints.read() {
                        push_cell(
                            &mut bytes,
                            paint.x,
                            paint.y,
                            (paint.color & 0xFFFF_FFFF) as u32,
                            width,
                            height,
                        );
                    }
                    let buffer = if bytes.is_empty() {
                        None
                    } else {
                        let buffer = frame.device().create_buffer(&wgpu::BufferDescriptor {
                            label: Some("paint-quads"),
                            size: bytes.len() as u64,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        frame.queue().write_buffer(&buffer, 0, &bytes);
                        Some(buffer)
                    };
                    let format = frame.format();
                    let pipeline =
                        frame.pipeline("paint-quads", |device| paint_quads(device, format));
                    let view = frame.target();
                    let mut pass = frame
                        .encoder()
                        .begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("present"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color {
                                        r: 0.0,
                                        g: 0.0,
                                        b: 0.0,
                                        a: 1.0,
                                    }),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                    if let Some(buffer) = &buffer {
                        pass.set_pipeline(&pipeline);
                        pass.set_vertex_buffer(0, buffer.slice(..));
                        pass.draw(0..(bytes.len() as u32 / STRIDE as u32), 0..1);
                    }
                    drop(pass);
                })
                .map_err(|error| {
                    let hint = match error.code {
                        "platform.device_lost" => {
                            "Restart the run; the graphics device could not be recovered."
                        }
                        "platform.reentrant_frame" => {
                            "Finish the active GpuAccess::frame closure before calling GPU methods again."
                        }
                        _ => "Check the graphics adapter and retry.",
                    };
                    SystemError::new(error.code, error.message, hint)
                })?;
            Ok(())
        });
        Ok(())
    };
    Ok(
        NativeBrick::new("renderer/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Refresh>()
            .exports::<Paint>(),
    )
}
