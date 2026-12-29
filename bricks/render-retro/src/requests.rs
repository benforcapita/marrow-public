//! Checks every request before anything is drawn. A mistake stops the game: a
//! placeholder in the picture is easy to miss.

use eng_assets::{Content, Font, Image, Map, Sprite};
use eng_core::SystemError;

use crate::{DrawMap, DrawSprite, DrawText, Focus, View2d};

/// The longest side of a picture. This is a low-resolution renderer.
const MAX_SIDE: u64 = 1024;

/// Content together with its image and the image's ID.
pub struct Found<T: 'static> {
    pub item: &'static T,
    pub id: &'static str,
    pub image: &'static Image,
}

/// The requests of one tick, all known to be good.
pub struct Scene<'a> {
    pub view: &'a View2d,
    pub focus: Option<&'a Focus>,
    pub sprites: Vec<(&'a DrawSprite, Found<Sprite>)>,
    pub maps: Vec<(&'a DrawMap, Found<Map>)>,
    pub texts: Vec<(&'a DrawText, Found<Font>)>,
}

/// `None` when nobody asks for a view, so there is nothing to show.
pub fn check<'a>(
    content: &Content,
    views: &'a [View2d],
    focuses: &'a [Focus],
    sprites: &'a [DrawSprite],
    maps: &'a [DrawMap],
    texts: &'a [DrawText],
) -> Result<Option<Scene<'a>>, SystemError> {
    let view = only("view", views)?;
    let focus = only("Focus", focuses)?;
    if let Some(view) = view {
        let sides = 1..=MAX_SIDE;
        if !sides.contains(&view.width) || !sides.contains(&view.height) {
            return Err(SystemError::new(
                "render.invalid_view",
                format!("A picture cannot be {}x{}.", view.width, view.height),
                "Ask for a width and a height from 1 to 1024. The window enlarges the picture.",
            ));
        }
        numbers("View2d", &[view.x, view.y])?;
        color("View2d", view.background)?;
    }
    if let Some(focus) = focus {
        numbers("Focus", &[focus.x, focus.y, focus.z])?;
    }
    let sprites = sprites.iter().map(|ask| {
        numbers(&ask.sprite, &[ask.x, ask.y, ask.z])?;
        color(&ask.sprite, ask.tint)?;
        let item = content
            .sprite(&ask.sprite)
            .ok_or_else(|| unknown("sprite", &ask.sprite))?;
        if ask.frame >= u64::from(item.frames) {
            return Err(unknown(
                "sprite frame",
                &format!("{} {}", ask.sprite, ask.frame),
            ));
        }
        Ok((ask, found(content, item, &item.image)?))
    });
    let sprites = sprites.collect::<Result<_, _>>()?;
    let maps = maps.iter().map(|ask| {
        numbers(&ask.map, &[ask.x, ask.y, ask.z])?;
        let item = content
            .map(&ask.map)
            .ok_or_else(|| unknown("map", &ask.map))?;
        Ok((ask, found(content, item, &item.image)?))
    });
    let maps = maps.collect::<Result<_, SystemError>>()?;
    let texts = texts.iter().map(|ask| {
        color(&ask.font, ask.color)?;
        let item = content
            .font(&ask.font)
            .ok_or_else(|| unknown("font", &ask.font))?;
        Ok((ask, found(content, item, &item.image)?))
    });
    let texts = texts.collect::<Result<_, SystemError>>()?;
    Ok(view.map(|view| Scene {
        view,
        focus,
        sprites,
        maps,
        texts,
    }))
}

fn only<'a, T>(name: &str, events: &'a [T]) -> Result<Option<&'a T>, SystemError> {
    if events.len() > 1 {
        return Err(SystemError::new(
            "render.duplicate_event",
            format!("{} entities ask for a {name} in one tick.", events.len()),
            "Let one entity ask for it, such as the camera for the view.",
        ));
    }
    Ok(events.first())
}

fn numbers(what: &str, numbers: &[f32]) -> Result<(), SystemError> {
    if numbers.iter().copied().all(f32::is_finite) {
        return Ok(());
    }
    Err(SystemError::new(
        "render.invalid_draw",
        format!("The request for {what:?} has a position that is not a finite number."),
        "Find the entity whose position became infinite or not a number.",
    ))
}

fn color(what: &str, color: u64) -> Result<(), SystemError> {
    if color <= u64::from(u32::MAX) {
        return Ok(());
    }
    Err(SystemError::new(
        "render.invalid_draw",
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
fn found<T>(
    content: &Content,
    item: &'static T,
    id: &'static str,
) -> Result<Found<T>, SystemError> {
    let image = content.image(id).ok_or_else(|| unknown("image", id))?;
    Ok(Found { item, id, image })
}
