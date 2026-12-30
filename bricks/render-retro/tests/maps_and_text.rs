//! Tilemaps in the world, and text on the screen.

mod stage;

use eng_assets::{Font, Library, Map, Sprite};
use eng_core::Me;
use eng_gpu::Mode;
use render_retro::{DrawMap, DrawSprite, DrawText, View2d};
use stage::*;

/// Tiles of 2x2 in one color each: 1 red, 2 green, 3 blue, 4 white.
fn tiles() -> Library {
    let row = [RED, RED, GREEN, GREEN, BLUE, BLUE, WHITE, WHITE];
    let mut library = dots();
    library.image("tiles", image(8, &[row, row].concat())).map(
        "room",
        Map {
            image: "tiles".into(),
            tile: 2,
            columns: 3,
            rows: 2,
            cells: vec![1, 0, 2, 3, 4, 1],
            units_per_pixel: 1.0,
        },
    );
    library
}

fn map(map: &str, x: f32, y: f32) -> DrawMap {
    DrawMap {
        map: map.into(),
        x,
        y,
        z: 0.0,
        layer: 0,
    }
}

#[test]
fn a_map_hangs_from_its_top_left_corner_and_leaves_empty_places_open() -> Result<(), Failure> {
    let picture = picture(tiles(), |_, me| {
        me.send(view());
        me.send(map("room", -3.0, 2.0));
    })?;
    assert_eq!(
        letters(&picture),
        [
            "........", ".RR..GG.", ".RR..GG.", ".BBWWRR.", ".BBWWRR.", "........"
        ]
    );
    Ok(())
}

#[test]
fn a_map_lies_under_sprites_of_its_layer_and_over_lower_ones() -> Result<(), Failure> {
    let picture = picture(tiles(), |_, me| {
        me.send(view());
        me.send(sprite("white", -3.0, 2.0));
        me.send(DrawSprite {
            layer: -1,
            ..sprite("white", -2.0, 2.0)
        });
        me.send(map("room", -3.0, 2.0));
        me.send(DrawMap {
            layer: -2,
            ..map("room", -3.0, 3.0)
        });
    })?;
    assert_eq!(letters(&picture)[..2], [".RR..GG.", ".WR..GG."]);
    Ok(())
}

/// Every place of the map shows its own tile, wherever the view stands.
#[test]
fn a_big_map_has_no_gaps_and_costs_only_what_is_seen() -> Result<(), Failure> {
    let (columns, rows) = (700, 400);
    let cells = |column: i64, row: i64| ((column * 7 + row * 3) % 4 + 1) as u16;
    let mut library = tiles();
    library.map(
        "world",
        Map {
            image: "tiles".into(),
            tile: 2,
            columns,
            rows,
            cells: (0..i64::from(columns * rows))
                .map(|at| cells(at % i64::from(columns), at / i64::from(columns)))
                .collect(),
            units_per_pixel: 1.0,
        },
    );
    let mut stage = Stage::new(&SMALL, library.finish()?, |_, me| {
        let (x, y) = VIEWS[(me.tick().0 % 4) as usize];
        me.send(View2d { x, y, ..view() });
        me.send(map("world", 0.0, 0.0));
    })?;
    stage.runtime.step().map_err(|error| format!("{error:?}"))?;
    for tick in 1..=4u64 {
        stage.play(1).map_err(|error| format!("{error:?}"))?;
        let (x, y) = VIEWS[(tick % 4) as usize];
        let picture = stage.session.picture()?;
        for (at, letter) in letters(&picture).concat().chars().enumerate() {
            let right = (x as i64 - 4 + at as i64 % 8).div_euclid(2);
            let down = (-(y as i64) - 3 + at as i64 / 8).div_euclid(2);
            let inside = (0..700).contains(&right) && (0..400).contains(&down);
            let tile = if inside { cells(right, down) } else { 0 };
            assert_eq!(
                Some(letter),
                ".RGBW".chars().nth(tile.into()),
                "{x} {y} {at}"
            );
        }
    }
    Ok(())
}
const VIEWS: [(f32, f32); 4] = [(0.0, 0.0), (64.0, -63.0), (1399.0, -799.0), (701.0, -333.0)];

