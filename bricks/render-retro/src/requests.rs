//! Checks every request before anything is drawn. A mistake stops the game: a
//! placeholder in the picture is easy to miss.

use eng_assets::{Content, Font, Image, Map, Mesh, Sprite};
use eng_core::SystemError;

use crate::{DrawMap, DrawMesh, DrawSprite, DrawText, Focus, Fog, Light, View2d, View3d};

/// The longest side of a picture. This is a low-resolution renderer.
const MAX_SIDE: u64 = 1024;

/// Content together with its image and the image's ID.
pub struct Found<T: 'static> {
    pub item: &'static T,
    pub id: &'static str,
    pub image: &'static Image,
}

/// The one view of a tick.
pub enum View<'a> {
    Flat(&'a View2d),
    Deep(&'a View3d),
}

/// The requests of one tick, all known to be good.
pub struct Scene<'a> {
    pub view: View<'a>,
    pub focus: Option<&'a Focus>,
    pub lights: &'a [Light],
    pub fog: Option<&'a Fog>,
    pub sprites: Vec<(&'a DrawSprite, Found<Sprite>)>,
    pub maps: Vec<(&'a DrawMap, Found<Map>)>,
    pub meshes: Vec<(&'a DrawMesh, Solid)>,
    pub texts: Vec<(&'a DrawText, Found<Font>)>,
}

/// A mesh, which may have no image.
pub struct Solid {
    pub mesh: &'static Mesh,
    pub image: Option<(&'static str, &'static Image)>,
}

/// The requests of one tick as they arrived.
pub struct Asked<'a> {
    pub flat: &'a [View2d],
    pub deep: &'a [View3d],
    pub focus: &'a [Focus],
    pub lights: &'a [Light],
    pub fog: &'a [Fog],
    pub sprites: &'a [DrawSprite],
    pub maps: &'a [DrawMap],
    pub meshes: &'a [DrawMesh],
    pub texts: &'a [DrawText],
}

impl<'a> Asked<'a> {
    /// `None` when nobody asks for a view, so there is nothing to show.
    pub fn check(self, content: &Content) -> Result<Option<Scene<'a>>, SystemError> {
        let view = self.view()?;
        let focus = one("Focus", self.focus)?;
        if let Some(focus) = focus {
            numbers("Focus", &[focus.x, focus.y, focus.z])?;
        }
        if self.lights.len() > 2 {
            return Err(too_many("Light", self.lights.len()));
        }
        for light in self.lights {
            numbers("Light", &[light.yaw, light.pitch])?;
            color("Light", light.color)?;
        }
        let fog = one("Fog", self.fog)?;
        if let Some(fog) = fog {
            numbers("Fog", &[fog.near, fog.far])?;
            color("Fog", fog.color)?;
            if fog.near >= fog.far {
                return Err(invalid(
                    format!("Fog ends at {} and starts at {}.", fog.far, fog.near),
                    "Give Fog a `far` beyond its `near`.",
                ));
            }
        }
        let sprites = self.sprites.iter().map(|ask| {
            numbers(&ask.sprite, &[ask.x, ask.y, ask.z])?;
            color(&ask.sprite, ask.tint)?;
            let item = content
                .sprite(&ask.sprite)
                .ok_or_else(|| unknown("sprite", &ask.sprite))?;
            if ask.frame >= u64::from(item.frames) {
                let frame = format!("{} {}", ask.sprite, ask.frame);
                return Err(unknown("sprite frame", &frame));
            }
            Ok((ask, found(content, item, &item.image)?))
        });
        let sprites = sprites.collect::<Result<_, _>>()?;
        let maps = self.maps.iter().map(|ask| {
            numbers(&ask.map, &[ask.x, ask.y, ask.z])?;
            let item = content
                .map(&ask.map)
                .ok_or_else(|| unknown("map", &ask.map))?;
            Ok((ask, found(content, item, &item.image)?))
        });
        let maps = maps.collect::<Result<_, SystemError>>()?;
        let meshes = self.meshes.iter().map(|ask| {
            let turn = [ask.yaw, ask.pitch, ask.roll, ask.scale];
            numbers(&ask.mesh, &[ask.x, ask.y, ask.z])?;
            numbers(&ask.mesh, &turn)?;
            color(&ask.mesh, ask.tint)?;
            let mesh = content
                .mesh(&ask.mesh)
                .ok_or_else(|| unknown("mesh", &ask.mesh))?;
            let image = mesh.image.as_deref();
            let image = image.map(|id| Ok::<_, SystemError>((id, image_of(content, id)?)));
            let image = image.transpose()?;
            Ok((ask, Solid { mesh, image }))
        });
        let meshes = meshes.collect::<Result<Vec<_>, SystemError>>()?;
        let texts = self.texts.iter().map(|ask| {
            color(&ask.font, ask.color)?;
            let item = content
                .font(&ask.font)
                .ok_or_else(|| unknown("font", &ask.font))?;
            Ok((ask, found(content, item, &item.image)?))
        });
        let texts = texts.collect::<Result<_, SystemError>>()?;
        if matches!(view, Some(View::Flat(_))) {
            let lost = [
                ("DrawMesh", meshes.len()),
                ("Light", self.lights.len()),
                ("Fog", self.fog.len()),
            ];
            if let Some((name, _)) = lost.iter().find(|(_, count)| *count > 0) {
                return Err(invalid(
                    format!("{name} is for 3D, and this tick has a View2d."),
                    "Ask for a View3d, or leave it out.",
                ));
            }
        }
        Ok(view.map(|view| Scene {
            view,
            focus,
            lights: self.lights,
            fog,
            sprites,
            maps,
            meshes,
            texts,
        }))
    }

    fn view(&self) -> Result<Option<View<'a>>, SystemError> {
        let views = self.flat.len() + self.deep.len();
        if views > 1 {
            return Err(too_many("view", views));
        }
        if let Some(view) = self.flat.first() {
            size(view.width, view.height)?;
            numbers("View2d", &[view.x, view.y])?;
            color("View2d", view.background)?;
            return Ok(Some(View::Flat(view)));
        }
        let Some(view) = self.deep.first() else {
            return Ok(None);
        };
        size(view.width, view.height)?;
        numbers("View3d", &[view.x, view.y, view.z])?;
        numbers("View3d", &[view.yaw, view.pitch, view.fov])?;
        color("View3d", view.background)?;
        color("View3d", view.ambient)?;
        if !(1.0..=179.0).contains(&view.fov) {
            return Err(SystemError::new(
                "render.invalid_view",
                format!("A camera cannot see an angle of {} degrees.", view.fov),
                "Ask for a `fov` from 1 to 179. About 60 looks natural.",
            ));
        }
        Ok(Some(View::Deep(view)))
    }
}

fn size(width: u64, height: u64) -> Result<(), SystemError> {
    let sides = 1..=MAX_SIDE;
    if sides.contains(&width) && sides.contains(&height) {
        return Ok(());
    }
    Err(SystemError::new(
        "render.invalid_view",
        format!("A picture cannot be {width}x{height}."),
        "Ask for a width and a height from 1 to 1024. The window enlarges the picture.",
    ))
}

fn too_many(name: &str, count: usize) -> SystemError {
    SystemError::new(
        "render.duplicate_event",
        format!("Entities ask for a {name} {count} times in one tick."),
        "Let one entity ask for the view, one for Focus and one for Fog. Two may each ask for a Light.",
    )
}

fn one<'a, T>(name: &str, events: &'a [T]) -> Result<Option<&'a T>, SystemError> {
    match events {
        [] => Ok(None),
        [event] => Ok(Some(event)),
        _ => Err(too_many(name, events.len())),
    }
}

