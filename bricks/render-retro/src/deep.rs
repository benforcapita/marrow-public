//! Arranges a 3D scene around the camera. Positions are taken relative to the
//! camera in f64 first, so a big world is as steady as a small one.

use std::collections::BTreeMap;
use std::ops::Range;

use eng_assets::{Image, Map, Mesh};

use crate::View3d;
use crate::flat::{Depth, compare};
use crate::requests::{Found, Scene};

/// How far things in one plane move towards the camera, one before the other,
/// as a part of their distance. It is far more than an f32 rounds, and too little
/// to see. Moving straight to the camera changes nothing on the screen.
const STEP: f64 = 4e-6;
/// How far maps in one plane move apart as well, in pixels along a slanted plane.
/// A graphics device rounds a corner to a small part of a pixel, and on a slant
/// that shifts its depth.
const SLANTED_STEP: f32 = 1.0 / 64.0;
/// Beyond this an f32 can no longer place a thing, and nothing is that near.
const FARTHEST: f64 = 1e12;
/// How far, in texels, a part of an image stays inside its edges, so that
/// rounding never shows the part next to it.
const INSET: f64 = 1.0 / 128.0;

type Vector = [f64; 3];
/// Three columns.
type Matrix = [Vector; 3];

/// A corner of a triangle. `uv` goes from 0 to 1 across the image.
pub struct Corner {
    pub place: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: u32,
}

pub enum Shape<'a> {
    Mesh(&'a str, &'static Mesh),
    Map(&'a str, &'static Map, &'static Image),
    /// Some of [`World::faces`].
    Faces(Range<u32>),
}

pub struct Thing<'a> {
    pub shape: Shape<'a>,
    pub image: Option<(&'static str, &'static Image)>,
    /// From the shape to the camera: four columns.
    pub place: [[f32; 4]; 4],
    /// From the shape's normals to the world, for a thing that takes light.
    pub turn: Option<[[f32; 4]; 3]>,
    pub tint: u32,
    /// How far it moves towards the camera, in pixels along its slant.
    pub nearer: f32,
}

/// Light that falls on every mesh, and fog.
pub struct Air {
    pub ambient: u32,
    /// The way to each light, and its color.
    pub lights: [([f32; 3], u32); 2],
    pub fog: u32,
    /// Fog at a distance `d` is `d * slope + start`, from 0 to 1.
    pub slope: f32,
    pub start: f32,
}

pub struct World<'a> {
    /// How much a unit at distance 1 covers of half the picture.
    pub lens: [f32; 2],
    pub air: Air,
    pub things: Vec<Thing<'a>>,
    /// The sprites, already placed in front of the camera.
    pub faces: Vec<Corner>,
}

fn times(matrix: &Matrix, [x, y, z]: Vector) -> Vector {
    std::array::from_fn(|row| matrix[0][row] * x + matrix[1][row] * y + matrix[2][row] * z)
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    b.map(|column| times(a, column))
}

fn transposed(matrix: &Matrix) -> Matrix {
    std::array::from_fn(|column| std::array::from_fn(|row| matrix[row][column]))
}

/// Rolls around `z`, then pitches around `x`, then yaws around `y`.
fn turned(yaw: f32, pitch: f32, roll: f32) -> Matrix {
    let [(ys, yc), (ps, pc), (rs, rc)] =
        [yaw, pitch, roll].map(|angle| f64::from(angle).to_radians().sin_cos());
    let yaw = [[yc, 0.0, -ys], [0.0, 1.0, 0.0], [ys, 0.0, yc]];
    let pitch = [[1.0, 0.0, 0.0], [0.0, pc, ps], [0.0, -ps, pc]];
    let roll = [[rc, rs, 0.0], [-rs, rc, 0.0], [0.0, 0.0, 1.0]];
    product(&yaw, &product(&pitch, &roll))
}

struct Camera {
    eye: Vector,
    /// From the world to the camera.
    turn: Matrix,
}

impl Camera {
    fn sees(&self, x: f32, y: f32, z: f32) -> Vector {
        let [ex, ey, ez] = self.eye;
        let away = [f64::from(x) - ex, f64::from(y) - ey, f64::from(z) - ez];
        times(&self.turn, away)
    }
}

