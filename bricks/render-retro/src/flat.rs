//! Arranges a 2D scene: which part of which image goes on which pixels, and
//! what is in front. All of it in whole numbers, so pixels never shimmer.

use std::cmp::Ordering;

use crate::View2d;
use crate::requests::{Found, Scene};
use crate::text;

/// A part of an image and the place on the screen that it fills, pixel by pixel.
pub struct Quad {
    pub image: &'static str,
    pub pixels: &'static eng_assets::Image,
    /// The top left of the part in the image.
    pub from: (u32, u32),
    pub size: (u32, u32),
    /// The top left on the screen. It may lie outside.
    pub to: (i64, i64),
    pub flip: bool,
    pub tint: u32,
}

/// The pixel that a position falls on. Halves go up on both sides of zero, so
/// a thing that passes zero moves as evenly as anywhere else.
fn pixel(value: f32) -> i64 {
    (f64::from(value) + 0.5).floor() as i64
}

/// Where the world lies on the screen.
struct Window {
    width: i64,
    height: i64,
    center: (i64, i64),
}

impl Window {
    /// Each position rounds on its own before they are combined. A followed
    /// sprite then stays put, and still things never move against each other.
    fn place(&self, x: f32, y: f32) -> (i64, i64) {
        let right = pixel(x).saturating_sub(self.center.0);
        let down = self.center.1.saturating_sub(pixel(y));
        (
            right.saturating_add(self.width / 2),
            down.saturating_add(self.height / 2),
        )
    }

    fn shows(&self, quad: &Quad) -> bool {
        let inside =
            |to: i64, size: u32, side: i64| to < side && to.saturating_add(i64::from(size)) > 0;
        inside(quad.to.0, quad.size.0, self.width) && inside(quad.to.1, quad.size.1, self.height)
    }
}

/// The rows or columns of a map that reach into the picture.
fn seen(start: i64, tile: u32, count: u32, side: i64) -> std::ops::Range<u32> {
    let tile = i64::from(tile);
    let reach = side.saturating_sub(start);
    let first = 0i64.saturating_sub(start).div_euclid(tile);
    let last = reach.div_euclid(tile) + i64::from(reach.rem_euclid(tile) > 0);
    let within = |at: i64| at.clamp(0, i64::from(count)) as u32;
    within(first)..within(last)
}

/// What decides who is in front in the world: the layer, then maps behind
/// sprites, then higher things behind lower ones. Ties keep the order of arrival.
pub type Depth = (i64, bool, f32);

pub fn compare(a: &Depth, b: &Depth) -> Ordering {
    let higher_first = b.2.partial_cmp(&a.2).unwrap_or(Ordering::Equal);
    (a.0, a.1).cmp(&(b.0, b.1)).then(higher_first)
}

/// The text of a scene, which lies on the screen in 2D and in 3D.
pub fn text(scene: &Scene, width: u64, height: u64) -> Vec<Quad> {
    let window = Window {
        width: width as i64,
        height: height as i64,
        center: (0, 0),
    };
    let mut quads = text::lay(&scene.texts);
    quads.retain(|quad| window.shows(quad));
    quads
}

/// The whole picture, back to front.
pub fn arrange(scene: &Scene, view: &View2d) -> Vec<Quad> {
    let focus = scene
        .focus
        .map_or((0, 0), |focus| (pixel(focus.x), pixel(focus.y)));
    let window = Window {
        width: view.width as i64,
        height: view.height as i64,
        center: (
            focus.0.saturating_add(pixel(view.x)),
            focus.1.saturating_add(pixel(view.y)),
        ),
    };
    let mut world: Vec<(Depth, Quad)> = Vec::new();
    for (ask, Found { item, id, image }) in &scene.sprites {
        let (width, height) = (item.width, item.height);
        let (x, y) = window.place(ask.x, ask.y);
        let left = if ask.flip {
            i64::from(width) - i64::from(item.pivot_x)
        } else {
            i64::from(item.pivot_x)
        };
        let to = (
            x.saturating_sub(left),
            y.saturating_sub(i64::from(item.pivot_y)),
        );
        let quad = Quad {
            image: id,
            pixels: image,
            from: (item.x + ask.frame as u32 * width, item.y),
            size: (width, height),
            to,
            flip: ask.flip,
            tint: ask.tint as u32,
        };
        world.push(((ask.layer, true, ask.y), quad));
    }
    for (ask, Found { item, id, image }) in &scene.maps {
        let corner = window.place(ask.x, ask.y);
        let tile = item.tile;
        let across = image.width / tile;
        // Only the tiles in view, so the size of a map costs nothing.
        for row in seen(corner.1, tile, item.rows, window.height) {
            for column in seen(corner.0, tile, item.columns, window.width) {
                let cell = item.cells[row as usize * item.columns as usize + column as usize];
                let Some(number) = u32::from(cell).checked_sub(1) else {
                    continue;
                };
                let quad = Quad {
                    image: id,
                    pixels: image,
                    from: (number % across * tile, number / across * tile),
                    size: (tile, tile),
                    to: (
                        corner.0 + i64::from(column) * i64::from(tile),
                        corner.1 + i64::from(row) * i64::from(tile),
                    ),
                    flip: false,
                    tint: u32::MAX,
                };
                world.push(((ask.layer, false, ask.y), quad));
            }
        }
    }
    world.retain(|(_, quad)| window.shows(quad));
    world.sort_by(|a, b| compare(&a.0, &b.0));
    let world = world.into_iter().map(|(_, quad)| quad);
    world.chain(text(scene, view.width, view.height)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: eng_assets::Image = eng_assets::Image {
        width: 0,
        height: 0,
        rgba: Vec::new(),
    };

    fn shown(to: (i64, i64)) -> bool {
        let window = Window {
            width: 8,
            height: 6,
            center: (0, 0),
        };
        let pixels: &'static eng_assets::Image = Box::leak(Box::new(IMAGE));
        window.shows(&Quad {
            image: "",
            pixels,
            from: (0, 0),
            size: (2, 3),
            to,
            flip: false,
            tint: 0,
        })
    }

    /// What is outside costs nothing: it never reaches the graphics device.
    #[test]
    fn only_what_touches_the_picture_is_drawn() {
        for inside in [(0, 0), (-1, -2), (7, 5), (-1, 5), (7, -2)] {
            assert!(shown(inside), "{inside:?}");
        }
        for outside in [
            (-2, 0),
            (0, -3),
            (8, 0),
            (0, 6),
            (i64::MIN, 0),
            (0, i64::MAX),
        ] {
            assert!(!shown(outside), "{outside:?}");
        }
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
            assert_eq!(super::pixel(value), pixel, "{value}");
        }
    }

    #[test]
    fn only_the_tiles_in_view_are_visited() {
        // Tiles of 4 pixels in a picture of 8.
        for (start, visited) in [
            (0, 0..2),
            (1, 0..2),
            (-1, 0..3),
            (-4, 1..3),
            (7, 0..1),
            (8, 0..0),
            (-396, 99..100),
            (-400, 100..100),
            (i64::MIN, 100..100),
            (i64::MAX, 0..0),
        ] {
            assert_eq!(seen(start, 4, 100, 8), visited, "{start}");
        }
    }
}
