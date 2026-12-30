//! Draws a 3D scene on the graphics device: one pipeline for meshes, maps and
//! sprites, with a depth for each pixel.

use eng_assets::Image;
use eng_gpu::{Frame, GpuError, PictureTarget};

use crate::deep::{Corner, Shape, Thing, World, tiles, triangles};
use crate::present::{filled, fits, image, pass, upload};

/// Place and normal, three f32 each, two for the image, then the color.
const STRIDE: u64 = 36;
/// What the shader reads for each thing, and the distance between two of them,
/// which every graphics device allows.
const THING: u64 = 240;
const APART: usize = 256;

/// Depth is 1 at the near end and 0 at the far end, which suits an f32 best.
const SHADER: &str = r"
const NEAR = 0.1;
const FAR = 500.0;

struct Light {
    way: vec4f,
    color: vec4f,
}

struct Thing {
    place: mat4x4f,
    turn: array<vec4f, 3>,
    tint: vec4f,
    ambient: vec4f,
    lights: array<Light, 2>,
    // The color of the fog, then how far this thing moves towards the camera.
    fog: vec4f,
    // The slope and start of the fog, then the lens.
    view: vec4f,
}

@group(0) @binding(0) var<uniform> thing: Thing;
@group(0) @binding(1) var image: texture_2d<f32>;

struct Corner {
    @builtin(position) place: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) distance: f32,
}

@vertex
fn corner(
    @location(0) place: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: u32,
) -> Corner {
    let seen = thing.place * vec4f(place, 1.0);
    let distance = -seen.z;
    let depth = NEAR * (FAR - distance) / (FAR - NEAR);
    let up = thing.turn[0].xyz * normal.x + thing.turn[1].xyz * normal.y + thing.turn[2].xyz * normal.z;
    var light = thing.ambient.rgb;
    for (var at = 0; at < 2; at++) {
        light += thing.lights[at].color.rgb * max(dot(up, thing.lights[at].way.xyz), 0.0);
    }
    let own = unpack4x8unorm(color).wzyx * thing.tint;
    return Corner(
        vec4f(seen.xy * thing.view.zw, depth, distance),
        uv,
        vec4f(own.rgb * min(light, vec3f(1.0)), own.a),
        distance,
    );
}

