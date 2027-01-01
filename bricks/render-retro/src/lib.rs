//! A renderer for low-resolution 2D and simple 3D. On each tick, whoever wants to
//! be seen sends a request such as [`DrawSprite`]; the brick draws the requests of
//! the latest tick. It asks for nothing, sends nothing and remembers nothing.
//!
//! In the world `x` points right, `y` up and `z` towards the viewer; in 2D one
//! unit is one pixel. On the screen, where text goes, pixels count from the top
//! left. Colors are `0xRRGGBBAA` and angles are degrees.

mod deep;
mod enlarge;
mod flat;
mod present;
mod quads;
mod requests;
mod solids;
mod text;

use eng_assets::Content;
use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Brick, Reader};
use eng_gpu::GpuAccess;

use requests::Asked;

pub const NAME: &str = "render-retro";

publish!(
    /// A picture of this size, with this point of the world at its center.
    View2d { width: u64, height: u64, x: f32, y: f32, background: u64 }
);

publish!(
    /// A picture seen by a camera at this place. It looks along `-z`; `yaw`
    /// turns it to its left and `pitch` up. `fov` is the angle from the top of
    /// the picture to the bottom. `ambient` lights every mesh from all sides.
    View3d {
        width: u64,
        height: u64,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        fov: f32,
        background: u64,
        ambient: u64,
    }
);

publish!(
    /// Light on the meshes of a 3D view, from very far away. It comes from the
    /// viewer's side; `yaw` moves its source to the right and `pitch` up, so a
    /// pitch of 90 is the sun at noon. A tick has two at the most.
    Light { yaw: f32, pitch: f32, color: u64 }
);

publish!(
    /// Everything in a 3D view fades into this color, from `near` to `far` units
    /// in front of the camera.
    Fog { near: f32, far: f32, color: u64 }
);

publish!(
    /// The view follows this point; its own position becomes an offset. An
    /// entity that sends it together with its sprite is never trailed.
    Focus { x: f32, y: f32, z: f32 }
);

publish!(
    /// A sprite whose pivot lands on this position. In 3D it faces the camera,
    /// so it leans when the camera looks up or down: keep it a little in front of
    /// a map, or the map cuts it.
    /// `flip` turns it to face the other way around its pivot. `tint` multiplies
    /// its colors.
    DrawSprite {
        sprite: String,
        frame: u64,
        x: f32,
        y: f32,
        z: f32,
        layer: i64,
        flip: bool,
        tint: u64,
    }
);

publish!(
    /// A tilemap whose top-left corner lands on this position.
    DrawMap { map: String, x: f32, y: f32, z: f32, layer: i64 }
);

publish!(
    /// A mesh in a 3D view. It rolls around `z`, then pitches around `x`, then
    /// yaws around `y`, each to the left as seen from the tip of the axis.
    DrawMesh {
        mesh: String,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        roll: f32,
        scale: f32,
        tint: u64,
    }
);

publish!(
    /// Text on the screen, over the world, from its top-left corner.
    DrawText { font: String, text: String, x: i64, y: i64, layer: i64, color: u64 }
);

/// The brick with its own `brick.toml`. The host passes both handles once.
pub fn brick(access: &GpuAccess, content: &Content) -> Result<NativeBrick, ManifestError> {
    let (access, content) = (*access, *content);
    let make = move |brick: &mut Brick| {
        brick.draw(
            "present",
            move |(flat, deep, focus): (Reader<View2d>, Reader<View3d>, Reader<Focus>),
                  (lights, fog): (Reader<Light>, Reader<Fog>),
                  (sprites, maps): (Reader<DrawSprite>, Reader<DrawMap>),
                  (meshes, texts): (Reader<DrawMesh>, Reader<DrawText>)| {
                let items = content.read();
                let scene = Asked {
                    flat: flat.read(),
                    deep: deep.read(),
                    focus: focus.read(),
                    lights: lights.read(),
                    fog: fog.read(),
                    sprites: sprites.read(),
                    maps: maps.read(),
                    meshes: meshes.read(),
                    texts: texts.read(),
                }
                .check(&items)?;
                present::present(&access, scene.as_ref())
            },
        );
        Ok(())
    };
    Ok(NativeBrick::new(
        "render-retro/brick.toml",
        include_str!("../brick.toml"),
        make,
    )?
    .exports::<View2d>()
    .exports::<View3d>()
    .exports::<Focus>()
    .exports::<Light>()
    .exports::<Fog>()
    .exports::<DrawSprite>()
    .exports::<DrawMap>()
    .exports::<DrawMesh>()
    .exports::<DrawText>())
}
