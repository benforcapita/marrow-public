//! What a 2D game shows, pixel by pixel.

mod stage;

use eng_assets::Sprite;
use eng_gpu::Mode;
use render_retro::{DrawSprite, Focus, View2d};
use stage::*;

#[test]
fn the_world_point_of_the_view_is_in_the_middle_and_y_points_up() -> Result<(), Failure> {
    let picture = picture(dots(), |_, me| {
        me.send(view());
        me.send(sprite("red", 0.0, 0.0));
        me.send(sprite("green", 2.0, 1.0));
        me.send(sprite("blue", -4.0, -2.0));
    })?;
    assert_eq!((picture.width, picture.height), (8, 6));
    assert_eq!(
        letters(&picture),
        [
            "........", "........", "......G.", "....R...", "........", "B......."
        ]
    );
    Ok(())
}

#[test]
fn the_view_moves_the_picture_and_paints_its_background() -> Result<(), Failure> {
    let picture = picture(dots(), |_, me| {
        me.send(View2d {
            x: 1.0,
            y: -1.0,
            background: BLUE,
            ..view()
        });
        me.send(sprite("red", 0.0, 0.0));
    })?;
    let rows = letters(&picture);
    assert_eq!(rows[2], "BBBRBBBB");
    assert_eq!(rows.concat().matches('B').count(), 47);
    Ok(())
}

#[test]
fn a_sprite_lands_on_its_pivot_turns_around_it_and_takes_a_tint() -> Result<(), Failure> {
    let mut library = dots();
    library
        .image("walk", image(6, &[RED, RED, GREEN, WHITE, BLUE, WHITE]))
        .sprite(
            "walk",
            Sprite {
                frames: 3,
                ..plain("walk", 2, 1)
            },
        )
        .sprite(
            "footed",
            Sprite {
                pivot_x: 1,
                pivot_y: 2,
                ..plain("corners", 2, 2)
            },
        );
    let picture = picture(library, |_, me| {
        me.send(view());
        me.send(sprite("footed", 0.0, 0.0));
        me.send(DrawSprite {
            flip: true,
            ..sprite("footed", 3.0, 0.0)
        });
        me.send(DrawSprite {
            frame: 2,
            ..sprite("walk", -4.0, 3.0)
        });
        me.send(DrawSprite {
            frame: 1,
            flip: true,
            ..sprite("walk", 0.0, 3.0)
        });
        me.send(DrawSprite {
            tint: RED,
            ..sprite("white", 3.0, -2.0)
        });
    })?;
    assert_eq!(
        letters(&picture),
        [
            "BWWG....", "...RG.GR", "...BW.WB", "........", "........", ".......R"
        ]
    );
    Ok(())
}

#[test]
fn half_a_tint_blends_and_a_clear_pixel_shows_what_is_behind() -> Result<(), Failure> {
    let mut library = dots();
    library
        .image("holed", image(2, &[0xFF00_0000, RED]))
        .sprite("holed", plain("holed", 2, 1));
    let picture = picture(library, |_, me| {
        me.send(View2d {
            background: BLUE,
            ..view()
        });
        me.send(sprite("holed", 0.0, 0.0));
        me.send(DrawSprite {
            tint: 0xFFFF_FF80,
            ..sprite("white", -4.0, 0.0)
        });
    })?;
    assert_eq!(letters(&picture)[3], "?BBBBRBB");
    let blended = &picture.rgba[3 * 8 * 4..][..4];
    assert!(
        blended[0].abs_diff(128) <= 1 && blended[1] == blended[0],
        "{blended:?}"
    );
    assert_eq!(&blended[2..], [255, 255]);
    Ok(())
}

#[test]
fn layers_then_height_then_arrival_decide_what_is_in_front() -> Result<(), Failure> {
    let picture = picture(dots(), |_, me| {
        me.send(view());
        // Same place, higher layer sent first: the layer wins.
        me.send(DrawSprite {
            layer: 1,
            ..sprite("red", 0.0, 0.0)
        });
        me.send(DrawSprite {
            layer: -5,
            ..sprite("green", 0.0, 0.0)
        });
        me.send(sprite("green", 0.0, 0.0));
        // Two pixels high, sent front first: the lower one stays in front.
        me.send(sprite("corners", -4.0, 0.0));
        me.send(sprite("corners", -4.0, 1.0));
        // Same layer and height: the later one wins.
        me.send(sprite("green", 2.0, 0.0));
        me.send(sprite("blue", 2.0, -0.0));
    })?;
    assert_eq!(
        letters(&picture)[2..5],
        ["RG......", "RG..R.B.", "BW......"]
    );
    Ok(())
}

