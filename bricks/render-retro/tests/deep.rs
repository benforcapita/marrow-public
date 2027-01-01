//! What a 3D game shows. Most views stand 16 units away with an angle of 90
//! degrees and 32x32 pixels, so one unit at z = 0 is one pixel and the world's
//! (0, 0, 0) lies at the corner of pixel (16, 16).

use crate::stage::*;
use eng_assets::{Font, Library, Map, Mesh, Sprite, Vertex};
use eng_core::Me;
use eng_gpu::{Mode, Picture};
use render_retro::{DrawMap, DrawMesh, DrawSprite, DrawText, Focus, Fog, Light, View2d, View3d};

fn deep() -> View3d {
    View3d {
        width: 32,
        height: 32,
        x: 0.0,
        y: 0.0,
        z: 16.0,
        yaw: 0.0,
        pitch: 0.0,
        fov: 90.0,
        background: BLACK,
        ambient: WHITE,
    }
}

fn mesh(mesh: &str, x: f32, y: f32, z: f32) -> DrawMesh {
    DrawMesh {
        mesh: mesh.into(),
        x,
        y,
        z,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        scale: 1.0,
        tint: WHITE,
    }
}

/// A square that faces +z, with the image across it `repeat` times.
fn square(half: f32, repeat: f32, image: Option<&str>) -> Mesh {
    let corner = |x: f32, y: f32| Vertex {
        position: [x * half, y * half, 0.0],
        normal: [0.0, 0.0, 1.0],
        uv: [(x + 1.0) / 2.0 * repeat, (1.0 - y) / 2.0 * repeat],
        color: 0xFFFF_FFFF,
    };
    Mesh {
        image: image.map(Into::into),
        vertices: vec![
            corner(-1.0, 1.0),
            corner(1.0, 1.0),
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
        ],
        indices: vec![0, 1, 2, 1, 3, 2],
    }
}

/// A white cube around a point, with a normal for each side.
fn cube(half: f32, center: [f32; 3]) -> Mesh {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for axis in 0..3 {
        for side in [-1.0f32, 1.0] {
            let first = vertices.len() as u32;
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let mut place = [0.0; 3];
                place[axis] = side;
                place[(axis + 1) % 3] = a;
                place[(axis + 2) % 3] = b;
                let mut normal = [0.0; 3];
                normal[axis] = side;
                vertices.push(Vertex {
                    position: std::array::from_fn(|at| place[at] * half + center[at]),
                    normal,
                    uv: [0.0, 0.0],
                    color: 0xFFFF_FFFF,
                });
            }
            indices.extend([0, 1, 2, 1, 3, 2].map(|corner| corner + first));
        }
    }
    Mesh {
        image: None,
        vertices,
        indices,
    }
}

/// Dots, squares and cubes, and sprites with their pivot in the middle.
fn things() -> Library {
    let mut library = dots();
    library
        .mesh("square", square(4.0, 1.0, None))
        .mesh("corners", square(4.0, 1.0, Some("corners")))
        .mesh("repeated", square(4.0, 2.0, Some("corners")))
        .mesh("cube", cube(4.0, [0.0; 3]))
        .mesh("right", cube(1.0, [8.0, 0.0, 0.0]))
        .mesh("above", cube(1.0, [0.0, 8.0, 0.0]))
        .image("wall", image(8, &[WHITE; 64]))
        .sprite(
            "wall",
            Sprite {
                pivot_x: 4,
                pivot_y: 4,
                ..plain("wall", 8, 8)
            },
        );
    library
}

fn color(picture: &Picture, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * picture.width + x) * 4) as usize;
    assert_eq!(picture.rgba[at + 3], 255, "the picture is opaque");
    [picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2]]
}

const NOTHING: [u8; 3] = [0; 3];

fn count(picture: &Picture, letter: char) -> usize {
    letters(picture).concat().matches(letter).count()
}

