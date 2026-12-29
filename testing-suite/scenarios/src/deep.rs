//! `deep` is a 3D game: a flat hero walks over a floor, past three crates and a
//! wall, in light and fog, while the camera circles her. One tile is one unit.

use eng_assets::{AssetError, Content, Font, Library, Map, Mesh, Sprite, Vertex};
use eng_brick::LinkedGame;
use eng_core::{Entity, InspectValue, Me, SystemError, event};
use render_retro::{
    self as renderer, DrawMap, DrawMesh, DrawSprite, DrawText, Focus, Fog, Light, View3d,
};
use std::collections::BTreeMap;

use crate::retro::{CRATE, HERO, letters, paint};

type Outcome = Result<(), SystemError>;

pub const WIDTH: u64 = 320;
pub const HEIGHT: u64 = 240;
/// The dusk behind everything, and what far things fade into.
pub const DUSK: u64 = 0x3B4A_6BFF;
const WHITE: u64 = 0xFFFF_FFFF;

/// Two stones, a light and a dark one.
const STONES: &[&str] = &[
    "ccccccccdddddddd",
    "cwccccccdddddkdd",
    "ccccccccdddddddd",
    "ccccccwcdkdddddd",
    "ccccccccdddddddd",
    "cccwccccddddkddd",
    "ccccccccdddddddd",
    "ccccccccdddddddd",
    "ddddddddcccccccc",
    "dkddddddccccwccc",
    "ddddddddcccccccc",
    "dddddkddcccccccc",
    "ddddddddcwcccccc",
    "dddddddkcccccccc",
    "ddkdddddccccccwc",
    "ddddddddcccccccc",
];

/// Bricks, and bricks with a window.
const BRICKS: &[&str] = &[
    "nnnnnnnnnnnnnnnn",
    "rrrnrrrrrkkkkkkr",
    "rrrnrrrrrkyykyyr",
    "rrrnrrrrrkyykyyr",
    "nnnnnnnnnkkkkkkn",
    "rrrrrrnrrkyykyyr",
    "rrrrrrnrrkyykyyr",
    "rrrrrrnrrkkkkkkr",
];

/// A square of `size` around the middle, facing up, with a stone for each unit.
fn floor(size: f32) -> Mesh {
    let corner = |x: f32, z: f32| Vertex {
        position: [x * size / 2.0, 0.0, z * size / 2.0],
        normal: [0.0, 1.0, 0.0],
        uv: [(x + 1.0) * size / 4.0, (z + 1.0) * size / 4.0],
        color: 0xFFFF_FFFF,
    };
    Mesh {
        image: Some("stones".into()),
        vertices: vec![
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(-1.0, 1.0),
            corner(1.0, 1.0),
        ],
        indices: vec![0, 1, 2, 1, 3, 2],
    }
}

/// A cube of one unit that stands on the ground, with the image on each side but
/// the bottom, which nobody sees.
fn cube() -> Mesh {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    // The normal of each side, and the ways across and down its image.
    let sides = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    for (normal, across, down) in sides {
        let first = vertices.len() as u32;
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let place: [f32; 3] = std::array::from_fn(|axis| {
                (normal[axis] + across[axis] * (u * 2.0 - 1.0) + down[axis] * (v * 2.0 - 1.0)) / 2.0
            });
            vertices.push(Vertex {
                position: [place[0], place[1] + 0.5, place[2]],
                normal,
                // At 1 the image would start again.
                uv: [u * 0.999, v * 0.999],
                color: 0xFFFF_FFFF,
            });
        }
        indices.extend([0, 1, 2, 1, 3, 2].map(|corner| corner + first));
    }
    Mesh {
        image: Some("crate".into()),
        vertices,
        indices,
    }
}

const COLUMNS: u32 = 24;
const ROWS: u32 = 4;

pub fn content() -> Result<Content, AssetError> {
    let mut library = Library::new();
    let window = |at: u32| at / COLUMNS == 1 && at % 4 == 2;
    library
        .image("hero", paint(HERO))
        .image("crate", paint(CRATE))
        .image("stones", paint(STONES))
        .image("bricks", paint(BRICKS))
        .image("letters", letters())
        .mesh("floor", floor(24.0))
        .mesh("crate", cube())
        .sprite(
            "hero/walk",
            Sprite {
                image: "hero".into(),
                x: 0,
                y: 0,
                width: 8,
                height: 12,
                frames: 2,
                pivot_x: 4,
                pivot_y: 12,
                units_per_pixel: 0.125,
            },
        )
        .map(
            "wall",
            Map {
                image: "bricks".into(),
                tile: 8,
                columns: COLUMNS,
                rows: ROWS,
                cells: (0..COLUMNS * ROWS)
                    .map(|at| if window(at) { 2 } else { 1 })
                    .collect(),
                units_per_pixel: 0.125,
            },
        )
        .font(
            "small",
            Font {
                image: "letters".into(),
                cell_width: 4,
                cell_height: 6,
                columns: 16,
            },
        );
    library.finish()
}

