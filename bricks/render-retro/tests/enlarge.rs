//! What a window shows: the picture, enlarged by a whole number and centered.
//! An offscreen target stands in for the window.

mod stage;

use eng_gpu::{Mode, Picture};
use render_retro::View2d;
use stage::*;

/// A picture of 320x180 with a dot in each corner and one in the middle, as the
/// window of this size shows it. The picture itself comes second.
fn shown(width: u32, height: u32) -> Result<(Picture, Picture), Failure> {
    let mut stage = Stage::new(
        &Mode::Offscreen { width, height },
        dots().finish()?,
        |_, me| {
            me.send(View2d {
                width: 320,
                height: 180,
                background: GRAY,
                ..view()
            });
            for (name, x, y) in [
                ("red", -160.0, 90.0),
                ("green", 159.0, 90.0),
                ("blue", -160.0, -89.0),
                ("white", 159.0, -89.0),
                ("red", 0.0, 0.0),
            ] {
                me.send(sprite(name, x, y));
            }
        },
    )?;
    stage.play(2).map_err(|error| format!("{error:?}"))?;
    let rgba = stage.session.readback()?;
    Ok((
        Picture {
            width,
            height,
            rgba,
        },
        stage.session.picture()?,
    ))
}

/// The place and size of the block of a color: left, top, width, height.
fn block(picture: &Picture, letter: char, near: (usize, usize)) -> (usize, usize, usize, usize) {
    let rows = letters(picture);
    let is = |x: usize, y: usize| {
        rows.get(y)
            .is_some_and(|row| row[..].chars().nth(x) == Some(letter))
    };
    let (x, y) = near;
    assert!(is(x, y), "{letter} is not at {near:?}");
    let left = (0..=x).rev().take_while(|x| is(*x, y)).last().unwrap_or(x);
    let top = (0..=y).rev().take_while(|y| is(x, *y)).last().unwrap_or(y);
    let width = (left..).take_while(|x| is(*x, y)).count();
    let height = (top..).take_while(|y| is(x, *y)).count();
    (left, top, width, height)
}

#[test]
fn a_window_of_the_same_size_shows_the_picture_itself() -> Result<(), Failure> {
    let (window, picture) = shown(320, 180)?;
    assert_eq!(window, picture);
    Ok(())
}

#[test]
fn a_big_window_shows_whole_blocks_between_black_bars() -> Result<(), Failure> {
    let (window, _) = shown(1000, 700)?;
    // Three times 320x180 is 960x540, which leaves 20 and 80 on each side.
    assert_eq!(block(&window, 'R', (20, 80)), (20, 80, 3, 3));
    assert_eq!(block(&window, 'G', (979, 80)), (977, 80, 3, 3));
    assert_eq!(block(&window, 'B', (20, 619)), (20, 617, 3, 3));
    assert_eq!(block(&window, 'W', (979, 619)), (977, 617, 3, 3));
    assert_eq!(block(&window, 'R', (501, 351)), (500, 350, 3, 3));
    let all = letters(&window).concat();
    assert_eq!(all.matches('.').count(), 1000 * 700 - 960 * 540);
    assert_eq!(all.matches('g').count(), 960 * 540 - 5 * 9);
    Ok(())
}

#[test]
fn a_small_window_shows_the_middle() -> Result<(), Failure> {
    let (window, _) = shown(100, 100)?;
    assert_eq!(block(&window, 'R', (50, 50)), (50, 50, 1, 1));
    assert_eq!(
        letters(&window).concat().matches('g').count(),
        100 * 100 - 1
    );
    // Narrow but high: the middle of its width, and bars above and below.
    let (window, _) = shown(100, 400)?;
    assert_eq!(block(&window, 'R', (50, 200)), (50, 200, 1, 1));
    assert_eq!(letters(&window).concat().matches('.').count(), 100 * 220);
    Ok(())
}

#[test]
fn the_picture_does_not_depend_on_the_window() -> Result<(), Failure> {
    let (_, first) = shown(320, 180)?;
    for (width, height) in [(1000, 700), (100, 100), (1, 1), (641, 359)] {
        assert!(shown(width, height)?.1 == first, "{width}x{height}");
    }
    Ok(())
}

#[test]
fn a_window_that_changes_its_size_shows_the_same_picture_anew() -> Result<(), Failure> {
    let mut stage = Stage::new(
        &Mode::Offscreen {
            width: 8,
            height: 6,
        },
        dots().finish()?,
        |_, me| {
            me.send(View2d {
                background: GRAY,
                ..view()
            });
            me.send(sprite("red", 0.0, 0.0));
        },
    )?;
    stage.play(2).map_err(|error| format!("{error:?}"))?;
    for (width, height, scale) in [(17, 13, 2), (8, 6, 1), (24, 18, 3)] {
        stage.session.resize(width, height)?;
        stage.runtime.draw().map_err(|error| format!("{error:?}"))?;
        let rgba = stage.session.readback()?;
        let window = letters(&Picture {
            width,
            height,
            rgba,
        })
        .concat();
        assert_eq!(
            window.matches('R').count(),
            scale * scale,
            "{width}x{height}"
        );
        assert_eq!(
            window.matches('g').count(),
            47 * scale * scale,
            "{width}x{height}"
        );
    }
    Ok(())
}

#[test]
fn a_tick_without_a_view_shows_black() -> Result<(), Failure> {
    let mut stage = Stage::new(&SMALL, dots().finish()?, |_, me| {
        if me.tick().0 < 3 {
            me.send(View2d {
                background: WHITE,
                ..view()
            });
        }
    })?;
    let mut seen = Vec::new();
    for _ in 0..5 {
        stage.play(1).map_err(|error| format!("{error:?}"))?;
        let rgba = stage.session.readback()?;
        let window = Picture {
            width: 4,
            height: 4,
            rgba,
        };
        seen.push(letters(&window).concat());
    }
    let (black, white) = (".".repeat(16), "W".repeat(16));
    assert_eq!(
        seen,
        [&white, &white, &black, &black, &black].map(String::as_str)
    );
    Ok(())
}