#[test]
fn right_is_right_and_up_is_up_and_near_is_big() -> Result<(), Failure> {
    let picture = picture(things(), |_, me| {
        me.send(deep());
        me.send(DrawMesh {
            tint: RED,
            scale: 0.5,
            ..mesh("square", 8.0, 0.0, 0.0)
        });
        me.send(DrawMesh {
            tint: GREEN,
            scale: 0.5,
            ..mesh("square", 0.0, 8.0, 0.0)
        });
        me.send(DrawMesh {
            tint: BLUE,
            scale: 0.5,
            ..mesh("square", -4.0, -4.0, 8.0)
        });
    })?;
    let rows = letters(&picture);
    // Squares of 4x4 pixels; the one at half the distance is 8x8.
    for (letter, x, y, size) in [('R', 22, 14, 4), ('G', 14, 6, 4), ('B', 4, 20, 8)] {
        assert_eq!(count(&picture, letter), size * size, "{letter}");
        for (across, down) in [(0, 0), (size - 1, size - 1)] {
            assert_eq!(
                rows[y + down].chars().nth(x + across),
                Some(letter),
                "{letter} {rows:#?}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_near_thing_hides_the_far_one_in_either_order() -> Result<(), Failure> {
    for near_first in [true, false] {
        let order = move |_: &Actor, me: &mut Me| {
            let near = || DrawMesh {
                tint: RED,
                ..mesh("square", 0.0, 0.0, 0.5)
            };
            let far = || DrawMesh {
                tint: BLUE,
                scale: 2.0,
                ..mesh("square", 0.0, 0.0, 0.0)
            };
            me.send(deep());
            if near_first {
                me.send(near());
                me.send(far());
            } else {
                me.send(far());
                me.send(near());
            }
        };
        let picture = picture(things(), order)?;
        assert_eq!(color(&picture, 16, 16), [255, 0, 0]);
        assert_eq!(color(&picture, 9, 9), [0, 0, 255]);
        assert_eq!(count(&picture, '?'), 0);
    }
    Ok(())
}

#[test]
fn what_is_behind_or_far_beyond_is_not_drawn() -> Result<(), Failure> {
    let picture = picture(things(), |_, me| {
        me.send(deep());
        me.send(mesh("cube", 0.0, 0.0, 40.0));
        me.send(DrawMesh {
            scale: 100.0,
            ..mesh("square", 0.0, 0.0, -500.0)
        });
        me.send(sprite("wall", 0.0, 0.0));
        for far in [f32::MAX, f32::MIN] {
            me.send(mesh("cube", far, 0.0, 0.0));
            me.send(DrawMesh {
                scale: far,
                ..mesh("cube", 0.0, 0.0, far)
            });
            me.send(DrawSprite {
                z: far,
                ..sprite("wall", far, far)
            });
        }
        me.send(DrawMesh {
            scale: 0.0,
            ..mesh("cube", 0.0, 0.0, 0.0)
        });
    })?;
    // Only the sprite in view is left, wherever a huge cube may be.
    assert_eq!(color(&picture, 16, 16), [255; 3]);
    assert_eq!(count(&picture, 'W'), 64, "{:#?}", letters(&picture));
    Ok(())
}

/// From one place, the camera turns to each thing around it.
#[test]
fn the_camera_turns_left_and_looks_up() -> Result<(), Failure> {
    for (yaw, pitch, expected) in [
        (0.0, 0.0, [128; 3]),
        (90.0, 0.0, [255, 0, 0]),
        (-90.0, 0.0, [0, 255, 0]),
        (0.0, 90.0, [0, 0, 255]),
        (180.0, 0.0, [255; 3]),
        // Turned to the left first, then up.
        (90.0, 90.0, [0, 0, 255]),
    ] {
        let picture = picture(things(), move |_, me| {
            me.send(View3d {
                z: 0.0,
                yaw,
                pitch,
                ..deep()
            });
            for (tint, x, y, z) in [
                (GRAY, 0.0, 0.0, -16.0),
                (RED, -16.0, 0.0, 0.0),
                (GREEN, 16.0, 0.0, 0.0),
                (BLUE, 0.0, 16.0, 0.0),
                (WHITE, 0.0, 0.0, 16.0),
            ] {
                me.send(DrawMesh {
                    tint,
                    ..mesh("cube", x, y, z)
                });
            }
        })?;
        assert_eq!(
            color(&picture, 16, 16),
            expected,
            "yaw {yaw}, pitch {pitch}"
        );
    }
    Ok(())
}

#[test]
fn a_mesh_rolls_then_pitches_then_turns() -> Result<(), Failure> {
    for (name, yaw, pitch, roll, x, y) in [
        ("right", 0.0, 0.0, 0.0, 24, 16),
        ("right", 0.0, 0.0, 90.0, 16, 8),
        ("right", 0.0, 0.0, 180.0, 8, 16),
        ("right", 90.0, 0.0, 0.0, 16, 16),
        ("above", 0.0, 90.0, 0.0, 16, 16),
        ("above", 0.0, 180.0, 0.0, 16, 24),
        ("right", 90.0, 0.0, 90.0, 16, 8),
        ("above", 90.0, -90.0, 0.0, 8, 16),
    ] {
        let picture = picture(things(), move |_, me| {
            me.send(deep());
            me.send(DrawMesh {
                yaw,
                pitch,
                roll,
                ..mesh(name, 0.0, 0.0, 0.0)
            });
        })?;
        assert_eq!(
            color(&picture, x, y),
            [255; 3],
            "{name} {yaw} {pitch} {roll}"
        );
        assert!(count(&picture, 'W') < 30, "one small cube");
    }
    Ok(())
}

#[test]
fn an_image_lies_on_a_mesh_from_its_top_left_and_repeats() -> Result<(), Failure> {
    let show = |name: &'static str| {
        picture(things(), move |_, me| {
            me.send(deep());
            me.send(mesh(name, 0.0, 0.0, 0.0));
        })
    };
    let once = letters(&show("corners")?);
    assert_eq!(
        (&once[12][12..20], &once[19][12..20]),
        ("RRRRGGGG", "BBBBWWWW")
    );
    let twice = letters(&show("repeated")?);
    assert_eq!(
        (&twice[12][12..20], &twice[15][12..20]),
        ("RRGGRRGG", "BBWWBBWW")
    );
    assert_eq!(&twice[16][12..20], "RRGGRRGG");
    Ok(())
}

/// A cube turned by 45 degrees shows two sides, left and right of the middle.
fn lit(ambient: u64, lights: &'static [(f32, f32, u64)]) -> Result<([u8; 3], [u8; 3]), Failure> {
    let picture = picture(things(), move |_, me| {
        me.send(View3d { ambient, ..deep() });
        me.send(DrawMesh {
            yaw: 45.0,
            ..mesh("cube", 0.0, 0.0, 0.0)
        });
        for (yaw, pitch, color) in lights {
            me.send(Light {
                yaw: *yaw,
                pitch: *pitch,
                color: *color,
            });
        }
    })?;
    Ok((color(&picture, 14, 16), color(&picture, 18, 16)))
}

#[test]
fn light_falls_on_the_side_that_faces_it() -> Result<(), Failure> {
    // Alone, ambient light is the same on every side, and there may be none.
    assert_eq!(lit(GRAY, &[])?, ([128; 3], [128; 3]));
    assert_eq!(lit(BLACK, &[])?, (NOTHING, NOTHING));
    // From the left it meets the left side at 45 degrees: 0.707 of 255.
    let (left, right) = lit(BLACK, &[(-90.0, 0.0, WHITE)])?;
    assert!(left.iter().all(|part| part.abs_diff(180) <= 1), "{left:?}");
    assert_eq!(right, NOTHING);
    let (left, right) = lit(BLACK, &[(90.0, 0.0, RED)])?;
    assert_eq!((left, right[1]), (NOTHING, 0));
    assert!(right[0].abs_diff(180) <= 1);
    // Both lights and the ambient light add up, to white at the most.
    let (left, right) = lit(0x4000_00FF, &[(-90.0, 0.0, BLUE), (45.0, 0.0, WHITE)])?;
    assert!(
        left[0].abs_diff(64) <= 1 && left[2].abs_diff(180) <= 1,
        "{left:?}"
    );
    assert_eq!(right, [255; 3]);
    // More light than white makes nothing brighter than its own color.
    let gray = picture(things(), |_, me| {
        me.send(View3d {
            ambient: GRAY,
            ..deep()
        });
        me.send(Light {
            yaw: 0.0,
            pitch: 0.0,
            color: WHITE,
        });
        me.send(DrawMesh {
            tint: GRAY,
            ..mesh("square", 0.0, 0.0, 0.0)
        });
    })?;
    assert_eq!(color(&gray, 16, 16), [128; 3]);
    // From straight above it only grazes both.
    let (left, right) = lit(BLACK, &[(0.0, 90.0, WHITE)])?;
    assert!(left[0] <= 1 && right[0] <= 1, "{left:?} {right:?}");
    Ok(())
}

#[test]
fn light_comes_from_above_with_a_pitch_and_follows_a_turned_mesh() -> Result<(), Failure> {
    let picture = picture(things(), |_, me| {
        me.send(View3d {
            ambient: BLACK,
            pitch: -45.0,
            y: 16.0,
            ..deep()
        });
        me.send(Light {
            yaw: 0.0,
            pitch: 90.0,
            color: WHITE,
        });
        // Its lower side faces up now, and so it is lit.
        me.send(DrawMesh {
            pitch: 180.0,
            ..mesh("cube", 0.0, 0.0, 0.0)
        });
    })?;
    let all = letters(&picture).concat();
    assert!(all.contains('W'), "the top is lit");
    assert_eq!(all.matches('?').count(), 0, "the front is dark");
    Ok(())
}

#[test]
fn fog_takes_everything_at_its_far_end_and_nothing_at_its_near_one() -> Result<(), Failure> {
    let mut library = things();
    library.map(
        "tile",
        Map {
            image: "wall".into(),
            tile: 8,
            columns: 1,
            rows: 1,
            cells: vec![1],
            units_per_pixel: 1.0,
        },
    );
    let picture = picture(library, |_, me| {
        me.send(deep());
        me.send(Fog {
            near: 16.0,
            far: 32.0,
            color: 0x2040_80FF,
        });
        // Twice as far away, everything is half as big.
        for (z, y) in [(0.0, 1.0), (-16.0, -2.0)] {
            let y = y * 8.0;
            me.send(DrawMesh {
                scale: 0.5,
                ..mesh("square", z / 16.0 * 20.0, y, z)
            });
            me.send(DrawSprite {
                z,
                ..sprite("wall", 10.0 + z / 1.6, y)
            });
            me.send(DrawMap {
                map: "tile".into(),
                x: -12.0 + z,
                y: y + 4.0,
                z,
                layer: 0,
            });
        }
        // Half way is half the color.
        me.send(DrawMesh {
            scale: 0.5,
            ..mesh("square", 0.0, 0.0, -8.0)
        });
    })?;
    let fog = [0x20, 0x40, 0x80];
    for (what, x, y) in [("mesh", 16, 8), ("sprite", 26, 8), ("map", 8, 8)] {
        assert_eq!(color(&picture, x, y), [255; 3], "near {what}");
    }
    for (what, x, y) in [("mesh", 6, 24), ("sprite", 16, 24), ("map", 4, 24)] {
        assert_eq!(color(&picture, x, y), fog, "far {what}");
    }
    let half = color(&picture, 16, 16);
    for (part, fog) in half.into_iter().zip(fog) {
        assert!(
            part.abs_diff(((255 + u32::from(fog)) / 2) as u8) <= 1,
            "{half:?}"
        );
    }
    assert_eq!(
        color(&picture, 31, 31),
        NOTHING,
        "the background has no fog"
    );
    Ok(())
}

#[test]
fn a_sprite_faces_the_camera_from_every_side() -> Result<(), Failure> {
    for (x, y, z, yaw, pitch) in [
        (0.0, 0.0, 16.0, 0.0, 0.0),
        (16.0, 0.0, 0.0, 90.0, 0.0),
        (0.0, 0.0, -16.0, 180.0, 0.0),
        (0.0, 16.0, 0.0, 0.0, -90.0),
    ] {
        let picture = picture(things(), move |_, me| {
            me.send(View3d {
                x,
                y,
                z,
                yaw,
                pitch,
                ..deep()
            });
            me.send(sprite("wall", 0.0, 0.0));
        })?;
        let shown = (
            count(&picture, 'W'),
            color(&picture, 12, 12),
            color(&picture, 19, 19),
        );
        assert_eq!(shown, (64, [255; 3], [255; 3]), "yaw {yaw}, pitch {pitch}");
    }
    Ok(())
}

#[test]
fn units_per_pixel_sets_the_size_of_a_sprite_and_a_map() -> Result<(), Failure> {
    let mut library = things();
    library
        .sprite(
            "small",
            Sprite {
                units_per_pixel: 0.5,
                pivot_x: 4,
                pivot_y: 4,
                ..plain("wall", 8, 8)
            },
        )
        .map(
            "small",
            Map {
                image: "wall".into(),
                tile: 4,
                columns: 2,
                rows: 1,
                cells: vec![1, 0],
                units_per_pixel: 0.5,
            },
        );
    let picture = picture(library, |_, me| {
        me.send(deep());
        me.send(DrawSprite {
            tint: RED,
            ..sprite("small", 0.0, 0.0)
        });
        me.send(DrawMap {
            map: "small".into(),
            x: 8.0,
            y: 0.0,
            z: 0.0,
            layer: 0,
        });
    })?;
    assert_eq!((count(&picture, 'R'), count(&picture, 'W')), (16, 4));
    assert_eq!(
        (color(&picture, 14, 14), color(&picture, 24, 16)),
        ([255, 0, 0], [255; 3])
    );
    Ok(())
}

#[test]
fn a_clear_part_is_a_pattern_of_dots() -> Result<(), Failure> {
    for (alpha, dots) in [(0xFF, 64), (0x80, 32), (0x40, 16), (0x10, 4), (0x00, 0)] {
        let picture = picture(things(), move |_, me| {
            me.send(deep());
            me.send(DrawSprite {
                tint: 0xFFFF_FF00 | alpha,
                ..sprite("wall", 0.0, 0.0)
            });
            // Behind it, something solid shows through.
            me.send(DrawMesh {
                tint: RED,
                ..mesh("square", 0.0, 0.0, -0.1)
            });
        })?;
        assert_eq!(count(&picture, 'W'), dots, "{alpha:#x}");
        assert_eq!(count(&picture, 'R'), 64 - dots, "{alpha:#x}");
    }
    let picture = picture(things(), |_, me| {
        me.send(deep());
        me.send(DrawMesh {
            tint: 0xFFFF_FF80,
            ..mesh("square", 0.0, 0.0, 0.0)
        });
    })?;
    assert_eq!(count(&picture, 'W'), 32);
    Ok(())
}

/// A 2D scene seen by a side camera is the same picture, pixel by pixel.
#[test]
fn a_side_view_shows_what_a_2d_view_shows() -> Result<(), Failure> {
    let content = || {
        let mut library = dots();
        library
            .sprite(
                "footed",
                Sprite {
                    pivot_x: 1,
                    pivot_y: 2,
                    ..plain("corners", 2, 2)
                },
            )
            .image(
                "tiles",
                image(
                    5,
                    &[
                        RED, RED, BLUE, BLUE, GRAY, //
                        RED, RED, BLUE, BLUE, GRAY, //
                        GREEN, WHITE, WHITE, GREEN, GRAY, //
                        WHITE, GREEN, GREEN, WHITE, GRAY,
                    ],
                ),
            )
            .sprite(
                "walk",
                Sprite {
                    x: 1,
                    y: 2,
                    frames: 3,
                    ..plain("tiles", 1, 2)
                },
            )
            .map(
                "room",
                Map {
                    image: "tiles".into(),
                    tile: 2,
                    columns: 3,
                    rows: 2,
                    cells: vec![1, 0, 4, 2, 3, 1],
                    units_per_pixel: 1.0,
                },
            )
            .image("letters", image(16, &[WHITE; 96]))
            .font(
                "blocks",
                Font {
                    image: "letters".into(),
                    cell_width: 1,
                    cell_height: 1,
                    columns: 16,
                },
            );
        library
    };
    let ask = |me: &mut Me| {
        let map = |x, y, layer| DrawMap {
            map: "room".into(),
            x,
            y,
            z: 0.0,
            layer,
        };
        me.send(map(-3.0, 2.0, 0));
        me.send(sprite("footed", 0.0, 0.0));
        me.send(DrawSprite {
            flip: true,
            ..sprite("footed", 3.0, 0.0)
        });
        me.send(DrawSprite {
            layer: -1,
            ..sprite("green", -3.0, 2.0)
        });
        me.send(sprite("green", -2.0, 2.0));
        // The lower one is in front, then the later one.
        me.send(sprite("corners", -4.0, -1.0));
        me.send(sprite("corners", -4.0, 0.0));
        me.send(sprite("white", 1.0, 2.0));
        me.send(sprite("gray", 1.0, 2.0));
        me.send(map(2.0, -1.0, -3));
        me.send(DrawSprite {
            frame: 2,
            layer: 1,
            ..sprite("walk", 2.0, 3.0)
        });
        me.send(DrawSprite {
            frame: 1,
            layer: 1,
            flip: true,
            ..sprite("walk", 0.0, 3.0)
        });
        me.send(DrawText {
            font: "blocks".into(),
            text: "ab".into(),
            x: 0,
            y: 0,
            layer: 0,
            color: GREEN,
        });
    };
    let flat = picture(content(), move |_, me| {
        me.send(View2d {
            background: GRAY,
            ..view()
        });
        ask(me);
    })?;
    // Six pixels high at a distance of three units.
    let side = picture(content(), move |_, me| {
        me.send(View3d {
            width: 8,
            height: 6,
            z: 3.0,
            background: GRAY,
            ..deep()
        });
        ask(me);
    })?;
    assert_eq!(letters(&side), letters(&flat));
    assert_eq!(side, flat);
    Ok(())
}

/// Things in one plane never flicker through each other while the camera moves
/// and looks straight at it: a map, a sprite over it and one under it.
#[test]
fn one_plane_keeps_its_order_wherever_the_camera_moves() -> Result<(), Failure> {
    let mut library = things();
    library.map(
        "wide",
        Map {
            image: "dots".into(),
            tile: 1,
            columns: 40,
            rows: 40,
            cells: vec![3; 1600],
            units_per_pixel: 1.0,
        },
    );
    let mut stage = Stage::new(&SMALL, library.finish()?, |_, me| {
        let step = me.tick().0 as f32;
        me.send(View3d {
            x: step * 0.37 - 3.0,
            y: step * -0.23 + 2.0,
            z: 12.0 + step * 0.71,
            ..deep()
        });
        me.send(DrawMap {
            map: "wide".into(),
            x: -20.0,
            y: 20.0,
            z: 0.0,
            layer: 0,
        });
        me.send(DrawSprite {
            tint: GREEN,
            layer: -1,
            ..sprite("wall", 0.0, 0.0)
        });
        me.send(DrawSprite {
            tint: RED,
            ..sprite("wall", 0.0, 0.0)
        });
        me.send(mesh("square", 0.0, 0.0, -1.0));
    })?;
    stage.runtime.step().map_err(|error| format!("{error:?}"))?;
    for step in 0..20 {
        stage.play(1).map_err(|error| format!("{error:?}"))?;
        let picture = stage.session.picture()?;
        let rows = letters(&picture);
        assert_eq!(
            count(&picture, 'G') + count(&picture, 'W'),
            0,
            "step {step}: {rows:#?}"
        );
        // The red ones are a whole rectangle.
        let red: Vec<_> = rows.iter().filter(|row| row.contains('R')).collect();
        let first = red.first().ok_or("no sprite")?;
        assert!(red.iter().all(|row| row == first), "step {step}: {rows:#?}");
        assert!(
            first
                .trim_matches(|letter| letter != 'R')
                .chars()
                .all(|letter| letter == 'R')
        );
    }
    Ok(())
}

#[test]
fn a_view_follows_a_point_in_all_three_directions() -> Result<(), Failure> {
    let still = picture(things(), |_, me| {
        me.send(View3d {
            yaw: 20.0,
            x: 5.0,
            ..deep()
        });
        me.send(DrawMesh {
            yaw: 30.0,
            ..mesh("corners", 1.0, 2.0, 3.0)
        });
    })?;
    let moved = picture(things(), |_, me| {
        me.send(View3d {
            yaw: 20.0,
            x: 5.0,
            ..deep()
        });
        me.send(Focus {
            x: 64.0,
            y: -32.0,
            z: 128.0,
        });
        me.send(DrawMesh {
            yaw: 30.0,
            ..mesh("corners", 65.0, -30.0, 131.0)
        });
    })?;
    assert!(count(&still, 'R') > 0);
    assert_eq!(still, moved);
    Ok(())
}

#[test]
fn text_lies_over_the_nearest_thing() -> Result<(), Failure> {
    let mut library = things();
    library.image("wall2", image(8, &[WHITE; 96])).font(
        "tall",
        Font {
            image: "wall2".into(),
            cell_width: 1,
            cell_height: 1,
            columns: 8,
        },
    );
    let picture = picture(library, |_, me| {
        me.send(View3d {
            background: BLUE,
            ..deep()
        });
        me.send(DrawText {
            font: "tall".into(),
            text: "abc".into(),
            x: 15,
            y: 16,
            layer: -5,
            color: GREEN,
        });
        me.send(DrawMesh {
            tint: RED,
            ..mesh("square", 0.0, 0.0, 15.0)
        });
    })?;
    let rows = letters(&picture);
    assert_eq!((&rows[16][14..19], &rows[15][14..19]), ("RGGGR", "RRRRR"));
    Ok(())
}

#[test]
fn an_empty_world_is_its_background() -> Result<(), Failure> {
    let picture = picture(things(), |_, me| {
        me.send(View3d {
            background: 0x1122_3300,
            ..deep()
        })
    })?;
    assert!(
        picture
            .rgba
            .chunks_exact(4)
            .all(|pixel| pixel == [0x11, 0x22, 0x33, 0xFF])
    );
    let mut library = things();
    library.map(
        "bare",
        Map {
            image: "wall".into(),
            tile: 8,
            columns: 2,
            rows: 1,
            cells: vec![0, 0],
            units_per_pixel: 1.0,
        },
    );
    let bare = crate::stage::picture(library, |_, me| {
        me.send(deep());
        me.send(DrawMap {
            map: "bare".into(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            layer: 0,
        });
    })?;
    assert_eq!(count(&bare, '.'), 32 * 32);
    Ok(())
}

#[test]
fn a_bad_3d_request_stops_the_game_with_its_code() -> Result<(), Failure> {
    type Ask = fn(&Actor, &mut Me);
    let cases: [(&str, Ask, &str); 20] = [
        (
            "two 3D views",
            |_, me| {
                me.send(deep());
                me.send(deep());
            },
            "render.duplicate_event",
        ),
        (
            "a view of each kind",
            |_, me| {
                me.send(deep());
                me.send(view());
            },
            "render.duplicate_event",
        ),
        (
            "two fogs",
            |_, me| {
                for _ in 0..2 {
                    me.send(Fog {
                        near: 1.0,
                        far: 2.0,
                        color: WHITE,
                    });
                }
            },
            "render.duplicate_event",
        ),
        (
            "three lights",
            |_, me| {
                for _ in 0..3 {
                    me.send(Light {
                        yaw: 0.0,
                        pitch: 0.0,
                        color: WHITE,
                    });
                }
            },
            "render.duplicate_event",
        ),
        (
            "no width",
            |_, me| me.send(View3d { width: 0, ..deep() }),
            "render.invalid_view",
        ),
        (
            "too high",
            |_, me| {
                me.send(View3d {
                    height: 1025,
                    ..deep()
                })
            },
            "render.invalid_view",
        ),
        (
            "too narrow",
            |_, me| me.send(View3d { fov: 0.9, ..deep() }),
            "render.invalid_view",
        ),
        (
            "too wide",
            |_, me| {
                me.send(View3d {
                    fov: 179.1,
                    ..deep()
                })
            },
            "render.invalid_view",
        ),
        (
            "angle not a number",
            |_, me| {
                me.send(View3d {
                    fov: f32::NAN,
                    ..deep()
                })
            },
            "render.invalid_draw",
        ),
        (
            "place not finite",
            |_, me| {
                me.send(View3d {
                    z: f32::INFINITY,
                    ..deep()
                })
            },
            "render.invalid_draw",
        ),
        (
            "turn not finite",
            |_, me| {
                me.send(View3d {
                    yaw: f32::NAN,
                    ..deep()
                })
            },
            "render.invalid_draw",
        ),
        (
            "ambient too long",
            |_, me| {
                me.send(View3d {
                    ambient: 1 << 32,
                    ..deep()
                })
            },
            "render.invalid_draw",
        ),
        (
            "fog ends before it starts",
            |_, me| {
                me.send(deep());
                me.send(Fog {
                    near: 2.0,
                    far: 2.0,
                    color: WHITE,
                });
            },
            "render.invalid_draw",
        ),
        (
            "fog not finite",
            |_, me| {
                me.send(Fog {
                    near: 2.0,
                    far: f32::INFINITY,
                    color: WHITE,
                })
            },
            "render.invalid_draw",
        ),
        (
            "light not finite",
            |_, me| {
                me.send(Light {
                    yaw: f32::NAN,
                    pitch: 0.0,
                    color: WHITE,
                })
            },
            "render.invalid_draw",
        ),
        (
            "unknown mesh",
            |_, me| me.send(mesh("teapot", 0.0, 0.0, 0.0)),
            "render.unknown_content",
        ),
        (
            "scale not finite",
            |_, me| {
                me.send(DrawMesh {
                    scale: f32::NAN,
                    ..mesh("cube", 0.0, 0.0, 0.0)
                })
            },
            "render.invalid_draw",
        ),
        (
            "a mesh in 2D",
            |_, me| {
                me.send(view());
                me.send(mesh("cube", 0.0, 0.0, 0.0));
            },
            "render.invalid_draw",
        ),
        (
            "a light in 2D",
            |_, me| {
                me.send(view());
                me.send(Light {
                    yaw: 0.0,
                    pitch: 0.0,
                    color: WHITE,
                });
            },
            "render.invalid_draw",
        ),
        (
            "fog in 2D",
            |_, me| {
                me.send(view());
                me.send(Fog {
                    near: 1.0,
                    far: 2.0,
                    color: WHITE,
                });
            },
            "render.invalid_draw",
        ),
    ];
    for (name, ask, code) in cases {
        for mode in [SMALL, Mode::Dormant] {
            assert_eq!(refused(&mode, things(), ask)?, Some(code), "{name}");
        }
    }
    let extremes = |_: &Actor, me: &mut Me| {
        me.send(View3d {
            fov: 179.0,
            width: 1024,
            height: 1,
            x: f32::MAX,
            ..deep()
        });
        me.send(Focus {
            x: f32::MAX,
            y: f32::MIN,
            z: 0.0,
        });
        me.send(Fog {
            near: f32::MIN,
            far: f32::MAX,
            color: WHITE,
        });
        me.send(Light {
            yaw: 1e30,
            pitch: -1e30,
            color: 0,
        });
        me.send(Light {
            yaw: 0.0,
            pitch: 0.0,
            color: WHITE,
        });
        me.send(mesh("cube", 0.0, 0.0, 0.0));
        me.send(sprite("wall", 0.0, 0.0));
    };
    assert_eq!(refused(&SMALL, things(), extremes)?, None);
    Ok(())
}

#[test]
fn a_narrow_angle_makes_things_big() -> Result<(), Failure> {
    // Half the height of the picture is the tangent of half the angle, times 16.
    for (tangent, size) in [(0.5f32, 16), (2.0, 4)] {
        let picture = picture(things(), move |_, me| {
            me.send(View3d {
                fov: tangent.atan().to_degrees() * 2.0,
                ..deep()
            });
            me.send(mesh("square", 0.0, 0.0, 0.0));
        })?;
        assert_eq!(count(&picture, 'W'), size * size, "{tangent}");
    }
    Ok(())
}

#[test]
fn a_mirrored_mesh_takes_light_like_any_other() -> Result<(), Failure> {
    let show = |scale: f32| {
        picture(things(), move |_, me| {
            me.send(View3d {
                ambient: 0x2020_20FF,
                ..deep()
            });
            me.send(Light {
                yaw: -60.0,
                pitch: 20.0,
                color: WHITE,
            });
            me.send(DrawMesh {
                yaw: 45.0,
                scale,
                ..mesh("cube", 0.0, 0.0, 0.0)
            });
        })
    };
    // A cube mirrored through its middle is the same cube.
    assert_eq!(show(-1.0)?, show(1.0)?);
    Ok(())
}

/// Two maps in one plane start at different places, so their depths round
/// differently for a camera that looks at them from the side.
#[test]
fn two_maps_in_one_plane_never_flicker() -> Result<(), Failure> {
    let mut library = dots();
    for (name, cell) in [("red", 1), ("blue", 3)] {
        library.map(
            name,
            Map {
                image: "dots".into(),
                tile: 1,
                columns: 90,
                rows: 90,
                cells: vec![cell; 8100],
                units_per_pixel: 0.73,
            },
        );
    }
    let mut stage = Stage::new(&SMALL, library.finish()?, |_, me| {
        let step = me.tick().0 as f32;
        me.send(View3d {
            width: 64,
            height: 64,
            x: 9.0 + step * 0.31,
            y: 5.0 - step * 0.17,
            z: 8.0,
            // Narrow enough to stay inside the edges of both maps.
            fov: 30.0,
            yaw: 21.0 + step,
            pitch: -23.0 + step * 0.7,
            ..deep()
        });
        let map = |name: &str, x, y, layer| DrawMap {
            map: name.into(),
            x,
            y,
            z: 0.1,
            layer,
        };
        // The one in front is sent first.
        me.send(map("red", -31.37, 33.91, 1));
        me.send(map("blue", -33.113, 31.77, 0));
    })?;
    stage.runtime.step().map_err(|error| format!("{error:?}"))?;
    for step in 0..20 {
        stage.play(1).map_err(|error| format!("{error:?}"))?;
        let picture = stage.session.picture()?;
        assert_eq!(
            (count(&picture, 'R'), count(&picture, 'B')),
            (64 * 64, 0),
            "step {step}"
        );
    }
    Ok(())
}

/// Enlarged two hundred times, a texel still shows nothing of its neighbors.
#[test]
fn an_enlarged_part_of_an_image_never_shows_what_is_next_to_it() -> Result<(), Failure> {
    let mut library = dots();
    library
        .image(
            "ringed",
            image(3, &[BLUE, BLUE, BLUE, BLUE, RED, BLUE, BLUE, BLUE, BLUE]),
        )
        .sprite(
            "inner",
            Sprite {
                x: 1,
                y: 1,
                pivot_x: 0,
                pivot_y: 0,
                ..plain("ringed", 1, 1)
            },
        )
        .map(
            "inner",
            Map {
                image: "ringed".into(),
                tile: 1,
                columns: 1,
                rows: 1,
                cells: vec![5],
                units_per_pixel: 1.0,
            },
        );
    let picture = picture(library, |_, me| {
        me.send(View3d {
            width: 400,
            height: 200,
            z: 0.5,
            x: 1.0,
            y: -0.5,
            ..deep()
        });
        me.send(sprite("inner", 0.0, 0.0));
        me.send(DrawMap {
            map: "inner".into(),
            x: 1.0,
            y: 0.0,
            z: 0.0,
            layer: 0,
        });
    })?;
    assert_eq!(count(&picture, 'R'), 400 * 200);
    Ok(())
}

/// The step between things in one plane is too small to pass what is in front,
/// also with many sprites in the plane.
#[test]
fn a_slanted_map_stays_behind_what_is_just_in_front_of_it() -> Result<(), Failure> {
    // How far the square stands before the map, and the sprites in its plane.
    fn show<const SPRITES: usize>(gap: f32, with_map: bool) -> Result<usize, Failure> {
        let mut library = things();
        library.map(
            "wide",
            Map {
                image: "dots".into(),
                tile: 1,
                columns: 60,
                rows: 60,
                cells: vec![3; 3600],
                units_per_pixel: 1.0,
            },
        );
        let picture = picture(library, move |_, me| {
            me.send(View3d {
                yaw: 50.0,
                x: 12.0,
                z: 10.0,
                ..deep()
            });
            me.send(DrawMesh {
                tint: RED,
                ..mesh("square", 0.0, 0.0, gap)
            });
            for _ in 0..SPRITES {
                me.send(sprite("green", -20.0, 20.0));
            }
            if with_map {
                me.send(DrawMap {
                    map: "wide".into(),
                    x: -30.0,
                    y: 30.0,
                    z: 0.0,
                    layer: 1,
                });
            }
        })?;
        Ok(count(&picture, 'R'))
    }
    assert!(show::<0>(0.01, false)? > 30);
    assert_eq!(show::<0>(0.01, true)?, show::<0>(0.01, false)?);
    assert_eq!(show::<320>(0.05, true)?, show::<320>(0.05, false)?);
    Ok(())
}

/// Seen from the side, sprites of different planes are equally far away.
#[test]
fn sprites_at_one_distance_keep_the_2d_order() -> Result<(), Failure> {
    let picture = picture(things(), |_, me| {
        me.send(View3d {
            x: 16.0,
            z: 0.0,
            yaw: 90.0,
            ..deep()
        });
        me.send(DrawSprite {
            layer: 5,
            tint: RED,
            z: 1.0,
            ..sprite("wall", 0.0, 0.0)
        });
        me.send(DrawSprite {
            layer: 0,
            tint: BLUE,
            ..sprite("wall", 0.0, 0.0)
        });
        me.send(DrawSprite {
            layer: 1,
            tint: GREEN,
            ..sprite("wall", 0.0, 0.0)
        });
    })?;
    let seen = ['R', 'G', 'B'].map(|letter| count(&picture, letter));
    assert_eq!(seen, [64, 8, 0], "{:#?}", letters(&picture));
    Ok(())
}

/// Two thousand sprites at one distance do not pass one that is a little nearer.
#[test]
fn many_sprites_at_one_distance_stay_behind_a_nearer_one() -> Result<(), Failure> {
    let picture = picture(things(), |_, me| {
        me.send(deep());
        me.send(DrawSprite {
            tint: RED,
            layer: -1,
            z: 0.01,
            ..sprite("wall", 0.0, 0.0)
        });
        for _ in 0..2000 {
            me.send(sprite("wall", 0.0, 0.0));
        }
    })?;
    assert_eq!((count(&picture, 'R'), count(&picture, 'W')), (64, 0));
    Ok(())
}

/// More meshes, or more sprites, than one buffer of the graphics device holds.
#[test]
fn a_3d_picture_with_too_much_in_it_stops_the_game() -> Result<(), Failure> {
    type Ask = fn(&Actor, &mut Me);
    let cases: [(&str, Ask); 2] = [
        ("meshes", |_, me| {
            me.send(deep());
            (0..=1 << 20).for_each(|_| me.send(mesh("cube", 0.0, 0.0, 0.0)));
        }),
        ("sprites", |_, me| {
            me.send(deep());
            (0..1_250_000).for_each(|_| me.send(sprite("wall", 0.0, 0.0)));
        }),
    ];
    for (name, ask) in cases {
        let stopped = refused(&SMALL, things(), ask)?;
        assert_eq!(stopped, Some("render.invalid_draw"), "{name}");
    }
    Ok(())
}

#[test]
fn a_frame_of_a_wide_sprite_is_the_right_one() -> Result<(), Failure> {
    let mut library = dots();
    library
        .image("steps", image(6, &[RED, RED, GREEN, WHITE, BLUE, BLUE]))
        .sprite(
            "steps",
            Sprite {
                frames: 3,
                ..plain("steps", 2, 1)
            },
        );
    let picture = picture(library, |_, me| {
        me.send(deep());
        me.send(DrawSprite {
            frame: 1,
            ..sprite("steps", 0.0, 0.0)
        });
    })?;
    assert_eq!(&letters(&picture)[16][15..19], ".GW.");
    Ok(())
}
