//! Content that a game shows: images, sprites, tilemaps, meshes and fonts. The
//! host loads it from files or builds it with a [`Library`], and [`share`]s it.
//! Bricks can only read it, so it is not game state. Everything is checked before
//! it is shared; whoever reads content needs no checks.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

mod audio;
mod image;
mod load;
mod manifest;
mod model;
mod pack;
mod path;
pub mod sha256;
mod source;
mod watch;

pub use audio::Clip;
pub use load::{Dependencies, LoadInputs, Revision, Snapshot, load};
pub use manifest::Manifest;
pub use pack::Pack;
pub use path::ProjectPath;
pub use source::{Folder, Stamp};
pub use watch::Watch;

pub trait Source: Send {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError>;
    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError>;
    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError>;

    fn check_reads(&self, _was_read: &dyn Fn(&ProjectPath) -> bool) -> Result<(), AssetError> {
        Ok(())
    }

    fn indexed(&self) -> Option<Box<dyn Source>> {
        None
    }
}

struct Indexed(Box<dyn source::Source>);

impl Source for Indexed {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        source::Source::read(&*self.0, path)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        source::Source::stamp(&*self.0, path)
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        source::Source::list(&*self.0, directory)
    }
}

impl Source for Folder {
    fn indexed(&self) -> Option<Box<dyn Source>> {
        source::Source::indexed(self).map(|scan| Box::new(Indexed(scan)) as Box<dyn Source>)
    }

    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        source::Source::read(self, path)
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        source::Source::stamp(self, path)
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        source::Source::list(self, directory)
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AssetError {
    pub code: &'static str,
    pub message: String,
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

impl AssetError {
    fn new(code: &'static str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
            file: None,
            line: None,
        }
    }

    fn in_file(mut self, file: &str) -> Self {
        self.file = Some(file.into());
        self
    }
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
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sprite {
    #[serde(deserialize_with = "manifest::id")]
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
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Map {
    #[serde(deserialize_with = "manifest::id")]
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
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Font {
    #[serde(deserialize_with = "manifest::id")]
    pub image: String,
    pub cell_width: u32,
    pub cell_height: u32,
    pub columns: u32,
}

#[derive(Debug, Default, PartialEq)]
pub struct Items {
    images: BTreeMap<String, Arc<Image>>,
    sprites: BTreeMap<String, Sprite>,
    maps: BTreeMap<String, Map>,
    meshes: BTreeMap<String, Arc<Mesh>>,
    fonts: BTreeMap<String, Font>,
    clips: BTreeMap<String, Arc<Clip>>,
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
        *repeated = Some(AssetError::new(
            "asset.duplicate_id",
            format!("Two items of type {kind} are called {id:?}."),
            "Give each item of a type its own ID.",
        ));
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
            Arc::new(image),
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
        add(
            &mut self.items.meshes,
            &mut self.repeated,
            "mesh",
            id,
            Arc::new(mesh),
        );
        self
    }

    pub fn font(&mut self, id: &str, font: Font) -> &mut Self {
        add(&mut self.items.fonts, &mut self.repeated, "font", id, font);
        self
    }

    pub fn clip(&mut self, id: &str, clip: Clip) -> &mut Self {
        add(
            &mut self.items.clips,
            &mut self.repeated,
            "clip",
            id,
            Arc::new(clip),
        );
        self
    }

    /// Checks everything once.
    pub fn finish(self) -> Result<Items, AssetError> {
        if let Some(error) = self.repeated {
            return Err(error);
        }
        self.items.check()?;
        Ok(self.items)
    }
}

fn fits(right: bool, kind: &str, id: &str, problem: &str) -> Result<(), AssetError> {
    if right {
        return Ok(());
    }
    Err(AssetError::new(
        "asset.invalid_data",
        format!("The {kind} {id:?} {problem}."),
        "Correct the numbers of the item so that they fit its data and its image, or split an item that is too large.",
    ))
}

/// Whether `count` steps of `size` from `start` stay within `limit`.
fn within(start: u32, size: u32, count: u32, limit: u32) -> bool {
    u128::from(start) + u128::from(size) * u128::from(count) <= u128::from(limit)
}

impl Items {
    fn source(&self, kind: &str, id: &str, image: &str) -> Result<&Image, AssetError> {
        self.image(image).ok_or_else(|| {
            AssetError::new(
                "asset.missing_reference",
                format!("The {kind} {id:?} uses the image {image:?}, which is not in the library."),
                "Add the image to the library, or name one that is there.",
            )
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
        for (id, clip) in &self.clips {
            clip.check(id)?;
        }
        Ok(())
    }
}

/// Hands out the one way to read these items and the one way to replace them.
pub fn share(items: Items) -> (Content, Publisher) {
    Publisher::new(Arc::new(items), false)
}

impl Revision {
    pub fn share(&self) -> (Content, Publisher) {
        Publisher::new(self.shared_items(), true)
    }
}

/// A fixed handle for bricks. Every copy reads what was published last.
#[derive(Clone, Copy)]
pub struct Content(&'static Mutex<Arc<Items>>);

impl Content {
    /// These items stay the same while the reader holds them.
    pub fn read(&self) -> Arc<Items> {
        Arc::clone(&self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Replaces shared items. The host keeps it, and there is no second one.
pub struct Publisher {
    content: Content,
    release_on_drop: bool,
}

impl Drop for Publisher {
    fn drop(&mut self) {
        if self.release_on_drop {
            *self
                .content
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Arc::default();
        }
    }
}

/// What a running game could still ask for and a new revision does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    /// The type of the item, or `sprite frame` when a sprite has fewer frames.
    pub kind: &'static str,
    pub id: String,
}

impl Publisher {
    fn new(items: Arc<Items>, release_on_drop: bool) -> (Content, Self) {
        let content = Content(Box::leak(Box::new(Mutex::new(items))));
        (
            content,
            Self {
                content,
                release_on_drop,
            },
        )
    }

    /// Shows these items to every later reader, or changes nothing.
    pub fn publish(&mut self, items: impl Into<Arc<Items>>) -> Result<(), Removed> {
        let items = items.into();
        let mut published = self
            .content
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(removed) = items.first_removed_from(&published) {
            return Err(removed);
        }
        *published = items;
        Ok(())
    }
}

fn first_missing<T>(
    kind: &'static str,
    published: &BTreeMap<String, T>,
    new: &BTreeMap<String, T>,
) -> Option<Removed> {
    let id = published.keys().find(|id| !new.contains_key(*id))?;
    Some(Removed {
        kind,
        id: id.clone(),
    })
}

impl Items {
    pub fn first_removed_from(&self, published: &Self) -> Option<Removed> {
        let Self {
            images,
            sprites,
            maps,
            meshes,
            fonts,
            clips,
        } = published;
        first_missing("image", images, &self.images)
            .or_else(|| first_missing("sprite", sprites, &self.sprites))
            .or_else(|| first_missing("map", maps, &self.maps))
            .or_else(|| first_missing("mesh", meshes, &self.meshes))
            .or_else(|| first_missing("font", fonts, &self.fonts))
            .or_else(|| first_missing("clip", clips, &self.clips))
            .or_else(|| {
                let shorter = |(id, old): &(&String, &Sprite)| {
                    self.sprite(id).is_some_and(|new| new.frames < old.frames)
                };
                let (id, _) = sprites.iter().find(shorter)?;
                Some(Removed {
                    kind: "sprite frame",
                    id: id.clone(),
                })
            })
    }

    pub fn image(&self, id: &str) -> Option<&Image> {
        self.images.get(id).map(Arc::as_ref)
    }

    pub fn sprite(&self, id: &str) -> Option<&Sprite> {
        self.sprites.get(id)
    }

    pub fn map(&self, id: &str) -> Option<&Map> {
        self.maps.get(id)
    }

    pub fn mesh(&self, id: &str) -> Option<&Mesh> {
        self.meshes.get(id).map(Arc::as_ref)
    }

    pub fn font(&self, id: &str) -> Option<&Font> {
        self.fonts.get(id)
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.clips.get(id).map(Arc::as_ref)
    }
}