#[test]
fn what_leaves_the_picture_is_cut_and_never_fails() -> Result<(), Failure> {
    let far = [f32::MAX, f32::MIN, 1e10, -1e10, 5.0, -7.0];
    let picture = picture(dots(), move |_, me| {
        me.send(view());
        for (x, y) in [(-5.0, 4.0), (3.0, 4.0), (-5.0, -2.0), (3.0, -2.0)] {
            me.send(sprite("corners", x, y));
        }
        for x in far {
            me.send(sprite("red", x, 0.0));
            me.send(sprite("red", 0.0, x));
        }
    })?;
    assert_eq!(
        letters(&picture),
        [
            "W......B", "........", "........", "........", "........", "G......R"
        ]
    );
    Ok(())
}

#[test]
fn positions_round_the_same_way_on_both_sides_of_zero() {
    for (value, pixel) in [
        (-1.5, -1),
        (-0.6, -1),
        (-0.5, 0),
        (-0.4, 0),
        (0.4, 0),
        (0.5, 1),
        (1.5, 2),
    ] {
        assert_eq!(render_retro::pixel(value), pixel, "{value}");
    }
}

fn column(rows: &[String], letter: char) -> Option<usize> {
    rows.iter().find_map(|row| row.find(letter))
}

/// The view creeps by a tenth of a pixel in each tick.
#[test]
fn a_still_sprite_moves_by_whole_pixels_and_a_followed_one_stays() -> Result<(), Failure> {
    let mut stage = Stage::new(&SMALL, dots().finish()?, |_, me| {
        let creep = me.tick().0 as f32 / 10.0;
        me.send(Focus {
            x: creep,
            y: 0.0,
            z: 0.0,
        });
        me.send(View2d { x: 0.3, ..view() });
        me.send(sprite("red", creep, 0.0));
        me.send(sprite("green", 0.0, 1.0));
        me.send(sprite("blue", 1.0, 1.0));
    })?;
    stage.runtime.step().map_err(|error| format!("{error:?}"))?;
    let mut still = Vec::new();
    for _ in 0..20 {
        stage.play(1).map_err(|error| format!("{error:?}"))?;
        let rows = letters(&stage.session.picture()?);
        assert_eq!(column(&rows, 'R'), Some(4), "{rows:?}");
        let green = column(&rows, 'G').ok_or("green is gone")?;
        // Two things that stand still never move against each other.
        assert_eq!(column(&rows, 'B'), Some(green + 1));
        still.push(green);
    }
    assert!(
        still
            .windows(2)
            .all(|two| two[1] == two[0] || two[1] + 1 == two[0])
    );
    assert_eq!((still[0], still[19]), (4, 2));
    Ok(())
}

#[test]
fn a_tick_without_a_view_has_no_picture() -> Result<(), Failure> {
    let mut stage = Stage::new(&SMALL, dots().finish()?, |_, me| {
        if me.tick().0 != 3 {
            me.send(view());
        }
        me.send(sprite("red", 0.0, 0.0));
    })?;
    let mut seen = Vec::new();
    for _ in 0..5 {
        stage.play(1).map_err(|error| format!("{error:?}"))?;
        seen.push(
            stage
                .session
                .picture()
                .map(drop)
                .map_err(|error| error.code),
        );
    }
    let missing = Err("platform.no_picture");
    assert_eq!(seen, [missing, Ok(()), Ok(()), missing, Ok(())]);
    Ok(())
}