/// Each letter is 2x2. Its four pixels are the four lowest bits of its number,
/// so every letter with another number looks different.
fn letters_library() -> Library {
    let bits = |code: usize, x: usize, y: usize| code >> (y * 2 + x) & 1 == 1;
    let mut pixels = Vec::new();
    for y in 0..12 {
        for x in 0..32 {
            let code = 32 + y / 2 * 16 + x / 2;
            pixels.push(if bits(code, x % 2, y % 2) { WHITE } else { 0 });
        }
    }
    let mut library = dots();
    library.image("letters", image(32, &pixels)).font(
        "tiny",
        Font {
            image: "letters".into(),
            cell_width: 2,
            cell_height: 2,
            columns: 16,
        },
    );
    library
}

fn say(text: &str, x: i64, y: i64) -> DrawText {
    DrawText {
        font: "tiny".into(),
        text: text.into(),
        x,
        y,
        layer: 0,
        color: WHITE,
    }
}

#[test]
fn text_runs_from_its_top_left_and_breaks_lines() -> Result<(), Failure> {
    let picture = picture(letters_library(), |_, me| {
        me.send(View2d {
            x: 100.0,
            y: 50.0,
            ..view()
        });
        // H = 1000, i = 1001, o = 1111 from the last pixel to the first.
        me.send(say("Hi\no", 1, 1));
    })?;
    assert_eq!(
        letters(&picture),
        [
            "........", "...W....", "..W.W...", ".WW.....", ".WW.....", "........"
        ]
    );
    Ok(())
}

#[test]
fn a_line_may_end_the_windows_way() -> Result<(), Failure> {
    let shown = |text: &'static str| {
        picture(letters_library(), move |_, me| {
            me.send(view());
            me.send(say(text, 1, 1));
        })
    };
    let expected = letters(&shown("Hi\no")?);
    assert_eq!(letters(&shown("Hi\r\no\r\n")?), expected);
    Ok(())
}

/// Three maps of a million tiles, all in view, need more than the 256 MiB that a
/// graphics device holds in one buffer.
#[test]
fn a_picture_with_too_much_in_it_stops_the_game() -> Result<(), Failure> {
    let mut library = tiles();
    library.map(
        "sand",
        Map {
            image: "tiles".into(),
            tile: 1,
            columns: 1000,
            rows: 1000,
            cells: vec![1; 1_000_000],
            units_per_pixel: 1.0,
        },
    );
    let stopped = refused(&SMALL, library, |_, me| {
        me.send(View2d {
            width: 1024,
            height: 1024,
            ..view()
        });
        for _ in 0..3 {
            me.send(map("sand", -500.0, 500.0));
        }
    })?;
    assert_eq!(stopped, Some("render.invalid_draw"));
    Ok(())
}

#[test]
fn an_unknown_character_is_a_question_mark_and_the_ends_of_the_font_work() -> Result<(), Failure> {
    let picture = picture(letters_library(), |_, me| {
        me.send(view());
        // ~ = 1110, space = 0000, ? = 1111.
        me.send(say("é ~\u{7f}", 0, 0));
    })?;
    assert_eq!(letters(&picture)[..2], ["WW...WWW", "WW..WWWW"]);
    Ok(())
}

#[test]
fn text_has_a_color_lies_over_the_world_and_follows_its_layers() -> Result<(), Failure> {
    let picture = picture(letters_library(), |_, me| {
        me.send(view());
        me.send(DrawText {
            layer: 1,
            color: RED,
            ..say("o", 0, 0)
        });
        me.send(DrawText {
            layer: -9,
            color: GREEN,
            ..say("oo", 0, 0)
        });
        me.send(DrawText {
            color: BLUE,
            ..say("o", 2, 0)
        });
        me.send(DrawSprite {
            layer: 99,
            ..sprite("corners", -4.0, 3.0)
        });
    })?;
    assert_eq!(letters(&picture)[..2], ["RRBB....", "RRBB...."]);
    Ok(())
}