struct Pixel {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn color(corner: Corner) -> Pixel {
    let nearer = fwidth(corner.place.z) * thing.fog.w;
    let size = vec2f(textureDimensions(image));
    let texel = min(floor(fract(corner.uv) * size), size - 1.0);
    let color = textureLoad(image, vec2i(texel), 0) * corner.color;
    // Sixteen steps of clearness, as dots in a square of 4x4 pixels.
    var dots = array<f32, 16>(0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5);
    let pixel = vec2u(corner.place.xy) % 4;
    if color.a * 16.0 <= dots[pixel.y * 4 + pixel.x] + 0.5 {
        discard;
    }
    let fog = clamp(corner.distance * thing.view.x + thing.view.y, 0.0, 1.0);
    let faded = mix(color.rgb, thing.fog.rgb, fog);
    return Pixel(vec4f(faded, 1.0), min(corner.place.z + nearer, 1.0));
}
";

/// Clears the picture and draws the world into it.
pub fn draw(
    frame: &mut Frame<'_>,
    target: &PictureTarget,
    background: wgpu::LoadOp<wgpu::Color>,
    world: &World,
) -> Result<(), GpuError> {
    if world.things.is_empty() {
        drop(pass(frame, &target.color, background, None));
        return Ok(());
    }
    let limit = frame.device().limits().max_buffer_size;
    fits(limit, world.faces.len(), STRIDE as usize)?;
    let mut bytes = Vec::with_capacity(fits(limit, world.things.len(), APART)?);
    for thing in &world.things {
        describe(&mut bytes, thing, world);
    }
    let uniform = wgpu::BufferUsages::UNIFORM;
    let described = filled(
        frame.device(),
        frame.queue(),
        "solids things",
        uniform,
        &bytes,
    );
    let vertex = wgpu::BufferUsages::VERTEX;
    let faces = filled(
        frame.device(),
        frame.queue(),
        "solids faces",
        vertex,
        &packed(&world.faces),
    );
    let pipeline = frame.pipeline("solids", pipeline);
    let layout = pipeline.get_bind_group_layout(0);
    let mut calls = Vec::new();
    for (at, thing) in world.things.iter().enumerate() {
        let texture = match thing.image {
            Some((id, pixels)) => image(frame, id, pixels),
            None => frame.texture("white", |device, queue| {
                let white = Image {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                };
                upload(device, queue, &white)
            }),
        };
        let kept = match &thing.shape {
            Shape::Faces(_) => None,
            Shape::Mesh(id, mesh) => Some(frame.buffer(&format!("mesh/{id}"), |device, queue| {
                filled(
                    device,
                    queue,
                    "solids mesh",
                    vertex,
                    &packed(&triangles(mesh)),
                )
            })),
            Shape::Map(id, map, pixels) => {
                Some(frame.buffer(&format!("map/{id}"), |device, queue| {
                    filled(
                        device,
                        queue,
                        "solids map",
                        vertex,
                        &packed(&tiles(map, pixels)),
                    )
                }))
            }
        };
        let bound = frame
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("solids thing"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &described,
                            offset: (at * APART) as u64,
                            size: wgpu::BufferSize::new(THING),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            &texture.create_view(&Default::default()),
                        ),
                    },
                ],
            });
        calls.push((bound, kept));
    }
    let mut pass = pass(frame, &target.color, background, Some(&target.depth));
    pass.set_pipeline(&pipeline);
    for (thing, (bound, kept)) in world.things.iter().zip(&calls) {
        pass.set_bind_group(0, bound, &[]);
        let buffer = kept.as_deref().unwrap_or(&faces);
        pass.set_vertex_buffer(0, buffer.slice(..));
        let corners = match &thing.shape {
            Shape::Faces(range) => range.clone(),
            _ => 0..(buffer.size() / STRIDE) as u32,
        };
        pass.draw(corners, 0..1);
    }
    Ok(())
}

fn color(color: u32) -> [f32; 4] {
    color.to_be_bytes().map(|part| f32::from(part) / 255.0)
}

/// Writes the `Thing` of the shader.
fn describe(bytes: &mut Vec<u8>, thing: &Thing, world: &World) {
    let air = &world.air;
    // What takes no light shows its own colors, as if light came from all sides.
    let lit = thing.turn.is_some();
    let ambient = if lit { air.ambient } else { u32::MAX };
    let mut write = |numbers: [f32; 4]| {
        for number in numbers {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
    };
    thing.place.into_iter().for_each(&mut write);
    thing
        .turn
        .unwrap_or_default()
        .into_iter()
        .for_each(&mut write);
    write(color(thing.tint));
    write(color(ambient));
    for ([x, y, z], shine) in air.lights {
        write([x, y, z, 0.0]);
        write(color(shine));
    }
    let [r, g, b, _] = color(air.fog);
    write([r, g, b, thing.nearer]);
    write([air.slope, air.start, world.lens[0], world.lens[1]]);
    bytes.resize(bytes.len().next_multiple_of(APART), 0);
}

/// The bytes of the corners. None at all become one that shows nothing, because a
/// graphics device binds no empty buffer.
fn packed(corners: &[Corner]) -> Vec<u8> {
    if corners.is_empty() {
        return vec![0; STRIDE as usize];
    }
    let mut bytes = Vec::with_capacity(corners.len() * STRIDE as usize);
    for corner in corners {
        for number in corner.place.iter().chain(&corner.normal).chain(&corner.uv) {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
        bytes.extend_from_slice(&corner.color.to_le_bytes());
    }
    bytes
}

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("solids"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let attributes =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint32];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("solids"),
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
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