fn invalid(problem: String, hint: &'static str) -> SystemError {
    SystemError::new("render.invalid_draw", problem, hint)
}

fn numbers(what: &str, numbers: &[f32]) -> Result<(), SystemError> {
    if numbers.iter().copied().all(f32::is_finite) {
        return Ok(());
    }
    Err(invalid(
        format!("The request for {what:?} has a number that is not finite."),
        "Find the entity whose value became infinite or not a number.",
    ))
}

fn color(what: &str, color: u64) -> Result<(), SystemError> {
    if color <= u64::from(u32::MAX) {
        return Ok(());
    }
    Err(invalid(
        format!("The request for {what:?} has the color {color:#x}, which is too long."),
        "Write a color as 0xRRGGBBAA.",
    ))
}

fn unknown(kind: &str, id: &str) -> SystemError {
    SystemError::new(
        "render.unknown_content",
        format!("The content library has no {kind} {id:?}."),
        "Add it to the library that the host builds, or ask for one that is there.",
    )
}

/// `Library::finish` checked that the image exists.
fn image_of(content: &Content, id: &str) -> Result<&'static Image, SystemError> {
    content.image(id).ok_or_else(|| unknown("image", id))
}

fn found<T>(
    content: &Content,
    item: &'static T,
    id: &'static str,
) -> Result<Found<T>, SystemError> {
    let image = image_of(content, id)?;
    Ok(Found { item, id, image })
}