event!(
    /// The hero tells herself to take the next step.
    Step for hero { hero: Entity }
);

event!(
    /// The camera tells itself to turn further.
    Turn for camera { camera: Entity }
);

struct Hero {
    x: f32,
    steps: u64,
}

impl Hero {
    fn step(&mut self, _: &Step, _: &mut Me) -> Outcome {
        self.steps += 1;
        self.x += 1.0 / 32.0;
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(Step { hero: me.id() });
        me.send(Focus {
            x: self.x,
            y: 0.0,
            z: 0.0,
        });
        me.send(DrawSprite {
            sprite: "hero/walk".into(),
            frame: self.steps / 8 % 2,
            x: self.x,
            y: 0.0,
            z: 0.0,
            layer: 0,
            flip: false,
            tint: WHITE,
        });
        me.send(DrawText {
            font: "small".into(),
            text: format!("Marrow 3D\nsteps: {}", self.steps),
            x: 8,
            y: 8,
            layer: 0,
            color: 0xF4F4_F4FF,
        });
        Ok(())
    }
}

/// Circles the hero, and always looks at her.
struct Camera {
    yaw: f32,
}

impl Camera {
    fn turn(&mut self, _: &Turn, _: &mut Me) -> Outcome {
        self.yaw -= 0.5;
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        const AWAY: f32 = 7.0;
        let (right, back) = self.yaw.to_radians().sin_cos();
        me.send(Turn { camera: me.id() });
        me.send(View3d {
            width: WIDTH,
            height: HEIGHT,
            x: right * AWAY,
            y: 3.0,
            z: back * AWAY,
            yaw: self.yaw,
            pitch: -15.0,
            fov: 50.0,
            background: DUSK,
            ambient: 0x6068_80FF,
        });
        Ok(())
    }
}

struct Crate {
    x: f32,
    z: f32,
    yaw: f32,
}

pub fn define(game: &mut LinkedGame) {
    game.entity("hero", |kind| {
        kind.uses(renderer::NAME)
            .at_start(Hero { x: -2.0, steps: 0 })
            .inspect_with(|hero| {
                BTreeMap::from([
                    ("x".into(), InspectValue::F32(hero.x)),
                    ("steps".into(), InspectValue::U64(hero.steps)),
                ])
            })
            .on(Hero::step)
            .every_tick(Hero::show);
    });
    game.entity("camera", |kind| {
        kind.uses(renderer::NAME)
            .at_start(Camera { yaw: 30.0 })
            .inspect_with(|camera| BTreeMap::from([("yaw".into(), InspectValue::F32(camera.yaw))]))
            .on(Camera::turn)
            .every_tick(Camera::show);
    });
    game.entity("crate", |kind| {
        kind.uses(renderer::NAME)
            .at_start(Crate {
                x: 0.0,
                z: -2.0,
                yaw: 20.0,
            })
            .at_start(Crate {
                x: 3.0,
                z: -3.5,
                yaw: -35.0,
            })
            .at_start(Crate {
                x: 2.5,
                z: 1.5,
                yaw: 0.0,
            })
            .every_tick(|own: &Crate, me| {
                me.send(DrawMesh {
                    mesh: "crate".into(),
                    x: own.x,
                    y: 0.0,
                    z: own.z,
                    yaw: own.yaw,
                    pitch: 0.0,
                    roll: 0.0,
                    scale: 1.25,
                    tint: WHITE,
                });
                Ok(())
            });
    });
    game.entity("place", |kind| {
        kind.uses(renderer::NAME).at_start(()).every_tick(|(), me| {
            me.send(DrawMesh {
                mesh: "floor".into(),
                x: 0.0,
                y: 0.0,
                z: 0.0,
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
                scale: 1.0,
                tint: WHITE,
            });
            me.send(DrawMap {
                map: "wall".into(),
                x: -12.0,
                y: ROWS as f32,
                z: -6.0,
                layer: 0,
            });
            me.send(Light {
                yaw: 50.0,
                pitch: 50.0,
                color: 0xFFE8_C0FF,
            });
            me.send(Fog {
                near: 9.0,
                far: 22.0,
                color: DUSK,
            });
            Ok(())
        });
    });
}
