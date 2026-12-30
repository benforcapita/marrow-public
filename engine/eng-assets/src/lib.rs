//! Content that a game shows: images, sprites, tilemaps, meshes and fonts. The
//! host builds a library before the game starts and hands out a fixed handle.
//! Nothing can change it afterwards, so it is not game state. Everything is
//! checked in [`Library::finish`]; whoever reads content needs no checks.

use std::collections::BTreeMap;
use std::fmt;

/// The longest side of an image. Every graphics adapter we support takes it.
const MAX_SIDE: u32 = 4096;
/// The largest pixel in a 3D world. A camera sees 500 units far.
const MAX_UNITS: f32 = 1000.0;
/// How far a vertex may lie from the middle of its mesh.
const MAX_PLACE: f32 = 1_000_000.0;
/// The cells of a map and the triangles of a mesh. In 3D each is one buffer, and
/// 256 MiB is what every graphics adapter we support can hold in one.
const MAX_PIECES: usize = 1_000_000;
/// The characters a font holds, in order.
pub const FIRST_CHARACTER: char = ' ';
pub const LAST_CHARACTER: char = '~';

/// A stable code in the `asset.*` namespace of LLD 07, with what to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetError {
    pub code: &'static str,
    pub message: String,
    pub hint: &'static str,
}

impl fmt::Display for AssetError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {} Hint: {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for AssetError {}

/// Pixels, four bytes each (red, green, blue, alpha), row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A rectangle of an image. Further frames lie to its right, side by side.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub image: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    /// The point, in pixels from the top left corner of the frame, that lands on
    /// the position. It lies between pixels: 8 is the middle of a frame 16 wide.
    /// A flipped sprite turns around it.
    pub pivot_x: i32,
    pub pivot_y: i32,
    /// The size of a pixel in a 3D world. In 2D a pixel is a pixel.
    pub units_per_pixel: f32,
}

/// Tiles, row by row from the top left. `0` is empty; `n` is tile `n - 1` of
/// the image, counted the same way.
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub image: String,
    pub tile: u32,
    pub columns: u32,
    pub rows: u32,
    pub cells: Vec<u16>,
    /// The size of a pixel in a 3D world, where a map stands upright.
    pub units_per_pixel: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    /// The way the surface faces, with a length of 1.
    pub normal: [f32; 3],
    /// From 0 to 1 across the image, from its top left. It repeats beyond that,
    /// so 1 is the start of the next image: end a side half a pixel before it, at
    /// `1 - 0.5 / width`, to keep its last pixels from showing the first ones.
    pub uv: [f32; 2],
    /// `0xRRGGBBAA`.
    pub color: u32,
}

/// Triangles, three indices each.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub image: Option<String>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Equal cells for the characters from space to `~`, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Font {
    pub image: String,
    pub cell_width: u32,
    pub cell_height: u32,
    pub columns: u32,
}

#[derive(Default)]
struct Items {
    images: BTreeMap<String, Image>,
    sprites: BTreeMap<String, Sprite>,
    maps: BTreeMap<String, Map>,
    meshes: BTreeMap<String, Mesh>,
    fonts: BTreeMap<String, Font>,
}

/// Collects content. An ID is unique within its type.
#[derive(Default)]
pub struct Library {
    items: Items,
    repeated: Option<AssetError>,
}

fn add<T>(
    items: &mut BTreeMap<String, T>,
    repeated: &mut Option<AssetError>,
    kind: &str,
    id: &str,
    item: T,
) {
    if items.insert(id.into(), item).is_some() && repeated.is_none() {
        *repeated = Some(AssetError {
            code: "asset.duplicate_id",
            message: format!("Two items of type {kind} are called {id:?}."),
            hint: "Give each item of a type its own ID.",
        });
    }
}

impl Library {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn image(&mut self, id: &str, image: Image) -> &mut Self {
        add(
            &mut self.items.images,
            &mut self.repeated,
            "image",
            id,
            image,
        );
        self
    }

    pub fn sprite(&mut self, id: &str, sprite: Sprite) -> &mut Self {
        add(
            &mut self.items.sprites,
            &mut self.repeated,
            "sprite",
            id,
            sprite,
        );
        self
    }

    pub fn map(&mut self, id: &str, map: Map) -> &mut Self {
        add(&mut self.items.maps, &mut self.repeated, "map", id, map);
        self
    }

    pub fn mesh(&mut self, id: &str, mesh: Mesh) -> &mut Self {
        add(&mut self.items.meshes, &mut self.repeated, "mesh", id, mesh);
        self
    }

    pub fn font(&mut self, id: &str, font: Font) -> &mut Self {
        add(&mut self.items.fonts, &mut self.repeated, "font", id, font);
        self
    }

    /// Checks everything once and fixes it for the rest of the process.
    pub fn finish(self) -> Result<Content, AssetError> {
        if let Some(error) = self.repeated {
            return Err(error);
        }
        self.items.check()?;
        Ok(Content(Box::leak(Box::new(self.items))))
    }
}

fn fits(right: bool, kind: &str, id: &str, problem: &str) -> Result<(), AssetError> {
    if right {
        return Ok(());
    }
    Err(AssetError {
        code: "asset.invalid_data",
        message: format!("The {kind} {id:?} {problem}."),
        hint: "Correct the numbers of the item so that they fit its data and its image, or split an item that is too large.",
    })
}

/// Whether `count` steps of `size` from `start` stay within `limit`.
fn within(start: u32, size: u32, count: u32, limit: u32) -> bool {
    u128::from(start) + u128::from(size) * u128::from(count) <= u128::from(limit)
}

