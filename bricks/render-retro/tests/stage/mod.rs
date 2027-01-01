//! A stage for the tests: one entity that asks for whatever a test wants, and
//! the picture that comes out. Shared by the other test files.

use eng_assets::{Image, Items, Library, Publisher, Sprite, share};
use eng_brick::{GameManifest, LinkedRuntime, link};
use eng_core::{FrameCount, Me, RuntimeError};
use eng_gpu::{AdapterOverride, Mode, Picture, Session};
use render_retro::{self as renderer, DrawSprite, View2d};

pub const BLACK: u64 = 0x0000_00FF;
pub const WHITE: u64 = 0xFFFF_FFFF;
pub const RED: u64 = 0xFF00_00FF;
pub const GREEN: u64 = 0x00FF_00FF;
pub const BLUE: u64 = 0x0000_FFFF;
pub const GRAY: u64 = 0x8080_80FF;

pub type Failure = Box<dyn std::error::Error>;

/// The entity on the stage.
pub struct Actor;

pub fn image(width: u32, colors: &[u64]) -> Image {
    Image {
        width,
        height: colors.len() as u32 / width,
        rgba: colors
            .iter()
            .flat_map(|color| (*color as u32).to_be_bytes())
            .collect(),
    }
}

/// One frame of 1x1 or more, with its pivot at the top left.
pub fn plain(image: &str, width: u32, height: u32) -> Sprite {
    Sprite {
        image: image.into(),
        x: 0,
        y: 0,
        width,
        height,
        frames: 1,
        pivot_x: 0,
        pivot_y: 0,
        units_per_pixel: 1.0,
    }
}

/// Dots of one color, and a 2x2 sprite with a color in each corner.
pub fn dots() -> Library {
    let mut library = Library::new();
    library
        .image("dots", image(5, &[RED, GREEN, BLUE, WHITE, GRAY]))
        .image("corners", image(2, &[RED, GREEN, BLUE, WHITE]))
        .sprite("corners", plain("corners", 2, 2));
    for (x, name) in ["red", "green", "blue", "white", "gray"]
        .into_iter()
        .enumerate()
    {
        let x = x as u32;
        library.sprite(
            name,
            Sprite {
                x,
                ..plain("dots", 1, 1)
            },
        );
    }
    library
}

/// A view of 8x6 that puts the world's (0, 0) on pixel (4, 3).
pub fn view() -> View2d {
    View2d {
        width: 8,
        height: 6,
        x: 0.0,
        y: 0.0,
        background: BLACK,
    }
}

pub fn sprite(sprite: &str, x: f32, y: f32) -> DrawSprite {
    DrawSprite {
        sprite: sprite.into(),
        frame: 0,
        x,
        y,
        z: 0.0,
        layer: 0,
        flip: false,
        tint: WHITE,
    }
}

pub struct Stage {
    pub runtime: LinkedRuntime,
    pub session: Session,
    pub publisher: Publisher,
}

impl Stage {
    pub fn new(
        mode: &Mode,
        items: Items,
        ask: impl Fn(&Actor, &mut Me) + Copy + Send + Sync + 'static,
    ) -> Result<Self, Failure> {
        let adapter = match mode {
            Mode::Dormant => AdapterOverride::None,
            Mode::Offscreen { .. } => AdapterOverride::Auto,
        };
        let session = Session::create(mode, adapter)?;
        let (content, publisher) = share(items);
        let game = "[bricks.render-retro]\nversion = \"0.1.0\"\n";
        let game = GameManifest::parse("game.toml", game)?;
        let mut game = link(&game, &[renderer::brick(&session.access(), &content)?])?;
        game.entity("actor", |kind| {
            kind.uses(renderer::NAME)
                .at_start(Actor)
                .every_tick(move |actor: &Actor, me| {
                    ask(actor, me);
                    Ok(())
                });
        });
        let runtime = game.initialize().map_err(|error| format!("{error:?}"))?;
        Ok(Self {
            runtime,
            session,
            publisher,
        })
    }

    /// Plays to `tick` more ticks and draws.
    pub fn play(&mut self, ticks: u64) -> Result<(), RuntimeError> {
        self.runtime.run(FrameCount(ticks))?;
        self.runtime.draw()
    }
}

pub const SMALL: Mode = Mode::Offscreen {
    width: 4,
    height: 4,
};

/// The picture of the first tick that has one.
pub fn picture(
    content: Library,
    ask: impl Fn(&Actor, &mut Me) + Copy + Send + Sync + 'static,
) -> Result<Picture, Failure> {
    let mut stage = Stage::new(&SMALL, content.finish()?, ask)?;
    stage.play(1).map_err(|error| format!("{error:?}"))?;
    Ok(stage.session.picture()?)
}

/// The code of the error that stops the game when it is asked for this.
pub fn refused(
    mode: &Mode,
    content: Library,
    ask: impl Fn(&Actor, &mut Me) + Copy + Send + Sync + 'static,
) -> Result<Option<&'static str>, Failure> {
    let mut stage = Stage::new(mode, content.finish()?, ask)?;
    Ok(stage
        .play(2)
        .err()
        .and_then(|error| error.cause)
        .map(|cause| cause.code))
}

/// A picture as one letter for each pixel.
pub fn letters(picture: &Picture) -> Vec<String> {
    let letter = |pixel: &[u8]| match pixel {
        [0, 0, 0, 255] => '.',
        [255, 0, 0, 255] => 'R',
        [0, 255, 0, 255] => 'G',
        [0, 0, 255, 255] => 'B',
        [255, 255, 255, 255] => 'W',
        [128, 128, 128, 255] => 'g',
        _ => '?',
    };
    picture
        .rgba
        .chunks_exact(picture.width as usize * 4)
        .map(|row| row.chunks_exact(4).map(letter).collect())
        .collect()
}