#[test]
fn a_bad_request_stops_the_game_with_its_code() -> Result<(), Failure> {
    type Ask = fn(&Actor, &mut eng_core::Me);
    let cases: [(&str, Ask, &str); 14] = [
        (
            "two views",
            |_, me| {
                me.send(view());
                me.send(view());
            },
            "render.duplicate_event",
        ),
        (
            "two points to follow",
            |_, me| {
                me.send(Focus {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                });
                me.send(Focus {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                });
            },
            "render.duplicate_event",
        ),
        (
            "no width",
            |_, me| me.send(View2d { width: 0, ..view() }),
            "render.invalid_view",
        ),
        (
            "no height",
            |_, me| {
                me.send(View2d {
                    height: 0,
                    ..view()
                })
            },
            "render.invalid_view",
        ),
        (
            "too wide",
            |_, me| {
                me.send(View2d {
                    width: 1025,
                    ..view()
                })
            },
            "render.invalid_view",
        ),
        (
            "too high",
            |_, me| {
                me.send(View2d {
                    height: u64::MAX,
                    ..view()
                })
            },
            "render.invalid_view",
        ),
        (
            "unknown sprite",
            |_, me| me.send(sprite("purple", 0.0, 0.0)),
            "render.unknown_content",
        ),
        (
            "unknown frame",
            |_, me| {
                me.send(DrawSprite {
                    frame: 1,
                    ..sprite("red", 0.0, 0.0)
                })
            },
            "render.unknown_content",
        ),
        (
            "sprite not a number",
            |_, me| me.send(sprite("red", f32::NAN, 0.0)),
            "render.invalid_draw",
        ),
        (
            "depth not finite",
            |_, me| {
                me.send(DrawSprite {
                    z: f32::INFINITY,
                    ..sprite("red", 0.0, 0.0)
                })
            },
            "render.invalid_draw",
        ),
        (
            "view not finite",
            |_, me| {
                me.send(View2d {
                    y: f32::NAN,
                    ..view()
                })
            },
            "render.invalid_draw",
        ),
        (
            "focus not finite",
            |_, me| {
                me.send(Focus {
                    x: 0.0,
                    y: f32::NEG_INFINITY,
                    z: 0.0,
                })
            },
            "render.invalid_draw",
        ),
        (
            "tint too long",
            |_, me| {
                me.send(DrawSprite {
                    tint: 0x1_0000_0000,
                    ..sprite("red", 0.0, 0.0)
                })
            },
            "render.invalid_draw",
        ),
        (
            "background too long",
            |_, me| {
                me.send(View2d {
                    background: u64::MAX,
                    ..view()
                })
            },
            "render.invalid_draw",
        ),
    ];
    for (name, ask, code) in cases {
        // A game without a graphics device hears of its mistakes as well.
        for mode in [SMALL, Mode::Dormant] {
            assert_eq!(refused(&mode, dots(), ask)?, Some(code), "{name}");
        }
    }
    let widest = |_: &Actor, me: &mut eng_core::Me| {
        me.send(View2d {
            width: 1024,
            height: 1,
            ..view()
        });
        me.send(DrawSprite {
            tint: 0,
            ..sprite("red", f32::MAX, 0.0)
        });
    };
    assert_eq!(refused(&SMALL, dots(), widest)?, None);
    Ok(())
}

#[test]
fn the_brick_only_listens() -> Result<(), Failure> {
    let manifest = eng_brick::BrickManifest::parse("brick.toml", include_str!("../brick.toml"))?;
    assert_eq!(manifest.provides(), ["renderer"]);
    assert_eq!(manifest.systems().keys().collect::<Vec<_>>(), ["present"]);
    assert!(
        manifest
            .systems()
            .values()
            .all(|system| system.sends.is_empty())
    );
    Ok(())
}

#[test]
fn an_empty_world_shows_its_background_and_the_window_behind_it_is_black() -> Result<(), Failure> {
    let mut stage = Stage::new(&SMALL, dots().finish()?, |_, me| {
        me.send(View2d {
            background: 0x8040_20FF,
            ..view()
        });
    })?;
    // Something else was in the window before.
    stage.session.access().frame(|frame| {
        frame.queue().write_texture(
            frame.target_texture().as_image_copy(),
            &[200; 4 * 4 * 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(16),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
        );
    })?;
    stage.play(2).map_err(|error| format!("{error:?}"))?;
    let picture = stage.session.picture()?;
    assert!(
        picture
            .rgba
            .chunks_exact(4)
            .all(|pixel| pixel == [0x80, 0x40, 0x20, 0xFF])
    );
    let window = stage.session.readback()?;
    assert!(window.chunks_exact(4).all(|pixel| pixel == [0, 0, 0, 255]));
    Ok(())
}

/// Every pixel of a part of an image lands on its own place, turned or not.
#[test]
fn a_part_of_an_image_is_copied_pixel_by_pixel() -> Result<(), Failure> {
    let color = |x: u64, y: u64| (x * 40) << 24 | (y * 40) << 16 | 0x7FFF;
    let sheet: Vec<u64> = (0..36).map(|at| color(at % 6, at / 6)).collect();
    let mut library = dots();
    library.image("sheet", image(6, &sheet)).sprite(
        "part",
        Sprite {
            x: 1,
            y: 2,
            ..plain("sheet", 4, 3)
        },
    );
    let picture = picture(library, |_, me| {
        me.send(view());
        me.send(sprite("part", -4.0, 3.0));
        me.send(DrawSprite {
            flip: true,
            ..sprite("part", 4.0, 0.0)
        });
    })?;
    let shown = |x: usize, y: usize| {
        let at = (y * 8 + x) * 4;
        picture.rgba[at..at + 4]
            .iter()
            .fold(0, |color, part| color << 8 | u64::from(*part))
    };
    for y in 0..3 {
        for x in 0..4 {
            let expected = color(x + 1, y + 2);
            let (x, y) = (x as usize, y as usize);
            assert_eq!(shown(x, y), expected, "({x}, {y})");
            assert_eq!(shown(7 - x, y + 3), expected, "turned ({x}, {y})");
        }
    }
    Ok(())
}