#[test]
fn text_outside_the_picture_is_cut_and_never_fails() -> Result<(), Failure> {
    let picture = picture(letters_library(), |_, me| {
        me.send(view());
        me.send(say("oooooo", -3, -1));
        me.send(say("ooo", 7, 5));
        for far in [i64::MIN, i64::MAX, 1 << 40] {
            me.send(say("o\no", far, 0));
            me.send(say("o\no", 0, far));
        }
        me.send(say("", 3, 3));
        me.send(say("\n\n", 3, 3));
    })?;
    assert_eq!(
        letters(&picture),
        [
            "WWWWWWWW", "........", "........", "........", "........", ".......W"
        ]
    );
    Ok(())
}

#[test]
fn a_bad_map_or_text_stops_the_game() -> Result<(), Failure> {
    type Ask = fn(&Actor, &mut Me);
    let cases: [(&str, Ask, &str); 5] = [
        (
            "unknown map",
            |_, me| me.send(map("attic", 0.0, 0.0)),
            "render.unknown_content",
        ),
        (
            "map not finite",
            |_, me| me.send(map("room", 0.0, f32::NAN)),
            "render.invalid_draw",
        ),
        (
            "map too far back",
            |_, me| {
                me.send(DrawMap {
                    z: f32::INFINITY,
                    ..map("room", 0.0, 0.0)
                })
            },
            "render.invalid_draw",
        ),
        (
            "unknown font",
            |_, me| me.send(say("o", 0, 0)),
            "render.unknown_content",
        ),
        (
            "color too long",
            |_, me| {
                me.send(DrawText {
                    font: "tiny".into(),
                    color: 1 << 32,
                    ..say("o", 0, 0)
                });
            },
            "render.invalid_draw",
        ),
    ];
    for (name, ask, code) in cases {
        assert_eq!(refused(&Mode::Dormant, tiles(), ask)?, Some(code), "{name}");
    }
    let far = |_: &Actor, me: &mut Me| {
        me.send(view());
        me.send(map("room", f32::MAX, f32::MIN));
        me.send(map("room", f32::MIN, f32::MAX));
    };
    assert_eq!(refused(&SMALL, tiles(), far)?, None);
    // Sprites of a sheet and tiles of a map may share one image.
    let mut shared = tiles();
    shared.sprite(
        "tile",
        Sprite {
            x: 2,
            ..plain("tiles", 2, 2)
        },
    );
    let picture = picture(shared, |_, me| {
        me.send(view());
        me.send(map("room", -4.0, 3.0));
        me.send(sprite("tile", -2.0, 3.0));
    })?;
    assert_eq!(letters(&picture)[0], "RRGGGG..");
    Ok(())
}

/// Tiles are counted row by row, also where the image is not a whole number of
/// tiles wide.
#[test]
fn tiles_come_from_every_row_of_the_image() -> Result<(), Failure> {
    let mut library = Library::new();
    library
        .image(
            "sheet",
            image(
                5,
                &[
                    RED, RED, GREEN, GREEN, GRAY, RED, RED, GREEN, GREEN, GRAY, BLUE, BLUE, WHITE,
                    WHITE, GRAY, BLUE, BLUE, WHITE, WHITE, GRAY,
                ],
            ),
        )
        .map(
            "all",
            Map {
                image: "sheet".into(),
                tile: 2,
                columns: 4,
                rows: 1,
                cells: vec![4, 3, 2, 1],
                units_per_pixel: 1.0,
            },
        );
    let picture = picture(library, |_, me| {
        me.send(view());
        me.send(map("all", -4.0, 0.0));
    })?;
    assert_eq!(
        letters(&picture)[2..6],
        ["........", "WWBBGGRR", "WWBBGGRR", "........"]
    );
    Ok(())
}