impl Items {
    fn source(&self, kind: &str, id: &str, image: &str) -> Result<&Image, AssetError> {
        self.images.get(image).ok_or_else(|| AssetError {
            code: "asset.missing_reference",
            message: format!(
                "The {kind} {id:?} uses the image {image:?}, which is not in the library."
            ),
            hint: "Add the image to the library, or name one that is there.",
        })
    }

    fn check(&self) -> Result<(), AssetError> {
        for (id, image) in &self.images {
            let sides = 1..=MAX_SIDE;
            let sized = sides.contains(&image.width) && sides.contains(&image.height);
            fits(sized, "image", id, "must be from 1x1 to 4096x4096")?;
            let bytes = image.width as usize * image.height as usize * 4;
            fits(
                image.rgba.len() == bytes,
                "image",
                id,
                "does not have four bytes for each pixel",
            )?;
        }
        for (id, sprite) in &self.sprites {
            let image = self.source("sprite", id, &sprite.image)?;
            let sized = sprite.width > 0 && sprite.height > 0 && sprite.frames > 0;
            fits(sized, "sprite", id, "needs a size and at least one frame")?;
            let inside = within(sprite.x, sprite.width, sprite.frames, image.width)
                && within(sprite.y, sprite.height, 1, image.height);
            fits(inside, "sprite", id, "has a frame outside its image")?;
            let scaled = sprite.units_per_pixel > 0.0 && sprite.units_per_pixel <= MAX_UNITS;
            fits(
                scaled,
                "sprite",
                id,
                "needs units_per_pixel above 0 and up to 1,000",
            )?;
        }
        for (id, map) in &self.maps {
            let image = self.source("map", id, &map.image)?;
            let sized = map.tile > 0 && map.columns > 0 && map.rows > 0;
            fits(sized, "map", id, "needs a tile size, columns and rows")?;
            let cells = u64::from(map.columns) * u64::from(map.rows);
            fits(
                map.cells.len() as u64 == cells,
                "map",
                id,
                "does not have one cell for each place",
            )?;
            let tiles = (image.width / map.tile) * (image.height / map.tile);
            let known = map.cells.iter().all(|cell| u32::from(*cell) <= tiles);
            fits(known, "map", id, "uses a tile that its image does not have")?;
            let scaled = map.units_per_pixel > 0.0 && map.units_per_pixel <= MAX_UNITS;
            fits(
                scaled,
                "map",
                id,
                "needs units_per_pixel above 0 and up to 1,000",
            )?;
            let small = map.cells.len() <= MAX_PIECES;
            fits(small, "map", id, "has more than 1,000,000 cells")?;
        }
        for (id, mesh) in &self.meshes {
            if let Some(image) = &mesh.image {
                self.source("mesh", id, image)?;
            }
            let whole = !mesh.indices.is_empty() && mesh.indices.len().is_multiple_of(3);
            fits(whole, "mesh", id, "needs three indices for each triangle")?;
            let known = mesh
                .indices
                .iter()
                .all(|index| (*index as usize) < mesh.vertices.len());
            fits(known, "mesh", id, "has an index without a vertex")?;
            let finite = mesh.vertices.iter().all(|vertex| {
                let numbers = vertex
                    .position
                    .iter()
                    .chain(&vertex.normal)
                    .chain(&vertex.uv);
                numbers.copied().all(f32::is_finite)
            });
            fits(finite, "mesh", id, "has a number that is not finite")?;
            let mut places = mesh.vertices.iter().flat_map(|vertex| vertex.position);
            let near = places.all(|number| number.abs() <= MAX_PLACE);
            fits(
                near,
                "mesh",
                id,
                "has a vertex more than 1,000,000 units from its middle on an axis",
            )?;
            let straight = mesh.vertices.iter().all(|vertex| {
                let length = vertex.normal.iter().map(|part| part * part).sum::<f32>();
                (0.98..=1.02).contains(&length)
            });
            fits(straight, "mesh", id, "has a normal whose length is not 1")?;
            let small = mesh.indices.len() <= MAX_PIECES * 3;
            fits(small, "mesh", id, "has more than 1,000,000 triangles")?;
        }
        for (id, font) in &self.fonts {
            let image = self.source("font", id, &font.image)?;
            let sized = font.cell_width > 0 && font.cell_height > 0 && font.columns > 0;
            fits(sized, "font", id, "needs a cell size and columns")?;
            let characters = LAST_CHARACTER as u32 - FIRST_CHARACTER as u32 + 1;
            let rows = characters.div_ceil(font.columns);
            let inside = within(0, font.cell_width, font.columns, image.width)
                && within(0, font.cell_height, rows, image.height);
            fits(
                inside,
                "font",
                id,
                "needs a cell for each character from space to ~",
            )?;
        }
        Ok(())
    }
}

/// The finished library. A fixed handle: every copy reads the same content, and
/// none can change it.
#[derive(Clone, Copy)]
pub struct Content(&'static Items);

impl Content {
    pub fn image(&self, id: &str) -> Option<&'static Image> {
        self.0.images.get(id)
    }

    pub fn sprite(&self, id: &str) -> Option<&'static Sprite> {
        self.0.sprites.get(id)
    }

    pub fn map(&self, id: &str) -> Option<&'static Map> {
        self.0.maps.get(id)
    }

    pub fn mesh(&self, id: &str) -> Option<&'static Mesh> {
        self.0.meshes.get(id)
    }

    pub fn font(&self, id: &str) -> Option<&'static Font> {
        self.0.fonts.get(id)
    }
}