/// The columns for the graphics device, or `None` for a thing out of all reach.
fn placed(turn: &Matrix, size: f64, at: Vector) -> Option<[[f32; 4]; 4]> {
    let column = |[x, y, z]: Vector, size: f64, last: f32| {
        [
            (x * size) as f32,
            (y * size) as f32,
            (z * size) as f32,
            last,
        ]
    };
    let near = at
        .iter()
        .chain([&size])
        .all(|number| number.abs() < FARTHEST);
    near.then(|| {
        [
            column(turn[0], size, 0.0),
            column(turn[1], size, 0.0),
            column(turn[2], size, 0.0),
            column(at, 1.0, 1.0),
        ]
    })
}

/// A sprite or a map, which the 2D order puts in front of others in its plane.
enum Upright<'s, 'a> {
    Sprite(&'s (&'a crate::DrawSprite, Found<eng_assets::Sprite>)),
    Map(&'s (&'a crate::DrawMap, Found<Map>)),
}

impl Upright<'_, '_> {
    fn order(&self) -> Depth {
        match self {
            Self::Sprite((ask, _)) => (ask.layer, true, ask.y),
            Self::Map((ask, _)) => (ask.layer, false, ask.y),
        }
    }
}

/// The places of sprites and maps that could lie at one depth, back to front.
/// Maps share a plane. A sprite is flat to the picture, so it also shares its
/// distance from the camera with other sprites, whatever plane they are in.
///
/// Sprites at one distance have exactly the same depth, and the later one wins,
/// so only a map takes a place of its own. However many sprites there are, they
/// never come nearer than the maps before them ask for.
#[derive(Default)]
struct Places {
    in_plane: BTreeMap<u32, Plane>,
    at_distance: BTreeMap<u32, u32>,
}

#[derive(Default)]
struct Plane {
    /// The first place that is free for a sprite, and for a map.
    sprite: u32,
    map: u32,
    maps: u32,
}

/// Adding zero makes -0 and 0 one place.
fn at<T: Default>(places: &mut BTreeMap<u32, T>, number: f32) -> &mut T {
    places.entry((number + 0.0).to_bits()).or_default()
}

impl Places {
    fn sprite(&mut self, z: f32, distance: f32) -> u32 {
        let plane = at(&mut self.in_plane, z);
        let at_distance = at(&mut self.at_distance, distance);
        let place = plane.sprite.max(*at_distance);
        (plane.sprite, plane.map) = (place, plane.map.max(place + 1));
        *at_distance = place;
        place
    }

    /// The same for a map, and how many other maps are behind it.
    fn map(&mut self, z: f32) -> (u32, u32) {
        let plane = at(&mut self.in_plane, z);
        let place = plane.map;
        (plane.sprite, plane.map) = (place + 1, place + 1);
        plane.maps += 1;
        (place, plane.maps - 1)
    }
}

/// What a thing multiplies its distance with to lie before those behind it. Past
/// 125,000 places the order is lost.
fn nearer(place: u32) -> f64 {
    1.0 - (f64::from(place) * STEP).min(0.5)
}

