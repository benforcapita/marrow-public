//! A renderer for low-resolution 2D. On each tick, whoever wants to be seen
//! sends a request such as [`DrawSprite`]; the brick draws the requests of the
//! latest tick. It asks for nothing, sends nothing and remembers nothing.
//!
//! In the world `x` points right and `y` up, and one unit is one pixel. On the
//! screen, where text goes, pixels count from the top left. Colors are
//! `0xRRGGBBAA`.

mod flat;
mod quads;
mod requests;
mod text;

use eng_assets::Content;
use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Brick, Reader};
use eng_gpu::GpuAccess;

pub use flat::pixel;

pub const NAME: &str = "render-retro";

publish!(
    /// A picture of this size, with this point of the world at its center.
    View2d { width: u64, height: u64, x: f32, y: f32, background: u64 }
);

publish!(
    /// The view follows this point; its own position becomes an offset. An
    /// entity that sends it together with its sprite is never trailed.
    Focus { x: f32, y: f32, z: f32 }
);

publish!(
    /// A sprite whose pivot lands on this position. `flip` turns it to face the
    /// other way around its pivot. `tint` multiplies its colors.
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
    /// Text on the screen, over the world, from its top-left corner.
    DrawText { font: String, text: String, x: i64, y: i64, layer: i64, color: u64 }
);

/// The brick with its own `brick.toml`. The host passes both handles once.
pub fn brick(access: &GpuAccess, content: &Content) -> Result<NativeBrick, ManifestError> {
    let (access, content) = (*access, *content);
    let make = move |brick: &mut Brick| {
        brick.draw(
            "present",
            move |views: Reader<View2d>,
                  focuses: Reader<Focus>,
                  sprites: Reader<DrawSprite>,
                  maps: Reader<DrawMap>,
                  texts: Reader<DrawText>| {
                let scene = requests::check(
                    &content,
                    views.read(),
                    focuses.read(),
                    sprites.read(),
                    maps.read(),
                    texts.read(),
                )?;
                quads::present(&access, scene.map(|scene| flat::arrange(&scene)))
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
    .exports::<Focus>()
    .exports::<DrawSprite>()
    .exports::<DrawMap>()
    .exports::<DrawText>())
}