pub fn arrange<'a>(scene: &Scene<'a>, view: &View3d) -> World<'a> {
    let focus = scene
        .focus
        .map_or([0.0; 3], |focus| [focus.x, focus.y, focus.z].map(f64::from));
    let own = [view.x, view.y, view.z].map(f64::from);
    let camera = Camera {
        eye: std::array::from_fn(|axis| own[axis] + focus[axis]),
        turn: transposed(&turned(view.yaw, view.pitch, 0.0)),
    };
    let mut things: Vec<Thing> = scene
        .meshes
        .iter()
        .filter_map(|(ask, solid)| {
            let turn = turned(ask.yaw, ask.pitch, ask.roll);
            let size = f64::from(ask.scale);
            let at = camera.sees(ask.x, ask.y, ask.z);
            // A negative scale turns a mesh inside out, and its normals with it.
            let normals = turn.map(|column| {
                let [x, y, z] = column.map(|number| (number * size.signum()) as f32);
                [x, y, z, 0.0]
            });
            Some(Thing {
                shape: Shape::Mesh(&ask.mesh, solid.mesh),
                image: solid.image,
                place: placed(&product(&camera.turn, &turn), size, at)?,
                turn: Some(normals),
                tint: ask.tint as u32,
                nearer: 0.0,
            })
        })
        .collect();

    let sprites = scene.sprites.iter().map(Upright::Sprite);
    let mut upright: Vec<_> = sprites.chain(scene.maps.iter().map(Upright::Map)).collect();
    upright.sort_by(|a, b| compare(&a.order(), &b.order()));
    let mut places = Places::default();
    let mut faces = Vec::new();
    for one in upright {
        match one {
            Upright::Sprite((ask, found)) => {
                let at = camera.sees(ask.x, ask.y, ask.z);
                // Rounded first, so that equal distances stay equal.
                let distance = at[2] as f32;
                let at = [at[0], at[1], f64::from(distance)];
                let nearer = nearer(places.sprite(ask.z, distance));
                if at.iter().any(|number| number.abs() >= FARTHEST) {
                    continue;
                }
                let start = faces.len() as u32;
                face(&mut faces, ask, found, at, nearer);
                let end = faces.len() as u32;
                // Sprites next to each other that share an image are one call.
                if let Some(Thing {
                    shape: Shape::Faces(range),
                    image: Some((id, _)),
                    ..
                }) = things.last_mut()
                    && *id == found.id
                {
                    range.end = end;
                    continue;
                }
                things.push(Thing {
                    shape: Shape::Faces(start..end),
                    image: Some((found.id, found.image)),
                    place: [
                        [1.0, 0.0, 0.0, 0.0],
                        [0.0, 1.0, 0.0, 0.0],
                        [0.0, 0.0, 1.0, 0.0],
                        [0.0, 0.0, 0.0, 1.0],
                    ],
                    turn: None,
                    tint: u32::MAX,
                    // It is flat to the picture, so it has no slant.
                    nearer: 0.0,
                });
            }
            Upright::Map((ask, found)) => {
                let (place, slanted) = places.map(ask.z);
                let nearer = nearer(place);
                let at = camera
                    .sees(ask.x, ask.y, ask.z)
                    .map(|number| number * nearer);
                let Some(columns) = placed(&camera.turn, nearer, at) else {
                    continue;
                };
                things.push(Thing {
                    shape: Shape::Map(&ask.map, found.item, found.image),
                    image: Some((found.id, found.image)),
                    place: columns,
                    turn: None,
                    tint: u32::MAX,
                    nearer: slanted as f32 * SLANTED_STEP,
                });
            }
        }
    }

    let high = 1.0 / (f64::from(view.fov) / 2.0).to_radians().tan();
    World {
        lens: [
            (high * view.height as f64 / view.width as f64) as f32,
            high as f32,
        ],
        air: air(scene, view),
        things,
        faces,
    }
}

fn air(scene: &Scene, view: &View3d) -> Air {
    let light = |light: &crate::Light| {
        let way = times(&turned(light.yaw, -light.pitch, 0.0), [0.0, 0.0, 1.0]);
        (way.map(|number| number as f32), light.color as u32)
    };
    let slope = scene
        .fog
        .map_or(0.0, |fog| 1.0 / (f64::from(fog.far) - f64::from(fog.near)));
    Air {
        ambient: view.ambient as u32,
        lights: std::array::from_fn(|at| scene.lights.get(at).map_or(([0.0; 3], 0), light)),
        fog: scene.fog.map_or(0, |fog| fog.color as u32),
        slope: slope as f32,
        start: scene.fog.map_or(0.0, |fog| -f64::from(fog.near) * slope) as f32,
    }
}

/// Two triangles between two opposite corners, with a part of an image on them.
fn rectangle(
    corners: &mut Vec<Corner>,
    [left, top, right, bottom]: [f64; 4],
    z: f64,
    [first, high, last, low]: [f64; 4],
    color: u32,
) {
    let corner = |x: f64, y: f64, u: f64, v: f64| Corner {
        place: [x as f32, y as f32, z as f32],
        normal: [0.0; 3],
        uv: [u as f32, v as f32],
        color,
    };
    corners.extend([
        corner(left, top, first, high),
        corner(right, top, last, high),
        corner(left, bottom, first, low),
        corner(right, top, last, high),
        corner(right, bottom, last, low),
        corner(left, bottom, first, low),
    ]);
}

/// Where a part of an image lies in it, from 0 to 1: left, top, right, bottom.
fn part(image: &Image, x: u32, y: u32, width: u32, height: u32) -> [f64; 4] {
    let across = |at: f64| at / f64::from(image.width);
    let down = |at: f64| at / f64::from(image.height);
    let (x, y) = (f64::from(x), f64::from(y));
    [
        across(x + INSET),
        down(y + INSET),
        across(x + f64::from(width) - INSET),
        down(y + f64::from(height) - INSET),
    ]
}

/// A sprite as the camera sees it: flat to the picture, whatever way it looks.
fn face(
    faces: &mut Vec<Corner>,
    ask: &crate::DrawSprite,
    Found { item, image, .. }: &Found<eng_assets::Sprite>,
    [x, y, z]: Vector,
    nearer: f64,
) {
    let unit = f64::from(item.units_per_pixel);
    let (width, height) = (f64::from(item.width), f64::from(item.height));
    let pivot = f64::from(item.pivot_x);
    let left = if ask.flip { width - pivot } else { pivot };
    let [mut first, high, mut last, low] = part(
        image,
        item.x + ask.frame as u32 * item.width,
        item.y,
        item.width,
        item.height,
    );
    if ask.flip {
        std::mem::swap(&mut first, &mut last);
    }
    let top = y + f64::from(item.pivot_y) * unit;
    let edges = [
        x - left * unit,
        top,
        x + (width - left) * unit,
        top - height * unit,
    ];
    rectangle(
        faces,
        edges.map(|edge| edge * nearer),
        z * nearer,
        [first, high, last, low],
        ask.tint as u32,
    );
}

/// The tiles of a map, from its top-left corner.
pub fn tiles(map: &Map, image: &Image) -> Vec<Corner> {
    let across = image.width / map.tile;
    let size = f64::from(map.tile) * f64::from(map.units_per_pixel);
    let mut corners = Vec::new();
    for (row, cells) in map.cells.chunks(map.columns as usize).enumerate() {
        for (column, cell) in cells.iter().enumerate() {
            let Some(number) = u32::from(*cell).checked_sub(1) else {
                continue;
            };
            let (x, y) = (number % across * map.tile, number / across * map.tile);
            let (column, row) = (column as f64, row as f64);
            rectangle(
                &mut corners,
                [
                    column * size,
                    -row * size,
                    (column + 1.0) * size,
                    -(row + 1.0) * size,
                ],
                0.0,
                part(image, x, y, map.tile, map.tile),
                u32::MAX,
            );
        }
    }
    corners
}

/// The triangles of a mesh, corner by corner.
pub fn triangles(mesh: &Mesh) -> Vec<Corner> {
    let corners = mesh.indices.iter().map(|index| {
        let vertex = &mesh.vertices[*index as usize];
        Corner {
            place: vertex.position,
            normal: vertex.normal,
            uv: vertex.uv,
            color: vertex.color,
        }
    });
    corners.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: Vector = [1.0, 0.0, 0.0];
    const Y: Vector = [0.0, 1.0, 0.0];
    const Z: Vector = [0.0, 0.0, 1.0];

    #[test]
    fn each_angle_turns_to_the_left_around_its_axis() {
        let back = |axis: Vector| axis.map(|number| -number);
        for (angles, from, to) in [
            ([90.0, 0.0, 0.0], Z, X),
            ([90.0, 0.0, 0.0], X, back(Z)),
            ([90.0, 0.0, 0.0], Y, Y),
            ([0.0, 90.0, 0.0], Y, Z),
            ([0.0, 90.0, 0.0], Z, back(Y)),
            ([0.0, 90.0, 0.0], X, X),
            ([0.0, 0.0, 90.0], X, Y),
            ([0.0, 0.0, 90.0], Y, back(X)),
            ([0.0, 0.0, 90.0], Z, Z),
        ] {
            let [yaw, pitch, roll] = angles;
            let found = times(&turned(yaw, pitch, roll), from);
            let near = found.iter().zip(to).all(|(a, b)| (a - b).abs() < 1e-12);
            assert!(near, "{angles:?} turns {from:?} to {found:?}, not {to:?}");
        }
    }

    #[test]
    fn things_step_before_those_they_could_meet_and_no_others() {
        let mut places = Places::default();
        assert_eq!(
            [0.0, -0.0, 5.0].map(|z| places.map(z)),
            [(0, 0), (1, 1), (0, 0)]
        );
        // Before both maps of its plane; the next one shares its place.
        assert_eq!([places.sprite(0.0, -8.0), places.sprite(0.0, -8.0)], [2, 2]);
        // At the distance of those sprites, then in the plane of that one.
        assert_eq!(places.sprite(7.0, -8.0), 2);
        assert_eq!(places.sprite(7.0, -9.0), 2);
        assert_eq!(places.sprite(-7.0, -10.0), 0);
        // A map lies before the sprites of its plane, and they do not count.
        assert_eq!([places.map(7.0), places.map(0.0)], [(3, 0), (3, 2)]);
    }
}
